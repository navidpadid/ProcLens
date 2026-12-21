use crate::cgroup::{CgroupLimit, CgroupSnapshot};
use crate::collector::{NetworkBrief, Snapshot, SocketInfo, ThreadInfo, View};
use crate::config::MAX_SNAPSHOTS;
use crate::render;
use crate::ui::{self, Line, Style, Tone};
use crate::util;

pub(crate) const TABLE_PAGE_ROWS: usize = 128;
const CHART_HEIGHT: usize = 4;
const METRIC_CARD_BODY_LINES: usize = CHART_HEIGHT + 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ThreadSort {
    #[default]
    Tid,
    Cpu,
    Name,
    State,
}

impl ThreadSort {
    pub(crate) fn cycle(self) -> Self {
        match self {
            Self::Tid => Self::Cpu,
            Self::Cpu => Self::Name,
            Self::Name => Self::State,
            Self::State => Self::Tid,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Tid => "TID",
            Self::Cpu => "CPU",
            Self::Name => "name",
            Self::State => "state",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SocketSort {
    #[default]
    Original,
    Total,
    Rx,
    Tx,
    Proto,
    State,
    Local,
    Remote,
}

impl SocketSort {
    pub(crate) fn cycle(self) -> Self {
        match self {
            Self::Original => Self::Total,
            Self::Total => Self::Rx,
            Self::Rx => Self::Tx,
            Self::Tx => Self::Proto,
            Self::Proto => Self::State,
            Self::State => Self::Local,
            Self::Local => Self::Remote,
            Self::Remote => Self::Original,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Original => "observed",
            Self::Total => "total bytes",
            Self::Rx => "RX bytes",
            Self::Tx => "TX bytes",
            Self::Proto => "protocol",
            Self::State => "state",
            Self::Local => "local endpoint",
            Self::Remote => "remote endpoint",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableViewState {
    pub(crate) thread_sort: ThreadSort,
    pub(crate) thread_filter: String,
    pub(crate) thread_page: usize,
    pub(crate) socket_sort: SocketSort,
    pub(crate) socket_filter: String,
    pub(crate) socket_page: usize,
}

impl TableViewState {
    pub(crate) fn cycle_thread_sort(&mut self) {
        self.thread_sort = self.thread_sort.cycle();
        self.thread_page = 0;
    }

    pub(crate) fn cycle_socket_sort(&mut self) {
        self.socket_sort = self.socket_sort.cycle();
        self.socket_page = 0;
    }

    pub(crate) fn set_thread_filter(&mut self, filter: String) {
        self.thread_filter = filter;
        self.thread_page = 0;
    }

    pub(crate) fn set_socket_filter(&mut self, filter: String) {
        self.socket_filter = filter;
        self.socket_page = 0;
    }
}

fn safe(text: &str) -> String {
    util::terminal_safe(text)
}

fn percent(permyriad: u64) -> String {
    format!("{}.{:02}%", permyriad / 100, permyriad % 100)
}

fn rate(value: u64) -> String {
    util::format_compact_size(value, Some("/s"))
}

fn kb(value: u64) -> String {
    util::format_compact_size(value.saturating_mul(1024), None)
}

fn optional_kb(value: Option<u64>) -> String {
    value.map(kb).unwrap_or_else(|| "N/A".to_string())
}

fn optional_ratio(value: Option<u64>, ceiling: u64) -> Option<(u64, u64)> {
    value.map(|value| (value, ceiling))
}

fn section_tone(view: View) -> Tone {
    match view {
        View::Memory => Tone::Info,
        View::Network => Tone::Success,
        View::Threads => Tone::Danger,
        View::Io => Tone::Warning,
        View::Overview => Tone::Accent,
    }
}

fn cpu_tone(permyriad: u64) -> Tone {
    match permyriad {
        value if value >= 8_000 => Tone::Danger,
        value if value >= 5_000 => Tone::Warning,
        _ => Tone::Success,
    }
}

fn state_tone(state: char) -> Tone {
    match state {
        'R' => Tone::Success,
        'D' => Tone::Warning,
        'Z' | 'X' => Tone::Danger,
        'T' | 't' => Tone::Peach,
        _ => Tone::Muted,
    }
}

fn history_series(
    history: &[&Snapshot],
    limit: usize,
    value: impl Fn(&Snapshot) -> Option<u64>,
) -> Vec<Option<u64>> {
    let start = history.len().saturating_sub(limit);
    history[start..].iter().map(|snapshot| value(snapshot)).collect()
}

fn history_max(history: &[&Snapshot], value: impl Fn(&Snapshot) -> Option<u64>) -> u64 {
    history.iter().filter_map(|snapshot| value(snapshot)).max().unwrap_or(0)
}

fn cpu_ceiling(history: &[&Snapshot]) -> u64 {
    util::cpu_scale_ceiling(history_max(history, |snapshot| {
        snapshot.basic.cpu_valid.then_some(snapshot.basic.cpu_permyriad)
    }))
}

fn rss_ceiling(history: &[&Snapshot]) -> u64 {
    util::byte_scale_ceiling(history_max(history, |snapshot| snapshot.memory_pressure.rss_kb))
}

fn rate_ceiling(history: &[&Snapshot], value: impl Fn(&Snapshot) -> Option<u64>) -> u64 {
    util::byte_scale_ceiling(history_max(history, value))
}

fn chart_lines(values: &[Option<u64>], ceiling: u64, width: usize, tone: Tone) -> Vec<Line> {
    if values.is_empty() {
        let mut lines = Vec::with_capacity(CHART_HEIGHT);
        lines.push(Line::new().styled("collecting samples...", Style::new().tone(Tone::Muted)));
        lines.resize(CHART_HEIGHT, Line::new());
        return lines;
    }
    util::render_optional_chart_scaled(values, ceiling, width, CHART_HEIGHT)
        .into_iter()
        .map(|row| Line::new().styled(row, Style::new().tone(tone)))
        .collect()
}

fn paired_chart_lines(
    left: &[Option<u64>],
    right: &[Option<u64>],
    ceiling: u64,
    width: usize,
    labels: [&str; 2],
    tones: [Tone; 2],
) -> Vec<Line> {
    let left_prefix = format!("{} ", labels[0]);
    let right_prefix = format!("  {} ", labels[1]);
    if left.is_empty() && right.is_empty() {
        let mut lines = Vec::with_capacity(CHART_HEIGHT);
        lines.push(
            Line::new()
                .styled(left_prefix, Style::new().tone(Tone::Muted))
                .styled("collecting samples...", Style::new().tone(Tone::Muted)),
        );
        lines.resize(CHART_HEIGHT, Line::new());
        return lines;
    }
    let chart_width = width.saturating_sub(left_prefix.len() + right_prefix.len());
    let left_width = chart_width / 2;
    let right_width = chart_width.saturating_sub(left_width);
    let left_rows = util::render_optional_chart_scaled(left, ceiling, left_width, CHART_HEIGHT);
    let right_rows = util::render_optional_chart_scaled(right, ceiling, right_width, CHART_HEIGHT);
    left_rows
        .into_iter()
        .zip(right_rows)
        .enumerate()
        .map(|(index, (left_row, right_row))| {
            let left_label =
                if index == 0 { left_prefix.clone() } else { " ".repeat(left_prefix.len()) };
            let right_label =
                if index == 0 { right_prefix.clone() } else { " ".repeat(right_prefix.len()) };
            Line::new()
                .styled(left_label, Style::new().tone(Tone::Muted))
                .styled(left_row, Style::new().tone(tones[0]))
                .styled(right_label, Style::new().tone(Tone::Muted))
                .styled(right_row, Style::new().tone(tones[1]))
                .truncate(width)
        })
        .collect()
}

fn metric_body(mut body: Vec<Line>) -> Vec<Line> {
    body.resize(METRIC_CARD_BODY_LINES, Line::new());
    body
}

fn chart_card(
    title: &str,
    right: &str,
    primary: Line,
    chart: Vec<Line>,
    footer: Line,
    width: usize,
) -> Vec<Line> {
    let mut body = Vec::with_capacity(METRIC_CARD_BODY_LINES);
    body.push(primary);
    body.extend(chart);
    body.push(footer);
    ui::metric_card_with_body(title, right, metric_body(body), width)
}

fn dual_chart_card(
    title: &str,
    right: &str,
    primary: Line,
    secondary: Line,
    chart: Vec<Line>,
    width: usize,
) -> Vec<Line> {
    let mut body = Vec::with_capacity(METRIC_CARD_BODY_LINES);
    body.push(primary);
    body.push(secondary);
    body.extend(chart);
    ui::metric_card_with_body(title, right, metric_body(body), width)
}

fn primary_value(value: String, ratio: Option<(u64, u64)>, tone: Tone, width: usize) -> Line {
    let value = Line::new().styled(value, Style::new().tone(tone).bold());
    match ratio {
        Some((current, ceiling)) if width >= 18 => {
            let gauge_width = (width / 3).clamp(4, 12);
            let gauge = ui::gauge(current, ceiling, gauge_width, tone);
            ui::split(value, gauge, width)
        }
        _ => value,
    }
}

fn labeled(label: &str, value: String, tone: Tone) -> Line {
    Line::new()
        .styled(label.to_string(), Style::new().tone(Tone::Muted))
        .styled(value, Style::new().tone(tone).bold())
}

fn split_line(left: Line, right: Line, width: usize) -> Line {
    ui::split(left, right, width.max(1))
}

fn card_grid(cards: Vec<Vec<Line>>, columns: usize, gap: usize) -> Vec<Line> {
    let columns = columns.max(1);
    let mut lines = Vec::new();
    let chunks: Vec<Vec<Vec<Line>>> = cards.chunks(columns).map(|chunk| chunk.to_vec()).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        if index > 0 {
            lines.push(Line::new());
        }
        lines.extend(ui::join_horizontal(chunk, gap));
    }
    lines
}

fn columns_for(width: usize, preferred: usize) -> usize {
    match width {
        140.. => preferred.min(4),
        72..=139 => preferred.min(2),
        _ => 1,
    }
}

fn grid_card_width(width: usize, columns: usize, gap: usize) -> usize {
    width.saturating_sub(gap.saturating_mul(columns.saturating_sub(1))) / columns.max(1)
}

fn process_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let name =
        if snapshot.basic.comm.is_empty() { "N/A".to_string() } else { safe(&snapshot.basic.comm) };
    let cpu = if !snapshot.basic.cpu_valid {
        "CPU Usage:       N/A".to_string()
    } else if snapshot.basic.cpu_lifetime_average {
        format!("CPU Usage (lifetime avg): {}", percent(snapshot.basic.cpu_permyriad))
    } else {
        format!("CPU Usage:       {}", percent(snapshot.basic.cpu_permyriad))
    };
    let command = if snapshot.basic.cmdline.is_empty() {
        "N/A".to_string()
    } else {
        safe(&snapshot.basic.cmdline)
    };
    let content = vec![
        ui::key_value("Name", &name, inner, Tone::Plain),
        Line::new().styled(cpu, Style::new().tone(Tone::Subtext)),
        ui::key_value("Total threads", &snapshot.thread_count.to_string(), inner, Tone::Info),
        labeled("Command line:   ", command, Tone::Plain),
    ];
    ui::panel_with_right("Process", &snapshot.pid, &content, width)
}

fn cgroup_bytes(value: Option<u64>) -> String {
    value.map(|value| util::format_compact_size(value, None)).unwrap_or_else(|| "N/A".to_string())
}

fn cgroup_limit(limit: Option<CgroupLimit>, bytes: bool) -> String {
    match limit {
        Some(CgroupLimit::Limited(value)) if bytes => cgroup_bytes(Some(value)),
        Some(CgroupLimit::Limited(value)) => value.to_string(),
        Some(CgroupLimit::Unlimited) => "max".to_string(),
        None => "N/A".to_string(),
    }
}

fn cgroup_cpu_max(cgroup: &CgroupSnapshot) -> String {
    let Some(cpu_max) = &cgroup.cpu_max else {
        return "N/A".to_string();
    };
    let quota = cgroup_limit(cpu_max.quota, false);
    let period =
        cpu_max.period_us.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string());
    match (cpu_max.quota, cpu_max.period_us) {
        (Some(CgroupLimit::Limited(quota_us)), Some(period_us)) if period_us > 0 => {
            format!("{quota} {period} ({:.2} CPUs)", quota_us as f64 / period_us as f64)
        }
        _ => format!("{quota} {period}"),
    }
}

fn cgroup_pressure(resource: &crate::system::PsiResource) -> String {
    if !resource.available {
        return "N/A".to_string();
    }
    resource
        .some
        .as_ref()
        .map(|some| format!("{:.2}% some", some.avg10 as f64 / 100.0))
        .unwrap_or_else(|| "N/A".to_string())
}

pub(crate) fn cgroup_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let cgroup = &snapshot.cgroup;
    let inner = width.saturating_sub(4).max(1);
    let mut content = vec![ui::key_value("Scope", "cgroup", inner, Tone::Info)];
    if !cgroup.available {
        let reason = cgroup
            .error
            .as_deref()
            .or(cgroup.membership_error.as_deref())
            .unwrap_or("cgroup metrics unavailable");
        content.push(ui::key_value(
            "Status",
            &format!("unavailable ({})", safe(reason)),
            inner,
            Tone::Warning,
        ));
        if let Some(path) = cgroup.path.as_deref() {
            content.push(ui::key_value("Path", &safe(path), inner, Tone::Muted));
        }
        return ui::panel_with_right("Cgroup", "local", &content, width);
    }

    content.push(ui::key_value(
        "Path",
        &safe(cgroup.path.as_deref().unwrap_or("N/A")),
        inner,
        Tone::Muted,
    ));
    content.push(ui::key_value(
        "Memory current",
        &cgroup_bytes(cgroup.memory_current_bytes),
        inner,
        Tone::Info,
    ));
    content.push(ui::key_value(
        "Memory max",
        &cgroup_limit(cgroup.memory_max, true),
        inner,
        Tone::Info,
    ));
    content.push(ui::key_value("CPU max", &cgroup_cpu_max(cgroup), inner, Tone::Accent));
    content.push(ui::key_value(
        "CPU throttled",
        &if cgroup.cpu_stat.available {
            format!(
                "{} periods / {} throttled / {} us",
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
            )
        } else {
            "N/A".to_string()
        },
        inner,
        Tone::Warning,
    ));
    content.push(ui::key_value(
        "PIDs current/max",
        &format!(
            "{} / {}",
            cgroup.pids_current.map(|value| value.to_string()).unwrap_or_else(|| "N/A".to_string()),
            cgroup_limit(cgroup.pids_max, false)
        ),
        inner,
        Tone::Success,
    ));
    content.push(ui::key_value(
        "Pressure",
        &format!(
            "cpu {} · memory {} · io {}",
            cgroup_pressure(&cgroup.pressure.cpu),
            cgroup_pressure(&cgroup.pressure.memory),
            cgroup_pressure(&cgroup.pressure.io)
        ),
        inner,
        Tone::Muted,
    ));
    ui::panel_with_right("Cgroup", "local limits", &content, width)
}

fn top_hotspots(threads: &[ThreadInfo]) -> Vec<&ThreadInfo> {
    let mut top: Vec<&ThreadInfo> = Vec::with_capacity(3);
    for thread in threads {
        let position = top.iter().position(|existing| {
            let ordering = match (thread.cpu_valid, existing.cpu_valid) {
                (true, true) => right_cpu_order(thread, existing),
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (false, false) => thread.tid.cmp(&existing.tid),
            };
            ordering == std::cmp::Ordering::Less
        });
        if let Some(position) = position {
            top.insert(position, thread);
            if top.len() > 3 {
                top.pop();
            }
        } else if top.len() < 3 {
            top.push(thread);
        }
    }
    top
}

fn right_cpu_order(left: &ThreadInfo, right: &ThreadInfo) -> std::cmp::Ordering {
    right.cpu_permyriad.cmp(&left.cpu_permyriad).then_with(|| left.tid.cmp(&right.tid))
}

fn compare_threads(sort: ThreadSort, left: &ThreadInfo, right: &ThreadInfo) -> std::cmp::Ordering {
    match sort {
        ThreadSort::Tid => left.tid.cmp(&right.tid),
        ThreadSort::Cpu => match (left.cpu_valid, right.cpu_valid) {
            (true, true) => {
                right.cpu_permyriad.cmp(&left.cpu_permyriad).then_with(|| left.tid.cmp(&right.tid))
            }
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (false, false) => left.tid.cmp(&right.tid),
        },
        ThreadSort::Name => left
            .name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.tid.cmp(&right.tid)),
        ThreadSort::State => left.state.cmp(&right.state).then_with(|| left.tid.cmp(&right.tid)),
    }
}

fn matching_threads<'a>(snapshot: &'a Snapshot, tables: &TableViewState) -> Vec<&'a ThreadInfo> {
    let filter = tables.thread_filter.trim().to_lowercase();
    snapshot
        .threads
        .iter()
        .filter(|thread| {
            filter.is_empty()
                || thread.name.to_lowercase().contains(&filter)
                || thread.tid.to_string().contains(&filter)
        })
        .collect()
}

