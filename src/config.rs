use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::OnceLock;

pub const PID_INPUT_MAX: usize = 20;
pub const MAX_SNAPSHOTS: usize = 120;
pub const OVERVIEW_PLOT_WIDTH: usize = 32;
pub const MAX_THREAD_DETAILS: usize = 4096;
pub const MAX_SOCKET_FD_SCAN: usize = 16_384;
pub const MAX_SOCKET_DETAILS: usize = 4096;
pub const MAX_NETWORK_DEVICES: usize = 256;
pub const MAX_NETWORK_TABLE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_NETWORK_TABLE_BACKGROUND_OBSERVATIONS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Theme {
    Dark,
    Light,
    Mono,
}

impl Theme {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" | "default" => Some(Self::Dark),
            "light" | "latte" => Some(Self::Light),
            "mono" | "monochrome" | "grayscale" => Some(Self::Mono),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Mono => "mono",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Mono,
            Self::Mono => Self::Dark,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Light,
            2 => Self::Mono,
            _ => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    pub ascii: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: Theme::Dark, ascii: false }
    }
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);
static ASCII_MODE: AtomicBool = AtomicBool::new(false);
static CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();
static COLOR_ENABLED: OnceLock<bool> = OnceLock::new();
static TRUECOLOR: OnceLock<bool> = OnceLock::new();

pub fn set_config_path(path: PathBuf) {
    let _ = CONFIG_PATH.set(path);
}

pub fn config_path() -> PathBuf {
    if let Some(path) = CONFIG_PATH.get() {
        return path.clone();
    }
    if let Ok(path) = std::env::var("PROCPRISM_CONFIG") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("procprism").join("config");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("procprism").join("config");
        }
    }
    PathBuf::from(".procprism.conf")
}

fn env_theme() -> Option<Theme> {
    std::env::var("PROCPRISM_THEME").ok().and_then(|value| Theme::parse(&value))
}

fn env_ascii() -> Option<bool> {
    std::env::var("PROCPRISM_ASCII").ok().and_then(|value| {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        }
    })
}

fn apply_settings_text(settings: &mut Settings, text: &str) {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "theme" => {
                if let Some(theme) = Theme::parse(value) {
                    settings.theme = theme;
                }
            }
            "ascii" => match value.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => settings.ascii = true,
                "0" | "false" | "no" | "off" => settings.ascii = false,
                _ => {}
            },
            _ => {}
        }
    }
}

pub fn load_settings_from(path: &Path) -> Settings {
    let mut settings = Settings::default();
    if let Ok(text) = std::fs::read_to_string(path) {
        apply_settings_text(&mut settings, &text);
    }
    if let Some(theme) = env_theme() {
        settings.theme = theme;
    }
    if let Some(ascii) = env_ascii() {
        settings.ascii = ascii;
    }
    settings
}

pub fn load_settings() -> Settings {
    load_settings_from(&config_path())
}

pub fn apply_settings(settings: Settings) {
    ACTIVE_THEME.store(settings.theme as u8, Ordering::Relaxed);
    ASCII_MODE.store(settings.ascii, Ordering::Relaxed);
}

pub fn theme() -> Theme {
    Theme::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn set_theme(theme: Theme) {
    ACTIVE_THEME.store(theme as u8, Ordering::Relaxed);
}

pub fn ascii_mode() -> bool {
    ASCII_MODE.load(Ordering::Relaxed)
}

pub fn set_ascii(ascii: bool) {
    ASCII_MODE.store(ascii, Ordering::Relaxed);
}

pub fn save_settings(settings: Settings) -> io::Result<PathBuf> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        &path,
        format!("theme={}\nascii={}\n", settings.theme.as_str(), settings.ascii),
    )?;
    Ok(path)
}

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
    *COLOR_ENABLED.get_or_init(|| {
        if std::env::var("NO_COLOR").map(|v| !v.is_empty()).unwrap_or(false) {
            return false;
        }
        // Check if stdout is a tty
        unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 }
    })
}

pub fn truecolor() -> bool {
    *TRUECOLOR.get_or_init(|| {
        std::env::var("COLORTERM")
            .map(|value| {
                let value = value.to_ascii_lowercase();
                value.contains("truecolor") || value.contains("24bit")
            })
            .unwrap_or(false)
    })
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
pub const C_DIM: &str = "\x1b[2m";
pub const C_REVERSE: &str = "\x1b[7m";
pub const C_CYAN: &str = "\x1b[38;5;116m";
pub const C_GREEN: &str = "\x1b[38;5;114m";
pub const C_YELLOW: &str = "\x1b[38;5;223m";
pub const C_MAGENTA: &str = "\x1b[38;5;183m";
pub const C_BLUE: &str = "\x1b[38;5;111m";
pub const C_RED: &str = "\x1b[38;5;211m";
pub const C_BRIGHT_BLACK: &str = "\x1b[38;5;245m";

#[cfg(test)]
mod tests {
    use super::{apply_settings_text, parse_pid, Settings, Theme};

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

    #[test]
    fn parses_themes_and_cycles_in_order() {
        assert_eq!(Theme::parse("dark"), Some(Theme::Dark));
        assert_eq!(Theme::parse("light"), Some(Theme::Light));
        assert_eq!(Theme::parse("mono"), Some(Theme::Mono));
        assert_eq!(Theme::parse("unknown"), None);
        assert_eq!(Theme::Dark.next(), Theme::Light);
        assert_eq!(Theme::Light.next(), Theme::Mono);
        assert_eq!(Theme::Mono.next(), Theme::Dark);
    }

    #[test]
    fn settings_text_is_tolerant_and_supports_boolean_forms() {
        let mut settings = Settings::default();
        apply_settings_text(
            &mut settings,
            "# comment\ntheme = light\nascii = yes\nunknown = value\n",
        );
        assert_eq!(settings.theme, Theme::Light);
        assert!(settings.ascii);

        apply_settings_text(&mut settings, "theme=mono\nascii=off\n");
        assert_eq!(settings.theme, Theme::Mono);
        assert!(!settings.ascii);

        apply_settings_text(&mut settings, "theme=invalid\nascii=invalid\n");
        assert_eq!(settings.theme, Theme::Mono);
        assert!(!settings.ascii);
    }
}
