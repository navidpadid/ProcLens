use crate::config::{self, color_code, C_BOLD, C_DIM, C_RESET};
use crate::util;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    Rosewater,
    Peach,
    Sky,
    Sapphire,
    Border,
    Surface0,
    Surface1,
    Surface2,
    Base,
    Mantle,
    Crust,
}

impl Tone {
    fn rgb(self) -> (u8, u8, u8) {
        match config::theme() {
            config::Theme::Dark => self.dark_rgb(),
            config::Theme::Light => self.light_rgb(),
            config::Theme::Mono => self.mono_rgb(),
        }
    }

    fn dark_rgb(self) -> (u8, u8, u8) {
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
            Self::Rosewater => (245, 224, 220),
            Self::Peach => (250, 179, 135),
            Self::Sky => (136, 192, 208),
            Self::Sapphire => (116, 199, 236),
            Self::Border => (203, 166, 247),
            Self::Surface0 => (49, 50, 68),
            Self::Surface1 => (69, 71, 90),
            Self::Surface2 => (88, 91, 112),
            Self::Base => (30, 30, 46),
            Self::Mantle => (24, 24, 37),
            Self::Crust => (17, 17, 27),
        }
    }

    fn light_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Plain => (76, 79, 105),
            Self::Accent => (23, 146, 153),
            Self::Muted => (156, 160, 176),
            Self::Subtext => (108, 111, 133),
            Self::Success => (64, 160, 43),
            Self::Warning => (223, 142, 29),
            Self::Info => (30, 102, 245),
            Self::Danger => (210, 15, 57),
            Self::Emphasis => (114, 135, 253),
            Self::Rosewater => (220, 138, 118),
            Self::Peach => (254, 100, 11),
            Self::Sky => (4, 165, 229),
            Self::Sapphire => (32, 159, 181),
            Self::Border => (136, 57, 239),
            Self::Surface0 => (204, 208, 218),
            Self::Surface1 => (188, 192, 204),
            Self::Surface2 => (172, 176, 190),
            Self::Base => (239, 241, 245),
            Self::Mantle => (230, 233, 239),
            Self::Crust => (220, 224, 232),
        }
    }

    fn mono_rgb(self) -> (u8, u8, u8) {
        let gray = match self {
            Self::Plain | Self::Subtext | Self::Emphasis => 230,
            Self::Accent | Self::Success | Self::Warning | Self::Info | Self::Danger => 255,
            Self::Rosewater | Self::Peach | Self::Sky | Self::Sapphire => 220,
            Self::Muted | Self::Border => 190,
            Self::Surface0 => 55,
            Self::Surface1 => 75,
            Self::Surface2 => 95,
            Self::Base => 25,
            Self::Mantle => 18,
            Self::Crust => 10,
        };
        (gray, gray, gray)
    }

    fn ansi256(self) -> u8 {
        match config::theme() {
            config::Theme::Dark => self.dark_ansi256(),
            config::Theme::Light => self.light_ansi256(),
            config::Theme::Mono => self.mono_ansi256(),
        }
    }

    fn dark_ansi256(self) -> u8 {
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
            Self::Rosewater => 224,
            Self::Peach => 216,
            Self::Sky => 117,
            Self::Sapphire => 80,
            Self::Border => 183,
            Self::Surface0 => 236,
            Self::Surface1 => 238,
            Self::Surface2 => 240,
            Self::Base => 235,
            Self::Mantle => 234,
            Self::Crust => 233,
        }
    }

    fn light_ansi256(self) -> u8 {
        match self {
            Self::Plain => 238,
            Self::Accent => 30,
            Self::Muted => 247,
            Self::Subtext => 242,
            Self::Success => 64,
            Self::Warning => 172,
            Self::Info => 27,
            Self::Danger => 161,
            Self::Emphasis => 69,
            Self::Rosewater => 174,
            Self::Peach => 202,
            Self::Sky => 38,
            Self::Sapphire => 37,
            Self::Border => 92,
            Self::Surface0 => 252,
            Self::Surface1 => 251,
            Self::Surface2 => 250,
            Self::Base => 255,
            Self::Mantle => 254,
            Self::Crust => 253,
        }
    }

    fn mono_ansi256(self) -> u8 {
        match self {
            Self::Plain | Self::Subtext | Self::Emphasis => 252,
            Self::Accent | Self::Success | Self::Warning | Self::Info | Self::Danger => 255,
            Self::Rosewater | Self::Peach | Self::Sky | Self::Sapphire => 250,
            Self::Muted | Self::Border => 246,
            Self::Surface0 => 238,
            Self::Surface1 => 240,
            Self::Surface2 => 242,
            Self::Base => 234,
            Self::Mantle => 233,
            Self::Crust => 232,
        }
    }

    fn escape(self, background: bool) -> String {
        let layer = if background { 48 } else { 38 };
        if config::truecolor() {
            let (red, green, blue) = self.rgb();
            format!("\u{1b}[{layer};2;{red};{green};{blue}m")
        } else {
            format!("\u{1b}[{layer};5;{}m", self.ansi256())
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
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

    fn prefix(self) -> Option<Rc<str>> {
        thread_local! {
            static PREFIXES: RefCell<HashMap<(Style, config::Theme), Rc<str>>> =
                RefCell::new(HashMap::new());
        }

        if self == Self::default() || !config::use_color() {
            return None;
        }
        let key = (self, config::theme());
        PREFIXES.with(|prefixes| {
            if let Some(prefix) = prefixes.borrow().get(&key).cloned() {
                return Some(prefix);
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
            let prefix: Rc<str> = Rc::from(prefix);
            prefixes.borrow_mut().insert(key, Rc::clone(&prefix));
            Some(prefix)
        })
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Line {
    spans: Vec<(String, Style)>,
    width: usize,
}

impl Line {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(mut self, text: impl Into<String>, style: Style) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.width = self.width.saturating_add(util::display_width(&text));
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
        self.width = self.width.saturating_add(other.width);
        self.spans.extend(other.spans);
        self
    }

    pub(crate) fn background(mut self, tone: Tone) -> Self {
        for (_, style) in &mut self.spans {
            style.background = Some(tone);
        }
        self
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn truncate(mut self, width: usize) -> Self {
        if self.width <= width {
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
        let current = self.width;
        if current >= width {
            return self.truncate(width);
        }
        let padding = width - current;
        self.width = self.width.saturating_add(padding);
        self.spans.push((" ".repeat(padding), style));
        self
    }

    pub(crate) fn render(&self) -> String {
        let mut rendered =
            String::with_capacity(self.width.saturating_add(self.spans.len().saturating_mul(16)));
        for (text, style) in &self.spans {
            if let Some(prefix) = style.prefix() {
                rendered.push_str(prefix.as_ref());
                rendered.push_str(text);
                rendered.push_str(color_code(C_RESET));
            } else {
                rendered.push_str(text);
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
    let status = util::truncate_display_width(status, width.saturating_sub(chip_width + 2));
    let status_badge = if status.is_empty() { None } else { Some(badge(&status, status_tone)) };
    let status_width = status_badge.as_ref().map_or(0, Line::width);
    let mut line =
        Line::new().styled(chip, Style::new().tone(Tone::Base).background(Tone::Accent).bold());
    let used = chip_width + status_width;
    if used < width {
        line = line.push(" ".repeat(width - used), Style::new());
    }
    if let Some(status_badge) = status_badge {
        line = line.append(status_badge);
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
    let width = width.max(1);
    let muted = Style::new().tone(Tone::Muted);
    let active_style = Style::new().tone(Tone::Base).background(Tone::Accent).bold();
    let mut line = Line::new().styled(prefix, muted);
    for (index, (key, label)) in labels.iter().enumerate() {
        if index > 0 {
            line = line.text(" ");
        }
        let text = format!("[{key}] {label}");
        line = if index == active {
            line.styled(format!(">{text}<"), active_style)
        } else {
            line.styled(text, muted)
        };
    }
    if line.width() <= width {
        return line;
    }

    let mut compact = Line::new().styled(prefix, muted);
    for (index, (key, _)) in labels.iter().enumerate() {
        if index > 0 {
            compact = compact.text(" ");
        }
        compact = if index == active {
            compact.styled(format!(">[{key}]<"), active_style)
        } else {
            compact.styled(format!("[{key}]"), muted)
        };
    }
    if compact.width() <= width {
        return compact;
    }

    let mut active_line = Line::new().styled(prefix, muted);
    if let Some((key, label)) = labels.get(active) {
        let full = format!(">[{key}] {label}<");
        if active_line.width() + util::display_width(&full) <= width {
            active_line = active_line.styled(full, active_style);
        } else {
            active_line = active_line.styled(format!(">[{key}]<"), active_style);
        }
    }
    active_line.truncate(width)
}

pub(crate) fn selected_row(text: impl Into<String>, width: usize) -> Line {
    let text = util::truncate_display_width(&text.into(), width.max(1));
    let padding = width.max(1).saturating_sub(util::display_width(&text));
    Line::new().push(
        format!("{text}{}", " ".repeat(padding)),
        Style::new().tone(Tone::Base).background(Tone::Emphasis).bold(),
    )
}

pub(crate) fn badge(text: &str, tone: Tone) -> Line {
    Line::new().styled(format!(" {text} "), Style::new().tone(Tone::Base).background(tone).bold())
}

pub(crate) fn split(left: Line, right: Line, width: usize) -> Line {
    let width = width.max(1);
    let right_width = right.width();
    if right_width >= width {
        return right.truncate(width);
    }
    let left_width = width.saturating_sub(right_width + 1);
    let left = left.truncate(left_width);
    let padding = width.saturating_sub(left.width() + right_width);
    Line::new().append(left).styled(" ".repeat(padding), Style::new()).append(right)
}

pub(crate) fn key_value(label: &str, value: &str, width: usize, tone: Tone) -> Line {
    let width = width.max(1);
    let label_width = util::display_width(label);
    let reserve = label_width.min(6).min((width / 4).max(1));
    let value_width = width.saturating_sub(reserve + 1).max(1);
    let value =
        Line::new().styled(value.to_string(), Style::new().tone(tone).bold()).truncate(value_width);
    let label_width = width.saturating_sub(value.width() + 1);
    let label =
        Line::new().styled(label.to_string(), Style::new().tone(Tone::Muted)).truncate(label_width);
    split(label, value, width)
}

pub(crate) fn gauge(value: u64, ceiling: u64, width: usize, tone: Tone) -> Line {
    let width = width.max(1);
    let ceiling = ceiling.max(1) as u128;
    let value = (value as u128).min(ceiling);
    let mut filled = (value * width as u128 / ceiling) as usize;
    if value > 0 && filled == 0 {
        filled = 1;
    }
    Line::new()
        .styled("▰".repeat(filled), Style::new().tone(tone))
        .styled("▱".repeat(width.saturating_sub(filled)), Style::new().tone(Tone::Surface2))
}

pub(crate) fn metric_card(
    title: &str,
    right: &str,
    primary: Line,
    secondary: Line,
    footer: Line,
    width: usize,
) -> Vec<Line> {
    metric_card_with_body(title, right, vec![primary, secondary, footer], width)
}

pub(crate) fn metric_card_with_body(
    title: &str,
    right: &str,
    body: Vec<Line>,
    width: usize,
) -> Vec<Line> {
    panel_with_right(title, right, &body, width)
}

pub(crate) fn join_horizontal(blocks: &[Vec<Line>], gap: usize) -> Vec<Line> {
    let Some(height) = blocks.iter().map(Vec::len).max() else {
        return Vec::new();
    };
    let widths: Vec<usize> =
        blocks.iter().map(|block| block.iter().map(Line::width).max().unwrap_or(0)).collect();
    let mut rows = Vec::with_capacity(height);
    for row in 0..height {
        let mut line = Line::new();
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                line = line.styled(" ".repeat(gap), Style::new());
            }
            if let Some(content) = block.get(row) {
                line = line.append(content.clone());
                let padding = widths[index].saturating_sub(content.width());
                if padding > 0 {
                    line = line.styled(" ".repeat(padding), Style::new());
                }
            } else {
                line = line.styled(" ".repeat(widths[index]), Style::new());
            }
        }
        rows.push(line);
    }
    rows
}

pub(crate) fn surface(mut line: Line, width: usize, tone: Tone) -> Line {
    for (_, style) in &mut line.spans {
        style.background = Some(tone);
    }
    line.pad_to(width.max(1), Style::new().background(tone))
}

pub(crate) fn notice(title: &str, message: &str, width: usize, tone: Tone) -> Vec<Line> {
    let title = util::terminal_safe(title);
    let message = util::terminal_safe(message);
    let content = wrap_text(&message, width.saturating_sub(4).max(1))
        .into_iter()
        .map(|line| Line::new().styled(line, Style::new().tone(tone)))
        .collect::<Vec<_>>();
    panel_with_right(&title, "", &content, width)
}

pub(crate) fn wrap_text(text: &str, width: usize) -> Vec<String> {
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
        let mut remainder = word;
        while util::display_width(remainder) > width {
            let prefix = util::truncate_display_width(remainder, width);
            if prefix.is_empty() {
                let ch = remainder.chars().next().unwrap_or_default();
                lines.push("?".to_string());
                remainder = &remainder[ch.len_utf8()..];
            } else {
                lines.push(prefix.clone());
                remainder = &remainder[prefix.len()..];
            }
        }
        current.push_str(remainder);
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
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
    fn metric_components_keep_width_and_status_text() {
        let badge = badge("LIVE", Tone::Success);
        assert_eq!(strip_ansi(&badge.render()), " LIVE ");
        assert_eq!(gauge(1, 3, 12, Tone::Accent).width(), 12);
        assert!(strip_ansi(&gauge(1, 3, 12, Tone::Accent).render()).contains('▰'));

        let card = metric_card(
            "CPU",
            "live",
            Line::new().text("12.50%"),
            Line::new().text(" ▂▃"),
            Line::new().text("scale 0..100.00%"),
            28,
        );
        assert_eq!(card.len(), 5);
        assert!(card.iter().all(|line| line.width() == 28));

        let split = split(Line::new().text("a long label"), Line::new().text("value"), 18);
        assert_eq!(split.width(), 18);
        assert!(strip_ansi(&split.render()).ends_with("value"));

        let notice = notice("I/O", "unavailable", 36, Tone::Warning);
        assert!(notice.iter().all(|line| line.width() <= 36));
        assert!(strip_ansi(&notice[1].render()).contains("unavailable"));

        let key_value = key_value("PSS shared memory: ", "2.00 MB", 24, Tone::Plain);
        let plain = strip_ansi(&key_value.render());
        assert!(key_value.width() <= 24);
        assert!(plain.contains("PSS"), "{plain:?}");
        assert!(plain.contains("2.00 MB"), "{plain:?}");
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

    #[test]
    fn wrap_text_stays_bounded_for_long_and_wide_words() {
        for width in 1..8 {
            let lines = wrap_text("abcdef 界界 x", width);
            assert!(lines.iter().all(|line| util::display_width(line) <= width));
        }
        assert_eq!(wrap_text("abcdef", 3), ["abc", "def"]);
        assert_eq!(wrap_text("界界", 1), ["?", "?"]);
    }
    #[test]
    fn tabs_keep_active_navigation_visible_at_narrow_widths() {
        let labels = [("1", "Memory"), ("2", "Network"), ("3", "Threads")];
        let compact = strip_ansi(&tabs("Sections: ", &labels, 2, 32).render());
        assert!(compact.contains(">[3]<"));
        let active_only = strip_ansi(&tabs("Sections: ", &labels, 2, 16).render());
        assert!(active_only.contains(">[3]<"));
        assert!(!active_only.contains("[1]"));
        assert!(util::display_width(&active_only) <= 16);
    }
}
