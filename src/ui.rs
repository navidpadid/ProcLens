use crate::config::{self, color_code, C_BOLD, C_DIM, C_RESET};
use crate::util;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    Accent,
    Muted,
    Subtext,
    Success,
    Warning,
    Info,
    Danger,
    Emphasis,
    Border,
    Surface0,
    Base,
}

impl Tone {
    fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Plain => (205, 214, 244),
            Self::Accent => (148, 226, 213),
            Self::Muted => (127, 132, 156),
            Self::Subtext => (166, 173, 200),
            Self::Success => (166, 227, 161),
            Self::Warning => (249, 226, 175),
            Self::Info => (137, 180, 250),
            Self::Danger => (243, 139, 168),
            Self::Emphasis => (180, 190, 254),
            Self::Border => (203, 166, 247),
            Self::Surface0 => (49, 50, 68),
            Self::Base => (30, 30, 46),
        }
    }

    fn ansi256(self) -> u8 {
        match self {
            Self::Plain => 189,
            Self::Accent => 116,
            Self::Muted => 245,
            Self::Subtext => 249,
            Self::Success => 114,
            Self::Warning => 223,
            Self::Info => 111,
            Self::Danger => 211,
            Self::Emphasis => 147,
            Self::Border => 183,
            Self::Surface0 => 236,
            Self::Base => 235,
        }
    }

    fn escape(self, background: bool) -> String {
        let layer = if background { 48 } else { 38 };
        let truecolor = std::env::var("COLORTERM")
            .map(|value| {
                let value = value.to_ascii_lowercase();
                value.contains("truecolor") || value.contains("24bit")
            })
            .unwrap_or(false);
        if truecolor {
            let (red, green, blue) = self.rgb();
            format!("\u{1b}[{layer};2;{red};{green};{blue}m")
        } else {
            format!("\u{1b}[{layer};5;{}m", self.ansi256())
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Style {
    tone: Option<Tone>,
    background: Option<Tone>,
    bold: bool,
    dim: bool,
}

impl Style {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    pub(crate) fn background(mut self, tone: Tone) -> Self {
        self.background = Some(tone);
        self
    }

    pub(crate) fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub(crate) fn dim(mut self) -> Self {
        self.dim = true;
        self
    }

    fn prefix(self) -> String {
        if self == Self::default() || !config::use_color() {
            return String::new();
        }
        let mut prefix = String::new();
        if self.bold {
            prefix.push_str(color_code(C_BOLD));
        }
        if self.dim {
            prefix.push_str(color_code(C_DIM));
        }
        if let Some(background) = self.background {
            prefix.push_str(&background.escape(true));
        }
        if let Some(tone) = self.tone {
            prefix.push_str(&tone.escape(false));
        }
        prefix
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Line {
    spans: Vec<(String, Style)>,
}

impl Line {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(mut self, text: impl Into<String>, style: Style) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.spans.push((text, style));
        }
        self
    }

    pub(crate) fn text(self, text: impl Into<String>) -> Self {
        self.push(text, Style::new())
    }

    pub(crate) fn styled(self, text: impl Into<String>, style: Style) -> Self {
        self.push(text, style)
    }

    pub(crate) fn append(mut self, other: Self) -> Self {
        self.spans.extend(other.spans);
        self
    }

    pub(crate) fn width(&self) -> usize {
        self.spans.iter().map(|(text, _)| util::display_width(text)).sum()
    }

    pub(crate) fn truncate(mut self, width: usize) -> Self {
        if self.width() <= width {
            return self;
        }
        let mut used = 0usize;
        let mut truncated = Self::new();
        for (text, style) in self.spans.drain(..) {
            let remaining = width.saturating_sub(used);
            if remaining == 0 {
                break;
            }
            let text_width = util::display_width(&text);
            if text_width <= remaining {
                used += text_width;
                truncated = truncated.push(text, style);
            } else {
                truncated = truncated.push(util::truncate_display_width(&text, remaining), style);
                break;
            }
        }
        truncated
    }

    pub(crate) fn pad_to(mut self, width: usize, style: Style) -> Self {
        let current = self.width();
        if current >= width {
            return self.truncate(width);
        }
        self.spans.push((" ".repeat(width - current), style));
        self
    }

    pub(crate) fn render(&self) -> String {
        let mut rendered = String::new();
        for (text, style) in &self.spans {
            let prefix = style.prefix();
            if prefix.is_empty() {
                rendered.push_str(text);
            } else {
                rendered.push_str(&prefix);
                rendered.push_str(text);
                rendered.push_str(color_code(C_RESET));
            }
        }
        rendered
    }
}

pub(crate) fn top_bar(title: &str, width: usize) -> Line {
    top_bar_with_status(title, "", Tone::Muted, width)
}

pub(crate) fn top_bar_with_status(
    title: &str,
    status: &str,
    status_tone: Tone,
    width: usize,
) -> Line {
    let width = width.max(1);
    let title = util::truncate_display_width(title, width.saturating_sub(2));
    let chip = format!(" {title} ");
    let chip_width = util::display_width(&chip);
    let status = util::truncate_display_width(status, width.saturating_sub(chip_width + 1));
    let status_width = util::display_width(&status);
    let mut line =
        Line::new().styled(chip, Style::new().tone(Tone::Base).background(Tone::Accent).bold());
    let used = chip_width + status_width;
    if used < width {
        line = line.push(" ".repeat(width - used), Style::new());
    }
    if !status.is_empty() {
        line = line.styled(status, Style::new().tone(status_tone).bold());
    }
    line.truncate(width)
}

pub(crate) fn section_heading(title: &str, width: usize, tone: Tone) -> Line {
    let width = width.max(1);
    let title = util::truncate_display_width(title, width.saturating_sub(4));
    let label = format!("▌ {title} ");
    let label_width = util::display_width(&label);
    let mut line = Line::new().styled(label, Style::new().tone(tone).bold());
    if label_width < width {
        line = line.push("─".repeat(width - label_width), Style::new().tone(Tone::Border).dim());
    }
    line.truncate(width)
}

pub(crate) fn rule(width: usize, tone: Tone) -> Line {
    Line::new().styled("─".repeat(width.max(1)), Style::new().tone(tone).dim())
}

fn panel_top(title: &str, right: &str, width: usize) -> Line {
    let border = Style::new().tone(Tone::Border);
    let title_style = Style::new().tone(Tone::Accent).bold();
    let right_style = Style::new().tone(Tone::Muted);
    let title = util::truncate_display_width(title, width.saturating_sub(8));
    let title_width = util::display_width(&title);
    let base = Line::new().styled("╭─ ", border).styled(title, title_style).styled(" ", border);
    let base_width = title_width + 4;
    if !right.is_empty() {
        let available = width.saturating_sub(base_width + 5);
        if available > 0 {
            let right = util::truncate_display_width(right, available);
            let right_width = util::display_width(&right);
            let dashes = width.saturating_sub(base_width + right_width + 4);
            return base
                .styled("─".repeat(dashes), border)
                .styled(" ", border)
                .styled(right, right_style)
                .styled(" ─╮", border);
        }
    }
    base.styled("─".repeat(width.saturating_sub(base_width + 1)), border).styled("╮", border)
}

fn panel_bottom(width: usize) -> Line {
    let border = Style::new().tone(Tone::Border);
    Line::new()
        .styled("╰", border)
        .styled("─".repeat(width.saturating_sub(2)), border)
        .styled("╯", border)
}

pub(crate) fn panel(title: &str, content: &[Line], width: usize) -> Vec<Line> {
    panel_with_right(title, "", content, width)
}

pub(crate) fn panel_with_right(
    title: &str,
    right: &str,
    content: &[Line],
    width: usize,
) -> Vec<Line> {
    if width < 8 {
        return content.iter().cloned().map(|line| line.truncate(width.max(1))).collect();
    }
    let inner_width = width - 4;
    let border = Style::new().tone(Tone::Border);
    let mut lines = Vec::with_capacity(content.len() + 2);
    lines.push(panel_top(title, right, width));
    for line in content {
        lines.push(
            Line::new()
                .styled("│ ", border)
                .append(line.clone().truncate(inner_width).pad_to(inner_width, Style::new()))
                .styled(" │", border),
        );
    }
    lines.push(panel_bottom(width));
    lines
}

pub(crate) fn key_hints(items: &[(&str, &str)], width: usize) -> Line {
    let key = Style::new().tone(Tone::Warning).bold();
    let text = Style::new().tone(Tone::Muted);
    let mut line = Line::new();
    for (index, (binding, label)) in items.iter().enumerate() {
        if index > 0 {
            line = line.styled("  ", text);
        }
        line = line.styled(*binding, key).styled(format!(" {label}"), text);
    }
    line.truncate(width)
}

pub(crate) fn tabs(prefix: &str, labels: &[(&str, &str)], active: usize, width: usize) -> Line {
    let mut line = Line::new().styled(prefix, Style::new().tone(Tone::Muted));
    for (index, (key, label)) in labels.iter().enumerate() {
        if index > 0 {
            line = line.text(" ");
        }
        let text = format!("[{key}] {label}");
        line = if index == active {
            line.styled(
                format!(" {text} "),
                Style::new().tone(Tone::Base).background(Tone::Accent).bold(),
            )
        } else {
            line.styled(text, Style::new().tone(Tone::Muted))
        };
    }
    line.truncate(width.max(1))
}

pub(crate) fn selected_row(text: impl Into<String>, width: usize) -> Line {
    let text = util::truncate_display_width(&text.into(), width.max(1));
    let padding = width.max(1).saturating_sub(util::display_width(&text));
    Line::new().push(
        format!("{text}{}", " ".repeat(padding)),
        Style::new().tone(Tone::Base).background(Tone::Emphasis).bold(),
    )
}

pub(crate) fn strip_ansi(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' {
            stripped.push(ch);
            continue;
        }
        match chars.peek().copied() {
            Some('[') => {
                chars.next();
                for sequence in chars.by_ref() {
                    if ('@'..='~').contains(&sequence) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(sequence) = chars.next() {
                    if sequence == '\u{7}' {
                        break;
                    }
                    if sequence == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    stripped
}

fn truncate_ansi(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::new();
    let mut used = 0usize;
    let mut index = 0usize;
    let mut saw_escape = false;
    while index < chars.len() {
        if chars[index] == '\u{1b}' {
            let start = index;
            index += 1;
            match chars.get(index).copied() {
                Some('[') => {
                    index += 1;
                    while index < chars.len() {
                        let sequence = chars[index];
                        index += 1;
                        if ('@'..='~').contains(&sequence) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    index += 1;
                    while index < chars.len() {
                        let sequence = chars[index];
                        index += 1;
                        if sequence == '\u{7}' {
                            break;
                        }
                        if sequence == '\u{1b}' && chars.get(index) == Some(&'\\') {
                            index += 1;
                            break;
                        }
                    }
                }
                Some(_) => index += 1,
                None => {}
            }
            result.extend(chars[start..index].iter());
            saw_escape = true;
            continue;
        }
        let ch = chars[index];
        let char_width = util::display_width(&ch.to_string());
        if used.saturating_add(char_width) > width {
            break;
        }
        result.push(ch);
        used += char_width;
        index += 1;
    }
    if saw_escape && config::use_color() {
        result.push_str(color_code(C_RESET));
    }
    result
}

pub(crate) fn panel_raw(title: &str, right: &str, content: &str, width: usize) -> String {
    if width < 8 {
        return content.to_string();
    }
    let inner_width = width - 4;
    let border = Style::new().tone(Tone::Border);
    let mut lines = vec![panel_top(title, right, width).render()];
    let left = Line::new().styled("│ ", border).render();
    let right = Line::new().styled(" │", border).render();
    for line in content.lines() {
        let line = truncate_ansi(line, inner_width);
        let line_width = util::display_width(&strip_ansi(&line));
        lines.push(format!(
            "{left}{line}{}{right}",
            " ".repeat(inner_width.saturating_sub(line_width))
        ));
    }
    lines.push(panel_bottom(width).render());
    let mut result = lines.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }
    result
}

fn is_character_rule(text: &str, expected: char) -> bool {
    text.len() >= 8 && text.chars().all(|ch| ch == expected)
}

fn heading_tone(title: &str) -> Tone {
    if title.contains("THREAD") {
        Tone::Danger
    } else if title.contains("MEMORY") {
        Tone::Info
    } else if title.contains("NETWORK") {
        Tone::Success
    } else if title.contains("I/O") {
        Tone::Warning
    } else {
        Tone::Accent
    }
}

fn display_heading(title: &str) -> &str {
    match title {
        "[network]" => "NETWORK",
        "[io]" => "I/O",
        _ => title,
    }
}

fn is_legacy_heading(title: &str) -> bool {
    matches!(
        title,
        "TRENDS"
            | "MEMORY SNAPSHOT"
            | "NETWORK SNAPSHOT"
            | "I/O SNAPSHOT"
            | "THREAD HOTSPOTS"
            | "THREAD INFORMATION"
            | "Memory Pressure Statistics:"
            | "Memory Layout:"
            | "Memory Region Sizes (relative; not an address map):"
            | "Open Sockets:"
            | "top_talkers (TCP lifetime):"
            | "[network]"
            | "[io]"
    )
}

pub(crate) fn polish_legacy_content(content: &str, width: usize) -> String {
    let width = width.max(1);
    let lines: Vec<&str> = content.lines().collect();
    let mut polished = Vec::new();
    let mut index = 0usize;
    while index < lines.len() {
        let plain = strip_ansi(lines[index]);
        let trimmed = plain.trim();
        if is_character_rule(trimmed, '=') && index + 2 < lines.len() {
            let heading_plain = strip_ansi(lines[index + 1]);
            let heading = heading_plain.trim();
            let next_plain = strip_ansi(lines[index + 2]);
            if !heading.is_empty()
                && !heading.contains(':')
                && is_character_rule(next_plain.trim(), '=')
            {
                polished.push(section_heading(heading, width, heading_tone(heading)).render());
                index += 3;
                continue;
            }
        }
        if is_character_rule(trimmed, '=') || is_character_rule(trimmed, '-') {
            polished.push(rule(width, Tone::Border).render());
        } else if is_legacy_heading(trimmed) {
            let heading = display_heading(trimmed);
            polished.push(section_heading(heading, width, heading_tone(heading)).render());
        } else {
            polished.push(truncate_ansi(lines[index], width));
        }
        index += 1;
    }
    let mut result = polished.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_tracks_spans_and_truncates_by_display_cells() {
        let line = Line::new().styled("A界B", Style::new().tone(Tone::Accent)).text("cd");
        assert_eq!(line.width(), 6);
        assert_eq!(line.clone().truncate(4).width(), 4);
        assert_eq!(line.truncate(3).width(), 3);
        assert_eq!(Line::new().text("abcdef").pad_to(8, Style::new()).width(), 8);
    }

    #[test]
    fn panel_borders_fit_requested_width() {
        let content = vec![Line::new().text("Filter: [demo]"), Line::new().text("short")];
        for line in panel("Filters", &content, 32) {
            assert!(line.width() <= 32);
            assert_eq!(line.width(), 32);
        }
        for line in panel_with_right("Filters", "live", &content, 32) {
            assert_eq!(line.width(), 32);
        }
        assert!(!panel("Filters", &content, 6).is_empty());
    }

    #[test]
    fn raw_panels_clip_ansi_without_leaking_width() {
        let content = "\u{1b}[31mabcdef\u{1b}[0m\nshort\n";
        let rendered = panel_raw("Data", "live", content, 12);
        for line in rendered.lines() {
            assert!(util::display_width(&strip_ansi(line)) <= 12);
        }
        assert!(strip_ansi(&rendered).contains("abc"));
    }

    #[test]
    fn strips_sgr_and_osc_sequences_before_measuring() {
        let styled = "\u{1b}[1;36mProcPrism\u{1b}[0m";
        let osc = "\u{1b}]0;title\u{7}text";
        assert_eq!(strip_ansi(styled), "ProcPrism");
        assert_eq!(strip_ansi(osc), "text");
        assert_eq!(util::display_width(&strip_ansi(styled)), 9);
    }

    #[test]
    fn polishes_legacy_banners_without_touching_metrics() {
        let content = concat!(
            "\u{1b}[36m===============================================================\u{1b}[0m\n",
            "PROCESS INFORMATION\n",
            "===============================================================\n",
            "Process ID:      123\n",
            "TRENDS\n",
            "CPU bar scale: 0..100.00%\n",
            "-----------------------------------------------------------------\n",
        );
        let polished = polish_legacy_content(content, 48);
        assert!(polished.contains("▌ PROCESS INFORMATION"));
        assert!(polished.contains("▌ TRENDS"));
        assert!(polished.contains("Process ID:      123"));
        assert!(polished.contains("CPU bar scale: 0..100.00%"));
        assert!(
            !polished.contains("===============================================================")
        );
        assert!(
            !polished.contains("-----------------------------------------------------------------")
        );
        assert!(polished.lines().all(|line| util::display_width(&strip_ansi(line)) <= 48));
    }

    #[test]
    fn legacy_short_headings_expand_to_readable_titles() {
        let polished = polish_legacy_content("[network]\n[io]\n", 24);
        assert!(polished.contains("▌ NETWORK"));
        assert!(polished.contains("▌ I/O"));
    }

    #[test]
    fn top_bar_and_selected_rows_fill_width() {
        assert_eq!(top_bar("PROC PRISM", 24).width(), 24);
        assert_eq!(selected_row("> 123 proc", 24).width(), 24);
        assert_eq!(top_bar("界界", 3).width(), 3);
        assert_eq!(top_bar_with_status("PROC", "LIVE", Tone::Success, 24).width(), 24);
    }
}
