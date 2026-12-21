use std::collections::HashMap;
use std::io;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TcpDiagStats {
    pub if_index: u32,
    pub rx_packets: u64,
    pub rx_bytes: u64,
    pub tx_packets: u64,
    pub tx_bytes: u64,
    pub retransmits: u64,
}

#[derive(Debug, Clone, Default)]
pub struct TcpDiagSnapshot {
    pub stats: HashMap<u64, TcpDiagStats>,
    pub ipv4_error: Option<String>,
    pub ipv6_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixDiagEntry {
    pub inode: u64,
    pub kind: u8,
    pub state: u8,
    pub name: String,
}

impl TcpDiagSnapshot {
    #[cfg(test)]
    pub fn complete(&self) -> bool {
        self.complete_for(true, true)
    }

    pub fn complete_for(&self, need_ipv4: bool, need_ipv6: bool) -> bool {
        (!need_ipv4 || self.ipv4_error.is_none()) && (!need_ipv6 || self.ipv6_error.is_none())
    }
}

fn merge_family_results(
    ipv4: io::Result<HashMap<u64, TcpDiagStats>>,
    ipv6: io::Result<HashMap<u64, TcpDiagStats>>,
) -> io::Result<TcpDiagSnapshot> {
    match (ipv4, ipv6) {
        (Ok(mut ipv4), Ok(ipv6)) => {
            ipv4.extend(ipv6);
            Ok(TcpDiagSnapshot { stats: ipv4, ipv4_error: None, ipv6_error: None })
        }
        (Ok(ipv4), Err(ipv6)) => Ok(TcpDiagSnapshot {
            stats: ipv4,
            ipv4_error: None,
            ipv6_error: Some(format!("IPv6: {ipv6}")),
        }),
        (Err(ipv4), Ok(ipv6)) => Ok(TcpDiagSnapshot {
            stats: ipv6,
            ipv4_error: Some(format!("IPv4: {ipv4}")),
            ipv6_error: None,
        }),
        (Err(ipv4), Err(ipv6)) => {
            Err(io::Error::new(ipv4.kind(), format!("IPv4: {ipv4}; IPv6: {ipv6}")))
        }
    }
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = data.get(offset..offset + 8)?;
    Some(u64::from_ne_bytes(bytes.try_into().ok()?))
}

pub fn parse_tcp_info(data: &[u8]) -> Option<TcpDiagStats> {
    Some(TcpDiagStats {
        if_index: 0,
        retransmits: read_u32(data, 100)? as u64,
        tx_bytes: read_u64(data, 120)?,
        rx_bytes: read_u64(data, 128)?,
        tx_packets: read_u32(data, 136)? as u64,
        rx_packets: read_u32(data, 140)? as u64,
    })
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{parse_tcp_info, TcpDiagSnapshot, TcpDiagStats};
    use std::collections::HashMap;
    use std::io;
    use std::thread;
    use std::time::{Duration, Instant};

    use netlink_packet_core::{
        DoneMessage, NetlinkHeader, NetlinkMessage, NetlinkPayload, NLM_F_DUMP, NLM_F_DUMP_INTR,
        NLM_F_REQUEST,
    };
    use netlink_packet_sock_diag::inet::nlas::Nla;
    use netlink_packet_sock_diag::inet::{
        ExtensionFlags, InetRequest, SocketId, StateFlags as InetStateFlags,
    };
    use netlink_packet_sock_diag::unix::{
        ShowFlags, StateFlags as UnixStateFlags, UnixRequest, UnixResponse,
    };
    use netlink_packet_sock_diag::{constants, SockDiagMessage};
    use netlink_sys::{protocols::NETLINK_SOCK_DIAG, Socket, SocketAddr};

    const NETLINK_TIMEOUT: Duration = Duration::from_millis(250);
    const MAX_TCP_DIAG_ENTRIES: usize = 65_536;
    const MAX_UNIX_DIAG_ENTRIES: usize = 65_536;

    pub fn available_for(pid: &str) -> bool {
        use std::os::unix::fs::MetadataExt;

        match std::env::var("PROCPRISM_PROC_DIR") {
            Ok(value) if !value.is_empty() && value != "/proc" => return false,
            _ => {}
        }
        let current = std::fs::metadata("/proc/self/ns/net").ok();
        let target = std::fs::metadata(crate::config::proc_root().join(pid).join("ns/net")).ok();
        match (current, target) {
            (Some(current), Some(target)) => {
                current.dev() == target.dev() && current.ino() == target.ino()
            }
            _ => false,
        }
    }

    fn finish_dump(done: &DoneMessage) -> io::Result<()> {
        if done.code == 0 {
            Ok(())
        } else {
            Err(io::Error::other(format!("netlink sock_diag dump failed with code {}", done.code)))
        }
    }

    fn ensure_dump_not_interrupted(flags: u16) -> io::Result<()> {
        if flags & NLM_F_DUMP_INTR != 0 {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "netlink sock_diag dump was interrupted by a table change",
            ))
        } else {
            Ok(())
        }
    }

    fn unix_entry_from_response(response: &UnixResponse) -> super::UnixDiagEntry {
        super::UnixDiagEntry {
            inode: response.header.inode as u64,
            kind: response.header.kind,
            state: response.header.state,
            name: response.name().cloned().unwrap_or_default(),
        }
    }

    fn dump_messages(
        request: SockDiagMessage,
        mut handle: impl FnMut(SockDiagMessage) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut socket = Socket::new(NETLINK_SOCK_DIAG)?;
        socket.bind_auto()?;
        socket.connect(&SocketAddr::new(0, 0))?;
        socket.set_non_blocking(true)?;

        let mut header = NetlinkHeader::default();
        header.flags = NLM_F_REQUEST | NLM_F_DUMP;
        let mut packet = NetlinkMessage::new(header, request.into());
        packet.finalize();
        let mut request = vec![0; packet.buffer_len()];
        packet.serialize(&mut request);
        socket.send(&request, 0)?;

        let deadline = Instant::now() + NETLINK_TIMEOUT;
        let mut buffer = vec![0u8; 65_536];
        loop {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "netlink sock_diag dump timed out",
                ));
            }
            match socket.recv(&mut &mut buffer[..], 0) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "netlink sock_diag socket closed early",
                    ));
                }
                Ok(size) => {
                    let mut offset = 0usize;
                    while offset < size {
                        let bytes = &buffer[offset..size];
                        let response = <NetlinkMessage<SockDiagMessage>>::deserialize(bytes)
                            .map_err(|error| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("invalid netlink sock_diag response: {error}"),
                                )
                            })?;
                        let len = response.header.length as usize;
                        if len == 0 || len > size - offset {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid netlink message length",
                            ));
                        }
                        ensure_dump_not_interrupted(response.header.flags)?;
                        match response.payload {
                            NetlinkPayload::Done(done) => return finish_dump(&done),
                            NetlinkPayload::Error(error) => {
                                return Err(io::Error::other(format!(
                                    "netlink sock_diag error: {error:?}"
                                )));
                            }
                            NetlinkPayload::Overrun(_) => {
                                return Err(io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "netlink sock_diag overrun",
                                ));
                            }
                            NetlinkPayload::InnerMessage(message) => handle(message)?,
                            _ => {}
                        }
                        offset += (len + 3) & !3;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn dump_family(family: u8) -> io::Result<HashMap<u64, TcpDiagStats>> {
        let socket_id =
            if family == constants::AF_INET { SocketId::new_v4() } else { SocketId::new_v6() };
        let request = SockDiagMessage::InetRequest(InetRequest {
            family,
            protocol: constants::IPPROTO_TCP,
            extensions: ExtensionFlags::INFO,
            states: InetStateFlags::all(),
            socket_id,
        });
        let mut stats = HashMap::new();
        dump_messages(request, |message| {
            if let SockDiagMessage::InetResponse(response) = message {
                for nla in &response.nlas {
                    if let Nla::TcpInfo(data) = nla {
                        let tcp = parse_tcp_info(data).ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "truncated TCP_INFO attribute",
                            )
                        })?;
                        let inode = response.header.inode as u64;
                        if !stats.contains_key(&inode) && stats.len() >= MAX_TCP_DIAG_ENTRIES {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "TCP sock_diag entry limit exceeded",
                            ));
                        }
                        stats.insert(
                            inode,
                            TcpDiagStats {
                                if_index: response.header.socket_id.interface_id,
                                ..tcp
                            },
                        );
                    }
                }
            }
            Ok(())
        })?;
        Ok(stats)
    }

    pub fn unix_entries() -> io::Result<Vec<super::UnixDiagEntry>> {
        let request = SockDiagMessage::UnixRequest(UnixRequest {
            state_flags: UnixStateFlags::all(),
            inode: 0,
            show_flags: ShowFlags::NAME | ShowFlags::PEER | ShowFlags::RQLEN,
            cookie: [0xff; 8],
        });
        let mut entries = Vec::new();
        dump_messages(request, |message| {
            if let SockDiagMessage::UnixResponse(response) = message {
                if entries.len() >= MAX_UNIX_DIAG_ENTRIES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Unix sock_diag entry limit exceeded",
                    ));
                }
                entries.push(unix_entry_from_response(&response));
            }
            Ok(())
        })?;
        Ok(entries)
    }

    pub fn tcp_stats() -> io::Result<TcpDiagSnapshot> {
        super::merge_family_results(
            dump_family(constants::AF_INET),
            dump_family(constants::AF_INET6),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn done_error_rejects_partial_results() {
            let mut done = DoneMessage::default();
            done.code = -12;
            assert!(finish_dump(&done).is_err());

            done.code = 0;
            assert!(finish_dump(&done).is_ok());
        }

        #[test]
        fn converts_unix_response_names_without_line_parsing() {
            use netlink_packet_sock_diag::unix::nlas::Nla;
            use netlink_packet_sock_diag::unix::UnixResponseHeader;

            let mut response = UnixResponse {
                header: UnixResponseHeader {
                    kind: constants::SOCK_STREAM,
                    state: constants::TCP_LISTEN,
                    inode: 42,
                    cookie: [0; 8],
                },
                nlas: Default::default(),
            };
            response.nlas.push(Nla::Name("/tmp/line\nbreak.sock".to_string()));
            let entry = unix_entry_from_response(&response);
            assert_eq!(entry.inode, 42);
            assert_eq!(entry.kind, constants::SOCK_STREAM);
            assert_eq!(entry.state, constants::TCP_LISTEN);
            assert_eq!(entry.name, "/tmp/line\nbreak.sock");
        }

        #[test]
        fn interrupted_dump_flag_is_rejected() {
            assert!(ensure_dump_not_interrupted(0).is_ok());
            assert!(ensure_dump_not_interrupted(NLM_F_DUMP).is_ok());
            let error = ensure_dump_not_interrupted(NLM_F_DUMP | NLM_F_DUMP_INTR).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);
            assert!(error.to_string().contains("interrupted"));
        }
    }
}

