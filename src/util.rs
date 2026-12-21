// Pure helpers for ProcPrism

pub fn compute_usage_permyriad(total_ns: u64, delta_ns: u64) -> u64 {
    if delta_ns == 0 {
        return 0;
    }
    let value = (10000u128 * total_ns as u128) / delta_ns as u128;
    value.min(u64::MAX as u128) as u64
}

pub fn thread_state_char(state: char) -> char {
    match state {
        'R' => 'R',
        'S' => 'S',
        'D' => 'D',
        'T' => 'T',
        't' => 't',
        'Z' => 'Z',
        'X' | 'x' => 'X',
        'I' => 'I',
        'K' => 'K',
        'N' => 'N',
        'P' => 'P',
        'W' => 'W',
        _ => '?',
    }
}

pub fn thread_state_char_from_str(s: &str) -> char {
    s.chars().next().map(thread_state_char).unwrap_or('?')
}

pub fn terminal_safe(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{1b}' => out.push_str("\\u{1b}"),
            c if c.is_control() || is_terminal_format_control(c) => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    if crate::config::ascii_mode() {
        ascii_text(&out)
    } else {
        out
    }
}

pub fn ascii_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii() {
            out.push(ch);
            continue;
        }
        let replacement = match ch {
            '─' | '━' | '═' | '—' | '–' | '−' => '-',
            '▌' | '▐' => '>',
            '▏' | '▎' | '▍' => '|',
            '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘' | '├' | '┤' | '┬' | '┴' | '┼' => {
                '+'
            }
            '│' | '┃' | '║' => '|',
            '▰' => '#',
            '█' => '@',
            '▇' => '%',
            '▆' => '#',
            '▅' => '*',
            '▄' => '+',
            '▃' => '=',
            '▂' => '-',
            '\u{2581}' => '.',
            '▱' | '·' | '•' | '∙' => '-',
            '●' | '○' | '◆' | '◇' => '*',
            '↑' | '▲' => '^',
            '↓' | '▼' => 'v',
            '←' | '◀' => '<',
            '→' | '▶' => '>',
            'Δ' => 'd',
            '±' => '~',
            '✓' => '+',
            '✗' | '✕' => 'x',
            c if is_zero_width(c) => continue,
            c if is_wide(c) => {
                out.push_str("??");
                continue;
            }
            _ => '?',
        };
        out.push(replacement);
    }
    out
}

fn is_terminal_format_control(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00AD
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE007F
    )
}

fn is_zero_width(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06ED
            | 0x0711
            | 0x0730..=0x074A
            | 0x07A6..=0x07B0
            | 0x07EB..=0x07F3
            | 0x0816..=0x082D
            | 0x0859..=0x085B
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x1D167..=0x1D169
            | 0x1D17B..=0x1D182
            | 0x1D185..=0x1D18B
            | 0x1D1AA..=0x1D1AD
            | 0x1D242..=0x1D244
            | 0x1F3FB..=0x1F3FF
            | 0xE0000..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

fn is_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x16FE0..=0x16FE4
            | 0x17000..=0x187F7
            | 0x18800..=0x18CD5
            | 0x1AFF0..=0x1AFFE
            | 0x1B000..=0x1B122
            | 0x1B150..=0x1B152
            | 0x1B164..=0x1B167
            | 0x1B170..=0x1B2FB
            | 0x1F004
            | 0x1F0CF
            | 0x1F18E
            | 0x1F191..=0x1F19A
            | 0x1F200..=0x1F202
            | 0x1F210..=0x1F23B
            | 0x1F240..=0x1F248
            | 0x1F250..=0x1F251
            | 0x1F260..=0x1F265
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1F9FF
            | 0x1FA70..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

pub fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            if ch.is_control() || is_zero_width(ch) {
                0
            } else if is_wide(ch) {
                2
            } else {
                1
            }
        })
        .sum()
}