fn sort_page_by<T>(
    items: &mut [T],
    start: usize,
    end: usize,
    compare: impl Fn(&T, &T) -> std::cmp::Ordering,
) {
    if start >= end || end > items.len() {
        return;
    }
    if start > 0 {
        items.select_nth_unstable_by(start, &compare);
    }
    if end < items.len() {
        items[start..].select_nth_unstable_by(end - start, &compare);
    }
    items[start..end].sort_by(&compare);
}

fn filtered_threads_page<'a>(
    snapshot: &'a Snapshot,
    tables: &TableViewState,
) -> (Vec<&'a ThreadInfo>, usize, usize, usize, usize) {
    let mut threads = matching_threads(snapshot, tables);
    let (start, end, page, pages) = page_bounds(threads.len(), tables.thread_page);
    sort_page_by(&mut threads, start, end, |left, right| {
        compare_threads(tables.thread_sort, left, right)
    });
    (threads, start, end, page, pages)
}

fn compare_sockets(
    sort: SocketSort,
    left: &crate::collector::SocketInfo,
    right: &crate::collector::SocketInfo,
) -> std::cmp::Ordering {
    match sort {
        SocketSort::Original => std::cmp::Ordering::Equal,
        SocketSort::Total => (right.rx_bytes.saturating_add(right.tx_bytes))
            .cmp(&left.rx_bytes.saturating_add(left.tx_bytes))
            .then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::Rx => right.rx_bytes.cmp(&left.rx_bytes).then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::Tx => right.tx_bytes.cmp(&left.tx_bytes).then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::Proto => left.proto.cmp(&right.proto).then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::State => left
            .state
            .cmp(&right.state)
            .then_with(|| left.proto.cmp(&right.proto))
            .then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::Local => left.local.cmp(&right.local).then_with(|| left.fd.cmp(&right.fd)),
        SocketSort::Remote => left.remote.cmp(&right.remote).then_with(|| left.fd.cmp(&right.fd)),
    }
}

fn matching_sockets<'a>(
    snapshot: &'a Snapshot,
    tables: &TableViewState,
) -> Vec<&'a crate::collector::SocketInfo> {
    let filter = tables.socket_filter.trim().to_lowercase();
    snapshot
        .sockets
        .iter()
        .filter(|socket| {
            filter.is_empty()
                || socket.proto.to_lowercase().contains(&filter)
                || socket.family.to_lowercase().contains(&filter)
                || socket.state.to_lowercase().contains(&filter)
                || socket.local.to_lowercase().contains(&filter)
                || socket.remote.to_lowercase().contains(&filter)
                || socket.fd.to_string().contains(&filter)
        })
        .collect()
}

#[cfg(test)]
fn filtered_sockets<'a>(
    snapshot: &'a Snapshot,
    tables: &TableViewState,
) -> Vec<&'a crate::collector::SocketInfo> {
    let mut sockets = matching_sockets(snapshot, tables);
    sockets.sort_by(|left, right| compare_sockets(tables.socket_sort, left, right));
    sockets
}

fn filtered_sockets_page<'a>(
    snapshot: &'a Snapshot,
    tables: &TableViewState,
) -> (Vec<&'a crate::collector::SocketInfo>, usize, usize, usize, usize) {
    let mut sockets = matching_sockets(snapshot, tables);
    let (start, end, page, pages) = page_bounds(sockets.len(), tables.socket_page);
    if tables.socket_sort != SocketSort::Original {
        sort_page_by(&mut sockets, start, end, |left, right| {
            compare_sockets(tables.socket_sort, left, right)
        });
    }
    (sockets, start, end, page, pages)
}

fn page_bounds(total: usize, requested: usize) -> (usize, usize, usize, usize) {
    let pages = total.div_ceil(TABLE_PAGE_ROWS).max(1);
    let page = requested.min(pages - 1);
    let start = page.saturating_mul(TABLE_PAGE_ROWS).min(total);
    let end = start.saturating_add(TABLE_PAGE_ROWS).min(total);
    (start, end, page, pages)
}

fn table_footer(
    label: &str,
    total: usize,
    start: usize,
    shown: usize,
    pagination: (usize, usize),
    sort_filter: (&str, &str),
    width: usize,
) -> Line {
    let (page, pages) = pagination;
    let (sort, filter) = sort_filter;
    let range_start = if total == 0 { 0 } else { start.saturating_add(1) };
    let range_end = start.saturating_add(shown);
    let page_number = page.saturating_add(1);
    let text = if width >= 60 {
        let mut text = format!(
            "{label}: {range_start}-{range_end} of {total} · page {page_number}/{pages} · sort {sort}"
        );
        if !filter.is_empty() {
            text.push_str(&format!(" · filter \"{}\"", util::terminal_safe(filter)));
        }
        if pages > 1 {
            text.push_str(" · n/N page");
        }
        text
    } else {
        let mut text =
            format!("{label}: {range_start}-{range_end}/{total} · {page_number}/{pages}");
        if filter.is_empty() {
            text.push_str(&format!(" · {sort}"));
        } else {
            text.push_str(&format!(" · f:\"{}\"", util::terminal_safe(filter)));
        }
        text
    };
    Line::new().styled(text, Style::new().tone(Tone::Muted)).truncate(width)
}

