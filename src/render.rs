use crate::cgroup::{CgroupLimit, CgroupSnapshot};
use crate::collector::{NetworkBrief, Snapshot, ThreadInfo};
use crate::config::{color_code, C_BOLD, C_CYAN, C_MAGENTA, C_RESET, C_YELLOW};
use crate::procfs::IoReadError;
use crate::util;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    All,
    Process,
    Memory,
    Network,
    Io,
    Threads,
    Cgroup,
}

impl Section {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "process" | "proc" | "summary" => Some(Self::Process),
            "memory" | "mem" => Some(Self::Memory),
            "network" | "net" | "sockets" => Some(Self::Network),
            "io" | "i/o" => Some(Self::Io),
            "threads" | "thread" => Some(Self::Threads),
            "cgroup" | "cgroups" | "limits" => Some(Self::Cgroup),
            _ => None,
        }
    }

    pub fn includes(sections: &[Self], section: Self) -> bool {
        sections.is_empty() || sections.contains(&Self::All) || sections.contains(&section)
    }
}

pub fn print_logo() {
    emitln!("{}{}", color_code(C_CYAN), color_code(C_BOLD));
    emitln!("######  ######  #######  #####  ######  ######  ###  #####  #     #");
    emitln!("#     # #     # #     # #     # #     # #     #  #  #     # ##   ##");
    emitln!("#     # #     # #     # #       #     # #     #  #  #       # # # #");
    emitln!("######  ######  #     # #       ######  ######   #   #####  #  #  #");
    emitln!("#       #   #   #     # #       #       #   #    #        # #     #");
    emitln!("#       #    #  #     # #     # #       #    #   #  #     # #     #");
    emitln!("#       #     # #######  #####  #       #     # ###  #####  #     #");
    emitln!();
    emitln!("releases:{} https://github.com/navidpadid/ProcLens/releases", color_code(C_RESET));
    emitln!("version:{} {}", color_code(C_RESET), env!("PROCPRISM_VERSION"));
    emitln!("like ProcPrism?{} consider giving it a star on GitHub.", color_code(C_RESET));
    emitln!("{}", color_code(C_RESET));
}

pub fn print_process_info(snap: &Snapshot) {
    emitln!();
    emitln!(
        "{}===============================================================",
        color_code(C_CYAN)
    );
    emitln!("PROCESS INFORMATION");
    emitln!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    if !snap.basic.cmdline.is_empty() {
        emitln!(
            "{}Command line:{}   {}",
            color_code(C_YELLOW),
            color_code(C_RESET),
            util::terminal_safe(&snap.basic.cmdline)
        );
    }
    print_det_content(snap);
    emitln!();
    emitln!(
        "{}===============================================================",
        color_code(C_MAGENTA)
    );
    emitln!("THREAD INFORMATION");
    emitln!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    print_threads(snap);
    emitln!("===============================================================");
}

fn print_det_content(snap: &Snapshot) {
    print_det_preamble(snap);

    // Memory pressure
    print_memory_pressure(snap);
    // Memory layout
    print_memory_layout(snap);
    // Network
    print_network(snap);
    // Sockets
    print_sockets(snap);
    // IO
    print_io(snap);
}

fn print_memory_pressure(snap: &Snapshot) {
    let mp = &snap.memory_pressure;
    emitln!();
    emitln!("Memory Pressure Statistics:");
    emitln!("-----------------------------------------------------------------");
    emitln!("  RSS (Resident):  {}", optional_kb(mp.rss_kb));
    emitln!("    - Anonymous:   {}", optional_kb(mp.anon_kb));
    emitln!("    - File-backed: {}", optional_kb(mp.file_kb));
    emitln!("    - Shared Mem:  {}", optional_kb(mp.shmem_kb));
    emitln!("  VSZ (Virtual):   {}", optional_kb(mp.vsz_kb));
    emitln!("  Swap Usage:      {}", optional_kb(mp.swap_kb));
    emitln!("  Page Faults:");
    emitln!("    - Major:       {}", mp.major_faults);
    emitln!("    - Minor:       {}", mp.minor_faults);
    emitln!(
        "    - Total:       {}",
        util::calculate_total_faults(mp.major_faults, mp.minor_faults)
    );
    match mp.oom_score_adj {
        Some(value) => emitln!("  OOM Score Adj:   {}", value),
        None => emitln!("  OOM Score Adj:   unavailable"),
    }
    emitln!("-----------------------------------------------------------------");
}

