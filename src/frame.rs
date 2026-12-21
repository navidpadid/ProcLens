use std::cell::RefCell;

thread_local! {
    static BUFFER: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn begin() {
    BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        debug_assert!(buffer.is_none(), "frame capture already active");
        *buffer = Some(String::new());
    });
}

pub fn finish() -> String {
    BUFFER.with(|buffer| buffer.borrow_mut().take().unwrap_or_default())
}

pub fn capture(render: impl FnOnce()) -> String {
    begin();
    render();
    finish()
}

fn adapt(text: String) -> String {
    if crate::config::ascii_mode() {
        crate::util::ascii_text(&text)
    } else {
        text
    }
}

pub fn text(args: std::fmt::Arguments<'_>) {
    let text = adapt(args.to_string());
    BUFFER.with(|buffer| {
        if let Some(buffer) = buffer.borrow_mut().as_mut() {
            buffer.push_str(&text);
        } else {
            std::print!("{text}");
        }
    });
}

pub fn line(args: std::fmt::Arguments<'_>) {
    let text = adapt(args.to_string());
    BUFFER.with(|buffer| {
        if let Some(buffer) = buffer.borrow_mut().as_mut() {
            buffer.push_str(&text);
            buffer.push('\n');
        } else {
            std::println!("{text}");
        }
    });
}

pub fn newline() {
    line(format_args!(""));
}

macro_rules! emit {
    ($($arg:tt)*) => {
        $crate::frame::text(format_args!($($arg)*))
    };
}

macro_rules! emitln {
    () => {
        $crate::frame::newline()
    };
    ($($arg:tt)*) => {
        $crate::frame::line(format_args!($($arg)*))
    };
}
