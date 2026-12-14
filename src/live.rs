use crate::collector::{capture_snapshot, capture_snapshot_with_sampler, Sampler, Snapshot, View};
use crate::config::{
    color_code, C_BLUE, C_CYAN, C_GREEN, C_MAGENTA, C_RESET, C_YELLOW, MAX_SNAPSHOTS,
    OVERVIEW_PLOT_WIDTH,
};
use crate::render;
use crate::util;
use anyhow::{anyhow, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::time::{Duration, Instant};

fn fix_raw_output() {
    // crossterm raw mode uses /dev/tty (stdin can be a pipe), so repair the same tty.
    use std::os::unix::io::AsRawFd;

    let tty = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").ok();
    let fd = tty.as_ref().map(|file| file.as_raw_fd()).unwrap_or(libc::STDOUT_FILENO);
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut termios) == 0 {
            termios.c_oflag |= libc::OPOST;
            libc::tcsetattr(fd, libc::TCSANOW, &termios);
        }
    }
}

/// Restores cooked terminal mode on drop, including panic and early-return paths.
struct TerminalGuard;

impl TerminalGuard {
    fn enable() -> io::Result<Self> {
        enable_raw_mode()?;
        fix_raw_output();
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

pub struct RingBuffer {
    pub buf: VecDeque<Snapshot>,
    pub browse_offset: usize,
}

impl Default for RingBuffer {
    fn default() -> Self {
        Self { buf: VecDeque::with_capacity(MAX_SNAPSHOTS), browse_offset: 0 }
    }
}

impl RingBuffer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, snap: Snapshot) {
        if self.buf.len() >= MAX_SNAPSHOTS {
            self.buf.pop_front();
        }
        self.buf.push_back(snap);
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    pub fn get_by_offset(&self, offset: usize) -> Option<&Snapshot> {
        if offset >= self.buf.len() {
            return None;
        }
        let idx = self.buf.len() - 1 - offset;
        self.buf.get(idx)
    }
    pub fn clear(&mut self) {
        self.buf.clear();
        self.browse_offset = 0;
    }
}

pub fn format_current_time() -> String {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let seconds = now.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&seconds, &mut tm).is_null() };
    if !ok {
        return "00/00/00 00:00:00".to_string();
    }
    format!(
        "{:02}/{:02}/{:02} {:02}:{:02}:{:02}",
        (tm.tm_year + 1900) % 100,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn print_live_header(snap: &Snapshot, ring: &RingBuffer) {
    // Only clear screen if stdout is a TTY
    if crossterm::tty::IsTty::is_tty(&io::stdout()) {
        print!("\x1b[H\x1b[2J");
        let _ = io::stdout().flush();
    }
    println!(
        "{}===============================================================",
        color_code(C_GREEN)
    );
    println!("PROC LENS - LIVE VIEW (refresh: 1s)");
    println!("Snapshot start: {}", snap.captured_at);
    println!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    println!("{}PID:{} {}", color_code(C_YELLOW), color_code(C_RESET), snap.pid);
    println!(
        "{}Current section:{} {}",
        color_code(C_YELLOW),
        color_code(C_RESET),
        snap.view.name()
    );
    println!(
        "{}Snapshot index:{} {}/{}",
        color_code(C_YELLOW),
        color_code(C_RESET),
        ring.len() - ring.browse_offset,
        ring.len()
    );
    println!("Sections: [1] Memory  [2] Network  [3] Threads  [4] I/O  [5] Overview");
    println!("History: [Up/k] older  [Down/j] newer  [f] follow live");
    println!("Commands: 1/2/3/4/5 switch view, 0 change PID, Ctrl+C exit");
    if ring.browse_offset > 0 {
        println!("Mode: browsing history (auto-refresh paused)");
    } else {
        println!("Mode: live follow");
    }
    println!("---------------------------------------------------------------");
}

fn print_live_footer(captured_at: &str) {
    println!("---------------------------------------------------------------");
    println!("Snapshot end:   {}", captured_at);
    println!(
        "{}==============================================================={}",
        color_code(C_GREEN),
        color_code(C_RESET)
    );
}

fn print_live_error(pid: &str, view: View, error: &str) {
    if crossterm::tty::IsTty::is_tty(&io::stdout()) {
        print!("\x1b[H\x1b[2J");
        let _ = io::stdout().flush();
    }
    println!(
        "{}===============================================================",
        color_code(C_GREEN)
    );
    println!("PROC LENS - LIVE VIEW (refresh: 1s)");
    println!(
        "==============================================================={}",
        color_code(C_RESET)
    );
    println!("PID: {pid}");
    println!("Current section: {}", view.name());
    println!("capture error: {}", util::terminal_safe(error));
    println!("Commands: 1/2/3/4/5 switch view, 0 change PID, Ctrl+C exit");
}

fn print_live_snapshot(snap: &Snapshot, ring: &RingBuffer) {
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
    render::print_det_preamble(snap);

    match snap.view {
        View::Overview => {
            print_overview(snap, ring);
            print_live_footer(&snap.capture_finished_at);
        }
        View::Memory => {
            render::print_memory_view(snap);
            print_live_footer(&snap.capture_finished_at);
        }
        View::Network => {
            render::print_network_view(snap);
            print_live_footer(&snap.capture_finished_at);
        }
        View::Io => {
            render::print_io_view(snap);
            print_live_footer(&snap.capture_finished_at);
        }
        View::Threads => {
            println!(
                "{}===============================================================",
                color_code(C_MAGENTA)
            );
            println!("THREAD INFORMATION");
            println!(
                "==============================================================={}",
                color_code(C_RESET)
            );
            render::print_threads_view(snap);
            print_live_footer(&snap.capture_finished_at);
        }
    }
}

fn print_overview(snap: &Snapshot, ring: &RingBuffer) {
    // Collect series for sparklines
    let (cpu_vals, rss_vals, rx_vals, tx_vals, rd_vals, wr_vals) = collect_overview_series(ring);

    let cpu_plot = util::render_sparkline(&cpu_vals);
    let rss_plot = util::render_sparkline(&rss_vals);
    let rx_plot = util::render_sparkline(&rx_vals);
    let tx_plot = util::render_sparkline(&tx_vals);
    let rd_plot = util::render_sparkline(&rd_vals);
    let wr_plot = util::render_sparkline(&wr_vals);

    let rss_label = util::format_compact_size(snap.memory_pressure.rss_kb * 1024, None);
    let cpu_label = if snap.basic.cpu_valid {
        format!("{}.{:02}%", snap.basic.cpu_permyriad / 100, snap.basic.cpu_permyriad % 100)
    } else {
        "N/A".to_string()
    };
    let rx_label = if snap.network_brief.rates_valid {
        util::format_compact_size(snap.network_brief.rx_bps, Some("/s"))
    } else {
        "N/A".to_string()
    };
    let tx_label = if snap.network_brief.rates_valid {
        util::format_compact_size(snap.network_brief.tx_bps, Some("/s"))
    } else {
        "N/A".to_string()
    };
    let rd_label = if snap.io_stats.rates_valid {
        util::format_compact_size(snap.io_stats.read_bps, Some("/s"))
    } else {
        "N/A".to_string()
    };
    let wr_label = if snap.io_stats.rates_valid {
        util::format_compact_size(snap.io_stats.write_bps, Some("/s"))
    } else {
        "N/A".to_string()
    };

    println!("{}TRENDS{}", color_code(C_CYAN), color_code(C_RESET));
    if cpu_vals.is_empty() {
        println!("  collecting samples...");
        println!();
    } else {
        println!(
            "{}  CPU%     |{}|  {}{}",
            color_code(C_CYAN),
            cpu_plot,
            cpu_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  RSS      |{}|  {}{}",
            color_code(C_CYAN),
            rss_plot,
            rss_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  RX/s     |{}|  {}{}",
            color_code(C_CYAN),
            rx_plot,
            rx_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  TX/s     |{}|  {}{}",
            color_code(C_CYAN),
            tx_plot,
            tx_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  RD/s     |{}|  {}{}",
            color_code(C_CYAN),
            rd_plot,
            rd_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  WR/s     |{}|  {}{}",
            color_code(C_CYAN),
            wr_plot,
            wr_label,
            color_code(C_RESET)
        );
        println!();
    }

    // Memory snapshot
    println!("{}MEMORY SNAPSHOT{}", color_code(C_BLUE), color_code(C_RESET));
    println!(
        "{}  RSS (Resident):  {} KB{}",
        color_code(C_YELLOW),
        snap.memory_pressure.rss_kb,
        color_code(C_RESET)
    );
    println!(
        "{}  VSZ (Virtual):   {} KB{}",
        color_code(C_YELLOW),
        snap.memory_pressure.vsz_kb,
        color_code(C_RESET)
    );
    println!(
        "{}  Swap Usage:      {} KB{}",
        color_code(C_YELLOW),
        snap.memory_pressure.swap_kb,
        color_code(C_RESET)
    );
    println!("  Page Faults:");
    println!(
        "{}    - Major:       {}{}",
        color_code(C_CYAN),
        snap.memory_pressure.major_faults,
        color_code(C_RESET)
    );
    println!(
        "{}    - Minor:       {}{}",
        color_code(C_CYAN),
        snap.memory_pressure.minor_faults,
        color_code(C_RESET)
    );
    println!();

    // Network snapshot
    println!("{}NETWORK SNAPSHOT{}", color_code(C_GREEN), color_code(C_RESET));
    println!(
        "{}sockets_total: {} (tcp: {}, udp: {}, unix: {}){}",
        color_code(C_YELLOW),
        snap.network_brief.sockets_total,
        snap.network_brief.tcp_count,
        snap.network_brief.udp_count,
        snap.network_brief.unix_count,
        color_code(C_RESET)
    );
    println!(
        "{}rx_bytes: {}{}",
        color_code(C_YELLOW),
        snap.network_brief.rx_bytes,
        color_code(C_RESET)
    );
    println!(
        "{}tx_bytes: {}{}",
        color_code(C_YELLOW),
        snap.network_brief.tx_bytes,
        color_code(C_RESET)
    );
    println!(
        "{}tcp_retransmits: {}{}",
        color_code(C_YELLOW),
        snap.network_brief.tcp_retransmits,
        color_code(C_RESET)
    );
    println!("{}drops: {}{}", color_code(C_YELLOW), snap.network_brief.drops, color_code(C_RESET));
    println!("  Top talkers:");
    if snap.network_brief.top_talkers.is_empty() {
        println!("  none");
    } else {
        println!(
            "{}  RANK  FD   PROTO   FAMILY      RX_BYTES   TX_BYTES   TOTAL_BYTES{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        println!(
            "{}  ----  ---  ------  ----------  ---------  ---------  -----------{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        for t in &snap.network_brief.top_talkers {
            println!(
                "{}  #{:<3}  {:<3}  {:<6}  {:<10}  {:<9}  {:<9}  {:<9}{}",
                color_code(C_MAGENTA),
                t.rank,
                t.fd,
                util::terminal_safe(&t.proto),
                util::terminal_safe(&t.family),
                t.rx_bytes,
                t.tx_bytes,
                t.total_bytes,
                color_code(C_RESET)
            );
        }
    }
    println!();

    // IO snapshot
    println!("{}I/O SNAPSHOT{}", color_code(C_GREEN), color_code(C_RESET));
    if !snap.io_stats.available {
        println!(
            "{}status: unavailable ({}){}",
            color_code(C_CYAN),
            render::io_unavailable_reason(snap.io_stats.error.as_ref()),
            color_code(C_RESET)
        );
    } else {
        println!(
            "{}read_bytes: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.read_bytes),
            color_code(C_RESET)
        );
        println!(
            "{}write_bytes: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.write_bytes),
            color_code(C_RESET)
        );
        println!("{}syscr: {}{}", color_code(C_YELLOW), snap.io_stats.syscr, color_code(C_RESET));
        println!("{}syscw: {}{}", color_code(C_YELLOW), snap.io_stats.syscw, color_code(C_RESET));
        println!(
            "{}io_intensity: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.io_intensity),
            color_code(C_RESET)
        );
    }
    println!();

    // Thread hotspots
    println!("{}THREAD HOTSPOTS{}", color_code(C_MAGENTA), color_code(C_RESET));
    println!(
        "{}Total threads: {}{}",
        color_code(C_YELLOW),
        snap.threads.len(),
        color_code(C_RESET)
    );
    if snap.threads.is_empty() {
        println!("  Top threads by CPU: unavailable");
    } else {
        // Top 3 by cpu
        let mut sorted = snap.threads.clone();
        sorted.sort_by_key(|t| std::cmp::Reverse(t.cpu_permyriad));
        println!("  Top threads by CPU:");
        println!(
            "{}  TID    NAME             CPU(%)   STATE  PRIORITY  NICE  CPU_AFFINITY{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        println!(
            "{}  -----  ---------------  -------  -----  --------  ----  ----------------{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        for t in sorted.iter().take(3) {
            let short_name: String = t.name.chars().take(15).collect();
            let name = util::terminal_safe(&short_name);
            let affinity = util::terminal_safe(&t.affinity);
            println!(
                "{}  {:<5}  {:<15}  {:>7}   {}      {:>4}      {:>4}  {}{}",
                color_code(C_MAGENTA),
                t.tid,
                name,
                render::format_cpu_value(t.cpu_valid, t.cpu_permyriad),
                t.state,
                t.priority,
                t.nice,
                affinity,
                color_code(C_RESET)
            );
        }
    }
}

type OverviewSeries = (Vec<u64>, Vec<u64>, Vec<u64>, Vec<u64>, Vec<u64>, Vec<u64>);

fn collect_overview_series(ring: &RingBuffer) -> OverviewSeries {
    let mut cpu = Vec::new();
    let mut rss = Vec::new();
    let mut rx_rate = Vec::new();
    let mut tx_rate = Vec::new();
    let mut rd_rate = Vec::new();
    let mut wr_rate = Vec::new();

    let end = ring.len().saturating_sub(ring.browse_offset);
    let snaps: Vec<&Snapshot> = ring.buf.iter().take(end).collect();
    let start =
        if snaps.len() > OVERVIEW_PLOT_WIDTH { snaps.len() - OVERVIEW_PLOT_WIDTH } else { 0 };

    for snap in &snaps[start..] {
        cpu.push(if snap.basic.cpu_valid { snap.basic.cpu_permyriad } else { 0 });
        rss.push(snap.memory_pressure.rss_kb);
        rx_rate.push(if snap.network_brief.rates_valid { snap.network_brief.rx_bps } else { 0 });
        tx_rate.push(if snap.network_brief.rates_valid { snap.network_brief.tx_bps } else { 0 });
        rd_rate.push(if snap.io_stats.rates_valid { snap.io_stats.read_bps } else { 0 });
        wr_rate.push(if snap.io_stats.rates_valid { snap.io_stats.write_bps } else { 0 });
    }

    (cpu, rss, rx_rate, tx_rate, rd_rate, wr_rate)
}

fn prompt_for_pid() -> Result<Option<String>, String> {
    print!(">> Enter process ID: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(error) => return Err(format!("failed to read PID: {error}")),
    }
    let pid = line.trim();
    if !crossterm::tty::IsTty::is_tty(&io::stdin()) {
        println!();
    }
    if pid.is_empty() {
        Ok(None)
    } else {
        crate::config::parse_pid(pid).map(Some)
    }
}

pub fn run_live() -> Result<()> {
    let stdin_is_tty = crossterm::tty::IsTty::is_tty(&io::stdin());
    let mut pid = match prompt_for_pid() {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            if !stdin_is_tty {
                return Err(anyhow!("no PID provided"));
            }
            eprintln!("invalid input");
            return Ok(());
        }
        Err(error) => return Err(anyhow!(error)),
    };
    let mut view = View::Overview;
    let mut ring = RingBuffer::new();

    let _terminal = match TerminalGuard::enable() {
        Ok(guard) => guard,
        Err(_) => {
            // Not a TTY — run in non-interactive mode: capture one snapshot and display
            match capture_snapshot(&pid, view) {
                Ok(snap) => {
                    ring.push(snap);
                    if let Some(current) = ring.get_by_offset(0) {
                        print_live_header(current, &ring);
                        print_live_snapshot(current, &ring);
                    }
                }
                Err(e) => return Err(anyhow!("failed to capture snapshot: {e:#}")),
            }
            return Ok(());
        }
    };

    let result = (|| -> Result<()> {
        let mut sampler = Sampler::new();
        let mut capture_error: Option<String> = None;
        let mut last_capture: Option<Instant> = None;
        let mut force_capture = true;
        let refresh = Duration::from_secs(1);

        loop {
            if ring.browse_offset == 0
                && (force_capture || last_capture.map_or(true, |last| last.elapsed() >= refresh))
            {
                match capture_snapshot_with_sampler(&pid, view, &mut sampler) {
                    Ok(snap) => {
                        ring.push(snap);
                        capture_error = None;
                    }
                    Err(e) => capture_error = Some(format!("{e:#}")),
                }
                last_capture = Some(Instant::now());
                force_capture = false;
            }

            if let Some(current) = ring.get_by_offset(ring.browse_offset) {
                print_live_header(current, &ring);
                if let Some(err) = &capture_error {
                    println!("capture error: {err}");
                }
                print_live_snapshot(current, &ring);
            } else if let Some(err) = &capture_error {
                print_live_error(&pid, view, err);
            }
            let _ = io::stdout().flush();

            let timeout = if ring.browse_offset == 0 {
                last_capture.map_or(refresh, |last| refresh.saturating_sub(last.elapsed()))
            } else {
                refresh
            };
            if !event::poll(timeout)? {
                continue;
            }

            let ev = event::read()?;
            let key = match &ev {
                Event::Key(KeyEvent { code, .. }) => *code,
                _ => continue,
            };

            match key {
                KeyCode::Char('1') => {
                    view = View::Memory;
                    ring.clear();
                    force_capture = true;
                }
                KeyCode::Char('2') => {
                    view = View::Network;
                    ring.clear();
                    force_capture = true;
                }
                KeyCode::Char('3') => {
                    view = View::Threads;
                    ring.clear();
                    force_capture = true;
                }
                KeyCode::Char('4') => {
                    view = View::Io;
                    ring.clear();
                    force_capture = true;
                }
                KeyCode::Char('5') => {
                    view = View::Overview;
                    ring.clear();
                    force_capture = true;
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    if ring.browse_offset + 1 < ring.len() {
                        ring.browse_offset += 1;
                    }
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if ring.browse_offset > 0 {
                        ring.browse_offset -= 1;
                    }
                }
                KeyCode::Char('f') => {
                    ring.browse_offset = 0;
                    force_capture = true;
                }
                KeyCode::Char('0') => {
                    disable_raw_mode()?;
                    match prompt_for_pid() {
                        Ok(Some(new_pid)) => {
                            pid = new_pid;
                            sampler = Sampler::new();
                        }
                        Ok(None) => eprintln!("invalid input"),
                        Err(error) => eprintln!("error: {}", util::terminal_safe(&error)),
                    }
                    enable_raw_mode()?;
                    fix_raw_output();
                    ring.clear();
                    last_capture = None;
                    force_capture = true;
                }
                KeyCode::Esc | KeyCode::Char('q') => break,
                KeyCode::Char('c') if key_modifiers_ctrl(&ev) => break,
                _ => {}
            }
        }
        Ok(())
    })();

    result
}