fn optional_kb(value: Option<u64>) -> String {
    value.map(|value| format!("{value} KB")).unwrap_or_else(|| "N/A".to_string())
}

fn print_layout_line(label: &str, start: u64, end: u64) {
    if end > start {
        emitln!("  {:<17} 0x{:016x} - 0x{:016x}", label, start, end);
    } else {
        emitln!("  {:<17} unavailable", label);
    }
}

fn print_memory_layout(snap: &Snapshot) {
    let ml = &snap.memory_layout;
    emitln!();
    emitln!("Memory Layout:");
    emitln!("-----------------------------------------------------------------");
    print_layout_line("Code Section:", ml.code_start, ml.code_end);
    print_layout_line("Data Section:", ml.data_start, ml.data_end);
    print_layout_line("BSS Section:", ml.bss_start, ml.bss_end);
    print_layout_line("Heap:", ml.heap_start, ml.heap_end);
    print_layout_line("Stack:", ml.stack_end, ml.stack_start);
    if ml.elf_base != 0 {
        emitln!("  {:<17} 0x{:016x}", "ELF Base:", ml.elf_base);
    } else {
        emitln!("  {:<17} unavailable", "ELF Base:");
    }

    // Visualization
    let regions = [
        util::MemoryRegion {
            name: "CODE",
            size: ml.code_end.saturating_sub(ml.code_start),
            exists: ml.code_end > ml.code_start,
        },
        util::MemoryRegion {
            name: "DATA",
            size: ml.data_end.saturating_sub(ml.data_start),
            exists: ml.data_end > ml.data_start,
        },
        util::MemoryRegion {
            name: "BSS",
            size: ml.bss_end.saturating_sub(ml.bss_start),
            exists: ml.bss_end > ml.bss_start,
        },
        util::MemoryRegion {
            name: "HEAP",
            size: ml.heap_end.saturating_sub(ml.heap_start),
            exists: ml.heap_end > ml.heap_start,
        },
        util::MemoryRegion {
            name: "STACK",
            size: ml.stack_start.saturating_sub(ml.stack_end),
            exists: ml.stack_start > ml.stack_end,
        },
    ];
    let total = util::saturating_sum(regions.iter().filter(|r| r.exists).map(|r| r.size));
    if total > 0 {
        emitln!();
        emitln!("Memory Region Sizes (relative; not an address map):");
        emitln!("-----------------------------------------------------------------");
        emitln!(
            "Bars use the sum of available region sizes ({} bytes); unmapped gaps and regions without exact bounds are omitted.",
            total
        );
        emitln!();
        for r in &regions {
            let w = util::calculate_bar_width(r.size, total, 50);
            if let Some(viz) = util::generate_region_visualization(r, w, 50, total) {
                emit!("{}", viz);
            }
        }
        emitln!("-----------------------------------------------------------------");
    }
}

pub fn print_network_socket_counts(nb: &NetworkBrief) {
    if nb.inventory_complete {
        let other =
            if nb.other_count > 0 { format!(", other: {}", nb.other_count) } else { String::new() };
        emitln!(
            "sockets_total: {} (tcp: {}, udp: {}, unix: {}{})",
            nb.sockets_total,
            nb.tcp_count,
            nb.udp_count,
            nb.unix_count,
            other
        );
        emitln!("socket_fds: {}", nb.socket_fds);
    } else if !nb.fd_scan_available {
        let reason = nb
            .inventory_error
            .map(|error| error.reason())
            .unwrap_or_else(|| "unknown error".to_string());
        emitln!("sockets_total: unavailable ({reason})");
        emitln!("socket_fds: unavailable");
    } else {
        let tcp = if nb.tcp_counts_complete() { nb.tcp_count.to_string() } else { "?".to_string() };
        let udp = if nb.udp_counts_complete() { nb.udp_count.to_string() } else { "?".to_string() };
        let unix =
            if nb.unix_counts_complete() { nb.unix_count.to_string() } else { "?".to_string() };
        let show_other = nb.other_count > 0 || !nb.table_errors.is_empty() || !nb.inventory_stable;
        let other = if show_other {
            let value = if nb.fd_scan_complete && nb.table_errors.is_empty() {
                nb.other_count.to_string()
            } else {
                "?".to_string()
            };
            format!(", other: {value}")
        } else {
            String::new()
        };
        emitln!(
            "sockets_total: {} (tcp: {}, udp: {}, unix: {}{}) (partial)",
            nb.sockets_total,
            tcp,
            udp,
            unix,
            other
        );
        emitln!("socket_fds: {} (partial)", nb.socket_fds);
    }
    if !nb.inventory_stable {
        emitln!("socket_inventory: partial (inventory changed during collection)");
    }
    if !nb.fd_scan_available || !nb.fd_scan_complete {
        if let Some(error) = nb.inventory_error {
            emitln!(
                "socket_inventory: {} ({})",
                if nb.fd_scan_available { "partial" } else { "unavailable" },
                error.reason()
            );
        }
    }
    for table in &nb.table_errors {
        emitln!("socket_table {}: unavailable ({})", table.table, table.error.reason());
    }
}