pub fn truncate_display_width(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let ch_width = if ch.is_control() || is_zero_width(ch) {
            0
        } else if is_wide(ch) {
            2
        } else {
            1
        };
        if used.saturating_add(ch_width) > width {
            break;
        }
        out.push(ch);
        used += ch_width;
    }
    out
}

pub fn tail_display_width(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if display_width(text) <= width {
        return text.to_string();
    }
    let mut start = text.len();
    let mut used = 0usize;
    for (index, ch) in text.char_indices().rev() {
        let mut encoded = [0u8; 4];
        let ch_width = display_width(ch.encode_utf8(&mut encoded));
        if used.saturating_add(ch_width) > width {
            break;
        }
        used += ch_width;
        start = index;
    }
    text[start..].to_string()
}

pub fn format_size_with_unit(size: u64) -> String {
    if size >= 1024 * 1024 * 1024 {
        format!("{} GB", size / (1024 * 1024 * 1024))
    } else if size >= 1024 * 1024 {
        format!("{} MB", size / (1024 * 1024))
    } else if size >= 1024 {
        format!("{} KB", size / 1024)
    } else {
        format!("{} B", size)
    }
}

pub fn calculate_bar_width(region_size: u64, total_size: u64, bar_width: usize) -> usize {
    if total_size == 0 {
        return 0;
    }
    let w = ((region_size as u128 * bar_width as u128) / total_size as u128).min(usize::MAX as u128)
        as usize;
    if region_size > 0 && w == 0 {
        1
    } else {
        w
    }
}

pub struct MemoryRegion {
    pub name: &'static str,
    pub size: u64,
    pub exists: bool,
}

pub fn generate_region_visualization(
    region: &MemoryRegion,
    width: usize,
    bar_width: usize,
    total_size: u64,
) -> Option<String> {
    if !region.exists || region.size == 0 {
        return None;
    }
    let size_str = format_size_with_unit(region.size);
    let percent_scaled = if total_size == 0 {
        0
    } else {
        ((region.size as u128).saturating_mul(1_000_000) / total_size as u128).min(1_000_000)
    };
    let percentage = if percent_scaled == 0 {
        "<0.0001%".to_string()
    } else {
        format!("{}.{:04}%", percent_scaled / 10_000, percent_scaled % 10_000)
    };
    let mut out =
        format!("{:<5} ({}; {} bytes; {})\n", region.name, size_str, region.size, percentage);
    out.push_str("      [");
    out.push_str(&"=".repeat(width));
    out.push_str(&" ".repeat(bar_width.saturating_sub(width)));
    out.push_str("]\n\n");
    Some(out)
}

pub fn cpu_scale_ceiling(max_permyriad: u64) -> u64 {
    let target = max_permyriad.max(10_000);
    let remainder = target % 10_000;
    if remainder == 0 {
        target
    } else {
        target.saturating_add(10_000 - remainder)
    }
}

pub fn byte_scale_ceiling(max_value: u64) -> u64 {
    if max_value == 0 {
        return 1;
    }
    max_value.saturating_add(1).checked_next_power_of_two().unwrap_or(u64::MAX).max(1)
}

pub fn calculate_avg_bytes_per_syscall(total: u64, count: u64) -> u64 {
    total.checked_div(count).unwrap_or(0)
}

pub fn calculate_io_intensity(read: u64, write: u64) -> u64 {
    read.saturating_add(write)
}

pub fn calculate_total_faults(major: u64, minor: u64) -> u64 {
    major.saturating_add(minor)
}

pub fn saturating_sum(values: impl IntoIterator<Item = u64>) -> u64 {
    values.into_iter().fold(0, u64::saturating_add)
}

