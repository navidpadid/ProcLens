//! Userspace socket inspection via procfs and NETLINK_SOCK_DIAG.
//!
//! Maps `/proc/<pid>/fd` socket inodes to entries in `/proc/<pid>/net/*`
//! to recover family, type, state, and addresses. On Linux, lifetime TCP
//! byte/packet counters come from NETLINK_SOCK_DIAG; procfs queue sizes
//! remain the fallback when netlink is unavailable.

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;

use crate::collector::{
    NetworkBrief, NetworkRateScope, NetworkReadError, NetworkTableError, SocketInfo, TopTalker,
    TrafficSource,
};
use crate::config::proc_root;
use crate::util;

const MAX_TOP_TALKERS: usize = 3;
const SO_ACCEPTCON: u64 = 0x0001_0000;

#[derive(Debug, Clone)]
struct NetEntry {
    family: String,
    sock_type: String,
    proto: String,
    state: String,
    local: String,
    remote: String,
    queued_rx_bytes: u64,
    queued_tx_bytes: u64,
    tcp_listen_backlog: u64,
    udp_rx_alloc_bytes: u64,
    udp_tx_alloc_bytes: u64,
    drops: Option<u64>,
    inode: u64,
}

fn hex_u64(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap_or(0)
}

fn parse_ipv4(hex: &str) -> String {
    let raw = hex_u64(hex) as u32;
    Ipv4Addr::from(raw.to_le_bytes()).to_string()
}

fn parse_ipv6(hex: &str) -> String {
    if hex.len() != 32 {
        return Ipv6Addr::UNSPECIFIED.to_string();
    }
    let mut bytes = [0u8; 16];
    for (index, chunk) in hex.as_bytes().chunks(8).enumerate() {
        let word = std::str::from_utf8(chunk)
            .ok()
            .and_then(|part| u32::from_str_radix(part, 16).ok())
            .unwrap_or(0);
        bytes[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    Ipv6Addr::from(bytes).to_string()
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

#[cfg(test)]
fn parse_inet_table(
    path: &Path,
    family: &str,
    proto: &str,
) -> Result<Vec<NetEntry>, NetworkReadError> {
    let mut entries = Vec::new();
    scan_inet_table(path, family, proto, None, |_, entry| {
        if let Some(entry) = entry {
            entries.push(entry);
        }
    })?;
    Ok(entries)
}

fn scan_table_rows(path: &Path, mut observe: impl FnMut(&[u8])) -> Result<(), NetworkReadError> {
    let file = File::open(path).map_err(|error| NetworkReadError::from_io(&error))?;
    let byte_limit = crate::config::MAX_NETWORK_TABLE_BYTES;
    let mut reader = BufReader::new(file.take(byte_limit as u64 + 1));
    let mut line = Vec::new();
    let mut total = 0usize;

    loop {
        line.clear();
        let read = reader
            .read_until(b'\n', &mut line)
            .map_err(|error| NetworkReadError::from_io(&error))?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read);
        if total > byte_limit {
            return Err(NetworkReadError::LimitExceeded);
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        observe(&line);
    }

    Ok(())
}

fn scan_inet_table(
    path: &Path,
    family: &str,
    proto: &str,
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) -> Result<(), NetworkReadError> {
    let mut header = true;
    scan_table_rows(path, |line| {
        if header {
            header = false;
            return;
        }
        let line = String::from_utf8_lossy(line);
        parse_inet_line(&line, family, proto, targets, &mut observe);
    })
}

fn parse_inet_line(
    line: &str,
    family: &str,
    proto: &str,
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) {
    let mut fields = [""; 13];
    let mut count = 0usize;
    for (index, field) in line.split_whitespace().take(13).enumerate() {
        fields[index] = field;
        count += 1;
    }
    if count < 10 {
        return;
    }
    let inode = fields[9].parse().unwrap_or(0);
    if !targets.map_or(true, |targets| targets.contains(&inode)) {
        observe(inode, None);
        return;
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
    let tx_queue = u64::from_str_radix(queues.next().unwrap_or("0"), 16).unwrap_or(0);
    let rx_queue = u64::from_str_radix(queues.next().unwrap_or("0"), 16).unwrap_or(0);
    let mut entry = NetEntry {
        family: family.to_string(),
        sock_type: if proto == "TCP" { "STREAM" } else { "DGRAM" }.to_string(),
        proto: proto.to_string(),
        state,
        local,
        remote,
        queued_rx_bytes: 0,
        queued_tx_bytes: 0,
        tcp_listen_backlog: 0,
        udp_rx_alloc_bytes: 0,
        udp_tx_alloc_bytes: 0,
        drops: None,
        inode,
    };
    if proto == "TCP" {
        if entry.state == "LISTEN" {
            entry.tcp_listen_backlog = rx_queue;
        } else {
            entry.queued_rx_bytes = rx_queue;
            entry.queued_tx_bytes = tx_queue;
        }
    } else if proto == "UDP" {
        entry.udp_rx_alloc_bytes = rx_queue;
        entry.udp_tx_alloc_bytes = tx_queue;
        entry.drops = (count > 12).then(|| fields[12].parse().ok()).flatten();
    }
    observe(inode, Some(entry));
}

#[cfg_attr(not(feature = "fuzzing"), allow(dead_code))]
fn parse_inet_content(
    content: &[u8],
    family: &str,
    proto: &str,
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) {
    let content = String::from_utf8_lossy(content);
    for line in content.lines().skip(1) {
        parse_inet_line(line, family, proto, targets, &mut observe);
    }
}

fn next_net_field_bytes<'a>(rest: &mut &'a [u8]) -> &'a [u8] {
    let start = rest.iter().position(|byte| !byte.is_ascii_whitespace()).unwrap_or(rest.len());
    let tail = &rest[start..];
    let end = tail.iter().position(u8::is_ascii_whitespace).unwrap_or(tail.len());
    *rest = &tail[end..];
    &tail[..end]
}

fn trim_start_bytes(mut value: &[u8]) -> &[u8] {
    while value.first().is_some_and(u8::is_ascii_whitespace) {
        value = &value[1..];
    }
    value
}

fn parse_net_u64(value: &[u8]) -> Option<u64> {
    std::str::from_utf8(value).ok()?.parse().ok()
}

fn parse_net_hex_u64(value: &[u8]) -> Option<u64> {
    u64::from_str_radix(std::str::from_utf8(value).ok()?, 16).ok()
}

fn unix_socket_type(value: &str) -> &'static str {
    match value {
        "0001" => "STREAM",
        "0002" => "DGRAM",
        "0005" => "SEQPACKET",
        _ => "UNKNOWN",
    }
}

fn unix_socket_state(value: &str) -> &'static str {
    match value {
        "01" => "UNCONNECTED",
        "02" => "CONNECTING",
        "03" => "CONNECTED",
        "04" => "DISCONNECTING",
        _ => "UNKNOWN",
    }
}

fn unix_diag_socket_type(value: u8) -> &'static str {
    match value {
        value if value == libc::SOCK_STREAM as u8 => "STREAM",
        value if value == libc::SOCK_DGRAM as u8 => "DGRAM",
        value if value == libc::SOCK_SEQPACKET as u8 => "SEQPACKET",
        _ => "UNKNOWN",
    }
}

fn unix_diag_socket_state(value: u8) -> &'static str {
    match value {
        1 => "CONNECTED",
        7 => "UNCONNECTED",
        10 => "LISTEN",
        _ => "UNKNOWN",
    }
}