fn print_network(snap: &Snapshot) {
    let nb = &snap.network_brief;
    emitln!();
    emitln!("[network]");
    print_network_socket_counts(nb);
    let tcp_lifetime_available = nb.rate_scope == crate::collector::NetworkRateScope::TcpLifetime
        && nb.tcp_counters_complete;
    if tcp_lifetime_available {
        emitln!("rx_packets: {} (TCP lifetime segments)", nb.rx_packets);
        emitln!("tx_packets: {} (TCP lifetime segments)", nb.tx_packets);
        emitln!("rx_bytes: {} (TCP lifetime)", nb.rx_bytes);
        emitln!("tx_bytes: {} (TCP lifetime)", nb.tx_bytes);
        emitln!("tcp_retransmits: {}", nb.tcp_retransmits);
    } else {
        let reason = nb.rate_reason.label();
        emitln!("rx_packets: N/A ({reason})");
        emitln!("tx_packets: N/A ({reason})");
        emitln!("rx_bytes: N/A ({reason})");
        emitln!("tx_bytes: N/A ({reason})");
        emitln!("tcp_retransmits: N/A ({reason})");
    }
    if nb.tcp_counts_complete() {
        emitln!(
            "tcp_queue_bytes: rx={} tx={} (queued)",
            nb.tcp_queue_rx_bytes,
            nb.tcp_queue_tx_bytes
        );
        emitln!("tcp_listen_backlog: {} (pending connections)", nb.tcp_listen_backlog);
    } else {
        emitln!("tcp_queue_bytes: N/A (TCP table incomplete)");
        emitln!("tcp_listen_backlog: N/A (TCP table incomplete)");
    }
    emitln!("tcp_counters_complete: {}", nb.tcp_counters_complete);
    emitln!("rate_scope: {}", nb.rate_scope.label());
    if nb.udp_counts_complete() {
        emitln!(
            "udp_kernel_memory: rx_alloc={} tx_alloc={} (bytes)",
            nb.udp_rx_alloc_bytes,
            nb.udp_tx_alloc_bytes
        );
    } else {
        emitln!("udp_kernel_memory: N/A (UDP table or socket inventory incomplete)");
    }
    if nb.drops_complete {
        emitln!("drops: {}", nb.drops);
    } else {
        emitln!("drops: N/A (UDP drop counters incomplete)");
    }
    emitln!("drops_complete: {}", nb.drops_complete);
    if nb.socket_scan_truncated {
        emitln!("socket_scan: partial (first {} FDs retained)", crate::config::MAX_SOCKET_FD_SCAN);
    }
    if nb.socket_details_truncated {
        emitln!(
            "socket_details: partial (first {} FDs retained)",
            crate::config::MAX_SOCKET_DETAILS
        );
    }
    if nb.net_devices_truncated {
        emitln!(
            "net_devices: partial (first {} interfaces retained)",
            crate::config::MAX_NETWORK_DEVICES
        );
    }
    if nb.net_devices.is_empty() {
        emitln!("net_devices: none");
    } else {
        let devs: Vec<String> = nb
            .net_devices
            .iter()
            .map(|(n, c)| format!("{}={}", util::terminal_safe(n), c))
            .collect();
        emitln!("net_devices: {}", devs.join(" "));
    }
    emitln!("top_talkers (TCP lifetime):");
    if !tcp_lifetime_available {
        emitln!("  N/A ({})", nb.rate_reason.label());
    } else if nb.top_talkers.is_empty() {
        emitln!("  none");
    } else {
        for t in &nb.top_talkers {
            emitln!(
                "  #{} FD {} Proto: {:<5} Family: {:<10} RX bytes={} TX bytes={} Total bytes={}",
                t.rank,
                t.fd,
                util::terminal_safe(&t.proto),
                util::terminal_safe(&t.family),
                t.rx_bytes,
                t.tx_bytes,
                t.total_bytes
            );
        }
    }
}

