use crate::collector::{NetworkBrief, Snapshot, ThreadInfo};
use crate::config::{color_code, C_BOLD, C_CYAN, C_MAGENTA, C_RESET, C_YELLOW};
use crate::procfs::IoReadError;
use crate::util;

pub fn print_logo() {
    println!("{}{}", color_code(C_CYAN), color_code(C_BOLD));
    println!(" /$$$$$$$                               /$$                                    ");
    println!("| $$__  $$                             | $$                                    ");
    println!("| $$  \\ $$ /$$$$$$   /$$$$$$   /$$$$$$$| $$        /$$$$$$  /$$$$$$$   /$$$$$$$");
    println!("| $$$$$$$//$$__  $$ /$$__  $$ /$$_____/| $$       /$$__  $$| $$__  $$ /$$_____/");
    println!("| $$____/| $$  \\__/| $$  \\ $$| $$      | $$      | $$$$$$$$| $$  \\ $$|  $$$$$$ ");
    println!("| $$     | $$      | $$  | $$| $$      | $$      | $$_____/| $$  | $$ \\____  $$");
    println!("| $$     | $$      |  $$$$$$/|  $$$$$$$| $$$$$$$$|  $$$$$$$| $$  | $$ /$$$$$$$/");
    println!("|__/     |__/       \\______/  \\_______/|________/ \\_______/|__/  |__/|_______/ ");
    println!("                                                                               ");
    println!(
        "latest release:{} https://github.com/navidpadid/ProcLens/releases/latest",
        color_code(C_RESET)
    );
    println!("version:{} {}", color_code(C_RESET), env!("PROCLENS_VERSION"));
    println!("like ProcLens?{} consider giving it a star on GitHub.", color_code(C_RESET));
    println!("{}", color_code(C_RESET));
}

pub fn print_process_info(snap: &Snapshot) {
    println!();
    println!(
        "{}===============================================================",
        color_code(C_CYAN)
    );
    println!("PROCESS INFORMATION");
    println!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    if !snap.basic.cmdline.is_empty() {
        println!(
            "{}Command line:{}   {}",
            color_code(C_YELLOW),
            color_code(C_RESET),
            util::terminal_safe(&snap.basic.cmdline)
        );
    }
    print_det_content(snap);
    println!();
    println!(
        "{}===============================================================",
        color_code(C_MAGENTA)
    );
    println!("THREAD INFORMATION");
    println!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    print_threads(snap);
    println!("===============================================================");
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
    println!();
    println!("Memory Pressure Statistics:");
    println!("-----------------------------------------------------------------");
    println!("  RSS (Resident):  {} KB", mp.rss_kb);
    println!("    - Anonymous:   {} KB", mp.anon_kb);
    println!("    - File-backed: {} KB", mp.file_kb);
    println!("    - Shared Mem:  {} KB", mp.shmem_kb);
    println!("  VSZ (Virtual):   {} KB", mp.vsz_kb);
    println!("  Swap Usage:      {} KB", mp.swap_kb);
    println!("  Page Faults:");
    println!("    - Major:       {}", mp.major_faults);
    println!("    - Minor:       {}", mp.minor_faults);
    println!(
        "    - Total:       {}",
        util::calculate_total_faults(mp.major_faults, mp.minor_faults)
    );
    match mp.oom_score_adj {
        Some(value) => println!("  OOM Score Adj:   {}", value),
        None => println!("  OOM Score Adj:   unavailable"),
    }
    println!("-----------------------------------------------------------------");
}

fn print_layout_line(label: &str, start: u64, end: u64) {
    if end > start {
        println!("  {:<17} 0x{:016x} - 0x{:016x}", label, start, end);
    } else {
        println!("  {:<17} unavailable", label);
    }
}

