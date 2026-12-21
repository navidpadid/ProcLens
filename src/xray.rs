use crate::collector::{Snapshot, View};
use crate::config::Theme;
use crate::dashboard::{SocketSort, TableViewState, ThreadSort};
use crate::fd::{FdInventory, LimitValue};
use crate::insights::{self, HealthSummary, Insight, InsightSeverity, TimelineEvent};
use crate::system::{PsiResource, SystemSnapshot};
use crate::ui::{self, Line, Style, Tone};
use crate::util;

const TIMELINE_CHART_HEIGHT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum XrayView {
    #[default]
    Insights,
    System,
    Files,
    Timeline,
}

impl XrayView {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Insights => "Insights",
            Self::System => "System",
            Self::Files => "Files",
            Self::Timeline => "Timeline",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Insights => 0,
            Self::System => 1,
            Self::Files => 2,
            Self::Timeline => 3,
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Insights => Self::System,
            Self::System => Self::Files,
            Self::Files => Self::Timeline,
            Self::Timeline => Self::Insights,
        }
    }

    pub(crate) fn previous(self) -> Self {
        match self {
            Self::Insights => Self::Timeline,
            Self::System => Self::Insights,
            Self::Files => Self::System,
            Self::Timeline => Self::Files,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct XrayState {
    pub(crate) active: bool,
    pub(crate) view: XrayView,
    pub(crate) baseline: Option<Snapshot>,
    pub(crate) help_open: bool,
    pub(crate) command_open: bool,
    pub(crate) command_input: String,
    pub(crate) command_cursor: usize,
    pub(crate) message: Option<String>,
    pub(crate) tables: TableViewState,
}

impl XrayState {
    pub(crate) fn enter(&mut self, view: XrayView) {
        self.active = true;
        self.view = view;
        self.help_open = false;
        self.command_open = false;
    }

    pub(crate) fn toggle_baseline(&mut self, snapshot: &Snapshot) {
        if self.baseline.is_some() {
            self.baseline = None;
            self.message = Some("Pinned baseline cleared".to_string());
        } else {
            self.baseline = Some(snapshot.clone());
            self.message = Some(format!("Pinned baseline at {}", snapshot.capture_finished_at));
        }
    }

    pub(crate) fn open_command(&mut self, prefix: &str) {
        self.command_open = true;
        self.command_input.clear();
        self.command_input.push_str(prefix);
        self.command_cursor = self.command_input.len();
        self.message = None;
    }

    pub(crate) fn command_insert(&mut self, ch: char) {
        if self.command_input.chars().count() >= MAX_COMMAND_INPUT {
            return;
        }
        self.command_input.insert(self.command_cursor, ch);
        self.command_cursor += ch.len_utf8();
    }

    pub(crate) fn command_backspace(&mut self) {
        if self.command_cursor == 0 {
            return;
        }
        let previous = self.command_input[..self.command_cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
        self.command_input.replace_range(previous..self.command_cursor, "");
        self.command_cursor = previous;
    }

    pub(crate) fn command_delete(&mut self) {
        if self.command_cursor >= self.command_input.len() {
            return;
        }
        let next = self.command_input[self.command_cursor..]
            .chars()
            .next()
            .map(|ch| self.command_cursor + ch.len_utf8())
            .unwrap_or(self.command_cursor);
        self.command_input.replace_range(self.command_cursor..next, "");
    }

    pub(crate) fn command_left(&mut self) {
        self.command_cursor = self.command_input[..self.command_cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
    }

    pub(crate) fn command_right(&mut self) {
        if self.command_cursor >= self.command_input.len() {
            return;
        }
        self.command_cursor = self.command_input[self.command_cursor..]
            .chars()
            .next()
            .map(|ch| self.command_cursor + ch.len_utf8())
            .unwrap_or(self.command_cursor);
    }

    pub(crate) fn command_home(&mut self) {
        self.command_cursor = 0;
    }

    pub(crate) fn command_end(&mut self) {
        self.command_cursor = self.command_input.len();
    }
}

pub(crate) const MAX_COMMAND_INPUT: usize = 256;

const COMMAND_SUGGESTIONS: &[(&str, &str)] = &[
    ("insights", "X-Ray health findings"),
    ("system", "X-Ray system metrics"),
    ("files", "X-Ray descriptors and security"),
    ("timeline", "X-Ray trends and baseline"),
    ("classic", "classic overview"),
    ("memory", "classic memory"),
    ("network", "classic network"),
    ("threads", "classic threads"),
    ("io", "classic I/O"),
    ("thread-sort cpu", "sort thread table"),
    ("socket-sort total", "sort socket table"),
    ("thread-filter ", "filter thread table"),
    ("socket-filter ", "filter socket table"),
    ("pin", "pin/clear baseline"),
    ("compare 12", "pin retained snapshot 12 as baseline"),
    ("follow", "resume live follow"),
    ("refresh", "capture now"),
    ("theme", "cycle dark, light, and mono themes"),
    ("theme dark", "save the dark theme"),
    ("theme light", "save the light theme"),
    ("theme mono", "save the monochrome theme"),
    ("ascii", "toggle ASCII-only rendering"),
    ("help", "keyboard help"),
    ("quit", "leave ProcPrism"),
];

pub(crate) fn command_suggestions(input: &str) -> Vec<(&'static str, &'static str)> {
    let query = input.trim().trim_start_matches(':').to_ascii_lowercase();
    COMMAND_SUGGESTIONS
        .iter()
        .copied()
        .filter(|(command, _)| query.is_empty() || command.starts_with(&query))
        .take(4)
        .collect()
}

fn command_prompt(input: &str, cursor: usize, width: usize) -> String {
    let cursor = cursor.min(input.len());
    let cursor = if input.is_char_boundary(cursor) {
        cursor
    } else {
        input
            .char_indices()
            .map(|(index, _)| index)
            .take_while(|index| *index < cursor)
            .last()
            .unwrap_or(0)
    };
    let before = util::terminal_safe(&input[..cursor]);
    let after = util::terminal_safe(&input[cursor..]);
    let full = format!(":{before}▌{after}");
    if util::display_width(&full) <= width {
        return full;
    }
    let available = width.saturating_sub(2).max(1);
    let before_tail = util::tail_display_width(&before, available / 2);
    let remaining = available.saturating_sub(util::display_width(&before_tail) + 1).max(1);
    let after_head = util::truncate_display_width(&after, remaining);
    format!(":{before_tail}▌{after_head}")
}

pub(crate) fn command_panel(state: &XrayState, width: usize) -> Vec<Line> {
    let width = width.max(1);
    let prompt =
        command_prompt(&state.command_input, state.command_cursor, width.saturating_sub(4));
    let mut content = vec![Line::new().styled(prompt, Style::new().tone(Tone::Accent).bold())];
    let suggestions = command_suggestions(&state.command_input);
    if !suggestions.is_empty() {
        let text = suggestions
            .iter()
            .map(|(command, description)| format!("{command} ({description})"))
            .collect::<Vec<_>>()
            .join(" · ");
        content.push(
            Line::new()
                .styled("Tab complete: ", Style::new().tone(Tone::Muted))
                .styled(text, Style::new().tone(Tone::Subtext))
                .truncate(width.saturating_sub(4)),
        );
    }
    ui::panel_with_right(
        "Command",
        "←/→ move · Tab complete · Enter run · Esc cancel",
        &content,
        width,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommandAction {
    None,
    Close,
    Xray(XrayView),
    Classic(View),
    ToggleBaseline,
    ThreadSort(Option<ThreadSort>),
    SocketSort(Option<SocketSort>),
    ThreadFilter(String),
    SocketFilter(String),
    SetTheme(Option<Theme>),
    SetAscii(Option<bool>),
    CompareAt(usize),
    Follow,
    Refresh,
    Help,
    Quit,
}

pub(crate) fn parse_command(input: &str) -> CommandAction {
    let normalized = input.trim().to_ascii_lowercase();
    let mut command = normalized.strip_prefix(':').unwrap_or(&normalized);
    loop {
        command = command.strip_prefix(':').unwrap_or(command);
        if let Some((name, argument)) = command.split_once(' ') {
            let argument = argument.trim();
            match name {
                "thread-filter" | "filter-threads" => {
                    return CommandAction::ThreadFilter(argument.to_string());
                }
                "socket-filter" | "filter-sockets" => {
                    return CommandAction::SocketFilter(argument.to_string());
                }
                "thread-sort" | "sort-threads" => {
                    let sort = match argument {
                        "" => Some(None),
                        "tid" => Some(Some(ThreadSort::Tid)),
                        "cpu" => Some(Some(ThreadSort::Cpu)),
                        "name" => Some(Some(ThreadSort::Name)),
                        "state" => Some(Some(ThreadSort::State)),
                        _ => None,
                    };
                    return sort.map_or(CommandAction::None, CommandAction::ThreadSort);
                }
                "socket-sort" | "sort-sockets" => {
                    let sort = match argument {
                        "" => Some(None),
                        "observed" | "default" => Some(Some(SocketSort::Original)),
                        "total" | "bytes" => Some(Some(SocketSort::Total)),
                        "rx" => Some(Some(SocketSort::Rx)),
                        "tx" => Some(Some(SocketSort::Tx)),
                        "proto" | "protocol" => Some(Some(SocketSort::Proto)),
                        "state" => Some(Some(SocketSort::State)),
                        "local" | "endpoint" => Some(Some(SocketSort::Local)),
                        "remote" | "peer" => Some(Some(SocketSort::Remote)),
                        _ => None,
                    };
                    return sort.map_or(CommandAction::None, CommandAction::SocketSort);
                }
                "compare" | "baseline" | "pin" => {
                    let index = argument.parse::<usize>().ok().filter(|index| *index > 0);
                    return index.map_or(CommandAction::None, CommandAction::CompareAt);
                }
                "theme" => {
                    if argument.is_empty() {
                        return CommandAction::SetTheme(None);
                    }
                    return Theme::parse(argument)
                        .map_or(CommandAction::None, |theme| CommandAction::SetTheme(Some(theme)));
                }
                "ascii" => {
                    let value = match argument {
                        "" => Some(None),
                        "on" | "true" | "1" | "yes" => Some(Some(true)),
                        "off" | "false" | "0" | "no" => Some(Some(false)),
                        _ => None,
                    };
                    return value.map_or(CommandAction::None, CommandAction::SetAscii);
                }
                _ => {}
            }
        }
        let next = match command {
            "" | "close" => return CommandAction::Close,
            "help" | "?" => return CommandAction::Help,
            "quit" | "q" | "exit" => return CommandAction::Quit,
            "follow" | "live" => return CommandAction::Follow,
            "refresh" | "r" => return CommandAction::Refresh,
            "theme" => return CommandAction::SetTheme(None),
            "ascii" => return CommandAction::SetAscii(None),
            "pin" | "baseline" => return CommandAction::ToggleBaseline,
            "thread-filter" | "filter-threads" => {
                return CommandAction::ThreadFilter(String::new());
            }
            "socket-filter" | "filter-sockets" => {
                return CommandAction::SocketFilter(String::new());
            }
            "thread-sort" | "sort-threads" => return CommandAction::ThreadSort(None),
            "socket-sort" | "sort-sockets" => return CommandAction::SocketSort(None),
            "insights" | "xray" | "x" => return CommandAction::Xray(XrayView::Insights),
            "system" | "sys" => return CommandAction::Xray(XrayView::System),
            "files" | "fd" | "fds" => return CommandAction::Xray(XrayView::Files),
            "timeline" | "history" => return CommandAction::Xray(XrayView::Timeline),
            "classic" | "overview" => return CommandAction::Classic(View::Overview),
            "memory" | "mem" => return CommandAction::Classic(View::Memory),
            "network" | "net" => return CommandAction::Classic(View::Network),
            "threads" | "thread" => return CommandAction::Classic(View::Threads),
            "io" | "i/o" => return CommandAction::Classic(View::Io),
            _ => match command.split_once(' ') {
                Some(("classic" | "view" | "go", target)) => target,
                _ => return CommandAction::None,
            },
        };
        command = next;
    }
}

#[cfg(test)]
pub(crate) fn render(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    state: &XrayState,
    width: usize,
    browse_offset: usize,
    snapshot_total: usize,
    capture_error: Option<&str>,
) -> String {
    let (header, body) =
        render_parts(snapshot, history, state, width, browse_offset, snapshot_total, capture_error);
    format!("{header}\n{body}")
}

pub(crate) fn render_parts(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    state: &XrayState,
    width: usize,
    browse_offset: usize,
    snapshot_total: usize,
    capture_error: Option<&str>,
) -> (String, String) {
    let width = width.max(1);
    let header_lines = header(snapshot, state, width, browse_offset, snapshot_total, capture_error);
    let mut lines = Vec::new();
    if let Some(error) = capture_error {
        lines.extend(ui::notice("Capture error", &util::terminal_safe(error), width, Tone::Danger));
    }
    if let Some(baseline) = &state.baseline {
        lines.extend(baseline_banner(snapshot, baseline, width));
    }
    if state.help_open {
        lines.extend(help_view(width));
    } else {
        lines.extend(match state.view {
            XrayView::Insights => insights_view(snapshot, history, state.baseline.as_ref(), width),
            XrayView::System => system_view(snapshot, width),
            XrayView::Files => files_view(snapshot, width),
            XrayView::Timeline => {
                timeline_view(snapshot, history, state.baseline.as_ref(), width, snapshot_total)
            }
        });
    }
    if state.command_open {
        lines.push(Line::new());
        lines.extend(command_panel(state, width));
    } else if let Some(message) = &state.message {
        lines.push(Line::new());
        lines.extend(ui::notice("X-Ray", &util::terminal_safe(message), width, Tone::Info));
    }
    lines.push(Line::new());
    let footer_tone = if capture_error.is_some() {
        Tone::Danger
    } else if browse_offset > 0 {
        Tone::Warning
    } else {
        Tone::Success
    };
    lines.push(
        Line::new()
            .styled("● ", Style::new().tone(footer_tone))
            .styled(
                format!(
                    "Snapshot end: {}{}",
                    util::terminal_safe(&snapshot.capture_finished_at),
                    if capture_error.is_some() { " (stale)" } else { "" }
                ),
                Style::new().tone(Tone::Muted),
            )
            .styled("   Captured: ", Style::new().tone(Tone::Muted))
            .styled(util::terminal_safe(&snapshot.captured_at), Style::new().tone(Tone::Subtext)),
    );
    (finish(header_lines, width), finish(lines, width))
}

fn header(
    snapshot: &Snapshot,
    state: &XrayState,
    width: usize,
    browse_offset: usize,
    snapshot_total: usize,
    capture_error: Option<&str>,
) -> Vec<Line> {
    let browsing = browse_offset > 0;
    let stale = capture_error.is_some();
    let (time_mode, time_tone) =
        if browsing { ("HISTORY", Tone::Warning) } else { ("LIVE", Tone::Success) };
    let (data_mode, data_tone) =
        if stale { ("STALE", Tone::Danger) } else { ("CURRENT", Tone::Success) };
    let (mode, mode_tone) = if browsing && stale {
        ("HISTORY · STALE", Tone::Danger)
    } else if browsing {
        ("HISTORY", Tone::Warning)
    } else if stale {
        ("STALE", Tone::Danger)
    } else {
        ("LIVE", Tone::Success)
    };
    let process = if snapshot.basic.comm.is_empty() {
        "N/A".to_string()
    } else {
        util::terminal_safe(&snapshot.basic.comm)
    };
    let metadata = if width < 60 {
        Line::new()
            .styled("x classic", Style::new().tone(Tone::Warning).bold())
            .styled(" · ", Style::new().tone(Tone::Muted))
            .styled(snapshot.pid.to_string(), Style::new().tone(Tone::Accent).bold())
            .styled(" · ", Style::new().tone(Tone::Muted))
            .styled(mode, Style::new().tone(mode_tone).bold())
    } else if width < 110 {
        Line::new()
            .styled("PID: ", Style::new().tone(Tone::Muted))
            .styled(snapshot.pid.to_string(), Style::new().tone(Tone::Accent).bold())
            .styled(" · Name: ", Style::new().tone(Tone::Muted))
            .styled(process, Style::new().tone(Tone::Rosewater))
            .styled(" · Section: ", Style::new().tone(Tone::Muted))
            .styled(state.view.name(), Style::new().tone(Tone::Emphasis).bold())
            .styled(" · Snapshot: ", Style::new().tone(Tone::Muted))
            .styled(
                format!("{}/{}", snapshot_total.saturating_sub(browse_offset), snapshot_total),
                Style::new().tone(Tone::Accent).bold(),
            )
    } else {
        Line::new()
            .styled("PID: ", Style::new().tone(Tone::Muted))
            .styled(snapshot.pid.to_string(), Style::new().tone(Tone::Accent).bold())
            .styled("   Name: ", Style::new().tone(Tone::Muted))
            .styled(process, Style::new().tone(Tone::Rosewater))
            .styled("   Section: ", Style::new().tone(Tone::Muted))
            .styled(state.view.name(), Style::new().tone(Tone::Emphasis).bold())
            .styled("   Snapshot: ", Style::new().tone(Tone::Muted))
            .styled(
                format!("{}/{}", snapshot_total.saturating_sub(browse_offset), snapshot_total),
                Style::new().tone(Tone::Accent).bold(),
            )
            .styled("   Time: ", Style::new().tone(Tone::Muted))
            .styled(time_mode, Style::new().tone(time_tone).bold())
            .styled("   Data: ", Style::new().tone(Tone::Muted))
            .styled(data_mode, Style::new().tone(data_tone).bold())
    };
    let tabs = xray_tabs(state.view, width);
    let hints = if width < 60 {
        compact_key_hints(&[("x", "classic"), ("?", "help"), ("q", "quit")])
    } else if width < 120 {
        ui::key_hints(&[("x", "classic"), (":", "command"), ("?", "help"), ("q", "quit")], width)
    } else {
        ui::key_hints(
            &[
                ("Tab", "next"),
                ("p", "pin"),
                (":", "command"),
                ("?", "help"),
                ("f", "follow"),
                ("q", "quit"),
            ],
            width,
        )
    };
    let baseline = Line::new().styled(
        if state.baseline.is_some() { "pinned baseline" } else { "no baseline" },
        Style::new().tone(if state.baseline.is_some() { Tone::Accent } else { Tone::Muted }),
    );
    let hint_line = if width < 60 { hints } else { ui::split(hints, baseline, width) };
    let mut header = vec![
        ui::top_bar_with_status("PROC PRISM - X-RAY (refresh: 1s)", mode, mode_tone, width),
        metadata.truncate(width),
    ];
    if browsing {
        header.push(
            Line::new()
                .styled(
                    format!(
                        "Viewing historical snapshot {}/{} · press f to follow live",
                        snapshot_total.saturating_sub(browse_offset),
                        snapshot_total
                    ),
                    Style::new().tone(Tone::Warning).bold(),
                )
                .truncate(width),
        );
    }
    header.push(tabs);
    header.push(hint_line);
    header
}

fn xray_tabs(view: XrayView, width: usize) -> Line {
    let labels = if width < 60 {
        &[("6", ""), ("7", ""), ("8", ""), ("9", ""), ("x", "")][..]
    } else if width < 80 {
        &[("6", "Info"), ("7", "Sys"), ("8", "FD"), ("9", "Time"), ("x", "Classic")][..]
    } else {
        &[("6", "Insights"), ("7", "System"), ("8", "Files"), ("9", "Timeline"), ("x", "Classic")][..]
    };
    let mut line = Line::new()
        .styled(if width < 60 { "X-Ray " } else { "X-Ray: " }, Style::new().tone(Tone::Muted));
    for (index, (key, label)) in labels.iter().enumerate() {
        if width >= 60 && index > 0 {
            line = line.styled(" ", Style::new().tone(Tone::Muted));
        }
        let active = index == view.index();
        let text = if label.is_empty() {
            if active {
                format!(">{key}<")
            } else {
                format!("[{key}]")
            }
        } else if active {
            format!(">[{key}] {label}<")
        } else {
            format!("[{key}] {label}")
        };
        line = line.styled(
            text,
            if active {
                Style::new().tone(Tone::Base).background(Tone::Accent).bold()
            } else {
                Style::new().tone(Tone::Muted)
            },
        );
    }
    line.truncate(width.max(1))
}

fn compact_key_hints(items: &[(&str, &str)]) -> Line {
    let key = Style::new().tone(Tone::Warning).bold();
    let text = Style::new().tone(Tone::Muted);
    let mut line = Line::new();
    for (index, (binding, label)) in items.iter().enumerate() {
        if index > 0 {
            line = line.styled(" ", text);
        }
        line = line.styled(*binding, key).styled(format!(" {label}"), text);
    }
    line
}

fn insights_view(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    baseline: Option<&Snapshot>,
    width: usize,
) -> Vec<Line> {
    let findings = insights::analyze(snapshot, history, baseline);
    let health = insights::health(&findings);
    let mut lines = health_panel(&health, findings.len(), width);
    lines.push(Line::new());
    lines.push(ui::section_heading("Findings", width, Tone::Accent));
    lines.extend(finding_panels(&findings, width));
    lines.push(Line::new());
    lines.push(ui::section_heading("Current sample", width, Tone::Accent));
    lines.extend(summary_cards(snapshot, width));
    lines.push(Line::new());
    lines.extend(process_memory_panel(snapshot, width));
    lines
}

fn health_panel(health: &HealthSummary, count: usize, width: usize) -> Vec<Line> {
    let tone = severity_tone(health.severity);
    let badge = ui::badge(health.label, tone);
    let title = Line::new().append(badge).styled(
        format!("  {count} observation(s) from the current sample"),
        Style::new().tone(Tone::Subtext),
    );
    let detail = match health.severity {
        InsightSeverity::Critical => "Immediate resource pressure or hard-limit risk is present.",
        InsightSeverity::Warning => {
            "Review the findings below; use the timeline to correlate changes."
        }
        InsightSeverity::Info => "Collecting context; no health conclusion can be drawn yet.",
        InsightSeverity::Good => "No configured warning threshold is currently crossed.",
    };
    ui::panel_with_right(
        "Health overview",
        "live diagnosis",
        &[title, Line::new().styled(detail, Style::new().tone(Tone::Muted))],
        width,
    )
}

fn summary_cards(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let process_cpu = if snapshot.basic.cpu_valid {
        format_percent(snapshot.basic.cpu_permyriad)
    } else {
        "N/A".to_string()
    };
    let system_cpu = if !snapshot.system.cpu.available {
        "system CPU N/A (unavailable)".to_string()
    } else {
        snapshot
            .system
            .cpu
            .usage
            .map(|usage| format!("system busy {:.2}%", usage.busy as f64 / 100.0))
            .unwrap_or_else(|| "system CPU sampling".to_string())
    };
    let load = snapshot
        .system
        .load
        .one
        .map(|load| format!("load {load:.2}"))
        .unwrap_or_else(|| "load N/A".to_string());
    let cpu_card = ui::metric_card(
        "CPU",
        &load,
        Line::new().styled(process_cpu, Style::new().tone(Tone::Accent).bold()),
        Line::new().styled(system_cpu, Style::new().tone(Tone::Subtext)),
        Line::new().styled(
            if snapshot.basic.cpu_lifetime_average {
                "process lifetime average"
            } else {
                "process live sample"
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    let pss = snapshot
        .process_extra
        .smaps_rollup
        .as_ref()
        .and_then(|rollup| rollup.pss_kb)
        .map(|value| format!("PSS {}", format_kb(value)))
        .unwrap_or_else(|| format!("VSZ {}", option_kb(snapshot.memory_pressure.vsz_kb)));
    let memory_card = ui::metric_card(
        "Memory",
        "RSS",
        Line::new().styled(
            option_kb(snapshot.memory_pressure.rss_kb),
            Style::new().tone(Tone::Info).bold(),
        ),
        Line::new().styled(pss, Style::new().tone(Tone::Subtext)),
        Line::new().styled(
            format!("swap {}", option_kb(snapshot.memory_pressure.swap_kb)),
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    let blocked = snapshot.threads.iter().filter(|thread| thread.state == 'D').count();
    let thread_card = ui::metric_card(
        "Execution",
        "threads",
        Line::new()
            .styled(snapshot.thread_count.to_string(), Style::new().tone(Tone::Emphasis).bold()),
        Line::new().styled(
            format!("{blocked} in disk wait"),
            Style::new().tone(if blocked > 0 { Tone::Warning } else { Tone::Subtext }),
        ),
        Line::new().styled(
            snapshot
                .process_extra
                .schedstat
                .as_ref()
                .map(|sched| format!("{} timeslices", sched.timeslices))
                .unwrap_or_else(|| "scheduler counters N/A".to_string()),
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    let inventory = &snapshot.fd_inventory;
    let fd_primary =
        if inventory.available { inventory.total.to_string() } else { "N/A".to_string() };
    let fd_secondary = if inventory.available {
        format!(
            "{} files · {} sockets · {} pipes",
            inventory.counts.files, inventory.counts.sockets, inventory.counts.pipes
        )
    } else {
        "descriptor scan unavailable".to_string()
    };
    let fd_footer = if inventory.available {
        inventory
            .nofile
            .utilization(inventory.total)
            .map(|value| format_limit_utilization(value * 100.0))
            .unwrap_or_else(|| "soft limit N/A".to_string())
    } else {
        "utilization N/A (inventory unavailable)".to_string()
    };
    let fd_card = ui::metric_card(
        "Descriptors",
        "open",
        Line::new().styled(
            fd_primary,
            Style::new().tone(if inventory.available { Tone::Success } else { Tone::Muted }).bold(),
        ),
        Line::new().styled(fd_secondary, Style::new().tone(Tone::Subtext)),
        Line::new().styled(fd_footer, Style::new().tone(Tone::Muted)),
        card_width(width),
    );

    card_grid(vec![cpu_card, memory_card, thread_card, fd_card], width)
}

fn finding_panels(findings: &[Insight], width: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    for (index, insight) in findings.iter().enumerate() {
        let tone = severity_tone(insight.severity);
        let mut content =
            vec![Line::new().append(ui::badge(insight.severity.label(), tone)).styled(
                format!(" {}", util::terminal_safe(&insight.title)),
                Style::new().tone(tone).bold(),
            )];
        for line in wrap(&util::terminal_safe(&insight.detail), width.saturating_sub(6).max(1)) {
            content.push(Line::new().styled(line, Style::new().tone(Tone::Subtext)));
        }
        if let Some(metric) = &insight.metric {
            content.push(
                Line::new()
                    .styled(util::terminal_safe(metric), Style::new().tone(Tone::Accent).bold()),
            );
        }
        lines.extend(ui::panel(&format!("Finding {}", index + 1), &content, width));
        lines.push(Line::new());
    }
    if lines.last().is_some_and(|line| line.width() == 0) {
        lines.pop();
    }
    lines
}

fn system_view(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let system = &snapshot.system;
    let mut lines = Vec::new();
    if !system.cpu.available || !system.memory.available {
        let mut missing = Vec::new();
        if !system.cpu.available {
            missing.push("CPU statistics unavailable");
        }
        if !system.memory.available {
            missing.push("memory statistics unavailable");
        }
        lines.extend(ui::notice("System data source", &missing.join("; "), width, Tone::Warning));
        lines.push(Line::new());
    }
    lines.extend(system_cards(system, width));
    lines.push(Line::new());
    lines.extend(crate::dashboard::cgroup_panel(snapshot, width));
    lines.push(Line::new());
    lines.extend(cpu_panel(system, width));
    lines.push(Line::new());
    lines.extend(memory_panel(system, width));
    lines.push(Line::new());
    lines.extend(pressure_panel(system, width));
    if !system.errors.is_empty() {
        lines.push(Line::new());
        let mut errors = Vec::new();
        for error in system.errors.iter().take(12) {
            errors.push(
                Line::new()
                    .styled(
                        format!("{}: ", util::terminal_safe(&error.source)),
                        Style::new().tone(Tone::Warning).bold(),
                    )
                    .styled(util::terminal_safe(&error.message), Style::new().tone(Tone::Subtext)),
            );
        }
        lines.extend(ui::panel("Source notes", &errors, width));
    }
    lines
}

fn system_cards(system: &SystemSnapshot, width: usize) -> Vec<Line> {
    let cpu = if !system.cpu.available {
        "N/A (unavailable)".to_string()
    } else {
        system
            .cpu
            .usage
            .map(|usage| format!("{:.2}%", usage.busy as f64 / 100.0))
            .unwrap_or_else(|| "sampling".to_string())
    };
    let load = match (system.load.one, system.load.five, system.load.fifteen) {
        (Some(one), Some(five), Some(fifteen)) => {
            format!("{one:.2} / {five:.2} / {fifteen:.2}")
        }
        _ => "N/A".to_string(),
    };
    let logical = if system.cpu.cores.is_empty() {
        "N/A".to_string()
    } else {
        system.cpu.cores.len().to_string()
    };
    let cpu_card = ui::metric_card(
        "Host CPU",
        "busy",
        Line::new().styled(cpu, Style::new().tone(Tone::Accent).bold()),
        Line::new().styled(
            format!(
                "{} logical · {} running · {} blocked",
                logical,
                system.cpu.procs_running.map_or_else(|| "N/A".to_string(), |v| v.to_string()),
                system.cpu.procs_blocked.map_or_else(|| "N/A".to_string(), |v| v.to_string())
            ),
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(format!("load {load}"), Style::new().tone(Tone::Muted)),
        card_width(width),
    );

    let used = system
        .memory
        .total_kb
        .zip(system.memory.available_kb)
        .map(|(total, available)| total.saturating_sub(available));
    let used_ratio = used
        .zip(system.memory.total_kb)
        .filter(|(_, total)| *total > 0)
        .map(|(used, total)| used as f64 * 100.0 / total as f64);
    let memory_card = ui::metric_card(
        "Host memory",
        "used",
        Line::new().styled(
            used_ratio.map(|ratio| format!("{ratio:.2}%")).unwrap_or_else(|| "N/A".to_string()),
            Style::new().tone(Tone::Info).bold(),
        ),
        Line::new().styled(
            format!(
                "{} available of {}",
                option_kb(system.memory.available_kb),
                option_kb(system.memory.total_kb)
            ),
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(
            format!(
                "{} free · {} cached",
                option_kb(system.memory.free_kb),
                option_kb(system.memory.cached_kb)
            ),
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    let swap_used = system
        .memory
        .swap_total_kb
        .zip(system.memory.swap_free_kb)
        .map(|(total, free)| total.saturating_sub(free));
    let swap_card = ui::metric_card(
        "Swap",
        "used",
        Line::new().styled(
            swap_used.map(format_kb).unwrap_or_else(|| "N/A".to_string()),
            Style::new().tone(Tone::Warning).bold(),
        ),
        Line::new().styled(
            format!("{} total", option_kb(system.memory.swap_total_kb)),
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(
            format!(
                "{} in/s · {} out/s",
                rate_value(system.vmstat.rates.swap_in_per_sec, system.vmstat.rates.valid),
                rate_value(system.vmstat.rates.swap_out_per_sec, system.vmstat.rates.valid)
            ),
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    let events = ui::metric_card(
        "Kernel activity",
        "per second",
        Line::new().styled(
            rate_value(system.vmstat.rates.faults_per_sec, system.vmstat.rates.valid),
            Style::new().tone(Tone::Emphasis).bold(),
        ),
        Line::new().styled(
            format!(
                "{} major faults · {} OOM kills",
                rate_value(system.vmstat.rates.major_faults_per_sec, system.vmstat.rates.valid),
                rate_value(system.vmstat.rates.oom_kills_per_sec, system.vmstat.rates.valid)
            ),
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(
            system
                .cpu
                .context_switches
                .map(|value| format!("{value} context switches total"))
                .unwrap_or_else(|| "context switches N/A".to_string()),
            Style::new().tone(Tone::Muted),
        ),
        card_width(width),
    );

    card_grid(vec![cpu_card, memory_card, swap_card, events], width)
}

fn cpu_panel(system: &SystemSnapshot, width: usize) -> Vec<Line> {
    let mut content = Vec::new();
    if !system.cpu.available {
        content
            .push(Line::new().styled("CPU statistics unavailable", Style::new().tone(Tone::Muted)));
    } else {
        content.push(
            Line::new()
                .styled("ALL  ", Style::new().tone(Tone::Accent).bold())
                .styled(
                    system
                        .cpu
                        .usage
                        .map(|usage| {
                            format!(
                                "busy {:.2}% · user {:.2}% · system {:.2}% · iowait {:.2}% · steal {:.2}%",
                                usage.busy as f64 / 100.0,
                                usage.user as f64 / 100.0,
                                usage.system as f64 / 100.0,
                                usage.iowait as f64 / 100.0,
                                usage.steal as f64 / 100.0
                            )
                        })
                        .unwrap_or_else(|| "waiting for the next sample".to_string()),
                    Style::new().tone(Tone::Subtext),
                ),
        );
        let columns = if width >= 120 {
            4
        } else if width >= 72 {
            2
        } else {
            1
        };
        let gauge_width = (width / columns).saturating_sub(22).clamp(4, 18);
        let mut blocks = Vec::new();
        for (id, core) in &system.cpu.cores {
            let line = Line::new()
                .styled(format!("cpu{id:<3} "), Style::new().tone(Tone::Info))
                .append(ui::gauge(
                    core.usage.map(|usage| usage.busy as u64).unwrap_or(0),
                    10_000,
                    gauge_width,
                    if core.usage.is_some() { Tone::Accent } else { Tone::Muted },
                ))
                .styled(
                    format!(
                        " {}",
                        core.usage
                            .map(|usage| format!("{:.2}%", usage.busy as f64 / 100.0))
                            .unwrap_or_else(|| {
                                if system.cpu.available {
                                    "sampling".to_string()
                                } else {
                                    "N/A (unavailable)".to_string()
                                }
                            })
                    ),
                    Style::new().tone(Tone::Subtext),
                );
            blocks.push(vec![line]);
        }
        for chunk in blocks.chunks(columns) {
            content.extend(ui::join_horizontal(chunk, 2));
        }
        if let Some(uptime) = system.uptime_secs {
            content.push(Line::new().styled(
                format!("uptime {}", format_duration(uptime)),
                Style::new().tone(Tone::Muted),
            ));
        }
    }
    ui::panel_with_right("CPU cores", "0..100% busy", &content, width)
}

fn memory_panel(system: &SystemSnapshot, width: usize) -> Vec<Line> {
    let memory = &system.memory;
    let rows = [
        ("Total", memory.total_kb),
        ("Available", memory.available_kb),
        ("Free", memory.free_kb),
        ("Buffers", memory.buffers_kb),
        ("Cached", memory.cached_kb),
        ("Active", memory.active_kb),
        ("Inactive", memory.inactive_kb),
        ("Anonymous", memory.anon_pages_kb),
        ("Mapped", memory.mapped_kb),
        ("Shared", memory.shmem_kb),
        ("Slab", memory.slab_kb),
        ("Kernel stack", memory.kernel_stack_kb),
        ("Page tables", memory.page_tables_kb),
        ("Dirty", memory.dirty_kb),
        ("Writeback", memory.writeback_kb),
        ("Commit limit", memory.commit_limit_kb),
        ("Committed", memory.committed_as_kb),
    ];
    let mut content = Vec::new();
    for (label, value) in rows {
        content.push(ui::key_value(
            &format!("{label}: "),
            &value.map(format_kb).unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            if value.is_some() { Tone::Subtext } else { Tone::Muted },
        ));
    }
    content.push(ui::key_value(
        "Huge pages total: ",
        &memory
            .huge_pages_total
            .map(|value| value.to_string())
            .unwrap_or_else(|| "N/A".to_string()),
        width.saturating_sub(4),
        Tone::Subtext,
    ));
    content.push(ui::key_value(
        "Huge pages free: ",
        &memory.huge_pages_free.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string()),
        width.saturating_sub(4),
        Tone::Subtext,
    ));
    content.push(ui::key_value(
        "Huge page size: ",
        &memory.huge_page_size_kb.map(format_kb).unwrap_or_else(|| "N/A".to_string()),
        width.saturating_sub(4),
        Tone::Subtext,
    ));
    ui::panel_with_right("Memory detail", "from /proc/meminfo", &content, width)
}

fn pressure_panel(system: &SystemSnapshot, width: usize) -> Vec<Line> {
    let content = vec![
        psi_line("CPU", &system.pressure.cpu, width),
        psi_line("Memory", &system.pressure.memory, width),
        psi_line("I/O", &system.pressure.io, width),
        Line::new().styled(
            "Host-wide PSI stall percentages; 0.00% is best.",
            Style::new().tone(Tone::Muted),
        ),
    ];
    ui::panel_with_right("Pressure stall information (host)", "10s / 60s / 5m", &content, width)
}

fn files_view(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    let inventory = &snapshot.fd_inventory;
    if !inventory.available {
        lines.extend(ui::notice(
            "Descriptor inventory",
            inventory.error.as_deref().unwrap_or("descriptor inventory is unavailable"),
            width,
            Tone::Warning,
        ));
        lines.push(Line::new());
    }
    lines.extend(fd_cards(inventory, width));
    lines.push(Line::new());
    lines.extend(path_panel(snapshot, width));
    lines.push(Line::new());
    lines.extend(fd_table(inventory, width));
    lines.push(Line::new());
    lines.extend(isolation_panel(snapshot, width));
    lines.push(Line::new());
    lines.extend(security_panel(snapshot, width));
    lines
}

fn fd_cards(inventory: &FdInventory, width: usize) -> Vec<Line> {
    let card_width = card_width(width);
    let limit = match inventory.nofile.soft {
        LimitValue::Value(value) => value.to_string(),
        LimitValue::Unlimited => "unlimited".to_string(),
        LimitValue::Unknown => "N/A".to_string(),
    };
    let utilization = inventory
        .available
        .then(|| inventory.nofile.utilization(inventory.total))
        .flatten()
        .map(|value| value * 100.0);
    let mut primary = Line::new().styled(
        if inventory.available { inventory.total.to_string() } else { "N/A".to_string() },
        Style::new().tone(if inventory.available { Tone::Success } else { Tone::Muted }).bold(),
    );
    if let Some(utilization) = utilization.filter(|_| card_width >= 24) {
        primary = ui::split(
            primary,
            ui::gauge(
                utilization.round() as u64,
                100,
                (card_width / 3).clamp(4, 10),
                if utilization >= 90.0 {
                    Tone::Danger
                } else if utilization >= 70.0 {
                    Tone::Warning
                } else {
                    Tone::Success
                },
            ),
            card_width.saturating_sub(4),
        );
    }
    let limit_card = ui::metric_card(
        "Open descriptors",
        "RLIMIT_NOFILE",
        primary,
        Line::new().styled(format!("soft limit {limit}"), Style::new().tone(Tone::Subtext)),
        Line::new().styled(
            utilization
                .map(format_limit_utilization)
                .unwrap_or_else(|| "utilization N/A".to_string()),
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let mix_card = ui::metric_card(
        "Descriptor mix",
        "classified",
        Line::new().styled(
            if inventory.available {
                format!("{} regular files", inventory.counts.files)
            } else {
                "N/A".to_string()
            },
            Style::new().tone(if inventory.available { Tone::Info } else { Tone::Muted }).bold(),
        ),
        Line::new().styled(
            if inventory.available {
                format!(
                    "{} sockets · {} pipes · {} memfd",
                    inventory.counts.sockets, inventory.counts.pipes, inventory.counts.memfds
                )
            } else {
                "descriptor scan unavailable".to_string()
            },
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(
            if inventory.available {
                format!(
                    "{} deleted · {} anon · {} other",
                    inventory.counts.deleted_files,
                    inventory.counts.anon_inodes,
                    inventory.counts.other
                )
            } else {
                "counts unavailable".to_string()
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let coverage_card = ui::metric_card(
        "Coverage",
        if !inventory.available {
            "unavailable"
        } else if inventory.complete {
            "complete"
        } else {
            "partial"
        },
        Line::new().styled(
            if inventory.available {
                format!("{} detailed", inventory.entries.len())
            } else {
                "N/A".to_string()
            },
            Style::new()
                .tone(if !inventory.available {
                    Tone::Muted
                } else if inventory.complete {
                    Tone::Success
                } else {
                    Tone::Warning
                })
                .bold(),
        ),
        Line::new().styled(
            if !inventory.available {
                "descriptor details unavailable"
            } else if inventory.entries_truncated {
                "detail truncated to lowest FDs"
            } else {
                "all discovered FDs represented"
            },
            Style::new().tone(Tone::Subtext),
        ),
        Line::new().styled(
            inventory.error.as_deref().map(util::terminal_safe).unwrap_or_else(|| {
                if inventory.available {
                    "no collection errors".to_string()
                } else {
                    "descriptor inventory unavailable".to_string()
                }
            }),
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    card_grid(vec![limit_card, mix_card, coverage_card], width)
}

fn process_memory_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let status = &snapshot.process_extra.status;
    let rollup = snapshot.process_extra.smaps_rollup.as_ref();
    let rows = [
        ("Virtual peak", status.vm_peak_kb.map(format_kb)),
        ("Resident peak", status.vm_hwm_kb.map(format_kb)),
        ("Data", status.vm_data_kb.map(format_kb)),
        ("Stack", status.vm_stk_kb.map(format_kb)),
        ("Code", status.vm_exe_kb.map(format_kb)),
        ("Libraries", status.vm_lib_kb.map(format_kb)),
        ("Page tables", status.vm_pte_kb.map(format_kb)),
        ("Locked", status.vm_lck_kb.map(format_kb)),
        ("PSS", rollup.and_then(|rollup| rollup.pss_kb).map(format_kb)),
        ("PSS anonymous", rollup.and_then(|rollup| rollup.pss_anon_kb).map(format_kb)),
        ("PSS file", rollup.and_then(|rollup| rollup.pss_file_kb).map(format_kb)),
        ("PSS shared memory", rollup.and_then(|rollup| rollup.pss_shmem_kb).map(format_kb)),
        ("Private dirty", rollup.and_then(|rollup| rollup.private_dirty_kb).map(format_kb)),
        ("Shared clean", rollup.and_then(|rollup| rollup.shared_clean_kb).map(format_kb)),
        ("Anonymous", rollup.and_then(|rollup| rollup.anonymous_kb).map(format_kb)),
        ("Swap PSS", rollup.and_then(|rollup| rollup.swap_pss_kb).map(format_kb)),
    ];
    let mut content = Vec::new();
    for (label, value) in rows {
        content.push(ui::key_value(
            &format!("{label}: "),
            &value.unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            Tone::Subtext,
        ));
    }
    content.push(Line::new().styled(
        "PSS divides shared pages between mappings; use it for proportional accounting, not as RSS.",
        Style::new().tone(Tone::Muted),
    ));
    ui::panel_with_right("Process memory", "status + smaps_rollup", &content, width)
}

fn path_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let paths = &snapshot.process_extra.paths;
    let content = [("cwd", &paths.cwd), ("root", &paths.root), ("exe", &paths.exe)]
        .into_iter()
        .map(|(label, path)| {
            ui::key_value(
                &format!("{label}: "),
                &path
                    .as_deref()
                    .map(util::terminal_safe)
                    .filter(|path| !path.is_empty())
                    .unwrap_or_else(|| "N/A".to_string()),
                width.saturating_sub(4),
                Tone::Subtext,
            )
        })
        .collect::<Vec<_>>();
    ui::panel("Process paths", &content, width)
}

fn fd_table(inventory: &FdInventory, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let mut content = Vec::new();
    if inventory.entries.is_empty() {
        content.push(Line::new().styled(
            if inventory.available { "No open descriptors found" } else { "N/A" },
            Style::new().tone(Tone::Muted),
        ));
    } else if inner >= 80 {
        content.push(
            Line::new()
                .styled(
                    format!(
                        "{:>5}  {:<12}  {:>10}  {:>10}  {:<20}  TARGET",
                        "FD", "KIND", "INODE", "POS", "FLAGS"
                    ),
                    Style::new().tone(Tone::Info).bold(),
                )
                .truncate(inner),
        );
        for entry in &inventory.entries {
            content.push(
                Line::new()
                    .styled(format!("{:>5}  ", entry.fd), Style::new().tone(Tone::Accent).bold())
                    .styled(
                        format!("{:<12}  ", entry.kind.label()),
                        Style::new().tone(Tone::Subtext),
                    )
                    .styled(
                        format!(
                            "{:>10}  {:>10}  ",
                            entry
                                .inode
                                .map_or_else(|| "N/A".to_string(), |value| value.to_string()),
                            entry.pos.map_or_else(|| "N/A".to_string(), |value| value.to_string())
                        ),
                        Style::new().tone(Tone::Muted),
                    )
                    .styled(
                        format!("{:<20}  ", util::terminal_safe(&entry.flag_text)),
                        Style::new().tone(Tone::Subtext),
                    )
                    .styled(
                        if entry.target.is_empty() {
                            "N/A".to_string()
                        } else {
                            util::terminal_safe(&entry.target)
                        },
                        Style::new().tone(Tone::Plain),
                    )
                    .truncate(inner),
            );
        }
    } else {
        let short_kind = inner < 32;
        let kind_width = if short_kind { 1 } else { 12 };
        let target_width = inner.saturating_sub(5 + 2 + kind_width + 2).max(1);
        let header = if short_kind { "K" } else { "KIND" };
        content.push(
            Line::new()
                .styled(
                    format!("{:>5}  {:<kind_width$}  {:<target_width$}", "FD", header, "TARGET"),
                    Style::new().tone(Tone::Info).bold(),
                )
                .truncate(inner),
        );
        for entry in &inventory.entries {
            let kind = if short_kind {
                match entry.kind {
                    crate::fd::FdKind::File => "f",
                    crate::fd::FdKind::DeletedFile => "d",
                    crate::fd::FdKind::Socket => "s",
                    crate::fd::FdKind::Pipe => "p",
                    crate::fd::FdKind::AnonInode => "a",
                    crate::fd::FdKind::MemFd => "m",
                    crate::fd::FdKind::Other => "o",
                }
                .to_string()
            } else {
                util::truncate_display_width(entry.kind.label(), kind_width)
            };
            let target = if entry.target.is_empty() {
                "N/A".to_string()
            } else {
                util::terminal_safe(&entry.target)
            };
            let target = util::truncate_display_width(&target, target_width);
            content.push(
                Line::new()
                    .styled(format!("{:>5}  ", entry.fd), Style::new().tone(Tone::Accent).bold())
                    .styled(format!("{kind:<kind_width$}  "), Style::new().tone(Tone::Subtext))
                    .styled(target, Style::new().tone(Tone::Plain))
                    .truncate(inner),
            );
        }
    }
    ui::panel_with_right(
        "File descriptors",
        &format!("{} shown", inventory.entries.len()),
        &content,
        width,
    )
}

fn isolation_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let extra = &snapshot.process_extra;
    let mut content = Vec::new();
    if extra.cgroups.is_empty() {
        content.push(
            Line::new().styled(
                extra
                    .cgroup_error
                    .as_deref()
                    .map(util::terminal_safe)
                    .unwrap_or_else(|| "cgroups N/A".to_string()),
                Style::new().tone(Tone::Muted),
            ),
        );
    } else {
        for cgroup in &extra.cgroups {
            content.push(Line::new().styled(
                format!(
                    "{}:{}:{}",
                    cgroup.id,
                    util::terminal_safe(&cgroup.controllers.join(",")),
                    util::terminal_safe(&cgroup.path)
                ),
                Style::new().tone(Tone::Subtext),
            ));
        }
    }
    content.push(Line::new());
    for namespace in &extra.namespaces {
        let relation = match namespace.same_as_self {
            Some(true) => "self",
            Some(false) => "different",
            None => "N/A",
        };
        content.push(Line::new().styled(
            format!(
                "{:<18} {:<14} {:<10} {}",
                util::terminal_safe(&namespace.kind),
                namespace.id.map_or_else(|| "N/A".to_string(), |id| id.to_string()),
                relation,
                namespace.error.as_deref().map(util::terminal_safe).unwrap_or_default()
            ),
            Style::new().tone(Tone::Subtext),
        ));
    }
    ui::panel_with_right("Cgroups & namespaces", "isolation", &content, width)
}

fn security_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let security = &snapshot.process_extra.security;
    let optional_id = |value: Option<u32>| {
        value.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string())
    };
    let capability = |value: &crate::process_extra::CapabilitySet| {
        if value.raw.is_empty() {
            "N/A".to_string()
        } else {
            match value.value {
                Some(bits) => {
                    format!("{} ({} bit(s))", util::terminal_safe(&value.raw), bits.count_ones())
                }
                None => format!("{} (unparsed)", util::terminal_safe(&value.raw)),
            }
        }
    };
    let mut content = vec![
        ui::key_value(
            "UID real/effective/saved/fs: ",
            &format!(
                "{} / {} / {} / {}",
                optional_id(security.uid_real),
                optional_id(security.uid_effective),
                optional_id(security.uid_saved),
                optional_id(security.uid_fs)
            ),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "GID real/effective/saved/fs: ",
            &format!(
                "{} / {} / {} / {}",
                optional_id(security.gid_real),
                optional_id(security.gid_effective),
                optional_id(security.gid_saved),
                optional_id(security.gid_fs)
            ),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "Groups: ",
            &if !security.groups_known {
                "N/A".to_string()
            } else if security.groups.is_empty() {
                "none".to_string()
            } else {
                security.groups.iter().map(u32::to_string).collect::<Vec<_>>().join(" ")
            },
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "CapEff: ",
            &capability(&security.cap_effective),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "CapPrm: ",
            &capability(&security.cap_permitted),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "CapBnd: ",
            &capability(&security.cap_bounding),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "NoNewPrivs: ",
            &security
                .no_new_privs
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "Seccomp: ",
            &security
                .seccomp
                .map(|value| {
                    let mode = match value {
                        0 => "disabled",
                        1 => "strict",
                        2 => "filter",
                        _ => "unknown",
                    };
                    format!(
                        "{value} ({mode}), {} filter(s)",
                        security
                            .seccomp_filters
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "N/A".to_string())
                    )
                })
                .unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "Tracer PID: ",
            &security
                .tracer_pid
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
        ui::key_value(
            "LSM context: ",
            &security
                .lsm_context
                .as_deref()
                .map(util::terminal_safe)
                .unwrap_or_else(|| "N/A".to_string()),
            width.saturating_sub(4),
            Tone::Subtext,
        ),
    ];
    content.push(Line::new());
    if let Some(schedstat) = &snapshot.process_extra.schedstat {
        content.push(ui::key_value(
            "Scheduler running/waiting: ",
            &format!(
                "{} / {}",
                format_duration(schedstat.running_ns as f64 / 1_000_000_000.0),
                format_duration(schedstat.waiting_ns as f64 / 1_000_000_000.0)
            ),
            width.saturating_sub(4),
            Tone::Subtext,
        ));
        content.push(ui::key_value(
            "Timeslices: ",
            &schedstat.timeslices.to_string(),
            width.saturating_sub(4),
            Tone::Subtext,
        ));
    }
    if let (Some(voluntary), Some(nonvoluntary)) = (
        snapshot.process_extra.status.voluntary_ctxt_switches,
        snapshot.process_extra.status.nonvoluntary_ctxt_switches,
    ) {
        content.push(ui::key_value(
            "Context switches voluntary/involuntary: ",
            &format!("{voluntary} / {nonvoluntary}"),
            width.saturating_sub(4),
            Tone::Subtext,
        ));
    }
    ui::panel_with_right("Security & scheduler", "status + schedstat", &content, width)
}

fn timeline_view(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    baseline: Option<&Snapshot>,
    width: usize,
    snapshot_total: usize,
) -> Vec<Line> {
    let mut lines = timeline_trends(history, width);
    lines.push(Line::new());
    lines.extend(history_workspace(snapshot, history, baseline, width, snapshot_total));
    lines.push(Line::new());
    lines.extend(baseline_panel(snapshot, baseline, width));
    lines.push(Line::new());
    let events = insights::timeline_events(history);
    lines.extend(event_panel(&events, width));
    lines
}

fn history_workspace(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    baseline: Option<&Snapshot>,
    width: usize,
    snapshot_total: usize,
) -> Vec<Line> {
    let mut content = Vec::new();
    if history.is_empty() {
        content
            .push(Line::new().styled("No retained snapshots yet.", Style::new().tone(Tone::Muted)));
    } else {
        for (offset, retained) in history.iter().rev().take(12).enumerate() {
            let index = history.len().saturating_sub(offset);
            let current = std::ptr::eq(*retained, snapshot);
            let pinned = baseline.is_some_and(|baseline| {
                baseline.capture_finished_at == retained.capture_finished_at
                    && baseline.basic.start_time_ticks == retained.basic.start_time_ticks
            });
            let marker = if current {
                ">"
            } else if pinned {
                "*"
            } else {
                " "
            };
            let cpu = if retained.basic.cpu_valid {
                format!(
                    "{}.{:02}%",
                    retained.basic.cpu_permyriad / 100,
                    retained.basic.cpu_permyriad % 100
                )
            } else {
                "N/A".to_string()
            };
            let rss = retained
                .memory_pressure
                .rss_kb
                .map(|value| format!("{value} KiB"))
                .unwrap_or_else(|| "N/A".to_string());
            let flags = match (current, pinned) {
                (true, true) => " current pinned",
                (true, false) => " current",
                (false, true) => " pinned",
                (false, false) => "",
            };
            content.push(
                Line::new()
                    .styled(
                        format!("{marker} #{index:<3} "),
                        Style::new().tone(if current { Tone::Accent } else { Tone::Muted }).bold(),
                    )
                    .styled(
                        util::terminal_safe(&retained.capture_finished_at),
                        Style::new().tone(Tone::Subtext),
                    )
                    .styled(
                        format!(
                            "  CPU {cpu}  RSS {rss}  threads {}{}",
                            retained.thread_count, flags
                        ),
                        Style::new().tone(if pinned { Tone::Info } else { Tone::Plain }),
                    )
                    .truncate(width.saturating_sub(4)),
            );
        }
    }
    let shown = history.len();
    ui::panel_with_right(
        "History workspace",
        &format!(
            "{} shown · {shown}/{snapshot_total} retained · Up/k older · Down/j newer · :compare N",
            shown.min(12)
        ),
        &content,
        width,
    )
}

fn timeline_trends(history: &[&Snapshot], width: usize) -> Vec<Line> {
    let cpu = history
        .iter()
        .map(|snapshot| snapshot.basic.cpu_valid.then_some(snapshot.basic.cpu_permyriad))
        .collect::<Vec<_>>();
    let rss = history.iter().map(|snapshot| snapshot.memory_pressure.rss_kb).collect::<Vec<_>>();
    let system_cpu = history
        .iter()
        .map(|snapshot| snapshot.system.cpu.usage.map(|usage| usage.busy as u64))
        .collect::<Vec<_>>();
    let rx = history
        .iter()
        .map(|snapshot| snapshot.network_brief.rates_valid.then_some(snapshot.network_brief.rx_bps))
        .collect::<Vec<_>>();
    let plot_width = width.saturating_sub(14).clamp(8, 120);
    let mut lines = Vec::new();
    lines.extend(trend_lines(
        "CPU      ",
        &cpu,
        10_000,
        plot_width,
        Tone::Accent,
        if history.is_empty() { "collecting samples..." } else { "process CPU unavailable" },
    ));
    lines.extend(trend_lines(
        "RSS      ",
        &rss,
        history.iter().filter_map(|snapshot| snapshot.memory_pressure.rss_kb).max().unwrap_or(1),
        plot_width,
        Tone::Info,
        if history.is_empty() { "collecting samples..." } else { "RSS unavailable" },
    ));
    lines.extend(trend_lines(
        "SYS CPU  ",
        &system_cpu,
        10_000,
        plot_width,
        Tone::Warning,
        if history.len() < 2 { "collecting samples..." } else { "system CPU unavailable" },
    ));
    lines.extend(trend_lines(
        "TCP RX/s ",
        &rx,
        history
            .iter()
            .filter(|snapshot| snapshot.network_brief.rates_valid)
            .map(|snapshot| snapshot.network_brief.rx_bps)
            .max()
            .unwrap_or(1),
        plot_width,
        Tone::Success,
        if history.len() < 2 { "collecting samples..." } else { "network rates unavailable" },
    ));
    ui::panel_with_right(
        "Retained trends",
        &format!("{} snapshot(s)", history.len()),
        &lines,
        width,
    )
}

pub(crate) fn baseline_banner(snapshot: &Snapshot, baseline: &Snapshot, width: usize) -> Vec<Line> {
    let same_process = snapshot.pid == baseline.pid
        && snapshot.basic.start_time_ticks == baseline.basic.start_time_ticks;
    if !same_process {
        return vec![Line::new()
            .styled(
                format!(
                    "● Baseline PID {} belongs to a different process instance · comparisons hidden · p clear",
                    baseline.pid
                ),
                Style::new().tone(Tone::Warning).bold(),
            )
            .truncate(width)];
    }
    let cpu = if snapshot.basic.cpu_valid && baseline.basic.cpu_valid {
        let delta = snapshot.basic.cpu_permyriad as i128 - baseline.basic.cpu_permyriad as i128;
        format!("{:+.2}%", delta as f64 / 100.0)
    } else {
        "N/A".to_string()
    };
    let rss = match (snapshot.memory_pressure.rss_kb, baseline.memory_pressure.rss_kb) {
        (Some(current), Some(previous)) => {
            format!("{:+} KiB", current as i128 - previous as i128)
        }
        _ => "N/A".to_string(),
    };
    vec![Line::new()
        .styled(
            format!(
                "● Baseline {} · ΔCPU {} · ΔRSS {} · p clear · :timeline details",
                baseline.capture_finished_at, cpu, rss
            ),
            Style::new().tone(Tone::Info),
        )
        .truncate(width)]
}

fn baseline_panel(snapshot: &Snapshot, baseline: Option<&Snapshot>, width: usize) -> Vec<Line> {
    let Some(baseline) = baseline else {
        return ui::notice(
            "Pinned baseline",
            "Press p on any X-Ray screen to pin this snapshot for delta comparison.",
            width,
            Tone::Info,
        );
    };
    let identity_changed = baseline.basic.pid != snapshot.basic.pid
        || baseline.basic.start_time_ticks != snapshot.basic.start_time_ticks;
    let cpu = if baseline.basic.cpu_valid && snapshot.basic.cpu_valid {
        comparison_percent(
            "Process CPU",
            snapshot.basic.cpu_permyriad as i128 - baseline.basic.cpu_permyriad as i128,
            width,
        )
    } else {
        comparison_unavailable("Process CPU", width)
    };
    let fds = if baseline.fd_inventory.available && snapshot.fd_inventory.available {
        comparison_line(
            "Open FDs",
            snapshot.fd_inventory.total as i128 - baseline.fd_inventory.total as i128,
            "",
            width,
        )
    } else {
        comparison_unavailable("Open FDs", width)
    };
    let pss = match (
        baseline.process_extra.smaps_rollup.as_ref().and_then(|rollup| rollup.pss_kb),
        snapshot.process_extra.smaps_rollup.as_ref().and_then(|rollup| rollup.pss_kb),
    ) {
        (Some(baseline), Some(current)) => {
            comparison_line("PSS KiB", current as i128 - baseline as i128, " KiB", width)
        }
        _ => comparison_unavailable("PSS", width),
    };
    let rss = match (baseline.memory_pressure.rss_kb, snapshot.memory_pressure.rss_kb) {
        (Some(baseline), Some(current)) => {
            comparison_line("RSS KiB", current as i128 - baseline as i128, " KiB", width)
        }
        _ => comparison_unavailable("RSS", width),
    };
    let content = vec![
        Line::new().styled(
            format!(
                "Baseline: {} · Current: {}",
                util::terminal_safe(&baseline.capture_finished_at),
                util::terminal_safe(&snapshot.capture_finished_at)
            ),
            Style::new().tone(if identity_changed { Tone::Warning } else { Tone::Subtext }),
        ),
        cpu,
        rss,
        pss,
        comparison_line(
            "Threads",
            snapshot.thread_count as i128 - baseline.thread_count as i128,
            "",
            width,
        ),
        fds,
        if baseline.network_brief.fd_scan_available
            && snapshot.network_brief.fd_scan_available
            && baseline.network_brief.inventory_complete
            && snapshot.network_brief.inventory_complete
        {
            comparison_line(
                "Sockets",
                snapshot.network_brief.sockets_total as i128
                    - baseline.network_brief.sockets_total as i128,
                "",
                width,
            )
        } else {
            comparison_unavailable("Sockets", width)
        },
    ];
    ui::panel_with_right(
        "Pinned comparison",
        if identity_changed { "identity differs" } else { "same process" },
        &content,
        width,
    )
}

fn event_panel(events: &[TimelineEvent], width: usize) -> Vec<Line> {
    let mut content = Vec::new();
    if events.is_empty() {
        content.push(Line::new().styled(
            "No state transitions recorded yet. Keep X-Ray running to build a timeline.",
            Style::new().tone(Tone::Muted),
        ));
    } else {
        for event in events.iter().rev().take(40) {
            content.push(
                Line::new()
                    .styled(
                        format!("{}  ", util::terminal_safe(&event.timestamp)),
                        Style::new().tone(Tone::Muted),
                    )
                    .styled(
                        format!("[{}] ", event.severity.label()),
                        Style::new().tone(severity_tone(event.severity)).bold(),
                    )
                    .styled(
                        util::terminal_safe(&event.title),
                        Style::new().tone(Tone::Accent).bold(),
                    )
                    .styled(
                        format!("  {}", util::terminal_safe(&event.detail)),
                        Style::new().tone(Tone::Subtext),
                    ),
            );
        }
    }
    ui::panel_with_right("Event timeline", &format!("{} event(s)", events.len()), &content, width)
}

pub(crate) fn help_view(width: usize) -> Vec<Line> {
    let bindings = [
        ("x", "toggle classic / Advanced X-Ray"),
        ("1-5", "switch to classic views"),
        ("6-9", "switch X-Ray screens"),
        ("Tab / BackTab", "cycle classic or X-Ray views"),
        ("Up/k, Down/j", "browse retained snapshots"),
        ("PgUp/PgDn", "scroll long content"),
        ("f", "resume live follow"),
        ("p", "pin or clear the baseline"),
        ("d", "toggle secondary detail cards (classic)"),
        ("s / n / N / /", "sort, page, or filter thread/socket tables"),
        ("0", "choose another process"),
        (":", "open command palette"),
        ("? / F1 / Esc", "close help"),
        ("q", "close help (quit from the dashboard)"),
    ];
    let mut keys = Vec::new();
    for (key, description) in bindings {
        keys.push(
            Line::new()
                .styled(format!("{key:<16}"), Style::new().tone(Tone::Warning).bold())
                .styled(description, Style::new().tone(Tone::Subtext)),
        );
    }
    let commands = [
        "insights, system, files, timeline",
        "overview, memory, network, threads, io",
        "pin, compare N, follow, refresh, help, quit",
        "theme dark|light|mono, ascii on|off",
        "theme and ASCII changes persist to the config file",
        "thread-sort cpu|name|state|tid",
        "socket-sort total|rx|tx|proto|state|local|remote",
        "thread-filter TEXT, socket-filter TEXT",
        "command editor: ←/→ move · Home/End · Tab complete",
    ];
    let mut command_lines = Vec::new();
    for command in commands {
        command_lines.push(Line::new().styled(command, Style::new().tone(Tone::Accent)));
    }
    let mut lines = vec![ui::section_heading("Help", width, Tone::Accent)];
    lines.extend(ui::panel("Keyboard", &keys, width));
    lines.push(Line::new());
    lines.extend(ui::panel("Command palette", &command_lines, width));
    lines
}

fn finish(lines: Vec<Line>, width: usize) -> String {
    lines
        .into_iter()
        .map(|line| {
            let mut line = line.truncate(width);
            if line.width() < width {
                line = line.pad_to(width, Style::new());
            }
            line.render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn card_width(width: usize) -> usize {
    let width = width.max(1);
    if width >= 140 {
        (width - 6) / 4
    } else if width >= 72 {
        (width - 2) / 2
    } else {
        width
    }
}

fn card_grid(cards: Vec<Vec<Line>>, width: usize) -> Vec<Line> {
    let columns = if width >= 140 {
        cards.len().min(4)
    } else if width >= 72 {
        cards.len().min(2)
    } else {
        1
    };
    let mut lines = Vec::new();
    for (index, chunk) in cards.chunks(columns).enumerate() {
        if index > 0 {
            lines.push(Line::new());
        }
        lines.extend(ui::join_horizontal(chunk, 2));
    }
    lines
}

fn trend_lines(
    label: &str,
    values: &[Option<u64>],
    ceiling: u64,
    width: usize,
    tone: Tone,
    empty_message: &str,
) -> Vec<Line> {
    let label_width = util::display_width(label);
    if values.is_empty() || values.iter().all(Option::is_none) {
        let mut lines = Vec::with_capacity(TIMELINE_CHART_HEIGHT);
        lines.push(
            Line::new()
                .styled(label.to_string(), Style::new().tone(Tone::Muted))
                .styled(empty_message, Style::new().tone(Tone::Muted)),
        );
        lines.resize(TIMELINE_CHART_HEIGHT, Line::new());
        return lines;
    }
    util::render_optional_chart_scaled(values, ceiling, width, TIMELINE_CHART_HEIGHT)
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let prefix = if index == 0 { label.to_string() } else { " ".repeat(label_width) };
            Line::new()
                .styled(prefix, Style::new().tone(Tone::Muted))
                .styled(row, Style::new().tone(tone))
        })
        .collect()
}

fn comparison_line(label: &str, delta: i128, suffix: &str, width: usize) -> Line {
    let sign = if delta > 0 {
        "+"
    } else if delta < 0 {
        "-"
    } else {
        "±"
    };
    let inner = width.saturating_sub(4).max(1);
    ui::key_value(
        &format!("{label}: "),
        &format!("{sign}{}{suffix}", delta.unsigned_abs()),
        inner,
        if delta == 0 { Tone::Muted } else { Tone::Accent },
    )
    .truncate(inner)
}

fn comparison_percent(label: &str, delta: i128, width: usize) -> Line {
    let sign = if delta > 0 {
        "+"
    } else if delta < 0 {
        "-"
    } else {
        "±"
    };
    let magnitude = delta.unsigned_abs();
    let inner = width.saturating_sub(4).max(1);
    ui::key_value(
        &format!("{label}: "),
        &format!("{sign}{}.{:02} percentage points", magnitude / 100, magnitude % 100),
        inner,
        if delta == 0 { Tone::Muted } else { Tone::Accent },
    )
    .truncate(inner)
}

fn comparison_unavailable(label: &str, width: usize) -> Line {
    let inner = width.saturating_sub(4).max(1);
    ui::key_value(&format!("{label}: "), "N/A (unavailable)", inner, Tone::Muted).truncate(inner)
}

fn psi_line(label: &str, resource: &PsiResource, width: usize) -> Line {
    let value = if !resource.available {
        resource
            .error
            .as_deref()
            .map(util::terminal_safe)
            .unwrap_or_else(|| "N/A (unavailable)".to_string())
    } else {
        let format_line = |line: Option<_>| {
            line.map(|line: crate::system::PsiLine| {
                format!(
                    "{:.2}% / {:.2}% / {:.2}%",
                    line.avg10 as f64 / 100.0,
                    line.avg60 as f64 / 100.0,
                    line.avg300 as f64 / 100.0
                )
            })
            .unwrap_or_else(|| "N/A".to_string())
        };
        format!("some {} · full {}", format_line(resource.some), format_line(resource.full))
    };
    ui::key_value(
        &format!("{label}: "),
        &value,
        width.saturating_sub(4),
        if resource.available { Tone::Subtext } else { Tone::Muted },
    )
}

fn severity_tone(severity: InsightSeverity) -> Tone {
    match severity {
        InsightSeverity::Critical => Tone::Danger,
        InsightSeverity::Warning => Tone::Warning,
        InsightSeverity::Info => Tone::Info,
        InsightSeverity::Good => Tone::Success,
    }
}

fn format_percent(permyriad: u64) -> String {
    format!("{}.{:02}%", permyriad / 100, permyriad % 100)
}

fn format_limit_utilization(percent: f64) -> String {
    if percent.is_finite() {
        format!("{percent:.1}% of soft limit")
    } else {
        "soft limit 0 exceeded".to_string()
    }
}

fn format_kb(value: u64) -> String {
    util::format_compact_size(value.saturating_mul(1024), None)
}

fn option_kb(value: Option<u64>) -> String {
    value.map(format_kb).unwrap_or_else(|| "N/A".to_string())
}

fn rate_value(value: u64, valid: bool) -> String {
    if valid {
        value.to_string()
    } else {
        "N/A".to_string()
    }
}

fn format_duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let seconds = seconds % 60;
    if days > 0 {
        format!("{days}d {hours:02}h {minutes:02}m")
    } else if hours > 0 {
        format!("{hours}h {minutes:02}m {seconds:02}s")
    } else {
        format!("{minutes}m {seconds:02}s")
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let separator = usize::from(!current.is_empty());
        if util::display_width(&current) + separator + util::display_width(word) <= width {
            if separator == 1 {
                current.push(' ');
            }
            current.push_str(word);
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        let mut remaining = word;
        while util::display_width(remaining) > width {
            let chunk = util::truncate_display_width(remaining, width);
            if chunk.is_empty() {
                let ch = remaining.chars().next().expect("non-empty remainder");
                lines.push("?".to_string());
                remaining = &remaining[ch.len_utf8()..];
                continue;
            }
            let used = chunk.len();
            lines.push(chunk);
            remaining = &remaining[used..];
        }
        current.push_str(remaining);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::{BasicInfo, MemoryPressure};
    use crate::fd::NoFileLimit;

    fn snapshot(view: XrayView) -> Snapshot {
        let mut snapshot = Snapshot {
            pid: "123".to_string(),
            captured_at: "12:00:00".to_string(),
            capture_finished_at: "12:00:01".to_string(),
            basic: BasicInfo {
                pid: 123,
                comm: "demo".to_string(),
                cmdline: "/bin/demo".to_string(),
                cpu_valid: true,
                cpu_permyriad: 4_567,
                ..BasicInfo::default()
            },
            memory_pressure: MemoryPressure {
                rss_kb: Some(2048),
                vsz_kb: Some(8192),
                ..MemoryPressure::default()
            },
            thread_count: 2,
            extended: true,
            ..Snapshot::default()
        };
        snapshot.system.cpu.available = true;
        snapshot.system.cpu.usage = Some(crate::system::CpuUsage {
            busy: 4_500,
            user: 3_000,
            system: 1_500,
            ..Default::default()
        });
        snapshot.system.memory.available = true;
        snapshot.system.memory.total_kb = Some(16_000_000);
        snapshot.system.memory.available_kb = Some(8_000_000);
        snapshot.fd_inventory = FdInventory {
            available: true,
            complete: true,
            total: 12,
            counts: crate::fd::FdCounts {
                total: 12,
                files: 8,
                sockets: 2,
                pipes: 2,
                ..Default::default()
            },
            entries: vec![crate::fd::FdEntry {
                fd: 0,
                kind: crate::fd::FdKind::File,
                target: "/tmp/demo.log".to_string(),
                flag_text: "rdwr".to_string(),
                ..Default::default()
            }],
            nofile: NoFileLimit { soft: LimitValue::Value(1024), hard: LimitValue::Value(1024) },
            ..Default::default()
        };
        snapshot.view = View::Overview;
        let _ = view;
        snapshot
    }

    #[test]
    fn all_xray_views_are_bounded_at_supported_widths() {
        for view in [XrayView::Insights, XrayView::System, XrayView::Files, XrayView::Timeline] {
            let snapshot = snapshot(view);
            let state = XrayState { active: true, view, ..XrayState::default() };
            for width in [24, 48, 80, 132, 180] {
                let rendered = render(&snapshot, &[&snapshot], &state, width, 0, 1, None);
                for line in rendered.lines() {
                    let plain = ui::strip_ansi(line);
                    assert!(
                        util::display_width(&plain) <= width,
                        "{view:?} width {width} overflowed: {plain}"
                    );
                }
            }
        }
    }

    #[test]
    fn unavailable_descriptor_inventory_never_uses_zero_or_fake_counts() {
        let mut snapshot = snapshot(XrayView::Files);
        snapshot.fd_inventory = FdInventory {
            available: false,
            complete: false,
            total: 99,
            counts: crate::fd::FdCounts { files: 88, ..Default::default() },
            error: Some("permission denied".to_string()),
            ..Default::default()
        };
        let cards = fd_cards(&snapshot.fd_inventory, 120)
            .iter()
            .map(|line| ui::strip_ansi(&line.render()))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(cards.contains("N/A"));
        assert!(cards.contains("descriptor scan unavailable"));
        assert!(!cards.contains("99"));
        assert!(!cards.contains("88 regular files"));
        assert!(!cards.contains('▰'));

        let table = fd_table(&snapshot.fd_inventory, 24)
            .iter()
            .map(|line| ui::strip_ansi(&line.render()))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(table.contains("N/A"));
    }

    #[test]
    fn fd_table_compacts_to_keep_kind_and_target_at_narrow_widths() {
        let mut snapshot = snapshot(XrayView::Files);
        snapshot.fd_inventory.entries = vec![
            crate::fd::FdEntry {
                fd: 7,
                kind: crate::fd::FdKind::Socket,
                target: "socket:[4242]".to_string(),
                ..Default::default()
            },
            crate::fd::FdEntry {
                fd: 12,
                kind: crate::fd::FdKind::File,
                target: "/tmp/demo.log".to_string(),
                ..Default::default()
            },
        ];
        for width in [24, 32, 48] {
            let lines = fd_table(&snapshot.fd_inventory, width);
            assert!(lines.iter().all(|line| line.width() <= width));
            let rendered = lines
                .iter()
                .map(|line| ui::strip_ansi(&line.render()))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(rendered.contains("TARGET"), "width {width}:\n{rendered}");
            assert!(!rendered.contains("INODE"), "width {width}:\n{rendered}");
            assert!(rendered.contains("/tmp"), "width {width}:\n{rendered}");
        }
    }

    #[test]
    fn fd_limit_gauge_stays_inside_metric_cards() {
        let inventory = snapshot(XrayView::Files).fd_inventory;
        for width in [48, 80, 132, 180] {
            let lines = fd_cards(&inventory, width);
            assert!(
                lines.iter().any(|line| ui::strip_ansi(&line.render()).contains('▰')),
                "fd gauge missing at width {width}"
            );
            assert!(lines.iter().all(|line| line.width() <= width));
        }
    }

    #[test]
    fn trend_charts_use_multiple_rows_with_first_row_labels() {
        let values = (0..12).map(|value| Some(value * 500)).collect::<Vec<_>>();
        let lines = trend_lines("CPU      ", &values, 5_500, 24, Tone::Accent, "unavailable");
        assert_eq!(lines.len(), TIMELINE_CHART_HEIGHT);
        assert!(lines.iter().all(|line| line.width() <= 33));
        let rendered = lines.iter().map(|line| ui::strip_ansi(&line.render())).collect::<Vec<_>>();
        assert!(rendered[0].starts_with("CPU"));
        assert!(rendered.iter().skip(1).all(|row| !row.contains("CPU")));
        assert!(rendered
            .iter()
            .take(TIMELINE_CHART_HEIGHT - 1)
            .any(|row| { row.chars().any(|symbol| symbol != ' ') }));
    }

    #[test]
    fn xray_views_include_expected_content() {
        let snapshot = snapshot(XrayView::Insights);
        for (view, expected) in [
            (XrayView::Insights, "Health overview"),
            (XrayView::System, "CPU cores"),
            (XrayView::Files, "File descriptors"),
            (XrayView::Timeline, "History workspace"),
        ] {
            let state = XrayState { active: true, view, ..XrayState::default() };
            let rendered =
                ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 120, 0, 1, None));
            assert!(rendered.contains(expected), "missing {expected}:\n{rendered}");
            if view == XrayView::Timeline {
                assert!(rendered.contains("Event timeline"), "{rendered}");
                assert!(rendered.contains(":compare N"), "{rendered}");
            }
        }
    }

    #[test]
    fn system_source_errors_are_visible_and_escaped() {
        let mut snapshot = snapshot(XrayView::System);
        snapshot.system.errors = vec![
            crate::system::SourceError {
                source: "stat".to_string(),
                message: "bad \u{1b}[31mdata".to_string(),
            },
            crate::system::SourceError {
                source: "meminfo".to_string(),
                message: "permission denied".to_string(),
            },
        ];
        let state = XrayState { active: true, view: XrayView::System, ..XrayState::default() };
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 100, 0, 1, None));
        assert!(rendered.contains("Source notes"));
        assert!(rendered.contains("stat:"));
        assert!(rendered.contains("meminfo:"));
        assert!(rendered.contains("permission denied"));
        assert!(rendered.contains("\\u{1b}"));
        assert!(!rendered.contains('\u{1b}'));
    }

    #[test]
    fn narrow_xray_chrome_preserves_stale_mode_and_navigation() {
        let snapshot = snapshot(XrayView::Insights);
        let state = XrayState { active: true, ..XrayState::default() };
        for width in [24, 48, 59] {
            let rendered = ui::strip_ansi(&render(
                &snapshot,
                &[&snapshot],
                &state,
                width,
                0,
                1,
                Some("capture failed"),
            ));
            for line in rendered.lines() {
                assert!(util::display_width(line) <= width, "width {width} overflowed: {line:?}");
            }
            assert!(rendered.contains("STALE"), "width {width}:\n{rendered}");
            assert!(rendered.contains("x classic"), "width {width}:\n{rendered}");
            assert!(rendered.contains("? help"), "width {width}:\n{rendered}");
            assert!(rendered.contains("q quit"), "width {width}:\n{rendered}");
        }
    }

    #[test]
    fn command_prompt_tracks_the_active_input_tail() {
        let snapshot = snapshot(XrayView::Insights);
        let input = format!("{}needle", "x".repeat(300));
        let state = XrayState {
            active: true,
            command_open: true,
            command_cursor: input.len(),
            command_input: input,
            ..XrayState::default()
        };
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 32, 0, 1, None));
        assert!(rendered.contains("needle"), "{rendered}");
        assert!(!rendered.contains(&"x".repeat(50)), "{rendered}");
    }

    #[test]
    fn command_parser_covers_navigation_and_actions() {
        assert_eq!(parse_command("system"), CommandAction::Xray(XrayView::System));
        assert_eq!(parse_command(":fd"), CommandAction::Xray(XrayView::Files));
        assert_eq!(parse_command("classic memory"), CommandAction::Classic(View::Memory));
        assert_eq!(parse_command("pin"), CommandAction::ToggleBaseline);
        assert_eq!(parse_command("compare 12"), CommandAction::CompareAt(12));
        assert_eq!(parse_command("compare nope"), CommandAction::None);
        assert_eq!(parse_command("theme"), CommandAction::SetTheme(None));
        assert_eq!(parse_command("theme light"), CommandAction::SetTheme(Some(Theme::Light)));
        assert_eq!(parse_command("ascii on"), CommandAction::SetAscii(Some(true)));
        assert_eq!(parse_command("ascii off"), CommandAction::SetAscii(Some(false)));
        assert_eq!(parse_command("ascii"), CommandAction::SetAscii(None));
        assert_eq!(parse_command("unknown"), CommandAction::None);
    }

    #[test]
    fn help_and_command_palette_are_rendered() {
        let snapshot = snapshot(XrayView::Insights);
        let state = XrayState {
            active: true,
            help_open: true,
            command_open: true,
            command_input: "sys".to_string(),
            command_cursor: 3,
            ..XrayState::default()
        };
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 100, 0, 1, None));
        assert!(rendered.contains("Keyboard"));
        assert!(rendered.contains("Command palette"));
        assert!(rendered.contains("thread-sort"));
        assert!(rendered.contains(":sys"));
    }

    #[test]
    fn baseline_toggle_and_comparison_are_explicit() {
        let snapshot = snapshot(XrayView::Timeline);
        let mut state =
            XrayState { active: true, view: XrayView::Timeline, ..XrayState::default() };
        state.toggle_baseline(&snapshot);
        assert!(state.baseline.is_some());
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 110, 0, 1, None));
        assert!(rendered.contains("Pinned comparison"));
        state.toggle_baseline(&snapshot);
        assert!(state.baseline.is_none());
    }

    #[test]
    fn wrap_does_not_split_utf8_or_overflow() {
        let lines = wrap("alpha βeta γamma delta", 8);
        assert!(lines.iter().all(|line| util::display_width(line) <= 8));
        assert!(lines.join(" ").contains('β'));
        let narrow = wrap("界界", 1);
        assert!(narrow.iter().all(|line| util::display_width(line) <= 1));
        assert_eq!(narrow, vec!["?", "?"]);
    }
    #[test]
    fn history_header_separates_time_and_data_status() {
        let snapshot = snapshot(XrayView::Insights);
        let state = XrayState::default();
        let (header, body) =
            render_parts(&snapshot, &[&snapshot], &state, 140, 1, 3, Some("procfs read failed"));
        let header = ui::strip_ansi(&header);
        let body = ui::strip_ansi(&body);
        assert!(header.contains("HISTORY"));
        assert!(header.contains("STALE"));
        assert!(header.contains("Time: HISTORY"));
        assert!(header.contains("Data: STALE"));
        assert!(header.contains("Viewing historical snapshot 2/3"));
        assert!(!body.contains("PROC PRISM - X-RAY"));
    }

    #[test]
    fn insights_prioritize_findings_before_dense_memory_details() {
        let snapshot = snapshot(XrayView::Insights);
        let state = XrayState::default();
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], &state, 120, 0, 1, None));
        let findings = rendered.find("Findings").expect("findings heading");
        let current_sample = rendered.find("Current sample").expect("sample heading");
        let memory = rendered.find("Process memory").expect("memory heading");
        assert!(findings < current_sample);
        assert!(current_sample < memory);
    }

    #[test]
    fn command_parser_covers_table_sorting_and_filters() {
        assert_eq!(
            parse_command("socket-sort rx"),
            CommandAction::SocketSort(Some(SocketSort::Rx))
        );
        assert_eq!(parse_command("socket-sort invalid"), CommandAction::None);
        assert_eq!(parse_command("socket-sort"), CommandAction::SocketSort(None));
        assert_eq!(
            parse_command("thread-filter worker pool"),
            CommandAction::ThreadFilter("worker pool".to_string())
        );
        assert_eq!(parse_command("thread-filter"), CommandAction::ThreadFilter(String::new()));
        assert!(command_suggestions("socket-")
            .iter()
            .any(|(name, _)| name.starts_with("socket-sort")));
    }

    #[test]
    fn command_cursor_editing_is_utf8_safe() {
        let mut state = XrayState::default();
        state.open_command("cpu界");
        assert_eq!(state.command_cursor, "cpu界".len());
        state.command_backspace();
        assert_eq!(state.command_input, "cpu");
        state.command_insert('界');
        state.command_left();
        state.command_insert('x');
        assert_eq!(state.command_input, "cpux界");
        state.command_delete();
        assert_eq!(state.command_input, "cpux");
        state.command_home();
        state.command_delete();
        assert_eq!(state.command_input, "pux");
        state.command_end();
        assert_eq!(state.command_cursor, state.command_input.len());
    }

    #[test]
    fn baseline_banner_compares_only_the_same_process_instance() {
        let mut current = snapshot(XrayView::Timeline);
        current.basic.start_time_ticks = 42;
        current.basic.cpu_permyriad = 2_500;
        current.memory_pressure.rss_kb = Some(4_096);
        let mut baseline = current.clone();
        baseline.basic.cpu_permyriad = 1_000;
        baseline.memory_pressure.rss_kb = Some(1_024);
        baseline.capture_finished_at = "11:59:59".to_string();
        let same = baseline_banner(&current, &baseline, 120)
            .iter()
            .map(|line| ui::strip_ansi(&line.render()))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(same.contains("Baseline 11:59:59"), "{same}");
        assert!(same.contains("ΔCPU +15.00%"), "{same}");
        assert!(same.contains("ΔRSS +3072 KiB"), "{same}");

        baseline.basic.start_time_ticks += 1;
        let different = baseline_banner(&current, &baseline, 120)
            .iter()
            .map(|line| ui::strip_ansi(&line.render()))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(different.contains("different process instance"), "{different}");
        assert!(!different.contains("ΔCPU"), "{different}");
    }
}