fn print_sockets(snap: &Snapshot) {
    emitln!();
    emitln!("Open Sockets:");
    emitln!("-----------------------------------------------------------------");
    if !snap.network_brief.fd_scan_complete {
        let reason = snap
            .network_brief
            .inventory_error
            .map(|error| error.reason())
            .unwrap_or_else(|| "unknown error".to_string());
        let status = if snap.network_brief.fd_scan_available { "partial" } else { "unavailable" };
        emitln!("  Socket inventory {status} ({reason})");
    }
    if snap.sockets.is_empty() {
        if snap.network_brief.inventory_complete {
            emitln!("  No open sockets");
        }
    } else {
        for s in &snap.sockets {
            let family = util::terminal_safe(&s.family);
            let sock_type = util::terminal_safe(&s.sock_type);
            let state = util::terminal_safe(&s.state);
            let proto = util::terminal_safe(&s.proto);
            let local = util::terminal_safe(&s.local);
            let remote = util::terminal_safe(&s.remote);
            emitln!(
                "  [FD {}] Family: {:<10} Type: {:<8} State: {:<12} Proto: {:<5}",
                s.fd,
                family,
                sock_type,
                state,
                proto
            );
            match s.traffic_source {
                crate::collector::TrafficSource::TcpLifetime => {
                    emitln!(
                        "          Traffic: RX segments={} bytes={}  TX segments={} bytes={} (lifetime)",
                        s.rx_packets, s.rx_bytes, s.tx_packets, s.tx_bytes
                    );
                    if s.state == "LISTEN" {
                        emitln!("          Backlog: {} pending connections", s.tcp_listen_backlog);
                    } else {
                        emitln!(
                            "          Queue: RX={} bytes  TX={} bytes (queued)",
                            s.queued_rx_bytes,
                            s.queued_tx_bytes
                        );
                    }
                }
                crate::collector::TrafficSource::Queue => {
                    if s.state == "LISTEN" {
                        emitln!("          Backlog: {} pending connections", s.tcp_listen_backlog);
                    } else {
                        emitln!(
                            "          Traffic: RX queue={} bytes  TX queue={} bytes (queued)",
                            s.queued_rx_bytes,
                            s.queued_tx_bytes
                        );
                    }
                }
                crate::collector::TrafficSource::UdpSocketMemory => emitln!(
                    "          Traffic: RX alloc={} B  TX alloc={} B (UDP kernel socket memory)",
                    s.udp_rx_alloc_bytes,
                    s.udp_tx_alloc_bytes
                ),
                crate::collector::TrafficSource::Unavailable => {
                    if s.proto != "OTHER" {
                        emitln!("          Traffic: unavailable");
                    }
                }
            }
            if s.traffic_source == crate::collector::TrafficSource::TcpLifetime && s.rates_valid {
                emitln!(
                    "          Rates: RX={}/s TX={}/s retransmits={}/s",
                    util::format_compact_size(s.rx_bps, None),
                    util::format_compact_size(s.tx_bps, None),
                    s.retransmits_per_second
                );
            } else {
                emitln!("          Rates: N/A ({})", s.rate_reason.label());
            }
            emitln!("          Local:  {}  Remote: {}", local, remote);
        }
    }
    emitln!("-----------------------------------------------------------------");
}

pub fn io_unavailable_reason(error: Option<&IoReadError>) -> String {
    match error {
        Some(IoReadError::Unsupported) => {
            "I/O accounting unsupported (CONFIG_TASK_IO_ACCOUNTING disabled)".to_string()
        }
        Some(IoReadError::InvalidData) => "invalid /proc/<pid>/io contents".to_string(),
        Some(IoReadError::PermissionDenied) => {
            "permission denied reading /proc/<pid>/io".to_string()
        }
        Some(IoReadError::NotFound) => "/proc/<pid>/io not found".to_string(),
        Some(IoReadError::Other(kind)) => {
            format!("failed to read /proc/<pid>/io ({kind:?})")
        }
        None => "unknown reason".to_string(),
    }
}

