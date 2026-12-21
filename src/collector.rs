use crate::cgroup::{self, CgroupSnapshot};
use crate::config::proc_root;
use crate::fd::FdInventory;
use crate::process_extra::ProcessExtra;
use crate::procfs;
use crate::system::{CpuSample as SystemCpuSample, SystemSnapshot, VmSample};
use crate::util;
use anyhow::Result;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Snapshot {
    pub pid: String,
    pub view: View,
    pub captured_at: String,
    pub capture_finished_at: String,
    pub basic: BasicInfo,
    pub memory_pressure: MemoryPressure,
    pub memory_layout: MemoryLayout,
    pub network_brief: NetworkBrief,
    pub sockets: Vec<SocketInfo>,
    pub io_stats: IoStats,
    pub threads: Vec<ThreadInfo>,
    pub thread_count: u64,
    pub threads_truncated: bool,
    pub system: SystemSnapshot,
    pub cgroup: CgroupSnapshot,
    pub process_extra: ProcessExtra,
    pub fd_inventory: FdInventory,
    pub extended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Memory = 1,
    Network = 2,
    Threads = 3,
    Io = 4,
    #[default]
    Overview = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    #[default]
    Standard,
    Extended,
}

impl View {
    pub fn name(&self) -> &'static str {
        match self {
            View::Memory => "Memory",
            View::Network => "Network",
            View::Threads => "Threads",
            View::Io => "I/O",
            View::Overview => "Overview",
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct BasicInfo {
    pub pid: u32,
    pub start_time_ticks: u64,
    pub comm: String,
    pub cpu_permyriad: u64,
    pub cpu_valid: bool,
    pub cpu_lifetime_average: bool,
    pub cmdline: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct MemoryPressure {
    pub rss_kb: Option<u64>,
    pub anon_kb: Option<u64>,
    pub file_kb: Option<u64>,
    pub shmem_kb: Option<u64>,
    pub vsz_kb: Option<u64>,
    pub swap_kb: Option<u64>,
    pub major_faults: u64,
    pub minor_faults: u64,
    pub oom_score_adj: Option<i32>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct MemoryLayout {
    pub code_start: u64,
    pub code_end: u64,
    pub data_start: u64,
    pub data_end: u64,
    pub bss_start: u64,
    pub bss_end: u64,
    pub heap_start: u64,
    pub heap_end: u64,
    pub stack_start: u64,
    pub stack_end: u64,
    pub elf_base: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficSource {
    TcpLifetime,
    Queue,
    UdpSocketMemory,
    #[default]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkRateScope {
    #[default]
    Unavailable,
    TcpLifetime,
}

impl NetworkRateScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::TcpLifetime => "TCP socket counters only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkRateReason {
    #[default]
    NeedsLiveSamples,
    FirstSample,
    NoTcpLifetimeCounters,
    InventoryUnavailable,
    TcpCountersIncomplete,
    SocketSetChanged,
    CounterReset,
    NoElapsedTime,
    Valid,
}

impl NetworkRateReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsLiveSamples => "needs two live samples",
            Self::FirstSample => "first sample",
            Self::NoTcpLifetimeCounters => "no TCP lifetime counters",
            Self::InventoryUnavailable => "socket inventory incomplete",
            Self::TcpCountersIncomplete => "TCP counters incomplete",
            Self::SocketSetChanged => "socket set changed",
            Self::CounterReset => "counter reset",
            Self::NoElapsedTime => "no elapsed time",
            Self::Valid => "valid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkReadError {
    PermissionDenied,
    NotFound,
    InvalidData,
    LimitExceeded,
    Other(std::io::ErrorKind),
}

impl NetworkReadError {
    pub fn from_io(error: &std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            std::io::ErrorKind::NotFound => Self::NotFound,
            std::io::ErrorKind::InvalidData => Self::InvalidData,
            kind => Self::Other(kind),
        }
    }

    pub fn reason(self) -> String {
        match self {
            Self::PermissionDenied => "permission denied".to_string(),
            Self::NotFound => "not found".to_string(),
            Self::InvalidData => "invalid data".to_string(),
            Self::LimitExceeded => "collection limit exceeded".to_string(),
            Self::Other(kind) => format!("{kind:?}"),
        }
    }
}

impl serde::Serialize for NetworkReadError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.reason())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NetworkTableError {
    pub table: &'static str,
    pub error: NetworkReadError,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NetworkBrief {
    /// Unique socket inodes, matching the protocol counts.
    pub sockets_total: usize,
    /// Number of socket file descriptors, including duplicates.
    pub socket_fds: usize,
    /// Whether the FD directory could be opened.
    pub fd_scan_available: bool,
    /// Whether every FD entry could be inspected without a collection error.
    pub fd_scan_complete: bool,
    /// Whether bounded collection omitted FD, socket detail, or interface entries.
    pub socket_scan_truncated: bool,
    pub socket_details_truncated: bool,
    pub net_devices_truncated: bool,
    /// Whether FD and protocol-table collection are complete.
    pub inventory_complete: bool,
    /// Whether repeated FD/table observations described one stable inventory.
    pub inventory_stable: bool,
    pub inventory_error: Option<NetworkReadError>,
    pub table_errors: Vec<NetworkTableError>,
    pub tcp_ipv4_required: bool,
    pub tcp_ipv6_required: bool,
    pub udp_ipv4_required: bool,
    pub udp_ipv6_required: bool,
    pub tcp_count: usize,
    pub udp_count: usize,
    pub unix_count: usize,
    pub other_count: usize,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub tcp_retransmits: u64,
    pub tcp_queue_rx_bytes: u64,
    pub tcp_queue_tx_bytes: u64,
    pub tcp_listen_backlog: u64,
    pub udp_rx_alloc_bytes: u64,
    pub udp_tx_alloc_bytes: u64,
    pub tcp_counters_complete: bool,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub rates_valid: bool,
    pub rate_reason: NetworkRateReason,
    pub rate_scope: NetworkRateScope,
    pub drops: u64,
    pub drops_complete: bool,
    pub net_devices: Vec<(String, usize)>,
    pub top_talkers: Vec<TopTalker>,
}

impl NetworkBrief {
    pub fn table_complete(&self, table: &str) -> bool {
        !self.table_errors.iter().any(|entry| entry.table == table)
    }

    pub fn tcp_counts_complete(&self) -> bool {
        if !self.fd_scan_complete {
            return false;
        }
        if !self.tcp_ipv4_required && !self.tcp_ipv6_required {
            return self.table_complete("tcp") && self.table_complete("tcp6");
        }
        (!self.tcp_ipv4_required || self.table_complete("tcp"))
            && (!self.tcp_ipv6_required || self.table_complete("tcp6"))
    }

    pub fn udp_counts_complete(&self) -> bool {
        if !self.fd_scan_complete {
            return false;
        }
        if !self.udp_ipv4_required && !self.udp_ipv6_required {
            return self.table_complete("udp") && self.table_complete("udp6");
        }
        (!self.udp_ipv4_required || self.table_complete("udp"))
            && (!self.udp_ipv6_required || self.table_complete("udp6"))
    }

