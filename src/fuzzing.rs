use std::io::Write;

pub fn procfs(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = crate::procfs::parse_status_content(&text);
    let _ = crate::procfs::parse_stat_content(&text);
    let _ = crate::procfs::parse_io_content(&text);
    let _ = crate::procfs::parse_maps_content(&text);
}

pub fn net(data: &[u8]) {
    crate::net::fuzz_parse_inet(data, "AF_INET", "TCP");
    crate::net::fuzz_parse_inet(data, "AF_INET6", "UDP");
    crate::net::fuzz_parse_unix(data);
}

pub fn elf(data: &[u8]) {
    crate::elf::fuzz_parse_description(data);
}

pub fn numeric(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = crate::system::parse_psi(&text);
    let _ = crate::system::parse_scaled(text.trim());
    let _ = crate::cgroup::parse_limit(&text);
    let _ = crate::cgroup::parse_cpu_max(&text);
    let _ = crate::cgroup::parse_cpu_stat(&text);
    crate::cgroup::fuzz_parse_mountinfo(&text);
}

pub fn escapes(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = crate::util::terminal_safe(&text);
    let _ = crate::util::ascii_text(&text);
    let _ = crate::cgroup::parse_cgroups(&text);
    let _ = crate::cgroup::decode_escapes(&text);
    let _ = std::io::sink().write_all(crate::util::terminal_safe(&text).as_bytes());
}
