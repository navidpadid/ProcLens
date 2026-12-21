use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::config::proc_root;

fn read_file(path: &Path) -> Result<String> {
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(match String::from_utf8(bytes) {
        Ok(content) => content,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}

fn proc_file(pid: &str, name: &str) -> PathBuf {
    proc_root().join(pid).join(name)
}

// ── Status ──
#[derive(Debug, Default, Clone)]
pub struct Status {
    pub uid: Option<u32>,
    pub vm_rss_kb: Option<u64>,
    pub vm_size_kb: Option<u64>,
    pub vm_swap_kb: Option<u64>,
    pub rss_anon_kb: Option<u64>,
    pub rss_file_kb: Option<u64>,
    pub rss_shmem_kb: Option<u64>,
}

fn parse_kb_value(line: &str) -> Option<u64> {
    // e.g. "VmRSS:    1234 kB"
    line.split_whitespace().nth(1)?.parse().ok()
}

pub fn read_status(pid: &str) -> Result<Status> {
    let path = proc_file(pid, "status");
    let content = read_file(&path)?;
    Ok(parse_status_content(&content))
}

pub(crate) fn parse_status_content(content: &str) -> Status {
    let mut status = Status::default();
    for line in content.lines() {
        if line.starts_with("Uid:") {
            status.uid = line.split_whitespace().nth(1).and_then(|value| value.parse().ok());
        } else if line.starts_with("VmRSS:") {
            status.vm_rss_kb = parse_kb_value(line);
        } else if line.starts_with("VmSize:") {
            status.vm_size_kb = parse_kb_value(line);
        } else if line.starts_with("VmSwap:") {
            status.vm_swap_kb = parse_kb_value(line);
        } else if line.starts_with("RssAnon:") {
            status.rss_anon_kb = parse_kb_value(line);
        } else if line.starts_with("RssFile:") {
            status.rss_file_kb = parse_kb_value(line);
        } else if line.starts_with("RssShmem:") {
            status.rss_shmem_kb = parse_kb_value(line);
        }
    }
    status
}

// ── Stat ──
#[derive(Debug, Default, Clone)]
pub struct Stat {
    pub comm: String,
    pub state: char,
    pub minflt: u64,
    pub majflt: u64,
    pub utime: u64,
    pub stime: u64,
    pub num_threads: u64,
    pub starttime: u64,
}

fn parse_stat_fields(rest: &str) -> Result<[&str; 20]> {
    let mut fields = [""; 20];
    let mut count = 0usize;
    for (index, field) in rest.split_whitespace().take(20).enumerate() {
        fields[index] = field;
        count += 1;
    }
    if count < 20 {
        anyhow::bail!("truncated stat record");
    }
    Ok(fields)
}

fn parse_stat_field<T>(fields: &[&str; 20], index: usize, name: &str) -> Result<T>
where
    T: std::str::FromStr,
{
    fields[index].parse::<T>().ok().with_context(|| format!("invalid {name} in stat"))
}

pub fn read_stat(pid: &str) -> Result<Stat> {
    let path = proc_file(pid, "stat");
    let content = read_file(&path)?;
    parse_stat_content(&content)
}

pub(crate) fn parse_stat_content(content: &str) -> Result<Stat> {
    // comm is in parentheses and may contain spaces/parens
    // format: pid (comm) state ppid ...
    let lparen = content.find('(').context("no '(' in stat")?;
    let rparen = content.rfind(')').context("no ')' in stat")?;
    let comm = content.get(lparen + 1..rparen).context("invalid comm in stat")?.to_string();
    let rest = content.get(rparen + 1..).unwrap_or("").trim();
    let fields = parse_stat_fields(rest)?;
    Ok(Stat {
        comm,
        state: fields[0].chars().next().context("missing state in stat")?,
        minflt: parse_stat_field(&fields, 7, "minflt")?,
        majflt: parse_stat_field(&fields, 9, "majflt")?,
        utime: parse_stat_field(&fields, 11, "utime")?,
        stime: parse_stat_field(&fields, 12, "stime")?,
        num_threads: parse_stat_field(&fields, 17, "num_threads")?,
        starttime: parse_stat_field(&fields, 19, "starttime")?,
    })
}

// ── IO ──
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IoReadError {
    Unsupported,
    InvalidData,
    PermissionDenied,
    NotFound,
    Other(std::io::ErrorKind),
}

impl serde::Serialize for IoReadError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let label = match self {
            Self::Unsupported => "unsupported".to_string(),
            Self::InvalidData => "invalid_data".to_string(),
            Self::PermissionDenied => "permission_denied".to_string(),
            Self::NotFound => "not_found".to_string(),
            Self::Other(kind) => format!("{kind:?}"),
        };
        serializer.serialize_str(&label)
    }
}

