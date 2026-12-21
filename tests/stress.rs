#![cfg(target_os = "linux")]

use procprism::collector::{self, CaptureMode, View};
use procprism::config::{MAX_SOCKET_DETAILS, MAX_SOCKET_FD_SCAN, MAX_THREAD_DETAILS};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());

const STAT: &str =
    "123 (stress) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n";

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn fake_proc() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(&root.join("uptime"), "1000.00 0.00\n");
    write(
        &root.join("123/status"),
        "Name:\tstress\nVmRSS:\t1024 kB\nVmSize:\t2048 kB\nVmSwap:\t0 kB\nRssAnon:\t512 kB\nRssFile:\t256 kB\nRssShmem:\t128 kB\nThreads:\t4121\n",
    );
    write(&root.join("123/stat"), &STAT.replace(" 1 0 12345", " 4121 0 12345"));
    write(
        &root.join("123/io"),
        "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
    );
    write(&root.join("123/maps"), "00400000-00401000 r-xp 00000000 00:00 0 /bin/stress\n");
    write(&root.join("123/cmdline"), "/bin/stress\0");
    write(&root.join("123/oom_score_adj"), "0\n");
    write(&root.join("123/task/123/stat"), STAT);
    for &name in &["tcp", "tcp6", "udp", "udp6"] {
        write(
            &root.join(format!("123/net/{name}")),
            "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n",
        );
    }
    write(&root.join("123/net/unix"), "Num       RefCount Protocol Flags    Type St Inode Path\n");
    fs::create_dir_all(root.join("123/fd")).unwrap();
    dir
}

fn sample_rss_kib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
}

#[test]
#[ignore = "stress test; run through make stress"]
fn very_large_thread_and_fd_counts_are_bounded() {
    let _guard = ENV_LOCK.lock().unwrap();
    let proc = fake_proc();
    let thread_total = MAX_THREAD_DETAILS + 25;
    for tid in 1..=thread_total {
        let tid = tid as u32 + 1000;
        write(&proc.path().join(format!("123/task/{tid}/stat")), STAT);
    }
    for fd in 0..(MAX_SOCKET_FD_SCAN + 25) {
        std::os::unix::fs::symlink("socket:[4242]", proc.path().join(format!("123/fd/{fd}")))
            .unwrap();
    }

    std::env::set_var("PROCPRISM_PROC_DIR", proc.path());
    std::env::remove_var("PROCPRISM_CGROUP_DIR");
    let started = Instant::now();
    let snapshot =
        collector::capture_snapshot_with_mode("123", View::Overview, CaptureMode::Extended)
            .unwrap();
    std::env::remove_var("PROCPRISM_PROC_DIR");

    assert_eq!(snapshot.threads.len(), MAX_THREAD_DETAILS);
    assert!(snapshot.threads_truncated);
    assert_eq!(snapshot.thread_count, thread_total as u64);
    assert!(snapshot.network_brief.socket_scan_truncated);
    assert_eq!(snapshot.network_brief.socket_fds, MAX_SOCKET_FD_SCAN);
    assert!(snapshot.network_brief.socket_details_truncated);
    assert_eq!(snapshot.sockets.len(), MAX_SOCKET_DETAILS);
    assert!(!snapshot.network_brief.inventory_complete);
    assert!(snapshot.fd_inventory.entries.len() <= 512);
    assert!(snapshot.fd_inventory.entries_truncated);
    assert!(started.elapsed() < Duration::from_secs(30), "capture took {:?}", started.elapsed());
}

#[test]
#[ignore = "stress test; run through make stress"]
fn rapid_process_exit_never_panics_or_hangs() {
    let _guard = ENV_LOCK.lock().unwrap();
    std::env::remove_var("PROCPRISM_PROC_DIR");
    std::env::remove_var("PROCPRISM_CGROUP_DIR");
    let started = Instant::now();
    let mut successes = 0usize;
    for _ in 0..80 {
        let mut child = std::process::Command::new("/bin/true").spawn().unwrap();
        let pid = child.id().to_string();
        if collector::capture_snapshot(&pid, View::Overview).is_ok() {
            successes += 1;
        }
        let _ = child.wait();
    }
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(successes <= 80);
}

#[test]
#[ignore = "stress test; run through make stress"]
fn repeated_capture_memory_stays_bounded() {
    let _guard = ENV_LOCK.lock().unwrap();
    let proc = fake_proc();
    for tid in 0..64 {
        write(&proc.path().join(format!("123/task/{tid}/stat")), STAT);
    }
    std::env::set_var("PROCPRISM_PROC_DIR", proc.path());
    std::env::remove_var("PROCPRISM_CGROUP_DIR");

    for _ in 0..20 {
        let _ = collector::capture_snapshot("123", View::Overview).unwrap();
    }
    let baseline = sample_rss_kib().unwrap_or(0);
    for _ in 0..200 {
        let _ = collector::capture_snapshot("123", View::Overview).unwrap();
    }
    let final_rss = sample_rss_kib().unwrap_or(0);
    std::env::remove_var("PROCPRISM_PROC_DIR");

    let growth = final_rss.saturating_sub(baseline);
    println!(
        "{{\"baseline_rss_kib\":{baseline},\"final_rss_kib\":{final_rss},\"growth_kib\":{growth}}}"
    );
    assert!(growth < 32 * 1024, "RSS grew by {growth} KiB");
}
