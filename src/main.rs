use clap::Parser;

mod collector;
mod config;
mod live;
mod net;
mod procfs;
mod render;
mod util;

#[derive(Parser, Debug)]
#[command(
    name = "proclens",
    version = env!("PROCLENS_VERSION"),
    about = "Pure userspace process inspector"
)]
struct Args {
    /// PID to inspect (one-shot mode). Omit for live dashboard.
    pid: Option<String>,
}

fn main() {
    let args = Args::parse();

    // Handle --help / --version via clap automatically
    if let Some(pid_str) = args.pid {
        // Validate PID
        let pid = if pid_str.len() >= config::PID_INPUT_MAX {
            pid_str[..config::PID_INPUT_MAX - 1].to_string()
        } else {
            pid_str.clone()
        };

        // Check process exists
        let status_path = config::proc_root().join(&pid).join("status");
        if !status_path.exists() {
            eprintln!("error: no such process: {}", pid);
            eprintln!("hint: check PID or try sudo for other users' processes");
            std::process::exit(1);
        }

        render::print_logo();
        match collector::capture_snapshot(&pid, collector::View::Overview) {
            Ok(snap) => render::print_process_info(&snap),
            Err(e) => {
                eprintln!("error: failed to capture snapshot: {}", e);
                std::process::exit(1);
            }
        }
    } else {
        // Live mode
        render::print_logo();
        if let Err(e) = live::run_live() {
            eprintln!("error: {}", e);
            std::process::exit(1);
        }
    }
}
