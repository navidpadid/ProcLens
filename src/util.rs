// Pure helpers ported from proclens_module.h

pub fn compute_usage_permyriad(total_ns: u64, delta_ns: u64) -> u64 {
    if delta_ns == 0 {
        return 0;
    }
    let value = (10000u128 * total_ns as u128) / delta_ns as u128;
    value.min(u64::MAX as u128) as u64
}

pub fn thread_state_char_from_str(s: &str) -> char {
    match s {
        "R" => 'R',
        "S" => 'S',
        "D" => 'D',
        "T" => 'T',
        "t" => 't',
        "Z" => 'Z',
        "X" | "x" => 'X',
        "I" => 'I',
        "K" => 'K',
        "N" => 'N',
        "P" => 'P',
        "W" => 'W',
        _ => '?',
    }
}

pub fn terminal_safe(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{1b}' => out.push_str("\\u{1b}"),
            c if c.is_control() => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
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
) -> Option<String> {
    if !region.exists || region.size == 0 {
        return None;
    }
    let size_str = format_size_with_unit(region.size);
    let mut out = format!("{:<5} ({})\n", region.name, size_str);
    out.push_str("      [");
    out.push_str(&"=".repeat(width));
    out.push_str(&" ".repeat(bar_width - width));
    out.push_str("]\n\n");
    Some(out)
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
    if values.is_empty() {
        return String::new();
    }
    let levels = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let present: Vec<u64> = values.iter().flatten().copied().collect();
    let Some(&min) = present.iter().min() else {
        return "·".repeat(values.len());
    };
    let max = *present.iter().max().unwrap();
    let range = (max as u128).saturating_sub(min as u128);
    let mut out = String::new();
    for value in values {
        let Some(value) = *value else {
            out.push('·');
            continue;
        };
        let glyph = if range == 0 {
            if max == 0 {
                levels[0]
            } else {
                levels[levels.len() - 1]
            }
        } else {
            let offset = (value as u128).saturating_sub(min as u128);
            let mut idx =
                (offset * (levels.len() as u128 - 1)).checked_div(range).unwrap_or(0) as usize;
            if value > min && idx < levels.len() - 1 {
                idx += 1;
            }
            levels[idx]
        };
        out.push_str(glyph);
    }
    out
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
        assert_eq!(render_sparkline(&[5, 5, 5]), "███");
    }
    #[test]
    fn test_compact_size() {
        assert_eq!(format_compact_size(512, None), "512 B");
        assert_eq!(format_compact_size(2048, None), "2 KB");
        assert_eq!(format_compact_size(1024, Some("/s")), "1 KB/s");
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
    fn test_terminal_safe() {
        assert_eq!(terminal_safe("plain café"), "plain café");
        assert_eq!(terminal_safe("a\nb\tc\r"), "a\\nb\\tc\\r");
        assert_eq!(terminal_safe("\u{1b}[2J"), "\\u{1b}[2J");
        assert_eq!(terminal_safe("\u{7f}"), "\\u{7f}");
    }
    #[test]
    fn test_thread_states_preserve_linux_values() {
        for state in ['I', 'K', 'N', 'P', 'W'] {
            assert_eq!(thread_state_char_from_str(&state.to_string()), state);
        }
    }
}
