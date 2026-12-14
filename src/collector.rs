use crate::config::proc_root;
use crate::procfs;
use crate::util;
use anyhow::Result;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Clone)]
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Memory = 1,
    Network = 2,
    Threads = 3,
    Io = 4,
    Overview = 5,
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

#[derive(Debug, Clone, Default)]
pub struct BasicInfo {
    pub pid: u32,
    pub comm: String,
    pub cpu_permyriad: u64,
    pub cpu_valid: bool,
    pub cpu_lifetime_average: bool,
    pub cmdline: String,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryPressure {
    pub rss_kb: u64,
    pub anon_kb: u64,
    pub file_kb: u64,
    pub shmem_kb: u64,
    pub vsz_kb: u64,
    pub swap_kb: u64,
    pub major_faults: u64,
    pub minor_faults: u64,
    pub oom_score_adj: Option<i32>,
}

#[derive(Debug, Clone, Default)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrafficSource {
    TcpLifetime,
    Queue,
    #[default]
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub struct NetworkBrief {
    pub sockets_total: usize,
    pub tcp_count: usize,
    pub udp_count: usize,
    pub unix_count: usize,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub tcp_retransmits: u64,
    pub tcp_queue_rx_bytes: u64,
    pub tcp_queue_tx_bytes: u64,
    pub udp_queue_rx_bytes: u64,
    pub udp_queue_tx_bytes: u64,
    pub tcp_counters_complete: bool,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub rates_valid: bool,
    pub drops: u64,
    pub net_devices: Vec<(String, usize)>,
    pub top_talkers: Vec<TopTalker>,
}

#[derive(Debug, Clone, Default)]
pub struct TopTalker {
    pub rank: usize,
    pub fd: u32,
    pub proto: String,
    pub family: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default)]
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
    pub tcp_retransmits: u64,
    pub local: String,
    pub remote: String,
}

#[derive(Debug, Clone, Default)]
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

#[derive(Debug, Clone, Default)]
pub struct ThreadInfo {
    pub tid: u32,
    pub name: String,
    pub cpu_permyriad: u64,
    pub cpu_valid: bool,
    pub cpu_lifetime_average: bool,
    pub state: char,
    pub priority: i32,
    pub nice: i32,
    pub affinity: String,
}

#[derive(Debug, Clone, Copy)]
struct CpuSample {
    ticks: u64,
    at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct CounterSample {
    rx: u64,
    tx: u64,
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
    process_cpu: Option<CpuSample>,
    thread_cpu: HashMap<u32, CpuSample>,
    network: HashMap<u64, CounterSample>,
    network_initialized: bool,
    io: Option<IoSample>,
}

impl Sampler {
    pub fn new() -> Self {
        Self::default()
    }