fn print_io(snap: &Snapshot) {
    emitln!();
    emitln!("[io]");
    if !snap.io_stats.available {
        emitln!("status: unavailable ({})", io_unavailable_reason(snap.io_stats.error.as_ref()));
        return;
    }
    let io = &snap.io_stats;
    emitln!("rchar: {}", util::format_size_with_unit(io.rchar));
    emitln!("wchar: {}", util::format_size_with_unit(io.wchar));
    emitln!("syscr: {}", io.syscr);
    emitln!("syscw: {}", io.syscw);
    emitln!("read_bytes: {}", util::format_size_with_unit(io.read_bytes));
    emitln!("write_bytes: {}", util::format_size_with_unit(io.write_bytes));
    emitln!("cancelled_write_bytes: {}", util::format_size_with_unit(io.cancelled_write_bytes));
    emitln!("avg_read_bytes_per_syscall: {}", util::format_size_with_unit(io.avg_read_per_syscall));
    emitln!(
        "avg_write_bytes_per_syscall: {}",
        util::format_size_with_unit(io.avg_write_per_syscall)
    );
    emitln!("io_intensity: {}", util::format_size_with_unit(io.io_intensity));
}

pub fn format_cpu_value(valid: bool, permyriad: u64) -> String {
    if !valid {
        return "N/A".to_string();
    }
    format!("{:>4}.{:02}", permyriad / 100, permyriad % 100)
}

pub fn cpu_ceiling_for_threads(threads: &[ThreadInfo]) -> u64 {
    util::cpu_scale_ceiling(
        threads
            .iter()
            .filter(|thread| thread.cpu_valid)
            .map(|thread| thread.cpu_permyriad)
            .max()
            .unwrap_or(0),
    )
}

pub fn cpu_bar(valid: bool, permyriad: u64, ceiling: u64, width: usize) -> String {
    if !valid {
        return "N/A".to_string();
    }
    let ceiling = ceiling.max(1) as u128;
    let value = (permyriad as u128).min(ceiling);
    let mut filled = (value * width as u128 / ceiling) as usize;
    if value > 0 && filled == 0 && width > 0 {
        filled = 1;
    }
    format!("[{}{}]", "=".repeat(filled), " ".repeat(width.saturating_sub(filled)))
}

fn print_threads(snap: &Snapshot) {
    let cpu_ceiling = cpu_ceiling_for_threads(&snap.threads);
    emitln!("TID    NAME             CPU(%)   STATE  KPRIO  NICE  CPU_AFFINITY  CPU_BAR");
    emitln!("-----  ---------------  -------  -----  -----  ----  ----------------  ----------------------");
    for t in &snap.threads {
        let short_name: String = t.name.chars().take(15).collect();
        let name = util::terminal_safe(&short_name);
        let priority = if t.priority_valid { t.priority.to_string() } else { "N/A".to_string() };
        let nice = if t.nice_valid { t.nice.to_string() } else { "N/A".to_string() };
        let affinity =
            if t.affinity_valid { util::terminal_safe(&t.affinity) } else { "N/A".to_string() };
        emitln!(
            "{:<5}  {:<15}  {:>7}   {}      {:>5}      {:>4}  {:<16}  {}",
            t.tid,
            name,
            format_cpu_value(t.cpu_valid, t.cpu_permyriad),
            t.state,
            priority,
            nice,
            affinity,
            cpu_bar(t.cpu_valid, t.cpu_permyriad, cpu_ceiling, 20)
        );
    }
    emitln!("-----------------------------------------------------------------");
    emitln!("Total threads: {}", snap.thread_count);
    if snap.threads_truncated {
        emitln!(
            "Thread details: partial (first {} threads retained)",
            crate::config::MAX_THREAD_DETAILS
        );
    }
    emitln!("CPU bar scale: 0..{}.{:02}%", cpu_ceiling / 100, cpu_ceiling % 100);
    if snap.threads.iter().any(|thread| thread.cpu_valid && thread.cpu_lifetime_average) {
        emitln!("CPU values are lifetime averages.");
    }
}

