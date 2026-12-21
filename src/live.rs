use crate::chooser::{self, ChooserOutcome};
#[cfg(test)]
use crate::collector::ThreadInfo;
use crate::collector::{
    capture_snapshot, capture_snapshot_with_sampler_mode, CaptureMode, Sampler, Snapshot, View,
};
use crate::config::MAX_SNAPSHOTS;
#[cfg(test)]
use crate::config::{
    color_code, C_BLUE, C_CYAN, C_GREEN, C_MAGENTA, C_RESET, C_YELLOW, OVERVIEW_PLOT_WIDTH,
};
use crate::dashboard;
use crate::process_picker::{self, PickerOutcome, ProcessIdentity};
use crate::render;
use crate::tui::{self, TerminalGuard};
use crate::ui::{self, Line, Style, Tone};
use crate::util;
use crate::xray::{self, XrayState, XrayView};
use anyhow::{anyhow, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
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

pub(crate) fn requested_termination_signal() -> Option<libc::c_int> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveKeyAction {
    Ignore,
    Cancel,
    Command(KeyCode),
}

fn classify_live_key(key: KeyEvent) -> LiveKeyAction {
    if key.kind == KeyEventKind::Release {
        return LiveKeyAction::Ignore;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if alt {
        return LiveKeyAction::Ignore;
    }
    if ctrl {
        return if matches!(key.code, KeyCode::Char('c' | 'C')) {
            LiveKeyAction::Cancel
        } else {
            LiveKeyAction::Ignore
        };
    }
    LiveKeyAction::Command(key.code)
}

fn handoff_matches(expected_start: Option<u64>, actual_start: u64) -> bool {
    expected_start.map_or(true, |expected| expected == actual_start)
}

#[cfg(test)]
fn resume_follow(ring: &mut RingBuffer, sampler: &mut Sampler, force_capture: &mut bool) {
    if ring.browse_offset > 0 {
        ring.browse_offset = 0;
        *sampler = Sampler::new();
        *force_capture = true;
    }
}

#[cfg(test)]
fn reset_sampling_after_picker(sampler: &mut Sampler, force_capture: &mut bool) {
    *sampler = Sampler::new();
    *force_capture = true;
}

fn invalidate_capture(
    generation: &mut u64,
    awaiting_generation: &mut Option<u64>,
    force_capture: &mut bool,
    sampler_needs_reset: &mut bool,
) {
    *generation = generation.wrapping_add(1);
    *awaiting_generation = None;
    *force_capture = true;
    *sampler_needs_reset = true;
}

fn resume_follow_async(
    ring: &mut RingBuffer,
    generation: &mut u64,
    awaiting_generation: &mut Option<u64>,
    force_capture: &mut bool,
    sampler_needs_reset: &mut bool,
) {
    if ring.browse_offset > 0 {
        ring.browse_offset = 0;
        invalidate_capture(generation, awaiting_generation, force_capture, sampler_needs_reset);
    }
}

fn show_classic_view(
    view: &mut View,
    new_view: View,
    xray_state: &mut XrayState,
    content_scroll: &mut usize,
) {
    *view = new_view;
    xray_state.active = false;
    xray_state.help_open = false;
    xray_state.command_open = false;
    xray_state.message = None;
    *content_scroll = 0;
}

fn enter_xray(
    view: XrayView,
    xray_state: &mut XrayState,
    ring: &mut RingBuffer,
    force_capture: &mut bool,
) {
    let was_active = xray_state.active;
    let selected_extended =
        ring.get_by_offset(ring.browse_offset).is_some_and(|snapshot| snapshot.extended);
    xray_state.enter(view);
    if ring.browse_offset > 0 && !selected_extended {
        xray_state.message = Some(
            "This historical sample predates X-Ray extended capture; extended panels show N/A. Press f to follow live."
                .to_string(),
        );
    }
    if !was_active || !selected_extended {
        *force_capture = true;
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
    let seconds = now.as_secs() as std::ffi::c_long;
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

fn view_tab_index(view: View) -> usize {
    match view {
        View::Memory => 0,
        View::Network => 1,
        View::Threads => 2,
        View::Io => 3,
        View::Overview => 4,
    }
}

fn cycle_classic_view(view: View, forward: bool) -> View {
    const ORDER: [View; 5] = [View::Memory, View::Network, View::Threads, View::Io, View::Overview];
    let index = view_tab_index(view);
    let next =
        if forward { (index + 1) % ORDER.len() } else { (index + ORDER.len() - 1) % ORDER.len() };
    ORDER[next]
}

fn live_key_hints(items: &[(&str, &str)], width: usize) -> Line {
    ui::key_hints(items, width)
}

#[cfg(test)]
fn print_live_header(snap: &Snapshot, ring: &RingBuffer) {
    print_live_header_status(snap, ring, false, snap.view);
}

fn print_live_header_status(snap: &Snapshot, ring: &RingBuffer, stale: bool, view: View) {
    let (height, width) = tui::terminal_size().unwrap_or((24, 80));
    let compact = height <= 14;
    let label = Style::new().tone(Tone::Muted);
    let value = Style::new().tone(Tone::Accent).bold();
    let (section_name, section_tone) = dashboard::section_title(view);
    let browsing = ring.browse_offset > 0;
    let time_mode = if browsing { "HISTORY" } else { "LIVE" };
    let data_mode = if stale { "STALE" } else { "CURRENT" };
    let time_style = if browsing {
        Style::new().tone(Tone::Warning).bold()
    } else {
        Style::new().tone(Tone::Success).bold()
    };
    let data_style = if stale {
        Style::new().tone(Tone::Danger).bold()
    } else {
        Style::new().tone(Tone::Success).bold()
    };
    let mode_style = if stale { data_style } else { time_style };
    let mode_short = if browsing && stale {
        "HISTORY · STALE"
    } else if browsing {
        "HISTORY"
    } else if stale {
        "STALE"
    } else {
        "LIVE"
    };
    let process_name = if snap.basic.comm.is_empty() {
        "N/A".to_string()
    } else {
        util::terminal_safe(&snap.basic.comm)
    };

    let metadata = if width < 70 {
        Line::new()
            .styled(section_name, Style::new().tone(section_tone).bold())
            .styled(" · ", label)
            .styled(mode_short, mode_style)
            .styled(format!(" · PID {}", snap.pid), value)
    } else if width < 110 {
        Line::new()
            .styled("PID: ", label)
            .styled(snap.pid.to_string(), value)
            .styled(" · Name: ", label)
            .styled(process_name, Style::new().tone(Tone::Rosewater))
            .styled(" · Current section: ", label)
            .styled(section_name, Style::new().tone(section_tone).bold())
            .styled(" · Snapshot index: ", label)
            .styled(format!("{}/{}", ring.len() - ring.browse_offset, ring.len()), value)
    } else {
        Line::new()
            .styled("PID: ", label)
            .styled(snap.pid.to_string(), value)
            .styled("   Name: ", label)
            .styled(process_name, Style::new().tone(Tone::Rosewater))
            .styled("   Current section: ", label)
            .styled(section_name, Style::new().tone(section_tone).bold())
            .styled("   Snapshot index: ", label)
            .styled(format!("{}/{}", ring.len() - ring.browse_offset, ring.len()), value)
            .styled("   Time: ", label)
            .styled(time_mode, time_style)
            .styled("   Data: ", label)
            .styled(data_mode, data_style)
    };

    let tab_labels: &[(&str, &str)] = if compact || width < 70 {
        &[("1", "Mem"), ("2", "Net"), ("3", "Threads"), ("4", "I/O"), ("5", "Overview")]
    } else {
        &[("1", "Memory"), ("2", "Network"), ("3", "Threads"), ("4", "I/O"), ("5", "Overview")]
    };
    let tabs_line = ui::tabs("Sections: ", tab_labels, view_tab_index(view), width);
    let xray_tabs_line = ui::tabs("Advanced: ", &[("x", "X-Ray")], usize::MAX, width);
    let mode =
        if browsing { "Time: browsing history (auto-refresh paused)" } else { "Time: live follow" };
    let data = if stale {
        "Data: STALE (last capture failed; showing retained data)"
    } else {
        "Data: current"
    };
    let title = "PROC PRISM - LIVE VIEW (refresh: 1s)";
    let content = if compact {
        let compact_hints = live_key_hints(
            &[("0", "PID"), ("q", "quit")],
            width.saturating_sub(tabs_line.width() + 1),
        );
        vec![
            metadata.styled("   ", label).styled(mode_short, mode_style).truncate(width),
            ui::split(tabs_line, compact_hints, width),
            xray_tabs_line,
        ]
    } else {
        let mut hints_items = if width < 100 {
            vec![
                ("q", "quit"),
                ("0", "PID"),
                ("Up/k", "older"),
                ("f", "follow"),
                ("PgUp/PgDn", "scroll"),
            ]
        } else {
            vec![
                ("q", "quit"),
                ("0", "change PID"),
                ("Up/k", "older"),
                ("Down/j", "newer"),
                ("f", "follow live"),
                ("PgUp/PgDn", "scroll"),
            ]
        };
        if matches!(view, View::Threads | View::Network) {
            hints_items.push(("s", "sort"));
            hints_items.push(("n/N", "page"));
            hints_items.push(("/", "filter"));
            hints_items.push((":", "command"));
        }
        hints_items.push(("d", "details"));
        hints_items.push(("p", "baseline"));
        let hints = live_key_hints(&hints_items, width);
        vec![
            metadata,
            tabs_line,
            xray_tabs_line,
            hints,
            Line::new()
                .styled("Snapshot start: ", label)
                .styled(snap.captured_at.clone(), Style::new().tone(Tone::Subtext))
                .styled("   ", label)
                .styled(mode, time_style)
                .styled("   ", label)
                .styled(data, data_style)
                .truncate(width),
        ]
    };
    for line in ui::panel_with_right(title, view.name(), &content, width) {
        emitln!("{}", line.render());
    }
}

#[cfg(test)]
fn print_live_footer(captured_at: &str) {
    emitln!(
        "{}",
        Line::new()
            .styled("● ", Style::new().tone(Tone::Success))
            .styled(format!("Snapshot end:   {captured_at}"), Style::new().tone(Tone::Muted))
            .render()
    );
}

fn capture_error_line(error: &str) -> String {
    format!("capture error: {}", util::terminal_safe(error))
}

fn print_live_error(pid: &str, view: View, error: &str) {
    let (_, width) = tui::terminal_size().unwrap_or((24, 80));
    emitln!(
        "{}",
        ui::top_bar_with_status(
            "PROC PRISM - LIVE VIEW (refresh: 1s)",
            "● ERROR",
            Tone::Danger,
            width,
        )
        .render()
    );
    emitln!(
        "{}",
        Line::new()
            .styled("PID: ", Style::new().tone(Tone::Muted))
            .styled(pid, Style::new().tone(Tone::Accent).bold())
            .styled("   Current section: ", Style::new().tone(Tone::Muted))
            .styled(view.name(), Style::new().tone(Tone::Accent).bold())
            .truncate(width)
            .render()
    );
    for line in ui::panel(
        "CAPTURE ERROR",
        &[Line::new().styled(capture_error_line(error), Style::new().tone(Tone::Danger).bold())],
        width,
    ) {
        emitln!("{}", line.render());
    }
    emitln!(
        "{}",
        live_key_hints(
            &[("1/2/3/4/5", "switch view"), ("0", "change PID"), ("Ctrl+C", "exit"),],
            width,
        )
        .render()
    );
}

fn details_visible(height: usize, detail_override: Option<bool>) -> bool {
    detail_override.unwrap_or(height > 20)
}

struct SnapshotView<'a> {
    snapshot: &'a Snapshot,
    view: View,
}

fn render_live_frame(
    current: SnapshotView<'_>,
    ring: &RingBuffer,
    xray_state: &XrayState,
    capture_error: Option<&str>,
    scroll: &mut usize,
    page_lines: &mut usize,
    detail_override: Option<bool>,
) {
    let SnapshotView { snapshot: snap, view } = current;
    let header = crate::frame::capture(|| {
        print_live_header_status(snap, ring, capture_error.is_some(), view)
    });
    let (height, width) = tui::terminal_size().unwrap_or((24, 80));
    let show_details = details_visible(height, detail_override);
    let history_end = ring.len().saturating_sub(ring.browse_offset);
    let history: Vec<&Snapshot> = ring.buf.iter().take(history_end).collect();
    let mut body = String::new();
    if let Some(error) = capture_error {
        body.push_str(&dashboard::render_error_banner(&util::terminal_safe(error), width));
        body.push('\n');
    }
    if xray_state.help_open {
        for line in xray::help_view(width) {
            body.push_str(&line.render());
            body.push('\n');
        }
    } else {
        if let Some(baseline) = &xray_state.baseline {
            for line in xray::baseline_banner(snap, baseline, width) {
                body.push_str(&line.render());
                body.push('\n');
            }
        }
        body.push_str(&dashboard::render_live_for_view(
            snap,
            view,
            &history,
            width,
            capture_error.is_some(),
            &xray_state.tables,
            show_details,
        ));
        if xray_state.command_open {
            body.push('\n');
            for line in xray::command_panel(xray_state, width) {
                body.push_str(&line.render());
                body.push('\n');
            }
        } else if let Some(message) = &xray_state.message {
            body.push('\n');
            for line in ui::notice("Notice", &util::terminal_safe(message), width, Tone::Info) {
                body.push_str(&line.render());
                body.push('\n');
            }
        }
    }
    tui::draw_fixed_frame(&header, &body, scroll, page_lines);
}

fn render_xray_frame(
    snap: &Snapshot,
    ring: &RingBuffer,
    xray_state: &XrayState,
    capture_error: Option<&str>,
    scroll: &mut usize,
    page_lines: &mut usize,
) {
    let width = tui::terminal_size().map(|(_, width)| width).unwrap_or(80);
    let history_end = ring.len().saturating_sub(ring.browse_offset);
    let history: Vec<&Snapshot> = ring.buf.iter().take(history_end).collect();
    let (header, body) = xray::render_parts(
        snap,
        &history,
        xray_state,
        width,
        ring.browse_offset,
        ring.len(),
        capture_error,
    );
    tui::draw_fixed_frame(&header, &body, scroll, page_lines);
}

fn render_live_error(
    pid: &str,
    view: View,
    error: &str,
    scroll: &mut usize,
    page_lines: &mut usize,
) {
    let content = crate::frame::capture(|| print_live_error(pid, view, error));
    let width = tui::terminal_size().map(|(_, width)| width).unwrap_or(80);
    let content = ui::polish_legacy_content(&content, width);
    tui::draw_frame(&content, scroll, page_lines);
}

fn print_live_waiting(pid: &str, view: View) {
    let (_, width) = tui::terminal_size().unwrap_or((24, 80));
    emitln!(
        "{}",
        ui::top_bar_with_status(
            "PROC PRISM - LIVE VIEW (refresh: 1s)",
            "● CONNECTING",
            Tone::Warning,
            width,
        )
        .render()
    );
    emitln!(
        "{}",
        Line::new()
            .styled("PID: ", Style::new().tone(Tone::Muted))
            .styled(pid, Style::new().tone(Tone::Accent).bold())
            .styled("   Current section: ", Style::new().tone(Tone::Muted))
            .styled(view.name(), Style::new().tone(Tone::Accent).bold())
            .truncate(width)
            .render()
    );
    for line in ui::panel(
        "CAPTURE",
        &[Line::new().styled(
            "Waiting for the first snapshot; input remains responsive.",
            Style::new().tone(Tone::Muted),
        )],
        width,
    ) {
        emitln!("{}", line.render());
    }
    emitln!(
        "{}",
        live_key_hints(
            &[("1/2/3/4/5", "switch view"), ("0", "change PID"), ("Ctrl+C", "exit")],
            width,
        )
        .render()
    );
}

fn render_live_waiting(pid: &str, view: View, scroll: &mut usize, page_lines: &mut usize) {
    let content = crate::frame::capture(|| print_live_waiting(pid, view));
    let width = tui::terminal_size().map(|(_, width)| width).unwrap_or(80);
    let content = ui::polish_legacy_content(&content, width);
    tui::draw_frame(&content, scroll, page_lines);
}

#[cfg(test)]
fn print_live_snapshot(snap: &Snapshot, ring: &RingBuffer) {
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
            emitln!(
                "{}===============================================================",
                color_code(C_MAGENTA)
            );
            emitln!("THREAD INFORMATION");
            emitln!(
                "==============================================================={}",
                color_code(C_RESET)
            );
            render::print_threads_view(snap);
            print_live_footer(&snap.capture_finished_at);
        }
    }
}

#[cfg(test)]
fn sort_hotspots(threads: &mut [ThreadInfo]) {
    threads.sort_by(|left, right| match (left.cpu_valid, right.cpu_valid) {
        (true, true) => {
            right.cpu_permyriad.cmp(&left.cpu_permyriad).then_with(|| left.tid.cmp(&right.tid))
        }
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => left.tid.cmp(&right.tid),
    });
}

#[cfg(test)]
struct OverviewScales {
    cpu: u64,
    rss_kb: u64,
    rx_bps: u64,
    tx_bps: u64,
    read_bps: u64,
    write_bps: u64,
}

#[cfg(test)]
fn optional_kb(value: Option<u64>) -> Option<String> {
    value.map(|value| format!("{value} KB"))
}

#[cfg(test)]
fn collect_overview_scales(ring: &RingBuffer) -> OverviewScales {
    let end = ring.len().saturating_sub(ring.browse_offset);
    let mut cpu_max = 0u64;
    let mut rss_max = 0u64;
    let mut rx_max = 0u64;
    let mut tx_max = 0u64;
    let mut read_max = 0u64;
    let mut write_max = 0u64;
    for snap in ring.buf.iter().take(end) {
        if snap.basic.cpu_valid {
            cpu_max = cpu_max.max(snap.basic.cpu_permyriad);
        }
        if let Some(rss_kb) = snap.memory_pressure.rss_kb {
            rss_max = rss_max.max(rss_kb);
        }
        if snap.network_brief.rates_valid {
            rx_max = rx_max.max(snap.network_brief.rx_bps);
            tx_max = tx_max.max(snap.network_brief.tx_bps);
        }
        if snap.io_stats.rates_valid {
            read_max = read_max.max(snap.io_stats.read_bps);
            write_max = write_max.max(snap.io_stats.write_bps);
        }
    }
    OverviewScales {
        cpu: util::cpu_scale_ceiling(cpu_max),
        rss_kb: util::byte_scale_ceiling(rss_max),
        rx_bps: util::byte_scale_ceiling(rx_max),
        tx_bps: util::byte_scale_ceiling(tx_max),
        read_bps: util::byte_scale_ceiling(read_max),
        write_bps: util::byte_scale_ceiling(write_max),
    }
}

#[cfg(test)]
fn percent_label(permyriad: u64) -> String {
    format!("{}.{:02}%", permyriad / 100, permyriad % 100)
}

#[cfg(test)]
fn print_overview(snap: &Snapshot, ring: &RingBuffer) {
    let (cpu_vals, rss_vals, rx_vals, tx_vals, rd_vals, wr_vals) = collect_overview_series(ring);
    let scales = collect_overview_scales(ring);

    let cpu_plot = util::render_optional_sparkline_scaled(&cpu_vals, scales.cpu);
    let rss_plot = util::render_optional_sparkline_scaled(&rss_vals, scales.rss_kb);
    let rx_plot = util::render_optional_sparkline_scaled(&rx_vals, scales.rx_bps);
    let tx_plot = util::render_optional_sparkline_scaled(&tx_vals, scales.tx_bps);
    let rd_plot = util::render_optional_sparkline_scaled(&rd_vals, scales.read_bps);
    let wr_plot = util::render_optional_sparkline_scaled(&wr_vals, scales.write_bps);

    let rss_label = optional_kb(snap.memory_pressure.rss_kb).unwrap_or_else(|| "N/A".to_string());
    let cpu_label = if !snap.basic.cpu_valid {
        "N/A".to_string()
    } else if snap.basic.cpu_lifetime_average {
        format!("{} (lifetime avg)", percent_label(snap.basic.cpu_permyriad))
    } else {
        percent_label(snap.basic.cpu_permyriad)
    };
    let network_reason = snap.network_brief.rate_reason.label();
    let rx_label = if snap.network_brief.rates_valid {
        util::format_compact_size(snap.network_brief.rx_bps, Some("/s"))
    } else {
        format!("N/A ({network_reason})")
    };
    let tx_label = if snap.network_brief.rates_valid {
        util::format_compact_size(snap.network_brief.tx_bps, Some("/s"))
    } else {
        format!("N/A ({network_reason})")
    };
    let io_reason = if !snap.io_stats.available {
        render::io_unavailable_reason(snap.io_stats.error.as_ref())
    } else {
        "needs two live samples or valid counters".to_string()
    };
    let rd_label = if snap.io_stats.rates_valid {
        util::format_compact_size(snap.io_stats.read_bps, Some("/s"))
    } else {
        format!("N/A ({io_reason})")
    };
    let wr_label = if snap.io_stats.rates_valid {
        util::format_compact_size(snap.io_stats.write_bps, Some("/s"))
    } else {
        format!("N/A ({io_reason})")
    };
    let rss_scale = util::format_compact_size(scales.rss_kb.saturating_mul(1024), None);
    let rx_scale = util::format_compact_size(scales.rx_bps, Some("/s"));
    let tx_scale = util::format_compact_size(scales.tx_bps, Some("/s"));
    let rd_scale = util::format_compact_size(scales.read_bps, Some("/s"));
    let wr_scale = util::format_compact_size(scales.write_bps, Some("/s"));

    emitln!("{}TRENDS{}", color_code(C_CYAN), color_code(C_RESET));
    if cpu_vals.is_empty() {
        emitln!("  collecting samples...");
        emitln!();
    } else {
        emitln!(
            "{}  CPU%     |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            cpu_plot,
            cpu_label,
            percent_label(scales.cpu),
            color_code(C_RESET)
        );
        emitln!();
        emitln!(
            "{}  RSS      |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            rss_plot,
            rss_label,
            rss_scale,
            color_code(C_RESET)
        );
        emitln!();
        emitln!(
            "{}  TCP RX/s |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            rx_plot,
            rx_label,
            rx_scale,
            color_code(C_RESET)
        );
        emitln!();
        emitln!(
            "{}  TCP TX/s |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            tx_plot,
            tx_label,
            tx_scale,
            color_code(C_RESET)
        );
        emitln!();
        emitln!(
            "{}  RD/s     |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            rd_plot,
            rd_label,
            rd_scale,
            color_code(C_RESET)
        );
        emitln!();
        emitln!(
            "{}  WR/s     |{}|  {} (scale 0..{}){}",
            color_code(C_CYAN),
            wr_plot,
            wr_label,
            wr_scale,
            color_code(C_RESET)
        );
        emitln!();
    }

    // Memory snapshot
    emitln!("{}MEMORY SNAPSHOT{}", color_code(C_BLUE), color_code(C_RESET));
    emitln!(
        "{}  RSS (Resident):  {} KB{}",
        color_code(C_YELLOW),
        optional_kb(snap.memory_pressure.rss_kb).unwrap_or_else(|| "N/A".to_string()),
        color_code(C_RESET)
    );
    emitln!(
        "{}  VSZ (Virtual):   {}{}",
        color_code(C_YELLOW),
        optional_kb(snap.memory_pressure.vsz_kb).unwrap_or_else(|| "N/A".to_string()),
        color_code(C_RESET)
    );
    emitln!(
        "{}  Swap Usage:      {}{}",
        color_code(C_YELLOW),
        optional_kb(snap.memory_pressure.swap_kb).unwrap_or_else(|| "N/A".to_string()),
        color_code(C_RESET)
    );
    emitln!("  Page Faults:");
    emitln!(
        "{}    - Major:       {}{}",
        color_code(C_CYAN),
        snap.memory_pressure.major_faults,
        color_code(C_RESET)
    );
    emitln!(
        "{}    - Minor:       {}{}",
        color_code(C_CYAN),
        snap.memory_pressure.minor_faults,
        color_code(C_RESET)
    );
    emitln!();

    // Network snapshot
    emitln!("{}NETWORK SNAPSHOT{}", color_code(C_GREEN), color_code(C_RESET));
    render::print_network_socket_counts(&snap.network_brief);
    let network = &snap.network_brief;
    let tcp_lifetime_available = network.rate_scope
        == crate::collector::NetworkRateScope::TcpLifetime
        && network.tcp_counters_complete;
    if tcp_lifetime_available {
        emitln!(
            "{}rx_bytes: {} (TCP lifetime){}",
            color_code(C_YELLOW),
            network.rx_bytes,
            color_code(C_RESET)
        );
        emitln!(
            "{}tx_bytes: {} (TCP lifetime){}",
            color_code(C_YELLOW),
            network.tx_bytes,
            color_code(C_RESET)
        );
        emitln!(
            "{}tcp_retransmits: {}{}",
            color_code(C_YELLOW),
            network.tcp_retransmits,
            color_code(C_RESET)
        );
    } else {
        let reason = network.rate_reason.label();
        emitln!("{}rx_bytes: N/A ({reason}){}", color_code(C_YELLOW), color_code(C_RESET));
        emitln!("{}tx_bytes: N/A ({reason}){}", color_code(C_YELLOW), color_code(C_RESET));
        emitln!("{}tcp_retransmits: N/A ({reason}){}", color_code(C_YELLOW), color_code(C_RESET));
    }
    emitln!(
        "{}rate_scope: {}{}",
        color_code(C_YELLOW),
        network.rate_scope.label(),
        color_code(C_RESET)
    );
    if network.drops_complete {
        emitln!(
            "{}drops: {} (complete: true){}",
            color_code(C_YELLOW),
            network.drops,
            color_code(C_RESET)
        );
    } else {
        emitln!("{}drops: N/A (complete: false){}", color_code(C_YELLOW), color_code(C_RESET));
    }
    emitln!("  Top talkers:");
    if snap.network_brief.top_talkers.is_empty() {
        emitln!("  none");
    } else {
        emitln!(
            "{}  RANK  FD   PROTO   FAMILY      RX_BYTES   TX_BYTES   TOTAL_BYTES{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        emitln!(
            "{}  ----  ---  ------  ----------  ---------  ---------  -----------{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        for t in &snap.network_brief.top_talkers {
            emitln!(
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
    emitln!();

    // IO snapshot
    emitln!("{}I/O SNAPSHOT{}", color_code(C_GREEN), color_code(C_RESET));
    if !snap.io_stats.available {
        emitln!(
            "{}status: unavailable ({}){}",
            color_code(C_CYAN),
            render::io_unavailable_reason(snap.io_stats.error.as_ref()),
            color_code(C_RESET)
        );
    } else {
        emitln!(
            "{}read_bytes: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.read_bytes),
            color_code(C_RESET)
        );
        emitln!(
            "{}write_bytes: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.write_bytes),
            color_code(C_RESET)
        );
        emitln!("{}syscr: {}{}", color_code(C_YELLOW), snap.io_stats.syscr, color_code(C_RESET));
        emitln!("{}syscw: {}{}", color_code(C_YELLOW), snap.io_stats.syscw, color_code(C_RESET));
        emitln!(
            "{}io_intensity: {}{}",
            color_code(C_YELLOW),
            util::format_size_with_unit(snap.io_stats.io_intensity),
            color_code(C_RESET)
        );
    }
    emitln!();

    // Thread hotspots
    emitln!("{}THREAD HOTSPOTS{}", color_code(C_MAGENTA), color_code(C_RESET));
    emitln!("{}Total threads: {}{}", color_code(C_YELLOW), snap.thread_count, color_code(C_RESET));
    if snap.threads.is_empty() {
        emitln!("  Top threads by CPU: unavailable");
    } else {
        // Top 3 by valid CPU, then deterministic TID.
        let mut sorted = snap.threads.clone();
        sort_hotspots(&mut sorted);
        let displayed = &sorted[..sorted.len().min(3)];
        let cpu_ceiling = render::cpu_ceiling_for_threads(displayed);
        emitln!("  Top threads by CPU:");
        emitln!("  CPU bar scale: 0..{}.{:02}%", cpu_ceiling / 100, cpu_ceiling % 100);
        emitln!(
            "{}  TID    NAME             CPU(%)   STATE  KPRIO  NICE  CPU_AFFINITY  CPU_BAR{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        emitln!(
            "{}  -----  ---------------  -------  -----  -----  ----  ----------------  ----------------------{}",
            color_code(C_CYAN),
            color_code(C_RESET)
        );
        for t in displayed {
            let short_name: String = t.name.chars().take(15).collect();
            let name = util::terminal_safe(&short_name);
            let priority =
                if t.priority_valid { t.priority.to_string() } else { "N/A".to_string() };
            let nice = if t.nice_valid { t.nice.to_string() } else { "N/A".to_string() };
            let affinity =
                if t.affinity_valid { util::terminal_safe(&t.affinity) } else { "N/A".to_string() };
            emitln!(
                "{}  {:<5}  {:<15}  {:>7}   {}      {:>5}      {:>4}  {:<16}  {}{}",
                color_code(C_MAGENTA),
                t.tid,
                name,
                render::format_cpu_value(t.cpu_valid, t.cpu_permyriad),
                t.state,
                priority,
                nice,
                affinity,
                render::cpu_bar(t.cpu_valid, t.cpu_permyriad, cpu_ceiling, 20),
                color_code(C_RESET)
            );
        }
    }
}

#[cfg(test)]
type TrendSeries = Vec<Option<u64>>;
#[cfg(test)]
type OverviewSeries =
    (TrendSeries, TrendSeries, TrendSeries, TrendSeries, TrendSeries, TrendSeries);

#[cfg(test)]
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
        rss.push(snap.memory_pressure.rss_kb);
        rx_rate.push(snap.network_brief.rates_valid.then_some(snap.network_brief.rx_bps));
        tx_rate.push(snap.network_brief.rates_valid.then_some(snap.network_brief.tx_bps));
        rd_rate.push(snap.io_stats.rates_valid.then_some(snap.io_stats.read_bps));
        wr_rate.push(snap.io_stats.rates_valid.then_some(snap.io_stats.write_bps));
    }

    (cpu, rss, rx_rate, tx_rate, rd_rate, wr_rate)
}

fn prompt_for_pid_stdin() -> Result<Option<String>, String> {
    emit!(">> Enter process ID: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(error) => return Err(format!("failed to read PID: {error}")),
    }
    let pid = line.trim();
    if !crossterm::tty::IsTty::is_tty(&io::stdin()) {
        emitln!();
    }
    if pid.is_empty() {
        Ok(None)
    } else {
        crate::config::parse_pid(pid).map(Some)
    }
}

fn redraw_pid_prompt(line: &str, error: Option<&str>) {
    emit!("\x1b[H\x1b[J>> Enter process ID: {}", util::terminal_safe(line));
    emit!("\n\rEnter open · Esc cancel · numeric PID only");
    if let Some(error) = error {
        emit!("\n\rerror: {}", util::terminal_safe(error));
        emit!("\n\rhint: enter a numeric PID, or press Esc to cancel");
    }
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
    redraw_pid_prompt("", None);
    let mut line = String::new();
    let mut error: Option<String> = None;
    loop {
        if requested_termination_signal().is_some() {
            emitln!();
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
        let submit = key.code == KeyCode::Enter
            || (key.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(key.code, KeyCode::Char('j' | 'm')));
        if submit {
            let pid = line.trim();
            if pid.is_empty() {
                emitln!();
                drain_pending_events();
                return Ok(None);
            }
            match crate::config::parse_pid(pid) {
                Ok(pid) => {
                    emitln!();
                    drain_pending_events();
                    return Ok(Some(pid));
                }
                Err(message) => error = Some(message),
            }
        } else {
            match key.code {
                KeyCode::Esc => {
                    emitln!();
                    drain_pending_events();
                    return Ok(None);
                }
                KeyCode::Backspace => {
                    line.pop();
                    error = None;
                }
                KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    emitln!();
                    drain_pending_events();
                    return Ok(None);
                }
                KeyCode::Char(ch)
                    if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    if line.chars().count() < 32 {
                        line.push(ch);
                        error = None;
                    }
                }
                _ => continue,
            }
        }
        redraw_pid_prompt(&line, error.as_deref());
    }
}

fn prompt_for_pid_overlay() -> Result<Option<String>, String> {
    let mut stdout = io::stdout().lock();
    let _ = write!(stdout, "\x1b[H\x1b[J");
    let _ = stdout.flush();
    drop(stdout);
    prompt_for_pid_events()
}

fn pick_pid_from_process_list(
    initial: Option<ProcessIdentity>,
) -> Result<Option<(String, Option<u64>)>, String> {
    loop {
        match process_picker::run_picker(initial).map_err(|error| format!("{error:#}"))? {
            PickerOutcome::Selected(choice) => {
                return Ok(Some((choice.pid.to_string(), Some(choice.start_time_ticks))))
            }
            PickerOutcome::ManualPid => match prompt_for_pid_overlay()? {
                Some(pid) => return Ok(Some((pid, None))),
                None if requested_termination_signal().is_some() => return Ok(None),
                None => continue,
            },
            PickerOutcome::Cancelled => return Ok(None),
        }
    }
}

fn pick_pid_from_startup_menu() -> Result<Option<(String, Option<u64>)>, String> {
    loop {
        match chooser::run_chooser().map_err(|error| format!("{error:#}"))? {
            ChooserOutcome::ProcessList => return pick_pid_from_process_list(None),
            ChooserOutcome::ManualPid => match prompt_for_pid_overlay()? {
                Some(pid) => return Ok(Some((pid, None))),
                None if requested_termination_signal().is_some() => return Ok(None),
                None => continue,
            },
            ChooserOutcome::Cancelled => return Ok(None),
        }
    }
}

fn capture_once(pid: &str, _view: View) -> Result<()> {
    match capture_snapshot(pid, View::Overview) {
        Ok(snap) => {
            if crossterm::tty::IsTty::is_tty(&io::stdout()) {
                emit!("\x1b[H\x1b[2J");
            }
            render::print_process_info(&snap);
            Ok(())
        }
        Err(error) => Err(anyhow!("failed to capture snapshot: {error:#}")),
    }
}

enum CaptureCommand {
    Capture { generation: u64, pid: String, view: View, mode: CaptureMode, reset_before: bool },
    Shutdown,
}

struct CaptureResponse {
    generation: u64,
    mode: CaptureMode,
    result: Result<Snapshot, String>,
}

enum CaptureRequestError {
    Full,
    Stopped,
}

struct CaptureWorker {
    commands: Option<SyncSender<CaptureCommand>>,
    responses: Receiver<CaptureResponse>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl CaptureWorker {
    fn new() -> Self {
        let (command_tx, command_rx) = mpsc::sync_channel::<CaptureCommand>(8);
        let (response_tx, response_rx) = mpsc::channel::<CaptureResponse>();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let mut sampler = Sampler::new();
            while !worker_stop.load(Ordering::SeqCst) {
                let command = match command_rx.recv() {
                    Ok(command) => command,
                    Err(_) => break,
                };
                match command {
                    CaptureCommand::Capture { generation, pid, view, mode, reset_before } => {
                        if reset_before {
                            sampler.reset_samples();
                        }
                        let result =
                            capture_snapshot_with_sampler_mode(&pid, view, &mut sampler, mode)
                                .map_err(|error| format!("{error:#}"));
                        if response_tx.send(CaptureResponse { generation, mode, result }).is_err() {
                            break;
                        }
                    }
                    CaptureCommand::Shutdown => break,
                }
            }
        });
        Self { commands: Some(command_tx), responses: response_rx, stop, handle: Some(handle) }
    }

    fn request(
        &self,
        generation: u64,
        pid: &str,
        view: View,
        mode: CaptureMode,
        reset_before: bool,
    ) -> Result<(), CaptureRequestError> {
        let command =
            CaptureCommand::Capture { generation, pid: pid.to_string(), view, mode, reset_before };
        let Some(commands) = &self.commands else {
            return Err(CaptureRequestError::Stopped);
        };
        commands.try_send(command).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => CaptureRequestError::Full,
            mpsc::TrySendError::Disconnected(_) => CaptureRequestError::Stopped,
        })
    }

    fn try_recv(&self) -> Option<CaptureResponse> {
        self.responses.try_recv().ok()
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(commands) = self.commands.take() {
            let _ = commands.try_send(CaptureCommand::Shutdown);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CaptureWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn run_live() -> Result<()> {
    let stdin_is_tty = crossterm::tty::IsTty::is_tty(&io::stdin());
    let stdout_is_tty = crossterm::tty::IsTty::is_tty(&io::stdout());
    let interactive = should_use_interactive(stdin_is_tty, stdout_is_tty);
    let mut view = View::Overview;

    if !interactive {
        let pid = match prompt_for_pid_stdin() {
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
        return capture_once(&pid, view);
    }

    TERMINATION_SIGNAL.store(0, Ordering::SeqCst);
    let signal_guard = SignalGuard::install();
    let terminal = match TerminalGuard::enable() {
        Ok(guard) => guard,
        Err(_) => {
            let pid = match prompt_for_pid_stdin() {
                Ok(Some(pid)) => pid,
                Ok(None) => {
                    eprintln!("invalid input");
                    return Ok(());
                }
                Err(error) => return Err(anyhow!(error)),
            };
            return capture_once(&pid, view);
        }
    };

    let chosen_pid = pick_pid_from_startup_menu();
    if let Some(signal) = requested_termination_signal() {
        drop(terminal);
        drop(signal_guard);
        reraise_termination_signal(signal);
    }
    let (mut pid, initial_start_time) = match chosen_pid {
        Ok(Some(selection)) => selection,
        Ok(None) => return Ok(()),
        Err(error) => return Err(anyhow!(error)),
    };

    let mut ring = RingBuffer::new();
    let mut worker = CaptureWorker::new();
    let mut generation = 0u64;
    let mut awaiting_generation: Option<u64> = None;
    let mut xray_state = XrayState::default();
    let mut capture_error: Option<String> = None;
    let mut process_start_time: Option<u64> = None;
    let mut handoff_identity = initial_start_time;
    let mut next_capture = Instant::now();
    let mut force_capture = true;
    let mut sampler_needs_reset = false;
    let mut content_scroll = 0usize;
    let mut scroll_page = 1usize;
    let mut dirty = true;
    let mut detail_override: Option<bool> = None;
    let refresh = Duration::from_secs(1);

    let result = (|| -> Result<()> {
        loop {
            if requested_termination_signal().is_some() {
                break;
            }

            while let Some(response) = worker.try_recv() {
                if awaiting_generation != Some(response.generation) {
                    continue;
                }
                awaiting_generation = None;
                let response_mode = response.mode;
                match response.result {
                    Ok(snap) => {
                        if !handoff_matches(handoff_identity, snap.basic.start_time_ticks) {
                            capture_error =
                                Some("selected process changed before capture".to_string());
                        } else {
                            handoff_identity = None;
                            if process_start_time.is_some()
                                && process_start_time != Some(snap.basic.start_time_ticks)
                            {
                                ring.clear();
                                xray_state.baseline = None;
                                content_scroll = 0;
                            }
                            process_start_time = Some(snap.basic.start_time_ticks);
                            ring.push(snap);
                            capture_error = None;
                        }
                    }
                    Err(error) => {
                        capture_error = Some(error);
                    }
                }
                next_capture = Instant::now() + refresh;
                let desired_mode =
                    if xray_state.active { CaptureMode::Extended } else { CaptureMode::Standard };
                if response_mode != desired_mode {
                    force_capture = true;
                }
                dirty = true;
            }

            if ring.browse_offset == 0 && awaiting_generation.is_none() && force_capture {
                let capture_mode =
                    if xray_state.active { CaptureMode::Extended } else { CaptureMode::Standard };
                generation = generation.wrapping_add(1);
                match worker.request(generation, &pid, view, capture_mode, sampler_needs_reset) {
                    Ok(()) => {
                        awaiting_generation = Some(generation);
                        force_capture = false;
                        sampler_needs_reset = false;
                    }
                    Err(CaptureRequestError::Full) => {
                        force_capture = true;
                        next_capture = Instant::now() + Duration::from_millis(25);
                    }
                    Err(CaptureRequestError::Stopped) => {
                        capture_error = Some("capture worker stopped unexpectedly".to_string());
                        force_capture = false;
                        next_capture = Instant::now() + refresh;
                    }
                }
                dirty = true;
            } else if ring.browse_offset == 0
                && awaiting_generation.is_none()
                && Instant::now() >= next_capture
            {
                let capture_mode =
                    if xray_state.active { CaptureMode::Extended } else { CaptureMode::Standard };
                generation = generation.wrapping_add(1);
                match worker.request(generation, &pid, view, capture_mode, sampler_needs_reset) {
                    Ok(()) => {
                        awaiting_generation = Some(generation);
                        force_capture = false;
                        sampler_needs_reset = false;
                    }
                    Err(CaptureRequestError::Full) => {
                        next_capture = Instant::now() + Duration::from_millis(25);
                    }
                    Err(CaptureRequestError::Stopped) => {
                        capture_error = Some("capture worker stopped unexpectedly".to_string());
                        next_capture = Instant::now() + refresh;
                    }
                }
                dirty = true;
            }

            if dirty {
                if let Some(current) = ring.get_by_offset(ring.browse_offset) {
                    if xray_state.active {
                        render_xray_frame(
                            current,
                            &ring,
                            &xray_state,
                            capture_error.as_deref(),
                            &mut content_scroll,
                            &mut scroll_page,
                        );
                    } else {
                        render_live_frame(
                            SnapshotView { snapshot: current, view },
                            &ring,
                            &xray_state,
                            capture_error.as_deref(),
                            &mut content_scroll,
                            &mut scroll_page,
                            detail_override,
                        );
                    }
                } else if let Some(error) = &capture_error {
                    render_live_error(&pid, view, error, &mut content_scroll, &mut scroll_page);
                } else {
                    render_live_waiting(&pid, view, &mut content_scroll, &mut scroll_page);
                }
                dirty = false;
            }

            let timeout = if awaiting_generation.is_some() {
                Duration::from_millis(50)
            } else if ring.browse_offset == 0 && force_capture {
                Duration::from_millis(25)
            } else if ring.browse_offset == 0 {
                next_capture.saturating_duration_since(Instant::now())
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
            let key = match event {
                Event::Key(key) => key,
                Event::Resize(_, _) => {
                    dirty = true;
                    continue;
                }
                _ => continue,
            };
            let key = match classify_live_key(key) {
                LiveKeyAction::Ignore => continue,
                LiveKeyAction::Cancel => break,
                LiveKeyAction::Command(code) => code,
            };
            dirty = true;

            if xray_state.command_open {
                match key {
                    KeyCode::Esc => {
                        xray_state.command_open = false;
                        xray_state.command_input.clear();
                        xray_state.command_cursor = 0;
                    }
                    KeyCode::Enter => {
                        let action = xray::parse_command(&xray_state.command_input);
                        xray_state.command_open = false;
                        xray_state.command_input.clear();
                        xray_state.command_cursor = 0;
                        match action {
                            xray::CommandAction::None => {
                                xray_state.message = Some("Unknown command".to_string());
                            }
                            xray::CommandAction::Close => {}
                            xray::CommandAction::Xray(view) => {
                                enter_xray(view, &mut xray_state, &mut ring, &mut force_capture);
                            }
                            xray::CommandAction::Classic(new_view) => {
                                show_classic_view(
                                    &mut view,
                                    new_view,
                                    &mut xray_state,
                                    &mut content_scroll,
                                );
                            }
                            xray::CommandAction::ToggleBaseline => {
                                if let Some(snapshot) = ring.get_by_offset(ring.browse_offset) {
                                    xray_state.toggle_baseline(snapshot);
                                }
                            }
                            xray::CommandAction::CompareAt(index) => {
                                if let Some(snapshot) = ring.buf.get(index.saturating_sub(1)) {
                                    xray_state.baseline = Some(snapshot.clone());
                                    xray_state.message = Some(format!(
                                        "Pinned retained snapshot {index} at {} as baseline",
                                        snapshot.capture_finished_at
                                    ));
                                } else {
                                    xray_state.message = Some(format!(
                                        "No retained snapshot {index} (have {})",
                                        ring.len()
                                    ));
                                }
                            }
                            xray::CommandAction::ThreadSort(sort) => {
                                if let Some(sort) = sort {
                                    xray_state.tables.thread_sort = sort;
                                    xray_state.tables.thread_page = 0;
                                } else {
                                    xray_state.tables.cycle_thread_sort();
                                }
                                xray_state.message = Some(format!(
                                    "Thread sort: {}",
                                    xray_state.tables.thread_sort.label()
                                ));
                            }
                            xray::CommandAction::SocketSort(sort) => {
                                if let Some(sort) = sort {
                                    xray_state.tables.socket_sort = sort;
                                    xray_state.tables.socket_page = 0;
                                } else {
                                    xray_state.tables.cycle_socket_sort();
                                }
                                xray_state.message = Some(format!(
                                    "Socket sort: {}",
                                    xray_state.tables.socket_sort.label()
                                ));
                            }
                            xray::CommandAction::ThreadFilter(filter) => {
                                let message = if filter.is_empty() {
                                    "Thread filter cleared".to_string()
                                } else {
                                    format!("Thread filter: {filter}")
                                };
                                xray_state.tables.set_thread_filter(filter);
                                xray_state.message = Some(message);
                            }
                            xray::CommandAction::SocketFilter(filter) => {
                                let message = if filter.is_empty() {
                                    "Socket filter cleared".to_string()
                                } else {
                                    format!("Socket filter: {filter}")
                                };
                                xray_state.tables.set_socket_filter(filter);
                                xray_state.message = Some(message);
                            }
                            xray::CommandAction::SetTheme(theme) => {
                                let theme = theme.unwrap_or_else(|| crate::config::theme().next());
                                crate::config::set_theme(theme);
                                let settings = crate::config::Settings {
                                    theme,
                                    ascii: crate::config::ascii_mode(),
                                };
                                xray_state.message =
                                    Some(match crate::config::save_settings(settings) {
                                        Ok(path) => format!(
                                            "Theme: {} (saved to {})",
                                            theme.as_str(),
                                            path.display()
                                        ),
                                        Err(error) => format!(
                                            "Theme: {} (save failed: {error})",
                                            theme.as_str()
                                        ),
                                    });
                            }
                            xray::CommandAction::SetAscii(ascii) => {
                                let ascii = ascii.unwrap_or(!crate::config::ascii_mode());
                                crate::config::set_ascii(ascii);
                                let settings = crate::config::Settings {
                                    theme: crate::config::theme(),
                                    ascii,
                                };
                                xray_state.message =
                                    Some(match crate::config::save_settings(settings) {
                                        Ok(path) => format!(
                                            "ASCII: {} (saved to {})",
                                            if ascii { "on" } else { "off" },
                                            path.display()
                                        ),
                                        Err(error) => format!(
                                            "ASCII: {} (save failed: {error})",
                                            if ascii { "on" } else { "off" }
                                        ),
                                    });
                            }
                            xray::CommandAction::Follow => {
                                resume_follow_async(
                                    &mut ring,
                                    &mut generation,
                                    &mut awaiting_generation,
                                    &mut force_capture,
                                    &mut sampler_needs_reset,
                                );
                                force_capture = true;
                            }
                            xray::CommandAction::Refresh => {
                                resume_follow_async(
                                    &mut ring,
                                    &mut generation,
                                    &mut awaiting_generation,
                                    &mut force_capture,
                                    &mut sampler_needs_reset,
                                );
                                force_capture = true;
                            }
                            xray::CommandAction::Help => {
                                xray_state.help_open = true;
                                content_scroll = 0;
                            }
                            xray::CommandAction::Quit => break,
                        }
                    }
                    KeyCode::Backspace => xray_state.command_backspace(),
                    KeyCode::Delete => xray_state.command_delete(),
                    KeyCode::Left => xray_state.command_left(),
                    KeyCode::Right => xray_state.command_right(),
                    KeyCode::Home => xray_state.command_home(),
                    KeyCode::End => xray_state.command_end(),
                    KeyCode::Tab => {
                        if let Some((command, _)) =
                            xray::command_suggestions(&xray_state.command_input).first()
                        {
                            xray_state.command_input = (*command).to_string();
                            xray_state.command_cursor = xray_state.command_input.len();
                        }
                    }
                    KeyCode::Char(ch) => xray_state.command_insert(ch),
                    _ => {}
                }
                continue;
            }

            if xray_state.help_open {
                match key {
                    KeyCode::Esc | KeyCode::Char('?' | 'q') | KeyCode::F(1) => {
                        xray_state.help_open = false;
                        content_scroll = 0;
                    }
                    KeyCode::Char('x') => {
                        xray_state.active = false;
                        xray_state.help_open = false;
                        xray_state.command_open = false;
                        xray_state.message = None;
                        content_scroll = 0;
                    }
                    KeyCode::PageUp => {
                        content_scroll = content_scroll.saturating_sub(scroll_page);
                    }
                    KeyCode::PageDown => {
                        content_scroll = content_scroll.saturating_add(scroll_page);
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        content_scroll = content_scroll.saturating_sub(1);
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        content_scroll = content_scroll.saturating_add(1);
                    }
                    _ => {}
                }
                continue;
            }

            match key {
                KeyCode::Char('x') => {
                    if xray_state.active {
                        xray_state.active = false;
                        xray_state.help_open = false;
                        xray_state.command_open = false;
                        xray_state.message = None;
                    } else {
                        let next = xray_state.view;
                        enter_xray(next, &mut xray_state, &mut ring, &mut force_capture);
                    }
                    content_scroll = 0;
                }
                KeyCode::Char('6') if xray_state.active => {
                    enter_xray(XrayView::Insights, &mut xray_state, &mut ring, &mut force_capture);
                    content_scroll = 0;
                }
                KeyCode::Char('7') if xray_state.active => {
                    enter_xray(XrayView::System, &mut xray_state, &mut ring, &mut force_capture);
                    content_scroll = 0;
                }
                KeyCode::Char('8') if xray_state.active => {
                    enter_xray(XrayView::Files, &mut xray_state, &mut ring, &mut force_capture);
                    content_scroll = 0;
                }
                KeyCode::Char('9') if xray_state.active => {
                    enter_xray(XrayView::Timeline, &mut xray_state, &mut ring, &mut force_capture);
                    content_scroll = 0;
                }
                KeyCode::Tab if xray_state.active => {
                    xray_state.view = xray_state.view.next();
                    xray_state.message = None;
                    content_scroll = 0;
                }
                KeyCode::Tab => {
                    view = cycle_classic_view(view, true);
                    xray_state.message = None;
                    content_scroll = 0;
                }
                KeyCode::BackTab if xray_state.active => {
                    xray_state.view = xray_state.view.previous();
                    xray_state.message = None;
                    content_scroll = 0;
                }
                KeyCode::BackTab => {
                    view = cycle_classic_view(view, false);
                    xray_state.message = None;
                    content_scroll = 0;
                }
                KeyCode::Char('p') => {
                    if let Some(snapshot) = ring.get_by_offset(ring.browse_offset) {
                        xray_state.toggle_baseline(snapshot);
                    }
                }
                KeyCode::Char(':') => {
                    xray_state.open_command("");
                }
                KeyCode::Char('/') if !xray_state.active && matches!(view, View::Threads) => {
                    xray_state.open_command("thread-filter ");
                }
                KeyCode::Char('/') if !xray_state.active && matches!(view, View::Network) => {
                    xray_state.open_command("socket-filter ");
                }
                KeyCode::Char('s') if !xray_state.active && matches!(view, View::Threads) => {
                    xray_state.tables.cycle_thread_sort();
                    content_scroll = 0;
                }
                KeyCode::Char('s') if !xray_state.active && matches!(view, View::Network) => {
                    xray_state.tables.cycle_socket_sort();
                    content_scroll = 0;
                }
                KeyCode::Char('n') if !xray_state.active && matches!(view, View::Threads) => {
                    xray_state.tables.thread_page = xray_state.tables.thread_page.saturating_add(1);
                }
                KeyCode::Char('N') if !xray_state.active && matches!(view, View::Threads) => {
                    xray_state.tables.thread_page = xray_state.tables.thread_page.saturating_sub(1);
                }
                KeyCode::Char('n') if !xray_state.active && matches!(view, View::Network) => {
                    xray_state.tables.socket_page = xray_state.tables.socket_page.saturating_add(1);
                }
                KeyCode::Char('N') if !xray_state.active && matches!(view, View::Network) => {
                    xray_state.tables.socket_page = xray_state.tables.socket_page.saturating_sub(1);
                }
                KeyCode::Char('d') if !xray_state.active => {
                    let (height, _) = tui::terminal_size().unwrap_or((24, 80));
                    detail_override = Some(!details_visible(height, detail_override));
                    content_scroll = 0;
                }
                KeyCode::Char('?') | KeyCode::F(1) => {
                    xray_state.help_open = true;
                    xray_state.message = None;
                    content_scroll = 0;
                }
                KeyCode::PageUp => {
                    content_scroll = content_scroll.saturating_sub(scroll_page);
                }
                KeyCode::PageDown => {
                    content_scroll = content_scroll.saturating_add(scroll_page);
                }
                KeyCode::Char('1') => {
                    show_classic_view(
                        &mut view,
                        View::Memory,
                        &mut xray_state,
                        &mut content_scroll,
                    );
                }
                KeyCode::Char('2') => {
                    show_classic_view(
                        &mut view,
                        View::Network,
                        &mut xray_state,
                        &mut content_scroll,
                    );
                }
                KeyCode::Char('3') => {
                    show_classic_view(
                        &mut view,
                        View::Threads,
                        &mut xray_state,
                        &mut content_scroll,
                    );
                }
                KeyCode::Char('4') => {
                    show_classic_view(&mut view, View::Io, &mut xray_state, &mut content_scroll);
                }
                KeyCode::Char('5') => {
                    show_classic_view(
                        &mut view,
                        View::Overview,
                        &mut xray_state,
                        &mut content_scroll,
                    );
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
                        resume_follow_async(
                            &mut ring,
                            &mut generation,
                            &mut awaiting_generation,
                            &mut force_capture,
                            &mut sampler_needs_reset,
                        );
                    }
                }
                KeyCode::Char('f') => {
                    resume_follow_async(
                        &mut ring,
                        &mut generation,
                        &mut awaiting_generation,
                        &mut force_capture,
                        &mut sampler_needs_reset,
                    );
                    force_capture = true;
                }
                KeyCode::Char('0') => {
                    let current_identity = process_start_time
                        .and_then(|start| pid.parse::<u32>().ok().map(|pid| (pid, start)));
                    let selection = pick_pid_from_process_list(current_identity);
                    if requested_termination_signal().is_some() {
                        break;
                    }
                    match selection {
                        Ok(Some((new_pid, new_start_time))) => {
                            let same_pid = new_pid == pid;
                            let same_identity = new_start_time
                                .map_or(true, |start| Some(start) == process_start_time);
                            if !same_pid || !same_identity {
                                pid = new_pid;
                                process_start_time = None;
                                handoff_identity = new_start_time;
                                xray_state.baseline = None;
                                ring.clear();
                                content_scroll = 0;
                                capture_error = None;
                            }
                            invalidate_capture(
                                &mut generation,
                                &mut awaiting_generation,
                                &mut force_capture,
                                &mut sampler_needs_reset,
                            );
                        }
                        Ok(None) => {
                            invalidate_capture(
                                &mut generation,
                                &mut awaiting_generation,
                                &mut force_capture,
                                &mut sampler_needs_reset,
                            );
                        }
                        Err(error) => {
                            capture_error = Some(error);
                            invalidate_capture(
                                &mut generation,
                                &mut awaiting_generation,
                                &mut force_capture,
                                &mut sampler_needs_reset,
                            );
                        }
                    }
                    dirty = true;
                }
                KeyCode::Esc | KeyCode::Char('q') => break,
                _ => {}
            }
        }
        Ok(())
    })();

    worker.shutdown();
    drop(terminal);
    drop(signal_guard);
    if let Some(signal) = requested_termination_signal() {
        reraise_termination_signal(signal);
    }
    result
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
            memory_pressure: crate::collector::MemoryPressure {
                rss_kb: Some(rss_kb),
                ..Default::default()
            },
            memory_layout: Default::default(),
            network_brief: Default::default(),
            sockets: Vec::new(),
            io_stats: Default::default(),
            threads: Vec::new(),
            thread_count: 0,
            ..Snapshot::default()
        }
    }

    #[test]
    fn live_frame_uses_navigation_chrome_and_polished_sections() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(123, 4_567));
        let snap = ring.get_by_offset(0).unwrap();

        let header = crate::frame::capture(|| print_live_header(snap, &ring));
        assert!(header.contains("PROC PRISM - LIVE VIEW"));
        assert!(header.contains("Current section: Overview"));
        assert!(header.contains("Snapshot index: 1/1"));
        assert!(header.contains("Sections:"));
        assert!(header.contains("[5] Overview"));
        assert!(header.contains("Advanced:"));
        assert!(header.contains("[x] X-Ray"));
        assert!(header.contains("Time: live follow"));
        assert!(header.contains("Data: current"));

        let switched =
            crate::frame::capture(|| print_live_header_status(snap, &ring, false, View::Memory));
        assert!(switched.contains("Current section: Memory"), "{switched}");
        assert!(switched.contains("[1] Memory"), "{switched}");

        let body = crate::frame::capture(|| print_live_snapshot(snap, &ring));
        let polished = ui::polish_legacy_content(&body, 80);
        assert!(polished.contains("▌ PROCESS INFORMATION"));
        assert!(polished.contains("▌ TRENDS"));
        assert!(polished.contains("▌ MEMORY SNAPSHOT"));
        assert!(polished.contains("Total threads:"));
        assert!(
            !polished.contains("===============================================================")
        );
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

    fn thread(tid: u32, cpu_permyriad: u64, cpu_valid: bool) -> ThreadInfo {
        ThreadInfo {
            tid,
            name: format!("thread-{tid}"),
            cpu_permyriad,
            cpu_valid,
            ..Default::default()
        }
    }

    #[test]
    fn hotspots_put_invalid_cpu_last_and_use_deterministic_ties() {
        let mut threads = vec![
            thread(30, u64::MAX, false),
            thread(20, 5_000, true),
            thread(10, 5_000, true),
            thread(5, u64::MAX, false),
            thread(40, 10_001, true),
        ];
        sort_hotspots(&mut threads);
        let tids: Vec<u32> = threads.iter().map(|thread| thread.tid).collect();
        assert_eq!(tids, vec![40, 10, 20, 5, 30]);
    }

    #[test]
    fn all_invalid_hotspots_are_ordered_by_tid() {
        let mut threads =
            vec![thread(9, u64::MAX, false), thread(2, 0, false), thread(5, 1, false)];
        sort_hotspots(&mut threads);
        let tids: Vec<u32> = threads.iter().map(|thread| thread.tid).collect();
        assert_eq!(tids, vec![2, 5, 9]);
    }

    #[test]
    fn overview_scale_uses_full_retained_history() {
        let mut ring = RingBuffer::new();
        for index in 0..40u64 {
            let mut snap = snapshot(100 + index, 1_000);
            snap.network_brief.rates_valid = true;
            snap.network_brief.rx_bps = 10;
            ring.push(snap);
        }
        ring.buf[0].network_brief.rx_bps = 5_000;
        let series = collect_overview_series(&ring);
        assert!(!series.2.contains(&Some(5_000)));
        let scales = collect_overview_scales(&ring);
        assert!(scales.rx_bps > 5_000);
    }

    #[test]
    fn thread_bars_share_a_common_scale_and_skip_invalid_values() {
        let threads = vec![thread(1, 10_001, true), thread(2, u64::MAX, false)];
        let ceiling = render::cpu_ceiling_for_threads(&threads);
        assert_eq!(ceiling, 20_000);
        assert_eq!(render::cpu_bar(true, 10_000, ceiling, 10), "[=====     ]");
        assert_eq!(render::cpu_bar(true, 1, 10_000, 10), "[=         ]");
        assert_eq!(render::cpu_bar(false, u64::MAX, ceiling, 10), "N/A");
    }

    #[test]
    fn handoff_requires_matching_start_time_when_known() {
        assert!(handoff_matches(None, 100));
        assert!(handoff_matches(Some(100), 100));
        assert!(!handoff_matches(Some(100), 101));
    }

    #[test]
    fn interactive_mode_requires_stdin_and_stdout_ttys() {
        assert!(!should_use_interactive(false, false));
        assert!(!should_use_interactive(true, false));
        assert!(!should_use_interactive(false, true));
        assert!(should_use_interactive(true, true));
    }

    #[test]
    fn capture_errors_are_escaped_in_live_frame_output() {
        let error = "bad\u{1b}[31m \u{202e}override\u{2066}";
        let captured = crate::frame::capture(|| emitln!("{}", capture_error_line(error)));
        assert!(captured.contains("\\u{1b}"));
        assert!(captured.contains("\\u{202e}"));
        assert!(captured.contains("\\u{2066}"));
        assert!(!captured.contains('\u{1b}'));
        assert!(!captured.contains('\u{202e}'));
        assert!(!captured.contains('\u{2066}'));
    }

    #[test]
    fn live_key_classifier_ignores_release_and_modified_shortcuts() {
        let key = |code, modifiers, kind| KeyEvent::new_with_kind(code, modifiers, kind);
        assert_eq!(
            classify_live_key(key(KeyCode::Char('1'), KeyModifiers::NONE, KeyEventKind::Press)),
            LiveKeyAction::Command(KeyCode::Char('1'))
        );
        assert_eq!(
            classify_live_key(key(KeyCode::Char('1'), KeyModifiers::NONE, KeyEventKind::Repeat)),
            LiveKeyAction::Command(KeyCode::Char('1'))
        );
        assert_eq!(
            classify_live_key(key(KeyCode::Char('1'), KeyModifiers::NONE, KeyEventKind::Release)),
            LiveKeyAction::Ignore
        );
        assert_eq!(
            classify_live_key(key(KeyCode::Char('1'), KeyModifiers::ALT, KeyEventKind::Press)),
            LiveKeyAction::Ignore
        );
        assert_eq!(
            classify_live_key(key(KeyCode::Char('1'), KeyModifiers::CONTROL, KeyEventKind::Press)),
            LiveKeyAction::Ignore
        );
        assert_eq!(
            classify_live_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Press)),
            LiveKeyAction::Cancel
        );
        assert_eq!(
            classify_live_key(key(
                KeyCode::Char('C'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                KeyEventKind::Press
            )),
            LiveKeyAction::Cancel
        );
        assert_eq!(
            classify_live_key(key(
                KeyCode::Char('c'),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
                KeyEventKind::Press
            )),
            LiveKeyAction::Ignore
        );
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
    fn picker_return_resets_sampling_baseline_and_forces_capture() {
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        assert!(sampler.has_samples());
        let mut force_capture = false;

        reset_sampling_after_picker(&mut sampler, &mut force_capture);
        assert!(!sampler.has_samples());
        assert!(force_capture);
    }

    #[test]
    fn entering_xray_preserves_live_sampling_baseline() {
        let mut ring = RingBuffer::new();
        ring.push(Snapshot { extended: false, ..Snapshot::default() });
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        let mut xray_state = XrayState::default();
        let mut force_capture = false;

        enter_xray(XrayView::System, &mut xray_state, &mut ring, &mut force_capture);

        assert!(xray_state.active);
        assert_eq!(xray_state.view, XrayView::System);
        assert!(force_capture);
        assert!(sampler.has_samples());
    }

    #[test]
    fn entering_xray_from_history_preserves_sampling_and_time_cursor() {
        let mut ring = RingBuffer::new();
        ring.push(Snapshot { extended: true, ..Snapshot::default() });
        ring.push(Snapshot { extended: true, ..Snapshot::default() });
        ring.browse_offset = 1;
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        let mut xray_state = XrayState::default();
        xray_state.enter(XrayView::Insights);
        let mut force_capture = false;

        enter_xray(XrayView::Files, &mut xray_state, &mut ring, &mut force_capture);

        assert_eq!(ring.browse_offset, 1);
        assert!(!force_capture);
        assert!(sampler.has_samples());
        assert!(xray_state.message.is_none());
    }

    #[test]
    fn entering_xray_on_standard_history_keeps_cursor_and_marks_extended_data_unavailable() {
        let mut ring = RingBuffer::new();
        ring.push(Snapshot { extended: false, ..Snapshot::default() });
        ring.push(Snapshot { extended: false, ..Snapshot::default() });
        ring.browse_offset = 1;
        let mut sampler = Sampler::new();
        sampler.begin_process(123, 1);
        let mut xray_state = XrayState::default();
        let mut force_capture = false;

        enter_xray(XrayView::System, &mut xray_state, &mut ring, &mut force_capture);

        assert_eq!(ring.browse_offset, 1);
        assert!(force_capture);
        assert!(sampler.has_samples());
        assert!(xray_state.message.as_deref().unwrap_or("").contains("predates X-Ray"));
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
    fn classic_view_change_preserves_history_and_time_cursor() {
        let mut ring = RingBuffer::new();
        ring.push(snapshot(100, 1_000));
        ring.push(snapshot(200, 2_000));
        ring.browse_offset = 1;
        let mut view = View::Overview;
        let mut xray_state = XrayState::default();
        xray_state.enter(XrayView::System);
        let mut content_scroll = 4;

        show_classic_view(&mut view, View::Memory, &mut xray_state, &mut content_scroll);

        assert_eq!(view, View::Memory);
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.browse_offset, 1);
        assert!(!xray_state.active);
        assert_eq!(content_scroll, 0);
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
    fn detail_visibility_adapts_to_height_and_explicit_override() {
        assert!(!details_visible(12, None));
        assert!(!details_visible(20, None));
        assert!(details_visible(21, None));
        assert!(details_visible(12, Some(true)));
        assert!(!details_visible(40, Some(false)));
    }

    #[test]
    fn classic_tab_cycles_all_views_in_both_directions() {
        let mut view = View::Memory;
        for expected in [View::Network, View::Threads, View::Io, View::Overview, View::Memory] {
            view = cycle_classic_view(view, true);
            assert_eq!(view, expected);
        }
        view = cycle_classic_view(view, false);
        assert_eq!(view, View::Overview);
        view = cycle_classic_view(view, false);
        assert_eq!(view, View::Io);
    }
}