fn thread_hotspots_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let compact = inner < 60;
    let tid_width = snapshot
        .threads
        .iter()
        .map(|thread| thread.tid.to_string().len())
        .max()
        .unwrap_or(3)
        .clamp(3, 7);
    let name_width = if compact { inner.saturating_sub(tid_width + 10).max(1) } else { 18 };
    let threads = top_hotspots(&snapshot.threads);
    let displayed = &threads[..threads.len().min(3)];
    let mut content = Vec::new();
    if displayed.is_empty() {
        content.push(
            Line::new().styled("Top threads by CPU: unavailable", Style::new().tone(Tone::Muted)),
        );
    } else {
        for thread in displayed {
            if compact {
                let name = util::truncate_display_width(&safe(&thread.name), name_width);
                let name_padding = name_width.saturating_sub(util::display_width(&name));
                let cpu = if thread.cpu_valid {
                    format!("{:.0}%", thread.cpu_permyriad as f64 / 100.0)
                } else {
                    "N/A".to_string()
                };
                content.push(
                    Line::new()
                        .styled(
                            format!(
                                "{:<tid_width$} ",
                                util::truncate_display_width(&thread.tid.to_string(), tid_width)
                            ),
                            Style::new().tone(Tone::Info).bold(),
                        )
                        .styled(name, Style::new().tone(Tone::Plain))
                        .styled(
                            format!("{} ", " ".repeat(name_padding)),
                            Style::new().tone(Tone::Plain),
                        )
                        .styled(
                            format!("{cpu:>6}"),
                            Style::new().tone(if thread.cpu_valid {
                                cpu_tone(thread.cpu_permyriad)
                            } else {
                                Tone::Muted
                            }),
                        )
                        .styled(
                            format!(" {}", thread.state),
                            Style::new().tone(state_tone(thread.state)).bold(),
                        )
                        .truncate(inner),
                );
            } else {
                let name = util::truncate_display_width(&safe(&thread.name), 18);
                let name_padding = 18usize.saturating_sub(util::display_width(&name));
                content.push(
                    Line::new()
                        .styled(format!("{:<7}", thread.tid), Style::new().tone(Tone::Info).bold())
                        .styled(
                            format!("  {name}{}", " ".repeat(name_padding)),
                            Style::new().tone(Tone::Plain),
                        )
                        .styled(
                            format!(
                                "  {:>8}",
                                if thread.cpu_valid {
                                    percent(thread.cpu_permyriad)
                                } else {
                                    "N/A".to_string()
                                }
                            ),
                            Style::new().tone(if thread.cpu_valid {
                                cpu_tone(thread.cpu_permyriad)
                            } else {
                                Tone::Muted
                            }),
                        )
                        .styled(
                            format!("  {}", thread.state),
                            Style::new().tone(state_tone(thread.state)).bold(),
                        )
                        .truncate(inner),
                );
            }
        }
    }
    let full_footer =
        format!("Total threads: {} · top {} shown by CPU", snapshot.thread_count, displayed.len());
    let footer = if util::display_width(&full_footer) <= inner {
        full_footer
    } else {
        format!("Threads {} · top {} by CPU", snapshot.thread_count, displayed.len())
    };
    content.push(Line::new().styled(footer, Style::new().tone(Tone::Muted)).truncate(inner));
    while content.len() < 4 {
        content.push(Line::new());
    }
    ui::panel_with_right("Thread hotspots", "top 3", &content, width)
}

fn memory_pressure_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let memory = &snapshot.memory_pressure;
    let inner = width.saturating_sub(4).max(1);
    let total_faults = util::calculate_total_faults(memory.major_faults, memory.minor_faults);
    let oom = memory
        .oom_score_adj
        .map(|value| value.to_string())
        .unwrap_or_else(|| "unavailable".to_string());
    let content = vec![
        ui::key_value("RSS (Resident):", &optional_kb(memory.rss_kb), inner, Tone::Info),
        ui::key_value("  Anonymous:", &optional_kb(memory.anon_kb), inner, Tone::Plain),
        ui::key_value("  File-backed:", &optional_kb(memory.file_kb), inner, Tone::Plain),
        ui::key_value("  Shared Mem:", &optional_kb(memory.shmem_kb), inner, Tone::Plain),
        ui::key_value("VSZ (Virtual):", &optional_kb(memory.vsz_kb), inner, Tone::Plain),
        ui::key_value("Swap Usage:", &optional_kb(memory.swap_kb), inner, Tone::Plain),
        ui::key_value("Major faults:", &memory.major_faults.to_string(), inner, Tone::Warning),
        ui::key_value("Minor faults:", &memory.minor_faults.to_string(), inner, Tone::Subtext),
        ui::key_value("Total faults:", &total_faults.to_string(), inner, Tone::Subtext),
        ui::key_value("OOM Score Adj:", &oom, inner, Tone::Peach),
    ];
    ui::panel_with_right("Memory pressure", "procfs", &content, width)
}

fn format_range(start: u64, end: u64) -> String {
    if end > start {
        format!("0x{start:016x} - 0x{end:016x}")
    } else {
        "unavailable".to_string()
    }
}

fn memory_layout_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let layout = &snapshot.memory_layout;
    let inner = width.saturating_sub(4).max(1);
    let elf = if layout.elf_base != 0 {
        format!("0x{:016x}", layout.elf_base)
    } else {
        "unavailable".to_string()
    };
    let content = vec![
        ui::key_value(
            "Code Section:",
            &format_range(layout.code_start, layout.code_end),
            inner,
            Tone::Info,
        ),
        ui::key_value(
            "Data Section:",
            &format_range(layout.data_start, layout.data_end),
            inner,
            Tone::Info,
        ),
        ui::key_value(
            "BSS Section:",
            &format_range(layout.bss_start, layout.bss_end),
            inner,
            Tone::Info,
        ),
        ui::key_value(
            "Heap:",
            &format_range(layout.heap_start, layout.heap_end),
            inner,
            Tone::Info,
        ),
        ui::key_value(
            "Stack:",
            &format_range(layout.stack_end, layout.stack_start),
            inner,
            Tone::Info,
        ),
        ui::key_value("ELF Base:", &elf, inner, Tone::Emphasis),
    ];
    ui::panel_with_right("Memory layout", "address space", &content, width)
}

fn memory_regions_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let layout = &snapshot.memory_layout;
    let regions = [
        (
            "CODE",
            layout.code_end.saturating_sub(layout.code_start),
            layout.code_end > layout.code_start,
            Tone::Info,
        ),
        (
            "DATA",
            layout.data_end.saturating_sub(layout.data_start),
            layout.data_end > layout.data_start,
            Tone::Success,
        ),
        (
            "BSS",
            layout.bss_end.saturating_sub(layout.bss_start),
            layout.bss_end > layout.bss_start,
            Tone::Warning,
        ),
        (
            "HEAP",
            layout.heap_end.saturating_sub(layout.heap_start),
            layout.heap_end > layout.heap_start,
            Tone::Peach,
        ),
        (
            "STACK",
            layout.stack_start.saturating_sub(layout.stack_end),
            layout.stack_start > layout.stack_end,
            Tone::Danger,
        ),
    ];
    let total = util::saturating_sum(
        regions
            .iter()
            .filter(|(_, size, exists, _)| *exists && *size > 0)
            .map(|(_, size, _, _)| *size),
    );
    let inner = width.saturating_sub(4).max(1);
    let mut content = vec![
        Line::new()
            .styled(
                format!(
                    "Bars use the sum of available region sizes ({total} bytes); unmapped gaps are omitted."
                ),
                Style::new().tone(Tone::Muted),
            )
            .truncate(inner),
    ];
    if total == 0 {
        content.push(Line::new().styled(
            "Memory Region Sizes (relative; not an address map): unavailable",
            Style::new().tone(Tone::Muted),
        ));
    } else {
        for (name, size, exists, tone) in regions {
            if !exists || size == 0 {
                continue;
            }
            let percent_scaled =
                ((size as u128).saturating_mul(1_000_000) / total as u128).min(1_000_000) as u64;
            let percentage = if percent_scaled == 0 {
                "<0.0001%".to_string()
            } else {
                format!("{}.{:04}%", percent_scaled / 10_000, percent_scaled % 10_000)
            };
            let label = format!(
                "{name:<5} {} ({size} bytes; {percentage}) ",
                util::format_size_with_unit(size)
            );
            let label_width = util::display_width(&label);
            let bar_width = inner.saturating_sub(label_width).clamp(4, 28);
            content.push(
                Line::new()
                    .styled(label, Style::new().tone(Tone::Subtext))
                    .append(ui::gauge(size, total, bar_width, tone)),
            );
        }
    }
    ui::panel_with_right("Memory regions", "relative; not an address map", &content, width)
}

fn network_inventory_panel(network: &NetworkBrief, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let other = if network.other_count > 0 {
        format!("  other: {}", network.other_count)
    } else {
        String::new()
    };
    let counts = if network.fd_scan_available {
        format!(
            "TCP: {}  UDP: {}  Unix: {}{}",
            network.tcp_count, network.udp_count, network.unix_count, other
        )
    } else {
        "TCP: N/A  UDP: N/A  Unix: N/A".to_string()
    };
    let sockets = if network.fd_scan_available {
        format!("Unique sockets: {}  Socket FDs: {}", network.sockets_total, network.socket_fds)
    } else {
        "Unique sockets: N/A  Socket FDs: N/A".to_string()
    };
    let content = vec![
        Line::new().styled(counts, Style::new().tone(Tone::Plain)).truncate(inner),
        Line::new().styled(sockets, Style::new().tone(Tone::Subtext)).truncate(inner),
        Line::new()
            .styled(
                format!(
                    "Inventory: {}{}{}",
                    if network.inventory_complete { "complete" } else { "partial" },
                    if network.inventory_stable { ", stable" } else { ", unstable" },
                    if network.fd_scan_available { "" } else { ", fd scan unavailable" },
                ),
                Style::new().tone(if network.inventory_complete {
                    Tone::Success
                } else {
                    Tone::Warning
                }),
            )
            .truncate(inner),
    ];
    ui::panel_with_right("Socket inventory", "live", &content, width)
}