// ── Live helpers ──
pub fn print_det_preamble(snap: &Snapshot) {
    emitln!("Process ID:      {}", snap.basic.pid);
    emitln!("Name:            {}", util::terminal_safe(&snap.basic.comm));
    if !snap.basic.cpu_valid {
        emitln!("CPU Usage:       N/A");
    } else if snap.basic.cpu_lifetime_average {
        emitln!(
            "CPU Usage (lifetime avg): {}.{:02}%",
            snap.basic.cpu_permyriad / 100,
            snap.basic.cpu_permyriad % 100
        );
    } else {
        emitln!(
            "CPU Usage:       {}.{:02}%",
            snap.basic.cpu_permyriad / 100,
            snap.basic.cpu_permyriad % 100
        );
    }
}

pub fn print_memory_view(snap: &Snapshot) {
    print_memory_pressure(snap);
    print_memory_layout(snap);
}

pub fn print_network_view(snap: &Snapshot) {
    print_network(snap);
    print_sockets(snap);
}

pub fn print_io_view(snap: &Snapshot) {
    print_io(snap);
}

pub fn print_threads_view(snap: &Snapshot) {
    print_threads(snap);
}

pub fn print_cgroup_view(snap: &Snapshot) {
    print_cgroup(snap);
}

pub fn print_process_view(snap: &Snapshot) {
    emitln!();
    emitln!(
        "{}==============================================================={}",
        color_code(C_CYAN),
        color_code(C_RESET)
    );
    emitln!("PROCESS INFORMATION");
    emitln!("===============================================================");
    if !snap.basic.cmdline.is_empty() {
        emitln!(
            "{}Command line:{}   {}",
            color_code(C_YELLOW),
            color_code(C_RESET),
            util::terminal_safe(&snap.basic.cmdline)
        );
    }
    print_det_preamble(snap);
}

pub fn print_selected(snap: &Snapshot, sections: &[Section]) {
    if sections.is_empty() || sections.contains(&Section::All) {
        print_process_info(snap);
        return;
    }
    if Section::includes(sections, Section::Process) {
        print_process_view(snap);
    }
    if Section::includes(sections, Section::Memory) {
        print_memory_view(snap);
    }
    if Section::includes(sections, Section::Network) {
        print_network_view(snap);
    }
    if Section::includes(sections, Section::Io) {
        print_io_view(snap);
    }
    if Section::includes(sections, Section::Threads) {
        emitln!();
        emitln!("THREAD INFORMATION");
        print_threads(snap);
    }
    if Section::includes(sections, Section::Cgroup) {
        print_cgroup_view(snap);
    }
}