pub fn socket_state_to_string(state: u8) -> &'static str {
    match state {
        1 => "ESTABLISHED",
        2 => "SYN_SENT",
        3 => "SYN_RECV",
        4 => "FIN_WAIT1",
        5 => "FIN_WAIT2",
        6 => "TIME_WAIT",
        7 => "CLOSE",
        8 => "CLOSE_WAIT",
        9 => "LAST_ACK",
        10 => "LISTEN",
        11 => "CLOSING",
        12 => "NEW_SYN_RECV",
        _ => "UNKNOWN",
    }
}

pub fn format_compact_size(value: u64, suffix: Option<&str>) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut scaled = value;
    let mut idx = 0;
    while scaled >= 1024 && idx < units.len() - 1 {
        scaled /= 1024;
        idx += 1;
    }
    match suffix {
        Some(s) => format!("{} {}{}", scaled, units[idx], s),
        None => format!("{} {}", scaled, units[idx]),
    }
}

pub fn render_sparkline(values: &[u64]) -> String {
    let values: Vec<Option<u64>> = values.iter().copied().map(Some).collect();
    render_optional_sparkline(&values)
}

pub fn render_optional_sparkline(values: &[Option<u64>]) -> String {
    let maximum = values.iter().flatten().copied().max().unwrap_or(0);
    render_optional_sparkline_scaled(values, byte_scale_ceiling(maximum))
}

