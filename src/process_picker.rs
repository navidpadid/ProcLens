use crate::collector::CpuTracker;
use crate::config::proc_root;
use crate::procfs::{self, ProcessSummary};
use crate::tui;
use crate::ui::{self, Line, Style, Tone};
use crate::util;
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, Instant};

const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

pub type ProcessIdentity = (u32, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Cpu,
    Rss,
    Pid,
    Name,
}

impl SortMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Cpu => Self::Rss,
            Self::Rss => Self::Pid,
            Self::Pid => Self::Name,
            Self::Name => Self::Cpu,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Rss => "RSS",
            Self::Pid => "PID",
            Self::Name => "Name",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessChoice {
    pub pid: u32,
    pub start_time_ticks: u64,
}

impl From<&ProcessSummary> for ProcessChoice {
    fn from(summary: &ProcessSummary) -> Self {
        Self { pid: summary.pid, start_time_ticks: summary.start_time_ticks }
    }
}

impl From<&PickerRow> for ProcessChoice {
    fn from(row: &PickerRow) -> Self {
        Self::from(&row.summary)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerOutcome {
    Selected(ProcessChoice),
    ManualPid,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRow {
    pub summary: ProcessSummary,
    pub cpu_permyriad: Option<u32>,
    pub cpu_lifetime_average: bool,
}

impl PickerRow {
    pub fn identity(&self) -> ProcessIdentity {
        (self.summary.pid, self.summary.start_time_ticks)
    }
}

#[derive(Debug, Clone)]
pub struct PickerState {
    rows: Vec<PickerRow>,
    filtered: Vec<usize>,
    filter: String,
    sort: SortMode,
    selected: Option<ProcessIdentity>,
    scroll: usize,
    page_rows: usize,
    skipped_processes: usize,
    cpu_lifetime_average: bool,
}

impl Default for PickerState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            filtered: Vec::new(),
            filter: String::new(),
            sort: SortMode::Cpu,
            selected: None,
            scroll: 0,
            page_rows: 1,
            skipped_processes: 0,
            cpu_lifetime_average: false,
        }
    }
}

impl PickerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(&self) -> &[PickerRow] {
        &self.rows
    }

    pub fn filtered(&self) -> &[usize] {
        &self.filtered
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn sort(&self) -> SortMode {
        self.sort
    }

    pub fn selected(&self) -> Option<ProcessIdentity> {
        self.selected
    }

    pub fn selected_row(&self) -> Option<&PickerRow> {
        let index = *self.filtered.get(self.selected_position()?)?;
        self.rows.get(index)
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn page_rows(&self) -> usize {
        self.page_rows
    }

    pub fn skipped_processes(&self) -> usize {
        self.skipped_processes
    }

    pub fn cpu_lifetime_average(&self) -> bool {
        self.cpu_lifetime_average
    }

    pub fn set_skipped_processes(&mut self, skipped: usize) {
        self.skipped_processes = skipped;
    }

    pub fn set_page_rows(&mut self, rows: usize) {
        self.page_rows = rows.max(1);
        self.ensure_selected_visible();
    }

    pub fn set_scroll(&mut self, scroll: usize) {
        self.scroll = scroll;
    }

    pub fn select_identity(&mut self, identity: ProcessIdentity) -> bool {
        let Some(position) =
            self.filtered.iter().position(|index| self.rows[*index].identity() == identity)
        else {
            return false;
        };
        self.selected = Some(identity);
        self.ensure_selected_visible();
        let _ = position;
        true
    }

    pub fn set_rows(&mut self, rows: Vec<ProcessSummary>) {
        let previous_selected = self.selected;
        let previous_position = self.selected_position();
        let previous_cpu: HashMap<ProcessIdentity, (Option<u32>, bool)> = self
            .rows
            .drain(..)
            .map(|row| (row.identity(), (row.cpu_permyriad, row.cpu_lifetime_average)))
            .collect();
        self.rows = rows
            .into_iter()
            .map(|summary| {
                let identity = (summary.pid, summary.start_time_ticks);
                let (cpu_permyriad, cpu_lifetime_average) =
                    previous_cpu.get(&identity).copied().unwrap_or((None, false));
                PickerRow { summary, cpu_permyriad, cpu_lifetime_average }
            })
            .collect();
        self.cpu_lifetime_average = self.rows.iter().any(|row| row.cpu_lifetime_average);
        self.refilter();
        self.restore_selection(previous_selected, previous_position);
    }

    pub fn set_cpu_permyriad(&mut self, identity: ProcessIdentity, cpu: Option<u32>) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.identity() == identity) {
            row.cpu_permyriad = cpu;
            row.cpu_lifetime_average = false;
        }
        self.cpu_lifetime_average = self.rows.iter().any(|row| row.cpu_lifetime_average);
        if self.sort == SortMode::Cpu {
            let previous_selected = self.selected;
            let previous_position = self.selected_position();
            self.refilter();
            self.restore_selection(previous_selected, previous_position);
        }
    }

    pub fn apply_cpu_samples(&mut self, samples: &HashMap<ProcessIdentity, (Option<u32>, bool)>) {
        let previous_selected = self.selected;
        let previous_position = self.selected_position();
        for row in &mut self.rows {
            let (cpu, lifetime_average) =
                samples.get(&row.identity()).copied().unwrap_or((None, false));
            row.cpu_permyriad = cpu;
            row.cpu_lifetime_average = lifetime_average;
        }
        self.cpu_lifetime_average = self.rows.iter().any(|row| row.cpu_lifetime_average);
        if self.sort == SortMode::Cpu {
            self.refilter();
            self.restore_selection(previous_selected, previous_position);
        }
    }

    pub fn set_filter(&mut self, filter: impl Into<String>) {
        let filter = filter.into();
        if self.filter == filter {
            return;
        }
        let previous_selected = self.selected;
        let previous_position = self.selected_position();
        self.filter = filter;
        self.refilter();
        self.restore_selection(previous_selected, previous_position);
    }

    pub fn cycle_sort(&mut self) {
        let previous_selected = self.selected;
        let previous_position = self.selected_position();
        self.sort = self.sort.cycle();
        self.refilter();
        self.restore_selection(previous_selected, previous_position);
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.selected = None;
            self.scroll = 0;
            return;
        }
        let current = self.selected_position().unwrap_or(0) as isize;
        let last = self.filtered.len().saturating_sub(1) as isize;
        let next = (current + delta).clamp(0, last) as usize;
        self.selected = Some(self.identity_at(next));
        self.ensure_selected_visible();
    }

    pub fn page_up(&mut self) {
        self.move_selection(-(self.page_rows as isize));
    }

    pub fn page_down(&mut self) {
        self.move_selection(self.page_rows as isize);
    }

    pub fn home(&mut self) {
        if !self.filtered.is_empty() {
            self.selected = Some(self.identity_at(0));
            self.ensure_selected_visible();
        }
    }

    pub fn end(&mut self) {
        if !self.filtered.is_empty() {
            self.selected = Some(self.identity_at(self.filtered.len() - 1));
            self.ensure_selected_visible();
        }
    }

    fn selected_position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.filtered.iter().position(|index| self.rows[*index].identity() == selected)
    }

    fn identity_at(&self, position: usize) -> ProcessIdentity {
        self.rows[self.filtered[position]].identity()
    }

    fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        self.filtered = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let matches = needle.is_empty()
                    || row.summary.pid.to_string().contains(&needle)
                    || row.summary.name.to_lowercase().contains(&needle)
                    || row.summary.cmdline.to_lowercase().contains(&needle);
                matches.then_some(index)
            })
            .collect();
        let rows = &self.rows;
        let sort = self.sort;
        self.filtered.sort_by(|left, right| compare_rows(&rows[*left], &rows[*right], sort));
    }

    fn restore_selection(
        &mut self,
        previous_selected: Option<ProcessIdentity>,
        previous_position: Option<usize>,
    ) {
        if self.filtered.is_empty() {
            self.selected = None;
            self.scroll = 0;
            return;
        }
        if let Some(selected) = previous_selected {
            let still_visible =
                self.filtered.iter().any(|index| self.rows[*index].identity() == selected);
            if still_visible {
                self.selected = Some(selected);
                self.ensure_selected_visible();
                return;
            }
        }
        let position = previous_position.unwrap_or(0).min(self.filtered.len() - 1);
        self.selected = Some(self.identity_at(position));
        self.ensure_selected_visible();
    }

    fn ensure_selected_visible(&mut self) {
        let Some(position) = self.selected_position() else {
            self.scroll = 0;
            return;
        };
        if position < self.scroll {
            self.scroll = position;
        } else if position >= self.scroll.saturating_add(self.page_rows) {
            self.scroll = position + 1 - self.page_rows;
        }
    }
}