pub fn print_compact(snap: &Snapshot, sections: &[Section]) {
    if Section::includes(sections, Section::Process) {
        emitln!("process.pid: {}", snap.basic.pid);
        emitln!("process.name: {}", util::terminal_safe(&snap.basic.comm));
        emitln!(
            "process.cpu: {}",
            format_cpu_value(snap.basic.cpu_valid, snap.basic.cpu_permyriad)
        );
        emitln!("process.threads: {}", snap.thread_count);
        if !snap.basic.cmdline.is_empty() {
            emitln!("process.cmdline: {}", util::terminal_safe(&snap.basic.cmdline));
        }
    }
    if Section::includes(sections, Section::Memory) {
        let memory = &snap.memory_pressure;
        emitln!("memory.rss_kb: {}", optional_compact(memory.rss_kb));
        emitln!("memory.anon_kb: {}", optional_compact(memory.anon_kb));
        emitln!("memory.file_kb: {}", optional_compact(memory.file_kb));
        emitln!("memory.shmem_kb: {}", optional_compact(memory.shmem_kb));
        emitln!("memory.vsz_kb: {}", optional_compact(memory.vsz_kb));
        emitln!("memory.swap_kb: {}", optional_compact(memory.swap_kb));
        emitln!("memory.major_faults: {}", memory.major_faults);
        emitln!("memory.minor_faults: {}", memory.minor_faults);
        emitln!(
            "memory.oom_score_adj: {}",
            memory
                .oom_score_adj
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string())
        );
    }
    if Section::includes(sections, Section::Network) {
        let network = &snap.network_brief;
        emitln!("network.sockets_total: {}", network.sockets_total);
        emitln!("network.socket_fds: {}", network.socket_fds);
        emitln!("network.tcp: {}", network.tcp_count);
        emitln!("network.udp: {}", network.udp_count);
        emitln!("network.unix: {}", network.unix_count);
        emitln!("network.rate_scope: {}", network.rate_scope.label());
        emitln!("network.socket_scan_truncated: {}", network.socket_scan_truncated);
        emitln!("network.socket_details_truncated: {}", network.socket_details_truncated);
        emitln!("network.net_devices_truncated: {}", network.net_devices_truncated);
        if network.rates_valid {
            emitln!("network.rx_bps: {}", network.rx_bps);
            emitln!("network.tx_bps: {}", network.tx_bps);
        } else {
            emitln!("network.rx_bps: N/A ({})", network.rate_reason.label());
            emitln!("network.tx_bps: N/A ({})", network.rate_reason.label());
        }
    }
    if Section::includes(sections, Section::Io) {
        let io = &snap.io_stats;
        if io.available {
            emitln!("io.rchar: {}", io.rchar);
            emitln!("io.wchar: {}", io.wchar);
            emitln!("io.read_bytes: {}", io.read_bytes);
            emitln!("io.write_bytes: {}", io.write_bytes);
            if io.rates_valid {
                emitln!("io.read_bps: {}", io.read_bps);
                emitln!("io.write_bps: {}", io.write_bps);
            } else {
                emitln!("io.rates: N/A");
            }
        } else {
            emitln!("io.status: unavailable ({})", io_unavailable_reason(io.error.as_ref()));
        }
    }
    if Section::includes(sections, Section::Cgroup) {
        print_compact_cgroup(&snap.cgroup);
    }
    if Section::includes(sections, Section::Threads) {
        emitln!("threads.total: {}", snap.thread_count);
        emitln!("threads.truncated: {}", snap.threads_truncated);
        for thread in snap.threads.iter().take(8) {
            emitln!(
                "thread: tid={} name={} cpu={} state={} priority={} nice={} affinity={}",
                thread.tid,
                util::terminal_safe(&thread.name),
                format_cpu_value(thread.cpu_valid, thread.cpu_permyriad),
                thread.state,
                if thread.priority_valid { thread.priority.to_string() } else { "N/A".to_string() },
                if thread.nice_valid { thread.nice.to_string() } else { "N/A".to_string() },
                if thread.affinity_valid {
                    util::terminal_safe(&thread.affinity)
                } else {
                    "N/A".to_string()
                },
            );
        }
    }
}

fn format_limit(limit: Option<CgroupLimit>) -> String {
    match limit {
        Some(CgroupLimit::Limited(value)) => value.to_string(),
        Some(CgroupLimit::Unlimited) => "max".to_string(),
        None => "N/A".to_string(),
    }
}

fn format_byte_limit(limit: Option<CgroupLimit>) -> String {
    match limit {
        Some(CgroupLimit::Limited(value)) => util::format_compact_size(value, None),
        Some(CgroupLimit::Unlimited) => "max".to_string(),
        None => "N/A".to_string(),
    }
}

fn format_cpu_max(cgroup: &CgroupSnapshot) -> String {
    let Some(cpu_max) = &cgroup.cpu_max else {
        return "N/A".to_string();
    };
    let quota = format_limit(cpu_max.quota);
    let period =
        cpu_max.period_us.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string());
    match cpu_max.quota {
        Some(CgroupLimit::Limited(quota_us)) => match cpu_max.period_us {
            Some(period_us) if period_us > 0 => {
                format!("{quota} {period} ({:.2} CPUs)", quota_us as f64 / period_us as f64)
            }
            _ => format!("{quota} {period}"),
        },
        _ => format!("{quota} {period}"),
    }
}

fn pressure_summary(resource: &crate::system::PsiResource) -> String {
    if !resource.available {
        return resource
            .error
            .as_deref()
            .map(|error| format!("N/A ({})", util::terminal_safe(error)))
            .unwrap_or_else(|| "N/A".to_string());
    }
    resource
        .some
        .as_ref()
        .map(|some| format!("{:.2}% some (avg10)", some.avg10 as f64 / 100.0))
        .unwrap_or_else(|| "N/A".to_string())
}

