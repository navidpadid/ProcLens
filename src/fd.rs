use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::config::proc_root;

const MAX_FD_DETAILS: usize = 512;
const O_ACCMODE: u32 = 0o3;
const O_APPEND: u32 = 0o2000;
const O_NONBLOCK: u32 = 0o4000;
const O_CLOEXEC: u32 = 0o2000000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FdKind {
    File,
    DeletedFile,
    Socket,
    Pipe,
    AnonInode,
    MemFd,
    #[default]
    Other,
}

impl FdKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::DeletedFile => "deleted file",
            Self::Socket => "socket",
            Self::Pipe => "pipe",
            Self::AnonInode => "anon inode",
            Self::MemFd => "memfd",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FdEntry {
    pub fd: u32,
    pub kind: FdKind,
    pub target: String,
    pub inode: Option<u64>,
    pub pos: Option<u64>,
    pub flags: Option<u32>,
    pub flag_text: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FdCounts {
    pub total: usize,
    pub files: usize,
    pub deleted_files: usize,
    pub sockets: usize,
    pub pipes: usize,
    pub anon_inodes: usize,
    pub memfds: usize,
    pub other: usize,
}

impl FdCounts {
    fn record(&mut self, kind: FdKind) {
        self.total += 1;
        match kind {
            FdKind::File => self.files += 1,
            FdKind::DeletedFile => self.deleted_files += 1,
            FdKind::Socket => self.sockets += 1,
            FdKind::Pipe => self.pipes += 1,
            FdKind::AnonInode => self.anon_inodes += 1,
            FdKind::MemFd => self.memfds += 1,
            FdKind::Other => self.other += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum LimitValue {
    #[default]
    Unknown,
    Unlimited,
    Value(u64),
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NoFileLimit {
    pub soft: LimitValue,
    pub hard: LimitValue,
}

impl NoFileLimit {
    pub fn utilization(&self, open: usize) -> Option<f64> {
        match self.soft {
            LimitValue::Value(soft) if soft > 0 => Some(open as f64 / soft as f64),
            LimitValue::Value(_) if open > 0 => Some(f64::INFINITY),
            LimitValue::Value(_) => Some(0.0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FdInventory {
    pub available: bool,
    pub complete: bool,
    pub error: Option<String>,
    pub total: usize,
    pub counts: FdCounts,
    pub entries: Vec<FdEntry>,
    pub entries_truncated: bool,
    pub nofile: NoFileLimit,
}

#[derive(Debug, Default)]
struct FdInfo {
    pos: Option<u64>,
    flags: Option<u32>,
    ino: Option<u64>,
}

impl FdInventory {
    pub fn collect(pid: &str) -> Self {
        let nofile = read_nofile_limit(pid);
        let fd_dir = proc_root().join(pid).join("fd");
        let dir_entries = match fs::read_dir(&fd_dir) {
            Ok(entries) => entries,
            Err(error) => {
                return Self {
                    available: false,
                    complete: false,
                    error: Some(format!("failed to read {}: {error}", fd_dir.display())),
                    nofile,
                    ..Self::default()
                }
            }
        };

        let fdinfo_dir = proc_root().join(pid).join("fdinfo");
        let mut counts = FdCounts::default();
        let mut entries: Vec<FdEntry> = Vec::new();
        let mut complete = true;
        let mut first_error = None;

        for dir_entry in dir_entries {
            let dir_entry = match dir_entry {
                Ok(entry) => entry,
                Err(error) => {
                    complete = false;
                    first_error.get_or_insert_with(|| {
                        format!("failed to read an entry in {}: {error}", fd_dir.display())
                    });
                    continue;
                }
            };
            let file_name = dir_entry.file_name();
            let Some(fd) = file_name.to_str().and_then(|name| name.parse::<u32>().ok()) else {
                continue;
            };

            let (kind, target, inode) = match fs::read_link(dir_entry.path()) {
                Ok(target) => {
                    let target = target.to_string_lossy().into_owned();
                    let (kind, inode) = classify_target(&target);
                    (kind, target, inode)
                }
                Err(error) => {
                    complete = false;
                    first_error.get_or_insert_with(|| {
                        format!("failed to read link {}: {error}", dir_entry.path().display())
                    });
                    (FdKind::Other, String::new(), None)
                }
            };

            counts.record(kind);
            let needed =
                entries.len() < MAX_FD_DETAILS || entries.last().is_some_and(|entry| fd < entry.fd);
            if needed {
                insert_detail(
                    &mut entries,
                    FdEntry { fd, kind, target, inode, ..FdEntry::default() },
                );
            }
        }

        for entry in &mut entries {
            match read_fdinfo(&fdinfo_dir.join(entry.fd.to_string())) {
                Ok(Some(info)) => {
                    entry.pos = info.pos;
                    entry.flags = info.flags;
                    entry.flag_text = info.flags.map(flag_text).unwrap_or_default();
                    if info.ino.is_some() {
                        entry.inode = info.ino;
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    complete = false;
                    first_error.get_or_insert_with(|| {
                        format!(
                            "failed to read fdinfo for fd {} in {}: {error}",
                            entry.fd,
                            fdinfo_dir.display()
                        )
                    });
                }
            }
        }

        let total = counts.total;
        let entries_truncated = total > entries.len();
        Self {
            available: true,
            complete,
            error: first_error,
            total,
            counts,
            entries,
            entries_truncated,
            nofile,
        }
    }
}

pub fn flag_text(flags: u32) -> String {
    let mut parts = vec![match flags & O_ACCMODE {
        0 => "rdonly",
        1 => "wronly",
        2 => "rdwr",
        _ => "unknown",
    }];
    if flags & O_APPEND != 0 {
        parts.push("append");
    }
    if flags & O_NONBLOCK != 0 {
        parts.push("nonblock");
    }
    if flags & O_CLOEXEC != 0 {
        parts.push("cloexec");
    }
    parts.join("|")
}

fn classify_target(target: &str) -> (FdKind, Option<u64>) {
    if target.starts_with("socket:[") {
        (FdKind::Socket, bracket_inode(target, "socket:["))
    } else if target.starts_with("pipe:[") {
        (FdKind::Pipe, bracket_inode(target, "pipe:["))
    } else if target.starts_with("anon_inode:[") || target.starts_with("anon_inode:") {
        (FdKind::AnonInode, None)
    } else if target.starts_with("/memfd:") {
        (FdKind::MemFd, None)
    } else if target.starts_with('/') && target.ends_with(" (deleted)") {
        (FdKind::DeletedFile, None)
    } else if target.starts_with('/') {
        (FdKind::File, None)
    } else {
        (FdKind::Other, None)
    }
}

fn bracket_inode(target: &str, prefix: &str) -> Option<u64> {
    target.strip_prefix(prefix)?.strip_suffix(']')?.parse::<u64>().ok()
}

fn read_fdinfo(path: &Path) -> std::io::Result<Option<FdInfo>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(parse_fdinfo(&content))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse_fdinfo(content: &str) -> FdInfo {
    let mut info = FdInfo::default();
    for line in content.lines() {
        let line = line.trim_start();
        if let Some(value) = line.strip_prefix("pos:") {
            info.pos = value.trim().parse::<u64>().ok();
        } else if let Some(value) = line.strip_prefix("flags:") {
            info.flags = parse_octal_u32(value.trim());
        } else if let Some(value) = line.strip_prefix("ino:") {
            info.ino = value.trim().parse::<u64>().ok();
        }
    }
    info
}

fn parse_octal_u32(value: &str) -> Option<u32> {
    if value.is_empty() {
        return None;
    }
    let trimmed = value.trim_start_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    u32::from_str_radix(digits, 8).ok()
}

fn insert_detail(entries: &mut Vec<FdEntry>, entry: FdEntry) {
    match entries.binary_search_by_key(&entry.fd, |existing| existing.fd) {
        Ok(index) => entries[index] = entry,
        Err(index) if entries.len() < MAX_FD_DETAILS => entries.insert(index, entry),
        Err(index) if index < MAX_FD_DETAILS => {
            entries.insert(index, entry);
            entries.truncate(MAX_FD_DETAILS);
        }
        Err(_) => {}
    }
}

fn read_nofile_limit(pid: &str) -> NoFileLimit {
    match fs::read_to_string(proc_root().join(pid).join("limits")) {
        Ok(content) => parse_nofile_limits(&content),
        Err(_) => NoFileLimit::default(),
    }
}

fn parse_nofile_limits(content: &str) -> NoFileLimit {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Max open files") {
            let mut fields = rest.split_whitespace();
            let soft = fields.next().map(parse_limit_value).unwrap_or_default();
            let hard = fields.next().map(parse_limit_value).unwrap_or_default();
            return NoFileLimit { soft, hard };
        }
    }
    NoFileLimit::default()
}

fn parse_limit_value(value: &str) -> LimitValue {
    if value == "unlimited" {
        LimitValue::Unlimited
    } else {
        value.parse::<u64>().map(LimitValue::Value).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::MAX_FD_DETAILS;
    use super::{
        classify_target, flag_text, parse_fdinfo, parse_nofile_limits, parse_octal_u32,
        FdInventory, FdKind, LimitValue, NoFileLimit,
    };
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    struct ProcDirGuard(Option<OsString>);

    impl Drop for ProcDirGuard {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => std::env::set_var("PROCPRISM_PROC_DIR", value),
                None => std::env::remove_var("PROCPRISM_PROC_DIR"),
            }
        }
    }

    fn use_proc_dir(path: &Path) -> ProcDirGuard {
        let previous = std::env::var_os("PROCPRISM_PROC_DIR");
        std::env::set_var("PROCPRISM_PROC_DIR", path);
        ProcDirGuard(previous)
    }

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::config::TEST_ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn classifies_all_fd_target_kinds() {
        assert_eq!(classify_target("/tmp/data"), (FdKind::File, None));
        assert_eq!(classify_target("/tmp/data (deleted)"), (FdKind::DeletedFile, None));
        assert_eq!(classify_target("socket:[12345]"), (FdKind::Socket, Some(12345)));
        assert_eq!(classify_target("pipe:[6789]"), (FdKind::Pipe, Some(6789)));
        assert_eq!(classify_target("anon_inode:[eventpoll]"), (FdKind::AnonInode, None));
        assert_eq!(classify_target("anon_inode:inotify"), (FdKind::AnonInode, None));
        assert_eq!(classify_target("/memfd:cache (deleted)"), (FdKind::MemFd, None));
        assert_eq!(classify_target("unknown:thing"), (FdKind::Other, None));
        assert_eq!(classify_target("socket:[bad]"), (FdKind::Socket, None));
        assert_eq!(FdKind::default(), FdKind::Other);
        assert_eq!(FdKind::DeletedFile.label(), "deleted file");
        assert_eq!(FdKind::AnonInode.label(), "anon inode");
    }

    #[test]
    fn parses_octal_flags_and_describes_access_modes() {
        assert_eq!(parse_octal_u32("0"), Some(0));
        assert_eq!(parse_octal_u32("0000"), Some(0));
        assert_eq!(parse_octal_u32("02100002"), Some(0o2100002));
        assert_eq!(parse_octal_u32("02"), Some(0o2));
        assert_eq!(parse_octal_u32(""), None);
        assert_eq!(parse_octal_u32("089"), None);
        assert_eq!(parse_octal_u32("40000000000"), None);

        assert_eq!(flag_text(0), "rdonly");
        assert_eq!(flag_text(1), "wronly");
        assert_eq!(flag_text(2), "rdwr");
        assert_eq!(
            flag_text(2 | super::O_APPEND | super::O_NONBLOCK | super::O_CLOEXEC),
            "rdwr|append|nonblock|cloexec"
        );
        assert_eq!(flag_text(0o2100002), "rdwr|cloexec");
    }

    #[test]
    fn parses_fdinfo_fields_and_ignores_missing_values() {
        let info = parse_fdinfo("pos:\t42\nflags:\t02100002\nmnt_id:\t10\nino:\t99\n");
        assert_eq!(info.pos, Some(42));
        assert_eq!(info.flags, Some(0o2100002));
        assert_eq!(info.ino, Some(99));

        let missing = parse_fdinfo("pos:\nflags:\tinvalid\nino:\tnope\n");
        assert_eq!(missing.pos, None);
        assert_eq!(missing.flags, None);
        assert_eq!(missing.ino, None);
    }

    #[test]
    fn parses_nofile_limits_and_utilization() {
        let limits = parse_nofile_limits(
            "Max cpu time              unlimited            unlimited            seconds\n\
             Max open files            1024                 unlimited            files\n",
        );
        assert_eq!(limits.soft, LimitValue::Value(1024));
        assert_eq!(limits.hard, LimitValue::Unlimited);
        assert_eq!(limits.utilization(512), Some(0.5));
        assert_eq!(limits.utilization(2048), Some(2.0));

        let malformed = parse_nofile_limits("Max open files            many                  0\n");
        assert_eq!(malformed.soft, LimitValue::Unknown);
        assert_eq!(malformed.hard, LimitValue::Value(0));
        assert_eq!(malformed.utilization(10), None);

        let zero = NoFileLimit { soft: LimitValue::Value(0), hard: LimitValue::Value(0) };
        assert_eq!(zero.utilization(0), Some(0.0));
        assert_eq!(zero.utilization(1), Some(f64::INFINITY));

        let absent = parse_nofile_limits("Max processes             10                    20\n");
        assert_eq!(absent.soft, LimitValue::Unknown);
        assert_eq!(absent.hard, LimitValue::Unknown);
        assert_eq!(absent.utilization(1), None);
        assert_eq!(LimitValue::default(), LimitValue::Unknown);
    }

    #[test]
    fn collects_sorted_entries_counts_fdinfo_and_limits() {
        let _lock = env_lock();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let fd_dir = root.join("123/fd");
        let fdinfo_dir = root.join("123/fdinfo");
        fs::create_dir_all(&fd_dir).unwrap();
        fs::create_dir_all(&fdinfo_dir).unwrap();

        let links = [
            (0, "/tmp/data"),
            (1, "/tmp/data (deleted)"),
            (2, "socket:[12345]"),
            (3, "pipe:[6789]"),
            (4, "anon_inode:[eventpoll]"),
            (5, "/memfd:cache (deleted)"),
            (6, "/dev/null"),
            (7, "something-else"),
        ];
        for (fd, target) in links {
            std::os::unix::fs::symlink(target, fd_dir.join(fd.to_string())).unwrap();
        }
        fs::write(fdinfo_dir.join("0"), "pos:\t12\nflags:\t02100002\nino:\t100\n").unwrap();
        fs::write(fdinfo_dir.join("1"), "pos:\t0\nflags:\t02\nino:\t101\n").unwrap();
        fs::write(fdinfo_dir.join("2"), "pos:\t0\nflags:\t02004002\nino:\t12345\n").unwrap();
        fs::write(
            root.join("123/limits"),
            "Max open files            1024                 unlimited            files\n",
        )
        .unwrap();
        let _guard = use_proc_dir(root);

        let inventory = FdInventory::collect("123");

        assert!(inventory.available);
        assert!(inventory.complete);
        assert_eq!(inventory.error, None);
        assert_eq!(inventory.total, 8);
        assert_eq!(inventory.counts.total, 8);
        assert_eq!(inventory.counts.files, 2);
        assert_eq!(inventory.counts.deleted_files, 1);
        assert_eq!(inventory.counts.sockets, 1);
        assert_eq!(inventory.counts.pipes, 1);
        assert_eq!(inventory.counts.anon_inodes, 1);
        assert_eq!(inventory.counts.memfds, 1);
        assert_eq!(inventory.counts.other, 1);
        assert!(!inventory.entries_truncated);
        assert_eq!(inventory.entries.len(), 8);
        assert_eq!(
            inventory.entries.iter().map(|entry| entry.fd).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        assert_eq!(inventory.entries[0].inode, Some(100));
        assert_eq!(inventory.entries[0].pos, Some(12));
        assert_eq!(inventory.entries[0].flags, Some(0o2100002));
        assert_eq!(inventory.entries[0].flag_text, "rdwr|cloexec");
        assert_eq!(inventory.entries[1].flag_text, "rdwr");
        assert_eq!(inventory.entries[2].inode, Some(12345));
        assert_eq!(inventory.entries[2].flag_text, "rdwr|nonblock|cloexec");
        assert_eq!(inventory.entries[3].inode, Some(6789));
        assert_eq!(inventory.entries[4].kind, FdKind::AnonInode);
        assert_eq!(inventory.entries[5].kind, FdKind::MemFd);
        assert_eq!(inventory.nofile.soft, LimitValue::Value(1024));
        assert_eq!(inventory.nofile.hard, LimitValue::Unlimited);
    }

    #[test]
    fn skips_fdinfo_for_descriptors_outside_detail_window() {
        let _lock = env_lock();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let fd_dir = root.join("123/fd");
        let fdinfo_dir = root.join("123/fdinfo");
        fs::create_dir_all(&fd_dir).unwrap();
        fs::create_dir_all(&fdinfo_dir).unwrap();
        for fd in 0..MAX_FD_DETAILS as u32 {
            std::os::unix::fs::symlink("/tmp/file", fd_dir.join(fd.to_string())).unwrap();
        }
        std::os::unix::fs::symlink("/tmp/high", fd_dir.join("10000")).unwrap();
        fs::create_dir(fdinfo_dir.join("10000")).unwrap();
        let _guard = use_proc_dir(root);

        let inventory = FdInventory::collect("123");

        assert!(inventory.available);
        assert!(inventory.complete);
        assert_eq!(inventory.error, None);
        assert_eq!(inventory.total, MAX_FD_DETAILS + 1);
        assert_eq!(inventory.entries.len(), MAX_FD_DETAILS);
        assert_eq!(inventory.entries.last().map(|entry| entry.fd), Some(511));
        assert!(inventory.entries_truncated);
    }

    #[test]
    fn keeps_only_512_details_but_counts_every_numeric_fd() {
        let _lock = env_lock();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let fd_dir = root.join("123/fd");
        fs::create_dir_all(&fd_dir).unwrap();
        fs::create_dir_all(root.join("123/fdinfo")).unwrap();
        for fd in 0..520 {
            std::os::unix::fs::symlink("/tmp/file", fd_dir.join(fd.to_string())).unwrap();
        }
        let _guard = use_proc_dir(root);

        let inventory = FdInventory::collect("123");

        assert!(inventory.available);
        assert!(inventory.complete);
        assert_eq!(inventory.total, 520);
        assert_eq!(inventory.counts.total, 520);
        assert_eq!(inventory.counts.files, 520);
        assert_eq!(inventory.entries.len(), 512);
        assert_eq!(inventory.entries.first().map(|entry| entry.fd), Some(0));
        assert_eq!(inventory.entries.last().map(|entry| entry.fd), Some(511));
        assert!(inventory.entries_truncated);
    }

    #[test]
    fn missing_fd_directory_is_unavailable_and_incomplete() {
        let _lock = env_lock();
        let dir = TempDir::new().unwrap();
        let _guard = use_proc_dir(dir.path());

        let inventory = FdInventory::collect("404");

        assert!(!inventory.available);
        assert!(!inventory.complete);
        assert!(inventory.error.is_some());
        assert_eq!(inventory.total, 0);
        assert!(inventory.entries.is_empty());
        assert_eq!(inventory.nofile.soft, LimitValue::Unknown);
        assert_eq!(inventory.nofile.hard, LimitValue::Unknown);
    }
}