    pub fn unix_counts_complete(&self) -> bool {
        self.fd_scan_complete && self.table_complete("unix")
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct TopTalker {
    pub rank: usize,
    pub fd: u32,
    pub proto: String,
    pub family: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SocketInfo {
    pub fd: u32,
    pub inode: u64,
    pub if_index: u32,
    pub family: String,
    pub sock_type: String,
    pub state: String,
    pub proto: String,
    pub traffic_source: TrafficSource,
    pub rx_packets: u64,
    pub rx_bytes: u64,
    pub tx_packets: u64,
    pub tx_bytes: u64,
    pub queued_rx_bytes: u64,
    pub queued_tx_bytes: u64,
    pub tcp_listen_backlog: u64,
    pub udp_rx_alloc_bytes: u64,
    pub udp_tx_alloc_bytes: u64,
    pub drops: Option<u64>,
    pub tcp_retransmits: u64,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub retransmits_per_second: u64,
    pub rates_valid: bool,
    pub rate_reason: NetworkRateReason,
    pub local: String,
    pub remote: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct IoStats {
    pub rchar: u64,
    pub wchar: u64,
    pub syscr: u64,
    pub syscw: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub cancelled_write_bytes: u64,
    pub avg_read_per_syscall: u64,
    pub avg_write_per_syscall: u64,
    pub io_intensity: u64,
    pub read_bps: u64,
    pub write_bps: u64,
    pub rates_valid: bool,
    pub available: bool,
    pub error: Option<procfs::IoReadError>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ThreadInfo {
    pub tid: u32,
    pub name: String,
    pub cpu_permyriad: u64,
    pub cpu_valid: bool,
    pub cpu_lifetime_average: bool,
    pub state: char,
    pub priority: i32,
    pub priority_valid: bool,
    pub nice: i32,
    pub nice_valid: bool,
    pub affinity: String,
    pub affinity_valid: bool,
}

#[derive(Debug, Clone, Copy)]
struct CpuSample {
    ticks: u64,
    start_time_ticks: u64,
    at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProcessIdentity {
    pid: u32,
    start_time_ticks: u64,
}

#[derive(Debug, Clone, Copy)]
struct CounterSample {
    rx: u64,
    tx: u64,
    retransmits: u64,
    at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct IoSample {
    read: u64,
    write: u64,
    at: Instant,
}

#[derive(Debug, Default)]
pub struct Sampler {
    process: Option<ProcessIdentity>,
    process_cpu: Option<CpuSample>,
    thread_cpu: HashMap<u32, CpuSample>,
    network: HashMap<u64, CounterSample>,
    network_scratch: HashMap<u64, CounterSample>,
    network_initialized: bool,
    io: Option<IoSample>,
    system_cpu: Option<SystemCpuSample>,
    system_vm: Option<VmSample>,
    executable: crate::elf::ExecutableCache,
}

impl Sampler {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn begin_process(&mut self, pid: u32, start_time_ticks: u64) -> bool {
        let identity = ProcessIdentity { pid, start_time_ticks };
        let changed = self.process.is_some() && self.process != Some(identity);
        if self.process.is_none() {
            self.process = Some(identity);
        } else if changed {
            self.process = Some(identity);
            self.process_cpu = None;
            self.thread_cpu.clear();
            self.network.clear();
            self.network_scratch.clear();
            self.network_initialized = false;
            self.io = None;
            self.executable.clear();
        }
        changed
    }

    pub(crate) fn reset_samples(&mut self) {
        self.process = None;
        self.process_cpu = None;
        self.thread_cpu.clear();
        self.network.clear();
        self.network_scratch.clear();
        self.network_initialized = false;
        self.io = None;
    }

    #[cfg(test)]
    pub(crate) fn has_samples(&self) -> bool {
        self.process.is_some()
            || self.process_cpu.is_some()
            || !self.thread_cpu.is_empty()
            || !self.network.is_empty()
            || self.network_initialized
            || self.io.is_some()
    }

    fn network_rates(
        &mut self,
        sockets: &mut [SocketInfo],
        coverage_reason: Option<NetworkRateReason>,
    ) -> (bool, u64, u64, NetworkRateReason) {
        self.network_rates_at(sockets, coverage_reason, Instant::now())
    }

    fn network_rates_at(
        &mut self,
        sockets: &mut [SocketInfo],
        coverage_reason: Option<NetworkRateReason>,
        now: Instant,
    ) -> (bool, u64, u64, NetworkRateReason) {
        let previous = std::mem::take(&mut self.network);
        let mut current = std::mem::take(&mut self.network_scratch);
        current.clear();
        for socket in sockets.iter().filter(|s| s.traffic_source == TrafficSource::TcpLifetime) {
            current.entry(socket.inode).or_insert(CounterSample {
                rx: socket.rx_bytes,
                tx: socket.tx_bytes,
                retransmits: socket.tcp_retransmits,
                at: now,
            });
        }

        let first_sample = !self.network_initialized;
        let membership_changed = self.network_initialized
            && (current.len() != previous.len()
                || current.keys().any(|inode| !previous.contains_key(inode)));
        self.network_initialized = true;

        let scope_reason = coverage_reason.or(if first_sample {
            Some(NetworkRateReason::FirstSample)
        } else if membership_changed {
            Some(NetworkRateReason::SocketSetChanged)
        } else {
            None
        });

        let mut counters_valid = true;
        for socket in sockets.iter_mut() {
            socket.rx_bps = 0;
            socket.tx_bps = 0;
            socket.retransmits_per_second = 0;
            socket.rates_valid = false;
            if socket.traffic_source != TrafficSource::TcpLifetime {
                socket.rate_reason = NetworkRateReason::NoTcpLifetimeCounters;
                continue;
            }
            if let Some(reason) = scope_reason {
                socket.rate_reason = reason;
                continue;
            }
            let Some(previous_sample) = previous.get(&socket.inode) else {
                socket.rate_reason = NetworkRateReason::FirstSample;
                counters_valid = false;
                continue;
            };
            let elapsed_ns = now.saturating_duration_since(previous_sample.at).as_nanos();
            if socket.rx_bytes < previous_sample.rx
                || socket.tx_bytes < previous_sample.tx
                || socket.tcp_retransmits < previous_sample.retransmits
            {
                socket.rate_reason = NetworkRateReason::CounterReset;
                counters_valid = false;
            } else if elapsed_ns == 0 {
                socket.rate_reason = NetworkRateReason::NoElapsedTime;
                counters_valid = false;
            } else {
                socket.rx_bps =
                    cap_u128(rate_per_second(socket.rx_bytes, previous_sample.rx, elapsed_ns));
                socket.tx_bps =
                    cap_u128(rate_per_second(socket.tx_bytes, previous_sample.tx, elapsed_ns));
                socket.retransmits_per_second = cap_u128(rate_per_second(
                    socket.tcp_retransmits,
                    previous_sample.retransmits,
                    elapsed_ns,
                ));
                socket.rates_valid = true;
                socket.rate_reason = NetworkRateReason::Valid;
            }
        }
        self.network = current;

        let mut rx_total = 0u128;
        let mut tx_total = 0u128;
        if scope_reason.is_none() {
            for (inode, sample) in &self.network {
                let Some(previous_sample) = previous.get(inode) else {
                    counters_valid = false;
                    continue;
                };
                let elapsed_ns = now.saturating_duration_since(previous_sample.at).as_nanos();
                if sample.rx < previous_sample.rx
                    || sample.tx < previous_sample.tx
                    || sample.retransmits < previous_sample.retransmits
                    || elapsed_ns == 0
                {
                    counters_valid = false;
                } else {
                    rx_total += rate_per_second(sample.rx, previous_sample.rx, elapsed_ns);
                    tx_total += rate_per_second(sample.tx, previous_sample.tx, elapsed_ns);
                }
            }
        }

        self.network_scratch = previous;
        let valid = scope_reason.is_none() && counters_valid && !self.network.is_empty();
        let reason = if let Some(reason) = scope_reason {
            reason
        } else if !counters_valid {
            NetworkRateReason::CounterReset
        } else if self.network.is_empty() {
            NetworkRateReason::NoTcpLifetimeCounters
        } else {
            NetworkRateReason::Valid
        };
        (valid, cap_u128(rx_total), cap_u128(tx_total), reason)
    }

    fn io_rates(&mut self, io: &mut IoStats) {
        if !io.available {
            self.io = None;
            io.rates_valid = false;
            return;
        }

        let now = Instant::now();
        if let Some(previous) = self.io {
            let elapsed_ns = now.saturating_duration_since(previous.at).as_nanos();
            if io.read_bytes < previous.read || io.write_bytes < previous.write {
                io.rates_valid = false;
            } else if elapsed_ns > 0 {
                io.read_bps = cap_u128(rate_per_second(io.read_bytes, previous.read, elapsed_ns));
                io.write_bps =
                    cap_u128(rate_per_second(io.write_bytes, previous.write, elapsed_ns));
                io.rates_valid = true;
            }
        }
        self.io = Some(IoSample { read: io.read_bytes, write: io.write_bytes, at: now });
    }
}

fn cap_u128(value: u128) -> u64 {
    value.min(u64::MAX as u128) as u64
}

fn rate_per_second(current: u64, previous: u64, elapsed_ns: u128) -> u128 {
    let delta = current.saturating_sub(previous) as u128;
    delta.saturating_mul(1_000_000_000) / elapsed_ns.max(1)
}

fn sampled_permyriad(delta_ticks: u64, clk_tck: u64, elapsed_ns: u128) -> u64 {
    if clk_tck == 0 || elapsed_ns == 0 {
        return 0;
    }
    let numerator = (delta_ticks as u128).saturating_mul(1_000_000_000).saturating_mul(10_000);
    let denominator = clk_tck as u128 * elapsed_ns;
    cap_u128(numerator / denominator)
}

fn sample_cpu_at(
    slot: &mut Option<CpuSample>,
    ticks: u64,
    start_time_ticks: u64,
    clk_tck: u64,
    now: Instant,
) -> (u64, bool) {
    if slot.is_some_and(|previous| previous.start_time_ticks != start_time_ticks) {
        *slot = None;
    }
    let value = slot.and_then(|previous| {
        let elapsed_ns = now.saturating_duration_since(previous.at).as_nanos();
        let delta = ticks.checked_sub(previous.ticks)?;
        if elapsed_ns == 0 {
            None
        } else {
            Some(sampled_permyriad(delta, clk_tck, elapsed_ns))
        }
    });
    *slot = Some(CpuSample { ticks, start_time_ticks, at: now });
    (value.unwrap_or(0), value.is_some())
}

fn sample_cpu(
    slot: &mut Option<CpuSample>,
    ticks: u64,
    start_time_ticks: u64,
    clk_tck: u64,
) -> (u64, bool) {
    sample_cpu_at(slot, ticks, start_time_ticks, clk_tck, Instant::now())
}

#[derive(Debug, Default)]
pub(crate) struct CpuTracker {
    samples: std::collections::HashMap<u32, CpuSample>,
}

impl CpuTracker {
    pub(crate) fn sample_at(
        &mut self,
        id: u32,
        ticks: u64,
        start_time_ticks: u64,
        clk_tck: u64,
        now: Instant,
    ) -> (u64, bool) {
        let mut slot = self.samples.get(&id).copied();
        let result = sample_cpu_at(&mut slot, ticks, start_time_ticks, clk_tck, now);
        if let Some(sample) = slot {
            self.samples.insert(id, sample);
        } else {
            self.samples.remove(&id);
        }
        result
    }

    pub(crate) fn retain(&mut self, ids: &std::collections::HashSet<u32>) {
        self.samples.retain(|id, _| ids.contains(id));
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

fn sample_thread_cpu_at(
    slot: &mut Option<CpuSample>,
    ticks: u64,
    start_time_ticks: u64,
    clk_tck: u64,
    now: Instant,
) -> (u64, bool) {
    let (value, valid) = sample_cpu_at(slot, ticks, start_time_ticks, clk_tck, now);
    (value.min(10_000), valid)
}

pub(crate) fn lifetime_cpu(
    utime: u64,
    stime: u64,
    starttime: u64,
    clk_tck: u64,
    uptime: f64,
) -> u64 {
    let clk_tck = clk_tck.max(1);
    let start_secs = starttime as f64 / clk_tck as f64;
    let elapsed = (uptime - start_secs).max(1.0 / clk_tck as f64);
    let total_ticks = utime.saturating_add(stime);
    let total_ns = ((total_ticks as u128).saturating_mul(1_000_000_000) / clk_tck as u128)
        .min(u64::MAX as u128) as u64;
    let delta_ns = (elapsed * 1e9).min(u64::MAX as f64) as u64;
    util::compute_usage_permyriad(total_ns, delta_ns.max(1))
}

fn network_coverage_reason(
    brief: &NetworkBrief,
    has_tcp_lifetime: bool,
) -> Option<NetworkRateReason> {
    if !brief.fd_scan_available || !brief.fd_scan_complete || !brief.inventory_stable {
        Some(NetworkRateReason::InventoryUnavailable)
    } else if !brief.tcp_counts_complete() {
        Some(NetworkRateReason::TcpCountersIncomplete)
    } else if !has_tcp_lifetime {
        Some(NetworkRateReason::NoTcpLifetimeCounters)
    } else if !brief.tcp_counters_complete {
        Some(NetworkRateReason::TcpCountersIncomplete)
    } else {
        None
    }
}

fn initialize_socket_rates(sockets: &mut [SocketInfo], coverage_reason: Option<NetworkRateReason>) {
    for socket in sockets {
        socket.rates_valid = false;
        socket.rate_reason = if socket.traffic_source == TrafficSource::TcpLifetime {
            coverage_reason.unwrap_or(NetworkRateReason::NeedsLiveSamples)
        } else {
            NetworkRateReason::NoTcpLifetimeCounters
        };
    }
}

fn stat_pid(pid: &str) -> u32 {
    pid.parse().unwrap_or(0)
}

pub fn capture_snapshot(pid: &str, view: View) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, None, CaptureMode::Standard)
}

pub fn capture_snapshot_with_mode(pid: &str, view: View, mode: CaptureMode) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, None, mode)
}

pub fn capture_snapshot_with_sampler(
    pid: &str,
    view: View,
    sampler: &mut Sampler,
) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, Some(sampler), CaptureMode::Standard)
}

pub fn capture_snapshot_with_sampler_mode(
    pid: &str,
    view: View,
    sampler: &mut Sampler,
    mode: CaptureMode,
) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, Some(sampler), mode)
}

fn capture_snapshot_inner(
    pid: &str,
    view: View,
    sampler: Option<&mut Sampler>,
    mode: CaptureMode,
) -> Result<Snapshot> {
    capture_snapshot_inner_with_probe_mode(pid, view, sampler, mode, || {})
}

#[cfg(test)]
fn capture_snapshot_inner_with_probe(
    pid: &str,
    view: View,
    sampler: Option<&mut Sampler>,
    before_final_identity_check: impl FnOnce(),
) -> Result<Snapshot> {
    capture_snapshot_inner_with_probe_mode(
        pid,
        view,
        sampler,
        CaptureMode::Standard,
        before_final_identity_check,
    )
}

fn capture_snapshot_inner_with_probe_mode(
    pid: &str,
    view: View,
    mut sampler: Option<&mut Sampler>,
    mode: CaptureMode,
    before_final_identity_check: impl FnOnce(),
) -> Result<Snapshot> {
    let captured_at = crate::live::format_current_time();
    let mut system = SystemSnapshot::collect();
    if let Some(sampler) = sampler.as_mut() {
        let now = Instant::now();
        system.sample_cpu(&mut sampler.system_cpu, now);
        system.sample_vmstat(&mut sampler.system_vm, now);
    }
    let fresh_sampling_session = sampler.as_ref().is_some_and(|sampler| sampler.process.is_none());

    // Basic
    let stat = procfs::read_stat(pid)?;
    let cgroup = cgroup::collect(pid);
    if let Some(sampler) = sampler.as_mut() {
        sampler.begin_process(stat_pid(pid), stat.starttime);
    }
    let cmdline = procfs::read_cmdline(pid);
    let exec_identity = procfs::read_exec_identity(pid);
    let clk = procfs::clk_tck().max(1);
    let uptime = system.uptime_secs;
    let total_ticks = stat.utime.saturating_add(stat.stime);
    let lifetime =
        uptime.map(|uptime| lifetime_cpu(stat.utime, stat.stime, stat.starttime, clk, uptime));
    let (cpu_permyriad, cpu_valid, cpu_lifetime_average) = match sampler.as_mut() {
        Some(sampler) => {
            let (value, valid) =
                sample_cpu(&mut sampler.process_cpu, total_ticks, stat.starttime, clk);
            if valid {
                (value, true, false)
            } else if fresh_sampling_session {
                match lifetime {
                    Some(lifetime) => (lifetime, true, true),
                    None => (0, false, false),
                }
            } else {
                (lifetime.unwrap_or(0), false, false)
            }
        }
        None => match lifetime {
            Some(lifetime) => (lifetime, true, true),
            None => (0, false, false),
        },
    };

    let basic = BasicInfo {
        pid: pid.parse().unwrap_or(0),
        start_time_ticks: stat.starttime,
        comm: stat.comm.clone(),
        cpu_permyriad,
        cpu_valid,
        cpu_lifetime_average,
        cmdline,
    };

    // Memory pressure
    let status = procfs::read_status(pid)
        .map_err(|e| anyhow::anyhow!("failed to read /proc/{pid}/status: {e:#}"))?;
    let oom_adj = procfs::read_oom_score_adj(pid);
    let memory_pressure = MemoryPressure {
        rss_kb: status.vm_rss_kb,
        anon_kb: status.rss_anon_kb,
        file_kb: status.rss_file_kb,
        shmem_kb: status.rss_shmem_kb,
        vsz_kb: status.vm_size_kb,
        swap_kb: status.vm_swap_kb,
        major_faults: stat.majflt,
        minor_faults: stat.minflt,
        oom_score_adj: oom_adj,
    };

    // Memory layout from maps and the target executable
    let maps = procfs::read_maps(pid).unwrap_or_default();
    let mut layout = MemoryLayout::default();
    let mut heap_start = u64::MAX;
    let mut heap_end = 0u64;
    let mut stack_low = u64::MAX;
    let mut stack_high = 0u64;
    for m in &maps {
        if m.pathname == "[heap]" {
            heap_start = heap_start.min(m.start);
            heap_end = heap_end.max(m.end);
        }
        if m.pathname == "[stack]" {
            stack_low = stack_low.min(m.start);
            stack_high = stack_high.max(m.end);
        }
    }
    if heap_start != u64::MAX {
        layout.heap_start = heap_start;
        layout.heap_end = heap_end;
    }
    if stack_low != u64::MAX {
        layout.stack_start = stack_high; // stack grows down, start is high
        layout.stack_end = stack_low;
    }
    let exe_link = proc_root().join(pid).join("exe");
    let exe_layout = match sampler.as_mut() {
        Some(sampler) => sampler.executable.layout(&exe_link, &maps),
        None => crate::elf::executable_layout(&exe_link, &maps),
    };
    if let Some(exe_layout) = exe_layout {
        layout.code_start = exe_layout.code_start;
        layout.code_end = exe_layout.code_end;
        layout.data_start = exe_layout.data_start;
        layout.data_end = exe_layout.data_end;
        layout.bss_start = exe_layout.bss_start;
        layout.bss_end = exe_layout.bss_end;
        layout.elf_base = exe_layout.elf_base;
    }

    // IO
    let io_raw = procfs::read_io(pid);
    let mut io_stats = if io_raw.available {
        IoStats {
            rchar: io_raw.rchar,
            wchar: io_raw.wchar,
            syscr: io_raw.syscr,
            syscw: io_raw.syscw,
            read_bytes: io_raw.read_bytes,
            write_bytes: io_raw.write_bytes,
            cancelled_write_bytes: io_raw.cancelled_write_bytes,
            avg_read_per_syscall: util::calculate_avg_bytes_per_syscall(io_raw.rchar, io_raw.syscr),
            avg_write_per_syscall: util::calculate_avg_bytes_per_syscall(
                io_raw.wchar,
                io_raw.syscw,
            ),
            io_intensity: util::calculate_io_intensity(io_raw.read_bytes, io_raw.write_bytes),
            available: true,
            ..Default::default()
        }
    } else {
        IoStats { available: false, ..Default::default() }
    };
    io_stats.error = io_raw.error.clone();

    // Sockets & network brief
    let (mut sockets, mut network_brief) = crate::net::collect(pid);
    let has_tcp_lifetime =
        sockets.iter().any(|socket| socket.traffic_source == TrafficSource::TcpLifetime);
    let coverage_reason = network_coverage_reason(&network_brief, has_tcp_lifetime);
    network_brief.rate_scope = if has_tcp_lifetime {
        NetworkRateScope::TcpLifetime
    } else {
        NetworkRateScope::Unavailable
    };
    network_brief.rate_reason = coverage_reason.unwrap_or(NetworkRateReason::NeedsLiveSamples);

    if let Some(sampler) = sampler.as_mut() {
        sampler.io_rates(&mut io_stats);
        let (valid, rx_bps, tx_bps, reason) = sampler.network_rates(&mut sockets, coverage_reason);
        network_brief.rates_valid = valid;
        network_brief.rx_bps = rx_bps;
        network_brief.tx_bps = tx_bps;
        network_brief.rate_reason = reason;
    } else {
        initialize_socket_rates(&mut sockets, coverage_reason);
    }

    // Threads
    let (threads, threads_truncated) =
        collect_threads(pid, &stat, clk, uptime, fresh_sampling_session, sampler);
    let (process_extra, fd_inventory) = match mode {
        CaptureMode::Standard => (ProcessExtra::default(), FdInventory::default()),
        CaptureMode::Extended => (
            ProcessExtra::collect_with_cgroups(
                pid,
                cgroup.entries.clone(),
                cgroup.membership_error.clone(),
            ),
            FdInventory::collect(pid),
        ),
    };
    before_final_identity_check();
    let final_stat = procfs::read_stat(pid)
        .map_err(|error| anyhow::anyhow!("failed to revalidate process identity: {error:#}"))?;
    if final_stat.starttime != stat.starttime {
        anyhow::bail!("process identity changed during capture (PID reused)");
    }
    if procfs::read_exec_identity(pid) != exec_identity {
        anyhow::bail!("process executable changed during capture (exec detected)");
    }
    if procfs::read_cmdline(pid) != basic.cmdline {
        anyhow::bail!("process command line changed during capture");
    }
    let capture_finished_at = crate::live::format_current_time();

    Ok(Snapshot {
        pid: pid.to_string(),
        view,
        captured_at,
        capture_finished_at,
        basic,
        memory_pressure,
        memory_layout: layout,
        network_brief,
        sockets,
        io_stats,
        thread_count: stat.num_threads.max(threads.len() as u64),
        threads,
        threads_truncated,
        system,
        cgroup,
        process_extra,
        fd_inventory,
        extended: mode == CaptureMode::Extended,
    })
}

fn collect_threads(
    pid: &str,
    stat: &procfs::Stat,
    clk_tck: u64,
    uptime: Option<f64>,
    fresh_sampling_session: bool,
    mut sampler: Option<&mut Sampler>,
) -> (Vec<ThreadInfo>, bool) {
    let (tids, truncated) = procfs::read_task_pids_limited(pid, crate::config::MAX_THREAD_DETAILS);
    let mut seen_tids = Vec::with_capacity(tids.len());
    let mut threads = Vec::with_capacity(tids.len());
    let sample_at = Instant::now();
    for tid in tids {
        let ts = match procfs::read_thread_stat(pid, &tid) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let tid_num = tid.parse().unwrap_or(0);
        seen_tids.push(tid_num);
        let (affinity, affinity_valid) = match procfs::read_thread_affinity_opt(pid, &tid) {
            Some(affinity) => (affinity, true),
            None => ("none".to_string(), false),
        };
        let total_ticks = ts.utime.saturating_add(ts.stime);
        let lifetime = || {
            uptime
                .map(|uptime| lifetime_cpu(ts.utime, ts.stime, ts.starttime, clk_tck, uptime))
                .map(|value| value.min(10_000))
        };
        let (cpu_permyriad, cpu_valid, cpu_lifetime_average) = match sampler.as_mut() {
            Some(sampler) => {
                let mut slot = sampler.thread_cpu.get(&tid_num).copied();
                let (value, valid) =
                    sample_thread_cpu_at(&mut slot, total_ticks, ts.starttime, clk_tck, sample_at);
                if let Some(sample) = slot {
                    sampler.thread_cpu.insert(tid_num, sample);
                }
                if valid {
                    (value, true, false)
                } else if fresh_sampling_session {
                    match lifetime() {
                        Some(lifetime) => (lifetime, true, true),
                        None => (0, false, false),
                    }
                } else {
                    (lifetime().unwrap_or(0), false, false)
                }
            }
            None => match lifetime() {
                Some(lifetime) => (lifetime, true, true),
                None => (0, false, false),
            },
        };

        threads.push(ThreadInfo {
            tid: tid_num,
            name: ts.comm,
            cpu_permyriad,
            cpu_valid,
            cpu_lifetime_average,
            state: util::thread_state_char(ts.state),
            priority: ts.priority,
            priority_valid: true,
            nice: ts.nice,
            nice_valid: true,
            affinity,
            affinity_valid,
        });
    }

    if let Some(sampler) = sampler.as_mut() {
        sampler.thread_cpu.retain(|tid, _| seen_tids.binary_search(tid).is_ok());
    }

    // Fallback: if no task dir, use main stat
    if threads.is_empty() {
        threads.push(ThreadInfo {
            tid: pid.parse().unwrap_or(0),
            name: stat.comm.clone(),
            cpu_permyriad: 0,
            cpu_valid: false,
            cpu_lifetime_average: false,
            state: util::thread_state_char(stat.state),
            priority: 0,
            priority_valid: false,
            nice: 0,
            nice_valid: false,
            affinity: "none".to_string(),
            affinity_valid: false,
        });
    }
    (threads, truncated)
}

#[cfg(test)]
mod tests {
    use super::{
        capture_snapshot_inner_with_probe, capture_snapshot_with_mode,
        capture_snapshot_with_sampler, capture_snapshot_with_sampler_mode, initialize_socket_rates,
        lifetime_cpu, network_coverage_reason, rate_per_second, sample_cpu_at,
        sample_thread_cpu_at, sampled_permyriad, CaptureMode, CounterSample, CpuSample, CpuTracker,
        IoSample, IoStats, NetworkBrief, NetworkRateReason, NetworkReadError, NetworkTableError,
        Sampler, SocketInfo, TrafficSource, View,
    };
    use std::fs;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    fn write_capture_proc(dir: &TempDir, start_time_ticks: u64) {
        let root = dir.path();
        fs::create_dir_all(root.join("123/task/123")).unwrap();
        let stat = format!(
            "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 {start_time_ticks} 1000 100 0 0 0\n"
        );
        fs::write(root.join("123/stat"), &stat).unwrap();
        fs::write(root.join("123/task/123/stat"), &stat).unwrap();
        fs::write(root.join("123/status"), "Name:\tfoo\nVmRSS:\t1024 kB\nVmSize:\t2048 kB\n")
            .unwrap();
        fs::write(
            root.join("123/io"),
            "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
        )
        .unwrap();
        fs::write(root.join("uptime"), "1000.00 0.00\n").unwrap();
    }