fn print_memory_layout(snap: &Snapshot) {
    let ml = &snap.memory_layout;
    println!();
    println!("Memory Layout:");
    println!("-----------------------------------------------------------------");
    print_layout_line("Code Section:", ml.code_start, ml.code_end);
    print_layout_line("Data Section:", ml.data_start, ml.data_end);
    print_layout_line("BSS Section:", ml.bss_start, ml.bss_end);
    print_layout_line("Heap:", ml.heap_start, ml.heap_end);
    print_layout_line("Stack:", ml.stack_end, ml.stack_start);
    if ml.elf_base != 0 {
        println!("  {:<17} 0x{:016x}", "ELF Base:", ml.elf_base);
    } else {
        println!("  {:<17} unavailable", "ELF Base:");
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
        println!();
        println!("Memory Region Sizes (relative; not an address map):");
        println!("-----------------------------------------------------------------");
        println!(
            "Bars use the sum of available region sizes ({} bytes); unmapped gaps and regions without exact bounds are omitted.",
            total
        );
        println!();
        for r in &regions {
            let w = util::calculate_bar_width(r.size, total, 50);
            if let Some(viz) = util::generate_region_visualization(r, w, 50, total) {
                print!("{}", viz);
            }
        }
        println!("-----------------------------------------------------------------");
    }
}

pub fn print_network_socket_counts(nb: &NetworkBrief) {
    if nb.inventory_complete {
        println!(
            "sockets_total: {} (tcp: {}, udp: {}, unix: {})",
            nb.sockets_total, nb.tcp_count, nb.udp_count, nb.unix_count
        );
        println!("socket_fds: {}", nb.socket_fds);
    } else if !nb.fd_scan_available {
        let reason = nb
            .inventory_error
            .map(|error| error.reason())
            .unwrap_or_else(|| "unknown error".to_string());
        println!("sockets_total: unavailable ({reason})");
        println!("socket_fds: unavailable");
    } else {
        let tcp = if nb.tcp_counts_complete() { nb.tcp_count.to_string() } else { "?".to_string() };
        let udp = if nb.udp_counts_complete() { nb.udp_count.to_string() } else { "?".to_string() };
        let unix =
            if nb.unix_counts_complete() { nb.unix_count.to_string() } else { "?".to_string() };
        println!(
            "sockets_total: {} (tcp: {}, udp: {}, unix: {}) (partial)",
            nb.sockets_total, tcp, udp, unix
        );
        println!("socket_fds: {} (partial)", nb.socket_fds);
    }
    if !nb.fd_scan_available || !nb.fd_scan_complete {
        if let Some(error) = nb.inventory_error {
            println!(
                "socket_inventory: {} ({})",
                if nb.fd_scan_available { "partial" } else { "unavailable" },
                error.reason()
            );
        }
    }
    for table in &nb.table_errors {
        println!("socket_table {}: unavailable ({})", table.table, table.error.reason());
    }
}

