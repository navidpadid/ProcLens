use crate::collector::{capture_snapshot, capture_snapshot_with_sampler, Sampler, Snapshot, View};
use crate::config::{
    color_code, C_BLUE, C_CYAN, C_GREEN, C_MAGENTA, C_RESET, C_YELLOW, MAX_SNAPSHOTS,
    OVERVIEW_PLOT_WIDTH,
};
use crate::render;
use crate::util;
use anyhow::{anyhow, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

const TERMINATION_SIGNALS: [libc::c_int; 4] =
    [libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT, libc::SIGINT];
static TERMINATION_SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn record_termination_signal(signal: libc::c_int) {
    TERMINATION_SIGNAL.store(signal, Ordering::SeqCst);
}

struct SignalGuard {
    previous: Vec<(libc::c_int, libc::sigaction)>,
}

impl SignalGuard {
    fn install() -> Self {
        let mut previous = Vec::new();
        for &signal in &TERMINATION_SIGNALS {
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = record_termination_signal as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                action.sa_flags = 0;
                let mut old_action: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, &action, &mut old_action) == 0 {
                    previous.push((signal, old_action));
                }
            }
        }
        Self { previous }
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        for (signal, action) in self.previous.drain(..) {
            unsafe {
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }
}

fn requested_termination_signal() -> Option<libc::c_int> {
    match TERMINATION_SIGNAL.load(Ordering::SeqCst) {
        0 => None,
        signal => Some(signal),
    }
}

fn reraise_termination_signal(signal: libc::c_int) -> ! {
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
        libc::_exit(128 + signal);
    }
}

fn should_use_interactive(stdin_is_tty: bool, stdout_is_tty: bool) -> bool {
    stdin_is_tty && stdout_is_tty
}

fn resume_follow(ring: &mut RingBuffer, sampler: &mut Sampler, force_capture: &mut bool) {
    if ring.browse_offset > 0 {
        ring.browse_offset = 0;
        *sampler = Sampler::new();
        *force_capture = true;
    }
}

fn reset_view_history(ring: &mut RingBuffer, sampler: &mut Sampler, force_capture: &mut bool) {
    let was_browsing = ring.browse_offset > 0;
    ring.clear();
    if was_browsing {
        *sampler = Sampler::new();
    }
    *force_capture = true;
}

fn fix_raw_output() {
    // crossterm raw mode uses /dev/tty, so repair the same terminal.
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

    let cpu_plot = util::render_optional_sparkline(&cpu_vals);
    let rss_plot = util::render_optional_sparkline(&rss_vals);
    let rx_plot = util::render_optional_sparkline(&rx_vals);
    let tx_plot = util::render_optional_sparkline(&tx_vals);
    let rd_plot = util::render_optional_sparkline(&rd_vals);
    let wr_plot = util::render_optional_sparkline(&wr_vals);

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
            "{}  TCP RX/s |{}|  {}{}",
            color_code(C_CYAN),
            rx_plot,
            rx_label,
            color_code(C_RESET)
        );
        println!();
        println!(
            "{}  TCP TX/s |{}|  {}{}",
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
        "{}rx_bytes: {} (TCP lifetime){}",
        color_code(C_YELLOW),
        snap.network_brief.rx_bytes,
        color_code(C_RESET)
    );
    println!(
        "{}tx_bytes: {} (TCP lifetime){}",
        color_code(C_YELLOW),
        snap.network_brief.tx_bytes,
        color_code(C_RESET)
    );
    println!(
        "{}rate_scope: {}{}",
        color_code(C_YELLOW),
        snap.network_brief.rate_scope.label(),
        color_code(C_RESET)
    );
    println!(
        "{}tcp_retransmits: {}{}",
        color_code(C_YELLOW),
        snap.network_brief.tcp_retransmits,
        color_code(C_RESET)
    );
    println!(
        "{}drops: {} (complete: {}){}",
        color_code(C_YELLOW),
        snap.network_brief.drops,
        snap.network_brief.drops_complete,
        color_code(C_RESET)
    );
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
    println!("{}Total threads: {}{}", color_code(C_YELLOW), snap.thread_count, color_code(C_RESET));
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
            let priority =
                if t.priority_valid { t.priority.to_string() } else { "N/A".to_string() };
            let nice = if t.nice_valid { t.nice.to_string() } else { "N/A".to_string() };
            let affinity =
                if t.affinity_valid { util::terminal_safe(&t.affinity) } else { "N/A".to_string() };
            println!(
                "{}  {:<5}  {:<15}  {:>7}   {}      {:>4}      {:>4}  {}{}",
                color_code(C_MAGENTA),
                t.tid,
                name,
                render::format_cpu_value(t.cpu_valid, t.cpu_permyriad),
                t.state,
                priority,
                nice,
                affinity,
                color_code(C_RESET)
            );
        }
    }
}