    #[test]
    fn network_read_errors_preserve_io_error_kinds() {
        use std::io::{Error, ErrorKind};

        assert_eq!(
            NetworkReadError::from_io(&Error::from(ErrorKind::PermissionDenied)),
            NetworkReadError::PermissionDenied
        );
        assert_eq!(
            NetworkReadError::from_io(&Error::from(ErrorKind::NotFound)),
            NetworkReadError::NotFound
        );
        assert_eq!(
            NetworkReadError::from_io(&Error::from(ErrorKind::InvalidData)),
            NetworkReadError::InvalidData
        );
        assert!(matches!(
            NetworkReadError::from_io(&Error::from(ErrorKind::TimedOut)),
            NetworkReadError::Other(ErrorKind::TimedOut)
        ));
    }

    #[test]
    fn missing_inventory_takes_precedence_over_absent_tcp_counters() {
        let brief = NetworkBrief::default();
        assert_eq!(
            network_coverage_reason(&brief, false),
            Some(NetworkRateReason::InventoryUnavailable)
        );
    }

    #[test]
    fn one_shot_tcp_rates_require_two_live_samples() {
        let mut sockets =
            [SocketInfo { traffic_source: TrafficSource::TcpLifetime, ..Default::default() }];
        initialize_socket_rates(&mut sockets, None);
        assert!(!sockets[0].rates_valid);
        assert_eq!(sockets[0].rate_reason, NetworkRateReason::NeedsLiveSamples);
    }

