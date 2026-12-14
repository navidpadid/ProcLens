//! Userspace socket inspection via procfs and NETLINK_SOCK_DIAG.
//!
//! Maps `/proc/<pid>/fd` socket inodes to entries in `/proc/<pid>/net/*`
//! to recover family, type, state, and addresses. On Linux, lifetime TCP
//! byte/packet counters come from NETLINK_SOCK_DIAG; procfs queue sizes
//! remain the fallback when netlink is unavailable.

use std::collections::HashMap;
use std::path::Path;

use crate::collector::{NetworkBrief, SocketInfo, TopTalker};
use crate::config::proc_root;
use crate::util;

const MAX_NET_DEVICES: usize = 8;
const MAX_TOP_TALKERS: usize = 3;

#[derive(Debug, Clone)]
struct NetEntry {
    family: String,
    sock_type: String,
    proto: String,
    state: String,
    local: String,
    remote: String,
    rx_bytes: u64,
    tx_bytes: u64,
    inode: u64,
}

fn hex_u64(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap_or(0)
}

fn parse_ipv4(hex: &str) -> String {
    let raw = hex_u64(hex) as u32;
    let b = raw.to_le_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

fn parse_ipv6(hex: &str) -> String {
    if hex.len() != 32 {
        return "::".to_string();
    }
    let mut groups = Vec::with_capacity(8);
    for i in 0..8 {
        let word = hex_u64(&hex[i * 4..i * 4 + 4]) as u16;
        groups.push(format!("{:x}", word.swap_bytes()));
    }
    groups.join(":")
}

fn parse_addr(raw: &str, family: &str) -> String {
    let mut parts = raw.split(':');
    let addr_hex = parts.next().unwrap_or("");
    let port = u16::from_str_radix(parts.next().unwrap_or("0"), 16).unwrap_or(0);
    let ip = if family == "AF_INET6" { parse_ipv6(addr_hex) } else { parse_ipv4(addr_hex) };
    if family == "AF_INET6" {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}

fn tcp_state(hex: &str) -> String {
    let state = u8::from_str_radix(hex, 16).unwrap_or(0);
    util::socket_state_to_string(state).to_string()
}

fn parse_inet_table(path: &Path, family: &str, proto: &str) -> Vec<NetEntry> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let mut entries = Vec::new();
    for line in content.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        let local = parse_addr(fields[1], family);
        let remote = parse_addr(fields[2], family);
        let state = if proto == "TCP" {
            tcp_state(fields[3])
        } else if fields[3] == "07" {
            "UNCONN".to_string()
        } else {
            "ESTABLISHED".to_string()
        };
        let mut queues = fields[4].split(':');
        let tx_bytes = u64::from_str_radix(queues.next().unwrap_or("0"), 16).unwrap_or(0);
        let rx_bytes = u64::from_str_radix(queues.next().unwrap_or("0"), 16).unwrap_or(0);
        let inode = fields[9].parse().unwrap_or(0);
        entries.push(NetEntry {
            family: family.to_string(),
            sock_type: if proto == "TCP" { "STREAM" } else { "DGRAM" }.to_string(),
            proto: proto.to_string(),
            state,
            local,
            remote,
            rx_bytes,
            tx_bytes,
            inode,
        });
    }
    entries
}

fn parse_unix_table(path: &Path) -> Vec<NetEntry> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let mut entries = Vec::new();
    for line in content.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 7 {
            continue;
        }
        let inode = fields[6].parse().unwrap_or(0);
        let path_name = fields.get(7).copied().unwrap_or("").to_string();
        entries.push(NetEntry {
            family: "AF_UNIX".to_string(),
            sock_type: "STREAM".to_string(),
            proto: "OTHER".to_string(),
            state: "UNKNOWN".to_string(),
            local: path_name,
            remote: String::new(),
            rx_bytes: 0,
            tx_bytes: 0,
            inode,
        });
    }
    entries
}

