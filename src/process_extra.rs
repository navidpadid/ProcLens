use std::fs;
use std::io;
use std::path::Path;

use crate::config::proc_root;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ProcessExtra {
    pub status: ExtendedStatus,
    pub schedstat: Option<SchedStat>,
    pub smaps_rollup: Option<SmapsRollup>,
    pub smaps_error: Option<String>,
    pub cgroups: Vec<CgroupEntry>,
    pub cgroup_error: Option<String>,
    pub namespaces: Vec<NamespaceEntry>,
    pub security: SecurityInfo,
    pub paths: ProcessPaths,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ExtendedStatus {
    pub vm_peak_kb: Option<u64>,
    pub vm_hwm_kb: Option<u64>,
    pub vm_data_kb: Option<u64>,
    pub vm_stk_kb: Option<u64>,
    pub vm_exe_kb: Option<u64>,
    pub vm_lib_kb: Option<u64>,
    pub vm_pte_kb: Option<u64>,
    pub vm_lck_kb: Option<u64>,
    pub vm_pin_kb: Option<u64>,
    pub hugetlb_kb: Option<u64>,
    pub voluntary_ctxt_switches: Option<u64>,
    pub nonvoluntary_ctxt_switches: Option<u64>,
    pub threads: Option<u64>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SchedStat {
    pub running_ns: u64,
    pub waiting_ns: u64,
    pub timeslices: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SmapsRollup {
    pub rss_kb: Option<u64>,
    pub pss_kb: Option<u64>,
    pub pss_anon_kb: Option<u64>,
    pub pss_file_kb: Option<u64>,
    pub pss_shmem_kb: Option<u64>,
    pub shared_clean_kb: Option<u64>,
    pub shared_dirty_kb: Option<u64>,
    pub private_clean_kb: Option<u64>,
    pub private_dirty_kb: Option<u64>,
    pub referenced_kb: Option<u64>,
    pub anonymous_kb: Option<u64>,
    pub lazy_free_kb: Option<u64>,
    pub anon_huge_pages_kb: Option<u64>,
    pub shared_hugetlb_kb: Option<u64>,
    pub private_hugetlb_kb: Option<u64>,
    pub swap_kb: Option<u64>,
    pub swap_pss_kb: Option<u64>,
    pub locked_kb: Option<u64>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CgroupEntry {
    pub id: u32,
    pub controllers: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NamespaceEntry {
    pub kind: String,
    pub id: Option<u64>,
    pub same_as_self: Option<bool>,
    pub raw: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CapabilitySet {
    pub raw: String,
    pub value: Option<u64>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SecurityInfo {
    pub uid_real: Option<u32>,
    pub uid_effective: Option<u32>,
    pub uid_saved: Option<u32>,
    pub uid_fs: Option<u32>,
    pub gid_real: Option<u32>,
    pub gid_effective: Option<u32>,
    pub gid_saved: Option<u32>,
    pub gid_fs: Option<u32>,
    pub groups: Vec<u32>,
    pub groups_known: bool,
    pub tracer_pid: Option<u32>,
    pub cap_inheritable: CapabilitySet,
    pub cap_permitted: CapabilitySet,
    pub cap_effective: CapabilitySet,
    pub cap_bounding: CapabilitySet,
    pub cap_ambient: CapabilitySet,
    pub no_new_privs: Option<bool>,
    pub seccomp: Option<u32>,
    pub seccomp_filters: Option<u64>,
    pub lsm_context: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ProcessPaths {
    pub cwd: Option<String>,
    pub root: Option<String>,
    pub exe: Option<String>,
}

const NAMESPACE_KINDS: [&str; 10] = [
    "cgroup",
    "ipc",
    "mnt",
    "net",
    "pid",
    "pid_for_children",
    "time",
    "time_for_children",
    "user",
    "uts",
];

impl ProcessExtra {
    pub fn collect(pid: &str) -> Self {
        let root = proc_root();
        let base = root.join(pid);
        let (status, mut security) = fs::read(base.join("status"))
            .ok()
            .map(|bytes| parse_status(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default();
        security.lsm_context = read_lsm_context(&base);

        let schedstat = read_schedstat(&base);
        let (smaps_rollup, smaps_error) = read_smaps_rollup(&base);
        let (cgroups, cgroup_error) = read_cgroups(&base);
        let namespaces =
            NAMESPACE_KINDS.iter().map(|kind| read_namespace(&root, &base, kind)).collect();
        let paths = ProcessPaths {
            cwd: read_link(&base.join("cwd")),
            root: read_link(&base.join("root")),
            exe: read_link(&base.join("exe")),
        };

        Self {
            status,
            schedstat,
            smaps_rollup,
            smaps_error,
            cgroups,
            cgroup_error,
            namespaces,
            security,
            paths,
        }
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|error| format!("failed to read {}: {error}", path.display()))
}

fn read_link(path: &Path) -> Option<String> {
    fs::read_link(path).ok().map(|target| target.to_string_lossy().into_owned())
}

fn parse_kb(value: &str) -> Option<u64> {
    let mut parts = value.split_whitespace();
    let amount = parts.next()?.parse::<u64>().ok()?;
    if parts.next()? != "kB" || parts.next().is_some() {
        return None;
    }
    Some(amount)
}

fn parse_first<T: std::str::FromStr>(value: &str) -> Option<T> {
    value.split_whitespace().next()?.parse().ok()
}

fn parse_capability(raw: String) -> CapabilitySet {
    let value = {
        let digits = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")).unwrap_or(&raw);
        if digits.is_empty() {
            None
        } else {
            u64::from_str_radix(digits, 16).ok()
        }
    };
    CapabilitySet { raw, value }
}

fn parse_status(content: &str) -> (ExtendedStatus, SecurityInfo) {
    let mut status = ExtendedStatus::default();
    let mut security = SecurityInfo::default();

    for line in content.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "VmPeak" => status.vm_peak_kb = parse_kb(value),
            "VmHWM" => status.vm_hwm_kb = parse_kb(value),
            "VmData" => status.vm_data_kb = parse_kb(value),
            "VmStk" => status.vm_stk_kb = parse_kb(value),
            "VmExe" => status.vm_exe_kb = parse_kb(value),
            "VmLib" => status.vm_lib_kb = parse_kb(value),
            "VmPTE" => status.vm_pte_kb = parse_kb(value),
            "VmLck" => status.vm_lck_kb = parse_kb(value),
            "VmPin" => status.vm_pin_kb = parse_kb(value),
            "HugetlbPages" => status.hugetlb_kb = parse_kb(value),
            "voluntary_ctxt_switches" => status.voluntary_ctxt_switches = parse_first(value),
            "nonvoluntary_ctxt_switches" => status.nonvoluntary_ctxt_switches = parse_first(value),
            "Threads" => status.threads = parse_first(value),
            "Uid" => {
                let mut fields = value.split_whitespace();
                security.uid_real = fields.next().and_then(|v| v.parse().ok());
                security.uid_effective = fields.next().and_then(|v| v.parse().ok());
                security.uid_saved = fields.next().and_then(|v| v.parse().ok());
                security.uid_fs = fields.next().and_then(|v| v.parse().ok());
            }
            "Gid" => {
                let mut fields = value.split_whitespace();
                security.gid_real = fields.next().and_then(|v| v.parse().ok());
                security.gid_effective = fields.next().and_then(|v| v.parse().ok());
                security.gid_saved = fields.next().and_then(|v| v.parse().ok());
                security.gid_fs = fields.next().and_then(|v| v.parse().ok());
            }
            "Groups" => {
                security.groups =
                    value.split_whitespace().filter_map(|group| group.parse().ok()).collect();
                security.groups_known = true;
            }
            "TracerPid" => security.tracer_pid = parse_first(value),
            "CapInh" => {
                security.cap_inheritable =
                    parse_capability(value.split_whitespace().next().unwrap_or("").to_string())
            }
            "CapPrm" => {
                security.cap_permitted =
                    parse_capability(value.split_whitespace().next().unwrap_or("").to_string())
            }
            "CapEff" => {
                security.cap_effective =
                    parse_capability(value.split_whitespace().next().unwrap_or("").to_string())
            }
            "CapBnd" => {
                security.cap_bounding =
                    parse_capability(value.split_whitespace().next().unwrap_or("").to_string())
            }
            "CapAmb" => {
                security.cap_ambient =
                    parse_capability(value.split_whitespace().next().unwrap_or("").to_string())
            }
            "NoNewPrivs" => {
                security.no_new_privs = match value.split_whitespace().next() {
                    Some("0") => Some(false),
                    Some("1") => Some(true),
                    _ => None,
                }
            }
            "Seccomp" => security.seccomp = parse_first(value),
            "Seccomp_filters" => security.seccomp_filters = parse_first(value),
            _ => {}
        }
    }

    (status, security)
}

fn read_schedstat(base: &Path) -> Option<SchedStat> {
    let content = read_text(&base.join("schedstat")).ok()?;
    let mut fields = content.split_whitespace();
    Some(SchedStat {
        running_ns: fields.next()?.parse().ok()?,
        waiting_ns: fields.next()?.parse().ok()?,
        timeslices: fields.next()?.parse().ok()?,
    })
}

fn parse_smaps_rollup(content: &str) -> Result<SmapsRollup, String> {
    let mut lines = content.lines();
    let header = lines.next().ok_or_else(|| "smaps_rollup is empty".to_string())?;
    if !header.contains("[rollup]") {
        return Err("smaps_rollup header is missing [rollup]".to_string());
    }

    let mut rollup = SmapsRollup::default();
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let slot = match key.trim() {
            "Rss" => &mut rollup.rss_kb,
            "Pss" => &mut rollup.pss_kb,
            "Pss_Anon" => &mut rollup.pss_anon_kb,
            "Pss_File" => &mut rollup.pss_file_kb,
            "Pss_Shmem" => &mut rollup.pss_shmem_kb,
            "Shared_Clean" => &mut rollup.shared_clean_kb,
            "Shared_Dirty" => &mut rollup.shared_dirty_kb,
            "Private_Clean" => &mut rollup.private_clean_kb,
            "Private_Dirty" => &mut rollup.private_dirty_kb,
            "Referenced" => &mut rollup.referenced_kb,
            "Anonymous" => &mut rollup.anonymous_kb,
            "LazyFree" => &mut rollup.lazy_free_kb,
            "AnonHugePages" => &mut rollup.anon_huge_pages_kb,
            "Shared_Hugetlb" => &mut rollup.shared_hugetlb_kb,
            "Private_Hugetlb" => &mut rollup.private_hugetlb_kb,
            "Swap" => &mut rollup.swap_kb,
            "SwapPss" => &mut rollup.swap_pss_kb,
            "Locked" => &mut rollup.locked_kb,
            _ => continue,
        };
        *slot =
            Some(parse_kb(value).ok_or_else(|| format!("invalid smaps_rollup value for {key}"))?);
    }
    Ok(rollup)
}

fn read_smaps_rollup(base: &Path) -> (Option<SmapsRollup>, Option<String>) {
    match read_text(&base.join("smaps_rollup")) {
        Ok(content) => match parse_smaps_rollup(&content) {
            Ok(rollup) => (Some(rollup), None),
            Err(error) => (None, Some(error)),
        },
        Err(error) => (None, Some(error)),
    }
}

fn parse_cgroups(content: &str) -> (Vec<CgroupEntry>, Option<String>) {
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

fn read_cgroups(base: &Path) -> (Vec<CgroupEntry>, Option<String>) {
    match read_text(&base.join("cgroup")) {
        Ok(content) => parse_cgroups(&content),
        Err(error) => (Vec::new(), Some(error)),
    }
}

fn parse_namespace_target(raw: &str) -> Option<u64> {
    let body = raw.strip_suffix(']')?;
    let (kind, inode) = body.split_once(":[")?;
    if kind.is_empty()
        || !kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        || inode.is_empty()
        || !inode.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    inode.parse().ok()
}

fn read_namespace(root: &Path, base: &Path, kind: &str) -> NamespaceEntry {
    let path = base.join("ns").join(kind);
    let target = match fs::read_link(&path) {
        Ok(target) => target,
        Err(error) => {
            return NamespaceEntry {
                kind: kind.to_string(),
                error: Some(read_link_error(&path, error)),
                ..NamespaceEntry::default()
            }
        }
    };

    let raw = target.to_string_lossy().into_owned();
    let id = parse_namespace_target(&raw);
    let error = id.is_none().then(|| format!("invalid namespace target for {kind}: {raw}"));
    let self_path = root.join("self").join("ns").join(kind);
    let same_as_self = fs::read_link(self_path).ok().map(|self_target| {
        let self_raw = self_target.to_string_lossy();
        self_raw.as_ref() == raw.as_str()
    });

    NamespaceEntry { kind: kind.to_string(), id, same_as_self, raw, error }
}

fn read_link_error(path: &Path, error: io::Error) -> String {
    format!("failed to read link {}: {error}", path.display())
}

fn read_lsm_context(base: &Path) -> Option<String> {
    let content = read_text(&base.join("attr").join("current")).ok()?;
    let context = content.trim();
    if context.is_empty() {
        None
    } else {
        Some(context.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn write_file(root: &Path, name: &str, content: &str) {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn make_link(root: &Path, name: &str, target: &str) {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        symlink(target, path).unwrap();
    }

    fn with_proc_root<F: FnOnce(&Path)>(f: F) {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let dir = TempDir::new().unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());
        f(dir.path());
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    fn namespace<'a>(extra: &'a ProcessExtra, kind: &str) -> &'a NamespaceEntry {
        extra.namespaces.iter().find(|entry| entry.kind == kind).unwrap()
    }

    #[test]
    fn parses_full_extended_status_and_security() {
        let content = "Name:\tworker\n\
VmPeak:\t  1000 kB\n\
VmHWM:\t   900 kB\n\
VmData:\t   800 kB\n\
VmStk:\t   132 kB\n\
VmExe:\t   400 kB\n\
VmLib:\t   200 kB\n\
VmPTE:\t    40 kB\n\
VmLck:\t    12 kB\n\
VmPin:\t     8 kB\n\
HugetlbPages:\t  2048 kB\n\
Threads:\t7\n\
voluntary_ctxt_switches:\t123\n\
nonvoluntary_ctxt_switches:\t45\n\
Uid:\t1000\t1001\t1002\t1003\n\
Gid:\t2000\t2001\t2002\t2003\n\
Groups:\t1 2 4294967295\n\
TracerPid:\t99\n\
CapInh:\t0000000000000001\n\
CapPrm:\t0x00000000000000ff\n\
CapEff:\t0000000000000000\n\
CapBnd:\t000001ffffffffff\n\
CapAmb:\t0000000000000000\n\
NoNewPrivs:\t1\n\
Seccomp:\t2\n\
Seccomp_filters:\t3\n";
        let (status, security) = parse_status(content);
        assert_eq!(status.vm_peak_kb, Some(1000));
        assert_eq!(status.vm_hwm_kb, Some(900));
        assert_eq!(status.vm_data_kb, Some(800));
        assert_eq!(status.vm_stk_kb, Some(132));
        assert_eq!(status.vm_exe_kb, Some(400));
        assert_eq!(status.vm_lib_kb, Some(200));
        assert_eq!(status.vm_pte_kb, Some(40));
        assert_eq!(status.vm_lck_kb, Some(12));
        assert_eq!(status.vm_pin_kb, Some(8));
        assert_eq!(status.hugetlb_kb, Some(2048));
        assert_eq!(status.voluntary_ctxt_switches, Some(123));
        assert_eq!(status.nonvoluntary_ctxt_switches, Some(45));
        assert_eq!(status.threads, Some(7));
        assert_eq!(security.uid_real, Some(1000));
        assert_eq!(security.uid_effective, Some(1001));
        assert_eq!(security.uid_saved, Some(1002));
        assert_eq!(security.uid_fs, Some(1003));
        assert_eq!(security.gid_real, Some(2000));
        assert_eq!(security.gid_effective, Some(2001));
        assert_eq!(security.gid_saved, Some(2002));
        assert_eq!(security.gid_fs, Some(2003));
        assert_eq!(security.groups, vec![1, 2, u32::MAX]);
        assert!(security.groups_known);
        assert_eq!(security.tracer_pid, Some(99));
        assert_eq!(security.cap_inheritable.raw, "0000000000000001");
        assert_eq!(security.cap_inheritable.value, Some(1));
        assert_eq!(security.cap_permitted.raw, "0x00000000000000ff");
        assert_eq!(security.cap_permitted.value, Some(255));
        assert_eq!(security.cap_effective.raw, "0000000000000000");
        assert_eq!(security.cap_effective.value, Some(0));
        assert_eq!(security.cap_bounding.raw, "000001ffffffffff");
        assert_eq!(security.cap_bounding.value, Some(0x1ffffffffff));
        assert_eq!(security.cap_ambient.value, Some(0));
        assert_eq!(security.no_new_privs, Some(true));
        assert_eq!(security.seccomp, Some(2));
        assert_eq!(security.seccomp_filters, Some(3));
    }

    #[test]
    fn partial_and_malformed_status_values_stay_optional() {
        let content = "VmPeak:\tnope kB\n\
VmSize:\t1024 MB\n\
VmData:\t512 kB\n\
Threads:\tmany\n\
Uid:\tbad\t1001\n\
Gid:\t1\t2\tx\n\
Groups:\t10 bad 11\n\
CapEff:\tnot-hex\n\
NoNewPrivs:\t2\n\
Seccomp:\tnope\n\
Seccomp_filters:\tnope\n";
        let (status, security) = parse_status(content);
        assert_eq!(status.vm_peak_kb, None);
        assert_eq!(status.vm_data_kb, Some(512));
        assert_eq!(status.vm_hwm_kb, None);
        assert_eq!(status.threads, None);
        assert_eq!(security.uid_real, None);
        assert_eq!(security.uid_effective, Some(1001));
        assert_eq!(security.uid_saved, None);
        assert_eq!(security.gid_real, Some(1));
        assert_eq!(security.gid_effective, Some(2));
        assert_eq!(security.gid_saved, None);
        assert_eq!(security.groups, vec![10, 11]);
        assert_eq!(security.cap_effective.raw, "not-hex");
        assert_eq!(security.cap_effective.value, None);
        assert_eq!(security.no_new_privs, None);
        assert_eq!(security.seccomp, None);
        assert_eq!(security.seccomp_filters, None);
        assert_eq!(security.lsm_context, None);
        assert!(security.groups_known);

        let (_, security) = parse_status("Groups:\t\n");
        assert!(security.groups_known);
        assert!(security.groups.is_empty());

        let (_, security) = parse_status("Name:\tworker\n");
        assert!(!security.groups_known);
    }

    #[test]
    fn parses_smaps_rollup_with_all_supported_keys() {
        let content = "00400000-00401000 r--p 00000000 00:00 0 [rollup]\n\
Rss: 100 kB\n\
Pss: 90 kB\n\
Pss_Anon: 80 kB\n\
Pss_File: 9 kB\n\
Pss_Shmem: 1 kB\n\
Shared_Clean: 10 kB\n\
Shared_Dirty: 11 kB\n\
Private_Clean: 12 kB\n\
Private_Dirty: 13 kB\n\
Referenced: 14 kB\n\
Anonymous: 15 kB\n\
LazyFree: 16 kB\n\
AnonHugePages: 17 kB\n\
Shared_Hugetlb: 18 kB\n\
Private_Hugetlb: 19 kB\n\
Swap: 20 kB\n\
SwapPss: 21 kB\n\
Locked: 22 kB\n\
Unknown: 999 kB\n";
        let rollup = parse_smaps_rollup(content).unwrap();
        assert_eq!(rollup.rss_kb, Some(100));
        assert_eq!(rollup.pss_kb, Some(90));
        assert_eq!(rollup.pss_anon_kb, Some(80));
        assert_eq!(rollup.pss_file_kb, Some(9));
        assert_eq!(rollup.pss_shmem_kb, Some(1));
        assert_eq!(rollup.shared_clean_kb, Some(10));
        assert_eq!(rollup.shared_dirty_kb, Some(11));
        assert_eq!(rollup.private_clean_kb, Some(12));
        assert_eq!(rollup.private_dirty_kb, Some(13));
        assert_eq!(rollup.referenced_kb, Some(14));
        assert_eq!(rollup.anonymous_kb, Some(15));
        assert_eq!(rollup.lazy_free_kb, Some(16));
        assert_eq!(rollup.anon_huge_pages_kb, Some(17));
        assert_eq!(rollup.shared_hugetlb_kb, Some(18));
        assert_eq!(rollup.private_hugetlb_kb, Some(19));
        assert_eq!(rollup.swap_kb, Some(20));
        assert_eq!(rollup.swap_pss_kb, Some(21));
        assert_eq!(rollup.locked_kb, Some(22));
    }

    #[test]
    fn smaps_rollup_missing_optional_keys_are_none() {
        let rollup =
            parse_smaps_rollup("00400000-00401000 r--p 00000000 00:00 0 [rollup]\n").unwrap();
        assert_eq!(rollup.rss_kb, None);
        assert_eq!(rollup.pss_kb, None);
        assert_eq!(rollup.locked_kb, None);
    }

    #[test]
    fn smaps_rollup_rejects_bad_header_and_malformed_known_values() {
        assert!(parse_smaps_rollup("").is_err());
        assert!(parse_smaps_rollup("Rss: 1 kB\n").is_err());
        for line in ["Rss: 1 MB\n", "Rss: nope kB\n", "Rss: 1\n", "Rss: 1 kB extra\n"] {
            let content = format!("path [rollup]\n{line}");
            assert!(parse_smaps_rollup(&content).is_err(), "accepted {line:?}");
        }

        with_proc_root(|root| {
            write_file(root, "123/smaps_rollup", "Rss: 1 kB\n");
            let extra = ProcessExtra::collect("123");
            assert!(extra.smaps_rollup.is_none());
            assert!(extra.smaps_error.is_some());
        });
    }

    #[test]
    fn parses_cgroup_v1_v2_and_paths_containing_colons() {
        let (entries, error) =
            parse_cgroups("2:cpu,cpuacct:/daemons\n3:memory:/daemons/worker\n0::/user.slice/a:b\n");
        assert_eq!(error, None);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].id, 2);
        assert_eq!(entries[0].controllers, vec!["cpu", "cpuacct"]);
        assert_eq!(entries[0].path, "/daemons");
        assert_eq!(entries[1].id, 3);
        assert_eq!(entries[1].controllers, vec!["memory"]);
        assert_eq!(entries[2].id, 0);
        assert!(entries[2].controllers.is_empty());
        assert_eq!(entries[2].path, "/user.slice/a:b");

        let (entries, error) = parse_cgroups("bad-line\nnot-an-id::/path\n");
        assert!(entries.is_empty());
        assert!(error.is_some());
    }

    #[test]
    fn parses_schedstat_and_rejects_incomplete_or_invalid_values() {
        assert!(read_schedstat(Path::new("/definitely/missing")).is_none());

        with_proc_root(|root| {
            write_file(root, "123/schedstat", "100 200 3\n");
            let schedstat = ProcessExtra::collect("123").schedstat.unwrap();
            assert_eq!(schedstat.running_ns, 100);
            assert_eq!(schedstat.waiting_ns, 200);
            assert_eq!(schedstat.timeslices, 3);

            for content in ["", "1 2\n", "1 nope 3\n"] {
                write_file(root, "123/schedstat", content);
                assert!(ProcessExtra::collect("123").schedstat.is_none());
            }
        });
    }

    #[test]
    fn parses_namespace_targets_and_compares_with_self() {
        assert_eq!(parse_namespace_target("pid:[4026531836]"), Some(4_026_531_836));
        assert_eq!(parse_namespace_target("net:[0]"), Some(0));
        assert_eq!(parse_namespace_target("pid_for_children:[12]"), Some(12));
        assert_eq!(parse_namespace_target("invalid"), None);
        assert_eq!(parse_namespace_target("pid:[]"), None);
        assert_eq!(parse_namespace_target("pid:[abc]"), None);
        assert_eq!(parse_namespace_target(":[12]"), None);

        with_proc_root(|root| {
            make_link(root, "123/ns/pid", "pid:[100]");
            make_link(root, "self/ns/pid", "pid:[100]");
            make_link(root, "123/ns/net", "net:[200]");
            make_link(root, "self/ns/net", "net:[201]");
            make_link(root, "123/ns/mnt", "mnt:[300]");
            make_link(root, "123/ns/ipc", "malformed");

            let extra = ProcessExtra::collect("123");
            assert_eq!(extra.namespaces.len(), NAMESPACE_KINDS.len());
            let pid = namespace(&extra, "pid");
            assert_eq!(pid.id, Some(100));
            assert_eq!(pid.raw, "pid:[100]");
            assert_eq!(pid.same_as_self, Some(true));
            assert_eq!(pid.error, None);

            let net = namespace(&extra, "net");
            assert_eq!(net.same_as_self, Some(false));

            let mnt = namespace(&extra, "mnt");
            assert_eq!(mnt.id, Some(300));
            assert_eq!(mnt.same_as_self, None);

            let ipc = namespace(&extra, "ipc");
            assert_eq!(ipc.id, None);
            assert_eq!(ipc.raw, "malformed");
            assert!(ipc.error.is_some());

            let uts = namespace(&extra, "uts");
            assert_eq!(uts.raw, "");
            assert!(uts.error.is_some());
        });
    }

    #[test]
    fn collects_lsm_context_and_process_paths() {
        with_proc_root(|root| {
            write_file(root, "123/attr/current", "system_u:system_r:sshd_t:s0\n");
            make_link(root, "123/cwd", "/var/lib/app");
            make_link(root, "123/root", "/");
            make_link(root, "123/exe", "/usr/bin/app");

            let extra = ProcessExtra::collect("123");
            assert_eq!(extra.security.lsm_context.as_deref(), Some("system_u:system_r:sshd_t:s0"));
            assert_eq!(extra.paths.cwd.as_deref(), Some("/var/lib/app"));
            assert_eq!(extra.paths.root.as_deref(), Some("/"));
            assert_eq!(extra.paths.exe.as_deref(), Some("/usr/bin/app"));
        });
    }

    #[test]
    fn missing_files_do_not_panic_and_capture_errors() {
        with_proc_root(|root| {
            let extra = ProcessExtra::collect("404");
            assert_eq!(extra.status.threads, None);
            assert!(extra.schedstat.is_none());
            assert!(extra.smaps_rollup.is_none());
            assert!(extra.smaps_error.is_some());
            assert!(extra.cgroups.is_empty());
            assert!(extra.cgroup_error.is_some());
            assert_eq!(extra.namespaces.len(), NAMESPACE_KINDS.len());
            assert!(extra.namespaces.iter().all(|entry| entry.error.is_some()));
            assert_eq!(extra.security.lsm_context, None);
            assert_eq!(extra.paths.cwd, None);
            assert_eq!(extra.paths.root, None);
            assert_eq!(extra.paths.exe, None);
            assert!(root.exists());
        });
    }
}