    #[test]
    fn unix_table_failure_does_not_invalidate_tcp_coverage() {
        let mut brief = NetworkBrief {
            fd_scan_available: true,
            fd_scan_complete: true,
            inventory_stable: true,
            tcp_counters_complete: true,
            table_errors: vec![NetworkTableError {
                table: "unix",
                error: NetworkReadError::PermissionDenied,
            }],
            ..Default::default()
        };
        assert!(brief.tcp_counts_complete());
        assert!(!brief.unix_counts_complete());
        assert_eq!(network_coverage_reason(&brief, true), None);
        brief.tcp_counters_complete = false;
        assert_eq!(
            network_coverage_reason(&brief, true),
            Some(NetworkRateReason::TcpCountersIncomplete)
        );
    }

    #[test]
    fn ipv4_only_coverage_ignores_missing_ipv6_tables() {
        let brief = NetworkBrief {
            fd_scan_available: true,
            fd_scan_complete: true,
            inventory_stable: true,
            tcp_ipv4_required: true,
            tcp_ipv6_required: false,
            udp_ipv4_required: true,
            udp_ipv6_required: false,
            tcp_counters_complete: true,
            table_errors: vec![
                NetworkTableError { table: "tcp6", error: NetworkReadError::NotFound },
                NetworkTableError { table: "udp6", error: NetworkReadError::NotFound },
            ],
            ..Default::default()
        };
        assert!(brief.tcp_counts_complete());
        assert!(brief.udp_counts_complete());
        assert_eq!(network_coverage_reason(&brief, true), None);
    }