fn unix_diag_entry(entry: crate::netlink::UnixDiagEntry) -> NetEntry {
    NetEntry {
        family: "AF_UNIX".to_string(),
        sock_type: unix_diag_socket_type(entry.kind).to_string(),
        proto: "OTHER".to_string(),
        state: unix_diag_socket_state(entry.state).to_string(),
        local: entry.name,
        remote: String::new(),
        queued_rx_bytes: 0,
        queued_tx_bytes: 0,
        tcp_listen_backlog: 0,
        udp_rx_alloc_bytes: 0,
        udp_tx_alloc_bytes: 0,
        drops: None,
        inode: entry.inode,
    }
}

#[cfg(test)]
fn parse_unix_table(path: &Path) -> Result<Vec<NetEntry>, NetworkReadError> {
    let mut entries = Vec::new();
    scan_unix_table(path, None, |_, entry| {
        if let Some(entry) = entry {
            entries.push(entry);
        }
    })?;
    Ok(entries)
}

fn scan_unix_table(
    path: &Path,
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) -> Result<(), NetworkReadError> {
    let mut header = true;
    scan_table_rows(path, |line| {
        if header {
            header = false;
            return;
        }
        parse_unix_line(line, targets, &mut observe);
    })
}

fn parse_unix_line(
    line: &[u8],
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) {
    let mut rest = line;
    let _num = next_net_field_bytes(&mut rest);
    let _ref_count = next_net_field_bytes(&mut rest);
    let _protocol = next_net_field_bytes(&mut rest);
    let flags = match parse_net_hex_u64(next_net_field_bytes(&mut rest)) {
        Some(flags) => flags,
        None => return,
    };
    let sock_type = std::str::from_utf8(next_net_field_bytes(&mut rest))
        .map(unix_socket_type)
        .unwrap_or("UNKNOWN");
    let raw_state = std::str::from_utf8(next_net_field_bytes(&mut rest))
        .map(unix_socket_state)
        .unwrap_or("UNKNOWN");
    let inode = match parse_net_u64(next_net_field_bytes(&mut rest)) {
        Some(inode) => inode,
        None => return,
    };
    if inode == 0 {
        return;
    }
    if !targets.map_or(true, |targets| targets.contains(&inode)) {
        observe(inode, None);
        return;
    }
    let path_name = String::from_utf8_lossy(trim_start_bytes(rest)).into_owned();
    let state = if flags & SO_ACCEPTCON != 0 { "LISTEN" } else { raw_state };
    observe(
        inode,
        Some(NetEntry {
            family: "AF_UNIX".to_string(),
            sock_type: sock_type.to_string(),
            proto: "OTHER".to_string(),
            state: state.to_string(),
            local: path_name,
            remote: String::new(),
            queued_rx_bytes: 0,
            queued_tx_bytes: 0,
            tcp_listen_backlog: 0,
            udp_rx_alloc_bytes: 0,
            udp_tx_alloc_bytes: 0,
            drops: None,
            inode,
        }),
    );
}

#[cfg_attr(not(feature = "fuzzing"), allow(dead_code))]
fn parse_unix_content(
    content: &[u8],
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) {
    for line in content.split(|byte| *byte == b'\n').skip(1) {
        parse_unix_line(line, targets, &mut observe);
    }
}

#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_parse_inet(content: &[u8], family: &str, proto: &str) {
    parse_inet_content(content, family, proto, None, |_, _| {});
}

#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_parse_unix(content: &[u8]) {
    parse_unix_content(content, None, |_, _| {});
}

fn socket_ip(local: &str, family: &str) -> Option<IpAddr> {
    if family == "AF_INET" {
        let (address, _) = local.rsplit_once(':')?;
        return address.parse::<Ipv4Addr>().ok().map(IpAddr::V4);
    }
    if family == "AF_INET6" {
        let rest = local.strip_prefix('[')?;
        let (address, _) = rest.split_once("]:")?;
        return address.parse::<Ipv6Addr>().ok().map(IpAddr::V6);
    }
    None
}

fn classify_interface(ip: IpAddr, routed_name: Option<String>) -> String {
    match ip {
        IpAddr::V4(ip) => {
            if ip.is_loopback() {
                "lo".to_string()
            } else if ip.is_unspecified() || ip.is_multicast() || ip.is_link_local() {
                "unknown".to_string()
            } else {
                routed_name.unwrap_or_else(|| "unknown".to_string())
            }
        }
        IpAddr::V6(ip) => {
            if let Some(ip) = ip.to_ipv4_mapped() {
                return classify_interface(IpAddr::V4(ip), routed_name);
            }
            if ip.is_loopback() {
                "lo".to_string()
            } else if ip.is_unspecified()
                || ip.is_multicast()
                || (ip.segments()[0] & 0xffc0) == 0xfe80
            {
                "unknown".to_string()
            } else {
                routed_name.unwrap_or_else(|| "unknown".to_string())
            }
        }
    }
}

fn ipv6_network_addr(hex: &str) -> Option<Ipv6Addr> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let part = std::str::from_utf8(chunk).ok()?;
        bytes[index] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(Ipv6Addr::from(bytes))
}

#[derive(Debug, Clone)]
struct Ipv4Route {
    destination: u32,
    mask: u32,
    metric: u32,
    name: String,
}

#[derive(Debug, Clone)]
struct Ipv6Route {
    destination: u128,
    prefix: u8,
    metric: u32,
    name: String,
}

#[derive(Debug, Default)]
struct RouteCache {
    ipv4: Option<Vec<Ipv4Route>>,
    ipv6: Option<Vec<Ipv6Route>>,
    ipv4_lookups: HashMap<u32, Option<String>>,
    ipv6_lookups: HashMap<u128, Option<String>>,
    interfaces: HashMap<u32, Option<String>>,
}

impl RouteCache {
    fn interface(&mut self, pid: &str, ip: IpAddr) -> Option<String> {
        match ip {
            IpAddr::V4(ip) => {
                let address = u32::from(ip);
                if let Some(cached) = self.ipv4_lookups.get(&address) {
                    return cached.clone();
                }
                if self.ipv4.is_none() {
                    self.ipv4 = Some(read_ipv4_routes(pid));
                }
                let name = self
                    .ipv4
                    .as_ref()
                    .into_iter()
                    .flatten()
                    .filter(|route| address & route.mask == route.destination & route.mask)
                    .min_by_key(|route| (std::cmp::Reverse(route.mask.count_ones()), route.metric))
                    .map(|route| route.name.clone());
                self.ipv4_lookups.insert(address, name.clone());
                name
            }
            IpAddr::V6(ip) => {
                let address = u128::from(ip);
                if let Some(cached) = self.ipv6_lookups.get(&address) {
                    return cached.clone();
                }
                if self.ipv6.is_none() {
                    self.ipv6 = Some(read_ipv6_routes(pid));
                }
                let name = self
                    .ipv6
                    .as_ref()
                    .into_iter()
                    .flatten()
                    .filter(|route| {
                        let mask =
                            if route.prefix == 0 { 0 } else { u128::MAX << (128 - route.prefix) };
                        address & mask == route.destination & mask
                    })
                    .min_by_key(|route| (std::cmp::Reverse(route.prefix), route.metric))
                    .map(|route| route.name.clone());
                self.ipv6_lookups.insert(address, name.clone());
                name
            }
        }
    }

    fn interface_name(&mut self, if_index: u32) -> Option<String> {
        if let Some(cached) = self.interfaces.get(&if_index) {
            return cached.clone();
        }
        let name = interface_name(if_index);
        self.interfaces.insert(if_index, name.clone());
        name
    }
}

