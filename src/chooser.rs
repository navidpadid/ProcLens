use crate::render;
use crate::tui;
use crate::ui::{self, Line, Style, Tone};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::io;
use std::time::Duration;

const OPTIONS: [&str; 3] = ["Live process list", "Enter a PID", "Quit"];
const OPTION_DETAILS: [&str; 3] = [
    "Browse, filter, and sort running processes",
    "Open a known process ID directly",
    "Leave ProcPrism",
];
const FULL_WELCOME_MIN_WIDTH: usize = 79;
const FULL_WELCOME_MIN_HEIGHT: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooserOutcome {
    ProcessList,
    ManualPid,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChooserAction {
    None,
    Redraw,
    Exit(ChooserOutcome),
}

#[derive(Debug, Clone, Default)]
struct ChooserState {
    selected: usize,
}

impl ChooserState {
    fn new() -> Self {
        Self::default()
    }

    fn move_selection(&mut self, delta: isize) {
        let last = OPTIONS.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }

    fn outcome(&self) -> ChooserOutcome {
        match self.selected {
            0 => ChooserOutcome::ProcessList,
            1 => ChooserOutcome::ManualPid,
            _ => ChooserOutcome::Cancelled,
        }
    }
}

fn fit_width(text: &str, width: usize) -> String {
    crate::util::truncate_display_width(text, width)
}

fn full_welcome_lines() -> Vec<String> {
    crate::frame::capture(render::print_logo).lines().map(str::to_string).collect()
}

fn render_chooser(state: &ChooserState, width: usize, height: usize) -> (String, String) {
    let width = width.max(1);
    let mut header = Vec::new();
    if width >= FULL_WELCOME_MIN_WIDTH && height >= FULL_WELCOME_MIN_HEIGHT {
        header.extend(full_welcome_lines());
    }
    let subtitle = Line::new()
        .styled("Select a process list or enter a PID.", Style::new().tone(Tone::Subtext))
        .truncate(width);
    if width >= 40 {
        header.extend(
            ui::panel_with_right(
                "PROC PRISM - CHOOSE TARGET",
                "userspace procfs inspector",
                &[subtitle],
                width,
            )
            .iter()
            .map(Line::render),
        );
    } else {
        header.push(ui::top_bar("PROC PRISM - CHOOSE TARGET", width).render());
        header.push(subtitle.render());
    }
    let hints = if width < 70 {
        ui::key_hints(
            &[
                ("q/Esc", "cancel"),
                ("Enter", "select"),
                ("↑/↓", "move"),
                ("p", "list"),
                ("i", "PID"),
            ],
            width,
        )
    } else {
        ui::key_hints(
            &[
                ("q/Esc", "cancel"),
                ("Enter", "select"),
                ("Up/Down", "move"),
                ("Home/End", "first/last"),
                ("p", "list"),
                ("i", "PID"),
            ],
            width,
        )
    };
    header.push(hints.render());
    let body = OPTIONS
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let selected = state.selected == index;
            let marker = if selected { ">" } else { " " };
            let label = format!("{marker} {}. {option}", index + 1);
            let detail = OPTION_DETAILS[index];
            if selected {
                ui::selected_row(fit_width(&format!("{label}  {detail}"), width), width).render()
            } else {
                Line::new()
                    .styled(label, Style::new().tone(Tone::Plain))
                    .styled(format!("  {detail}"), Style::new().tone(Tone::Muted))
                    .truncate(width)
                    .render()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    (header.join("\n"), body)
}

fn body_capacity(header_rows: usize, body_rows: usize, terminal_rows: usize) -> (usize, bool) {
    if header_rows >= terminal_rows {
        return (0, false);
    }
    let remaining = terminal_rows - header_rows;
    if body_rows > remaining {
        let capacity = remaining.saturating_sub(1);
        (capacity, capacity > 0)
    } else {
        (remaining, false)
    }
}

fn ensure_selected_visible(
    selected: usize,
    header_rows: usize,
    body_rows: usize,
    terminal_rows: usize,
    scroll: &mut usize,
    page_lines: &mut usize,
) {
    let (capacity, scrollable) = body_capacity(header_rows, body_rows, terminal_rows);
    *page_lines = capacity.max(1);
    if !scrollable {
        *scroll = 0;
        return;
    }
    *scroll = (*scroll).min(body_rows - capacity);
    if selected < *scroll {
        *scroll = selected;
    } else if selected >= scroll.saturating_add(capacity) {
        *scroll = selected + 1 - capacity;
    }
}

fn handle_key(state: &mut ChooserState, key: KeyEvent) -> ChooserAction {
    if key.kind == KeyEventKind::Release {
        return ChooserAction::None;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let enter =
        key.code == KeyCode::Enter || (ctrl && matches!(key.code, KeyCode::Char('j' | 'm')));
    if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
        return ChooserAction::Exit(ChooserOutcome::Cancelled);
    }
    if (ctrl && !enter) || alt {
        return ChooserAction::None;
    }
    if enter {
        return ChooserAction::Exit(state.outcome());
    }
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            state.move_selection(-1);
            ChooserAction::Redraw
        }
        KeyCode::Down | KeyCode::Char('j') => {
            state.move_selection(1);
            ChooserAction::Redraw
        }
        KeyCode::Home => {
            state.selected = 0;
            ChooserAction::Redraw
        }
        KeyCode::End | KeyCode::PageDown => {
            state.selected = OPTIONS.len() - 1;
            ChooserAction::Redraw
        }
        KeyCode::PageUp => {
            state.selected = 0;
            ChooserAction::Redraw
        }
        KeyCode::Char('1' | 'p' | 'l') => ChooserAction::Exit(ChooserOutcome::ProcessList),
        KeyCode::Char('2' | 'i' | 'm') => ChooserAction::Exit(ChooserOutcome::ManualPid),
        KeyCode::Char('3' | 'q') | KeyCode::Esc => ChooserAction::Exit(ChooserOutcome::Cancelled),
        _ => ChooserAction::None,
    }
}

