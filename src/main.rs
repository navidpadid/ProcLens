use procprism::cli::{self, Args};
use procprism::{collector, config, json, live, render, util};

fn main() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args = <Args as clap::Parser>::parse();
    if let Some(path) = args.config.clone() {
        config::set_config_path(path);
    }
    let mut settings = config::load_settings();
    if let Some(theme) = args.theme.as_deref().and_then(config::Theme::parse) {
        settings.theme = theme;
    }
    if args.ascii {
        settings.ascii = true;
    } else if args.no_ascii {
        settings.ascii = false;
    }
    config::apply_settings(settings);

    let sections = match cli::parse_sections(&args.sections) {
        Ok(sections) => sections,
        Err(error) => {
            eprintln!("error: {}", util::terminal_safe(&error));
            eprintln!("hint: choose from all, process, memory, network, io, threads, cgroup");
            std::process::exit(2);
        }
    };

    if args.save_config {
        if let Err(error) = config::save_settings(settings) {
            eprintln!("error: failed to save configuration: {error}");
            std::process::exit(1);
        }
        if args.pid.is_none() {
            return;
        }
    }

    // Handle --help / --version via clap automatically
    if let Some(pid_str) = args.pid {
        let pid = match config::parse_pid(&pid_str) {
            Ok(pid) => pid,
            Err(error) => {
                eprintln!("error: {}", util::terminal_safe(&error));
                eprintln!("hint: pass a numeric PID such as 123");
                std::process::exit(1);
            }
        };

        // Check process exists
        let status_path = config::proc_root().join(&pid).join("status");
        if let Err(error) = std::fs::metadata(&status_path) {
            if error.kind() == std::io::ErrorKind::NotFound {
                eprintln!("error: no such process: {}", pid);
                eprintln!("hint: check PID or try sudo for other users' processes");
            } else {
                eprintln!("error: failed to access process {}: {}", pid, error);
                eprintln!(
                    "hint: check PID and permissions, or try sudo for other users' processes"
                );
            }
            std::process::exit(1);
        }

        let filtered = args.compact || args.json || !sections.is_empty();
        if !filtered {
            render::print_logo();
        }
        let capture_mode = if args.json
            && (sections.is_empty()
                || sections.contains(&render::Section::All)
                || sections.contains(&render::Section::Process))
        {
            collector::CaptureMode::Extended
        } else {
            collector::CaptureMode::Standard
        };
        match collector::capture_snapshot_with_mode(&pid, collector::View::Overview, capture_mode) {
            Ok(snap) => {
                if args.json {
                    if let Err(error) = json::print_snapshot(&snap, &sections) {
                        eprintln!("error: failed to serialize snapshot: {error}");
                        std::process::exit(1);
                    }
                } else if args.compact {
                    render::print_compact(&snap, &sections);
                } else {
                    render::print_selected(&snap, &sections);
                }
            }
            Err(e) => {
                let error = format!("{e:#}");
                eprintln!("error: failed to capture snapshot: {}", util::terminal_safe(&error));
                std::process::exit(1);
            }
        }
    } else {
        // Live mode
        render::print_logo();
        if let Err(e) = live::run_live() {
            let error = format!("{e:#}");
            eprintln!("error: {}", util::terminal_safe(&error));
            std::process::exit(1);
        }
    }
}