fn first_fields<const N: usize>(line: &str) -> Option<[&str; N]> {
    let mut fields = [""; N];
    let mut count = 0usize;
    for field in line.split_whitespace() {
        if count == N {
            break;
        }
        fields[count] = field;
        count += 1;
    }
    (count == N).then_some(fields)
}

fn read_ipv4_routes(pid: &str) -> Vec<Ipv4Route> {
    let path = proc_root().join(pid).join("net/route");
    let Ok(content) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut routes = Vec::new();
    for line in content.lines().skip(1) {
        let Some(fields) = first_fields::<8>(line) else {
            continue;
        };
        let flags = u32::from_str_radix(fields[3], 16).unwrap_or(0);
        if flags & 0x1 == 0 {
            continue;
        }
        let destination = u32::from_str_radix(fields[1], 16).unwrap_or(0);
        let destination = u32::from(Ipv4Addr::from(destination.to_le_bytes()));
        let mask = u32::from_str_radix(fields[7], 16).unwrap_or(0);
        let mask = u32::from(Ipv4Addr::from(mask.to_le_bytes()));
        routes.push(Ipv4Route {
            destination,
            mask,
            metric: fields[6].parse().unwrap_or(u32::MAX),
            name: fields[0].to_string(),
        });
    }
    routes
}

fn read_ipv6_routes(pid: &str) -> Vec<Ipv6Route> {
    let path = proc_root().join(pid).join("net/ipv6_route");
    let Ok(content) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut routes = Vec::new();
    for line in content.lines() {
        let Some(fields) = first_fields::<10>(line) else {
            continue;
        };
        let flags = u32::from_str_radix(fields[8], 16).unwrap_or(0);
        if flags & 0x1 == 0 {
            continue;
        }
        let Some(destination) = ipv6_network_addr(fields[0]).map(u128::from) else {
            continue;
        };
        let prefix = u8::from_str_radix(fields[1], 16).unwrap_or(u8::MAX);
        if prefix > 128 {
            continue;
        }
        routes.push(Ipv6Route {
            destination,
            prefix,
            metric: u32::from_str_radix(fields[5], 16).unwrap_or(u32::MAX),
            name: fields[9].to_string(),
        });
    }
    routes
}

#[cfg(test)]
fn route_interface(pid: &str, ip: IpAddr) -> Option<String> {
    RouteCache::default().interface(pid, ip)
}

fn normalized_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(ip)),
        ip => ip,
    }
}

fn route_ip_for_socket(local: &str, remote: &str, family: &str, state: &str) -> Option<IpAddr> {
    let local_ip = socket_ip(local, family).map(normalized_ip);
    let remote_ip = socket_ip(remote, family).map(normalized_ip);
    let use_remote = state != "LISTEN" && remote_ip.is_some_and(|ip| !ip.is_unspecified());
    if use_remote {
        remote_ip
    } else {
        local_ip
    }
}

fn inferred_interface(
    pid: &str,
    local: &str,
    remote: &str,
    family: &str,
    state: &str,
    routes: &mut RouteCache,
) -> String {
    match route_ip_for_socket(local, remote, family, state) {
        Some(ip) => classify_interface(ip, routes.interface(pid, ip)),
        None => "unknown".to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FdSocketScan {
    sockets: Vec<(u32, u64)>,
    available: bool,
    complete: bool,
    truncated: bool,
    error: Option<NetworkReadError>,
}

fn socket_inodes(pid: &str) -> FdSocketScan {
    let fd_path = proc_root().join(pid).join("fd");
    let entries = match std::fs::read_dir(&fd_path) {
        Ok(entries) => entries,
        Err(error) => {
            return FdSocketScan {
                sockets: Vec::new(),
                available: false,
                complete: false,
                truncated: false,
                error: Some(NetworkReadError::from_io(&error)),
            }
        }
    };

    let mut candidates = BinaryHeap::with_capacity(crate::config::MAX_SOCKET_FD_SCAN + 1);
    let mut total = 0usize;
    let mut complete = true;
    let mut first_error = None;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                complete = false;
                first_error.get_or_insert_with(|| NetworkReadError::from_io(&error));
                continue;
            }
        };
        let fd: u32 = match entry.file_name().to_str().and_then(|n| n.parse().ok()) {
            Some(fd) => fd,
            None => continue,
        };
        total = total.saturating_add(1);
        let candidate = (fd, entry.path());
        if candidates.len() < crate::config::MAX_SOCKET_FD_SCAN {
            candidates.push(candidate);
        } else if let Some(mut largest) = candidates.peek_mut() {
            if candidate.0 < largest.0 {
                *largest = candidate;
            }
        }
    }
    let truncated = total > crate::config::MAX_SOCKET_FD_SCAN;
    if truncated {
        complete = false;
        first_error.get_or_insert(NetworkReadError::LimitExceeded);
    }
    let mut candidates = candidates.into_vec();
    candidates.sort_unstable_by_key(|(fd, _)| *fd);

    let mut out = Vec::new();
    for (fd, path) in candidates {
        let target_path = match std::fs::read_link(path) {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                complete = false;
                first_error.get_or_insert_with(|| NetworkReadError::from_io(&error));
                continue;
            }
        };
        let target = target_path.to_string_lossy();
        if let Some(rest) = target.strip_prefix("socket:[") {
            if let Some(inode) = rest.strip_suffix(']').and_then(|s| s.parse().ok()) {
                out.push((fd, inode));
            }
        }
    }
    FdSocketScan { sockets: out, available: true, complete, truncated, error: first_error }
}

const TABLE_NAMES: [&str; 5] = ["tcp", "tcp6", "udp", "udp6", "unix"];

struct TableIndexBuilder<'a> {
    target_inodes: Option<&'a HashSet<u64>>,
    observations: HashMap<u64, (u32, u8)>,
    entries: HashMap<u64, NetEntry>,
    background_observations: usize,
    observation_limit_tables: u8,
}

impl<'a> TableIndexBuilder<'a> {
    fn new(target_inodes: Option<&'a HashSet<u64>>) -> Self {
        Self {
            target_inodes,
            observations: HashMap::new(),
            entries: HashMap::new(),
            background_observations: 0,
            observation_limit_tables: 0,
        }
    }

    fn wanted(&self, inode: u64) -> bool {
        self.target_inodes.map_or(true, |targets| targets.contains(&inode))
    }

    fn record_observation(&mut self, table: usize, inode: u64) {
        let observation = self.observations.entry(inode).or_insert((0, 0));
        observation.0 = observation.0.saturating_add(1);
        observation.1 |= 1u8 << table;
    }

    fn observe(&mut self, table: usize, inode: u64, entry: Option<NetEntry>) {
        let wanted = self.wanted(inode);
        if wanted && self.target_inodes.is_some() {
            self.record_observation(table, inode);
            if let Some(entry) = entry {
                self.entries.entry(inode).or_insert(entry);
            }
            return;
        }

        if let Some(observation) = self.observations.get_mut(&inode) {
            observation.0 = observation.0.saturating_add(1);
            observation.1 |= 1u8 << table;
            return;
        }

        if self.background_observations < crate::config::MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS {
            self.background_observations += 1;
            self.record_observation(table, inode);
            if wanted {
                if let Some(entry) = entry {
                    self.entries.entry(inode).or_insert(entry);
                }
            }
        } else {
            self.observation_limit_tables |= 1u8 << table;
        }
    }