fn key_modifiers_ctrl(ev: &Event) -> bool {
    matches!(ev, Event::Key(KeyEvent { modifiers, .. }) if modifiers.contains(KeyModifiers::CONTROL))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(rss_kb: u64, cpu_permyriad: u64) -> Snapshot {
        Snapshot {
            pid: "1".to_string(),
            view: View::Overview,
            captured_at: String::new(),
            capture_finished_at: String::new(),
            basic: crate::collector::BasicInfo {
                cpu_permyriad,
                cpu_valid: true,
                ..Default::default()
            },
            memory_pressure: crate::collector::MemoryPressure { rss_kb, ..Default::default() },
            memory_layout: Default::default(),
            network_brief: Default::default(),
            sockets: Vec::new(),
            io_stats: Default::default(),
            threads: Vec::new(),
        }
    }

    #[test]
    fn overview_history_stops_at_selected_snapshot() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(100, 1_000));
        ring.push(snapshot(200, 2_000));
        ring.push(snapshot(300, 3_000));

        ring.browse_offset = 2;
        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![1_000]);
        assert_eq!(series.1, vec![100]);

        ring.browse_offset = 1;
        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![1_000, 2_000]);
        assert_eq!(series.1, vec![100, 200]);

        ring.browse_offset = 0;
        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![1_000, 2_000, 3_000]);
        assert_eq!(series.1, vec![100, 200, 300]);
    }
}
