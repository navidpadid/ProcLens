#[cfg(not(target_os = "linux"))]
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TcpDiagStats {
    pub rx_packets: u64,
    pub rx_bytes: u64,
    pub tx_packets: u64,
    pub tx_bytes: u64,
    pub retransmits: u64,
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
        retransmits: read_u32(data, 100)? as u64,
        tx_bytes: read_u64(data, 120)?,
        rx_bytes: read_u64(data, 128)?,
        tx_packets: read_u32(data, 136)? as u64,
        rx_packets: read_u32(data, 140)? as u64,
    })
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{parse_tcp_info, TcpDiagStats};
    use std::collections::HashMap;
    use std::io;
    use std::thread;
    use std::time::{Duration, Instant};

    use netlink_packet_core::{
        NetlinkHeader, NetlinkMessage, NetlinkPayload, NLM_F_DUMP, NLM_F_REQUEST,
    };
    use netlink_packet_sock_diag::inet::nlas::Nla;
    use netlink_packet_sock_diag::inet::{ExtensionFlags, InetRequest, SocketId, StateFlags};
    use netlink_packet_sock_diag::{constants, SockDiagMessage};
    use netlink_sys::{protocols::NETLINK_SOCK_DIAG, Socket, SocketAddr};

    fn dump_family(family: u8) -> io::Result<HashMap<u64, TcpDiagStats>> {
        let mut socket = Socket::new(NETLINK_SOCK_DIAG)?;
        socket.bind_auto()?;
        socket.connect(&SocketAddr::new(0, 0))?;
        socket.set_non_blocking(true)?;

        let mut header = NetlinkHeader::default();
        header.flags = NLM_F_REQUEST | NLM_F_DUMP;
        let socket_id =
            if family == constants::AF_INET { SocketId::new_v4() } else { SocketId::new_v6() };
        let mut packet = NetlinkMessage::new(
            header,
            SockDiagMessage::InetRequest(InetRequest {
                family,
                protocol: constants::IPPROTO_TCP,
                extensions: ExtensionFlags::INFO,
                states: StateFlags::all(),
                socket_id,
            })
            .into(),
        );
        packet.finalize();
        let mut request = vec![0; packet.buffer_len()];
        packet.serialize(&mut request);
        socket.send(&request, 0)?;

        let mut stats = HashMap::new();
        let deadline = Instant::now() + Duration::from_millis(50);
        let mut buffer = vec![0u8; 65_536];
        loop {
            if Instant::now() >= deadline {
                break;
            }
            match socket.recv(&mut &mut buffer[..], 0) {
                Ok(0) => break,
                Ok(size) => {
                    let mut offset = 0usize;
                    while offset < size {
                        let bytes = &buffer[offset..size];
                        let response = match <NetlinkMessage<SockDiagMessage>>::deserialize(bytes) {
                            Ok(response) => response,
                            Err(_) => break,
                        };
                        let len = response.header.length as usize;
                        if len == 0 || len > size - offset {
                            break;
                        }
                        match response.payload {
                            NetlinkPayload::Done(_) => return Ok(stats),
                            NetlinkPayload::InnerMessage(SockDiagMessage::InetResponse(
                                response,
                            )) => {
                                for nla in &response.nlas {
                                    if let Nla::TcpInfo(data) = nla {
                                        if let Some(tcp) = parse_tcp_info(data) {
                                            stats.insert(response.header.inode as u64, tcp);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                        offset += (len + 3) & !3;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        Ok(stats)
    }

    pub fn tcp_stats() -> HashMap<u64, TcpDiagStats> {
        let mut all = match dump_family(constants::AF_INET) {
            Ok(stats) => stats,
            Err(_) => return HashMap::new(),
        };
        if let Ok(stats) = dump_family(constants::AF_INET6) {
            all.extend(stats);
        }
        all
    }
}

#[cfg(target_os = "linux")]
pub use imp::tcp_stats;

#[cfg(not(target_os = "linux"))]
pub fn tcp_stats() -> HashMap<u64, TcpDiagStats> {
    HashMap::new()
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
                rx_packets: 20,
                rx_bytes: 2_000,
                tx_packets: 10,
                tx_bytes: 1_000,
                retransmits: 7,
            })
        );
        assert_eq!(parse_tcp_info(&data[..143]), None);
    }
}