fn network_counters_panel(network: &NetworkBrief, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let lifetime = network.rate_scope == crate::collector::NetworkRateScope::TcpLifetime
        && network.tcp_counters_complete;
    let reason = network.rate_reason.label();
    let mut content = Vec::new();
    if lifetime {
        content.push(Line::new().styled(
            format!("rx_packets: {} (TCP lifetime segments)", network.rx_packets),
            Style::new().tone(Tone::Plain),
        ));
        content.push(Line::new().styled(
            format!("tx_packets: {} (TCP lifetime segments)", network.tx_packets),
            Style::new().tone(Tone::Plain),
        ));
        content.push(Line::new().styled(
            format!("rx_bytes: {} (TCP lifetime)", network.rx_bytes),
            Style::new().tone(Tone::Plain),
        ));
        content.push(Line::new().styled(
            format!("tx_bytes: {} (TCP lifetime)", network.tx_bytes),
            Style::new().tone(Tone::Plain),
        ));
        content.push(Line::new().styled(
            format!("tcp_retransmits: {}", network.tcp_retransmits),
            Style::new().tone(Tone::Warning),
        ));
    } else {
        for label in ["rx_packets", "tx_packets", "rx_bytes", "tx_bytes", "tcp_retransmits"] {
            content.push(
                Line::new()
                    .styled(format!("{label}: N/A ({reason})"), Style::new().tone(Tone::Muted))
                    .truncate(inner),
            );
        }
    }
    if network.tcp_counts_complete() {
        content.push(
            Line::new()
                .styled(
                    format!(
                        "tcp_queue_bytes: rx={} tx={} (queued)",
                        network.tcp_queue_rx_bytes, network.tcp_queue_tx_bytes
                    ),
                    Style::new().tone(Tone::Subtext),
                )
                .truncate(inner),
        );
        content.push(
            Line::new()
                .styled(
                    format!(
                        "tcp_listen_backlog: {} (pending connections)",
                        network.tcp_listen_backlog
                    ),
                    Style::new().tone(Tone::Subtext),
                )
                .truncate(inner),
        );
    } else {
        content.push(
            Line::new().styled(
                "tcp_queue_bytes: N/A (TCP table incomplete)",
                Style::new().tone(Tone::Muted),
            ),
        );
        content.push(Line::new().styled(
            "tcp_listen_backlog: N/A (TCP table incomplete)",
            Style::new().tone(Tone::Muted),
        ));
    }
    content.push(
        Line::new()
            .styled(
                format!("tcp_counters_complete: {}", network.tcp_counters_complete),
                Style::new().tone(Tone::Subtext),
            )
            .truncate(inner),
    );
    content.push(
        Line::new()
            .styled(
                format!("rate_scope: {}", network.rate_scope.label()),
                Style::new().tone(Tone::Subtext),
            )
            .truncate(inner),
    );
    if network.udp_counts_complete() {
        content.push(
            Line::new()
                .styled(
                    format!(
                        "udp_kernel_memory: rx_alloc={} tx_alloc={} (bytes)",
                        network.udp_rx_alloc_bytes, network.udp_tx_alloc_bytes
                    ),
                    Style::new().tone(Tone::Subtext),
                )
                .truncate(inner),
        );
    } else {
        content.push(
            Line::new()
                .styled(
                    "udp_kernel_memory: N/A (UDP table or socket inventory incomplete)",
                    Style::new().tone(Tone::Muted),
                )
                .truncate(inner),
        );
    }
    if network.drops_complete {
        content.push(
            Line::new()
                .styled(format!("drops: {}", network.drops), Style::new().tone(Tone::Plain))
                .truncate(inner),
        );
    } else {
        content.push(
            Line::new()
                .styled("drops: N/A (UDP drop counters incomplete)", Style::new().tone(Tone::Muted))
                .truncate(inner),
        );
    }
    content.push(
        Line::new()
            .styled(
                format!("drops_complete: {}", network.drops_complete),
                Style::new().tone(Tone::Subtext),
            )
            .truncate(inner),
    );
    let devices = if network.net_devices.is_empty() {
        "none".to_string()
    } else {
        network
            .net_devices
            .iter()
            .map(|(name, count)| format!("{}={count}", safe(name)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    content.push(
        Line::new()
            .styled(format!("net_devices: {devices}"), Style::new().tone(Tone::Subtext))
            .truncate(inner),
    );
    ui::panel_with_right("Network counters", network.rate_scope.label(), &content, width)
}

fn top_talkers_panel(network: &NetworkBrief, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let lifetime = network.rate_scope == crate::collector::NetworkRateScope::TcpLifetime
        && network.tcp_counters_complete;
    let mut content = Vec::new();
    if !lifetime {
        content.push(
            Line::new()
                .styled(
                    format!("N/A ({})", network.rate_reason.label()),
                    Style::new().tone(Tone::Muted),
                )
                .truncate(inner),
        );
    } else if network.top_talkers.is_empty() {
        content.push(Line::new().styled("none", Style::new().tone(Tone::Muted)));
    } else {
        content.push(
            Line::new()
                .styled(
                    "RANK  FD   PROTO   FAMILY      RX_BYTES   TX_BYTES   TOTAL_BYTES",
                    Style::new().tone(Tone::Warning).bold(),
                )
                .truncate(inner),
        );
        for talker in &network.top_talkers {
            content.push(
                Line::new()
                    .styled(
                        format!(
                            "#{:<3}  {:<3}  {:<6}  {:<10}  {:<9}  {:<9}  {:<9}",
                            talker.rank,
                            talker.fd,
                            safe(&talker.proto),
                            safe(&talker.family),
                            talker.rx_bytes,
                            talker.tx_bytes,
                            talker.total_bytes
                        ),
                        Style::new().tone(Tone::Plain),
                    )
                    .truncate(inner),
            );
        }
    }
    ui::panel_with_right("Top talkers", "TCP lifetime", &content, width)
}

fn socket_lines(socket: &SocketInfo, width: usize) -> Vec<Line> {
    let family = safe(&socket.family);
    let sock_type = safe(&socket.sock_type);
    let state = safe(&socket.state);
    let proto = safe(&socket.proto);
    let local = safe(&socket.local);
    let remote = safe(&socket.remote);
    let mut lines = vec![Line::new()
        .styled(format!("[FD {}] ", socket.fd), Style::new().tone(Tone::Accent).bold())
        .styled(
            format!(
                "Family: {family:<10} Type: {sock_type:<8} State: {state:<12} Proto: {proto:<5}"
            ),
            Style::new().tone(Tone::Plain),
        )
        .truncate(width)];
    let traffic = match socket.traffic_source {
        crate::collector::TrafficSource::TcpLifetime => {
            if socket.state == "LISTEN" {
                format!("Backlog: {} pending connections", socket.tcp_listen_backlog)
            } else {
                format!(
                    "Traffic: RX segments={} bytes={}  TX segments={} bytes={} (lifetime)",
                    socket.rx_packets, socket.rx_bytes, socket.tx_packets, socket.tx_bytes
                )
            }
        }
        crate::collector::TrafficSource::Queue => {
            if socket.state == "LISTEN" {
                format!("Backlog: {} pending connections", socket.tcp_listen_backlog)
            } else {
                format!(
                    "Traffic: RX queue={} bytes  TX queue={} bytes (queued)",
                    socket.queued_rx_bytes, socket.queued_tx_bytes
                )
            }
        }
        crate::collector::TrafficSource::UdpSocketMemory => format!(
            "Traffic: RX alloc={} B  TX alloc={} B (UDP kernel socket memory)",
            socket.udp_rx_alloc_bytes, socket.udp_tx_alloc_bytes
        ),
        crate::collector::TrafficSource::Unavailable => {
            if socket.proto != "OTHER" {
                "Traffic: unavailable".to_string()
            } else {
                "Traffic: N/A (other socket family)".to_string()
            }
        }
    };
    lines.push(
        Line::new()
            .styled(format!("          {traffic}"), Style::new().tone(Tone::Subtext))
            .truncate(width),
    );
    let rates = if socket.traffic_source == crate::collector::TrafficSource::TcpLifetime
        && socket.rates_valid
    {
        format!(
            "Rates: RX={}/s TX={}/s retransmits={}/s",
            util::format_compact_size(socket.rx_bps, None),
            util::format_compact_size(socket.tx_bps, None),
            socket.retransmits_per_second
        )
    } else {
        format!("Rates: N/A ({})", socket.rate_reason.label())
    };
    lines.push(
        Line::new()
            .styled(format!("          {rates}"), Style::new().tone(Tone::Muted))
            .truncate(width),
    );
    lines.push(
        Line::new()
            .styled(
                format!("          Local:  {local}  Remote: {remote}"),
                Style::new().tone(Tone::Muted),
            )
            .truncate(width),
    );
    lines
}

fn sockets_panel(snapshot: &Snapshot, width: usize, tables: &TableViewState) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let network = &snapshot.network_brief;
    let mut content = Vec::new();
    if !network.fd_scan_complete {
        let reason = network
            .inventory_error
            .map(|error| error.reason())
            .unwrap_or_else(|| "unknown error".to_string());
        let status = if network.fd_scan_available { "partial" } else { "unavailable" };
        content.push(
            Line::new()
                .styled(
                    format!("Socket inventory {status} ({reason})"),
                    Style::new().tone(Tone::Warning),
                )
                .truncate(inner),
        );
    }
    let (sockets, start, end, page, pages) = filtered_sockets_page(snapshot, tables);
    let total = sockets.len();
    if sockets.is_empty() {
        if snapshot.sockets.is_empty() {
            if network.inventory_complete {
                content.push(Line::new().styled("No open sockets", Style::new().tone(Tone::Muted)));
            }
        } else {
            content.push(
                Line::new()
                    .styled("No sockets match the current filter", Style::new().tone(Tone::Muted)),
            );
        }
    } else {
        for (index, socket) in sockets[start..end].iter().enumerate() {
            if index > 0 {
                content.push(ui::rule(inner, Tone::Surface2));
            }
            content.extend(socket_lines(socket, inner));
        }
    }
    content.push(table_footer(
        "Sockets",
        total,
        start,
        end.saturating_sub(start),
        (page, pages),
        (tables.socket_sort.label(), tables.socket_filter.trim()),
        inner,
    ));
    ui::panel_with_right(
        "Open sockets",
        &format!("{} sockets / {} fds", network.sockets_total, network.socket_fds),
        &content,
        width,
    )
}

fn io_reason(snapshot: &Snapshot) -> String {
    if !snapshot.io_stats.available {
        render::io_unavailable_reason(snapshot.io_stats.error.as_ref())
    } else {
        "needs two live samples or valid counters".to_string()
    }
}

fn io_card_reason(snapshot: &Snapshot) -> &'static str {
    if snapshot.io_stats.available {
        "needs two live samples"
    } else {
        "unavailable"
    }
}

fn io_details_panel(snapshot: &Snapshot, width: usize) -> Vec<Line> {
    let io = &snapshot.io_stats;
    let inner = width.saturating_sub(4).max(1);
    let mut content = Vec::new();
    if !io.available {
        content.push(
            Line::new()
                .styled(
                    format!(
                        "status: unavailable ({})",
                        render::io_unavailable_reason(io.error.as_ref())
                    ),
                    Style::new().tone(Tone::Warning),
                )
                .truncate(inner),
        );
    } else {
        content.extend(vec![
            ui::key_value("rchar:", &util::format_size_with_unit(io.rchar), inner, Tone::Plain),
            ui::key_value("wchar:", &util::format_size_with_unit(io.wchar), inner, Tone::Plain),
            ui::key_value("syscr:", &io.syscr.to_string(), inner, Tone::Subtext),
            ui::key_value("syscw:", &io.syscw.to_string(), inner, Tone::Subtext),
            ui::key_value(
                "read_bytes:",
                &util::format_size_with_unit(io.read_bytes),
                inner,
                Tone::Info,
            ),
            ui::key_value(
                "write_bytes:",
                &util::format_size_with_unit(io.write_bytes),
                inner,
                Tone::Info,
            ),
            ui::key_value(
                "cancelled_write_bytes:",
                &util::format_size_with_unit(io.cancelled_write_bytes),
                inner,
                Tone::Subtext,
            ),
            ui::key_value(
                "avg_read_bytes_per_syscall:",
                &util::format_size_with_unit(io.avg_read_per_syscall),
                inner,
                Tone::Subtext,
            ),
            ui::key_value(
                "avg_write_bytes_per_syscall:",
                &util::format_size_with_unit(io.avg_write_per_syscall),
                inner,
                Tone::Subtext,
            ),
            ui::key_value(
                "io_intensity:",
                &util::format_size_with_unit(io.io_intensity),
                inner,
                Tone::Peach,
            ),
        ]);
        if !io.rates_valid {
            content.push(
                Line::new()
                    .styled(
                        format!("rates: N/A ({})", io_reason(snapshot)),
                        Style::new().tone(Tone::Muted),
                    )
                    .truncate(inner),
            );
        }
    }
    ui::panel_with_right("I/O accounting", "procfs", &content, width)
}

fn compact_thread_table_panel(
    snapshot: &Snapshot,
    width: usize,
    tables: &TableViewState,
) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    let tid_width = snapshot
        .threads
        .iter()
        .map(|thread| thread.tid.to_string().len())
        .max()
        .unwrap_or(3)
        .clamp(3, 7);
    let name_width = inner.saturating_sub(tid_width + 10).max(1);
    let header = Line::new()
        .styled(
            format!("{:<tid_width$} {:<name_width$} {:>6} {}", "TID", "NAME", "CPU%", "S"),
            Style::new().tone(Tone::Warning).bold(),
        )
        .truncate(inner);
    let mut content = vec![ui::surface(header, inner, Tone::Surface1)];
    let (threads, start, end, page, pages) = filtered_threads_page(snapshot, tables);
    let total = threads.len();
    if threads.is_empty() {
        let message = if snapshot.threads.is_empty() {
            "Thread details unavailable"
        } else {
            "No threads match the current filter"
        };
        content.push(Line::new().styled(message, Style::new().tone(Tone::Muted)));
    } else {
        for (index, thread) in threads[start..end].iter().enumerate() {
            let name = util::truncate_display_width(&safe(&thread.name), name_width);
            let name_padding = name_width.saturating_sub(util::display_width(&name));
            let cpu = if thread.cpu_valid {
                format!("{:.0}%", thread.cpu_permyriad as f64 / 100.0)
            } else {
                "N/A".to_string()
            };
            let mut row = Line::new()
                .styled(
                    format!(
                        "{:<tid_width$} ",
                        util::truncate_display_width(&thread.tid.to_string(), tid_width)
                    ),
                    Style::new().tone(Tone::Info).bold(),
                )
                .styled(name, Style::new().tone(Tone::Plain))
                .styled(format!("{} ", " ".repeat(name_padding)), Style::new().tone(Tone::Plain))
                .styled(
                    format!("{cpu:>6}"),
                    Style::new().tone(if thread.cpu_valid {
                        cpu_tone(thread.cpu_permyriad)
                    } else {
                        Tone::Muted
                    }),
                )
                .styled(
                    format!(" {}", thread.state),
                    Style::new().tone(state_tone(thread.state)).bold(),
                )
                .truncate(inner);
            let background = if index % 2 == 0 { Tone::Mantle } else { Tone::Base };
            row = row.background(background);
            row = row.pad_to(inner, Style::new().background(background));
            content.push(row);
        }
    }
    content.push(table_footer(
        "Threads",
        total,
        start,
        end.saturating_sub(start),
        (page, pages),
        (tables.thread_sort.label(), tables.thread_filter.trim()),
        inner,
    ));
    ui::panel_with_right("Thread details", "compact", &content, width)
}

