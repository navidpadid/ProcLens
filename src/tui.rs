use crate::ui::{Line, Style, Tone};
use crate::util;
use crossterm::cursor::{Hide, Show};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use std::io::{self, Write};

fn fix_raw_output() {
    use std::os::unix::io::AsRawFd;

    let tty = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").ok();
    let fd = tty.as_ref().map(|file| file.as_raw_fd()).unwrap_or(libc::STDOUT_FILENO);
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut termios) == 0 {
            termios.c_oflag |= libc::OPOST;
            libc::tcsetattr(fd, libc::TCSANOW, &termios);
        }
    }
}

pub(crate) struct TerminalGuard;

impl TerminalGuard {
    pub(crate) fn enable() -> io::Result<Self> {
        enable_raw_mode()?;
        fix_raw_output();
        if let Err(error) = execute!(io::stdout(), EnterAlternateScreen, DisableLineWrap, Hide) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, EnableLineWrap, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

pub(crate) fn terminal_size() -> Option<(usize, usize)> {
    crossterm::terminal::size()
        .ok()
        .and_then(|(cols, rows)| (rows > 0 && cols > 0).then_some((rows as usize, cols as usize)))
}

pub(crate) fn terminal_rows() -> Option<usize> {
    terminal_size().map(|(rows, _)| rows)
}

fn render_status(status: &str) -> String {
    let width = terminal_size().map(|(_, width)| width).unwrap_or(0);
    let text = format!(" {status} ");
    let text = util::truncate_display_width(&text, width.max(1));
    let padding = width.saturating_sub(util::display_width(&text));
    Line::new()
        .styled(
            format!("{text}{}", " ".repeat(padding)),
            Style::new().tone(Tone::Subtext).background(Tone::Surface0),
        )
        .render()
}

fn write_frame<'a>(lines: impl IntoIterator<Item = &'a str>, status: Option<&'a str>) {
    let mut output = String::from("\x1b[?2026h\x1b[H");
    let mut first = true;
    for line in lines.into_iter().chain(status) {
        if !first {
            output.push('\n');
        }
        first = false;
        output.push_str(line);
        output.push_str("\x1b[K");
    }
    output.push_str("\x1b[J\x1b[?2026l");

    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(output.as_bytes());
    let _ = stdout.flush();
}

pub(crate) fn draw_frame(content: &str, scroll: &mut usize, page_lines: &mut usize) {
    draw_fixed_frame("", content, scroll, page_lines);
}

pub(crate) fn draw_fixed_frame(
    header: &str,
    body: &str,
    scroll: &mut usize,
    page_lines: &mut usize,
) {
    let rows = terminal_rows();
    let header_lines: Vec<&str> = header.lines().collect();
    let body_lines: Vec<&str> = body.lines().collect();
    let mut visible_header = header_lines.as_slice();
    let mut visible_body = body_lines.as_slice();
    let mut status = None;

    if let Some(rows) = rows {
        if header_lines.len() >= rows {
            *scroll = 0;
            *page_lines = 1;
            visible_header = &header_lines[..rows.saturating_sub(1)];
            visible_body = &[];
            status = Some("-- terminal too small; enlarge to view content --".to_string());
        } else {
            let remaining = rows - header_lines.len();
            if body_lines.len() > remaining {
                let capacity = remaining.saturating_sub(1);
                if capacity == 0 {
                    *scroll = 0;
                    *page_lines = 1;
                    visible_body = &[];
                    status =
                        Some(format!("-- {} rows; terminal is too small --", body_lines.len()));
                } else {
                    *page_lines = capacity;
                    let max_scroll = body_lines.len() - capacity;
                    *scroll = (*scroll).min(max_scroll);
                    visible_body = &body_lines[*scroll..*scroll + capacity];
                    status = Some(format!(
                        "-- rows {}-{} of {} | PgUp/PgDn scroll --",
                        *scroll + 1,
                        *scroll + capacity,
                        body_lines.len()
                    ));
                }
            } else {
                *scroll = 0;
                *page_lines = remaining.max(1);
            }
        }
    } else {
        *scroll = 0;
    }

    let status = status.map(|status| render_status(&status));
    let lines = visible_header.iter().copied().chain(visible_body.iter().copied());
    write_frame(lines, status.as_deref());
}