    #[test]
    fn changing_inventory_invalidates_network_rates() {
        let brief = NetworkBrief {
            fd_scan_available: true,
            fd_scan_complete: true,
            inventory_stable: false,
            tcp_counters_complete: true,
            ..Default::default()
        };
        assert_eq!(
            network_coverage_reason(&brief, true),
            Some(NetworkRateReason::InventoryUnavailable)
        );
    }

    #[test]
    fn sampled_cpu_uses_tick_delta_and_elapsed_time() {
        let full_cpu = sampled_permyriad(100, 100, 1_000_000_000);
        assert_eq!(full_cpu, 10_000);
        let half_cpu = sampled_permyriad(50, 100, 1_000_000_000);
        assert_eq!(half_cpu, 5_000);
        assert_eq!(sampled_permyriad(100, 100, 0), 0);
        assert_eq!(sampled_permyriad(100, 0, 1_000_000_000), 0);
    }

    #[test]
    fn lifetime_cpu_uses_process_elapsed_time() {
        assert_eq!(lifetime_cpu(100, 0, 0, 100, 1.0), 10_000);
        assert_eq!(lifetime_cpu(1, 0, 0, 100, 0.01), 10_000);
        assert_eq!(lifetime_cpu(0, 0, 0, 100, 1.0), 0);
    }