fn thread_table_panel(snapshot: &Snapshot, width: usize, tables: &TableViewState) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(1);
    if inner < 56 {
        return compact_thread_table_panel(snapshot, width, tables);
    }
    let show_priority = inner >= 84;
    let show_affinity = inner >= 108;
    let mut fixed = 5 + 2 + 15 + 2 + 7 + 2 + 5;
    if show_priority {
        fixed += 2 + 5 + 2 + 4;
    }
    if show_affinity {
        fixed += 2 + 16;
    }
    let bar_width = inner.saturating_sub(fixed + 2).clamp(6, 30);
    let ceiling = util::cpu_scale_ceiling(
        snapshot
            .threads
            .iter()
            .filter(|thread| thread.cpu_valid)
            .map(|thread| thread.cpu_permyriad)
            .max()
            .unwrap_or(0),
    );
    let mut header = Line::new().styled(
        format!("{:<5}  {:<15}  {:>7}  {:<5}", "TID", "NAME", "CPU(%)", "STATE"),
        Style::new().tone(Tone::Warning).bold(),
    );
    if show_priority {
        header = header
            .styled(format!("  {:>5}", "KPRIO"), Style::new().tone(Tone::Warning).bold())
            .styled(format!("  {:>4}", "NICE"), Style::new().tone(Tone::Warning).bold());
    }
    if show_affinity {
        header = header
            .styled(format!("  {:<16}", "CPU_AFFINITY"), Style::new().tone(Tone::Warning).bold());
    }
    header = header
        .styled(format!("  {:<bar_width$}", "CPU_BAR"), Style::new().tone(Tone::Warning).bold());
    let mut content = vec![ui::surface(header, inner, Tone::Surface1)];
    let (threads, start, end, page, pages) = filtered_threads_page(snapshot, tables);
    let total = threads.len();
    if threads.is_empty() {
        let message = if snapshot.threads.is_empty() {
            "Thread details unavailable"
        } else {
            "No threads match the current filter"
        };
        content.push(Line::new().styled(message, Style::new().tone(Tone::Muted)));
    } else {
        for (index, thread) in threads[start..end].iter().enumerate() {
            let name = util::truncate_display_width(&safe(&thread.name), 15);
            let name_padding = 15usize.saturating_sub(util::display_width(&name));
            let mut row = Line::new()
                .styled(format!("{:<5}", thread.tid), Style::new().tone(Tone::Info).bold())
                .styled(
                    format!("  {name}{}", " ".repeat(name_padding)),
                    Style::new().tone(Tone::Plain),
                )
                .styled(
                    format!(
                        "  {:>7}",
                        if thread.cpu_valid {
                            format!(
                                "{:>4}.{:02}",
                                thread.cpu_permyriad / 100,
                                thread.cpu_permyriad % 100
                            )
                        } else {
                            "N/A".to_string()
                        }
                    ),
                    Style::new().tone(if thread.cpu_valid {
                        cpu_tone(thread.cpu_permyriad)
                    } else {
                        Tone::Muted
                    }),
                )
                .styled(
                    format!("  {:<5}", thread.state),
                    Style::new().tone(state_tone(thread.state)).bold(),
                );
            if show_priority {
                let priority = if thread.priority_valid {
                    thread.priority.to_string()
                } else {
                    "N/A".to_string()
                };
                let nice =
                    if thread.nice_valid { thread.nice.to_string() } else { "N/A".to_string() };
                row = row
                    .styled(format!("  {:>5}", priority), Style::new().tone(Tone::Subtext))
                    .styled(format!("  {:>4}", nice), Style::new().tone(Tone::Subtext));
            }
            if show_affinity {
                let affinity =
                    if thread.affinity_valid { safe(&thread.affinity) } else { "N/A".to_string() };
                row = row.styled(format!("  {:<16}", affinity), Style::new().tone(Tone::Muted));
            }
            row = row.styled("  ", Style::new());
            if thread.cpu_valid {
                row = row.append(ui::gauge(
                    thread.cpu_permyriad,
                    ceiling,
                    bar_width,
                    cpu_tone(thread.cpu_permyriad),
                ));
            } else {
                row = row.styled("N/A", Style::new().tone(Tone::Muted));
            }
            let background = if index % 2 == 0 { Tone::Mantle } else { Tone::Base };
            row = row.truncate(inner);
            row = row.background(background);
            row = row.pad_to(inner, Style::new().background(background));
            content.push(row);
        }
    }
    content.push(
        Line::new()
            .styled(
                format!("Total threads: {}  ", snapshot.thread_count),
                Style::new().tone(Tone::Muted),
            )
            .styled(
                format!("CPU bar scale: 0..{}", percent(ceiling)),
                Style::new().tone(Tone::Subtext),
            )
            .truncate(inner),
    );
    content.push(table_footer(
        "Threads",
        total,
        start,
        end.saturating_sub(start),
        (page, pages),
        (tables.thread_sort.label(), tables.thread_filter.trim()),
        inner,
    ));
    if snapshot.threads.iter().any(|thread| thread.cpu_valid && thread.cpu_lifetime_average) {
        content.push(
            Line::new()
                .styled("CPU values are lifetime averages.", Style::new().tone(Tone::Warning))
                .truncate(inner),
        );
    }
    ui::panel_with_right(
        "Thread details",
        &format!("sort: {} · s change", tables.thread_sort.label()),
        &content,
        width,
    )
}

fn footer(snapshot: &Snapshot, view: View, width: usize, stale: bool) -> Line {
    let left = Line::new()
        .styled(" ● ", Style::new().tone(if stale { Tone::Danger } else { Tone::Success }))
        .styled(
            format!(
                "Snapshot end:   {}{}",
                snapshot.capture_finished_at,
                if stale { " (stale)" } else { "" }
            ),
            Style::new().tone(Tone::Muted),
        );
    let right = Line::new().styled(
        format!("{}  •  {}", view.name(), snapshot.capture_finished_at),
        Style::new().tone(Tone::Subtext),
    );
    let content = if width < 60 { left } else { ui::split(left, right, width) };
    ui::surface(content, width.max(1), Tone::Crust)
}

fn overview(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    width: usize,
    show_details: bool,
) -> Vec<Line> {
    let cpu_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.basic.cpu_valid.then_some(item.basic.cpu_permyriad)
    });
    let rss_values = history_series(history, MAX_SNAPSHOTS, |item| item.memory_pressure.rss_kb);
    let rx_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.rx_bps)
    });
    let tx_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.tx_bps)
    });
    let read_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.io_stats.rates_valid.then_some(item.io_stats.read_bps)
    });
    let write_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.io_stats.rates_valid.then_some(item.io_stats.write_bps)
    });
    let cpu_scale = cpu_ceiling(history);
    let rss_scale = rss_ceiling(history);
    let rx_scale = rate_ceiling(history, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.rx_bps)
    });
    let tx_scale = rate_ceiling(history, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.tx_bps)
    });
    let read_scale =
        rate_ceiling(history, |item| item.io_stats.rates_valid.then_some(item.io_stats.read_bps));
    let write_scale =
        rate_ceiling(history, |item| item.io_stats.rates_valid.then_some(item.io_stats.write_bps));
    let network_scale = rx_scale.max(tx_scale).max(1);
    let io_scale = read_scale.max(write_scale).max(1);

    let columns = columns_for(width, 4);
    let gap = 1;
    let card_width = grid_card_width(width, columns, gap);
    let inner = card_width.saturating_sub(4).max(1);

    let cpu_value = if snapshot.basic.cpu_valid {
        percent(snapshot.basic.cpu_permyriad)
    } else {
        "N/A".to_string()
    };
    let cpu_ratio = snapshot.basic.cpu_valid.then_some((snapshot.basic.cpu_permyriad, cpu_scale));
    let cpu_mode = if !snapshot.basic.cpu_valid {
        "unavailable"
    } else if snapshot.basic.cpu_lifetime_average {
        "lifetime average"
    } else {
        "live sample"
    };
    let cpu_card = chart_card(
        "CPU",
        &format!("(scale 0..{})", percent(cpu_scale)),
        primary_value(cpu_value, cpu_ratio, cpu_tone(snapshot.basic.cpu_permyriad), inner),
        chart_lines(&cpu_values, cpu_scale, inner, Tone::Accent),
        split_line(
            Line::new().styled(cpu_mode, Style::new().tone(Tone::Muted)),
            Line::new()
                .styled(format!("{} samples", cpu_values.len()), Style::new().tone(Tone::Subtext)),
            inner,
        ),
        card_width,
    );

    let memory_primary = primary_value(
        optional_kb(snapshot.memory_pressure.rss_kb),
        optional_ratio(snapshot.memory_pressure.rss_kb, rss_scale),
        Tone::Info,
        inner,
    );
    let memory_card = chart_card(
        "Memory",
        &format!("(RSS scale 0..{})", kb(rss_scale)),
        memory_primary,
        chart_lines(&rss_values, rss_scale, inner, Tone::Info),
        split_line(
            Line::new().styled(
                format!("VSZ {}", optional_kb(snapshot.memory_pressure.vsz_kb)),
                Style::new().tone(Tone::Muted),
            ),
            Line::new().styled(
                format!("Swap {}", optional_kb(snapshot.memory_pressure.swap_kb)),
                Style::new().tone(Tone::Subtext),
            ),
            inner,
        ),
        card_width,
    );

    let network_reason = snapshot.network_brief.rate_reason.label();
    let rx_label = if snapshot.network_brief.rates_valid {
        rate(snapshot.network_brief.rx_bps)
    } else {
        format!("N/A ({network_reason})")
    };
    let tx_label = if snapshot.network_brief.rates_valid {
        rate(snapshot.network_brief.tx_bps)
    } else {
        format!("N/A ({network_reason})")
    };
    let network_card = dual_chart_card(
        "Network",
        &format!("shared 0..{}", rate(network_scale)),
        labeled("↓ RX ", rx_label, Tone::Success),
        labeled("↑ TX ", tx_label, Tone::Sapphire),
        paired_chart_lines(
            &rx_values,
            &tx_values,
            network_scale,
            inner,
            ["rx", "tx"],
            [Tone::Success, Tone::Sapphire],
        ),
        card_width,
    );

    let read_label = if snapshot.io_stats.rates_valid {
        rate(snapshot.io_stats.read_bps)
    } else {
        "N/A".to_string()
    };
    let write_label = if snapshot.io_stats.rates_valid {
        rate(snapshot.io_stats.write_bps)
    } else {
        "N/A".to_string()
    };
    let io_card = if snapshot.io_stats.available {
        dual_chart_card(
            "I/O",
            &format!("shared 0..{}", rate(io_scale)),
            labeled("Read   ", read_label, Tone::Warning),
            labeled("Write  ", write_label, Tone::Peach),
            paired_chart_lines(
                &read_values,
                &write_values,
                io_scale,
                inner,
                ["r", "w"],
                [Tone::Warning, Tone::Peach],
            ),
            card_width,
        )
    } else {
        ui::metric_card_with_body(
            "I/O",
            &format!("shared 0..{}", rate(io_scale)),
            metric_body(vec![
                labeled("Read   ", read_label, Tone::Warning),
                labeled("Write  ", write_label, Tone::Peach),
                Line::new()
                    .styled(
                        format!("N/A ({})", io_reason(snapshot)),
                        Style::new().tone(Tone::Muted),
                    )
                    .truncate(inner),
            ]),
            card_width,
        )
    };

    let cards = vec![cpu_card, memory_card, network_card, io_card];
    let mut lines = card_grid(cards, columns, gap);
    lines.push(Line::new());
    lines.extend(cgroup_panel(snapshot, width));
    if !show_details {
        lines.push(Line::new());
        lines.extend(process_panel(snapshot, width));
        lines.push(Line::new());
        lines.push(
            Line::new()
                .styled(
                    "Secondary panels hidden · press d to expand",
                    Style::new().tone(Tone::Muted),
                )
                .truncate(width),
        );
        return lines;
    }

    if width >= 100 {
        let panel_width = grid_card_width(width, 2, gap);
        let left = process_panel(snapshot, panel_width);
        let right = thread_hotspots_panel(snapshot, panel_width);
        lines.push(Line::new());
        lines.extend(ui::join_horizontal(&[left, right], gap));
    } else {
        lines.push(Line::new());
        lines.extend(process_panel(snapshot, width));
        lines.push(Line::new());
        lines.extend(thread_hotspots_panel(snapshot, width));
    }
    lines
}