fn compare_rows(left: &PickerRow, right: &PickerRow, sort: SortMode) -> Ordering {
    let ordering = match sort {
        SortMode::Cpu => right.cpu_permyriad.cmp(&left.cpu_permyriad),
        SortMode::Rss => match (left.summary.rss_kb, right.summary.rss_kb) {
            (Some(left), Some(right)) => right.cmp(&left),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
        SortMode::Pid => left.summary.pid.cmp(&right.summary.pid),
        SortMode::Name => left.summary.name.to_lowercase().cmp(&right.summary.name.to_lowercase()),
    };
    ordering
        .then_with(|| left.summary.pid.cmp(&right.summary.pid))
        .then_with(|| left.summary.start_time_ticks.cmp(&right.summary.start_time_ticks))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PickerAction {
    None,
    Redraw,
    Refresh,
    Exit(PickerOutcome),
}

fn format_cpu(cpu_permyriad: u32) -> String {
    format!("{}.{:02}%", cpu_permyriad / 100, cpu_permyriad % 100)
}

fn fit_width(text: &str, width: usize) -> String {
    crate::util::truncate_display_width(text, width)
}

fn display_command(summary: &ProcessSummary) -> String {
    let text = if summary.cmdline.trim().is_empty() { &summary.name } else { &summary.cmdline };
    util::terminal_safe(text)
}

#[derive(Debug, Clone, Copy)]
struct PickerLayout {
    uid: bool,
    cpu: bool,
    rss: bool,
    threads: bool,
}

fn picker_layout(width: usize) -> PickerLayout {
    match width {
        55.. => PickerLayout { uid: true, cpu: true, rss: true, threads: true },
        45..=54 => PickerLayout { uid: false, cpu: true, rss: true, threads: true },
        37..=44 => PickerLayout { uid: false, cpu: true, rss: true, threads: false },
        26..=36 => PickerLayout { uid: false, cpu: true, rss: false, threads: false },
        _ => PickerLayout { uid: false, cpu: false, rss: false, threads: false },
    }
}

fn column_header(layout: PickerLayout, sort: SortMode) -> String {
    let pid = if sort == SortMode::Pid { "PID ↑" } else { "PID" };
    let cpu = if sort == SortMode::Cpu { "CPU% ↓" } else { "CPU%" };
    let rss = if sort == SortMode::Rss { "RSS ↓" } else { "RSS" };
    let command = if sort == SortMode::Name { "COMMAND ↑" } else { "COMMAND" };
    let mut line = format!(" {:>7}", pid);
    if layout.uid {
        line.push_str(&format!(" {:>10}", "UID"));
    }
    if layout.cpu {
        line.push_str(&format!(" {:>7}", cpu));
    }
    if layout.rss {
        line.push_str(&format!(" {:>10}", rss));
    }
    if layout.threads {
        line.push_str(&format!(" {:>7}", "THREADS"));
    }
    line.push_str(&format!("  {command}"));
    line
}

fn format_process_row(layout: PickerLayout, row: &PickerRow, selected: bool) -> String {
    let marker = if selected { ">" } else { " " };
    let mut line = format!("{}{:>7}", marker, row.summary.pid);
    if layout.uid {
        let uid = row.summary.uid.map_or_else(|| "N/A".to_string(), |uid| uid.to_string());
        line.push_str(&format!(" {:>10}", uid));
    }
    if layout.cpu {
        let cpu = row.cpu_permyriad.map(format_cpu).unwrap_or_else(|| "N/A".to_string());
        line.push_str(&format!(" {:>7}", cpu));
    }
    if layout.rss {
        let rss = row
            .summary
            .rss_kb
            .map(|rss_kb| util::format_compact_size(rss_kb.saturating_mul(1024), None))
            .unwrap_or_else(|| "N/A".to_string());
        line.push_str(&format!(" {:>10}", rss));
    }
    if layout.threads {
        line.push_str(&format!(" {:>7}", row.summary.thread_count));
    }
    line.push_str("  ");
    line.push_str(&display_command(&row.summary));
    line
}

fn cpu_style(cpu_permyriad: Option<u32>) -> Style {
    match cpu_permyriad {
        None => Style::new().tone(Tone::Muted),
        Some(value) if value >= 8_000 => Style::new().tone(Tone::Danger).bold(),
        Some(value) if value >= 5_000 => Style::new().tone(Tone::Warning),
        Some(_) => Style::new().tone(Tone::Success),
    }
}

fn process_row_line(layout: PickerLayout, row: &PickerRow) -> Line {
    let mut line = Line::new()
        .styled(format!(" {:>7}", row.summary.pid), Style::new().tone(Tone::Info).bold());
    if layout.uid {
        let uid = row.summary.uid.map_or_else(|| "N/A".to_string(), |uid| uid.to_string());
        line = line.styled(format!(" {:>10}", uid), Style::new().tone(Tone::Muted));
    }
    if layout.cpu {
        let cpu = row.cpu_permyriad.map(format_cpu).unwrap_or_else(|| "N/A".to_string());
        line = line.styled(format!(" {:>7}", cpu), cpu_style(row.cpu_permyriad));
    }
    if layout.rss {
        let rss = row
            .summary
            .rss_kb
            .map(|rss_kb| util::format_compact_size(rss_kb.saturating_mul(1024), None))
            .unwrap_or_else(|| "N/A".to_string());
        line = line.styled(format!(" {:>10}", rss), Style::new().tone(Tone::Info));
    }
    if layout.threads {
        line = line
            .styled(format!(" {:>7}", row.summary.thread_count), Style::new().tone(Tone::Subtext));
    }
    line.styled(format!("  {}", display_command(&row.summary)), Style::new().tone(Tone::Plain))
}

fn render_picker(
    state: &PickerState,
    editing_filter: bool,
    width: usize,
    scan_error: Option<&str>,
) -> (String, String) {
    let width = width.max(1);
    let (status, status_tone) = if scan_error.is_some() {
        if state.rows().is_empty() {
            ("● SCAN FAILED", Tone::Danger)
        } else {
            ("● STALE", Tone::Warning)
        }
    } else if state.skipped_processes() > 0 {
        ("● PARTIAL", Tone::Warning)
    } else {
        ("● AUTO 5s", Tone::Success)
    };
    let mut header =
        vec![ui::top_bar_with_status("PROC PRISM - SELECT PROCESS", status, status_tone, width)
            .render()];

    let filter = util::terminal_safe(state.filter());
    let filter = if editing_filter { format!("{filter}_") } else { filter };
    let sort = Line::new()
        .styled("Sort: ", Style::new().tone(Tone::Muted))
        .styled(state.sort().label(), Style::new().tone(Tone::Accent).bold());
    let available = width.saturating_sub(4).max(1);
    let filter_label_width = util::display_width("Filter: []");
    let side_by_side = available >= sort.width() + 1 + filter_label_width + 8;
    let filter_capacity = if side_by_side {
        available.saturating_sub(sort.width() + 1 + filter_label_width)
    } else {
        available.saturating_sub(filter_label_width)
    }
    .max(1);
    let filter = util::tail_display_width(&filter, filter_capacity);
    let filter_line = Line::new().styled("Filter: ", Style::new().tone(Tone::Muted)).styled(
        format!("[{filter}]"),
        Style::new().tone(if editing_filter { Tone::Warning } else { Tone::Plain }),
    );
    let mut panel_content = Vec::new();
    if side_by_side {
        panel_content.push(ui::split(filter_line, sort, available));
    } else {
        panel_content.push(filter_line.truncate(available));
        panel_content.push(sort.truncate(available));
    }
    let layout = picker_layout(width);
    let column_line = Line::new()
        .styled(column_header(layout, state.sort()), Style::new().tone(Tone::Warning).bold())
        .truncate(width.saturating_sub(4).max(1));
    if state.cpu_lifetime_average() {
        panel_content.push(Line::new().styled("● ", Style::new().tone(Tone::Warning)).styled(
            "CPU values are lifetime averages until the next refresh",
            Style::new().tone(Tone::Warning),
        ));
    }
    panel_content.push(column_line);
    let refresh = if editing_filter {
        "filter editing"
    } else if scan_error.is_some() {
        "retry in 5s"
    } else {
        "5s refresh"
    };
    let panel_right =
        format!("{} of {} processes  •  {refresh}", state.filtered().len(), state.rows().len());
    let filter_panel =
        ui::panel_with_right("PROCESS EXPLORER", &panel_right, &panel_content, width);
    header.extend(filter_panel.iter().map(Line::render));
    let help = if editing_filter {
        if width < 36 {
            ui::key_hints(&[("Enter", "apply"), ("Esc", "stop")], width)
        } else {
            Line::new()
                .styled("Type to filter  ", Style::new().tone(Tone::Muted))
                .append(ui::key_hints(
                    &[("Backspace", "delete"), ("Enter", "apply"), ("Esc", "stop editing")],
                    width,
                ))
                .truncate(width)
        }
    } else if width < 36 {
        ui::key_hints(&[("Enter", "sel"), ("m", "PID"), ("q", "quit"), ("↑/↓", "move")], width)
    } else if width < 70 {
        ui::key_hints(
            &[
                ("Enter", "select"),
                ("m", "PID"),
                ("q", "quit"),
                ("↑/↓", "move"),
                ("/", "filter"),
                ("r", "retry"),
            ],
            width,
        )
    } else {
        ui::key_hints(
            &[
                ("q/Esc", "cancel"),
                ("Enter", "select"),
                ("m", "PID"),
                ("Up/Down", "move"),
                ("/", "filter"),
                ("s", "sort"),
                ("r", "refresh"),
            ],
            width,
        )
    };
    header.push(help.render());
    if let Some(error) = scan_error {
        let message = if state.rows().is_empty() {
            format!("error: {}", util::terminal_safe(error))
        } else {
            format!(
                "error: {} · showing {} retained process rows; press r to retry",
                util::terminal_safe(error),
                state.rows().len()
            )
        };
        for line in ui::wrap_text(&message, width) {
            header.push(Line::new().styled(line, Style::new().tone(Tone::Danger).bold()).render());
        }
    } else if state.skipped_processes() > 0 {
        let message = format!(
            "{} process entries could not be read · visible data may be incomplete",
            state.skipped_processes()
        );
        for line in ui::wrap_text(&message, width) {
            header.push(Line::new().styled(line, Style::new().tone(Tone::Warning)).render());
        }
    }

    let mut body = Vec::new();
    for index in state.filtered() {
        let Some(row) = state.rows().get(*index) else {
            continue;
        };
        let selected = state.selected() == Some(row.identity());
        if selected {
            let line = fit_width(&format_process_row(layout, row, true), width);
            body.push(ui::selected_row(line, width).render());
        } else {
            body.push(process_row_line(layout, row).truncate(width).render());
        }
    }
    if body.is_empty() {
        let message = if scan_error.is_some() {
            "No matching processes can be shown because the scan failed. Press r to retry, m for manual PID entry, or q to quit."
                .to_string()
        } else if !state.filter().is_empty() {
            format!(
                "No matching processes for filter \"{}\". Press / to edit it, Esc to clear it, or m for manual PID entry.",
                util::terminal_safe(state.filter())
            )
        } else {
            "No matching processes are visible. Press r to refresh, m for manual PID entry, or q to quit."
                .to_string()
        };
        for line in ui::wrap_text(&message, width.saturating_sub(2).max(1)) {
            body.push(Line::new().styled(line, Style::new().tone(Tone::Muted)).render());
        }
    }
    (header.join("\n"), body.join("\n"))
}

fn handle_key(state: &mut PickerState, editing_filter: &mut bool, key: KeyEvent) -> PickerAction {
    if key.kind == KeyEventKind::Release {
        return PickerAction::None;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let enter =
        key.code == KeyCode::Enter || (ctrl && matches!(key.code, KeyCode::Char('j' | 'm')));
    if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
        return PickerAction::Exit(PickerOutcome::Cancelled);
    }
    if (ctrl && !enter) || alt {
        return PickerAction::None;
    }

    if *editing_filter {
        if enter {
            *editing_filter = false;
            return PickerAction::Redraw;
        }
        return match key.code {
            KeyCode::Esc => {
                *editing_filter = false;
                PickerAction::Redraw
            }
            KeyCode::Backspace => {
                let mut filter = state.filter().to_string();
                if filter.pop().is_some() {
                    state.set_filter(filter);
                }
                PickerAction::Redraw
            }
            KeyCode::Char(ch) => {
                let mut filter = state.filter().to_string();
                if filter.chars().count() < 128 {
                    filter.push(ch);
                    state.set_filter(filter);
                }
                PickerAction::Redraw
            }
            _ => PickerAction::None,
        };
    }

    if enter {
        return state
            .selected_row()
            .map(|row| PickerAction::Exit(PickerOutcome::Selected(ProcessChoice::from(row))))
            .unwrap_or(PickerAction::None);
    }

    match key.code {
        KeyCode::Char('/') => {
            *editing_filter = true;
            PickerAction::Redraw
        }
        KeyCode::Char('q') => PickerAction::Exit(PickerOutcome::Cancelled),
        KeyCode::Esc => {
            if state.filter().is_empty() {
                PickerAction::Exit(PickerOutcome::Cancelled)
            } else {
                state.set_filter(String::new());
                PickerAction::Redraw
            }
        }
        KeyCode::Char('m') => PickerAction::Exit(PickerOutcome::ManualPid),
        KeyCode::Char('r') => PickerAction::Refresh,
        KeyCode::Char('s') => {
            state.cycle_sort();
            PickerAction::Redraw
        }
        KeyCode::Up | KeyCode::Char('k') => {
            state.move_selection(-1);
            PickerAction::Redraw
        }
        KeyCode::Down | KeyCode::Char('j') => {
            state.move_selection(1);
            PickerAction::Redraw
        }
        KeyCode::PageUp => {
            state.page_up();
            PickerAction::Redraw
        }
        KeyCode::PageDown => {
            state.page_down();
            PickerAction::Redraw
        }
        KeyCode::Home => {
            state.home();
            PickerAction::Redraw
        }
        KeyCode::End => {
            state.end();
            PickerAction::Redraw
        }
        _ => PickerAction::None,
    }
}

fn load_process_rows() -> Result<(Vec<ProcessSummary>, usize), String> {
    let pids = procfs::read_process_ids()
        .map_err(|error| format!("failed to scan {}: {error}", proc_root().display()))?;
    let mut rows = Vec::with_capacity(pids.len());
    let mut skipped = 0usize;
    for pid in pids {
        if let Some(summary) = procfs::read_process_summary(pid) {
            rows.push(summary);
        } else {
            skipped = skipped.saturating_add(1);
        }
    }
    Ok((rows, skipped))
}

fn refresh_processes(
    state: &mut PickerState,
    initial: Option<ProcessIdentity>,
    first_refresh: &mut bool,
    cpu_tracker: &mut CpuTracker,
    clk_tck: u64,
) -> Option<String> {
    match load_process_rows() {
        Ok((rows, skipped)) => {
            let now = Instant::now();
            let uptime = procfs::read_uptime_secs();
            let mut seen = HashSet::with_capacity(rows.len());
            let mut cpu_samples = HashMap::with_capacity(rows.len());
            for row in &rows {
                seen.insert(row.pid);
                let (value, valid) = cpu_tracker.sample_at(
                    row.pid,
                    row.cpu_ticks,
                    row.start_time_ticks,
                    clk_tck,
                    now,
                );
                let (cpu, lifetime_average) = if valid {
                    (Some(value.min(u32::MAX as u64) as u32), false)
                } else if let Some(lifetime) = uptime.map(|uptime| {
                    crate::collector::lifetime_cpu(
                        row.cpu_ticks,
                        0,
                        row.start_time_ticks,
                        clk_tck,
                        uptime,
                    )
                }) {
                    (Some(lifetime.min(u32::MAX as u64) as u32), true)
                } else {
                    (None, false)
                };
                cpu_samples.insert((row.pid, row.start_time_ticks), (cpu, lifetime_average));
            }
            cpu_tracker.retain(&seen);
            state.set_rows(rows);
            state.apply_cpu_samples(&cpu_samples);
            state.set_skipped_processes(skipped);
            if *first_refresh {
                if let Some(identity) = initial {
                    state.select_identity(identity);
                }
                *first_refresh = false;
            }
            None
        }
        Err(error) => Some(error),
    }
}

fn draw_picker(state: &mut PickerState, editing_filter: bool, scan_error: Option<&str>) {
    let (height, width) = tui::terminal_size().unwrap_or((24, 80));
    let (header, body) = render_picker(state, editing_filter, width, scan_error);
    let remaining = height.saturating_sub(header.lines().count());
    let body_lines = body.lines().count();
    let page_rows =
        if body_lines > remaining { remaining.saturating_sub(1).max(1) } else { remaining.max(1) };
    state.set_page_rows(page_rows);
    let mut scroll = state.scroll();
    let mut page_lines = page_rows;
    tui::draw_fixed_frame(&header, &body, &mut scroll, &mut page_lines);
    state.set_scroll(scroll);
    state.set_page_rows(page_lines);
}

fn drain_pending_events() {
    while matches!(event::poll(Duration::from_millis(0)), Ok(true)) {
        if event::read().is_err() {
            break;
        }
    }
}

fn exit_picker(outcome: PickerOutcome) -> Result<PickerOutcome> {
    if outcome != PickerOutcome::ManualPid {
        drain_pending_events();
    }
    Ok(outcome)
}

pub fn run_picker(initial: Option<ProcessIdentity>) -> Result<PickerOutcome> {
    let mut state = PickerState::new();
    let mut editing_filter = false;
    let mut first_refresh = true;
    let mut cpu_tracker = CpuTracker::default();
    let clk_tck = procfs::clk_tck();
    let mut scan_error =
        refresh_processes(&mut state, initial, &mut first_refresh, &mut cpu_tracker, clk_tck);
    let mut last_refresh = Instant::now();
    let mut dirty = true;

    loop {
        if crate::live::requested_termination_signal().is_some() {
            return exit_picker(PickerOutcome::Cancelled);
        }
        if last_refresh.elapsed() >= REFRESH_INTERVAL {
            scan_error = refresh_processes(
                &mut state,
                initial,
                &mut first_refresh,
                &mut cpu_tracker,
                clk_tck,
            );
            last_refresh = Instant::now();
            dirty = true;
        }
        if dirty {
            draw_picker(&mut state, editing_filter, scan_error.as_deref());
            dirty = false;
        }
        let timeout =
            REFRESH_INTERVAL.saturating_sub(last_refresh.elapsed()).min(Duration::from_millis(250));
        match event::poll(timeout) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
        let event = match event::read() {
            Ok(event) => event,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        match event {
            Event::Key(key) => match handle_key(&mut state, &mut editing_filter, key) {
                PickerAction::None => {}
                PickerAction::Redraw => dirty = true,
                PickerAction::Refresh => {
                    scan_error = refresh_processes(
                        &mut state,
                        initial,
                        &mut first_refresh,
                        &mut cpu_tracker,
                        clk_tck,
                    );
                    last_refresh = Instant::now();
                    dirty = true;
                }
                PickerAction::Exit(outcome) => return exit_picker(outcome),
            },
            Event::Resize(_, _) => dirty = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn summary(pid: u32, start: u64, name: &str, cmdline: &str, rss_kb: u64) -> ProcessSummary {
        ProcessSummary {
            pid,
            uid: Some(1000),
            start_time_ticks: start,
            name: name.to_string(),
            cmdline: cmdline.to_string(),
            rss_kb: Some(rss_kb),
            thread_count: 1,
            cpu_ticks: 0,
        }
    }

    fn identities(state: &PickerState) -> Vec<u32> {
        state.filtered().iter().map(|index| state.rows()[*index].summary.pid).collect()
    }

    #[test]
    fn automatic_refresh_interval_is_five_seconds() {
        assert_eq!(REFRESH_INTERVAL, Duration::from_secs(5));
    }

    #[test]
    fn filter_is_case_insensitive_and_matches_pid_name_and_command() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(12, 1, "Alpha", "/usr/bin/alpha --serve", 20),
            summary(34, 1, "beta", "/usr/bin/beta", 10),
            summary(56, 1, "alphabet", "/opt/gamma", 30),
        ]);
        assert_eq!(identities(&state), vec![12, 34, 56]);

        state.set_filter("ALPHA");
        assert_eq!(identities(&state), vec![12, 56]);
        state.set_filter("gamma");
        assert_eq!(identities(&state), vec![56]);
        state.set_filter("34");
        assert_eq!(identities(&state), vec![34]);
        assert_eq!(state.selected_row().unwrap().summary.pid, 34);
    }

    #[test]
    fn sorting_is_deterministic_and_missing_cpu_is_last() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(2, 1, "beta", "", 10),
            summary(1, 1, "Alpha", "", 30),
            summary(3, 1, "alphabet", "", 20),
        ]);
        state.set_cpu_permyriad((2, 1), Some(5_000));
        state.set_cpu_permyriad((1, 1), Some(5_000));
        assert_eq!(identities(&state), vec![1, 2, 3]);
        assert_eq!(state.sort(), SortMode::Cpu);

        state.cycle_sort();
        assert_eq!(state.sort(), SortMode::Rss);
        assert_eq!(identities(&state), vec![1, 3, 2]);
        state.cycle_sort();
        assert_eq!(state.sort(), SortMode::Pid);
        assert_eq!(identities(&state), vec![1, 2, 3]);
        state.cycle_sort();
        assert_eq!(state.sort(), SortMode::Name);
        assert_eq!(identities(&state), vec![1, 3, 2]);
        assert_eq!(state.sort().label(), "Name");
        assert_eq!(state.sort().cycle(), SortMode::Cpu);
    }

    #[test]
    fn selection_survives_refresh_and_filter_by_identity() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(1, 10, "one", "", 10),
            summary(2, 20, "two", "", 20),
            summary(3, 30, "three", "", 30),
        ]);
        state.move_selection(1);
        assert_eq!(state.selected(), Some((2, 20)));

        state.set_rows(vec![
            summary(3, 30, "three", "", 31),
            summary(2, 20, "two", "", 21),
            summary(1, 10, "one", "", 11),
        ]);
        assert_eq!(state.selected(), Some((2, 20)));

        state.set_filter("three");
        assert_eq!(state.selected(), Some((3, 30)));
        state.set_filter("");
        assert_eq!(state.selected(), Some((3, 30)));
    }

    #[test]
    fn disappeared_selection_uses_nearest_sorted_position() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(1, 10, "one", "", 10),
            summary(2, 20, "two", "", 20),
            summary(3, 30, "three", "", 30),
        ]);
        state.move_selection(1);
        assert_eq!(state.selected(), Some((2, 20)));
        state.set_rows(vec![summary(1, 10, "one", "", 10), summary(3, 30, "three", "", 30)]);
        assert_eq!(state.selected(), Some((3, 30)));

        state.set_rows(vec![]);
        assert_eq!(state.selected(), None);
        assert_eq!(state.scroll(), 0);
    }

    #[test]
    fn pid_reuse_does_not_preserve_old_identity() {
        let mut state = PickerState::new();
        state.set_rows(vec![summary(7, 100, "old", "", 1), summary(8, 200, "other", "", 2)]);
        assert_eq!(state.selected(), Some((7, 100)));
        state.set_rows(vec![summary(7, 999, "new", "", 1), summary(8, 200, "other", "", 2)]);
        assert_eq!(state.selected(), Some((7, 999)));
    }

    #[test]
    fn paging_and_scroll_keep_selection_visible() {
        let mut state = PickerState::new();
        state.set_rows((1..=5).map(|pid| summary(pid, pid as u64, "p", "", pid as u64)).collect());
        state.set_page_rows(2);
        assert_eq!(state.selected(), Some((1, 1)));
        assert_eq!(state.scroll(), 0);

        state.page_down();
        assert_eq!(state.selected(), Some((3, 3)));
        assert_eq!(state.scroll(), 1);
        state.page_down();
        assert_eq!(state.selected(), Some((5, 5)));
        assert_eq!(state.scroll(), 3);
        state.page_down();
        assert_eq!(state.selected(), Some((5, 5)));

        state.home();
        assert_eq!(state.selected(), Some((1, 1)));
        assert_eq!(state.scroll(), 0);
        state.end();
        assert_eq!(state.selected(), Some((5, 5)));
        assert_eq!(state.scroll(), 3);
        state.page_up();
        assert_eq!(state.selected(), Some((3, 3)));
        assert_eq!(state.scroll(), 2);
    }

    #[test]
    fn cpu_updates_keep_selection_when_resorting() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(1, 1, "one", "", 1),
            summary(2, 1, "two", "", 2),
            summary(3, 1, "three", "", 3),
        ]);
        state.move_selection(2);
        assert_eq!(state.selected(), Some((3, 1)));
        state.set_cpu_permyriad((3, 1), Some(100));
        state.set_cpu_permyriad((1, 1), Some(900));
        state.set_cpu_permyriad((2, 1), Some(500));
        assert_eq!(identities(&state), vec![1, 2, 3]);
        assert_eq!(state.selected(), Some((3, 1)));
        state.set_cpu_permyriad((3, 1), None);
        assert_eq!(identities(&state), vec![1, 2, 3]);
        assert_eq!(state.selected(), Some((3, 1)));
    }
    #[test]
    fn refresh_populates_cpu_and_prunes_disappeared_processes() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("123")).unwrap();
        let write_stat = |utime: u64| {
            let stat = format!(
                "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 {utime} 20 0 0 20 0 1 0 12345"
            );
            fs::write(root.join("123/stat"), stat).unwrap();
        };
        write_stat(10);
        fs::write(root.join("123/status"), "Name:\tmy proc\nVmRSS:\t1024 kB\n").unwrap();
        fs::write(root.join("123/cmdline"), "/usr/bin/foo\0").unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", root);

        let mut state = PickerState::new();
        let mut tracker = CpuTracker::default();
        let mut first_refresh = true;
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        assert_eq!(state.rows().len(), 1);
        assert_eq!(state.rows()[0].cpu_permyriad, None);

        write_stat(110);
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        assert!(state.rows()[0].cpu_permyriad.is_some());

        fs::write(root.join("uptime"), "1000.00 0.00\n").unwrap();
        let mut fallback_state = PickerState::new();
        let mut fallback_tracker = CpuTracker::default();
        let mut fallback_first_refresh = true;
        assert!(refresh_processes(
            &mut fallback_state,
            None,
            &mut fallback_first_refresh,
            &mut fallback_tracker,
            100,
        )
        .is_none());
        assert!(fallback_state.rows()[0].cpu_permyriad.is_some());
        assert!(fallback_state.rows()[0].cpu_lifetime_average);
        assert!(fallback_state.cpu_lifetime_average());
        let (fallback_header, _) = render_picker(&fallback_state, false, 80, None);
        assert!(fallback_header.contains("CPU values are lifetime averages"));

        write_stat(210);
        std::thread::sleep(Duration::from_millis(5));
        assert!(refresh_processes(
            &mut fallback_state,
            None,
            &mut fallback_first_refresh,
            &mut fallback_tracker,
            100,
        )
        .is_none());
        assert!(!fallback_state.rows()[0].cpu_lifetime_average);
        assert!(!fallback_state.cpu_lifetime_average());

        fs::remove_dir_all(root.join("123")).unwrap();
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        assert!(state.rows().is_empty());
        assert!(tracker.is_empty());
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn scan_failure_preserves_rows_selection_scroll_and_cpu() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("proc");
        let write_process = |pid: u32| {
            let process_dir = root.join(pid.to_string());
            fs::create_dir_all(&process_dir).unwrap();
            fs::write(
                process_dir.join("stat"),
                format!(
                    "{pid} (p{pid}) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345"
                ),
            )
            .unwrap();
            fs::write(
                process_dir.join("status"),
                "Name:\tp\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t1024 kB\n",
            )
            .unwrap();
            fs::write(process_dir.join("cmdline"), format!("/bin/p{pid}\0")).unwrap();
        };
        write_process(123);
        write_process(456);
        std::env::set_var("PROCPRISM_PROC_DIR", &root);

        let mut state = PickerState::new();
        let mut tracker = CpuTracker::default();
        let mut first_refresh = true;
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        state.set_page_rows(1);
        state.move_selection(1);
        assert_eq!(state.selected(), Some((456, 12345)));
        assert_eq!(state.scroll(), 1);
        state.set_skipped_processes(3);
        let rows_before = state.rows().to_vec();

        std::env::set_var("PROCPRISM_PROC_DIR", dir.path().join("missing"));
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_some()
        );
        assert_eq!(state.rows(), rows_before.as_slice());
        assert_eq!(state.selected(), Some((456, 12345)));
        assert_eq!(state.scroll(), 1);
        assert_eq!(state.skipped_processes(), 3);

        fs::remove_dir_all(root.join("456")).unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", &root);
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert_eq!(state.rows().len(), 1);
        assert_eq!(state.selected(), Some((123, 12345)));
        assert_eq!(state.skipped_processes(), 0);
    }

    #[test]
    fn stress_scan_handles_thousands_of_processes() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        for pid in 1..=2000u32 {
            let process_dir = root.join(pid.to_string());
            fs::create_dir(&process_dir).unwrap();
            fs::write(
                process_dir.join("stat"),
                format!("{pid} (p) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345"),
            )
            .unwrap();
            fs::write(process_dir.join("status"), "Name:\tp\nVmRSS:\t1 kB\n").unwrap();
        }
        std::env::set_var("PROCPRISM_PROC_DIR", root);

        let mut state = PickerState::new();
        let mut tracker = CpuTracker::default();
        let mut first_refresh = true;
        assert!(
            refresh_processes(&mut state, None, &mut first_refresh, &mut tracker, 100).is_none()
        );
        assert_eq!(state.rows().len(), 2000);
        assert_eq!(state.filtered().len(), 2000);
        assert_eq!(state.selected(), Some((1, 12345)));
        std::env::remove_var("PROCPRISM_PROC_DIR");
    }

    #[test]
    fn initial_selection_retries_after_scan_failure() {
        let _guard = crate::config::TEST_ENV_LOCK.lock().unwrap();
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("missing");
        std::env::set_var("PROCPRISM_PROC_DIR", &missing);
        let mut state = PickerState::new();
        let mut tracker = CpuTracker::default();
        let mut first_refresh = true;
        let identity = (123, 12345);
        assert!(refresh_processes(
            &mut state,
            Some(identity),
            &mut first_refresh,
            &mut tracker,
            100
        )
        .is_some());
        assert!(first_refresh);

        let root = dir.path().join("proc");
        fs::create_dir_all(root.join("123")).unwrap();
        fs::write(
            root.join("123/stat"),
            "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345",
        )
        .unwrap();
        fs::write(
            root.join("123/status"),
            "Name:\tmy proc\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t1024 kB\n",
        )
        .unwrap();
        fs::write(root.join("123/cmdline"), "/usr/bin/foo\0").unwrap();
        std::env::set_var("PROCPRISM_PROC_DIR", &root);

        assert!(refresh_processes(
            &mut state,
            Some(identity),
            &mut first_refresh,
            &mut tracker,
            100
        )
        .is_none());
        std::env::remove_var("PROCPRISM_PROC_DIR");
        assert!(!first_refresh);
        assert_eq!(state.selected(), Some(identity));
    }

    #[test]
    fn rendered_picker_shows_uid_only_when_wide() {
        let mut state = PickerState::new();
        state.set_rows(vec![summary(7, 1, "named", "/bin/tool", 1024)]);
        let (wide_header, wide_body) = render_picker(&state, false, 80, None);
        assert!(wide_header.contains("UID"));
        assert!(wide_body.contains("1000"));

        let (narrow_header, narrow_body) = render_picker(&state, false, 44, None);
        assert!(!narrow_header.contains("UID"));
        assert!(!narrow_body.contains("1000"));

        state.set_rows(vec![ProcessSummary {
            uid: None,
            rss_kb: None,
            ..summary(8, 1, "unknown", "", 1)
        }]);
        let (_, missing_data_body) = render_picker(&state, false, 80, None);
        let row = missing_data_body.lines().next().unwrap();
        assert!(row.matches("N/A").count() >= 2, "{row:?}");
    }

    #[test]
    fn rendered_picker_clips_wide_unicode_by_display_cells() {
        let mut state = PickerState::new();
        state.set_rows(vec![summary(7, 1, "界界界", "", 1024)]);
        let (_, body) = render_picker(&state, false, 12, None);
        for line in body.lines() {
            assert!(util::display_width(line) <= 12, "line too wide: {line:?}");
        }
        assert!(body.contains('界'));
    }

    #[test]
    fn rendered_picker_is_narrow_safe_and_escapes_process_text() {
        let mut state = PickerState::new();
        state.set_rows(vec![
            summary(7, 1, "bad\u{1b}[31m", "", 1024),
            summary(8, 1, "named", "/bin/tool\u{7}", 2048),
        ]);
        let (header, body) = render_picker(&state, false, 32, Some("scan \u{1b}failed"));
        for line in header.lines().chain(body.lines()) {
            assert!(util::display_width(line) <= 32, "line too wide: {line:?}");
        }
        assert!(header.contains("error:"));
        assert!(!body.contains('\u{1b}'));
        assert!(body.contains("\\u{1b}"));
        assert!(body.contains("N/A"));
        assert!(body.lines().next().unwrap().starts_with('>'));
    }

    #[test]
    fn filter_editing_and_selection_keys_are_stateful() {
        let mut state = PickerState::new();
        state.set_rows(vec![summary(1, 1, "alpha", "", 1), summary(2, 1, "beta", "", 2)]);
        let mut editing = false;
        assert_eq!(
            handle_key(
                &mut state,
                &mut editing,
                KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE)
            ),
            PickerAction::Redraw
        );
        assert!(editing);
        handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert_eq!(state.filter(), "be");
        assert_eq!(identities(&state), vec![2]);
        assert_eq!(
            handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            PickerAction::Redraw
        );
        assert!(!editing);
        assert_eq!(
            handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            PickerAction::Exit(PickerOutcome::Selected(ProcessChoice {
                pid: 2,
                start_time_ticks: 1,
            }))
        );
        assert_eq!(
            handle_key(
                &mut state,
                &mut editing,
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
            ),
            PickerAction::Exit(PickerOutcome::Cancelled)
        );
    }

    #[test]
    fn empty_picker_states_explain_scan_failure_and_filter_misses() {
        let mut state = PickerState::new();
        let (failed_header, failed_body) = render_picker(&state, false, 48, Some("scan failed"));
        let failed_body = failed_body.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(failed_header.contains("scan failed"));
        assert!(failed_body.contains("scan failed"));
        assert!(failed_body.contains("manual PID"));

        state.set_filter("demo".to_string());
        let (_, filter_body) = render_picker(&state, true, 24, None);
        assert!(filter_body.contains("No matching processes"));
        assert!(filter_body.contains("demo"));
        assert!(filter_body.contains("Esc"));
    }

    #[test]
    fn narrow_filter_hints_keep_manual_pid_and_show_the_active_tail() {
        let mut state = PickerState::new();
        state.set_filter(format!("{}needle", "x".repeat(100)));
        let (header, _) = render_picker(&state, true, 24, None);
        for line in header.lines() {
            assert!(util::display_width(line) <= 24, "line too wide: {line:?}");
        }
        assert!(header.contains("needle"));
        assert!(header.contains("apply"));

        let (hints, _) = render_picker(&state, false, 24, None);
        assert!(hints.contains("m"));
        assert!(hints.contains("PID"));
    }

    #[test]
    fn escape_clears_filter_before_cancelling() {
        let mut state = PickerState::new();
        state.set_filter("demo".to_string());
        let mut editing = false;
        assert_eq!(
            handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            PickerAction::Redraw
        );
        assert_eq!(state.filter(), "");
        assert_eq!(
            handle_key(&mut state, &mut editing, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            PickerAction::Exit(PickerOutcome::Cancelled)
        );
    }

    #[test]
    fn empty_scan_keeps_manual_entry_available() {
        let state = PickerState::new();
        let (_, body) = render_picker(&state, false, 80, None);
        assert!(body.contains("No matching processes"));
        assert!(body.contains("manual PID"));
    }
    #[test]
    fn scan_failure_status_distinguishes_stale_rows_from_failed_scan() {
        let mut state = PickerState::new();
        state.rows = vec![PickerRow {
            summary: ProcessSummary {
                pid: 42,
                uid: Some(1000),
                start_time_ticks: 7,
                name: "demo".to_string(),
                cmdline: "/bin/demo".to_string(),
                rss_kb: Some(10),
                thread_count: 1,
                cpu_ticks: 0,
            },
            cpu_permyriad: Some(1),
            cpu_lifetime_average: false,
        }];
        state.filtered = vec![0];
        let (retained, _) = render_picker(&state, false, 80, Some("temporary read failure"));
        assert!(retained.contains("STALE"));
        assert!(retained.contains("showing 1 retained process rows"));
        let (empty, _) = render_picker(&PickerState::new(), false, 80, Some("scan failed"));
        assert!(empty.contains("SCAN FAILED"));
        assert!(empty.contains("scan failed"));
    }
}