#[derive(Debug, Default, Clone)]
pub struct IoStats {
    pub rchar: u64,
    pub wchar: u64,
    pub syscr: u64,
    pub syscw: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub cancelled_write_bytes: u64,
    pub available: bool,
    pub error: Option<IoReadError>,
}

pub fn read_io(pid: &str) -> IoStats {
    let path = proc_file(pid, "io");
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            let error = match error.kind() {
                std::io::ErrorKind::NotFound => IoReadError::NotFound,
                std::io::ErrorKind::PermissionDenied => IoReadError::PermissionDenied,
                kind => IoReadError::Other(kind),
            };
            return IoStats { available: false, error: Some(error), ..Default::default() };
        }
    };

    parse_io_content(&content)
}

pub(crate) fn parse_io_content(content: &str) -> IoStats {
    let mut io = IoStats { available: true, ..Default::default() };
    let mut required_fields = 0u8;
    for line in content.lines() {
        let mut parts = line.splitn(2, ':');
        let key = parts.next().unwrap_or("").trim();
        if !matches!(
            key,
            "rchar"
                | "wchar"
                | "syscr"
                | "syscw"
                | "read_bytes"
                | "write_bytes"
                | "cancelled_write_bytes"
        ) {
            continue;
        }
        let val = parts.next().unwrap_or("").trim();
        let value: u64 = match val.parse() {
            Ok(value) => value,
            Err(_) => {
                return IoStats {
                    available: false,
                    error: Some(IoReadError::InvalidData),
                    ..Default::default()
                }
            }
        };
        let required_bit = match key {
            "rchar" => {
                io.rchar = value;
                0b000_0001
            }
            "wchar" => {
                io.wchar = value;
                0b000_0010
            }
            "syscr" => {
                io.syscr = value;
                0b000_0100
            }
            "syscw" => {
                io.syscw = value;
                0b000_1000
            }
            "read_bytes" => {
                io.read_bytes = value;
                0b0001_0000
            }
            "write_bytes" => {
                io.write_bytes = value;
                0b0010_0000
            }
            "cancelled_write_bytes" => {
                io.cancelled_write_bytes = value;
                0b0100_0000
            }
            _ => 0,
        };
        required_fields |= required_bit;
    }
    if required_fields != 0b0111_1111 {
        io.available = false;
        io.error = Some(if content.trim().is_empty() {
            IoReadError::Unsupported
        } else {
            IoReadError::InvalidData
        });
    }
    io
}

// ── Cmdline ──
pub fn read_cmdline(pid: &str) -> String {
    let path = proc_file(pid, "cmdline");
    match std::fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => {
            String::from_utf8_lossy(&bytes).replace('\0', " ").trim().to_string()
        }
        _ => String::new(),
    }
}

// ── Process summaries ──
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecFileIdentity {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
    pub ctime: i64,
    pub ctime_nsec: i64,
}

