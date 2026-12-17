use crate::procfs::ProcessSummary;
use std::cmp::Ordering;
use std::collections::HashMap;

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

    pub fn set_skipped_processes(&mut self, skipped: usize) {
        self.skipped_processes = skipped;
    }

    pub fn set_page_rows(&mut self, rows: usize) {
        self.page_rows = rows.max(1);
        self.ensure_selected_visible();
    }

    pub fn set_rows(&mut self, rows: Vec<ProcessSummary>) {
        let previous_selected = self.selected;
        let previous_position = self.selected_position();
        let previous_cpu: HashMap<ProcessIdentity, Option<u32>> =
            self.rows.drain(..).map(|row| (row.identity(), row.cpu_permyriad)).collect();
        self.rows = rows
            .into_iter()
            .map(|summary| {
                let identity = (summary.pid, summary.start_time_ticks);
                PickerRow { summary, cpu_permyriad: previous_cpu.get(&identity).copied().flatten() }
            })
            .collect();
        self.refilter();
        self.restore_selection(previous_selected, previous_position);
    }

    pub fn set_cpu_permyriad(&mut self, identity: ProcessIdentity, cpu: Option<u32>) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.identity() == identity) {
            row.cpu_permyriad = cpu;
        }
        if self.sort == SortMode::Cpu {
            let previous_selected = self.selected;
            let previous_position = self.selected_position();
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
        SortMode::Rss => right.summary.rss_kb.cmp(&left.summary.rss_kb),
        SortMode::Pid => left.summary.pid.cmp(&right.summary.pid),
        SortMode::Name => left.summary.name.to_lowercase().cmp(&right.summary.name.to_lowercase()),
    };
    ordering
        .then_with(|| left.summary.pid.cmp(&right.summary.pid))
        .then_with(|| left.summary.start_time_ticks.cmp(&right.summary.start_time_ticks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(pid: u32, start: u64, name: &str, cmdline: &str, rss_kb: u64) -> ProcessSummary {
        ProcessSummary {
            pid,
            start_time_ticks: start,
            name: name.to_string(),
            cmdline: cmdline.to_string(),
            rss_kb,
            thread_count: 1,
        }
    }

    fn identities(state: &PickerState) -> Vec<u32> {
        state.filtered().iter().map(|index| state.rows()[*index].summary.pid).collect()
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
}