fn draw_chooser(state: &ChooserState, scroll: &mut usize, page_lines: &mut usize) {
    let (height, width) = tui::terminal_size().unwrap_or((24, 80));
    let (header, body) = render_chooser(state, width, height);
    ensure_selected_visible(
        state.selected,
        header.lines().count(),
        body.lines().count(),
        height,
        scroll,
        page_lines,
    );
    tui::draw_fixed_frame(&header, &body, scroll, page_lines);
}

fn drain_pending_events() {
    while matches!(event::poll(Duration::from_millis(0)), Ok(true)) {
        if event::read().is_err() {
            break;
        }
    }
}

fn exit_chooser(outcome: ChooserOutcome) -> Result<ChooserOutcome> {
    if outcome != ChooserOutcome::ManualPid {
        drain_pending_events();
    }
    Ok(outcome)
}

pub(crate) fn run_chooser() -> Result<ChooserOutcome> {
    let mut state = ChooserState::new();
    let mut scroll = 0;
    let mut page_lines = 1;
    let mut dirty = true;
    loop {
        if crate::live::requested_termination_signal().is_some() {
            return exit_chooser(ChooserOutcome::Cancelled);
        }
        if dirty {
            draw_chooser(&state, &mut scroll, &mut page_lines);
            dirty = false;
        }
        match event::poll(Duration::from_millis(250)) {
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
            Event::Key(key) => match handle_key(&mut state, key) {
                ChooserAction::None => {}
                ChooserAction::Redraw => dirty = true,
                ChooserAction::Exit(outcome) => return exit_chooser(outcome),
            },
            Event::Resize(_, _) => dirty = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooser_defaults_to_process_list_and_clamps_navigation() {
        let mut state = ChooserState::new();
        assert_eq!(state.outcome(), ChooserOutcome::ProcessList);
        state.move_selection(-1);
        assert_eq!(state.outcome(), ChooserOutcome::ProcessList);
        state.move_selection(1);
        assert_eq!(state.outcome(), ChooserOutcome::ManualPid);
        state.move_selection(1);
        assert_eq!(state.outcome(), ChooserOutcome::Cancelled);
        state.move_selection(1);
        assert_eq!(state.outcome(), ChooserOutcome::Cancelled);
        state.move_selection(-2);
        assert_eq!(state.outcome(), ChooserOutcome::ProcessList);
    }

    #[test]
    fn chooser_renders_safe_choices_and_narrow_width() {
        let state = ChooserState::new();
        let (header, body) = render_chooser(&state, 24, 24);
        assert!(header.contains("PROC PRISM"));
        assert!(body.contains("> 1. Live process list"));
        assert!(body.contains("  2. Enter a PID"));
        assert!(body.contains("  3. Quit"));
        assert!(header.lines().all(|line| crate::util::display_width(line) <= 24));
        assert!(body.lines().all(|line| crate::util::display_width(line) <= 24));
        assert_eq!(crate::util::display_width(&fit_width("界界", 3)), 2);
        assert_eq!(fit_width("界界", 3), "界");
        assert_eq!(fit_width("e\u{301}x", 1), "e\u{301}");
    }

    #[test]
    fn chooser_scroll_keeps_selected_option_visible_at_80x6() {
        let mut state = ChooserState::new();
        let (header, body) = render_chooser(&state, 80, 6);
        let header_rows = header.lines().count();
        let body_rows = body.lines().count();
        assert_eq!(header_rows, 4);
        assert_eq!(body_rows, OPTIONS.len());

        let mut scroll = 0;
        let mut page_lines = 1;
        ensure_selected_visible(
            state.selected,
            header_rows,
            body_rows,
            6,
            &mut scroll,
            &mut page_lines,
        );
        assert_eq!((scroll, page_lines), (0, 1));

        state.selected = 1;
        ensure_selected_visible(
            state.selected,
            header_rows,
            body_rows,
            6,
            &mut scroll,
            &mut page_lines,
        );
        assert_eq!((scroll, page_lines), (1, 1));
        assert!(state.selected >= scroll && state.selected < scroll + page_lines);

        state.selected = 2;
        ensure_selected_visible(
            state.selected,
            header_rows,
            body_rows,
            6,
            &mut scroll,
            &mut page_lines,
        );
        assert_eq!((scroll, page_lines), (2, 1));
        assert!(state.selected >= scroll && state.selected < scroll + page_lines);

        state.selected = 0;
        ensure_selected_visible(
            state.selected,
            header_rows,
            body_rows,
            6,
            &mut scroll,
            &mut page_lines,
        );
        assert_eq!(scroll, 0);
    }

    #[test]
    fn chooser_scroll_stays_zero_at_normal_height() {
        let mut state = ChooserState::new();
        state.selected = OPTIONS.len() - 1;
        let (header, body) = render_chooser(&state, 80, 24);
        let mut scroll = 0;
        let mut page_lines = 1;
        ensure_selected_visible(
            state.selected,
            header.lines().count(),
            body.lines().count(),
            24,
            &mut scroll,
            &mut page_lines,
        );
        assert_eq!(scroll, 0);
        assert!(page_lines >= OPTIONS.len());
    }

    #[test]
    fn chooser_places_welcome_info_above_selection() {
        let state = ChooserState::new();
        let (header, body) = render_chooser(&state, 80, 24);
        let release = header.find("latest release:").expect("missing release info");
        let version = header.find("version:").expect("missing version info");
        let star = header.find("like ProcPrism?").expect("missing star info");
        let title = header.find("PROC PRISM - CHOOSE TARGET").expect("missing chooser title");
        assert!(release < version && version < star && star < title);
        assert!(body.contains("Live process list"));
    }

    #[test]
    fn chooser_keys_support_selection_shortcuts_and_cancel() {
        let mut state = ChooserState::new();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(handle_key(&mut state, key(KeyCode::Down)), ChooserAction::Redraw);
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Enter)),
            ChooserAction::Exit(ChooserOutcome::ManualPid)
        );
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Char('p'))),
            ChooserAction::Exit(ChooserOutcome::ProcessList)
        );
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Char('i'))),
            ChooserAction::Exit(ChooserOutcome::ManualPid)
        );
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Esc)),
            ChooserAction::Exit(ChooserOutcome::Cancelled)
        );
    }
    #[test]
    fn paging_keys_jump_between_first_and_last_options() {
        let mut state = ChooserState::new();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(handle_key(&mut state, key(KeyCode::PageDown)), ChooserAction::Redraw);
        assert_eq!(state.selected, OPTIONS.len() - 1);
        assert_eq!(handle_key(&mut state, key(KeyCode::PageUp)), ChooserAction::Redraw);
        assert_eq!(state.selected, 0);
    }
}
