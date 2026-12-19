use std::path::PathBuf;

pub const PID_INPUT_MAX: usize = 20;
pub const MAX_SNAPSHOTS: usize = 120;
pub const OVERVIEW_PLOT_WIDTH: usize = 32;

pub fn parse_pid(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Err("PID is empty".to_string());
    }
    if input.len() > PID_INPUT_MAX {
        return Err("PID is too long".to_string());
    }
    if !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid PID: {input} (expected a numeric value)"));
    }
    let pid = input.parse::<u32>().map_err(|_| format!("invalid PID: {input} (out of range)"))?;
    Ok(pid.to_string())
}

pub fn proc_root() -> PathBuf {
    if let Ok(dir) = std::env::var("PROCPRISM_PROC_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    PathBuf::from("/proc")
}

#[cfg(test)]
pub static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn use_color() -> bool {
    if std::env::var("NO_COLOR").map(|v| !v.is_empty()).unwrap_or(false) {
        return false;
    }
    // Check if stdout is a tty
    unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 }
}

pub fn color_code(code: &str) -> &str {
    if use_color() {
        code
    } else {
        ""
    }
}

pub const C_RESET: &str = "\x1b[0m";
pub const C_BOLD: &str = "\x1b[1m";
pub const C_CYAN: &str = "\x1b[36m";
pub const C_GREEN: &str = "\x1b[32m";
pub const C_YELLOW: &str = "\x1b[33m";
pub const C_MAGENTA: &str = "\x1b[35m";
pub const C_BLUE: &str = "\x1b[34m";

#[cfg(test)]
mod tests {
    use super::parse_pid;

    #[test]
    fn accepts_numeric_pids_and_rejects_paths_or_overflow() {
        assert_eq!(parse_pid("123"), Ok("123".to_string()));
        assert_eq!(parse_pid("00123"), Ok("123".to_string()));
        assert!(parse_pid("").is_err());
        assert!(parse_pid("../123").is_err());
        assert!(parse_pid("12/34").is_err());
        assert!(parse_pid("+123").is_err());
        assert!(parse_pid("１２３").is_err());
        assert!(parse_pid("4294967296").is_err());
    }
}