    fn network_rates(&mut self, sockets: &[SocketInfo]) -> (bool, u64, u64) {
        let now = Instant::now();
        let mut current = HashMap::new();
        let mut rx_total = 0u128;
        let mut tx_total = 0u128;
        let mut counters_valid = true;

        for socket in sockets.iter().filter(|s| s.traffic_source == TrafficSource::TcpLifetime) {
            if current.contains_key(&socket.inode) {
                continue;
            }
            current.insert(
                socket.inode,
                CounterSample { rx: socket.rx_bytes, tx: socket.tx_bytes, at: now },
            );
            if let Some(previous) = self.network.get(&socket.inode) {
                let elapsed_ns = now.saturating_duration_since(previous.at).as_nanos();
                if socket.rx_bytes < previous.rx || socket.tx_bytes < previous.tx {
                    counters_valid = false;
                } else if elapsed_ns > 0 {
                    rx_total += rate_per_second(socket.rx_bytes, previous.rx, elapsed_ns);
                    tx_total += rate_per_second(socket.tx_bytes, previous.tx, elapsed_ns);
                }
            }
        }

        let membership_changed = self.network_initialized
            && (current.len() != self.network.len()
                || current.keys().any(|inode| !self.network.contains_key(inode)));
        self.network = current;
        let valid = self.network_initialized && counters_valid && !membership_changed;
        self.network_initialized = true;
        (valid, cap_u128(rx_total), cap_u128(tx_total))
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

fn sample_cpu(slot: &mut Option<CpuSample>, ticks: u64, clk_tck: u64) -> (u64, bool) {
    let now = Instant::now();
    let value = slot.and_then(|previous| {
        let elapsed_ns = now.saturating_duration_since(previous.at).as_nanos();
        let delta = ticks.checked_sub(previous.ticks)?;
        if elapsed_ns == 0 {
            None
        } else {
            Some(sampled_permyriad(delta, clk_tck, elapsed_ns))
        }
    });
    *slot = Some(CpuSample { ticks, at: now });
    (value.unwrap_or(0), value.is_some())
}

fn lifetime_cpu(utime: u64, stime: u64, starttime: u64, clk_tck: u64, uptime: f64) -> u64 {
    let clk_tck = clk_tck.max(1);
    let start_secs = starttime as f64 / clk_tck as f64;
    let elapsed = (uptime - start_secs).max(1.0 / clk_tck as f64);
    let total_ticks = utime.saturating_add(stime);
    let total_ns = ((total_ticks as u128).saturating_mul(1_000_000_000) / clk_tck as u128)
        .min(u64::MAX as u128) as u64;
    let delta_ns = (elapsed * 1e9).min(u64::MAX as f64) as u64;
    util::compute_usage_permyriad(total_ns, delta_ns.max(1))
}

pub fn capture_snapshot(pid: &str, view: View) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, None)
}

pub fn capture_snapshot_with_sampler(
    pid: &str,
    view: View,
    sampler: &mut Sampler,
) -> Result<Snapshot> {
    capture_snapshot_inner(pid, view, Some(sampler))
}

fn capture_snapshot_inner(
    pid: &str,
    view: View,
    mut sampler: Option<&mut Sampler>,
) -> Result<Snapshot> {
    let captured_at = crate::live::format_current_time();

    // Basic
    let stat = procfs::read_stat(pid)?;
    let cmdline = procfs::read_cmdline(pid);
    let clk = procfs::clk_tck().max(1);
    let uptime = procfs::read_uptime_secs();
    let total_ticks = stat.utime.saturating_add(stat.stime);
    let lifetime = lifetime_cpu(stat.utime, stat.stime, stat.starttime, clk, uptime);
    let (cpu_permyriad, cpu_valid, cpu_lifetime_average) = match sampler.as_mut() {
        Some(sampler) => {
            let (value, valid) = sample_cpu(&mut sampler.process_cpu, total_ticks, clk);
            (if valid { value } else { lifetime }, valid, false)
        }
        None => (lifetime, true, true),
    };

    let basic = BasicInfo {
        pid: pid.parse().unwrap_or(0),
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
    for m in &maps {
        if m.pathname == "[heap]" {
            layout.heap_start = m.start;
            layout.heap_end = m.end;
        }
        if m.pathname == "[stack]" {
            layout.stack_start = m.end; // stack grows down, start is high
            layout.stack_end = m.start;
        }
    }
    let exe_link = proc_root().join(pid).join("exe");
    if let Some(exe_layout) = crate::elf::executable_layout(&exe_link, &maps) {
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
    let (sockets, mut network_brief) = crate::net::collect(pid);

    if let Some(sampler) = sampler.as_mut() {
        sampler.io_rates(&mut io_stats);
        let (valid, rx_bps, tx_bps) = sampler.network_rates(&sockets);
        network_brief.rates_valid = valid && network_brief.tcp_counters_complete;
        network_brief.rx_bps = rx_bps;
        network_brief.tx_bps = tx_bps;
    }

    // Threads
    let threads = collect_threads(pid, &stat, clk, uptime, sampler);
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
        threads,
    })
}

fn collect_threads(
    pid: &str,
    stat: &procfs::Stat,
    clk_tck: u64,
    uptime: f64,
    mut sampler: Option<&mut Sampler>,
) -> Vec<ThreadInfo> {
    let tids = procfs::read_task_pids(pid);
    let mut seen_tids = Vec::new();
    let mut threads = Vec::new();
    for tid in tids {
        let ts = match procfs::read_thread_stat(pid, &tid) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let tid_num = tid.parse().unwrap_or(0);
        seen_tids.push(tid_num);
        let affinity = procfs::read_thread_affinity(pid, &tid);
        let total_ticks = ts.utime.saturating_add(ts.stime);
        let (cpu_permyriad, cpu_valid, cpu_lifetime_average) = match sampler.as_mut() {
            Some(sampler) => {
                let mut slot = sampler.thread_cpu.get(&tid_num).copied();
                let (value, valid) = sample_cpu(&mut slot, total_ticks, clk_tck);
                if let Some(sample) = slot {
                    sampler.thread_cpu.insert(tid_num, sample);
                }
                let fallback = lifetime_cpu(ts.utime, ts.stime, ts.starttime, clk_tck, uptime);
                (if valid { value } else { fallback }, valid, false)
            }
            None => (lifetime_cpu(ts.utime, ts.stime, ts.starttime, clk_tck, uptime), true, true),
        };

        threads.push(ThreadInfo {
            tid: tid_num,
            name: ts.comm,
            cpu_permyriad,
            cpu_valid,
            cpu_lifetime_average,
            state: util::thread_state_char_from_str(&ts.state.to_string()),
            priority: ts.priority,
            nice: ts.nice,
            affinity,
        });
    }

    if let Some(sampler) = sampler.as_mut() {
        sampler.thread_cpu.retain(|tid, _| seen_tids.contains(tid));
    }

    // Fallback: if no task dir, use main stat
    if threads.is_empty() {
        let (cpu_permyriad, cpu_valid, cpu_lifetime_average) = match sampler.as_mut() {
            Some(_) => (0, false, false),
            None => {
                (lifetime_cpu(stat.utime, stat.stime, stat.starttime, clk_tck, uptime), true, true)
            }
        };
        threads.push(ThreadInfo {
            tid: pid.parse().unwrap_or(0),
            name: stat.comm.clone(),
            cpu_permyriad,
            cpu_valid,
            cpu_lifetime_average,
            state: util::thread_state_char_from_str(&stat.state.to_string()),
            priority: 0,
            nice: 0,
            affinity: "none".to_string(),
        });
    }
    threads
}

#[cfg(test)]
mod tests {
    use super::{
        lifetime_cpu, rate_per_second, sampled_permyriad, IoStats, Sampler, SocketInfo,
        TrafficSource,
    };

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
        assert_eq!(sampler.network_rates(std::slice::from_ref(&queue)), (false, 0, 0));
        assert_eq!(sampler.network_rates(&[queue]), (true, 0, 0));

        let tcp = SocketInfo {
            inode: 2,
            traffic_source: TrafficSource::TcpLifetime,
            rx_bytes: 100,
            tx_bytes: 200,
            ..Default::default()
        };
        let mut sampler = Sampler::new();
        assert_eq!(sampler.network_rates(std::slice::from_ref(&tcp)), (false, 0, 0));
        assert_eq!(sampler.network_rates(&[tcp]), (true, 0, 0));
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

        let mut sampler = Sampler::new();
        assert!(!sampler.network_rates(&[tcp(1, 100, 200), tcp(2, 10, 20)]).0);
        let changed = sampler.network_rates(&[tcp(1, 300, 400), tcp(3, 5, 6)]);
        assert!(!changed.0);

        let mut sampler = Sampler::new();
        assert!(!sampler.network_rates(&[tcp(1, 100, 200), tcp(2, 10, 20)]).0);
        assert!(!sampler.network_rates(&[tcp(1, 300, 400)]).0);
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
}