fn default_interface() -> String {
    let route = proc_root().join("net/route");
    if let Ok(content) = std::fs::read_to_string(route) {
        for line in content.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() > 1 && fields[1] == "00000000" {
                return fields[0].to_string();
            }
        }
    }
    "eth0".to_string()
}

fn socket_inodes(pid: &str) -> Vec<(u32, u64)> {
    let fd_path = proc_root().join(pid).join("fd");
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&fd_path) {
        for entry in entries.flatten() {
            let fd: u32 = match entry.file_name().to_str().and_then(|n| n.parse().ok()) {
                Some(fd) => fd,
                None => continue,
            };
            let target = match std::fs::read_link(entry.path()) {
                Ok(p) => p.to_string_lossy().to_string(),
                Err(_) => continue,
            };
            if let Some(rest) = target.strip_prefix("socket:[") {
                if let Some(inode) = rest.strip_suffix(']').and_then(|s| s.parse().ok()) {
                    out.push((fd, inode));
                }
            }
        }
    }
    out.sort_by_key(|(fd, _)| *fd);
    out
}

fn build_index(entries: Vec<NetEntry>) -> HashMap<u64, NetEntry> {
    entries.into_iter().map(|e| (e.inode, e)).collect()
}

fn netlink_allowed() -> bool {
    match std::env::var("PROCLENS_PROC_DIR") {
        Ok(value) => value.is_empty() || value == "/proc",
        Err(_) => true,
    }
}