    #[test]
    fn rate_uses_elapsed_seconds() {
        assert_eq!(rate_per_second(1_500, 500, 1_000_000_000), 1_000);
        assert_eq!(rate_per_second(1_500, 500, 500_000_000), 2_000);
        assert_eq!(rate_per_second(400, 500, 1_000_000_000), 0);
    }

    #[test]
    fn sampler_requires_two_samples_for_rates() {
        let queue = SocketInfo {
            inode: 1,
            traffic_source: TrafficSource::Queue,
            rx_bytes: 1_000,
            tx_bytes: 2_000,
            ..Default::default()
        };
        let mut sampler = Sampler::new();
        let mut queue_sockets = [queue];
        let now = Instant::now();
        let (valid, _, _, reason) = sampler.network_rates_at(
            &mut queue_sockets,
            Some(NetworkRateReason::NoTcpLifetimeCounters),
            now,
        );
        assert!(!valid);
        assert_eq!(reason, NetworkRateReason::NoTcpLifetimeCounters);
        assert_eq!(queue_sockets[0].rate_reason, NetworkRateReason::NoTcpLifetimeCounters);
        assert!(!queue_sockets[0].rates_valid);

        let tcp = SocketInfo {
            inode: 2,
            traffic_source: TrafficSource::TcpLifetime,
            rx_bytes: 100,
            tx_bytes: 200,
            tcp_retransmits: 1,
            ..Default::default()
        };
        let mut sampler = Sampler::new();
        let mut sockets = [tcp];
        let first = sampler.network_rates_at(&mut sockets, None, now);
        assert!(!first.0);
        assert_eq!(first.3, NetworkRateReason::FirstSample);
        assert_eq!(sockets[0].rate_reason, NetworkRateReason::FirstSample);
        assert!(!sockets[0].rates_valid);

        sockets[0].rx_bytes = 1_100;
        sockets[0].tx_bytes = 2_400;
        sockets[0].tcp_retransmits = 3;
        let second = sampler.network_rates_at(&mut sockets, None, now + Duration::from_secs(1));
        assert!(second.0);
        assert_eq!(second.1, 1_000);
        assert_eq!(second.2, 2_200);
        assert_eq!(sockets[0].rx_bps, 1_000);
        assert_eq!(sockets[0].tx_bps, 2_200);
        assert_eq!(sockets[0].retransmits_per_second, 2);
        assert!(sockets[0].rates_valid);
    }

    #[test]
    fn per_socket_rates_reject_counter_resets() {
        let tcp = |rx_bytes, tx_bytes, retransmits| SocketInfo {
            inode: 1,
            traffic_source: TrafficSource::TcpLifetime,
            rx_bytes,
            tx_bytes,
            tcp_retransmits: retransmits,
            ..Default::default()
        };
        let now = Instant::now();
        let mut sampler = Sampler::new();
        let mut sockets = [tcp(1_000, 2_000, 5)];
        sampler.network_rates_at(&mut sockets, None, now);
        sockets[0].rx_bytes = 500;
        let result = sampler.network_rates_at(&mut sockets, None, now + Duration::from_secs(1));
        assert!(!result.0);
        assert_eq!(result.3, NetworkRateReason::CounterReset);
        assert!(!sockets[0].rates_valid);
        assert_eq!(sockets[0].rate_reason, NetworkRateReason::CounterReset);
        assert_eq!((sockets[0].rx_bps, sockets[0].tx_bps), (0, 0));
    }

    #[test]
    fn network_rates_are_invalid_when_tcp_membership_changes() {
        let tcp = |inode, rx_bytes, tx_bytes| SocketInfo {
            inode,
            traffic_source: TrafficSource::TcpLifetime,
            rx_bytes,
            tx_bytes,
            ..Default::default()
        };

        let now = Instant::now();
        let mut sampler = Sampler::new();
        let mut first = [tcp(1, 100, 200), tcp(2, 10, 20)];
        assert!(!sampler.network_rates_at(&mut first, None, now).0);
        let mut changed = [tcp(1, 300, 400), tcp(3, 5, 6)];
        let result = sampler.network_rates_at(&mut changed, None, now + Duration::from_secs(1));
        assert!(!result.0);
        assert_eq!(result.3, NetworkRateReason::SocketSetChanged);
        assert!(changed.iter().all(|socket| !socket.rates_valid));
        assert!(changed
            .iter()
            .all(|socket| socket.rate_reason == NetworkRateReason::SocketSetChanged));
    }