type TrendSeries = Vec<Option<u64>>;
type OverviewSeries =
    (TrendSeries, TrendSeries, TrendSeries, TrendSeries, TrendSeries, TrendSeries);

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
        cpu.push(snap.basic.cpu_valid.then_some(snap.basic.cpu_permyriad));
        rss.push(Some(snap.memory_pressure.rss_kb));
        rx_rate.push(snap.network_brief.rates_valid.then_some(snap.network_brief.rx_bps));
        tx_rate.push(snap.network_brief.rates_valid.then_some(snap.network_brief.tx_bps));
        rd_rate.push(snap.io_stats.rates_valid.then_some(snap.io_stats.read_bps));
        wr_rate.push(snap.io_stats.rates_valid.then_some(snap.io_stats.write_bps));
    }

    (cpu, rss, rx_rate, tx_rate, rd_rate, wr_rate)
}

fn prompt_for_pid_stdin() -> Result<Option<String>, String> {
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

fn redraw_pid_prompt(line: &str) {
    print!("\r\x1b[2K>> Enter process ID: {}", util::terminal_safe(line));
    let _ = io::stdout().flush();
}

fn drain_pending_events() {
    while matches!(event::poll(Duration::from_millis(0)), Ok(true)) {
        if event::read().is_err() {
            break;
        }
    }
}

fn prompt_for_pid_events() -> Result<Option<String>, String> {
    redraw_pid_prompt("");
    let mut line = String::new();
    loop {
        if requested_termination_signal().is_some() {
            println!();
            return Ok(None);
        }
        match event::poll(Duration::from_millis(200)) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("failed to read PID: {error}")),
        }
        let event = match event::read() {
            Ok(event) => event,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("failed to read PID: {error}")),
        };
        let Event::Key(key) = event else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        match key.code {
            KeyCode::Enter => break,
            KeyCode::Char('j' | 'm') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
            KeyCode::Esc => {
                println!();
                drain_pending_events();
                return Ok(None);
            }
            KeyCode::Backspace => {
                line.pop();
            }
            KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                println!();
                drain_pending_events();
                return Ok(None);
            }
            KeyCode::Char(ch)
                if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                line.push(ch);
            }
            _ => continue,
        }
        redraw_pid_prompt(&line);
    }
    println!();
    drain_pending_events();
    let pid = line.trim();
    if pid.is_empty() {
        Ok(None)
    } else {
        crate::config::parse_pid(pid).map(Some)
    }
}

fn new_pid_from_prompt(
    current_pid: &str,
    prompt_result: &Result<Option<String>, String>,
) -> Option<String> {
    match prompt_result {
        Ok(Some(new_pid)) if new_pid != current_pid => Some(new_pid.clone()),
        _ => None,
    }
}

fn capture_once(pid: &str, view: View) -> Result<()> {
    let mut ring = RingBuffer::new();
    match capture_snapshot(pid, view) {
        Ok(snap) => {
            ring.push(snap);
            if let Some(current) = ring.get_by_offset(0) {
                print_live_header(current, &ring);
                print_live_snapshot(current, &ring);
            }
            Ok(())
        }
        Err(error) => Err(anyhow!("failed to capture snapshot: {error:#}")),
    }
}