#[cfg(target_os = "linux")]
pub fn available_for(pid: &str) -> bool {
    imp::available_for(pid)
}

#[cfg(not(target_os = "linux"))]
pub fn available_for(_pid: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub use imp::{tcp_stats, unix_entries};

#[cfg(not(target_os = "linux"))]
pub fn tcp_stats() -> std::io::Result<TcpDiagSnapshot> {
    Ok(TcpDiagSnapshot::default())
}

#[cfg(not(target_os = "linux"))]
pub fn unix_entries() -> std::io::Result<Vec<UnixDiagEntry>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Unix sock_diag is only available on Linux",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tcp_info_prefix() {
        let mut data = vec![0u8; 144];
        data[100..104].copy_from_slice(&7u32.to_ne_bytes());
        data[120..128].copy_from_slice(&1_000u64.to_ne_bytes());
        data[128..136].copy_from_slice(&2_000u64.to_ne_bytes());
        data[136..140].copy_from_slice(&10u32.to_ne_bytes());
        data[140..144].copy_from_slice(&20u32.to_ne_bytes());
        assert_eq!(
            parse_tcp_info(&data),
            Some(TcpDiagStats {
                if_index: 0,
                rx_packets: 20,
                rx_bytes: 2_000,
                tx_packets: 10,
                tx_bytes: 1_000,
                retransmits: 7,
            })
        );
        assert_eq!(parse_tcp_info(&data[..143]), None);
    }

    #[test]
    fn keeps_ipv4_results_when_ipv6_fails() {
        let mut ipv4 = HashMap::new();
        ipv4.insert(1, TcpDiagStats { rx_bytes: 100, ..Default::default() });
        let merged =
            merge_family_results(Ok(ipv4), Err(io::Error::other("injected IPv6 failure"))).unwrap();
        assert_eq!(merged.stats.get(&1).map(|stats| stats.rx_bytes), Some(100));
        assert!(!merged.complete());
        assert!(merged.complete_for(true, false));
        assert!(!merged.complete_for(false, true));
        assert!(merged.ipv4_error.is_none());
        assert!(merged.ipv6_error.unwrap().contains("IPv6"));
    }

    #[test]
    fn keeps_ipv6_results_when_ipv4_fails() {
        let mut ipv6 = HashMap::new();
        ipv6.insert(2, TcpDiagStats { tx_bytes: 200, ..Default::default() });
        let merged =
            merge_family_results(Err(io::Error::other("injected IPv4 failure")), Ok(ipv6)).unwrap();
        assert_eq!(merged.stats.get(&2).map(|stats| stats.tx_bytes), Some(200));
        assert!(!merged.complete());
        assert!(merged.complete_for(false, true));
        assert!(!merged.complete_for(true, false));
        assert!(merged.ipv4_error.unwrap().contains("IPv4"));
        assert!(merged.ipv6_error.is_none());
    }

    #[test]
    fn merges_two_successful_families_as_complete() {
        let mut ipv4 = HashMap::new();
        ipv4.insert(1, TcpDiagStats::default());
        let mut ipv6 = HashMap::new();
        ipv6.insert(2, TcpDiagStats::default());
        let merged = merge_family_results(Ok(ipv4), Ok(ipv6)).unwrap();
        assert_eq!(merged.stats.len(), 2);
        assert!(merged.complete());
    }

    #[test]
    fn reports_both_family_errors_when_nothing_succeeds() {
        let error = merge_family_results(
            Err(io::Error::other("v4 unavailable")),
            Err(io::Error::other("v6 unavailable")),
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("IPv4"));
        assert!(message.contains("IPv6"));
    }
}