    #[test]
    fn process_identity_change_resets_all_sampler_baselines() {
        let mut sampler = Sampler::new();
        assert!(!sampler.begin_process(123, 100));
        let now = Instant::now();
        sampler.process_cpu = Some(CpuSample { ticks: 10, start_time_ticks: 100, at: now });
        sampler.thread_cpu.insert(123, CpuSample { ticks: 5, start_time_ticks: 100, at: now });
        sampler.network.insert(1, CounterSample { rx: 10, tx: 20, retransmits: 2, at: now });
        sampler.network_initialized = true;
        sampler.io = Some(IoSample { read: 30, write: 40, at: now });

        assert!(sampler.begin_process(123, 200));
        assert!(sampler.process_cpu.is_none());
        assert!(sampler.thread_cpu.is_empty());
        assert!(sampler.network.is_empty());
        assert!(!sampler.network_initialized);
        assert!(sampler.io.is_none());
    }

    #[test]
    fn split_heap_and_stack_mappings_are_aggregated() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        fs::write(
            dir.path().join("123/maps"),
            "01000000-01001000 rw-p 00000000 00:00 0 [heap]\n\
             01800000-01802000 rw-p 00000000 00:00 0 [heap]\n\
             7ffd00000000-7ffd00001000 rw-p 00000000 00:00 0 [stack]\n\
             7ffe00000000-7ffe00002000 rw-p 00000000 00:00 0 [stack]\n",
        )
        .unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());

        let mut sampler = Sampler::new();
        let snapshot = capture_snapshot_with_sampler("123", View::Overview, &mut sampler).unwrap();

        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(snapshot.memory_layout.heap_start, 0x0100_0000);
        assert_eq!(snapshot.memory_layout.heap_end, 0x0180_2000);
        assert_eq!(snapshot.memory_layout.stack_start, 0x7ffe_0000_2000);
        assert_eq!(snapshot.memory_layout.stack_end, 0x7ffd_0000_0000);
    }

    #[test]
    fn extended_capture_adds_system_and_process_inventories() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        fs::write(
            dir.path().join("stat"),
            "cpu  100 20 30 1000 40 5 6 7 0 0\n\
             cpu0 50 10 15 500 20 2 3 4 0 0\n\
             ctxt 12345\nprocesses 99\nprocs_running 2\nprocs_blocked 1\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("meminfo"),
            "MemTotal:       16000 kB\nMemAvailable:    8000 kB\nMemFree:         4000 kB\n",
        )
        .unwrap();
        fs::write(dir.path().join("loadavg"), "0.50 0.40 0.30 1/100 123\n").unwrap();
        fs::create_dir_all(dir.path().join("pressure")).unwrap();
        fs::write(
            dir.path().join("pressure/cpu"),
            "some avg10=1.00 avg60=2.00 avg300=3.00 total=10\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("123/limits"),
            "Max open files            64                   128                    files\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("123/status"),
            "Name:\tfoo\nVmPeak:\t4096 kB\nVmHWM:\t2048 kB\nVmRSS:\t1024 kB\nVmSize:\t4096 kB\nVmSwap:\t64 kB\nRssAnon:\t512 kB\nRssFile:\t384 kB\nRssShmem:\t128 kB\nVmData:\t512 kB\nVmStk:\t128 kB\nVmExe:\t64 kB\nVmLib:\t256 kB\nVmPTE:\t32 kB\nVmLck:\t16 kB\nThreads:\t3\nvoluntary_ctxt_switches:\t10\nnonvoluntary_ctxt_switches:\t2\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("123/smaps_rollup"),
            "00400000-0040b000 r--p 00000000 00:00 0 [rollup]\nRss: 1024 kB\nPss: 700 kB\nPss_Anon: 500 kB\nPss_File: 150 kB\nPss_Shmem: 50 kB\nPrivate_Dirty: 400 kB\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("123/fd")).unwrap();
        fs::create_dir_all(dir.path().join("123/fdinfo")).unwrap();
        std::os::unix::fs::symlink("/tmp/demo.log", dir.path().join("123/fd/3")).unwrap();
        fs::write(dir.path().join("123/fdinfo/3"), "pos:\t12\nflags:\t02100002\nino:\t99\n")
            .unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());

        let standard = capture_snapshot_with_mode("123", View::Overview, CaptureMode::Standard)
            .expect("standard capture");
        assert!(!standard.extended);
        assert!(!standard.fd_inventory.available);
        assert!(standard.system.cpu.available);
        assert_eq!(standard.system.memory.total_kb, Some(16_000));
        assert_eq!(standard.system.pressure.cpu.some.map(|line| line.avg10), Some(100));

        let extended = capture_snapshot_with_mode("123", View::Overview, CaptureMode::Extended)
            .expect("extended capture");
        std::env::remove_var("PROCPRISM_PROC_DIR");

        assert!(extended.extended);
        assert_eq!(extended.process_extra.status.threads, Some(3));
        assert_eq!(extended.process_extra.status.vm_peak_kb, Some(4_096));
        assert_eq!(extended.process_extra.smaps_rollup.as_ref().and_then(|r| r.pss_kb), Some(700));
        assert_eq!(extended.system.memory.total_kb, Some(16_000));
        assert_eq!(extended.system.memory.available_kb, Some(8_000));
        assert_eq!(extended.fd_inventory.nofile.soft, crate::fd::LimitValue::Value(64));
        assert!(extended.fd_inventory.available);
        assert!(extended.fd_inventory.complete);
        assert_eq!(extended.fd_inventory.total, 1);
        assert_eq!(extended.fd_inventory.entries[0].pos, Some(12));
        assert_eq!(extended.fd_inventory.entries[0].inode, Some(99));
        assert_eq!(extended.fd_inventory.entries[0].target, "/tmp/demo.log");
    }

