#![cfg(target_os = "linux")]

use procprism::collector::{self, View};
use procprism::json;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;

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
        "Name:\tperf\nVmRSS:\t1024 kB\nVmSize:\t2048 kB\nRssAnon:\t512 kB\nRssFile:\t512 kB\n",
    );
    write(
        &root.join("123/stat"),
        "123 (perf) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(
        &root.join("123/io"),
        "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
    );
    write(&root.join("123/maps"), "00400000-00401000 r-xp 00000000 00:00 0 /bin/perf\n");
    write(&root.join("123/cmdline"), "/bin/perf\0");
    write(&root.join("123/oom_score_adj"), "0\n");
    write(
        &root.join("123/task/123/stat"),
        "123 (perf) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(&root.join("123/task/123/status"), "Cpus_allowed_list:\t0-3\n");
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

fn rss_kib() -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
        })
        .unwrap_or(0)
}

fn percentile(samples: &mut [Duration], percentile: usize) -> Duration {
    samples.sort_unstable();
    let index = (samples.len().saturating_sub(1) * percentile / 100).min(samples.len() - 1);
    samples[index]
}

#[test]
#[ignore = "performance budget; run through make perf-budget"]
fn capture_and_json_render_stay_within_budget() {
    let proc = fake_proc();
    std::env::set_var("PROCPRISM_PROC_DIR", proc.path());
    std::env::remove_var("PROCPRISM_CGROUP_DIR");

    let mut capture_samples = Vec::new();
    let mut render_samples = Vec::new();
    for _ in 0..20 {
        let snapshot = collector::capture_snapshot("123", View::Overview).unwrap();
        std::hint::black_box(json::snapshot_value(&snapshot, &[]).unwrap());
    }
    let baseline = rss_kib();
    for _ in 0..200 {
        let started = Instant::now();
        let snapshot = collector::capture_snapshot("123", View::Overview).unwrap();
        capture_samples.push(started.elapsed());

        let started = Instant::now();
        let value = json::snapshot_value(&snapshot, &[]).unwrap();
        let encoded = serde_json::to_vec(&value).unwrap();
        std::hint::black_box(encoded);
        render_samples.push(started.elapsed());
    }
    let final_rss = rss_kib();
    std::env::remove_var("PROCPRISM_PROC_DIR");

    let capture_p95 = percentile(&mut capture_samples, 95);
    let render_p95 = percentile(&mut render_samples, 95);
    let growth = final_rss.saturating_sub(baseline);
    println!(
        "{{\"capture_p95_us\":{},\"json_render_p95_us\":{},\"rss_growth_kib\":{growth}}}",
        capture_p95.as_micros(),
        render_p95.as_micros()
    );
    assert!(capture_p95 < Duration::from_millis(250), "capture p95 {capture_p95:?}");
    assert!(render_p95 < Duration::from_millis(100), "JSON render p95 {render_p95:?}");
    assert!(growth < 16 * 1024, "RSS grew by {growth} KiB");
}
