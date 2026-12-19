use clap::Parser;
use procprism::{collector, config, live, render, util};

#[derive(Parser, Debug)]
#[command(
    name = "procprism",
    version = env!("PROCPRISM_VERSION"),
    about = "Pure userspace process inspector"
)]
struct Args {
    /// PID to inspect (one-shot mode). Omit for live dashboard.
    pid: Option<String>,
}

fn main() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args = Args::parse();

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

        render::print_logo();
        match collector::capture_snapshot(&pid, collector::View::Overview) {
            Ok(snap) => render::print_process_info(&snap),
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