    #[test]
    fn sampler_keeps_system_rates_independent_of_process_resets() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        fs::write(
            dir.path().join("stat"),
            "cpu  100 0 0 1000 0 0 0 0 0 0\ncpu0 100 0 0 1000 0 0 0 0 0 0\n",
        )
        .unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());
        let mut sampler = Sampler::new();
        let first = capture_snapshot_with_sampler_mode(
            "123",
            View::Overview,
            &mut sampler,
            CaptureMode::Extended,
        )
        .unwrap();
        assert!(first.system.cpu.usage.is_none());

        fs::write(
            dir.path().join("stat"),
            "cpu  200 0 0 1100 0 0 0 0 0 0\ncpu0 200 0 0 1100 0 0 0 0 0 0\n",
        )
        .unwrap();
        let second = capture_snapshot_with_sampler_mode(
            "123",
            View::Overview,
            &mut sampler,
            CaptureMode::Extended,
        )
        .unwrap();
        std::env::remove_var("PROCPRISM_PROC_DIR");

        assert!(second.system.cpu.usage.is_some());
        assert!(sampler.system_cpu.is_some());
    }

    #[test]
    fn reset_samples_clears_dynamic_state_and_keeps_executable_cache() {
        let mut sampler = Sampler::new();
        assert!(!sampler.begin_process(123, 100));
        let now = Instant::now();
        sampler.process_cpu = Some(CpuSample { ticks: 10, start_time_ticks: 100, at: now });
        sampler.thread_cpu.insert(123, CpuSample { ticks: 5, start_time_ticks: 100, at: now });
        sampler.network.insert(1, CounterSample { rx: 10, tx: 20, retransmits: 2, at: now });
        sampler.network_initialized = true;
        sampler.io = Some(IoSample { read: 30, write: 40, at: now });
        let _ = sampler.executable.layout(std::path::Path::new("/proc/self/exe"), &[]);
        assert!(sampler.executable.is_cached());

        sampler.reset_samples();
        assert!(!sampler.has_samples());
        assert!(sampler.executable.is_cached());
    }

    #[test]
    fn capture_rejects_process_identity_change_during_reads() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());
        let replacement = "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 200 1000 100 0 0 0\n".to_string();
        let root = dir.path().to_path_buf();
        let result = capture_snapshot_inner_with_probe("123", View::Overview, None, || {
            fs::write(root.join("123/stat"), replacement).unwrap()
        });
        std::env::remove_var("PROCPRISM_PROC_DIR");
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("identity changed"), "unexpected error: {error}");
    }

    #[test]
    fn process_identity_change_clears_executable_cache() {
        let mut sampler = Sampler::new();
        assert!(!sampler.begin_process(123, 100));
        let _ = sampler.executable.layout(std::path::Path::new("/proc/self/exe"), &[]);
        assert!(sampler.executable.is_cached());

        assert!(sampler.begin_process(123, 200));
        assert!(!sampler.executable.is_cached());
    }

    #[test]
    fn cpu_sample_resets_when_thread_start_time_changes() {
        let now = Instant::now();
        let mut slot =
            Some(CpuSample { ticks: 100, start_time_ticks: 10, at: now - Duration::from_secs(1) });

        let (value, valid) = sample_cpu_at(&mut slot, 200, 10, 100, now);
        assert!(valid);
        assert_eq!(value, 10_000);

        let (_, valid) = sample_cpu_at(&mut slot, 250, 11, 100, now);
        assert!(!valid);
        let (value, valid) = sample_cpu_at(&mut slot, 300, 11, 100, now + Duration::from_secs(1));
        assert!(valid);
        assert_eq!(value, 5_000);
    }

    #[test]
    fn thread_cpu_samples_are_capped_at_one_cpu() {
        let now = Instant::now();
        let mut slot =
            Some(CpuSample { ticks: 0, start_time_ticks: 10, at: now - Duration::from_secs(1) });

        let (value, valid) = sample_thread_cpu_at(&mut slot, 250, 10, 100, now);
        assert!(valid);
        assert_eq!(value, 10_000);
    }

    #[test]
    fn cpu_tracker_shares_sampling_and_prunes_missing_ids() {
        let now = Instant::now();
        let mut tracker = CpuTracker::default();
        assert_eq!(tracker.sample_at(1, 100, 10, 100, now), (0, false));
        let (value, valid) = tracker.sample_at(1, 200, 10, 100, now + Duration::from_secs(1));
        assert!(valid);
        assert_eq!(value, 10_000);
        assert_eq!(tracker.sample_at(2, 50, 20, 100, now), (0, false));
        assert_eq!(tracker.samples.len(), 2);

        let mut keep = std::collections::HashSet::new();
        keep.insert(1);
        tracker.retain(&keep);
        assert!(tracker.samples.contains_key(&1));
        assert!(!tracker.samples.contains_key(&2));

        let (_, valid) = tracker.sample_at(1, 300, 11, 100, now + Duration::from_secs(2));
        assert!(!valid);
    }

    #[test]
    fn capture_resets_sampler_when_pid_start_time_changes() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        std::env::set_var("PROCPRISM_PROC_DIR", dir.path());

        let mut sampler = Sampler::new();
        let first = capture_snapshot_with_sampler("123", View::Overview, &mut sampler).unwrap();
        assert_eq!(first.basic.start_time_ticks, 100);
        assert!(first.basic.cpu_valid);
        assert!(first.basic.cpu_lifetime_average);
        assert!(first.threads[0].cpu_valid);
        assert!(first.threads[0].cpu_lifetime_average);
        assert!(!first.io_stats.rates_valid);

        let second = capture_snapshot_with_sampler("123", View::Overview, &mut sampler).unwrap();
        assert!(second.basic.cpu_valid);
        assert!(!second.basic.cpu_lifetime_average);
        assert!(second.io_stats.rates_valid);

        write_capture_proc(&dir, 200);
        let third = capture_snapshot_with_sampler("123", View::Overview, &mut sampler).unwrap();
        assert_eq!(third.basic.start_time_ticks, 200);
        assert!(!third.basic.cpu_valid);
        assert!(!third.basic.cpu_lifetime_average);
        assert!(!third.threads[0].cpu_valid);
        assert!(!third.io_stats.rates_valid);

        let fourth = capture_snapshot_with_sampler("123", View::Overview, &mut sampler).unwrap();
        assert!(fourth.basic.cpu_valid);
        assert!(!fourth.basic.cpu_lifetime_average);
        assert!(fourth.io_stats.rates_valid);
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn io_rates_need_an_available_counter_and_two_samples() {
        let mut sampler = Sampler::new();
        let mut io =
            IoStats { read_bytes: 100, write_bytes: 200, available: true, ..Default::default() };
        sampler.io_rates(&mut io);
        assert!(!io.rates_valid);
        sampler.io_rates(&mut io);
        assert!(io.rates_valid);
        assert_eq!((io.read_bps, io.write_bps), (0, 0));

        io.read_bytes = 50;
        sampler.io_rates(&mut io);
        assert!(!io.rates_valid);

        io.available = false;
        sampler.io_rates(&mut io);
        assert!(!io.rates_valid);
    }

    #[test]
    fn capture_rejects_exec_during_reads() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        let root = dir.path().to_path_buf();
        let old_exe = root.join("old-exe");
        let new_exe = root.join("new-exe");
        fs::write(&old_exe, b"old image").unwrap();
        fs::write(&new_exe, b"new image with a different size").unwrap();
        std::os::unix::fs::symlink(&old_exe, root.join("123/exe")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", &root);

        let result = capture_snapshot_inner_with_probe("123", View::Overview, None, || {
            fs::remove_file(root.join("123/exe")).unwrap();
            std::os::unix::fs::symlink(&new_exe, root.join("123/exe")).unwrap();
        });

        std::env::remove_var("PROCPRISM_PROC_DIR");
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("exec detected"), "unexpected error: {error}");
    }

    #[test]
    fn capture_rejects_command_line_change_during_reads() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        write_capture_proc(&dir, 100);
        let root = dir.path().to_path_buf();
        fs::write(root.join("123/cmdline"), "old-command\0").unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", &root);

        let result = capture_snapshot_inner_with_probe("123", View::Overview, None, || {
            fs::write(root.join("123/cmdline"), "new-command\0").unwrap();
        });

        std::env::remove_var("PROCPRISM_PROC_DIR");
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("command line changed"), "unexpected error: {error}");
    }
}