fn memory_view(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    width: usize,
    show_details: bool,
) -> Vec<Line> {
    let rss_scale = rss_ceiling(history);
    let rss_values = history_series(history, MAX_SNAPSHOTS, |item| item.memory_pressure.rss_kb);
    let vsz_values = history_series(history, MAX_SNAPSHOTS, |item| item.memory_pressure.vsz_kb);
    let vsz_scale =
        util::byte_scale_ceiling(history_max(history, |item| item.memory_pressure.vsz_kb));
    let swap_values = history_series(history, MAX_SNAPSHOTS, |item| item.memory_pressure.swap_kb);
    let swap_scale =
        util::byte_scale_ceiling(history_max(history, |item| item.memory_pressure.swap_kb));
    let columns = columns_for(width, 4);
    let gap = 1;
    let card_width = grid_card_width(width, columns, gap);
    let inner = card_width.saturating_sub(4).max(1);
    let memory = &snapshot.memory_pressure;
    let rss_card = chart_card(
        "Resident",
        "RSS",
        primary_value(
            optional_kb(memory.rss_kb),
            optional_ratio(memory.rss_kb, rss_scale),
            Tone::Info,
            inner,
        ),
        chart_lines(&rss_values, rss_scale, inner, Tone::Info),
        split_line(
            Line::new().styled(
                format!("Anon {}", optional_kb(memory.anon_kb)),
                Style::new().tone(Tone::Muted),
            ),
            Line::new().styled(
                format!("File {}", optional_kb(memory.file_kb)),
                Style::new().tone(Tone::Subtext),
            ),
            inner,
        ),
        card_width,
    );
    let vsz_card = chart_card(
        "Virtual",
        "VSZ",
        primary_value(optional_kb(memory.vsz_kb), None, Tone::Sky, inner),
        chart_lines(&vsz_values, vsz_scale, inner, Tone::Sky),
        split_line(
            Line::new().styled(
                format!("Swap {}", optional_kb(memory.swap_kb)),
                Style::new().tone(Tone::Muted),
            ),
            Line::new().styled(
                format!("Shared {}", optional_kb(memory.shmem_kb)),
                Style::new().tone(Tone::Subtext),
            ),
            inner,
        ),
        card_width,
    );
    let swap_card = chart_card(
        "Swap",
        "used",
        primary_value(optional_kb(memory.swap_kb), None, Tone::Peach, inner),
        chart_lines(&swap_values, swap_scale, inner, Tone::Peach),
        split_line(
            Line::new().styled(
                format!(
                    "OOM {}",
                    memory
                        .oom_score_adj
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "N/A".to_string())
                ),
                Style::new().tone(Tone::Muted),
            ),
            Line::new().styled(
                format!("RSS {}", optional_kb(memory.rss_kb)),
                Style::new().tone(Tone::Subtext),
            ),
            inner,
        ),
        card_width,
    );
    let total_faults = util::calculate_total_faults(memory.major_faults, memory.minor_faults);
    let fault_card = ui::metric_card_with_body(
        "Page faults",
        "counters",
        metric_body(vec![
            primary_value(total_faults.to_string(), None, Tone::Warning, inner),
            labeled("Major ", memory.major_faults.to_string(), Tone::Warning),
            labeled("Minor ", memory.minor_faults.to_string(), Tone::Subtext),
        ]),
        card_width,
    );
    let mut lines = card_grid(vec![rss_card, vsz_card, swap_card, fault_card], columns, gap);
    lines.push(Line::new());
    lines.extend(cgroup_panel(snapshot, width));
    lines.push(Line::new());
    if width >= 100 {
        let panel_width = grid_card_width(width, 2, gap);
        let left = memory_pressure_panel(snapshot, panel_width);
        let right = memory_layout_panel(snapshot, panel_width);
        lines.extend(ui::join_horizontal(&[left, right], gap));
    } else {
        lines.extend(memory_pressure_panel(snapshot, width));
        lines.push(Line::new());
        lines.extend(memory_layout_panel(snapshot, width));
    }
    if show_details {
        lines.push(Line::new());
        lines.extend(memory_regions_panel(snapshot, width));
    } else {
        lines.push(Line::new());
        lines.push(
            Line::new()
                .styled("Memory regions hidden · press d to expand", Style::new().tone(Tone::Muted))
                .truncate(width),
        );
    }
    lines
}

