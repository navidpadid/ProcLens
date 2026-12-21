use crate::config::proc_root;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SourceError {
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SystemSnapshot {
    pub uptime_secs: Option<f64>,
    pub load: LoadAverage,
    pub cpu: CpuSnapshot,
    pub memory: SystemMemory,
    pub vmstat: VmStat,
    pub pressure: SystemPressure,
    pub errors: Vec<SourceError>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct LoadAverage {
    pub available: bool,
    pub one: Option<f64>,
    pub five: Option<f64>,
    pub fifteen: Option<f64>,
    pub runnable: Option<u32>,
    pub total_entities: Option<u32>,
    pub last_pid: Option<u32>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
    pub guest: u64,
    pub guest_nice: u64,
}

impl CpuTimes {
    fn accounted(&self) -> [u64; 8] {
        [
            self.user,
            self.nice,
            self.system,
            self.idle,
            self.iowait,
            self.irq,
            self.softirq,
            self.steal,
        ]
    }

    fn total(&self) -> u64 {
        self.accounted().iter().fold(0u64, |total, value| total.saturating_add(*value))
    }
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct CpuUsage {
    pub busy: u32,
    pub user: u32,
    pub system: u32,
    pub iowait: u32,
    pub steal: u32,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CoreCpu {
    pub times: CpuTimes,
    pub usage: Option<CpuUsage>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CpuSnapshot {
    pub available: bool,
    pub aggregate: CpuTimes,
    pub cores: BTreeMap<u32, CoreCpu>,
    pub usage: Option<CpuUsage>,
    pub context_switches: Option<u64>,
    pub processes_started: Option<u64>,
    pub procs_running: Option<u32>,
    pub procs_blocked: Option<u32>,
    pub boot_time: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct CpuSample {
    pub at: Instant,
    pub aggregate: CpuTimes,
    pub cores: BTreeMap<u32, CpuTimes>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SystemMemory {
    pub available: bool,
    pub total_kb: Option<u64>,
    pub available_kb: Option<u64>,
    pub free_kb: Option<u64>,
    pub buffers_kb: Option<u64>,
    pub cached_kb: Option<u64>,
    pub swap_cached_kb: Option<u64>,
    pub swap_total_kb: Option<u64>,
    pub swap_free_kb: Option<u64>,
    pub active_kb: Option<u64>,
    pub inactive_kb: Option<u64>,
    pub dirty_kb: Option<u64>,
    pub writeback_kb: Option<u64>,
    pub anon_pages_kb: Option<u64>,
    pub mapped_kb: Option<u64>,
    pub shmem_kb: Option<u64>,
    pub slab_kb: Option<u64>,
    pub sreclaimable_kb: Option<u64>,
    pub sunreclaim_kb: Option<u64>,
    pub kernel_stack_kb: Option<u64>,
    pub page_tables_kb: Option<u64>,
    pub commit_limit_kb: Option<u64>,
    pub committed_as_kb: Option<u64>,
    pub anon_huge_pages_kb: Option<u64>,
    pub huge_pages_total: Option<u64>,
    pub huge_pages_free: Option<u64>,
    pub huge_page_size_kb: Option<u64>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct VmRates {
    pub valid: bool,
    pub faults_per_sec: u64,
    pub major_faults_per_sec: u64,
    pub swap_in_per_sec: u64,
    pub swap_out_per_sec: u64,
    pub oom_kills_per_sec: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct VmStat {
    pub available: bool,
    pub pgfault: Option<u64>,
    pub pgmajfault: Option<u64>,
    pub pswpin: Option<u64>,
    pub pswpout: Option<u64>,
    pub pgscan_kswapd: Option<u64>,
    pub pgscan_direct: Option<u64>,
    pub pgsteal_kswapd: Option<u64>,
    pub pgsteal_direct: Option<u64>,
    pub oom_kill: Option<u64>,
    pub workingset_refault_anon: Option<u64>,
    pub workingset_refault_file: Option<u64>,
    pub rates: VmRates,
}

#[derive(Debug, Clone)]
pub struct VmSample {
    pub at: Instant,
    pub pgfault: u64,
    pub pgmajfault: u64,
    pub pswpin: u64,
    pub pswpout: u64,
    pub oom_kill: u64,
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct PsiLine {
    pub avg10: u32,
    pub avg60: u32,
    pub avg300: u32,
    pub total_us: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct PsiResource {
    pub available: bool,
    pub some: Option<PsiLine>,
    pub full: Option<PsiLine>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SystemPressure {
    pub cpu: PsiResource,
    pub memory: PsiResource,
    pub io: PsiResource,
}

impl SystemSnapshot {
    pub fn collect() -> Self {
        let root = proc_root();
        let mut snapshot = Self::default();
        snapshot.uptime_secs = read_uptime(&root, &mut snapshot.errors);
        snapshot.load = read_loadavg(&root, &mut snapshot.errors);
        snapshot.cpu = read_cpu_stat(&root, &mut snapshot.errors);
        snapshot.memory = read_meminfo(&root, &mut snapshot.errors);
        snapshot.vmstat = read_vmstat(&root, &mut snapshot.errors);
        snapshot.pressure = SystemPressure {
            cpu: read_psi(&root, "cpu"),
            memory: read_psi(&root, "memory"),
            io: read_psi(&root, "io"),
        };
        snapshot
    }

    pub fn sample_cpu(&mut self, slot: &mut Option<CpuSample>, now: Instant) {
        if !self.cpu.available {
            self.cpu.usage = None;
            for core in self.cpu.cores.values_mut() {
                core.usage = None;
            }
            *slot = None;
            return;
        }
        let current = CpuSample {
            at: now,
            aggregate: self.cpu.aggregate.clone(),
            cores: self.cpu.cores.iter().map(|(id, core)| (*id, core.times.clone())).collect(),
        };
        if let Some(previous) = slot.as_ref() {
            self.cpu.usage = cpu_usage(&previous.aggregate, &current.aggregate);
            for (id, core) in &mut self.cpu.cores {
                core.usage =
                    previous.cores.get(id).and_then(|previous| cpu_usage(previous, &core.times));
            }
        }
        *slot = Some(current);
    }

    pub fn sample_vmstat(&mut self, slot: &mut Option<VmSample>, now: Instant) {
        let Some(current) = vm_sample(&self.vmstat, now) else {
            self.vmstat.rates = VmRates::default();
            *slot = None;
            return;
        };
        if let Some(previous) = slot.as_ref() {
            let elapsed_ns = now.saturating_duration_since(previous.at).as_nanos();
            let counters = [
                current.pgfault,
                current.pgmajfault,
                current.pswpin,
                current.pswpout,
                current.oom_kill,
            ];
            let previous_counters = [
                previous.pgfault,
                previous.pgmajfault,
                previous.pswpin,
                previous.pswpout,
                previous.oom_kill,
            ];
            if elapsed_ns > 0
                && counters.iter().zip(previous_counters).all(|(now, old)| *now >= old)
            {
                self.vmstat.rates = VmRates {
                    valid: true,
                    faults_per_sec: rate(current.pgfault, previous.pgfault, elapsed_ns),
                    major_faults_per_sec: rate(current.pgmajfault, previous.pgmajfault, elapsed_ns),
                    swap_in_per_sec: rate(current.pswpin, previous.pswpin, elapsed_ns),
                    swap_out_per_sec: rate(current.pswpout, previous.pswpout, elapsed_ns),
                    oom_kills_per_sec: rate(current.oom_kill, previous.oom_kill, elapsed_ns),
                };
            } else {
                self.vmstat.rates = VmRates::default();
            }
        }
        *slot = Some(current);
    }
}

fn read_uptime(root: &Path, errors: &mut Vec<SourceError>) -> Option<f64> {
    let path = root.join("uptime");
    match read_text(&path) {
        Ok(content) => parse_uptime(&content).or_else(|| {
            errors.push(source_error("uptime", "invalid uptime data"));
            None
        }),
        Err(message) => {
            errors.push(source_error("uptime", message));
            None
        }
    }
}

fn parse_uptime(content: &str) -> Option<f64> {
    let value = content.split_whitespace().next()?.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn read_loadavg(root: &Path, errors: &mut Vec<SourceError>) -> LoadAverage {
    let path = root.join("loadavg");
    match read_text(&path) {
        Ok(content) => match parse_loadavg(&content) {
            Some(load) => load,
            None => {
                errors.push(source_error("loadavg", "invalid loadavg data"));
                LoadAverage::default()
            }
        },
        Err(message) => {
            errors.push(source_error("loadavg", message));
            LoadAverage::default()
        }
    }
}

fn parse_loadavg(content: &str) -> Option<LoadAverage> {
    let mut fields = content.split_whitespace();
    let one = fields.next()?.parse::<f64>().ok()?;
    let five = fields.next()?.parse::<f64>().ok()?;
    let fifteen = fields.next()?.parse::<f64>().ok()?;
    if ![one, five, fifteen].iter().all(|value| value.is_finite() && *value >= 0.0) {
        return None;
    }
    let entities = fields.next()?;
    let (runnable, total) = entities.split_once('/')?;
    Some(LoadAverage {
        available: true,
        one: Some(one),
        five: Some(five),
        fifteen: Some(fifteen),
        runnable: runnable.parse().ok(),
        total_entities: total.parse().ok(),
        last_pid: fields.next().and_then(|value| value.parse().ok()),
    })
}

fn read_cpu_stat(root: &Path, errors: &mut Vec<SourceError>) -> CpuSnapshot {
    let path = root.join("stat");
    match read_text(&path) {
        Ok(content) => match parse_cpu_stat(&content) {
            Some(cpu) => cpu,
            None => {
                errors.push(source_error("stat", "invalid CPU statistics"));
                CpuSnapshot::default()
            }
        },
        Err(message) => {
            errors.push(source_error("stat", message));
            CpuSnapshot::default()
        }
    }
}

fn parse_cpu_stat(content: &str) -> Option<CpuSnapshot> {
    let mut cpu = CpuSnapshot::default();
    let mut saw_aggregate = false;
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else {
            continue;
        };
        match key {
            "cpu" => {
                cpu.aggregate = parse_cpu_times_iter(fields)?;
                cpu.available = true;
                saw_aggregate = true;
            }
            _ if key.starts_with("cpu") && key[3..].bytes().all(|byte| byte.is_ascii_digit()) => {
                let id = key[3..].parse::<u32>().ok()?;
                let times = parse_cpu_times_iter(fields)?;
                cpu.cores.insert(id, CoreCpu { times, usage: None });
            }
            "ctxt" => cpu.context_switches = fields.next().and_then(|value| value.parse().ok()),
            "processes" => {
                cpu.processes_started = fields.next().and_then(|value| value.parse().ok())
            }
            "procs_running" => {
                cpu.procs_running = fields.next().and_then(|value| value.parse().ok())
            }
            "procs_blocked" => {
                cpu.procs_blocked = fields.next().and_then(|value| value.parse().ok())
            }
            "btime" => cpu.boot_time = fields.next().and_then(|value| value.parse().ok()),
            _ => {}
        }
    }
    saw_aggregate.then_some(cpu)
}

fn parse_cpu_times_iter<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<CpuTimes> {
    let mut values = [0u64; 10];
    let mut count = 0usize;
    for slot in &mut values {
        let Some(value) = fields.next() else {
            break;
        };
        *slot = value.parse().ok()?;
        count += 1;
    }
    if count < 4 {
        return None;
    }
    Some(CpuTimes {
        user: values[0],
        nice: values[1],
        system: values[2],
        idle: values[3],
        iowait: values[4],
        irq: values[5],
        softirq: values[6],
        steal: values[7],
        guest: values[8],
        guest_nice: values[9],
    })
}

#[cfg(test)]
fn parse_cpu_times(fields: &[&str]) -> Option<CpuTimes> {
    parse_cpu_times_iter(fields.iter().copied())
}

fn read_meminfo(root: &Path, errors: &mut Vec<SourceError>) -> SystemMemory {
    let path = root.join("meminfo");
    match read_text(&path) {
        Ok(content) => parse_meminfo(&content).unwrap_or_else(|| {
            errors.push(source_error("meminfo", "invalid memory statistics"));
            SystemMemory::default()
        }),
        Err(message) => {
            errors.push(source_error("meminfo", message));
            SystemMemory::default()
        }
    }
}

fn parse_meminfo(content: &str) -> Option<SystemMemory> {
    let mut memory = SystemMemory::default();
    for line in content.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let mut fields = value.split_whitespace();
        let Some(amount) = fields.next().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        let unit = fields.next();
        let kb = match unit {
            Some("kB") => Some(amount),
            None if key == "HugePages_Total" || key == "HugePages_Free" => Some(amount),
            _ => None,
        };
        match key {
            "MemTotal" => memory.total_kb = kb,
            "MemAvailable" => memory.available_kb = kb,
            "MemFree" => memory.free_kb = kb,
            "Buffers" => memory.buffers_kb = kb,
            "Cached" => memory.cached_kb = kb,
            "SwapCached" => memory.swap_cached_kb = kb,
            "SwapTotal" => memory.swap_total_kb = kb,
            "SwapFree" => memory.swap_free_kb = kb,
            "Active" => memory.active_kb = kb,
            "Inactive" => memory.inactive_kb = kb,
            "Dirty" => memory.dirty_kb = kb,
            "Writeback" => memory.writeback_kb = kb,
            "AnonPages" => memory.anon_pages_kb = kb,
            "Mapped" => memory.mapped_kb = kb,
            "Shmem" => memory.shmem_kb = kb,
            "Slab" => memory.slab_kb = kb,
            "SReclaimable" => memory.sreclaimable_kb = kb,
            "SUnreclaim" => memory.sunreclaim_kb = kb,
            "KernelStack" => memory.kernel_stack_kb = kb,
            "PageTables" => memory.page_tables_kb = kb,
            "CommitLimit" => memory.commit_limit_kb = kb,
            "Committed_AS" => memory.committed_as_kb = kb,
            "AnonHugePages" => memory.anon_huge_pages_kb = kb,
            "HugePages_Total" => memory.huge_pages_total = kb,
            "HugePages_Free" => memory.huge_pages_free = kb,
            "Hugepagesize" => memory.huge_page_size_kb = kb,
            _ => {}
        }
    }
    if memory.total_kb.is_some() {
        memory.available = true;
        Some(memory)
    } else {
        None
    }
}

fn read_vmstat(root: &Path, errors: &mut Vec<SourceError>) -> VmStat {
    let path = root.join("vmstat");
    match read_text(&path) {
        Ok(content) => parse_vmstat(&content).unwrap_or_else(|| {
            errors.push(source_error("vmstat", "invalid VM statistics"));
            VmStat::default()
        }),
        Err(message) => {
            errors.push(source_error("vmstat", message));
            VmStat::default()
        }
    }
}

fn parse_vmstat(content: &str) -> Option<VmStat> {
    let mut vmstat = VmStat::default();
    let mut found = false;
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else {
            continue;
        };
        let Some(value) = fields.next().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        if fields.next().is_some() {
            continue;
        }
        found = true;
        match key {
            "pgfault" => vmstat.pgfault = Some(value),
            "pgmajfault" => vmstat.pgmajfault = Some(value),
            "pswpin" => vmstat.pswpin = Some(value),
            "pswpout" => vmstat.pswpout = Some(value),
            "pgscan_kswapd" => vmstat.pgscan_kswapd = Some(value),
            "pgscan_direct" => vmstat.pgscan_direct = Some(value),
            "pgsteal_kswapd" => vmstat.pgsteal_kswapd = Some(value),
            "pgsteal_direct" => vmstat.pgsteal_direct = Some(value),
            "oom_kill" => vmstat.oom_kill = Some(value),
            "workingset_refault_anon" => vmstat.workingset_refault_anon = Some(value),
            "workingset_refault_file" => vmstat.workingset_refault_file = Some(value),
            _ => {}
        }
    }
    if found {
        vmstat.available = true;
        Some(vmstat)
    } else {
        None
    }
}

fn read_psi(root: &Path, resource: &str) -> PsiResource {
    let path = root.join("pressure").join(resource);
    match read_text(&path) {
        Ok(content) => match parse_psi(&content) {
            Ok(psi) => psi,
            Err(message) => PsiResource { error: Some(message), ..PsiResource::default() },
        },
        Err(message) => PsiResource { error: Some(message), ..PsiResource::default() },
    }
}

pub(crate) fn parse_psi(content: &str) -> Result<PsiResource, String> {
    let mut resource = PsiResource { available: true, ..PsiResource::default() };
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(kind) = fields.next() else {
            continue;
        };
        let target = match kind {
            "some" => &mut resource.some,
            "full" => &mut resource.full,
            _ => continue,
        };
        let mut psi = PsiLine::default();
        let mut present = 0u8;
        for field in fields {
            let Some((key, value)) = field.split_once('=') else {
                return Err("invalid PSI token".to_string());
            };
            match key {
                "avg10" => {
                    psi.avg10 = parse_scaled(value)?;
                    present |= 0b0001;
                }
                "avg60" => {
                    psi.avg60 = parse_scaled(value)?;
                    present |= 0b0010;
                }
                "avg300" => {
                    psi.avg300 = parse_scaled(value)?;
                    present |= 0b0100;
                }
                "total" => {
                    psi.total_us = value.parse().map_err(|_| "invalid PSI total".to_string())?;
                    present |= 0b1000;
                }
                _ => {}
            }
        }
        if present != 0b1111 {
            return Err("incomplete PSI line".to_string());
        }
        *target = Some(psi);
    }
    if resource.some.is_none() {
        return Err("missing PSI some line".to_string());
    }
    Ok(resource)
}

pub(crate) fn parse_scaled(value: &str) -> Result<u32, String> {
    let value = value.parse::<f64>().map_err(|_| "invalid PSI average".to_string())?;
    if !value.is_finite() || value < 0.0 {
        return Err("invalid PSI average".to_string());
    }
    Ok((value * 100.0).round().min(u32::MAX as f64) as u32)
}

fn cpu_usage(previous: &CpuTimes, current: &CpuTimes) -> Option<CpuUsage> {
    let previous_values = previous.accounted();
    let current_values = current.accounted();
    if current_values.iter().zip(previous_values).any(|(now, old)| *now < old) {
        return None;
    }
    let total = current.total().checked_sub(previous.total())?;
    if total == 0 {
        return None;
    }
    let delta = |now: u64, old: u64| now.saturating_sub(old);
    let idle = delta(current.idle, previous.idle);
    let iowait = delta(current.iowait, previous.iowait);
    let busy = total.saturating_sub(idle).saturating_sub(iowait);
    let user =
        delta(current.user, previous.user).saturating_add(delta(current.nice, previous.nice));
    let system = delta(current.system, previous.system)
        .saturating_add(delta(current.irq, previous.irq))
        .saturating_add(delta(current.softirq, previous.softirq));
    let steal = delta(current.steal, previous.steal);
    Some(CpuUsage {
        busy: permyriad(busy, total),
        user: permyriad(user, total),
        system: permyriad(system, total),
        iowait: permyriad(iowait, total),
        steal: permyriad(steal, total),
    })
}

fn permyriad(value: u64, total: u64) -> u32 {
    ((value as u128).saturating_mul(10_000) / total.max(1) as u128).min(10_000) as u32
}

fn vm_sample(vmstat: &VmStat, now: Instant) -> Option<VmSample> {
    Some(VmSample {
        at: now,
        pgfault: vmstat.pgfault?,
        pgmajfault: vmstat.pgmajfault?,
        pswpin: vmstat.pswpin?,
        pswpout: vmstat.pswpout?,
        oom_kill: vmstat.oom_kill?,
    })
}

fn rate(current: u64, previous: u64, elapsed_ns: u128) -> u64 {
    let delta = current.saturating_sub(previous) as u128;
    (delta.saturating_mul(1_000_000_000) / elapsed_ns.max(1)).min(u64::MAX as u128) as u64
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read(path)
        .map(|bytes| match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        })
        .map_err(|error| format!("failed to read {}: {error}", path.display()))
}

fn source_error(source: &str, message: impl Into<String>) -> SourceError {
    SourceError { source: source.to_string(), message: message.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn parses_cpu_statistics_and_computes_rates() {
        let content = concat!(
            "cpu  100 20 30 1000 40 5 6 7 8 9\n",
            "cpu0 50 10 15 500 20 2 3 4 0 0\n",
            "cpu2 50 10 15 500 20 3 3 3 0 0\n",
            "ctxt 12345\n",
            "processes 99\n",
            "procs_running 2\n",
            "procs_blocked 1\n",
            "btime 1700000000\n"
        );
        let mut snapshot =
            SystemSnapshot { cpu: parse_cpu_stat(content).unwrap(), ..SystemSnapshot::default() };
        assert!(snapshot.cpu.available);
        assert_eq!(snapshot.cpu.cores.len(), 2);
        assert_eq!(snapshot.cpu.context_switches, Some(12345));
        assert_eq!(snapshot.cpu.procs_blocked, Some(1));
        let now = Instant::now();
        snapshot.sample_cpu(&mut None, now);
        assert!(snapshot.cpu.usage.is_none());
        let mut slot = Some(CpuSample {
            at: now,
            aggregate: snapshot.cpu.aggregate.clone(),
            cores: snapshot.cpu.cores.iter().map(|(id, core)| (*id, core.times.clone())).collect(),
        });
        snapshot.cpu.aggregate.user += 100;
        snapshot.cpu.aggregate.idle += 100;
        snapshot.cpu.cores.get_mut(&0).unwrap().times.user += 100;
        snapshot.cpu.cores.get_mut(&0).unwrap().times.idle += 100;
        snapshot.sample_cpu(&mut slot, now + Duration::from_secs(1));
        assert_eq!(snapshot.cpu.usage.unwrap().busy, 5000);
        assert_eq!(snapshot.cpu.cores.get(&0).unwrap().usage.unwrap().busy, 5000);
        assert!(snapshot.cpu.cores.get(&2).unwrap().usage.is_none());
    }

    #[test]
    fn cpu_sampling_does_not_fabricate_from_unavailable_counters() {
        let now = Instant::now();
        let mut snapshot = SystemSnapshot::default();
        let mut slot =
            Some(CpuSample { at: now, aggregate: CpuTimes::default(), cores: BTreeMap::new() });
        snapshot.sample_cpu(&mut slot, now + Duration::from_secs(1));
        assert!(snapshot.cpu.usage.is_none());
        assert!(slot.is_none());
    }

    #[test]
    fn parses_load_memory_vmstat_and_psi() {
        let load = parse_loadavg("0.50 1.25 2.50 3/100 4321\n").unwrap();
        assert_eq!(load.one, Some(0.5));
        assert_eq!(load.runnable, Some(3));
        assert_eq!(load.total_entities, Some(100));

        let memory = parse_meminfo(concat!(
            "MemTotal:       16384 kB\n",
            "MemAvailable:    8192 kB\n",
            "SwapTotal:       1024 kB\n",
            "SwapFree:        512 kB\n",
            "HugePages_Total:      4\n",
            "Hugepagesize:       2048 kB\n"
        ))
        .unwrap();
        assert_eq!(memory.total_kb, Some(16384));
        assert_eq!(memory.huge_pages_total, Some(4));
        assert_eq!(memory.huge_page_size_kb, Some(2048));

        let vmstat = parse_vmstat(concat!(
            "pgfault 100\n",
            "pgmajfault 2\n",
            "pswpin 3\n",
            "pswpout 4\n",
            "oom_kill 0\n"
        ))
        .unwrap();
        assert_eq!(vmstat.pgfault, Some(100));
        assert!(vmstat.available);

        let psi = parse_psi(concat!(
            "some avg10=1.25 avg60=2.50 avg300=3.75 total=12345\n",
            "full avg10=0.10 avg60=0.20 avg300=0.30 total=99\n"
        ))
        .unwrap();
        assert_eq!(psi.some.unwrap().avg10, 125);
        assert_eq!(psi.full.unwrap().avg300, 30);
        assert!(parse_psi("some avg10=1.00 avg60=2.00 avg300=3.00 total=1\n").is_ok());
        assert!(parse_psi("some avg10=1.00 avg60=2.00 avg300=3.00\n").is_err());
    }

    #[test]
    fn vmstat_rates_require_two_valid_samples() {
        let vmstat = VmStat {
            available: true,
            pgfault: Some(100),
            pgmajfault: Some(10),
            pswpin: Some(1),
            pswpout: Some(2),
            oom_kill: Some(0),
            ..VmStat::default()
        };
        let now = Instant::now();
        let mut snapshot = SystemSnapshot { vmstat, ..SystemSnapshot::default() };
        snapshot.sample_vmstat(&mut None, now);
        assert!(!snapshot.vmstat.rates.valid);
        let mut slot = Some(VmSample {
            at: now,
            pgfault: 100,
            pgmajfault: 10,
            pswpin: 1,
            pswpout: 2,
            oom_kill: 0,
        });
        snapshot.vmstat.pgfault = Some(300);
        snapshot.vmstat.pgmajfault = Some(30);
        snapshot.vmstat.pswpin = Some(3);
        snapshot.vmstat.pswpout = Some(6);
        snapshot.sample_vmstat(&mut slot, now + Duration::from_secs(2));
        assert!(snapshot.vmstat.rates.valid);
        assert_eq!(snapshot.vmstat.rates.faults_per_sec, 100);
        assert_eq!(snapshot.vmstat.rates.major_faults_per_sec, 10);
        assert_eq!(snapshot.vmstat.rates.swap_in_per_sec, 1);
        assert_eq!(snapshot.vmstat.rates.swap_out_per_sec, 2);
    }

    #[test]
    fn malformed_or_missing_inputs_degrade_independently() {
        assert!(parse_cpu_times(&["1", "2", "bad", "4"]).is_none());
        assert!(parse_uptime("NaN").is_none());
        assert!(parse_uptime("-1").is_none());
        assert!(parse_loadavg("bad").is_none());
        assert!(parse_loadavg("NaN 0 0 1/1 1").is_none());
        assert!(parse_loadavg("0 0 -1 1/1 1").is_none());
        assert!(parse_meminfo("MemTotal: bad kB\n").is_none());
        assert!(parse_vmstat("").is_none());
        let snapshot = SystemSnapshot::collect();
        let _ = snapshot;
    }
}