    fn finish(self, errors: &mut Vec<NetworkTableError>) -> HashMap<u64, NetEntry> {
        for (table, name) in TABLE_NAMES.iter().copied().enumerate() {
            if self.observation_limit_tables & (1u8 << table) == 0 {
                continue;
            }
            let error = NetworkTableError { table: name, error: NetworkReadError::LimitExceeded };
            if !errors.contains(&error) {
                errors.push(error);
            }
        }

        for (count, owners) in self.observations.values() {
            if *count < 2 {
                continue;
            }
            for (table, name) in TABLE_NAMES.iter().copied().enumerate() {
                if owners & (1u8 << table) == 0 {
                    continue;
                }
                let error = NetworkTableError { table: name, error: NetworkReadError::InvalidData };
                if !errors.contains(&error) {
                    errors.push(error);
                }
            }
        }

        self.entries
            .into_iter()
            .filter(|(inode, _)| self.observations.get(inode).is_some_and(|(count, _)| *count == 1))
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn use_proc_unix_table() -> bool {
    matches!(
        std::env::var("PROCPRISM_PROC_DIR"),
        Ok(value) if !value.is_empty() && value != "/proc"
    )
}

#[cfg(not(target_os = "linux"))]
fn use_proc_unix_table() -> bool {
    true
}

fn load_unix_table(
    pid: &str,
    net_dir: &Path,
    targets: Option<&HashSet<u64>>,
    mut observe: impl FnMut(u64, Option<NetEntry>),
) -> Option<NetworkTableError> {
    if use_proc_unix_table() {
        return scan_unix_table(&net_dir.join("unix"), targets, observe)
            .err()
            .map(|error| NetworkTableError { table: "unix", error });
    }
    if !crate::netlink::available_for(pid) {
        let error = std::io::Error::new(
            std::io::ErrorKind::NotConnected,
            "Unix sock_diag is unavailable for the target network namespace",
        );
        return Some(NetworkTableError { table: "unix", error: NetworkReadError::from_io(&error) });
    }
    match crate::netlink::unix_entries() {
        Ok(entries) => {
            for entry in entries {
                let inode = entry.inode;
                let wanted = targets.map_or(true, |targets| targets.contains(&inode));
                observe(inode, wanted.then(|| unix_diag_entry(entry)));
            }
            None
        }
        Err(error) => {
            Some(NetworkTableError { table: "unix", error: NetworkReadError::from_io(&error) })
        }
    }
}

fn load_table_index_filtered(
    pid: &str,
    net_dir: &Path,
    targets: Option<&HashSet<u64>>,
) -> (HashMap<u64, NetEntry>, Vec<NetworkTableError>) {
    let mut table_errors = Vec::new();
    let mut builder = TableIndexBuilder::new(targets);

    for (table, file, family, proto) in [
        (0, "tcp", "AF_INET", "TCP"),
        (1, "tcp6", "AF_INET6", "TCP"),
        (2, "udp", "AF_INET", "UDP"),
        (3, "udp6", "AF_INET6", "UDP"),
    ] {
        let result =
            scan_inet_table(&net_dir.join(file), family, proto, targets, |inode, entry| {
                builder.observe(table, inode, entry);
            });
        if let Err(error) = result {
            table_errors.push(NetworkTableError { table: file, error });
        }
    }

    if let Some(error) = load_unix_table(pid, net_dir, targets, |inode, entry| {
        builder.observe(4, inode, entry);
    }) {
        table_errors.push(error);
    }

    let index = builder.finish(&mut table_errors);
    (index, table_errors)
}

#[cfg(test)]
fn load_table_index(pid: &str, net_dir: &Path) -> (HashMap<u64, NetEntry>, Vec<NetworkTableError>) {
    load_table_index_filtered(pid, net_dir, None)
}

#[cfg(target_os = "linux")]
fn interface_name(if_index: u32) -> Option<String> {
    let mut buffer = [0 as libc::c_char; libc::IF_NAMESIZE];
    let result = unsafe { libc::if_indextoname(if_index, buffer.as_mut_ptr()) };
    if result.is_null() {
        None
    } else {
        Some(unsafe { std::ffi::CStr::from_ptr(result) }.to_string_lossy().into_owned())
    }
}

#[cfg(not(target_os = "linux"))]
fn interface_name(_if_index: u32) -> Option<String> {
    None
}

fn add_netdev(netdevs: &mut Vec<(String, usize)>, name: String) -> bool {
    if let Some(slot) = netdevs.iter_mut().find(|(existing, _)| *existing == name) {
        slot.1 += 1;
        true
    } else if netdevs.len() < crate::config::MAX_NETWORK_DEVICES {
        netdevs.push((name, 1));
        true
    } else {
        false
    }
}

const MAX_INVENTORY_ATTEMPTS: usize = 3;

fn same_table_entry(left: &NetEntry, right: &NetEntry) -> bool {
    left.inode == right.inode
        && left.family == right.family
        && left.sock_type == right.sock_type
        && left.proto == right.proto
        && left.local == right.local
        && left.remote == right.remote
}

fn same_table_errors(left: &[NetworkTableError], right: &[NetworkTableError]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut left: Vec<&NetworkTableError> = left.iter().collect();
    let mut right: Vec<&NetworkTableError> = right.iter().collect();
    left.sort_by_key(|entry| entry.table);
    right.sort_by_key(|entry| entry.table);
    left == right
}

fn table_observations_match(
    first: &HashMap<u64, NetEntry>,
    first_errors: &[NetworkTableError],
    second: &HashMap<u64, NetEntry>,
    second_errors: &[NetworkTableError],
) -> bool {
    first.len() == second.len()
        && same_table_errors(first_errors, second_errors)
        && first.iter().all(|(inode, entry)| {
            second.get(inode).is_some_and(|other| same_table_entry(entry, other))
        })
}

fn required_families(
    fd_sockets: &[(u32, u64)],
    index: &HashMap<u64, NetEntry>,
) -> (bool, bool, bool, bool) {
    let mut tcp_ipv4 = false;
    let mut tcp_ipv6 = false;
    let mut udp_ipv4 = false;
    let mut udp_ipv6 = false;
    for (_, inode) in fd_sockets {
        let Some(entry) = index.get(inode) else {
            return (true, true, true, true);
        };
        match (entry.proto.as_str(), entry.family.as_str()) {
            ("TCP", "AF_INET") => tcp_ipv4 = true,
            ("TCP", "AF_INET6") => tcp_ipv6 = true,
            ("UDP", "AF_INET") => udp_ipv4 = true,
            ("UDP", "AF_INET6") => udp_ipv6 = true,
            _ => {}
        }
    }
    (tcp_ipv4, tcp_ipv6, udp_ipv4, udp_ipv6)
}

fn add_top_talker(talkers: &mut Vec<TopTalker>, socket: &SocketInfo, total_bytes: u64) {
    if talkers.len() == MAX_TOP_TALKERS {
        if talkers.last().is_some_and(|talker| total_bytes <= talker.total_bytes) {
            return;
        }
        talkers.pop();
    }
    let position =
        talkers.iter().position(|talker| total_bytes > talker.total_bytes).unwrap_or(talkers.len());
    talkers.insert(
        position,
        TopTalker {
            rank: 0,
            fd: socket.fd,
            proto: socket.proto.clone(),
            family: socket.family.clone(),
            rx_bytes: socket.rx_bytes,
            tx_bytes: socket.tx_bytes,
            total_bytes,
        },
    );
}

struct CollectionAttempt {
    sockets: Vec<SocketInfo>,
    brief: NetworkBrief,
    stable: bool,
}

fn collect_attempt(pid: &str, attempt: usize, probe: &mut impl FnMut(usize)) -> CollectionAttempt {
    let net_dir = proc_root().join(pid).join("net");
    let fd_before = socket_inodes(pid);
    probe(attempt);
    let target_inodes: HashSet<u64> = fd_before.sockets.iter().map(|(_, inode)| *inode).collect();
    let (index, table_errors) = load_table_index_filtered(pid, &net_dir, Some(&target_inodes));
    let (second_index, second_errors) =
        load_table_index_filtered(pid, &net_dir, Some(&target_inodes));
    let tables_stable =
        table_observations_match(&index, &table_errors, &second_index, &second_errors);

    let (need_ipv4, need_ipv6, _, _) = required_families(&fd_before.sockets, &index);
    let need_netlink =
        crate::netlink::available_for(pid) && (need_ipv4 || need_ipv6) && fd_before.complete;
    let tcp_diag = if need_netlink { crate::netlink::tcp_stats().ok() } else { None };
    let tcp_diag_complete = if need_netlink {
        tcp_diag.as_ref().is_some_and(|diag| diag.complete_for(need_ipv4, need_ipv6))
    } else {
        true
    };

    let fd_scan = socket_inodes(pid);
    let stable = fd_before == fd_scan && tables_stable;
    let FdSocketScan {
        sockets: fd_inodes,
        available: fd_scan_available,
        complete: fd_scan_complete,
        truncated: socket_scan_truncated,
        error: fd_scan_error,
    } = fd_scan;
    let (tcp_ipv4_required, tcp_ipv6_required, udp_ipv4_required, udp_ipv6_required) =
        required_families(&fd_inodes, &index);
    let any_udp = udp_ipv4_required || udp_ipv6_required;
    let udp_tables_complete = if any_udp {
        (!udp_ipv4_required || !table_errors.iter().any(|entry| entry.table == "udp"))
            && (!udp_ipv6_required || !table_errors.iter().any(|entry| entry.table == "udp6"))
    } else {
        !table_errors.iter().any(|entry| entry.table == "udp" || entry.table == "udp6")
    };
    let drops_complete = fd_scan_complete && udp_tables_complete;

    let mut brief = NetworkBrief {
        fd_scan_available,
        fd_scan_complete,
        socket_scan_truncated,
        inventory_stable: stable,
        inventory_error: fd_scan_error,
        table_errors,
        tcp_ipv4_required,
        tcp_ipv6_required,
        udp_ipv4_required,
        udp_ipv6_required,
        drops_complete,
        ..Default::default()
    };
    brief.inventory_complete = stable
        && brief.fd_scan_available
        && brief.fd_scan_complete
        && brief.table_errors.is_empty();
    let mut tcp_counters_complete = brief.tcp_counts_complete();

    let socket_details_truncated = fd_inodes.len() > crate::config::MAX_SOCKET_DETAILS;
    let mut sockets = Vec::with_capacity(fd_inodes.len().min(crate::config::MAX_SOCKET_DETAILS));
    let mut seen_inodes = HashSet::new();
    let mut netdevs = Vec::new();
    let mut net_devices_truncated = false;
    let mut talkers = Vec::new();
    let mut routes = RouteCache::default();
    let mut any_tcp_lifetime = false;

    for (fd, inode) in fd_inodes {
        brief.socket_fds += 1;
        let unique = seen_inodes.insert(inode);
        if unique {
            brief.sockets_total += 1;
        }
        let entry = index.get(&inode);
        let (family, sock_type, proto, state, local, remote) = match entry {
            Some(entry) => (
                entry.family.clone(),
                entry.sock_type.clone(),
                entry.proto.clone(),
                entry.state.clone(),
                entry.local.clone(),
                entry.remote.clone(),
            ),
            None => (
                "UNKNOWN".to_string(),
                "UNKNOWN".to_string(),
                "OTHER".to_string(),
                "UNKNOWN".to_string(),
                "unknown".to_string(),
                "unknown".to_string(),
            ),
        };

        let diag = if proto == "TCP" {
            tcp_diag.as_ref().and_then(|stats| stats.stats.get(&inode))
        } else {
            None
        };
        let traffic_source = if diag.is_some() {
            TrafficSource::TcpLifetime
        } else {
            match entry {
                Some(entry) if entry.proto == "TCP" => TrafficSource::Queue,
                Some(entry) if entry.proto == "UDP" => TrafficSource::UdpSocketMemory,
                _ => TrafficSource::Unavailable,
            }
        };
        let socket = SocketInfo {
            fd,
            inode,
            if_index: diag.map(|diag| diag.if_index).unwrap_or(0),
            family,
            sock_type,
            state,
            proto,
            traffic_source,
            rx_packets: diag.map(|diag| diag.rx_packets).unwrap_or(0),
            rx_bytes: diag.map(|diag| diag.rx_bytes).unwrap_or(0),
            tx_packets: diag.map(|diag| diag.tx_packets).unwrap_or(0),
            tx_bytes: diag.map(|diag| diag.tx_bytes).unwrap_or(0),
            tcp_retransmits: diag.map(|diag| diag.retransmits).unwrap_or(0),
            queued_rx_bytes: entry.map_or(0, |entry| entry.queued_rx_bytes),
            queued_tx_bytes: entry.map_or(0, |entry| entry.queued_tx_bytes),
            tcp_listen_backlog: entry.map_or(0, |entry| entry.tcp_listen_backlog),
            udp_rx_alloc_bytes: entry.map_or(0, |entry| entry.udp_rx_alloc_bytes),
            udp_tx_alloc_bytes: entry.map_or(0, |entry| entry.udp_tx_alloc_bytes),
            drops: entry.and_then(|entry| entry.drops),
            local,
            remote,
            ..Default::default()
        };

        if unique {
            match socket.proto.as_str() {
                "TCP" => brief.tcp_count += 1,
                "UDP" => brief.udp_count += 1,
                _ if socket.family == "AF_UNIX" => brief.unix_count += 1,
                _ => brief.other_count += 1,
            }

            if socket.traffic_source == TrafficSource::TcpLifetime {
                any_tcp_lifetime = true;
                brief.rx_packets = brief.rx_packets.saturating_add(socket.rx_packets);
                brief.tx_packets = brief.tx_packets.saturating_add(socket.tx_packets);
                brief.rx_bytes = brief.rx_bytes.saturating_add(socket.rx_bytes);
                brief.tx_bytes = brief.tx_bytes.saturating_add(socket.tx_bytes);
                brief.tcp_retransmits =
                    brief.tcp_retransmits.saturating_add(socket.tcp_retransmits);
                let total_bytes = socket.rx_bytes.saturating_add(socket.tx_bytes);
                if total_bytes > 0 {
                    add_top_talker(&mut talkers, &socket, total_bytes);
                }
            }

            match socket.proto.as_str() {
                "TCP" => {
                    brief.tcp_queue_rx_bytes =
                        brief.tcp_queue_rx_bytes.saturating_add(socket.queued_rx_bytes);
                    brief.tcp_queue_tx_bytes =
                        brief.tcp_queue_tx_bytes.saturating_add(socket.queued_tx_bytes);
                    brief.tcp_listen_backlog =
                        brief.tcp_listen_backlog.saturating_add(socket.tcp_listen_backlog);
                }
                "UDP" => {
                    brief.udp_rx_alloc_bytes =
                        brief.udp_rx_alloc_bytes.saturating_add(socket.udp_rx_alloc_bytes);
                    brief.udp_tx_alloc_bytes =
                        brief.udp_tx_alloc_bytes.saturating_add(socket.udp_tx_alloc_bytes);
                    match socket.drops {
                        Some(drops) => brief.drops = brief.drops.saturating_add(drops),
                        None => brief.drops_complete = false,
                    }
                }
                _ => {}
            }

            if socket.proto == "TCP" && socket.traffic_source != TrafficSource::TcpLifetime {
                tcp_counters_complete = false;
            }

            if socket.family == "AF_INET" || socket.family == "AF_INET6" {
                let device = if socket.if_index != 0 {
                    routes.interface_name(socket.if_index)
                } else {
                    None
                }
                .unwrap_or_else(|| {
                    inferred_interface(
                        pid,
                        &socket.local,
                        &socket.remote,
                        &socket.family,
                        &socket.state,
                        &mut routes,
                    )
                });
                net_devices_truncated |= !add_netdev(&mut netdevs, device);
            }
        }

        if sockets.len() < crate::config::MAX_SOCKET_DETAILS {
            sockets.push(socket);
        }
    }
    brief.socket_details_truncated = socket_details_truncated;
    brief.net_devices_truncated = net_devices_truncated;

    for (index, talker) in talkers.iter_mut().enumerate() {
        talker.rank = index + 1;
    }
    brief.tcp_counters_complete = tcp_counters_complete && tcp_diag_complete;
    brief.rate_scope = if any_tcp_lifetime {
        NetworkRateScope::TcpLifetime
    } else {
        NetworkRateScope::Unavailable
    };
    brief.net_devices = netdevs;
    brief.top_talkers = talkers;

    CollectionAttempt { sockets, brief, stable }
}

fn collect_with_probe(pid: &str, mut probe: impl FnMut(usize)) -> (Vec<SocketInfo>, NetworkBrief) {
    let mut fallback = None;
    for attempt in 0..MAX_INVENTORY_ATTEMPTS {
        let result = collect_attempt(pid, attempt, &mut probe);
        if result.stable {
            return (result.sockets, result.brief);
        }
        fallback = Some(result);
    }

    let mut result = fallback.expect("at least one inventory attempt");
    result.brief.inventory_stable = false;
    result.brief.inventory_complete = false;
    result.brief.tcp_counters_complete = false;
    result.brief.drops_complete = false;
    for socket in &mut result.sockets {
        socket.rates_valid = false;
    }
    (result.sockets, result.brief)
}

pub fn collect(pid: &str) -> (Vec<SocketInfo>, NetworkBrief) {
    collect_with_probe(pid, |_| {})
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

    fn test_net_entry(inode: u64) -> NetEntry {
        NetEntry {
            family: "AF_INET".to_string(),
            sock_type: "STREAM".to_string(),
            proto: "TCP".to_string(),
            state: "LISTEN".to_string(),
            local: "127.0.0.1:8080".to_string(),
            remote: "0.0.0.0:0".to_string(),
            queued_rx_bytes: 0,
            queued_tx_bytes: 0,
            tcp_listen_backlog: 0,
            udp_rx_alloc_bytes: 0,
            udp_tx_alloc_bytes: 0,
            drops: None,
            inode,
        }
    }

    #[test]
    fn parses_ipv4_little_endian() {
        assert_eq!(parse_ipv4("0100007F"), "127.0.0.1");
        assert_eq!(parse_addr("0100007F:1F90", "AF_INET"), "127.0.0.1:8080");
    }

    #[test]
    fn infers_only_safe_interface_names() {
        let eth0 = Some("eth0".to_string());
        assert_eq!(classify_interface("127.0.0.1".parse().unwrap(), eth0.clone()), "lo");
        assert_eq!(classify_interface("::1".parse().unwrap(), eth0.clone()), "lo");
        assert_eq!(classify_interface("0.0.0.0".parse().unwrap(), eth0.clone()), "unknown");
        assert_eq!(classify_interface("::".parse().unwrap(), eth0.clone()), "unknown");
        assert_eq!(classify_interface("192.0.2.1".parse().unwrap(), eth0.clone()), "eth0");
        assert_eq!(classify_interface("192.0.2.1".parse().unwrap(), None), "unknown");
    }

    #[test]
    fn parses_ipv6_words_in_kernel_order() {
        assert_eq!(parse_ipv6("00000000000000000000000001000000"), "::1");
        assert_eq!(parse_addr("00000000000000000000000001000000:0019", "AF_INET6"), "[::1]:25");
        assert_eq!(
            ipv6_network_addr("20010DB8000000000000000000000001"),
            Some("2001:db8::1".parse().unwrap())
        );
    }

    #[test]
    fn parses_tcp_states() {
        assert_eq!(tcp_state("0A"), "LISTEN");
        assert_eq!(tcp_state("01"), "ESTABLISHED");
        assert_eq!(tcp_state("FF"), "UNKNOWN");
    }

    #[test]
    fn parses_unix_socket_types_and_states() {
        assert_eq!(unix_socket_type("0001"), "STREAM");
        assert_eq!(unix_socket_type("0002"), "DGRAM");
        assert_eq!(unix_socket_type("0005"), "SEQPACKET");
        assert_eq!(unix_socket_state("01"), "UNCONNECTED");
        assert_eq!(unix_socket_state("03"), "CONNECTED");
    }

    #[test]
    fn parses_udp6_drops_in_decimal() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("udp6");
        write(
            &path,
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n   0: 00000000000000000000000000000000:14E9 00000000000000000000000000000000:0000 07 00000000:00000040 00:00000000 00000000 1000 0 5252 2 0000000000000000 42\n",
        );
        let entries = parse_inet_table(&path, "AF_INET6", "UDP").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].drops, Some(42));
        assert_eq!(entries[0].udp_rx_alloc_bytes, 64);
        assert_eq!(entries[0].udp_tx_alloc_bytes, 0);
    }

    #[test]
    fn unix_table_survives_non_utf8_paths_and_uses_listener_flags() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("unix");
        let mut content = b"Num       RefCount Protocol Flags    Type St Inode Path\n".to_vec();
        content.extend_from_slice(
            b"0000000000000000: 00000002 00000000 00000000 0001 01 777 /tmp/\xff.sock\n",
        );
        content.extend_from_slice(
            b"0000000000000000: 00000002 00000000 00010000 0001 01 888 /tmp/listener.sock\n",
        );
        fs::write(&path, content).unwrap();

        let entries = parse_unix_table(&path).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].local, "/tmp/\u{fffd}.sock");
        assert_eq!(entries[0].state, "UNCONNECTED");
        assert_eq!(entries[1].local, "/tmp/listener.sock");
        assert_eq!(entries[1].state, "LISTEN");
    }

    #[test]
    fn classifies_ipv4_mapped_ipv6_addresses_as_ipv4() {
        let eth0 = Some("eth0".to_string());
        assert_eq!(classify_interface("::ffff:127.0.0.1".parse().unwrap(), eth0.clone()), "lo");
        assert_eq!(classify_interface("::ffff:192.0.2.1".parse().unwrap(), eth0.clone()), "eth0");
        assert_eq!(classify_interface("::ffff:192.0.2.1".parse().unwrap(), None), "unknown");
    }

    #[test]
    fn keeps_all_observed_network_devices() {
        let mut devices = Vec::new();
        for index in 0..9 {
            add_netdev(&mut devices, format!("eth{index}"));
        }
        add_netdev(&mut devices, "eth0".to_string());
        assert_eq!(devices.len(), 9);
        assert_eq!(devices[0], ("eth0".to_string(), 2));
    }

    #[test]
    fn missing_udp_drop_fields_are_reported_as_incomplete() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/udp"),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000 1000 0 5252\n",
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[5252]", root.join("321/fd/4")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());
        let (_, brief) = collect("321");
        std::env::remove_var("PROCPRISM_PROC_DIR");

        assert_eq!(brief.drops, 0);
        assert!(!brief.drops_complete);
    }

    #[test]
    fn route_lookup_uses_target_network_namespace_tables() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/route"),
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
             eth0\t00000000\t00000000\t0001\t0\t0\t100\t00000000\n\
             eth1\t0000A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n",
        );
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());
        let lan = route_interface("321", "192.168.0.5".parse().unwrap());
        let external = route_interface("321", "198.51.100.1".parse().unwrap());
        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(lan, Some("eth1".to_string()));
        assert_eq!(external, Some("eth0".to_string()));
    }

    #[test]
    fn collects_socket_details_from_fake_proc() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/tcp"),
            "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000001 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
        );
        write(
            &root.join("321/net/udp"),
            "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n   0: 00000000:14E9 00000000:0000 07 00000010:00000020 00:00000000 00000000 1000 0 5252 2 0000000000000000 19989\n",
        );
        write(&root.join("321/net/tcp6"), "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n");
        write(&root.join("321/net/udp6"), "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n");
        write(
            &root.join("321/net/unix"),
            "Num       RefCount Protocol Flags    Type St Inode Path\n0000000000000000: 00000002 00000000 00010000 0001 01 6262 /tmp/test.sock\n",
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::os::unix::fs::symlink("socket:[5252]", root.join("321/fd/4")).unwrap();
        std::os::unix::fs::symlink("socket:[6262]", root.join("321/fd/5")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (sockets, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(brief.sockets_total, 3);
        assert_eq!(brief.socket_fds, 3);
        assert!(brief.inventory_complete);
        assert!(brief.fd_scan_complete);
        assert!(brief.table_errors.is_empty());
        assert_eq!(brief.tcp_count, 1);
        assert_eq!(brief.udp_count, 1);
        assert_eq!(brief.unix_count, 1);
        assert_eq!(sockets[0].local, "127.0.0.1:8080");
        assert_eq!(sockets[0].state, "LISTEN");
        assert_eq!(sockets[0].tcp_listen_backlog, 1);
        assert_eq!(sockets[0].queued_rx_bytes, 0);
        assert_eq!(brief.tcp_queue_rx_bytes, 0);
        assert_eq!(brief.tcp_listen_backlog, 1);
        assert_eq!(sockets[1].udp_rx_alloc_bytes, 32);
        assert_eq!(sockets[1].udp_tx_alloc_bytes, 16);
        assert_eq!(sockets[1].drops, Some(19989));
        assert_eq!(sockets[1].traffic_source, TrafficSource::UdpSocketMemory);
        assert_eq!(sockets[2].family, "AF_UNIX");
        assert_eq!(sockets[2].state, "LISTEN");
        assert_eq!(brief.drops, 19989);
        assert!(brief.drops_complete);
        assert_eq!(brief.udp_rx_alloc_bytes, 32);
        assert_eq!(brief.udp_tx_alloc_bytes, 16);
        assert_eq!(brief.net_devices, vec![("lo".to_string(), 1), ("unknown".to_string(), 1)]);
    }

    #[test]
    fn unknown_socket_uses_other_bucket_without_fake_endpoints() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[9999]", root.join("321/fd/3")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (sockets, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(sockets.len(), 1);
        assert_eq!(sockets[0].family, "UNKNOWN");
        assert_eq!(sockets[0].proto, "OTHER");
        assert_eq!(sockets[0].local, "unknown");
        assert_eq!(sockets[0].remote, "unknown");
        assert!(!sockets[0].local.contains("0.0.0.0"));
        assert_eq!(brief.sockets_total, 1);
        assert_eq!(brief.tcp_count, 0);
        assert_eq!(brief.udp_count, 0);
        assert_eq!(brief.unix_count, 0);
        assert_eq!(brief.other_count, 1);
        assert!(brief.inventory_complete);
        assert!(brief.inventory_stable);
    }

    #[test]
    fn changing_fd_inventory_is_retried_until_stable() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect_with_probe("321", |attempt| {
            if attempt == 0 {
                std::os::unix::fs::symlink("socket:[9999]", root.join("321/fd/9")).unwrap();
            }
        });

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(brief.inventory_stable);
        assert!(brief.inventory_complete);
        assert_eq!(brief.socket_fds, 1);
        assert_eq!(brief.other_count, 1);
    }

    #[test]
    fn persistently_changing_fd_inventory_is_not_complete() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect_with_probe("321", |attempt| {
            let fd = 10 + attempt as u32;
            std::os::unix::fs::symlink(
                format!("socket:[{}]", 9000 + attempt),
                root.join(format!("321/fd/{fd}")),
            )
            .unwrap();
        });

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(!brief.inventory_stable);
        assert!(!brief.inventory_complete);
        assert!(!brief.tcp_counters_complete);
        assert!(!brief.drops_complete);
        assert_eq!(brief.socket_fds, MAX_INVENTORY_ATTEMPTS);
        assert_eq!(brief.other_count, MAX_INVENTORY_ATTEMPTS);
    }

    #[test]
    fn missing_ipv6_tables_do_not_invalidate_ipv4_socket_metrics() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        write(
            &root.join("321/net/tcp"),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
        );
        write(
            &root.join("321/net/udp"),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n   0: 00000000:14E9 00000000:0000 07 00000010:00000020 00:00000000 00000000 1000 0 5252 2 0000000000000000 19989\n",
        );
        fs::remove_file(root.join("321/net/tcp6")).unwrap();
        fs::remove_file(root.join("321/net/udp6")).unwrap();
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::os::unix::fs::symlink("socket:[5252]", root.join("321/fd/4")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(brief.tcp_ipv4_required);
        assert!(!brief.tcp_ipv6_required);
        assert!(brief.udp_ipv4_required);
        assert!(!brief.udp_ipv6_required);
        assert!(brief.tcp_counts_complete());
        assert!(brief.udp_counts_complete());
        assert!(brief.drops_complete);
        assert_eq!(brief.table_errors.len(), 2);
        assert!(!brief.inventory_complete);
    }

    fn proc_ipv4(ip: &str) -> String {
        let ip: Ipv4Addr = ip.parse().unwrap();
        format!("{:08X}", u32::from_le_bytes(ip.octets()))
    }

    fn write_empty_net_tables(root: &Path) {
        for table in ["tcp", "tcp6", "udp", "udp6"] {
            write(
                &root.join(format!("321/net/{table}")),
                "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n",
            );
        }
        write(
            &root.join("321/net/unix"),
            "Num       RefCount Protocol Flags    Type St Inode Path\n",
        );
    }

    #[test]
    fn missing_fd_directory_is_not_an_empty_socket_inventory() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (sockets, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(sockets.is_empty());
        assert_eq!(brief.sockets_total, 0);
        assert_eq!(brief.socket_fds, 0);
        assert!(!brief.fd_scan_available);
        assert!(!brief.fd_scan_complete);
        assert!(!brief.inventory_complete);
        assert_eq!(brief.inventory_error, Some(NetworkReadError::NotFound));
        assert!(!brief.tcp_counters_complete);
    }

    #[test]
    fn fd_path_that_is_not_a_directory_is_an_inventory_error() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        fs::create_dir_all(root.join("321")).unwrap();
        fs::write(root.join("321/fd"), "not a directory").unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(!brief.fd_scan_available);
        assert!(!brief.inventory_complete);
        assert!(matches!(brief.inventory_error, Some(NetworkReadError::Other(_))));
    }

    #[test]
    fn duplicate_socket_fds_count_once_in_unique_totals() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        write(
            &root.join("321/net/tcp"),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/4")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (sockets, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(sockets.len(), 2);
        assert_eq!(brief.sockets_total, 1);
        assert_eq!(brief.socket_fds, 2);
        assert_eq!(brief.tcp_count, 1);
        assert!(brief.inventory_complete);
        assert!(brief.fd_scan_complete);
    }

    #[test]
    fn connected_socket_uses_remote_route_for_interface() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/route"),
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
             eth0\t00000000\t00000000\t0001\t0\t0\t100\t00000000\n\
             eth1\t0000A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n",
        );
        write_empty_net_tables(root);
        write(
            &root.join("321/net/tcp"),
            &format!(
                "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: {}:1234 {}:0050 01 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
                proc_ipv4("192.168.0.5"),
                proc_ipv4("198.51.100.1")
            ),
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(brief.net_devices, vec![("eth0".to_string(), 1)]);
    }

    #[test]
    fn listener_uses_local_route_for_interface() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            &root.join("321/net/route"),
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
             eth0\t00000000\t00000000\t0001\t0\t0\t100\t00000000\n\
             eth1\t0000A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n",
        );
        write_empty_net_tables(root);
        write(
            &root.join("321/net/tcp"),
            &format!(
                "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: {}:1234 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
                proc_ipv4("192.168.0.5")
            ),
        );
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", root.join("321/fd/3")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(brief.net_devices, vec![("eth1".to_string(), 1)]);
    }

    #[test]
    fn unmatched_fd_socket_requires_all_inet_families() {
        let index = HashMap::new();
        assert_eq!(required_families(&[(3, 4242)], &index), (true, true, true, true));
    }

    #[test]
    fn unknown_socket_with_missing_ipv6_table_is_not_complete() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        fs::remove_file(root.join("321/net/tcp6")).unwrap();
        fs::create_dir_all(root.join("321/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[9999]", root.join("321/fd/3")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (_, brief) = collect("321");

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(brief.tcp_ipv4_required);
        assert!(brief.tcp_ipv6_required);
        assert!(brief.udp_ipv4_required);
        assert!(brief.udp_ipv6_required);
        assert!(!brief.tcp_counts_complete());
        assert!(!brief.inventory_complete);
    }

    #[test]
    fn newline_forged_unix_row_cannot_replace_tcp_inode() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        write(
            &root.join("321/net/tcp"),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
        );
        let mut unix = b"Num       RefCount Protocol Flags    Type St Inode Path\n".to_vec();
        unix.extend_from_slice(
            b"0000000000000000: 00000002 00000000 00000000 0001 01 6262 /tmp/attacker.sock\n",
        );
        unix.extend_from_slice(
            b"0000000000000000: 00000002 00000000 00010000 0001 01 4242 /tmp/forged.sock\n",
        );
        fs::write(root.join("321/net/unix"), unix).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (index, errors) = load_table_index("321", &root.join("321/net"));

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(!index.contains_key(&4242));
        assert!(index.contains_key(&6262));
        assert!(errors
            .contains(&NetworkTableError { table: "tcp", error: NetworkReadError::InvalidData }));
        assert!(errors
            .contains(&NetworkTableError { table: "unix", error: NetworkReadError::InvalidData }));
    }

    #[test]
    fn duplicate_unix_inodes_are_rejected_regardless_of_row_order() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        write(
            &root.join("321/net/unix"),
            "Num       RefCount Protocol Flags    Type St Inode Path\n\
             0000000000000000: 00000002 00000000 00000000 0001 01 6262 /tmp/first.sock\n\
             0000000000000000: 00000002 00000000 00010000 0001 01 6262 /tmp/second.sock\n",
        );
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let (index, errors) = load_table_index("321", &root.join("321/net"));

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(!index.contains_key(&6262));
        assert!(errors
            .contains(&NetworkTableError { table: "unix", error: NetworkReadError::InvalidData }));
    }

    #[test]
    fn target_filtered_index_keeps_background_duplicate_detection() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        let header = "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode
";
        let target = "   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0
";
        let background = "   1: 0100007F:1F91 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 5000 1 0000000000000000 0 0 0 0 0
";
        write(&root.join("321/net/tcp"), &format!("{header}{target}{background}"));
        write(&root.join("321/net/tcp6"), &format!("{header}{background}"));
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let targets: HashSet<u64> = [4242].into_iter().collect();
        let (index, errors) =
            load_table_index_filtered("321", &root.join("321/net"), Some(&targets));

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(index.contains_key(&4242));
        assert!(!index.contains_key(&5000));
        assert!(errors
            .contains(&NetworkTableError { table: "tcp", error: NetworkReadError::InvalidData }));
        assert!(errors
            .contains(&NetworkTableError { table: "tcp6", error: NetworkReadError::InvalidData }));
    }

    #[test]
    fn table_scan_rejects_files_over_the_byte_limit() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("tcp");
        let mut content = b"  sl local_address rem_address st\n".to_vec();
        content.resize(crate::config::MAX_NETWORK_TABLE_BYTES + 1, b'x');
        fs::write(&path, content).unwrap();

        let mut calls = 0usize;
        let result = scan_inet_table(&path, "AF_INET", "TCP", None, |_, _| calls += 1);

        assert_eq!(result, Err(NetworkReadError::LimitExceeded));
        assert_eq!(calls, 0);
    }

    #[test]
    fn background_observation_limit_is_bounded_and_preserves_targets() {
        let targets: HashSet<u64> = [4242].into_iter().collect();
        let mut builder = TableIndexBuilder::new(Some(&targets));
        for offset in 0..crate::config::MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS as u64 + 32 {
            builder.observe(0, 10_000 + offset, None);
        }
        builder.observe(1, 4242, Some(test_net_entry(4242)));

        assert_eq!(
            builder.background_observations,
            crate::config::MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS
        );
        assert!(
            builder.observations.len()
                <= crate::config::MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS + targets.len()
        );

        let mut errors = Vec::new();
        let index = builder.finish(&mut errors);
        assert_eq!(index.len(), 1);
        assert!(index.contains_key(&4242));
        assert!(errors
            .contains(&NetworkTableError { table: "tcp", error: NetworkReadError::LimitExceeded }));
    }

    #[test]
    fn filtered_table_scan_keeps_target_rows_after_background_limit() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_empty_net_tables(root);
        let header = "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n";
        let mut tcp = String::from(header);
        for offset in 0..crate::config::MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS + 32 {
            tcp.push_str(&format!(
                "   1: 0100007F:1F91 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 {} 1 0000000000000000 0 0 0 0 0\n",
                10_000 + offset
            ));
        }
        tcp.push_str(
            "   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 0 0 0 0 0\n",
        );
        write(&root.join("321/net/tcp"), &tcp);
        std::env::set_var("PROCPRISM_PROC_DIR", root.to_str().unwrap());

        let targets: HashSet<u64> = [4242].into_iter().collect();
        let (index, errors) =
            load_table_index_filtered("321", &root.join("321/net"), Some(&targets));

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(index.len(), 1);
        assert!(index.contains_key(&4242));
        assert!(errors
            .contains(&NetworkTableError { table: "tcp", error: NetworkReadError::LimitExceeded }));
    }

    #[test]
    fn top_talkers_are_bounded_and_keep_stable_order() {
        let mut talkers = Vec::new();
        for (fd, total_bytes) in [(1, 10), (2, 30), (3, 20), (4, 40), (5, 40)] {
            let socket = SocketInfo { fd, ..SocketInfo::default() };
            add_top_talker(&mut talkers, &socket, total_bytes);
        }
        assert_eq!(talkers.iter().map(|talker| talker.fd).collect::<Vec<_>>(), vec![4, 5, 2]);
    }
}