fn network_view(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    width: usize,
    tables: &TableViewState,
    show_details: bool,
) -> Vec<Line> {
    let network = &snapshot.network_brief;
    let rx_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.rx_bps)
    });
    let tx_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.tx_bps)
    });
    let rx_scale = rate_ceiling(history, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.rx_bps)
    });
    let tx_scale = rate_ceiling(history, |item| {
        item.network_brief.rates_valid.then_some(item.network_brief.tx_bps)
    });
    let network_scale = rx_scale.max(tx_scale).max(1);
    let columns = columns_for(width, 4);
    let gap = 1;
    let card_width = grid_card_width(width, columns, gap);
    let inner = card_width.saturating_sub(4).max(1);
    let rx_label = if network.rates_valid { rate(network.rx_bps) } else { "N/A".to_string() };
    let tx_label = if network.rates_valid { rate(network.tx_bps) } else { "N/A".to_string() };
    let sockets_value = if network.fd_scan_available {
        network.sockets_total.to_string()
    } else {
        "N/A".to_string()
    };
    let inventory_state = if network.inventory_complete {
        "complete"
    } else if network.fd_scan_available {
        "partial"
    } else {
        "unavailable"
    };
    let tcp =
        if network.tcp_counts_complete() { network.tcp_count.to_string() } else { "?".to_string() };
    let udp =
        if network.udp_counts_complete() { network.udp_count.to_string() } else { "?".to_string() };
    let unix = if network.unix_counts_complete() {
        network.unix_count.to_string()
    } else {
        "?".to_string()
    };
    let other =
        if network.inventory_complete { network.other_count.to_string() } else { "?".to_string() };
    let sockets_card = ui::metric_card_with_body(
        "Sockets",
        inventory_state,
        metric_body(vec![
            primary_value(
                sockets_value,
                None,
                if network.fd_scan_available { Tone::Accent } else { Tone::Muted },
                inner,
            ),
            labeled("TCP ", format!("{tcp}  UDP {udp}"), Tone::Success),
            labeled("Unix ", format!("{unix}  Other {other}"), Tone::Subtext),
        ]),
        card_width,
    );
    let rx_card = chart_card(
        "Receive",
        "TCP RX/s",
        primary_value(rx_label, None, Tone::Success, inner),
        chart_lines(&rx_values, network_scale, inner, Tone::Success),
        Line::new().styled(
            if network.rates_valid {
                format!("RX/TX shared scale 0..{}", rate(network_scale))
            } else {
                format!("N/A ({})", network.rate_reason.label())
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let tx_card = chart_card(
        "Transmit",
        "TCP TX/s",
        primary_value(tx_label, None, Tone::Sapphire, inner),
        chart_lines(&tx_values, network_scale, inner, Tone::Sapphire),
        Line::new().styled(
            if network.rates_valid {
                format!("RX/TX shared scale 0..{}", rate(network_scale))
            } else {
                format!("N/A ({})", network.rate_reason.label())
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let queues_complete = network.tcp_counts_complete();
    let queue_rx =
        if queues_complete { network.tcp_queue_rx_bytes.to_string() } else { "N/A".to_string() };
    let queue_tx =
        if queues_complete { network.tcp_queue_tx_bytes.to_string() } else { "N/A".to_string() };
    let drops_card = ui::metric_card_with_body(
        "Drops",
        "UDP",
        metric_body(vec![
            primary_value(
                if network.drops_complete { network.drops.to_string() } else { "N/A".to_string() },
                None,
                if network.drops_complete { Tone::Warning } else { Tone::Muted },
                inner,
            ),
            labeled("Queue RX ", queue_rx, Tone::Subtext),
            labeled("Queue TX ", queue_tx, Tone::Subtext),
        ]),
        card_width,
    );
    let mut lines = card_grid(vec![sockets_card, rx_card, tx_card, drops_card], columns, gap);
    lines.push(Line::new());
    if width >= 110 {
        let panel_width = grid_card_width(width, 2, gap);
        let left = network_inventory_panel(network, panel_width);
        let right = network_counters_panel(network, panel_width);
        lines.extend(ui::join_horizontal(&[left, right], gap));
    } else {
        lines.extend(network_inventory_panel(network, width));
        lines.push(Line::new());
        lines.extend(network_counters_panel(network, width));
    }
    if show_details {
        lines.push(Line::new());
        lines.extend(top_talkers_panel(network, width));
    } else {
        lines.push(Line::new());
        lines.push(
            Line::new()
                .styled("Top talkers hidden · press d to expand", Style::new().tone(Tone::Muted))
                .truncate(width),
        );
    }
    lines.push(Line::new());
    lines.extend(sockets_panel(snapshot, width, tables));
    lines
}

fn io_view(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    width: usize,
    show_details: bool,
) -> Vec<Line> {
    let io = &snapshot.io_stats;
    if !io.available {
        return ui::notice(
            "I/O accounting",
            &format!("status: unavailable ({})", render::io_unavailable_reason(io.error.as_ref())),
            width,
            Tone::Warning,
        );
    }
    let read_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.io_stats.rates_valid.then_some(item.io_stats.read_bps)
    });
    let write_values = history_series(history, MAX_SNAPSHOTS, |item| {
        item.io_stats.rates_valid.then_some(item.io_stats.write_bps)
    });
    let read_scale =
        rate_ceiling(history, |item| item.io_stats.rates_valid.then_some(item.io_stats.read_bps));
    let write_scale =
        rate_ceiling(history, |item| item.io_stats.rates_valid.then_some(item.io_stats.write_bps));
    let io_scale = read_scale.max(write_scale).max(1);
    let columns = columns_for(width, 4);
    let gap = 1;
    let card_width = grid_card_width(width, columns, gap);
    let inner = card_width.saturating_sub(4).max(1);
    let read_label = if io.rates_valid { rate(io.read_bps) } else { "N/A".to_string() };
    let write_label = if io.rates_valid { rate(io.write_bps) } else { "N/A".to_string() };
    let read_card = chart_card(
        "Read rate",
        "block device",
        primary_value(read_label, None, Tone::Warning, inner),
        chart_lines(&read_values, io_scale, inner, Tone::Warning),
        Line::new().styled(
            if io.rates_valid {
                format!("R/W shared scale 0..{}", rate(io_scale))
            } else {
                format!("N/A ({})", io_card_reason(snapshot))
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let write_card = chart_card(
        "Write rate",
        "block device",
        primary_value(write_label, None, Tone::Peach, inner),
        chart_lines(&write_values, io_scale, inner, Tone::Peach),
        Line::new().styled(
            if io.rates_valid {
                format!("R/W shared scale 0..{}", rate(io_scale))
            } else {
                format!("N/A ({})", io_card_reason(snapshot))
            },
            Style::new().tone(Tone::Muted),
        ),
        card_width,
    );
    let read_total = ui::metric_card_with_body(
        "Read total",
        "read_bytes",
        metric_body(vec![
            primary_value(util::format_size_with_unit(io.read_bytes), None, Tone::Info, inner),
            labeled("rchar ", util::format_size_with_unit(io.rchar), Tone::Subtext),
            labeled("syscr ", io.syscr.to_string(), Tone::Muted),
        ]),
        card_width,
    );
    let write_total = ui::metric_card_with_body(
        "Write total",
        "write_bytes",
        metric_body(vec![
            primary_value(util::format_size_with_unit(io.write_bytes), None, Tone::Sapphire, inner),
            labeled("wchar ", util::format_size_with_unit(io.wchar), Tone::Subtext),
            labeled("syscw ", io.syscw.to_string(), Tone::Muted),
        ]),
        card_width,
    );
    let mut lines = card_grid(vec![read_card, write_card, read_total, write_total], columns, gap);
    if show_details {
        lines.push(Line::new());
        lines.extend(io_details_panel(snapshot, width));
    } else {
        lines.push(Line::new());
        lines.push(
            Line::new()
                .styled("I/O details hidden · press d to expand", Style::new().tone(Tone::Muted))
                .truncate(width),
        );
    }
    lines
}

fn threads_view(
    snapshot: &Snapshot,
    width: usize,
    tables: &TableViewState,
    show_details: bool,
) -> Vec<Line> {
    let total = snapshot.thread_count;
    let valid = snapshot.threads.iter().filter(|thread| thread.cpu_valid).count();
    let hottest = top_hotspots(&snapshot.threads).into_iter().find(|thread| thread.cpu_valid);
    let ceiling = util::cpu_scale_ceiling(
        snapshot
            .threads
            .iter()
            .filter(|thread| thread.cpu_valid)
            .map(|thread| thread.cpu_permyriad)
            .max()
            .unwrap_or(0),
    );
    let columns = columns_for(width, 4);
    let gap = 1;
    let card_width = grid_card_width(width, columns, gap);
    let inner = card_width.saturating_sub(4).max(1);
    let total_card = ui::metric_card(
        "Threads",
        "process",
        primary_value(total.to_string(), None, Tone::Accent, inner),
        labeled("Visible ", snapshot.threads.len().to_string(), Tone::Subtext),
        Line::new().styled("kernel task entries", Style::new().tone(Tone::Muted)),
        card_width,
    );
    let active_card = ui::metric_card(
        "Sampled",
        "CPU valid",
        primary_value(valid.to_string(), None, Tone::Success, inner),
        labeled("Invalid ", snapshot.threads.len().saturating_sub(valid).to_string(), Tone::Muted),
        Line::new().styled("current refresh", Style::new().tone(Tone::Muted)),
        card_width,
    );
    let hottest_card = ui::metric_card(
        "Hottest thread",
        "by CPU",
        primary_value(
            hottest
                .map(|thread| format!("{}  {}", thread.tid, percent(thread.cpu_permyriad)))
                .unwrap_or_else(|| "N/A".to_string()),
            None,
            Tone::Danger,
            inner,
        ),
        Line::new().styled(
            hottest
                .map(|thread| safe(&thread.name))
                .unwrap_or_else(|| "no valid CPU samples".to_string()),
            Style::new().tone(Tone::Subtext),
        ),
        Line::new()
            .styled(format!("scale 0..{}", percent(ceiling)), Style::new().tone(Tone::Muted)),
        card_width,
    );
    let states = snapshot.threads.iter().fold((0usize, 0usize, 0usize), |mut counts, thread| {
        match thread.state {
            'R' => counts.0 += 1,
            'S' | 'I' => counts.1 += 1,
            'D' => counts.2 += 1,
            _ => {}
        }
        counts
    });
    let state_card = ui::metric_card(
        "States",
        "R / S / D",
        primary_value(format!("{} running", states.0), None, Tone::Success, inner),
        labeled("Sleeping ", states.1.to_string(), Tone::Muted),
        labeled("Disk wait ", states.2.to_string(), Tone::Warning),
        card_width,
    );
    let mut lines = if show_details {
        let mut lines =
            card_grid(vec![total_card, active_card, hottest_card, state_card], columns, gap);
        lines.push(Line::new());
        lines
    } else {
        vec![
            Line::new()
                .styled("Thread summary hidden · press d to expand", Style::new().tone(Tone::Muted))
                .truncate(width),
            Line::new(),
        ]
    };
    lines.extend(thread_table_panel(snapshot, width, tables));
    lines
}

#[cfg(test)]
pub(crate) fn render(snapshot: &Snapshot, history: &[&Snapshot], width: usize) -> String {
    render_with_status(
        snapshot,
        snapshot.view,
        history,
        width,
        false,
        &TableViewState::default(),
        true,
    )
}

#[cfg(test)]
pub(crate) fn render_live(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    width: usize,
    stale: bool,
    tables: &TableViewState,
    show_details: bool,
) -> String {
    render_with_status(snapshot, snapshot.view, history, width, stale, tables, show_details)
}

pub(crate) fn render_live_for_view(
    snapshot: &Snapshot,
    view: View,
    history: &[&Snapshot],
    width: usize,
    stale: bool,
    tables: &TableViewState,
    show_details: bool,
) -> String {
    render_with_status(snapshot, view, history, width, stale, tables, show_details)
}

fn render_with_status(
    snapshot: &Snapshot,
    view: View,
    history: &[&Snapshot],
    width: usize,
    stale: bool,
    tables: &TableViewState,
    show_details: bool,
) -> String {
    let width = width.max(1);
    let mut lines = match view {
        View::Overview => overview(snapshot, history, width, show_details),
        View::Memory => memory_view(snapshot, history, width, show_details),
        View::Network => network_view(snapshot, history, width, tables, show_details),
        View::Io => io_view(snapshot, history, width, show_details),
        View::Threads => threads_view(snapshot, width, tables, show_details),
    };
    lines.push(Line::new());
    lines.push(footer(snapshot, view, width, stale));
    lines
        .iter()
        .map(|line| {
            let mut line = line.clone().truncate(width);
            if line.width() < width {
                line = line.pad_to(width, Style::new());
            }
            line.render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn render_error_banner(error: &str, width: usize) -> String {
    ui::notice("Capture error", error, width, Tone::Danger)
        .iter()
        .map(|line| line.clone().truncate(width.max(1)).render())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn section_title(view: View) -> (&'static str, Tone) {
    (view.name(), section_tone(view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::{BasicInfo, IoStats, MemoryLayout, MemoryPressure, NetworkBrief};

    fn snapshot(view: View) -> Snapshot {
        Snapshot {
            pid: "123".to_string(),
            view,
            captured_at: "12:00:00".to_string(),
            capture_finished_at: "12:00:01".to_string(),
            basic: BasicInfo {
                pid: 123,
                comm: "demo".to_string(),
                cmdline: "/bin/demo --serve".to_string(),
                cpu_permyriad: 4_567,
                cpu_valid: true,
                cpu_lifetime_average: true,
                ..Default::default()
            },
            memory_pressure: MemoryPressure {
                rss_kb: Some(2_048),
                anon_kb: Some(1_024),
                file_kb: Some(512),
                shmem_kb: Some(512),
                vsz_kb: Some(8_192),
                swap_kb: Some(128),
                major_faults: 2,
                minor_faults: 30,
                oom_score_adj: Some(-100),
            },
            memory_layout: MemoryLayout {
                code_start: 0x1000,
                code_end: 0x3000,
                data_start: 0x4000,
                data_end: 0x5000,
                bss_start: 0x5000,
                bss_end: 0x6000,
                heap_start: 0x7000,
                heap_end: 0x9000,
                stack_end: 0x10000,
                stack_start: 0x12000,
                elf_base: 0x1000,
            },
            network_brief: NetworkBrief {
                sockets_total: 4,
                socket_fds: 5,
                tcp_count: 2,
                udp_count: 1,
                unix_count: 1,
                inventory_complete: true,
                inventory_stable: true,
                fd_scan_available: true,
                fd_scan_complete: true,
                drops_complete: true,
                ..Default::default()
            },
            sockets: Vec::new(),
            io_stats: IoStats {
                available: true,
                rchar: 4096,
                wchar: 8192,
                syscr: 3,
                syscw: 4,
                read_bytes: 4096,
                write_bytes: 8192,
                ..Default::default()
            },
            threads: vec![
                ThreadInfo {
                    tid: 123,
                    name: "main".to_string(),
                    cpu_permyriad: 4_567,
                    cpu_valid: true,
                    state: 'R',
                    priority_valid: true,
                    priority: 20,
                    nice_valid: true,
                    nice: 0,
                    affinity_valid: true,
                    affinity: "0-7".to_string(),
                    ..Default::default()
                },
                ThreadInfo {
                    tid: 124,
                    name: "worker".to_string(),
                    cpu_permyriad: 500,
                    cpu_valid: true,
                    state: 'S',
                    priority_valid: true,
                    priority: 20,
                    nice_valid: true,
                    nice: 0,
                    affinity_valid: true,
                    affinity: "0-7".to_string(),
                    ..Default::default()
                },
            ],
            thread_count: 2,
            ..Snapshot::default()
        }
    }

    #[test]
    fn every_view_renders_bounded_cards_and_content() {
        for view in [View::Overview, View::Memory, View::Network, View::Io, View::Threads] {
            let snapshot = snapshot(view);
            for width in [24, 48, 80, 132] {
                let rendered = render(&snapshot, &[&snapshot], width);
                for line in rendered.lines() {
                    let plain = ui::strip_ansi(line);
                    assert!(
                        util::display_width(&plain) <= width,
                        "{view:?} width {width} overflowed: {plain}"
                    );
                }
                assert!(
                    ui::strip_ansi(&rendered).contains("Snapshot end:"),
                    "missing footer for {view:?} at width {width}:\n{rendered}"
                );
            }
        }
    }

    #[test]
    fn overview_retains_cpu_network_and_process_context() {
        let snapshot = snapshot(View::Overview);
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 100));
        assert!(rendered.contains("45.67%"));
        assert!(rendered.contains("top 2 shown by CPU"));
        assert!(rendered.contains("CPU Usage (lifetime avg): 45.67%"));
        assert!(rendered.contains("N/A (needs two live samples)"));
        assert!(rendered.contains("/bin/demo --serve"));
        assert!(rendered.contains("Total threads: 2"));
    }

    #[test]
    fn wide_thread_names_keep_rows_bounded() {
        let mut snapshot = snapshot(View::Threads);
        for thread in &mut snapshot.threads {
            thread.name = "界界界worker".to_string();
        }
        let tables = TableViewState::default();
        for width in [24, 32, 48, 80, 130] {
            let panels = [
                thread_table_panel(&snapshot, width, &tables),
                thread_hotspots_panel(&snapshot, width),
            ];
            for lines in panels {
                assert!(lines.iter().all(|line| line.width() <= width));
                let rendered = lines
                    .iter()
                    .map(|line| ui::strip_ansi(&line.render()))
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(rendered.contains('R'), "width {width}:\n{rendered}");
                assert!(rendered.contains('S'), "width {width}:\n{rendered}");
            }
        }
    }

    #[test]
    fn unavailable_memory_fields_stay_na_in_classic_views() {
        for view in [View::Overview, View::Memory] {
            let mut snapshot = snapshot(view);
            snapshot.memory_pressure = MemoryPressure::default();
            let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 120));
            assert!(rendered.contains("N/A"), "{view:?}:\n{rendered}");
            assert!(!rendered.contains("RSS 0 B"), "{view:?}:\n{rendered}");
            assert!(!rendered.contains("Anon 0 B"), "{view:?}:\n{rendered}");
            assert!(!rendered.contains("Swap 0 B"), "{view:?}:\n{rendered}");
        }
    }

    #[test]
    fn unavailable_io_stays_explicit() {
        let mut snapshot = snapshot(View::Io);
        snapshot.io_stats = IoStats::default();
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 90));
        assert!(rendered.contains("status: unavailable"));
        assert!(!rendered.contains("read_bytes: 0 B"));
    }

    #[test]
    fn thread_table_has_semantic_states_and_bars() {
        let snapshot = snapshot(View::Threads);
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 130));
        assert!(rendered.contains("main"));
        assert!(rendered.contains("worker"));
        assert!(rendered.contains("CPU_AFFINITY"));
        assert!(rendered.contains("0-7"));
        assert!(rendered.contains("▰") || rendered.contains("▱"));
    }

    #[test]
    fn compact_thread_views_keep_cpu_and_state_visible() {
        let thread_snapshot = snapshot(View::Threads);
        for width in [24, 32, 48] {
            let table = thread_table_panel(&thread_snapshot, width, &TableViewState::default());
            assert!(table.iter().all(|line| line.width() <= width));
            let table = table
                .iter()
                .map(|line| ui::strip_ansi(&line.render()))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(table.contains("CPU%"), "width {width}:\n{table}");
            assert!(table.contains("46%"), "width {width}:\n{table}");
            assert!(table.contains("R"), "width {width}:\n{table}");
            assert!(table.contains("S"), "width {width}:\n{table}");
        }

        let overview = snapshot(View::Overview);
        for width in [24, 32, 48] {
            let hotspots = thread_hotspots_panel(&overview, width);
            assert!(hotspots.iter().all(|line| line.width() <= width));
            let hotspots = hotspots
                .iter()
                .map(|line| ui::strip_ansi(&line.render()))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(hotspots.contains("46%"), "width {width}:\n{hotspots}");
            assert!(hotspots.contains("R"), "width {width}:\n{hotspots}");
            assert!(hotspots.contains("S"), "width {width}:\n{hotspots}");
        }
    }

    #[test]
    fn network_inventory_reports_partial_state() {
        let mut snapshot = snapshot(View::Network);
        snapshot.network_brief.inventory_complete = false;
        snapshot.network_brief.fd_scan_complete = false;
        snapshot.network_brief.fd_scan_available = false;
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 120));
        assert!(rendered.contains("Inventory: partial"));
        assert!(rendered.contains("Socket inventory unavailable"));
    }
    #[test]
    fn network_and_io_trends_share_labeled_scales() {
        let mut snapshot = snapshot(View::Overview);
        snapshot.network_brief.rates_valid = true;
        snapshot.network_brief.rx_bps = 1_000;
        snapshot.network_brief.tx_bps = 5_000;
        snapshot.io_stats.rates_valid = true;
        snapshot.io_stats.read_bps = 2_000;
        snapshot.io_stats.write_bps = 8_000;
        let rendered = ui::strip_ansi(&render(&snapshot, &[&snapshot], 140));
        assert!(rendered.contains("Network") && rendered.contains("shared 0.."));
        assert!(rendered.contains("I/O"));
    }

    #[test]
    fn chart_cards_use_tall_plots_and_label_paired_first_rows() {
        let values = (0..12).map(|value| Some(value * 1_000)).collect::<Vec<_>>();
        let chart = chart_lines(&values, 11_000, 12, Tone::Accent);
        assert_eq!(chart.len(), CHART_HEIGHT);
        assert!(chart.iter().all(|line| line.width() <= 12));
        let chart_rows = render_lines(&chart);
        assert!(chart_rows
            .lines()
            .take(CHART_HEIGHT - 1)
            .any(|row| { row.chars().any(|symbol| symbol != ' ') }));

        let paired = paired_chart_lines(
            &values,
            &values,
            11_000,
            40,
            ["rx", "tx"],
            [Tone::Success, Tone::Info],
        );
        assert_eq!(paired.len(), CHART_HEIGHT);
        assert!(paired.iter().all(|line| line.width() <= 40));
        let paired_rows = render_lines(&paired);
        let rows = paired_rows.lines().collect::<Vec<_>>();
        assert!(rows[0].contains("rx") && rows[0].contains("tx"));
        assert!(rows.iter().skip(1).all(|row| !row.contains("rx") && !row.contains("tx")));
    }

    #[test]
    fn thread_table_sort_filter_and_pagination_are_bounded() {
        let mut snapshot = snapshot(View::Threads);
        snapshot.threads = (0..300)
            .map(|index| ThreadInfo {
                tid: index + 1,
                name: format!("worker-{index}"),
                cpu_permyriad: index as u64 * 100,
                cpu_valid: true,
                state: if index % 2 == 0 { 'R' } else { 'S' },
                ..Default::default()
            })
            .collect();
        snapshot.thread_count = snapshot.threads.len() as u64;
        for width in [48, 130] {
            let mut tables = TableViewState { thread_sort: ThreadSort::Cpu, ..Default::default() };
            let first = render_lines(&thread_table_panel(&snapshot, width, &tables));
            assert!(first.contains("worker-299"), "{first}");
            assert!(!first.contains("worker-171"), "{first}");
            if width >= 60 {
                assert!(first.contains("Threads: 1-128 of 300"), "{first}");
                assert!(first.contains("page 1/3"), "{first}");
            } else {
                assert!(first.contains("Threads: 1-128/300"), "{first}");
                assert!(first.contains("1/3"), "{first}");
            }

            tables.thread_page = 1;
            let second = render_lines(&thread_table_panel(&snapshot, width, &tables));
            assert!(second.contains("worker-171"), "{second}");
            if width >= 60 {
                assert!(second.contains("Threads: 129-256 of 300"), "{second}");
                assert!(second.contains("page 2/3"), "{second}");
            } else {
                assert!(second.contains("Threads: 129-256/300"), "{second}");
                assert!(second.contains("2/3"), "{second}");
            }

            tables.thread_filter = "worker-299".to_string();
            tables.thread_page = 99;
            let filtered = render_lines(&thread_table_panel(&snapshot, width, &tables));
            assert!(filtered.contains("worker-299"), "{filtered}");
            assert!(!filtered.contains("worker-298"), "{filtered}");
            if width >= 60 {
                assert!(filtered.contains("filter \"worker-299\""), "{filtered}");
            } else {
                assert!(filtered.contains("f:\"worker-299\""), "{filtered}");
            }
        }
    }

    #[test]
    fn classic_section_rendering_uses_ui_view_before_next_capture() {
        let snapshot = snapshot(View::Overview);
        let tables = TableViewState::default();
        let memory = ui::strip_ansi(&render_live_for_view(
            &snapshot,
            View::Memory,
            &[&snapshot],
            100,
            false,
            &tables,
            true,
        ));
        assert!(memory.contains("Memory layout"), "{memory}");
        assert!(memory.contains("Memory  •"), "{memory}");

        let network = ui::strip_ansi(&render_live_for_view(
            &snapshot,
            View::Network,
            &[&snapshot],
            100,
            false,
            &tables,
            true,
        ));
        assert!(network.contains("Network"), "{network}");
        assert!(!network.contains("Memory layout"), "{network}");
    }

    #[test]
    fn compact_live_mode_can_hide_secondary_cards_without_hiding_tables() {
        let thread_snapshot = snapshot(View::Threads);
        let tables = TableViewState::default();
        let expanded = ui::strip_ansi(&render_live(
            &thread_snapshot,
            &[&thread_snapshot],
            100,
            false,
            &tables,
            true,
        ));
        let compact = ui::strip_ansi(&render_live(
            &thread_snapshot,
            &[&thread_snapshot],
            100,
            false,
            &tables,
            false,
        ));
        assert!(expanded.contains("Thread details"));
        assert!(compact.contains("Thread summary hidden · press d to expand"));
        assert!(compact.contains("Thread details"));

        let overview = snapshot(View::Overview);
        let compact =
            ui::strip_ansi(&render_live(&overview, &[&overview], 100, false, &tables, false));
        assert!(compact.contains("CPU Usage (lifetime avg):"));
        assert!(compact.contains("Secondary panels hidden · press d to expand"));
    }

    fn render_lines(lines: &[Line]) -> String {
        lines.iter().map(|line| ui::strip_ansi(&line.render())).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn socket_table_sorts_and_filters_by_protocol_state_and_endpoints() {
        let mut snapshot = snapshot(View::Network);
        snapshot.sockets = vec![
            SocketInfo {
                fd: 1,
                proto: "TCP".to_string(),
                state: "LISTEN".to_string(),
                local: "0.0.0.0:80".to_string(),
                remote: "*".to_string(),
                rx_bytes: 10,
                tx_bytes: 5,
                ..Default::default()
            },
            SocketInfo {
                fd: 2,
                proto: "TCP".to_string(),
                state: "ESTABLISHED".to_string(),
                local: "10.0.0.1:443".to_string(),
                remote: "10.0.0.2:50000".to_string(),
                rx_bytes: 100,
                tx_bytes: 50,
                ..Default::default()
            },
            SocketInfo {
                fd: 3,
                proto: "UDP".to_string(),
                state: "UNCONN".to_string(),
                local: "127.0.0.1:53".to_string(),
                remote: "*".to_string(),
                rx_bytes: 50,
                tx_bytes: 100,
                ..Default::default()
            },
        ];
        let mut tables =
            TableViewState { socket_page: 3, socket_sort: SocketSort::Rx, ..Default::default() };
        let fds =
            filtered_sockets(&snapshot, &tables).iter().map(|socket| socket.fd).collect::<Vec<_>>();
        assert_eq!(fds, [2, 3, 1]);
        tables.set_socket_filter("udp".to_string());
        assert_eq!(tables.socket_page, 0);
        let fds =
            filtered_sockets(&snapshot, &tables).iter().map(|socket| socket.fd).collect::<Vec<_>>();
        assert_eq!(fds, [3]);
        tables.set_socket_filter(String::new());
        tables.socket_sort = SocketSort::State;
        assert_eq!(filtered_sockets(&snapshot, &tables)[0].fd, 2);
        tables.socket_sort = SocketSort::Local;
        assert_eq!(filtered_sockets(&snapshot, &tables)[0].fd, 1);
        tables.socket_sort = SocketSort::Remote;
        assert_eq!(filtered_sockets(&snapshot, &tables)[0].fd, 1);
        tables.socket_page = 4;
        tables.cycle_socket_sort();
        assert_eq!(tables.socket_page, 0);
        assert_eq!(tables.socket_sort, SocketSort::Original);
    }

    #[test]
    fn page_sorting_matches_full_sort_for_every_page() {
        let values: Vec<u32> = (0..1000).map(|index| (index * 7919 % 1000) as u32).collect();
        for descending in [false, true] {
            let mut expected = values.clone();
            if descending {
                expected.sort_by(|left, right| right.cmp(left));
            } else {
                expected.sort();
            }
            for start in (0..values.len()).step_by(TABLE_PAGE_ROWS) {
                let end = start.saturating_add(TABLE_PAGE_ROWS).min(values.len());
                let mut actual = values.clone();
                sort_page_by(&mut actual, start, end, |left, right| {
                    if descending {
                        right.cmp(left)
                    } else {
                        left.cmp(right)
                    }
                });
                assert_eq!(
                    &actual[start..end],
                    &expected[start..end],
                    "page starting at {start}, descending={descending}"
                );
            }
        }
    }

    #[test]
    fn top_hotspots_match_full_cpu_sort_with_ties_and_invalid_samples() {
        let template = ThreadInfo::default();
        let threads: Vec<ThreadInfo> = (0..64)
            .map(|index| ThreadInfo {
                tid: (index * 17 % 64) as u32,
                cpu_permyriad: ((index * 13) % 5 * 100) as u64,
                cpu_valid: index % 7 != 0,
                ..template.clone()
            })
            .collect();
        let mut expected: Vec<&ThreadInfo> = threads.iter().collect();
        expected.sort_by(|left, right| compare_threads(ThreadSort::Cpu, left, right));
        expected.truncate(3);
        let actual = top_hotspots(&threads);
        assert_eq!(
            actual.iter().map(|thread| thread.tid).collect::<Vec<_>>(),
            expected.iter().map(|thread| thread.tid).collect::<Vec<_>>()
        );
    }
}