pub fn read_exec_identity(pid: &str) -> Option<ExecFileIdentity> {
    use std::os::unix::fs::MetadataExt;

    let metadata = std::fs::metadata(proc_file(pid, "exe")).ok()?;
    Some(ExecFileIdentity {
        dev: metadata.dev(),
        ino: metadata.ino(),
        size: metadata.size(),
        mtime: metadata.mtime(),
        mtime_nsec: metadata.mtime_nsec(),
        ctime: metadata.ctime(),
        ctime_nsec: metadata.ctime_nsec(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSummary {
    pub pid: u32,
    pub uid: Option<u32>,
    pub start_time_ticks: u64,
    pub name: String,
    pub cmdline: String,
    pub rss_kb: Option<u64>,
    pub thread_count: u64,
    pub cpu_ticks: u64,
}

pub fn read_process_ids() -> std::io::Result<Vec<u32>> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir(proc_root())? {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else { continue };
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        if let Ok(pid) = name.parse::<u32>() {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids.dedup();
    Ok(pids)
}

pub fn read_process_summary(pid: u32) -> Option<ProcessSummary> {
    read_process_summary_with_probe(pid, || {})
}

fn read_process_summary_with_probe(
    pid: u32,
    before_final_stat: impl FnOnce(),
) -> Option<ProcessSummary> {
    let pid_string = pid.to_string();
    let stat = read_stat(&pid_string).ok()?;
    let status = read_status(&pid_string).ok()?;
    let cmdline = read_cmdline(&pid_string);
    let exec_identity = read_exec_identity(&pid_string);
    before_final_stat();
    let final_stat = read_stat(&pid_string).ok()?;
    if final_stat.starttime != stat.starttime
        || read_exec_identity(&pid_string) != exec_identity
        || read_cmdline(&pid_string) != cmdline
    {
        return None;
    }
    Some(ProcessSummary {
        pid,
        uid: status.uid,
        start_time_ticks: stat.starttime,
        name: stat.comm,
        cmdline,
        rss_kb: status.vm_rss_kb,
        thread_count: stat.num_threads,
        cpu_ticks: stat.utime.saturating_add(stat.stime),
    })
}

// ── Maps ──
#[derive(Debug, Clone)]
pub struct MapEntry {
    pub start: u64,
    pub end: u64,
    pub perms: String,
    pub offset: u64,
    pub device: String,
    pub inode: u64,
    pub pathname: String,
}

fn next_maps_field<'a>(rest: &mut &'a str) -> &'a str {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        *rest = "";
        return "";
    }
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let field = &trimmed[..end];
    *rest = &trimmed[end..];
    field
}

pub fn read_maps(pid: &str) -> Result<Vec<MapEntry>> {
    let path = proc_file(pid, "maps");
    let content = read_file(&path)?;
    Ok(parse_maps_content(&content))
}

pub(crate) fn parse_maps_content(content: &str) -> Vec<MapEntry> {
    let mut entries = Vec::new();
    for line in content.split_terminator('\n') {
        // format: 00400000-0040b000 r--p 00000000 00:00 0  /usr/bin/foo
        // or:     7f...-7f... rw-p 00000000 00:00 0  [heap]
        let mut rest = line;
        let range = next_maps_field(&mut rest);
        let perms = next_maps_field(&mut rest).to_string();
        let offset = u64::from_str_radix(next_maps_field(&mut rest), 16).unwrap_or(0);
        let device = next_maps_field(&mut rest).to_string();
        let inode = next_maps_field(&mut rest).parse().unwrap_or(0);
        let pathname = rest.trim_start().to_string();
        if let Some(dash) = range.find('-') {
            let start = u64::from_str_radix(&range[..dash], 16).unwrap_or(0);
            let end = u64::from_str_radix(&range[dash + 1..], 16).unwrap_or(0);
            entries.push(MapEntry { start, end, perms, offset, device, inode, pathname });
        }
    }
    entries
}

// ── OOM Score Adj ──
pub fn read_oom_score_adj(pid: &str) -> Option<i32> {
    let path = proc_file(pid, "oom_score_adj");
    std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse().ok())
}

// ── Task PIDs ──
pub fn read_task_pids(pid: &str) -> Vec<String> {
    read_task_pids_limited(pid, crate::config::MAX_THREAD_DETAILS).0
}

pub fn read_task_pids_limited(pid: &str, limit: usize) -> (Vec<String>, bool) {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;

    struct TidEntry(u32, String);
    impl PartialEq for TidEntry {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Eq for TidEntry {}
    impl PartialOrd for TidEntry {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for TidEntry {
        fn cmp(&self, other: &Self) -> Ordering {
            self.0.cmp(&other.0)
        }
    }

    let path = proc_root().join(pid).join("task");
    let mut total = 0usize;
    let mut tids = BinaryHeap::with_capacity(limit.saturating_add(1));
    if let Ok(entries) = std::fs::read_dir(&path) {
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let tid = name.parse::<u32>().unwrap_or(0);
            total = total.saturating_add(1);
            if tids.len() < limit {
                tids.push(TidEntry(tid, name));
            } else if let Some(mut largest) = tids.peek_mut() {
                if tid < largest.0 {
                    *largest = TidEntry(tid, name);
                }
            }
        }
    }
    let truncated = total > limit;
    let mut tids = tids.into_vec();
    tids.sort_unstable_by_key(|entry| entry.0);
    (tids.into_iter().map(|entry| entry.1).collect(), truncated)
}

// ── Thread stat ──
#[derive(Debug, Default, Clone)]
pub struct ThreadStat {
    pub comm: String,
    pub state: char,
    pub utime: u64,
    pub stime: u64,
    pub priority: i32,
    pub nice: i32,
    pub starttime: u64,
}

pub fn read_thread_stat(pid: &str, tid: &str) -> Result<ThreadStat> {
    let path = proc_root().join(pid).join("task").join(tid).join("stat");
    let content = read_file(&path)?;
    let lparen = content.find('(').context("no '(' in thread stat")?;
    let rparen = content.rfind(')').context("no ')' in thread stat")?;
    let comm = content.get(lparen + 1..rparen).context("invalid comm in thread stat")?.to_string();
    let rest = content.get(rparen + 1..).unwrap_or("").trim();
    let fields = parse_stat_fields(rest)?;
    Ok(ThreadStat {
        comm,
        state: fields[0].chars().next().context("missing state in thread stat")?,
        utime: parse_stat_field(&fields, 11, "utime")?,
        stime: parse_stat_field(&fields, 12, "stime")?,
        priority: parse_stat_field(&fields, 15, "priority")?,
        nice: parse_stat_field(&fields, 16, "nice")?,
        starttime: parse_stat_field(&fields, 19, "starttime")?,
    })
}

#[cfg(target_os = "linux")]
fn format_cpuset(mask: &[u8]) -> Option<String> {
    fn push_range(out: &mut String, start: usize, end: usize) {
        if !out.is_empty() {
            out.push(',');
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}-{end}"));
        }
    }

    let mut out = String::new();
    let mut range_start = None;
    let mut previous = 0usize;
    for cpu in 0..mask.len().saturating_mul(8) {
        let present = mask[cpu / 8] & (1 << (cpu % 8)) != 0;
        if present {
            range_start.get_or_insert(cpu);
            previous = cpu;
        } else if let Some(start) = range_start.take() {
            push_range(&mut out, start, previous);
        }
    }
    if let Some(start) = range_start {
        push_range(&mut out, start, previous);
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(target_os = "linux")]
fn sched_affinity_list(tid: &str) -> Option<String> {
    let tid = tid.parse::<libc::pid_t>().ok()?;
    let mut mask = [0u8; 1024];
    let result =
        unsafe { libc::syscall(libc::SYS_sched_getaffinity, tid, mask.len(), mask.as_mut_ptr()) };
    if result < 0 {
        return None;
    }
    format_cpuset(&mask)
}

pub fn read_thread_affinity_opt(pid: &str, tid: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    if proc_root() == Path::new("/proc") {
        if let Some(affinity) = sched_affinity_list(tid) {
            return Some(affinity);
        }
    }
    // Fallback: read /proc/pid/task/tid/status Cpus_allowed_list
    let path = proc_root().join(pid).join("task").join(tid).join("status");
    if let Ok(content) = std::fs::read_to_string(&path) {
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("Cpus_allowed_list:") {
                let val = val.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn read_thread_affinity(pid: &str, tid: &str) -> String {
    read_thread_affinity_opt(pid, tid).unwrap_or_else(|| "none".to_string())
}

// ── Uptime / btime ──
pub fn read_uptime_secs() -> Option<f64> {
    let uptime = std::fs::read_to_string(proc_root().join("uptime"))
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())?;
    (uptime.is_finite() && uptime >= 0.0).then_some(uptime)
}

pub const DEFAULT_CLK_TCK: u64 = 100;

pub fn normalize_clk_tck(raw: libc::c_long) -> u64 {
    u64::try_from(raw).ok().filter(|value| *value > 0).unwrap_or(DEFAULT_CLK_TCK)
}

pub fn clk_tck() -> u64 {
    static CLK_TCK: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *CLK_TCK.get_or_init(|| normalize_clk_tck(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn setup_fake_proc(files: &[(&str, &str)]) -> TempDir {
        let dir = TempDir::new().unwrap();
        for (name, content) in files {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, content).unwrap();
        }
        dir
    }

    #[test]
    fn test_normalize_clk_tck() {
        assert_eq!(normalize_clk_tck(-1), DEFAULT_CLK_TCK);
        assert_eq!(normalize_clk_tck(0), DEFAULT_CLK_TCK);
        assert_eq!(normalize_clk_tck(100), 100);
        assert_eq!(normalize_clk_tck(250), 250);
        assert_eq!(normalize_clk_tck(libc::c_long::MAX), libc::c_long::MAX as u64);
    }

    #[test]
    fn test_read_status() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/status", "Name:\tfoo\nUid:\t1000\t1001\t1002\t1003\nVmRSS:\t  1024 kB\nVmSize:\t  2048 kB\nVmSwap:\t    64 kB\nRssAnon:\t   512 kB\nRssFile:\t   256 kB\nRssShmem:\t   128 kB\n")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let s = read_status("123").unwrap();
        assert_eq!(s.uid, Some(1000));
        assert_eq!(s.vm_rss_kb, Some(1024));
        assert_eq!(s.vm_size_kb, Some(2048));
        assert_eq!(s.vm_swap_kb, Some(64));
        assert_eq!(s.rss_anon_kb, Some(512));
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_status_uid_is_optional_and_uses_real_uid() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        fs::create_dir_all(dir.path().join("123")).unwrap();
        let status_path = dir.path().join("123/status");

        fs::write(&status_path, "Name:\tfoo\n").unwrap();
        let status = read_status("123").unwrap();
        assert_eq!(status.uid, None);
        assert_eq!(status.vm_rss_kb, None);
        assert_eq!(status.vm_size_kb, None);
        assert_eq!(status.vm_swap_kb, None);

        fs::write(&status_path, "Uid:\t1000\t1001\t1002\t1003\n").unwrap();
        assert_eq!(read_status("123").unwrap().uid, Some(1000));

        fs::write(&status_path, "Uid:\tnot-a-uid\t1001\n").unwrap();
        assert_eq!(read_status("123").unwrap().uid, None);

        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_stat() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/stat", "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let s = read_stat("123").unwrap();
        assert_eq!(s.comm, "my proc");
        assert_eq!(s.state, 'S');
        assert_eq!(s.minflt, 100);
        assert_eq!(s.majflt, 5);
        assert_eq!(s.utime, 10);
        assert_eq!(s.stime, 20);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_stat_accepts_non_utf8_comm_and_rejects_bad_boundaries() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let mut stat = b"123 (".to_vec();
        stat.extend_from_slice(b"\xffbad");
        stat.extend_from_slice(b") S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20");
        fs::create_dir_all(dir.path().join("123/task/123")).unwrap();
        fs::write(dir.path().join("123/stat"), &stat).unwrap();
        fs::write(dir.path().join("123/task/123/stat"), &stat).unwrap();

        let main = read_stat("123").unwrap();
        assert_eq!(main.comm, "\u{fffd}bad");
        assert_eq!(main.state, 'S');
        let thread = read_thread_stat("123", "123").unwrap();
        assert_eq!(thread.comm, "\u{fffd}bad");
        assert_eq!(thread.starttime, 19);

        fs::write(dir.path().join("123/stat"), "123 (broken").unwrap();
        assert!(read_stat("123").is_err());
        fs::write(dir.path().join("123/stat"), ")(").unwrap();
        assert!(read_stat("123").is_err());
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_io_available() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/io", "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let io = read_io("123");
        assert!(io.available);
        assert_eq!(io.rchar, 1000);
        assert_eq!(io.read_bytes, 4096);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_io_unavailable() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let io = read_io("999");
        assert!(!io.available);
        assert_eq!(io.error, Some(IoReadError::NotFound));
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_io_unsupported_and_invalid() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/io", "")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let io = read_io("123");
        assert_eq!(io.error, Some(IoReadError::Unsupported));
        fs::write(dir.path().join("123/io"), "not an io file\n").unwrap();
        let io = read_io("123");
        assert_eq!(io.error, Some(IoReadError::InvalidData));
        fs::write(dir.path().join("123/io"), "rchar: nope\nwchar: 2\n").unwrap();
        let io = read_io("123");
        assert!(!io.available);
        assert_eq!(io.error, Some(IoReadError::InvalidData));
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_cmdline_uses_utf8_lossy_decoding() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/cmdline", "café ✓\0")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        assert_eq!(read_cmdline("123"), "café ✓");
        fs::write(dir.path().join("123/cmdline"), b"bad:\xff\0").unwrap();
        assert_eq!(read_cmdline("123"), "bad:\u{fffd}");
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_process_ids_are_numeric_directories_sorted() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[
            ("10/status", ""),
            ("2/status", ""),
            ("abc/status", ""),
            ("20", "not a directory"),
        ]);
        fs::create_dir(dir.path().join("99")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        assert_eq!(read_process_ids().unwrap(), vec![2, 10, 99]);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_process_summary() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let stat = "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 7 0 12345";
        let dir = setup_fake_proc(&[
            ("123/stat", stat),
            ("123/status", "Name:\tmy proc\nUid:\t1234\t1235\t1236\t1237\nVmRSS:\t  1024 kB\n"),
            ("123/cmdline", "/usr/bin/foo\0--bar\0"),
            ("999/status", "VmRSS:\t  1 kB\n"),
        ]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let summary = read_process_summary(123).unwrap();
        assert_eq!(summary.pid, 123);
        assert_eq!(summary.uid, Some(1234));
        assert_eq!(summary.start_time_ticks, 12345);
        assert_eq!(summary.name, "my proc");
        assert_eq!(summary.cmdline, "/usr/bin/foo --bar");
        assert_eq!(summary.rss_kb, Some(1024));
        assert_eq!(summary.thread_count, 7);
        assert_eq!(summary.cpu_ticks, 30);
        assert!(read_process_summary(999).is_none());
        assert!(read_process_summary(404).is_none());
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_process_summary_rejects_identity_change_during_reads() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let stat = "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 7 0 12345";
        let dir = setup_fake_proc(&[
            ("123/stat", stat),
            ("123/status", "Name:\tmy proc\nUid:\t1234\t1235\t1236\t1237\nVmRSS:\t  1024 kB\n"),
            ("123/cmdline", "/usr/bin/foo\0--bar\0"),
        ]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let replacement = stat.replace("12345", "54321");
        let summary = read_process_summary_with_probe(123, || {
            fs::write(dir.path().join("123/stat"), replacement).unwrap();
        });
        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(summary.is_none());
    }

    #[test]
    fn test_read_maps() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[("123/maps", "00400000-0040b000 r--p 00000000 00:00 0 /usr/bin/foo\n0040b000-00410000 r-xp 0000b000 00:00 0 /usr/bin/foo\n01a00000-01a21000 rw-p 00000000 00:00 0 [heap]\n7ffd12345000-7ffd12366000 rw-p 00000000 00:00 0 [stack]\n7ffd12345000-7ffd12366000 rw-p 00000000 00:00 0 /tmp/trailing\r\n")]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let maps = read_maps("123").unwrap();
        assert_eq!(maps.len(), 5);
        assert_eq!(maps[0].pathname, "/usr/bin/foo");
        assert_eq!(maps[2].pathname, "[heap]");
        assert_eq!(maps[3].pathname, "[stack]");
        assert_eq!(maps[4].pathname, "/tmp/trailing\r");
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_stat_rejects_truncated_and_invalid_required_fields() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        fs::create_dir_all(dir.path().join("123/task/123")).unwrap();
        let valid = "S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100";
        let fields: Vec<&str> = valid.split_whitespace().collect();
        for len in 0..20 {
            let stat = format!("123 (my proc) {}", fields[..len].join(" "));
            fs::write(dir.path().join("123/stat"), &stat).unwrap();
            assert!(read_stat("123").is_err(), "accepted {len} stat fields");
            fs::write(dir.path().join("123/task/123/stat"), &stat).unwrap();
            assert!(read_thread_stat("123", "123").is_err(), "accepted {len} thread fields");
        }
        let mut invalid = fields.clone();
        invalid[19] = "not-a-number";
        fs::write(dir.path().join("123/stat"), format!("123 (my proc) {}", invalid.join(" ")))
            .unwrap();
        assert!(read_stat("123").is_err());
        fs::write(dir.path().join("123/stat"), format!("123 (my proc) {}", fields.join(" ")))
            .unwrap();
        assert_eq!(read_stat("123").unwrap().starttime, 12345);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_io_rejects_partial_records() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[(
            "123/io",
            "rchar: 1
",
        )]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let io = read_io("123");
        assert!(!io.available);
        assert_eq!(io.error, Some(IoReadError::InvalidData));

        fs::write(
            dir.path().join("123/io"),
            "rchar: 1
wchar: 2
syscr: 3
syscw: 4
read_bytes: 5
write_bytes: 6
",
        )
        .unwrap();
        let io = read_io("123");
        assert!(!io.available);
        assert_eq!(io.error, Some(IoReadError::InvalidData));
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_read_uptime_propagates_missing_and_invalid_values() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        assert_eq!(read_uptime_secs(), None);
        fs::write(
            dir.path().join("uptime"),
            "12.5 0.0
",
        )
        .unwrap();
        assert_eq!(read_uptime_secs(), Some(12.5));
        fs::write(
            dir.path().join("uptime"),
            "-1.0 0.0
",
        )
        .unwrap();
        assert_eq!(read_uptime_secs(), None);
        fs::write(
            dir.path().join("uptime"),
            "NaN 0.0
",
        )
        .unwrap();
        assert_eq!(read_uptime_secs(), None);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn test_process_summary_rejects_exec_during_reads() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let stat = "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 7 0 12345";
        let dir = setup_fake_proc(&[
            ("123/stat", stat),
            ("123/status", "Name:\tmy proc\nUid:\t1234\t1235\t1236\t1237\nVmRSS:\t  1024 kB\n"),
            ("123/cmdline", "/usr/bin/old\0"),
        ]);
        let old_exe = dir.path().join("old-exe");
        let new_exe = dir.path().join("new-exe");
        fs::write(&old_exe, b"old").unwrap();
        fs::write(&new_exe, b"new image").unwrap();
        std::os::unix::fs::symlink(&old_exe, dir.path().join("123/exe")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());

        let summary = read_process_summary_with_probe(123, || {
            fs::remove_file(dir.path().join("123/exe")).unwrap();
            std::os::unix::fs::symlink(&new_exe, dir.path().join("123/exe")).unwrap();
            fs::write(dir.path().join("123/cmdline"), "/usr/bin/new\0").unwrap();
        });

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(summary.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn formats_cpu_masks_as_compact_lists() {
        assert_eq!(format_cpuset(&[0b0000_1111]).as_deref(), Some("0-3"));
        assert_eq!(format_cpuset(&[0b1010_0101, 0b0000_0011]).as_deref(), Some("0,2,5,7-9"));
        assert_eq!(format_cpuset(&[0, 0]), None);
    }

    #[test]
    fn test_task_pid_limit_keeps_lowest_tids() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = setup_fake_proc(&[
            ("123/task/500/stat", ""),
            ("123/task/100/stat", ""),
            ("123/task/400/stat", ""),
            ("123/task/200/stat", ""),
            ("123/task/300/stat", ""),
        ]);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().to_str().unwrap());
        let (tids, truncated) = read_task_pids_limited("123", 2);
        assert_eq!(tids, vec!["100", "200"]);
        assert!(truncated);
        assert_eq!(read_task_pids("123").len(), 5);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }
}