pub fn collect(pid: &str) -> (Vec<SocketInfo>, NetworkBrief) {
    let net_dir = proc_root().join(pid).join("net");
    let mut index = HashMap::new();
    index.extend(build_index(parse_inet_table(&net_dir.join("tcp"), "AF_INET", "TCP")));
    index.extend(build_index(parse_inet_table(&net_dir.join("tcp6"), "AF_INET6", "TCP")));
    index.extend(build_index(parse_inet_table(&net_dir.join("udp"), "AF_INET", "UDP")));
    index.extend(build_index(parse_inet_table(&net_dir.join("udp6"), "AF_INET6", "UDP")));
    index.extend(build_index(parse_unix_table(&net_dir.join("unix"))));

    let fd_inodes = socket_inodes(pid);
    let need_netlink = netlink_allowed()
        && fd_inodes.iter().any(|(_, inode)| index.get(inode).is_some_and(|e| e.proto == "TCP"));
    let tcp_diag = if need_netlink { crate::netlink::tcp_stats() } else { HashMap::new() };

    let mut sockets = Vec::new();
    let mut brief = NetworkBrief::default();
    let mut netdevs: Vec<(String, usize)> = Vec::new();
    let default_dev = default_interface();

    for (fd, inode) in fd_inodes {
        brief.sockets_total += 1;
        let entry = index.get(&inode);
        let (family, sock_type, proto, state, local, remote, queued_rx, queued_tx) = match entry {
            Some(e) => {
                match e.proto.as_str() {
                    "TCP" => brief.tcp_count += 1,
                    "UDP" => brief.udp_count += 1,
                    _ if e.family == "AF_UNIX" => brief.unix_count += 1,
                    _ => {}
                }
                (
                    e.family.clone(),
                    e.sock_type.clone(),
                    e.proto.clone(),
                    e.state.clone(),
                    e.local.clone(),
                    e.remote.clone(),
                    e.rx_bytes,
                    e.tx_bytes,
                )
            }
            None => (
                "UNKNOWN".to_string(),
                "UNKNOWN".to_string(),
                "OTHER".to_string(),
                "UNKNOWN".to_string(),
                "0.0.0.0:0".to_string(),
                "0.0.0.0:0".to_string(),
                0,
                0,
            ),
        };

        let diag = if proto == "TCP" { tcp_diag.get(&inode) } else { None };
        let rx_packets = diag.map(|d| d.rx_packets).unwrap_or(0);
        let tx_packets = diag.map(|d| d.tx_packets).unwrap_or(0);
        let rx_bytes = diag.map(|d| d.rx_bytes).unwrap_or(queued_rx);
        let tx_bytes = diag.map(|d| d.tx_bytes).unwrap_or(queued_tx);
        let retransmits = diag.map(|d| d.retransmits).unwrap_or(0);

        brief.rx_packets += rx_packets;
        brief.tx_packets += tx_packets;
        brief.rx_bytes += rx_bytes;
        brief.tx_bytes += tx_bytes;
        brief.tcp_retransmits += retransmits;

        if let Some(e) = entry {
            if e.family == "AF_INET" || e.family == "AF_INET6" {
                let dev = if e.local.starts_with("127.") || e.local.starts_with("[::1]") {
                    "lo".to_string()
                } else {
                    default_dev.clone()
                };
                if let Some(slot) = netdevs.iter_mut().find(|(n, _)| *n == dev) {
                    slot.1 += 1;
                } else if netdevs.len() < MAX_NET_DEVICES {
                    netdevs.push((dev, 1));
                }
            }
        }

        sockets.push(SocketInfo {
            fd,
            family,
            sock_type,
            state,
            proto,
            rx_packets,
            rx_bytes,
            tx_packets,
            tx_bytes,
            local,
            remote,
        });
    }

    brief.net_devices = netdevs;
    let mut talkers: Vec<TopTalker> = sockets
        .iter()
        .filter(|s| s.rx_bytes + s.tx_bytes > 0)
        .map(|s| TopTalker {
            rank: 0,
            fd: s.fd,
            proto: s.proto.clone(),
            family: s.family.clone(),
            rx_bytes: s.rx_bytes,
            tx_bytes: s.tx_bytes,
            total_bytes: s.rx_bytes + s.tx_bytes,
        })
        .collect();
    talkers.sort_by_key(|t| std::cmp::Reverse(t.total_bytes));
    talkers.truncate(MAX_TOP_TALKERS);
    for (i, t) in talkers.iter_mut().enumerate() {
        t.rank = i + 1;
    }
    brief.top_talkers = talkers;

    (sockets, brief)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn parses_ipv4_little_endian() {
        assert_eq!(parse_ipv4("0100007F"), "127.0.0.1");
        assert_eq!(parse_addr("0100007F:1F90", "AF_INET"), "127.0.0.1:8080");
    }

    #[test]
    fn parses_tcp_states() {
        assert_eq!(tcp_state("0A"), "LISTEN");
        assert_eq!(tcp_state("01"), "ESTABLISHED");
        assert_eq!(tcp_state("FF"), "UNKNOWN");
    }

    #[test]
    fn collects_socket_details_from_fake_proc() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/tcp"),
            "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
        );
        write(
            &root.join("321/net/udp"),
            "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 00000000:14E9 00000000:0000 07 00000010:00000020 00:00000000 00000000 1000 0 5252 1 0000000000000000 100 0 0 10 0\n",
        );
        write(
            &root.join("321/net/unix"),
            "Num       RefCount Protocol Flags    Type St Inode Path\n0000000000000000: 00000002 00000000 00010000 0001 01 6262 /tmp/test.sock\n",
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::os::unix::fs::symlink("socket:[5252]", root.join("321/fd/4")).unwrap();
        std::os::unix::fs::symlink("socket:[6262]", root.join("321/fd/5")).unwrap();
        std::env::set_var("PROCLENS_PROC_DIR", root.to_str().unwrap());

        let (sockets, brief) = collect("321");

        std::env::remove_var("PROCLENS_PROC_DIR");
        assert_eq!(brief.sockets_total, 3);
        assert_eq!(brief.tcp_count, 1);
        assert_eq!(brief.udp_count, 1);
        assert_eq!(brief.unix_count, 1);
        assert_eq!(sockets[0].local, "127.0.0.1:8080");
        assert_eq!(sockets[0].state, "LISTEN");
        assert_eq!(sockets[1].rx_bytes, 32);
        assert_eq!(sockets[1].tx_bytes, 16);
        assert_eq!(sockets[2].family, "AF_UNIX");
        assert_eq!(brief.net_devices, vec![("lo".to_string(), 1), ("eth0".to_string(), 1)]);
    }
}
