use crate::config::proc_root;
use crate::system::{parse_psi, PsiResource, SourceError, SystemPressure};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_CGROUP_FILE_BYTES: u64 = 64 * 1024;
const MAX_MOUNTINFO_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CgroupEntry {
    pub id: u32,
    pub controllers: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CgroupVersion {
    #[default]
    Unknown,
    V1,
    V2,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum CgroupLimit {
    Limited(u64),
    Unlimited,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CgroupCpuMax {
    pub quota: Option<CgroupLimit>,
    pub period_us: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CgroupCpuStat {
    pub available: bool,
    pub usage_us: Option<u64>,
    pub user_us: Option<u64>,
    pub system_us: Option<u64>,
    pub nr_periods: Option<u64>,
    pub nr_throttled: Option<u64>,
    pub throttled_us: Option<u64>,
    pub nr_bursts: Option<u64>,
    pub burst_us: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CgroupSnapshot {
    pub version: CgroupVersion,
    pub available: bool,
    pub path: Option<String>,
    pub entries: Vec<CgroupEntry>,
    pub membership_error: Option<String>,
    pub error: Option<String>,
    pub source_errors: Vec<SourceError>,
    pub memory_current_bytes: Option<u64>,
    pub memory_max: Option<CgroupLimit>,
    pub cpu_max: Option<CgroupCpuMax>,
    pub cpu_stat: CgroupCpuStat,
    pub pids_current: Option<u64>,
    pub pids_max: Option<CgroupLimit>,
    pub pressure: SystemPressure,
}

pub fn collect(pid: &str) -> CgroupSnapshot {
    let override_root = std::env::var("PROCPRISM_CGROUP_DIR")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let proc_override =
        std::env::var("PROCPRISM_PROC_DIR").ok().is_some_and(|value| !value.is_empty());
    collect_with_roots(pid, &proc_root(), override_root.as_deref(), proc_override)
}

pub(crate) fn collect_with_roots(
    pid: &str,
    proc_root: &Path,
    cgroup_override: Option<&Path>,
    proc_is_overridden: bool,
) -> CgroupSnapshot {
    let mut last = CgroupSnapshot::default();
    for _ in 0..2 {
        last = collect_once(pid, proc_root, cgroup_override, proc_is_overridden);
        if last.error.as_deref() != Some(CGROUP_CHANGED) {
            break;
        }
    }
    last
}

const CGROUP_CHANGED: &str = "cgroup membership changed during collection";

fn collect_once(
    pid: &str,
    proc_root: &Path,
    cgroup_override: Option<&Path>,
    proc_is_overridden: bool,
) -> CgroupSnapshot {
    let mut snapshot = CgroupSnapshot::default();
    let membership_path = proc_root.join(pid).join("cgroup");
    let (entries, membership_error) = match read_limited(&membership_path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => parse_cgroups(&content),
        Err(error) => (Vec::new(), Some(error)),
    };
    snapshot.entries = entries;
    snapshot.membership_error = membership_error;

    let mut v2_paths = snapshot
        .entries
        .iter()
        .filter(|entry| entry.id == 0 && entry.controllers.is_empty())
        .map(|entry| entry.path.as_str())
        .collect::<Vec<_>>();
    v2_paths.sort_unstable();
    v2_paths.dedup();

    let Some(raw_path) = v2_paths.first().copied() else {
        if !snapshot.entries.is_empty() {
            snapshot.version = CgroupVersion::V1;
            snapshot.error = Some("cgroup v2 membership is not available".to_string());
        } else {
            snapshot.error = Some(
                snapshot
                    .membership_error
                    .clone()
                    .unwrap_or_else(|| "cgroup v2 membership is not available".to_string()),
            );
        }
        return snapshot;
    };

    if v2_paths.len() > 1 {
        snapshot.version = CgroupVersion::V2;
        snapshot.error = Some("multiple cgroup v2 memberships are ambiguous".to_string());
        return snapshot;
    }

    snapshot.version = CgroupVersion::V2;
    snapshot.path = Some(decode_escapes(raw_path));
    let directory = match resolve_cgroup_directory(raw_path, cgroup_override, proc_is_overridden) {
        Ok(directory) => directory,
        Err(error) => {
            snapshot.error = Some(error);
            return snapshot;
        }
    };
    let identity_before = directory_identity(&directory);
    if identity_before.is_none() {
        snapshot.error = Some("cgroup directory is not accessible".to_string());
        return snapshot;
    }

    snapshot.available = true;
    snapshot.memory_current_bytes =
        read_u64_metric(&directory, "memory.current", &mut snapshot.source_errors);
    snapshot.memory_max = read_limit_metric(&directory, "memory.max", &mut snapshot.source_errors);
    snapshot.cpu_max = read_cpu_max(&directory, &mut snapshot.source_errors);
    snapshot.cpu_stat = read_cpu_stat(&directory, &mut snapshot.source_errors);
    snapshot.pids_current =
        read_u64_metric(&directory, "pids.current", &mut snapshot.source_errors);
    snapshot.pids_max = read_limit_metric(&directory, "pids.max", &mut snapshot.source_errors);
    snapshot.pressure = SystemPressure {
        cpu: read_pressure(&directory, "cpu.pressure"),
        memory: read_pressure(&directory, "memory.pressure"),
        io: read_pressure(&directory, "io.pressure"),
    };

    let identity_after = directory_identity(&directory);
    let (_, membership_error_after) = match read_limited(&membership_path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => parse_cgroups(&content),
        Err(error) => (Vec::new(), Some(error)),
    };
    let membership_changed = membership_error_after != snapshot.membership_error
        || read_v2_path(proc_root, pid).ok().flatten().as_deref() != Some(raw_path);
    if identity_before != identity_after || membership_changed {
        snapshot.available = false;
        snapshot.error = Some(CGROUP_CHANGED.to_string());
        snapshot.source_errors.clear();
        snapshot.memory_current_bytes = None;
        snapshot.memory_max = None;
        snapshot.cpu_max = None;
        snapshot.cpu_stat = CgroupCpuStat::default();
        snapshot.pids_current = None;
        snapshot.pids_max = None;
        snapshot.pressure = SystemPressure::default();
    }
    snapshot
}

fn read_v2_path(proc_root: &Path, pid: &str) -> Result<Option<String>, String> {
    let content = read_limited(&proc_root.join(pid).join("cgroup"), MAX_CGROUP_FILE_BYTES)?;
    let (entries, _) = parse_cgroups(&content);
    Ok(entries
        .into_iter()
        .find(|entry| entry.id == 0 && entry.controllers.is_empty())
        .map(|entry| entry.path))
}

pub(crate) fn parse_cgroups(content: &str) -> (Vec<CgroupEntry>, Option<String>) {
    let mut entries = Vec::new();
    let mut first_error = None;

    for (index, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ':');
        let id = parts.next().unwrap_or("").trim();
        let controllers = parts.next();
        let path = parts.next();
        let parsed = match (controllers, path) {
            (Some(controllers), Some(path)) => match id.parse::<u32>() {
                Ok(id) => Some(CgroupEntry {
                    id,
                    controllers: if controllers.is_empty() {
                        Vec::new()
                    } else {
                        controllers.split(',').map(str::to_string).collect()
                    },
                    path: path.to_string(),
                }),
                Err(_) => None,
            },
            _ => None,
        };
        match parsed {
            Some(entry) => entries.push(entry),
            None if first_error.is_none() => {
                first_error = Some(format!("invalid cgroup line {}: {line}", index + 1))
            }
            None => {}
        }
    }

    (entries, first_error)
}

fn resolve_cgroup_directory(
    cgroup_path: &str,
    override_root: Option<&Path>,
    proc_is_overridden: bool,
) -> Result<PathBuf, String> {
    let decoded_path = decode_escapes(cgroup_path);
    if let Some(root) = override_root {
        return safe_join(root, decoded_path.trim_start_matches('/'));
    }
    if proc_is_overridden {
        return Err("PROCPRISM_CGROUP_DIR is required when PROCPRISM_PROC_DIR is set".to_string());
    }

    let mountinfo = read_limited(Path::new("/proc/self/mountinfo"), MAX_MOUNTINFO_BYTES)?;
    let mounts = parse_cgroup2_mounts(&mountinfo);
    let mut candidates = Vec::new();
    for mount in mounts {
        if let Some(relative) = relative_to_mount_root(&decoded_path, &mount.root) {
            if let Ok(candidate) = safe_join(&mount.mount_point, &relative) {
                if directory_identity(&candidate).is_some() && !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
    }
    match candidates.as_slice() {
        [] => Err("cgroup v2 mount is not accessible".to_string()),
        [candidate] => Ok(candidate.clone()),
        _ => Err("multiple cgroup v2 mounts are ambiguous".to_string()),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CgroupMount {
    root: String,
    mount_point: PathBuf,
}

fn parse_cgroup2_mounts(content: &str) -> Vec<CgroupMount> {
    let mut mounts = Vec::new();
    for line in content.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let mut left_fields = left.split_whitespace();
        let _id = left_fields.next();
        let _parent = left_fields.next();
        let _device = left_fields.next();
        let (Some(root), Some(mount_point)) = (left_fields.next(), left_fields.next()) else {
            continue;
        };
        let mut right_fields = right.split_whitespace();
        if right_fields.next() != Some("cgroup2") {
            continue;
        }
        mounts.push(CgroupMount {
            root: decode_escapes(root),
            mount_point: PathBuf::from(decode_escapes(mount_point)),
        });
    }
    mounts
}

fn relative_to_mount_root(cgroup_path: &str, mount_root: &str) -> Option<String> {
    if mount_root == "/" {
        return Some(cgroup_path.trim_start_matches('/').to_string());
    }
    let cgroup_path = cgroup_path.trim_end_matches('/');
    let mount_root = mount_root.trim_end_matches('/');
    if cgroup_path == mount_root {
        Some(String::new())
    } else {
        cgroup_path
            .strip_prefix(mount_root)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(str::to_string)
    }
}

fn safe_join(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(value) => path.push(value),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("cgroup path escapes its cgroup root".to_string());
            }
        }
    }
    Ok(path)
}

pub(crate) fn decode_escapes(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && index + 3 < bytes.len()
            && bytes[index + 1..index + 4].iter().all(|byte| (b'0'..=b'7').contains(byte))
        {
            let value = u16::from(bytes[index + 1] - b'0') * 64
                + u16::from(bytes[index + 2] - b'0') * 8
                + u16::from(bytes[index + 3] - b'0');
            if let Ok(value) = u8::try_from(value) {
                output.push(value);
            } else {
                output.extend_from_slice(&bytes[index..index + 4]);
            }
            index += 4;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn read_limited(path: &Path, limit: u64) -> Result<String, String> {
    let file = fs::File::open(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!(
            "{}: file is too large (size exceeds {} byte limit); refusing truncated content",
            path.display(),
            limit
        ));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_u64_metric(directory: &Path, name: &str, errors: &mut Vec<SourceError>) -> Option<u64> {
    let path = directory.join(name);
    match read_limited(&path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => match parse_single_u64(&content) {
            Some(value) => Some(value),
            None => {
                errors.push(SourceError {
                    source: name.to_string(),
                    message: "invalid integer value".to_string(),
                });
                None
            }
        },
        Err(message) => {
            errors.push(SourceError { source: name.to_string(), message });
            None
        }
    }
}

fn read_limit_metric(
    directory: &Path,
    name: &str,
    errors: &mut Vec<SourceError>,
) -> Option<CgroupLimit> {
    let path = directory.join(name);
    match read_limited(&path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => match parse_limit(&content) {
            Some(value) => Some(value),
            None => {
                errors.push(SourceError {
                    source: name.to_string(),
                    message: "invalid cgroup limit".to_string(),
                });
                None
            }
        },
        Err(message) => {
            errors.push(SourceError { source: name.to_string(), message });
            None
        }
    }
}

fn read_cpu_max(directory: &Path, errors: &mut Vec<SourceError>) -> Option<CgroupCpuMax> {
    let name = "cpu.max";
    let path = directory.join(name);
    match read_limited(&path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => match parse_cpu_max(&content) {
            Some(value) => Some(value),
            None => {
                errors.push(SourceError {
                    source: name.to_string(),
                    message: "invalid cpu.max value".to_string(),
                });
                None
            }
        },
        Err(message) => {
            errors.push(SourceError { source: name.to_string(), message });
            None
        }
    }
}

fn read_cpu_stat(directory: &Path, errors: &mut Vec<SourceError>) -> CgroupCpuStat {
    let name = "cpu.stat";
    let path = directory.join(name);
    match read_limited(&path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => match parse_cpu_stat(&content) {
            Ok(stat) => stat,
            Err(message) => {
                errors.push(SourceError { source: name.to_string(), message });
                CgroupCpuStat::default()
            }
        },
        Err(message) => {
            errors.push(SourceError { source: name.to_string(), message });
            CgroupCpuStat::default()
        }
    }
}

fn read_pressure(directory: &Path, name: &str) -> PsiResource {
    let path = directory.join(name);
    match read_limited(&path, MAX_CGROUP_FILE_BYTES) {
        Ok(content) => match parse_psi(&content) {
            Ok(psi) => psi,
            Err(message) => PsiResource { error: Some(message), ..PsiResource::default() },
        },
        Err(message) => PsiResource { error: Some(message), ..PsiResource::default() },
    }
}

fn parse_single_u64(content: &str) -> Option<u64> {
    let mut fields = content.split_whitespace();
    let value = fields.next()?.parse::<u64>().ok()?;
    if fields.next().is_some() {
        None
    } else {
        Some(value)
    }
}

pub(crate) fn parse_limit(content: &str) -> Option<CgroupLimit> {
    let mut fields = content.split_whitespace();
    let value = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    if value == "max" {
        Some(CgroupLimit::Unlimited)
    } else {
        value.parse::<u64>().ok().map(CgroupLimit::Limited)
    }
}

pub(crate) fn parse_cpu_max(content: &str) -> Option<CgroupCpuMax> {
    let mut fields = content.split_whitespace();
    let quota = fields.next()?;
    let period = fields.next()?.parse::<u64>().ok()?;
    if fields.next().is_some() || period == 0 {
        return None;
    }
    let quota = if quota == "max" {
        CgroupLimit::Unlimited
    } else {
        CgroupLimit::Limited(quota.parse::<u64>().ok()?)
    };
    Some(CgroupCpuMax { quota: Some(quota), period_us: Some(period) })
}

pub(crate) fn parse_cpu_stat(content: &str) -> Result<CgroupCpuStat, String> {
    let mut stat = CgroupCpuStat::default();
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let (Some(key), Some(value), None) = (fields.next(), fields.next(), fields.next()) else {
            return Err("invalid cpu.stat line".to_string());
        };
        let target = match key {
            "usage_usec" => &mut stat.usage_us,
            "user_usec" => &mut stat.user_us,
            "system_usec" => &mut stat.system_us,
            "nr_periods" => &mut stat.nr_periods,
            "nr_throttled" => &mut stat.nr_throttled,
            "throttled_usec" => &mut stat.throttled_us,
            "nr_bursts" => &mut stat.nr_bursts,
            "burst_usec" => &mut stat.burst_us,
            _ => continue,
        };
        *target = Some(value.parse::<u64>().map_err(|_| "invalid cpu.stat counter".to_string())?);
        stat.available = true;
    }
    if stat.available {
        Ok(stat)
    } else {
        Err("no supported cpu.stat counters".to_string())
    }
}

#[cfg(unix)]
fn directory_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|metadata| (metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn directory_identity(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|_| (0, 0))
}

#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_parse_mountinfo(content: &str) {
    let _ = parse_cgroup2_mounts(content);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn fixture() -> (TempDir, TempDir, PathBuf) {
        let proc_dir = TempDir::new().unwrap();
        let cgroup_dir = TempDir::new().unwrap();
        write(&proc_dir.path().join("123/cgroup"), "0::/demo/worker\n");
        write(&cgroup_dir.path().join("demo/worker/cgroup.controllers"), "cpu memory pids\n");
        write(&cgroup_dir.path().join("demo/worker/memory.current"), "1048576\n");
        write(&cgroup_dir.path().join("demo/worker/memory.max"), "max\n");
        write(&cgroup_dir.path().join("demo/worker/cpu.max"), "max 100000\n");
        write(
            &cgroup_dir.path().join("demo/worker/cpu.stat"),
            "usage_usec 10\nuser_usec 6\nsystem_usec 4\nnr_periods 2\nnr_throttled 1\nthrottled_usec 3\n",
        );
        write(&cgroup_dir.path().join("demo/worker/pids.current"), "7\n");
        write(&cgroup_dir.path().join("demo/worker/pids.max"), "64\n");
        write(
            &cgroup_dir.path().join("demo/worker/cpu.pressure"),
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
        );
        write(
            &cgroup_dir.path().join("demo/worker/memory.pressure"),
            "some avg10=1.00 avg60=0.50 avg300=0.25 total=10\nfull avg10=0.50 avg60=0.25 avg300=0.10 total=5\n",
        );
        write(
            &cgroup_dir.path().join("demo/worker/io.pressure"),
            "some avg10=2.00 avg60=1.00 avg300=0.50 total=20\nfull avg10=1.00 avg60=0.50 avg300=0.25 total=10\n",
        );
        let root = cgroup_dir.path().to_path_buf();
        (proc_dir, cgroup_dir, root)
    }

    #[test]
    fn parses_membership_limits_cpu_stat_and_pressure() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(snapshot.version, CgroupVersion::V2);
        assert!(snapshot.available, "{:?}", snapshot.error);
        assert_eq!(snapshot.path.as_deref(), Some("/demo/worker"));
        assert_eq!(snapshot.memory_current_bytes, Some(1_048_576));
        assert_eq!(snapshot.memory_max, Some(CgroupLimit::Unlimited));
        assert_eq!(
            snapshot.cpu_max,
            Some(CgroupCpuMax { quota: Some(CgroupLimit::Unlimited), period_us: Some(100_000) })
        );
        assert_eq!(snapshot.cpu_stat.nr_throttled, Some(1));
        assert_eq!(snapshot.cpu_stat.throttled_us, Some(3));
        assert_eq!(snapshot.pids_current, Some(7));
        assert_eq!(snapshot.pids_max, Some(CgroupLimit::Limited(64)));
        assert_eq!(snapshot.pressure.cpu.some.unwrap().total_us, 0);
        assert_eq!(snapshot.pressure.memory.full.unwrap().total_us, 5);
        assert!(snapshot.source_errors.is_empty(), "{:?}", snapshot.source_errors);
    }

    #[test]
    fn v1_only_and_missing_v2_are_unavailable_without_host_fallback() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        write(&proc_dir.path().join("123/cgroup"), "2:memory:/demo\n");
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(snapshot.version, CgroupVersion::V1);
        assert!(!snapshot.available);
        assert!(snapshot.error.unwrap().contains("v2"));
        assert!(snapshot.memory_current_bytes.is_none());
    }

    #[test]
    fn fake_proc_requires_cgroup_override() {
        let (proc_dir, _cgroup_dir, _root) = fixture();
        let snapshot = collect_with_roots("123", proc_dir.path(), None, true);
        assert!(!snapshot.available);
        assert!(snapshot.error.unwrap().contains("PROCPRISM_CGROUP_DIR"));
    }

    #[test]
    fn missing_malformed_and_zero_limits_stay_distinct() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        write(&root.join("demo/worker/memory.max"), "0\n");
        write(&root.join("demo/worker/pids.max"), "garbage\n");
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(snapshot.memory_max, Some(CgroupLimit::Limited(0)));
        assert_eq!(snapshot.pids_max, None);
        assert!(snapshot.source_errors.iter().any(|error| error.source == "pids.max"));
    }

    #[test]
    fn nested_cgroup_paths_and_mountinfo_are_handled() {
        assert_eq!(decode_escapes("/a\\040b\\011c"), "/a b\tc");
        assert!(safe_join(Path::new("/sys/fs/cgroup"), "../escape").is_err());
        let mounts = parse_cgroup2_mounts(
            "30 23 0:26 / /sys/fs/cgroup rw,nosuid - cgroup2 cgroup rw\n\
             31 23 0:26 /docker/abc /sys/fs/cgroup/docker rw - cgroup2 cgroup rw\n",
        );
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].root, "/");
        assert_eq!(mounts[0].mount_point, PathBuf::from("/sys/fs/cgroup"));
        assert_eq!(
            relative_to_mount_root("/docker/abc/child", "/docker/abc"),
            Some("child".to_string())
        );
        assert_eq!(relative_to_mount_root("/other", "/docker/abc"), None);
    }

    #[test]
    fn octal_escapes_above_255_are_emitted_literally() {
        assert_eq!(decode_escapes("\\400"), "\\400");
        assert_eq!(decode_escapes("\\777"), "\\777");
        assert_eq!(decode_escapes("/a\\400b\\040c\\303\\277"), "/a\\400b cÿ");
    }

    #[test]
    fn malformed_cpu_max_and_stat_are_rejected() {
        assert!(parse_cpu_max("100000 0\n").is_none());
        assert!(parse_cpu_max("max 100000 extra\n").is_none());
        assert!(parse_cpu_stat("nr_throttled nope\n").is_err());
        assert!(parse_cpu_stat("unknown 1\n").is_err());
    }

    #[test]
    fn read_limited_rejects_content_beyond_the_limit() {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("metric");
        fs::write(&path, b"12345\n").unwrap();
        assert_eq!(read_limited(&path, 6).unwrap(), "12345\n");
        let error = read_limited(&path, 5).unwrap_err();
        assert!(error.contains("too large"), "{error}");
        assert!(error.contains("truncated"), "{error}");
    }

    #[test]
    fn oversized_membership_with_valid_prefix_is_not_accepted() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        let mut content = b"0::/demo/worker\n".to_vec();
        content.resize(MAX_CGROUP_FILE_BYTES as usize, b' ');
        content.extend_from_slice(b"malformed trailing bytes");
        fs::write(proc_dir.path().join("123/cgroup"), content).unwrap();
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(snapshot.version, CgroupVersion::Unknown);
        assert!(!snapshot.available);
        assert!(snapshot.entries.is_empty());
        assert_eq!(snapshot.path, None);
        let error = snapshot.membership_error.as_deref().unwrap();
        assert!(error.contains("too large"), "{error}");
        assert!(error.contains("truncated"), "{error}");
    }

    #[test]
    fn oversized_metric_with_valid_prefix_is_not_accepted() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        let mut content = b"1048576\n".to_vec();
        content.resize(MAX_CGROUP_FILE_BYTES as usize, b' ');
        content.extend_from_slice(b"malformed trailing bytes");
        fs::write(root.join("demo/worker/memory.current"), content).unwrap();
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert!(snapshot.available, "{:?}", snapshot.error);
        assert_eq!(snapshot.memory_current_bytes, None);
        let error = snapshot
            .source_errors
            .iter()
            .find(|error| error.source == "memory.current")
            .expect("oversized memory.current should report a source error");
        assert!(error.message.contains("too large"), "{}", error.message);
        assert!(error.message.contains("truncated"), "{}", error.message);
    }

    #[test]
    fn missing_sources_stay_unavailable_with_explicit_reasons() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        fs::remove_file(root.join("demo/worker/memory.current")).unwrap();
        fs::remove_file(root.join("demo/worker/cpu.stat")).unwrap();
        fs::remove_file(root.join("demo/worker/cpu.pressure")).unwrap();
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert!(snapshot.available);
        assert_eq!(snapshot.memory_current_bytes, None);
        assert_eq!(snapshot.memory_max, Some(CgroupLimit::Unlimited));
        assert!(!snapshot.cpu_stat.available);
        assert!(!snapshot.pressure.cpu.available);
        assert!(snapshot.pressure.cpu.error.is_some());
        assert!(snapshot.source_errors.iter().any(|error| error.source == "memory.current"));
        assert!(snapshot.source_errors.iter().any(|error| error.source == "cpu.stat"));
    }

    #[test]
    fn membership_migration_is_re_read_for_each_snapshot() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        write(&root.join("other/memory.current"), "4096\n");
        write(&root.join("other/memory.max"), "8192\n");
        write(&root.join("other/cpu.max"), "max 100000\n");
        write(&root.join("other/pids.max"), "max\n");
        let first = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(first.path.as_deref(), Some("/demo/worker"));
        write(&proc_dir.path().join("123/cgroup"), "0::/other\n");
        let second = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert_eq!(second.path.as_deref(), Some("/other"));
        assert_eq!(second.memory_current_bytes, Some(4096));
        assert_eq!(second.memory_max, Some(CgroupLimit::Limited(8192)));
    }

    #[test]
    fn escaped_cgroup_paths_are_joined_inside_the_fixture_root() {
        let (proc_dir, _cgroup_dir, root) = fixture();
        write(&proc_dir.path().join("123/cgroup"), "0::/demo/worker\\040space\n");
        let snapshot = collect_with_roots("123", proc_dir.path(), Some(&root), true);
        assert!(!snapshot.available);
        assert_eq!(snapshot.path.as_deref(), Some("/demo/worker space"));
        assert!(snapshot.error.unwrap().contains("not accessible"));
    }
}