fn print_network(snap: &Snapshot) {
    let nb = &snap.network_brief;
    println!();
    println!("[network]");
    print_network_socket_counts(nb);
    let tcp_lifetime_available = nb.rate_scope == crate::collector::NetworkRateScope::TcpLifetime
        && nb.tcp_counters_complete;
    if tcp_lifetime_available {
        println!("rx_packets: {} (TCP lifetime segments)", nb.rx_packets);
        println!("tx_packets: {} (TCP lifetime segments)", nb.tx_packets);
        println!("rx_bytes: {} (TCP lifetime)", nb.rx_bytes);
        println!("tx_bytes: {} (TCP lifetime)", nb.tx_bytes);
        println!("tcp_retransmits: {}", nb.tcp_retransmits);
    } else {
        let reason = nb.rate_reason.label();
        println!("rx_packets: N/A ({reason})");
        println!("tx_packets: N/A ({reason})");
        println!("rx_bytes: N/A ({reason})");
        println!("tx_bytes: N/A ({reason})");
        println!("tcp_retransmits: N/A ({reason})");
    }
    if nb.tcp_counts_complete() {
        println!(
            "tcp_queue_bytes: rx={} tx={} (queued)",
            nb.tcp_queue_rx_bytes, nb.tcp_queue_tx_bytes
        );
        println!("tcp_listen_backlog: {} (pending connections)", nb.tcp_listen_backlog);
    } else {
        println!("tcp_queue_bytes: N/A (TCP table incomplete)");
        println!("tcp_listen_backlog: N/A (TCP table incomplete)");
    }
    println!("tcp_counters_complete: {}", nb.tcp_counters_complete);
    println!("rate_scope: {}", nb.rate_scope.label());
    if nb.udp_counts_complete() {
        println!(
            "udp_kernel_memory: rx_alloc={} tx_alloc={} (bytes)",
            nb.udp_rx_alloc_bytes, nb.udp_tx_alloc_bytes
        );
    } else {
        println!("udp_kernel_memory: N/A (UDP table or socket inventory incomplete)");
    }
    if nb.drops_complete {
        println!("drops: {}", nb.drops);
    } else {
        println!("drops: N/A (UDP drop counters incomplete)");
    }
    println!("drops_complete: {}", nb.drops_complete);
    if nb.net_devices.is_empty() {
        println!("net_devices: none");
    } else {
        let devs: Vec<String> = nb
            .net_devices
            .iter()
            .map(|(n, c)| format!("{}={}", util::terminal_safe(n), c))
            .collect();
        println!("net_devices: {}", devs.join(" "));
    }
    println!("top_talkers (TCP lifetime):");
    if !tcp_lifetime_available {
        println!("  N/A ({})", nb.rate_reason.label());
    } else if nb.top_talkers.is_empty() {
        println!("  none");
    } else {
        for t in &nb.top_talkers {
            println!(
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
    println!();
    println!("Open Sockets:");
    println!("-----------------------------------------------------------------");
    if !snap.network_brief.fd_scan_complete {
        let reason = snap
            .network_brief
            .inventory_error
            .map(|error| error.reason())
            .unwrap_or_else(|| "unknown error".to_string());
        let status = if snap.network_brief.fd_scan_available { "partial" } else { "unavailable" };
        println!("  Socket inventory {status} ({reason})");
    }
    if snap.sockets.is_empty() {
        if snap.network_brief.fd_scan_complete {
            println!("  No open sockets");
        }
    } else {
        for s in &snap.sockets {
            let family = util::terminal_safe(&s.family);
            let sock_type = util::terminal_safe(&s.sock_type);
            let state = util::terminal_safe(&s.state);
            let proto = util::terminal_safe(&s.proto);
            let local = util::terminal_safe(&s.local);
            let remote = util::terminal_safe(&s.remote);
            println!(
                "  [FD {}] Family: {:<10} Type: {:<8} State: {:<12} Proto: {:<5}",
                s.fd, family, sock_type, state, proto
            );
            match s.traffic_source {
                crate::collector::TrafficSource::TcpLifetime => {
                    println!(
                        "          Traffic: RX segments={} bytes={}  TX segments={} bytes={} (lifetime)",
                        s.rx_packets, s.rx_bytes, s.tx_packets, s.tx_bytes
                    );
                    if s.state == "LISTEN" {
                        println!("          Backlog: {} pending connections", s.tcp_listen_backlog);
                    } else {
                        println!(
                            "          Queue: RX={} bytes  TX={} bytes (queued)",
                            s.queued_rx_bytes, s.queued_tx_bytes
                        );
                    }
                }
                crate::collector::TrafficSource::Queue => {
                    if s.state == "LISTEN" {
                        println!("          Backlog: {} pending connections", s.tcp_listen_backlog);
                    } else {
                        println!(
                            "          Traffic: RX queue={} bytes  TX queue={} bytes (queued)",
                            s.queued_rx_bytes, s.queued_tx_bytes
                        );
                    }
                }
                crate::collector::TrafficSource::UdpSocketMemory => println!(
                    "          Traffic: RX alloc={} B  TX alloc={} B (UDP kernel socket memory)",
                    s.udp_rx_alloc_bytes, s.udp_tx_alloc_bytes
                ),
                crate::collector::TrafficSource::Unavailable => {
                    if s.proto != "OTHER" {
                        println!("          Traffic: unavailable");
                    }
                }
            }
            if s.traffic_source == crate::collector::TrafficSource::TcpLifetime && s.rates_valid {
                println!(
                    "          Rates: RX={}/s TX={}/s retransmits={}/s",
                    util::format_compact_size(s.rx_bps, None),
                    util::format_compact_size(s.tx_bps, None),
                    s.retransmits_per_second
                );
            } else {
                println!("          Rates: N/A ({})", s.rate_reason.label());
            }
            println!("          Local:  {}  Remote: {}", local, remote);
        }
    }
    println!("-----------------------------------------------------------------");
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
    println!();
    println!("[io]");
    if !snap.io_stats.available {
        println!("status: unavailable ({})", io_unavailable_reason(snap.io_stats.error.as_ref()));
        return;
    }
    let io = &snap.io_stats;
    println!("rchar: {}", util::format_size_with_unit(io.rchar));
    println!("wchar: {}", util::format_size_with_unit(io.wchar));
    println!("syscr: {}", io.syscr);
    println!("syscw: {}", io.syscw);
    println!("read_bytes: {}", util::format_size_with_unit(io.read_bytes));
    println!("write_bytes: {}", util::format_size_with_unit(io.write_bytes));
    println!("cancelled_write_bytes: {}", util::format_size_with_unit(io.cancelled_write_bytes));
    println!(
        "avg_read_bytes_per_syscall: {}",
        util::format_size_with_unit(io.avg_read_per_syscall)
    );
    println!(
        "avg_write_bytes_per_syscall: {}",
        util::format_size_with_unit(io.avg_write_per_syscall)
    );
    println!("io_intensity: {}", util::format_size_with_unit(io.io_intensity));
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
    let filled = (value * width as u128 / ceiling) as usize;
    format!("[{}{}]", "=".repeat(filled), " ".repeat(width.saturating_sub(filled)))
}

fn print_threads(snap: &Snapshot) {
    let cpu_ceiling = cpu_ceiling_for_threads(&snap.threads);
    println!("TID    NAME             CPU(%)   STATE  KPRIO  NICE  CPU_AFFINITY  CPU_BAR");
    println!("-----  ---------------  -------  -----  -----  ----  ----------------  ----------------------");
    for t in &snap.threads {
        let short_name: String = t.name.chars().take(15).collect();
        let name = util::terminal_safe(&short_name);
        let priority = if t.priority_valid { t.priority.to_string() } else { "N/A".to_string() };
        let nice = if t.nice_valid { t.nice.to_string() } else { "N/A".to_string() };
        let affinity =
            if t.affinity_valid { util::terminal_safe(&t.affinity) } else { "N/A".to_string() };
        println!(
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
    println!("-----------------------------------------------------------------");
    println!("Total threads: {}", snap.thread_count);
    println!("CPU bar scale: 0..{}.{:02}%", cpu_ceiling / 100, cpu_ceiling % 100);
    if snap.threads.iter().any(|thread| thread.cpu_valid && thread.cpu_lifetime_average) {
        println!("CPU values are lifetime averages.");
    }
}

// ── Live helpers ──
pub fn print_det_preamble(snap: &Snapshot) {
    println!("Process ID:      {}", snap.basic.pid);
    println!("Name:            {}", util::terminal_safe(&snap.basic.comm));
    if !snap.basic.cpu_valid {
        println!("CPU Usage:       N/A");
    } else if snap.basic.cpu_lifetime_average {
        println!(
            "CPU Usage (lifetime avg): {}.{:02}%",
            snap.basic.cpu_permyriad / 100,
            snap.basic.cpu_permyriad % 100
        );
    } else {
        println!(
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