fn print_cgroup(snap: &Snapshot) {
    let cgroup = &snap.cgroup;
    emitln!();
    emitln!(
        "{}==============================================================={}",
        color_code(C_CYAN),
        color_code(C_RESET)
    );
    emitln!("CGROUP INFORMATION (scope: cgroup)");
    emitln!("===============================================================");
    emitln!(
        "Version:          {}",
        match cgroup.version {
            crate::cgroup::CgroupVersion::Unknown => "unknown",
            crate::cgroup::CgroupVersion::V1 => "v1",
            crate::cgroup::CgroupVersion::V2 => "v2",
        }
    );
    emitln!(
        "Path:             {}",
        cgroup.path.as_deref().map(util::terminal_safe).unwrap_or_else(|| "N/A".to_string())
    );
    if !cgroup.available {
        emitln!(
            "Status:           unavailable ({})",
            util::terminal_safe(
                cgroup
                    .error
                    .as_deref()
                    .or(cgroup.membership_error.as_deref())
                    .unwrap_or("cgroup metrics unavailable")
            )
        );
        return;
    }
    emitln!("Status:           available");
    emitln!(
        "Memory current:   {}",
        cgroup
            .memory_current_bytes
            .map(|value| util::format_compact_size(value, None))
            .unwrap_or_else(|| "N/A".to_string())
    );
    emitln!("Memory max:       {}", format_byte_limit(cgroup.memory_max));
    emitln!("CPU max:          {}", format_cpu_max(cgroup));
    if cgroup.cpu_stat.available {
        emitln!(
            "CPU throttled:    {} periods / {} throttled / {} us",
            cgroup
                .cpu_stat
                .nr_periods
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string()),
            cgroup
                .cpu_stat
                .nr_throttled
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string()),
            cgroup
                .cpu_stat
                .throttled_us
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string())
        );
    } else {
        emitln!("CPU throttled:    N/A");
    }
    emitln!(
        "PIDs current/max: {} / {}",
        cgroup.pids_current.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string()),
        format_limit(cgroup.pids_max)
    );
    emitln!("CPU pressure:     {}", pressure_summary(&cgroup.pressure.cpu));
    emitln!("Memory pressure:  {}", pressure_summary(&cgroup.pressure.memory));
    emitln!("I/O pressure:     {}", pressure_summary(&cgroup.pressure.io));
    for error in &cgroup.source_errors {
        emitln!(
            "Source {}: {}",
            util::terminal_safe(&error.source),
            util::terminal_safe(&error.message)
        );
    }
}

fn print_compact_cgroup(cgroup: &CgroupSnapshot) {
    emitln!("cgroup.scope: cgroup");
    emitln!(
        "cgroup.version: {}",
        match cgroup.version {
            crate::cgroup::CgroupVersion::Unknown => "unknown",
            crate::cgroup::CgroupVersion::V1 => "v1",
            crate::cgroup::CgroupVersion::V2 => "v2",
        }
    );
    emitln!("cgroup.available: {}", cgroup.available);
    emitln!(
        "cgroup.path: {}",
        cgroup.path.as_deref().map(util::terminal_safe).unwrap_or_else(|| "N/A".to_string())
    );
    if let Some(error) = cgroup.error.as_deref().or(cgroup.membership_error.as_deref()) {
        emitln!("cgroup.error: {}", util::terminal_safe(error));
    }
    emitln!(
        "cgroup.memory_current_bytes: {}",
        cgroup
            .memory_current_bytes
            .map(|value| value.to_string())
            .unwrap_or_else(|| "N/A".to_string())
    );
    emitln!(
        "cgroup.memory_max: {}",
        match cgroup.memory_max {
            Some(CgroupLimit::Limited(value)) => value.to_string(),
            Some(CgroupLimit::Unlimited) => "max".to_string(),
            None => "N/A".to_string(),
        }
    );
    emitln!(
        "cgroup.cpu_max: {}",
        cgroup
            .cpu_max
            .as_ref()
            .map(|cpu_max| format!(
                "{} {}",
                format_limit(cpu_max.quota),
                cpu_max
                    .period_us
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "N/A".to_string())
            ))
            .unwrap_or_else(|| "N/A".to_string())
    );
    emitln!(
        "cgroup.cpu_nr_throttled: {}",
        cgroup
            .cpu_stat
            .nr_throttled
            .map(|value| value.to_string())
            .unwrap_or_else(|| "N/A".to_string())
    );
    emitln!(
        "cgroup.pids_current: {}",
        cgroup.pids_current.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string())
    );
    emitln!(
        "cgroup.pids_max: {}",
        match cgroup.pids_max {
            Some(CgroupLimit::Limited(value)) => value.to_string(),
            Some(CgroupLimit::Unlimited) => "max".to_string(),
            None => "N/A".to_string(),
        }
    );
}

fn optional_compact(value: Option<u64>) -> String {
    value.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string())
}