pub fn render_optional_sparkline_scaled(values: &[Option<u64>], ceiling: u64) -> String {
    if values.is_empty() {
        return String::new();
    }
    let levels = ["\u{2581}", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    if values.iter().all(Option::is_none) {
        return "·".repeat(values.len());
    }
    let ceiling = ceiling.max(1) as u128;
    let mut out = String::new();
    for value in values {
        let Some(value) = *value else {
            out.push('·');
            continue;
        };
        let value = (value as u128).min(ceiling);
        let index = ((value * (levels.len() as u128 - 1)) / ceiling) as usize;
        out.push_str(levels[index]);
    }
    out
}

pub fn render_optional_chart_scaled(
    values: &[Option<u64>],
    ceiling: u64,
    width: usize,
    height: usize,
) -> Vec<String> {
    if height == 0 {
        return Vec::new();
    }
    if height == 1 {
        let start = values.len().saturating_sub(width);
        return vec![render_optional_sparkline_scaled(&values[start..], ceiling)];
    }
    if values.is_empty() || width == 0 {
        return vec![String::new(); height];
    }
    if values.iter().all(Option::is_none) {
        return vec!["·".repeat(values.len().min(width)); height];
    }

    let start = values.len().saturating_sub(width);
    let values = &values[start..];
    let ceiling = ceiling.max(1) as u128;
    let total_eighths = height.saturating_mul(8) as u128;
    let columns: Vec<Option<usize>> = values
        .iter()
        .map(|value| {
            value.map(|value| {
                let value = (value as u128).min(ceiling);
                let units = (value * total_eighths / ceiling) as usize;
                if value > 0 {
                    units.max(1)
                } else {
                    0
                }
            })
        })
        .collect();
    let levels = [' ', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let mut rows = vec![String::with_capacity(values.len()); height];
    for (row, line) in rows.iter_mut().enumerate() {
        let row_base = (height - 1 - row).saturating_mul(8);
        for column in &columns {
            let Some(units) = column else {
                line.push('·');
                continue;
            };
            let units = units.saturating_sub(row_base).min(8);
            if units == 0 {
                line.push(if row_base == 0 { '\u{2581}' } else { ' ' });
            } else {
                line.push(levels[units - 1]);
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_compute_usage_permyriad() {
        assert_eq!(compute_usage_permyriad(0, 1000000), 0);
        assert_eq!(compute_usage_permyriad(500000, 1000000), 5000);
        assert_eq!(compute_usage_permyriad(0, 0), 0);
        assert_eq!(compute_usage_permyriad(u64::MAX, 1), u64::MAX);
    }
    #[test]
    fn test_format_size() {
        assert_eq!(format_size_with_unit(512), "512 B");
        assert_eq!(format_size_with_unit(1024), "1 KB");
        assert_eq!(format_size_with_unit(1024 * 1024), "1 MB");
        assert_eq!(format_size_with_unit(1024 * 1024 * 1024), "1 GB");
        assert_eq!(format_size_with_unit(0), "0 B");
    }
    #[test]
    fn test_bar_width() {
        assert_eq!(calculate_bar_width(100, 1000, 50), 5);
        assert_eq!(calculate_bar_width(500, 1000, 50), 25);
        assert_eq!(calculate_bar_width(1, 1000000, 50), 1);
        assert_eq!(calculate_bar_width(0, 1000, 50), 0);
        assert_eq!(calculate_bar_width(100, 0, 50), 0);
    }
    #[test]
    fn test_socket_strings() {
        assert_eq!(socket_state_to_string(1), "ESTABLISHED");
        assert_eq!(socket_state_to_string(99), "UNKNOWN");
    }
    #[test]
    fn test_sparkline() {
        assert_eq!(render_sparkline(&[]), "");
        assert_eq!(render_sparkline(&[0, 0, 0]), "▁▁▁");
        assert_eq!(render_sparkline(&[5, 5, 5]), "▅▅▅");
    }
    #[test]
    fn test_scaled_sparkline_and_scale_ceilings() {
        assert_eq!(render_optional_sparkline_scaled(&[], 10), "");
        assert_eq!(render_optional_sparkline_scaled(&[None, None], 10), "··");
        assert_eq!(render_optional_sparkline_scaled(&[Some(0), Some(10)], 10), "\u{2581}█");
        assert_eq!(render_optional_sparkline_scaled(&[Some(5), Some(5), None], 10), "▄▄·");
        assert_eq!(render_optional_sparkline_scaled(&[Some(u64::MAX), None], u64::MAX), "█·");
        assert_eq!(cpu_scale_ceiling(9_966), 10_000);
        assert_eq!(cpu_scale_ceiling(10_000), 10_000);
        assert_eq!(cpu_scale_ceiling(10_001), 20_000);
        assert_eq!(cpu_scale_ceiling(39_834), 40_000);
        assert_eq!(byte_scale_ceiling(0), 1);
        assert!(byte_scale_ceiling(1_000) > 1_000);
        assert_eq!(byte_scale_ceiling(u64::MAX), u64::MAX);
    }

    #[test]
    fn test_multiline_chart_scales_rows_and_preserves_gaps() {
        let rows = render_optional_chart_scaled(&[Some(0), Some(5), Some(10), None], 10, 4, 3);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.chars().count() == 4));
        assert_eq!(rows[0], "  █·");
        assert_eq!(rows[1], " ▄█·");
        assert_eq!(rows[2], "\u{2581}██·");
        assert_eq!(render_optional_chart_scaled(&[Some(1), Some(10)], 10, 2, 1), vec!["\u{2581}█"]);
        assert_eq!(render_optional_chart_scaled(&[], 10, 8, 3), vec!["", "", ""]);
        assert_eq!(render_optional_chart_scaled(&[None, None], 10, 8, 2), vec!["··", "··"]);
    }

    #[test]
    fn test_region_visualization_reports_exact_bytes_and_tiny_percentages() {
        let region = MemoryRegion { name: "BSS", size: 1, exists: true };
        let rendered = generate_region_visualization(&region, 1, 50, u64::MAX).unwrap();
        assert!(rendered.contains("1 bytes"));
        assert!(rendered.contains("<0.0001%"));
        assert!(rendered.contains("[="));
        assert!(generate_region_visualization(
            &MemoryRegion { name: "NONE", size: 0, exists: false },
            0,
            50,
            u64::MAX
        )
        .is_none());
    }

    #[test]
    fn test_tail_display_width_preserves_the_active_end() {
        assert_eq!(tail_display_width("abcdef", 3), "def");
        assert_eq!(tail_display_width("abcdef", 0), "");
        assert_eq!(tail_display_width("abc", 8), "abc");
        assert_eq!(tail_display_width("界a", 2), "a");
        assert_eq!(tail_display_width("a界", 1), "");
        assert_eq!(display_width(&tail_display_width("abcdef界", 5)), 5);
    }

    #[test]
    fn test_compact_size() {
        assert_eq!(format_compact_size(512, None), "512 B");
        assert_eq!(format_compact_size(2048, None), "2 KB");
        assert_eq!(format_compact_size(1024, Some("/s")), "1 KB/s");
    }

    #[test]
    fn ascii_text_preserves_layout_and_terminal_sequences() {
        assert_eq!(ascii_text("╭─ ▌█▰ │"), "+- >@# |");
        assert_eq!(
            ascii_text("\u{2581}\u{2582}\u{2583}\u{2584}\u{2585}\u{2586}\u{2587}\u{2588} · ●"),
            ".-=+*#%@ - *"
        );
        assert_eq!(ascii_text("↑/↓ ←/→ ΔCPU ±"), "^/v </> dCPU ~");
        assert_eq!(ascii_text("\u{1b}[31m●\u{1b}[0m"), "\u{1b}[31m*\u{1b}[0m");
        assert_eq!(ascii_text("café 界"), "caf? ??");
        assert!(ascii_text("╭─ ▌█▰ │").is_ascii());
    }
    #[test]
    fn test_aggregates_saturate_instead_of_overflowing() {
        assert_eq!(calculate_io_intensity(u64::MAX, 1), u64::MAX);
        assert_eq!(calculate_total_faults(u64::MAX, 1), u64::MAX);
        assert_eq!(calculate_total_faults(7, 5), 12);
        assert_eq!(saturating_sum([u64::MAX, 1, 2]), u64::MAX);
        assert_eq!(saturating_sum([1, 2, 3]), 6);
    }
    #[test]
    fn test_display_width_handles_wide_and_combining_text() {
        assert_eq!(display_width("ASCII"), 5);
        assert_eq!(display_width("界"), 2);
        assert_eq!(display_width("A界B"), 4);
        assert_eq!(display_width("e\u{301}"), 1);
        assert_eq!(display_width("\u{200d}"), 0);
        assert_eq!(truncate_display_width("A界B", 2), "A");
        assert_eq!(truncate_display_width("A界B", 3), "A界");
        assert_eq!(truncate_display_width("e\u{301}x", 1), "e\u{301}");
        assert_eq!(truncate_display_width("abcdef", 4), "abcd");
    }

    #[test]
    fn test_terminal_safe() {
        assert_eq!(terminal_safe("plain café"), "plain café");
        assert_eq!(terminal_safe("a\nb\tc\r"), "a\\nb\\tc\\r");
        assert_eq!(terminal_safe("\u{1b}[2J"), "\\u{1b}[2J");
        assert_eq!(terminal_safe("\u{7f}"), "\\u{7f}");
    }
    #[test]
    fn test_terminal_safe_escapes_bidi_format_and_tag_controls() {
        let input =
            "a\u{61c}\u{200b}\u{200e}\u{200f}\u{202a}\u{202e}\u{2066}\u{2069}\u{feff}\u{e0041}b";
        let escaped = terminal_safe(input);
        assert_eq!(
            escaped,
            "a\\u{61c}\\u{200b}\\u{200e}\\u{200f}\\u{202a}\\u{202e}\\u{2066}\\u{2069}\\u{feff}\\u{e0041}b"
        );
        assert!(!escaped.chars().any(is_terminal_format_control));
        assert_eq!(terminal_safe("café e\u{301} 界"), "café e\u{301} 界");
    }

    #[test]
    fn test_thread_states_preserve_linux_values() {
        for state in ['I', 'K', 'N', 'P', 'W'] {
            assert_eq!(thread_state_char_from_str(&state.to_string()), state);
        }
    }
}