pub fn run_live() -> Result<()> {
    let stdin_is_tty = crossterm::tty::IsTty::is_tty(&io::stdin());
    let stdout_is_tty = crossterm::tty::IsTty::is_tty(&io::stdout());
    let interactive = should_use_interactive(stdin_is_tty, stdout_is_tty);

    let mut pid = match prompt_for_pid_stdin() {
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

    if !interactive {
        return capture_once(&pid, view);
    }

    TERMINATION_SIGNAL.store(0, Ordering::SeqCst);
    let signal_guard = SignalGuard::install();
    let terminal = match TerminalGuard::enable() {
        Ok(guard) => guard,
        Err(_) => return capture_once(&pid, view),
    };

    let mut ring = RingBuffer::new();
    let mut sampler = Sampler::new();
    let mut capture_error: Option<String> = None;
    let mut process_start_time: Option<u64> = None;
    let mut last_capture: Option<Instant> = None;
    let mut force_capture = true;
    let refresh = Duration::from_secs(1);

    let result = (|| -> Result<()> {
        loop {
            if requested_termination_signal().is_some() {
                break;
            }
            if ring.browse_offset == 0
                && (force_capture || last_capture.map_or(true, |last| last.elapsed() >= refresh))
            {
                match capture_snapshot_with_sampler(&pid, view, &mut sampler) {
                    Ok(snap) => {
                        if process_start_time.is_some()
                            && process_start_time != Some(snap.basic.start_time_ticks)
                        {
                            ring.clear();
                        }
                        process_start_time = Some(snap.basic.start_time_ticks);
                        ring.push(snap);
                        capture_error = None;
                    }
                    Err(error) => capture_error = Some(format!("{error:#}")),
                }
                last_capture = Some(Instant::now());
                force_capture = false;
            }

            if let Some(current) = ring.get_by_offset(ring.browse_offset) {
                print_live_header(current, &ring);
                if let Some(error) = &capture_error {
                    println!("capture error: {error}");
                }
                print_live_snapshot(current, &ring);
            } else if let Some(error) = &capture_error {
                print_live_error(&pid, view, error);
            }
            let _ = io::stdout().flush();

            let timeout = if ring.browse_offset == 0 {
                last_capture.map_or(refresh, |last| refresh.saturating_sub(last.elapsed()))
            } else {
                refresh
            }
            .min(Duration::from_millis(250));

            match event::poll(timeout) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
            if requested_termination_signal().is_some() {
                break;
            }

            let event = match event::read() {
                Ok(event) => event,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            let key = match &event {
                Event::Key(KeyEvent { code, .. }) => *code,
                _ => continue,
            };

            match key {
                KeyCode::Char('1') => {
                    view = View::Memory;
                    reset_view_history(&mut ring, &mut sampler, &mut force_capture);
                }
                KeyCode::Char('2') => {
                    view = View::Network;
                    reset_view_history(&mut ring, &mut sampler, &mut force_capture);
                }
                KeyCode::Char('3') => {
                    view = View::Threads;
                    reset_view_history(&mut ring, &mut sampler, &mut force_capture);
                }
                KeyCode::Char('4') => {
                    view = View::Io;
                    reset_view_history(&mut ring, &mut sampler, &mut force_capture);
                }
                KeyCode::Char('5') => {
                    view = View::Overview;
                    reset_view_history(&mut ring, &mut sampler, &mut force_capture);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    if ring.browse_offset + 1 < ring.len() {
                        ring.browse_offset += 1;
                    }
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if ring.browse_offset > 1 {
                        ring.browse_offset -= 1;
                    } else if ring.browse_offset == 1 {
                        resume_follow(&mut ring, &mut sampler, &mut force_capture);
                    }
                }
                KeyCode::Char('f') => {
                    resume_follow(&mut ring, &mut sampler, &mut force_capture);
                    force_capture = true;
                }
                KeyCode::Char('0') => {
                    let prompt_result = prompt_for_pid_events();
                    if requested_termination_signal().is_some() {
                        break;
                    }
                    if let Some(new_pid) = new_pid_from_prompt(&pid, &prompt_result) {
                        let mut new_sampler = Sampler::new();
                        match capture_snapshot_with_sampler(&new_pid, view, &mut new_sampler) {
                            Ok(snap) => {
                                pid = new_pid;
                                sampler = new_sampler;
                                process_start_time = Some(snap.basic.start_time_ticks);
                                ring.clear();
                                ring.push(snap);
                                capture_error = None;
                                last_capture = Some(Instant::now());
                                force_capture = false;
                            }
                            Err(error) => {
                                capture_error = Some(format!("failed to switch PID: {error:#}"));
                                last_capture = Some(Instant::now());
                            }
                        }
                    } else if let Err(error) = prompt_result {
                        capture_error = Some(error);
                        last_capture = Some(Instant::now());
                    }
                }
                KeyCode::Esc | KeyCode::Char('q') => break,
                KeyCode::Char('c') if key_modifiers_ctrl(&event) => break,
                _ => {}
            }
        }
        Ok(())
    })();

    drop(terminal);
    drop(signal_guard);
    if let Some(signal) = requested_termination_signal() {
        reraise_termination_signal(signal);
    }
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
            thread_count: 0,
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
        assert_eq!(series.0, vec![Some(1_000)]);
        assert_eq!(series.1, vec![Some(100)]);

        ring.browse_offset = 1;
        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![Some(1_000), Some(2_000)]);
        assert_eq!(series.1, vec![Some(100), Some(200)]);

        ring.browse_offset = 0;
        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![Some(1_000), Some(2_000), Some(3_000)]);
        assert_eq!(series.1, vec![Some(100), Some(200), Some(300)]);
    }

    #[test]
    fn interactive_mode_requires_stdin_and_stdout_ttys() {
        assert!(!should_use_interactive(false, false));
        assert!(!should_use_interactive(true, false));
        assert!(!should_use_interactive(false, true));
        assert!(should_use_interactive(true, true));
    }

    #[test]
    fn overview_invalid_samples_are_gaps_not_zeroes() {
        let mut first = snapshot(100, 1_000);
        first.network_brief.rates_valid = true;
        first.network_brief.rx_bps = 10;
        first.network_brief.tx_bps = 20;
        first.io_stats.rates_valid = true;
        first.io_stats.read_bps = 30;
        first.io_stats.write_bps = 40;

        let mut invalid = snapshot(200, 0);
        invalid.basic.cpu_valid = false;

        let mut last = snapshot(300, 3_000);
        last.network_brief.rates_valid = true;
        last.network_brief.rx_bps = 50;
        last.network_brief.tx_bps = 60;
        last.io_stats.rates_valid = true;
        last.io_stats.read_bps = 70;
        last.io_stats.write_bps = 80;

        let mut ring = RingBuffer::new();
        ring.push(first);
        ring.push(invalid);
        ring.push(last);

        let series = collect_overview_series(&ring);
        assert_eq!(series.0, vec![Some(1_000), None, Some(3_000)]);
        assert_eq!(series.2, vec![Some(10), None, Some(50)]);
        assert_eq!(series.3, vec![Some(20), None, Some(60)]);
        assert_eq!(series.4, vec![Some(30), None, Some(70)]);
        assert_eq!(series.5, vec![Some(40), None, Some(80)]);

        let plot = util::render_optional_sparkline(&series.0);
        assert_eq!(plot.chars().count(), 3);
        assert_eq!(plot.chars().nth(1), Some('·'));
    }

    #[test]
    fn resume_follow_resets_sampler_after_history_pause() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(100, 1_000));
        ring.browse_offset = 1;
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        assert!(sampler.has_samples());
        let mut force_capture = false;

        resume_follow(&mut ring, &mut sampler, &mut force_capture);
        assert_eq!(ring.browse_offset, 0);
        assert!(force_capture);
        assert!(!sampler.has_samples());
    }

    #[test]
    fn view_change_resets_sampler_after_history_pause() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(100, 1_000));
        ring.browse_offset = 1;
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        let mut force_capture = false;

        reset_view_history(&mut ring, &mut sampler, &mut force_capture);
        assert_eq!(ring.browse_offset, 0);
        assert!(ring.is_empty());
        assert!(force_capture);
        assert!(!sampler.has_samples());
    }

    #[test]
    fn resume_follow_does_not_reset_current_samples() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(100, 1_000));
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        let mut force_capture = false;

        resume_follow(&mut ring, &mut sampler, &mut force_capture);
        assert_eq!(ring.browse_offset, 0);
        assert!(!force_capture);
        assert!(sampler.has_samples());
    }

    #[test]
    fn pid_prompt_only_switches_to_a_different_valid_pid() {
        assert_eq!(
            new_pid_from_prompt("123", &Ok(Some("456".to_string()))),
            Some("456".to_string())
        );
        assert_eq!(new_pid_from_prompt("123", &Ok(Some("123".to_string()))), None);
        assert_eq!(new_pid_from_prompt("123", &Ok(None)), None);
        assert_eq!(new_pid_from_prompt("123", &Err("invalid PID".to_string())), None);
    }
}
