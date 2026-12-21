use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn spawn_retry(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match command.spawn() {
            Err(error)
                if error.raw_os_error() == Some(libc::ETXTBSY)
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

fn fake_proc() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        &root.join("123/status"),
        "Name:\tfoo\nVmRSS:\t  1024 kB\nVmSize:\t  2048 kB\nVmSwap:\t    64 kB\nRssAnon:\t   512 kB\nRssFile:\t   256 kB\nRssShmem:\t   128 kB\n",
    );
    write(
        &root.join("123/stat"),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(
        &root.join("123/io"),
        "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
    );
    write(
        &root.join("123/maps"),
        "00400000-0040b000 r--p 00000000 00:00 0 /usr/bin/foo\n0040b000-00410000 r-xp 0000b000 00:00 0 /usr/bin/foo\n00410000-00412000 rw-p 00000000 00:00 0 /usr/bin/foo\n01a00000-01a21000 rw-p 00000000 00:00 0 [heap]\n7ffd12345000-7ffd12366000 rw-p 00000000 00:00 0 [stack]\n",
    );
    write(&root.join("123/cmdline"), "/usr/bin/foo --bar\0");
    write(&root.join("123/oom_score_adj"), "0\n");
    write(&root.join("uptime"), "1000.00 0.00\n");
    write(
        &root.join("123/task/123/stat"),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(&root.join("123/task/123/status"), "Cpus_allowed_list:\t0-3\n");
    write(&root.join("123/schedstat"), "1000000 2000000 42\n");
    write(
        &root.join("123/net/tcp"),
        "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
    );
    write(
        &root.join("123/net/tcp6"),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n",
    );
    write(
        &root.join("123/net/udp"),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n",
    );
    write(
        &root.join("123/net/udp6"),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n",
    );
    write(&root.join("123/net/unix"), "Num       RefCount Protocol Flags    Type St Inode Path\n");
    fs::create_dir_all(root.join("123/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[4242]", root.join("123/fd/3")).unwrap();
    dir
}

#[test]
fn one_shot_prints_all_sections() {
    let proc = fake_proc();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("Memory Pressure Statistics"))
        .stdout(predicate::str::contains("Memory Layout:"))
        .stdout(predicate::str::contains("Memory Region Sizes (relative; not an address map):"))
        .stdout(predicate::str::contains("135168 bytes"))
        .stdout(predicate::str::contains("50.0000%"))
        .stdout(predicate::str::contains("Low:").not())
        .stdout(predicate::str::contains("High:").not())
        .stdout(predicate::str::contains("Code Section:     unavailable"))
        .stdout(predicate::str::contains("CPU Usage (lifetime avg):"))
        .stdout(predicate::str::contains("[network]"))
        .stdout(predicate::str::contains("sockets_total: 1 (tcp: 1, udp: 0, unix: 0)"))
        .stdout(predicate::str::contains("rx_bytes: N/A (no TCP lifetime counters)"))
        .stdout(predicate::str::contains("tcp_queue_bytes: rx=0 tx=0 (queued)"))
        .stdout(predicate::str::contains("tcp_counters_complete: false"))
        .stdout(predicate::str::contains("net_devices: lo=1"))
        .stdout(predicate::str::contains("Open Sockets:"))
        .stdout(predicate::str::contains("Rates: N/A (no TCP lifetime counters)"))
        .stdout(predicate::str::contains("Rates: RX=").not())
        .stdout(predicate::str::contains("127.0.0.1:8080"))
        .stdout(predicate::str::contains("[io]"))
        .stdout(predicate::str::contains("avg_read_bytes_per_syscall: 100 B"))
        .stdout(predicate::str::contains("io_intensity: 12 KB"))
        .stdout(predicate::str::contains("KPRIO  NICE"))
        .stdout(predicate::str::contains("CPU bar scale: 0..100.00%"))
        .stdout(predicate::str::contains("CPU_BAR"))
        .stdout(predicate::str::contains("Total threads: 1"));
}

#[test]
fn missing_status_memory_fields_are_na_not_zero() {
    let proc = fake_proc();
    write(&proc.path().join("123/status"), "Name:\tfoo\n");
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("RSS (Resident):  N/A"))
        .stdout(predicate::str::contains("- Anonymous:   N/A"))
        .stdout(predicate::str::contains("- File-backed: N/A"))
        .stdout(predicate::str::contains("- Shared Mem:  N/A"))
        .stdout(predicate::str::contains("VSZ (Virtual):   N/A"))
        .stdout(predicate::str::contains("Swap Usage:      N/A"))
        .stdout(predicate::str::contains("RSS (Resident):  0 KB").not());
}

#[test]
fn kernel_priority_and_nice_are_distinct_fields() {
    let proc = fake_proc();
    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("KPRIO  NICE"));
    let thread = stdout.lines().find(|line| line.starts_with("123 ")).unwrap();
    let fields: Vec<&str> = thread.split_whitespace().collect();
    let affinity = fields.iter().position(|field| *field == "0-3").unwrap();
    assert_eq!(&fields[affinity - 2..affinity], &["20", "0"]);
}

#[test]
fn missing_process_fails_with_hint() {
    let proc = fake_proc();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("999")
        .assert()
        .failure()
        .stderr(predicate::str::contains("error: no such process: 999"))
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn inaccessible_process_status_is_not_reported_as_missing() {
    let proc = TempDir::new().unwrap();
    fs::write(proc.path().join("123"), "not a directory").unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to access process 123"))
        .stderr(predicate::str::contains("no such process").not());
}

#[test]
fn missing_io_reports_unavailable() {
    let proc = fake_proc();
    fs::remove_file(proc.path().join("123/io")).unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("status: unavailable"))
        .stdout(predicate::str::contains("/proc/<pid>/io not found"))
        .stdout(predicate::str::contains("CONFIG_TASK_IO_ACCOUNTING").not());
}

#[test]
fn network_inventory_failure_is_unavailable_not_zero() {
    let proc = fake_proc();
    fs::remove_dir_all(proc.path().join("123/fd")).unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("sockets_total: unavailable"))
        .stdout(predicate::str::contains("socket_inventory: unavailable"))
        .stdout(predicate::str::contains("tcp_counters_complete: false"))
        .stdout(predicate::str::contains("rx_bytes: N/A (socket inventory incomplete)"))
        .stdout(predicate::str::contains("drops: N/A"))
        .stdout(predicate::str::contains("drops_complete: false"))
        .stdout(predicate::str::contains("No open sockets").not())
        .stdout(predicate::str::contains("sockets_total: 0").not());
}

#[test]
fn missing_udp_table_does_not_invalidate_tcp_counters() {
    let proc = fake_proc();
    fs::remove_file(proc.path().join("123/net/udp")).unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("socket_table udp: unavailable"))
        .stdout(predicate::str::contains("udp_kernel_memory: N/A"))
        .stdout(predicate::str::contains("drops: N/A"))
        .stdout(predicate::str::contains("drops_complete: false"))
        .stdout(predicate::str::contains("tcp_queue_bytes: rx=0 tx=0 (queued)"));
}

#[test]
fn unknown_socket_family_is_counted_without_fake_endpoints() {
    let proc = fake_proc();
    std::os::unix::fs::symlink("socket:[9999]", proc.path().join("123/fd/9")).unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("sockets_total: 2 (tcp: 1, udp: 0, unix: 0, other: 1)"))
        .stdout(predicate::str::contains("Local:  unknown  Remote: unknown"));
}

#[test]
fn duplicate_socket_fds_are_distinct_from_unique_sockets() {
    let proc = fake_proc();
    std::os::unix::fs::symlink("socket:[4242]", proc.path().join("123/fd/4")).unwrap();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("sockets_total: 1 (tcp: 1, udp: 0, unix: 0)"))
        .stdout(predicate::str::contains("socket_fds: 2"));
}

#[test]
fn invalid_pid_is_rejected_before_proc_lookup() {
    let proc = fake_proc();
    for pid in ["../123", "12/34", "+123", "１２３"] {
        Command::cargo_bin("procprism")
            .unwrap()
            .env("PROCPRISM_PROC_DIR", proc.path())
            .arg(pid)
            .assert()
            .failure()
            .stderr(predicate::str::contains("invalid PID"));
    }

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .write_stdin("../123\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid PID"));
}

#[test]
fn non_tty_live_capture_failure_is_nonzero() {
    let proc = fake_proc();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .write_stdin("999\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to capture snapshot"));
}

#[test]
fn version_uses_cargo_version_by_default() {
    Command::cargo_bin("procprism")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn non_tty_live_without_pid_fails() {
    let proc = fake_proc();
    for input in ["", "\n"] {
        Command::cargo_bin("procprism")
            .unwrap()
            .env("PROCPRISM_PROC_DIR", proc.path())
            .write_stdin(input)
            .assert()
            .failure()
            .stderr(predicate::str::contains("no PID provided"));
    }
}

#[test]
fn process_controlled_text_cannot_inject_terminal_controls() {
    let proc = fake_proc();
    for name in ["123/stat", "123/task/123/stat"] {
        let path = proc.path().join(name);
        let stat = fs::read_to_string(&path).unwrap().replace("my proc", "\u{1b}[2Jevil");
        fs::write(path, stat).unwrap();
    }
    fs::write(proc.path().join("123/cmdline"), b"/bin/evil\nINJECT\x1b[31m\0").unwrap();

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("\\u{1b}[2Jevil"))
        .stdout(predicate::str::contains("\\nINJECT"))
        .stdout(predicate::str::contains("\\u{1b}[31m"))
        .stdout(predicate::str::contains("\u{1b}[").not());
}

#[test]
fn invalid_pid_errors_escape_terminal_controls() {
    Command::cargo_bin("procprism")
        .unwrap()
        .arg("\u{1b}[2J")
        .assert()
        .failure()
        .stderr(predicate::str::contains("\\u{1b}[2J"))
        .stderr(predicate::str::contains("\u{1b}[").not());
}

#[test]
fn udp_drops_kernel_memory_and_listener_backlog_are_distinct() {
    let proc = fake_proc();
    write(
        &proc.path().join("123/net/tcp"),
        "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000001 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
    );
    write(
        &proc.path().join("123/net/udp"),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n   0: 00000000:14E9 00000000:0000 07 00000010:00000020 00:00000000 00000000 1000 0 5252 2 0000000000000000 19989\n",
    );
    std::os::unix::fs::symlink("socket:[5252]", proc.path().join("123/fd/4")).unwrap();

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("tcp_queue_bytes: rx=0 tx=0 (queued)"))
        .stdout(predicate::str::contains("tcp_listen_backlog: 1 (pending connections)"))
        .stdout(predicate::str::contains("udp_kernel_memory: rx_alloc=32 tx_alloc=16 (bytes)"))
        .stdout(predicate::str::contains("drops: 19989"))
        .stdout(predicate::str::contains("drops_complete: true"))
        .stdout(predicate::str::contains("udp_queue_bytes").not());
}

#[test]
fn unix_table_with_non_utf8_path_keeps_valid_listener() {
    let proc = fake_proc();
    let mut unix = b"Num       RefCount Protocol Flags    Type St Inode Path\n".to_vec();
    unix.extend_from_slice(
        b"0000000000000000: 00000002 00000000 00000000 0001 01 777 /tmp/procprism-\xff.sock\n",
    );
    unix.extend_from_slice(
        b"0000000000000000: 00000002 00000000 00010000 0001 01 6262 /tmp/procprism-listener.sock\n",
    );
    fs::write(proc.path().join("123/net/unix"), unix).unwrap();
    std::os::unix::fs::symlink("socket:[777]", proc.path().join("123/fd/5")).unwrap();
    std::os::unix::fs::symlink("socket:[6262]", proc.path().join("123/fd/6")).unwrap();

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("unix: 2"))
        .stdout(predicate::str::contains("/tmp/procprism-\u{fffd}.sock"))
        .stdout(predicate::str::contains("/tmp/procprism-listener.sock"))
        .stdout(predicate::str::contains("State: LISTEN"));
}

fn set_num_threads(proc: &TempDir, count: u64) {
    let path = proc.path().join("123/stat");
    let stat = fs::read_to_string(&path).unwrap();
    let rparen = stat.rfind(')').unwrap();
    let mut fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    let count = count.to_string();
    fields[17] = &count;
    fs::write(&path, format!("{} {}", &stat[..=rparen], fields.join(" "))).unwrap();
}

#[test]
fn missing_task_directory_keeps_stat_thread_count_and_unknown_metadata() {
    let proc = fake_proc();
    set_num_threads(&proc, 4);
    fs::remove_dir_all(proc.path().join("123/task")).unwrap();

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("Total threads: 4"))
        .stdout(predicate::str::is_match(r"123\s+my proc\s+N/A\s+S\s+N/A\s+N/A\s+N/A").unwrap())
        .stdout(predicate::str::contains("CPU values are lifetime averages.").not());
}

#[test]
fn missing_uptime_marks_lifetime_cpu_unavailable() {
    let proc = fake_proc();
    fs::remove_file(proc.path().join("uptime")).unwrap();

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("CPU Usage:       N/A"))
        .stdout(predicate::str::contains("CPU Usage (lifetime avg)").not());
}

#[test]
fn partial_io_record_is_unavailable_instead_of_zero_filled() {
    let proc = fake_proc();
    write(&proc.path().join("123/io"), "rchar: 1000\n");

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("status: unavailable"))
        .stdout(predicate::str::contains("invalid /proc/<pid>/io contents"))
        .stdout(predicate::str::contains("io_intensity").not());
}

#[test]
fn json_output_has_versioned_stable_sections() {
    let proc = fake_proc();
    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .arg("--json")
        .arg("123")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["pid"], "123");
    assert_eq!(value["process"]["comm"], "my proc");
    assert_eq!(value["memory"]["pressure"]["rss_kb"], 1024);
    assert_eq!(value["network"]["summary"]["sockets_total"], 1);
    assert_eq!(value["io"]["available"], true);
    assert_eq!(value["threads"]["count"], 1);
    assert_eq!(value["threads"]["items"][0]["tid"], 123);
    assert_eq!(value["fd_inventory"]["available"], true);
    assert!(value["process_extra"]["schedstat"].is_object());
    assert!(value.get("memory_pressure").is_none());
    assert!(value.get("network_brief").is_none());
}

#[test]
fn json_section_filter_is_machine_readable() {
    let proc = fake_proc();
    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .args(["--json", "--section", "memory,threads", "123"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert!(value.get("memory").is_some());
    assert!(value.get("threads").is_some());
    assert!(value.get("process").is_none());
    assert!(value.get("network").is_none());
    assert!(value.get("io").is_none());
}

#[test]
fn compact_and_section_outputs_skip_unselected_sections() {
    let proc = fake_proc();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .args(["--compact", "--section", "memory", "123"])
        .assert()
        .success()
        .stdout(predicate::str::contains("memory.rss_kb: 1024"))
        .stdout(predicate::str::contains("PROCESS INFORMATION").not())
        .stdout(predicate::str::contains("THREAD INFORMATION").not())
        .stdout(predicate::str::contains("latest release:").not());

    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .args(["--section", "process", "123"])
        .assert()
        .success()
        .stdout(predicate::str::contains("PROCESS INFORMATION"))
        .stdout(predicate::str::contains("THREAD INFORMATION").not());
}

#[test]
fn invalid_section_fails_with_hint() {
    let proc = fake_proc();
    Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .args(["--section", "bogus", "123"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid section: bogus"))
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn persisted_ascii_mode_is_applied_and_cli_can_override_it() {
    let proc = fake_proc();
    write(&proc.path().join("123/cmdline"), "café ✓ --bar\0");
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("procprism.conf");
    fs::write(&config, "theme=light\nascii=true\n").unwrap();

    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .args(["--config", config.to_str().unwrap(), "123"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_ascii(), "{}", String::from_utf8_lossy(&output.stdout));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("caf? + --bar"), "{stdout}");

    fs::write(&config, "theme=dark\nascii=false\n").unwrap();
    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .env("PROCPRISM_ASCII", "on")
        .args(["--config", config.to_str().unwrap(), "123"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_ascii(), "{}", String::from_utf8_lossy(&output.stdout));

    let output = Command::cargo_bin("procprism")
        .unwrap()
        .env("PROCPRISM_PROC_DIR", proc.path())
        .env("PROCPRISM_ASCII", "on")
        .args(["--config", config.to_str().unwrap(), "--no-ascii", "123"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("café ✓ --bar"), "{stdout}");
}

#[test]
fn save_config_persists_theme_and_ascii() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("procprism.conf");
    Command::cargo_bin("procprism")
        .unwrap()
        .args(["--config", path.to_str().unwrap(), "--save-config", "--theme", "light", "--ascii"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
    let contents = fs::read_to_string(path).unwrap();
    assert!(contents.contains("theme=light"), "{contents}");
    assert!(contents.contains("ascii=true"), "{contents}");
}

#[cfg(target_os = "linux")]
#[test]
fn executable_layout_uses_real_kernel_maps_paths() {
    let names = [
        "line\nbreak",
        "back\\slash",
        r"literal\012name",
        "tab\tname",
        "space name",
        "carriage\rreturn",
        "ends\r",
    ];
    for name in names {
        let dir = TempDir::new().unwrap();
        let executable = dir.path().join(name);
        fs::copy("/bin/sleep", &executable).unwrap();
        let mut command = std::process::Command::new(&executable);
        command.arg("10").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = spawn_retry(&mut command).unwrap();
        let pid = child.id();
        let proc_exe = Path::new("/proc").join(pid.to_string()).join("exe");
        let mut running = false;
        for _ in 0..200 {
            if fs::read_link(&proc_exe).is_ok_and(|path| path == executable) {
                running = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let output = if running {
            Some(Command::cargo_bin("procprism").unwrap().arg(pid.to_string()).output().unwrap())
        } else {
            None
        };
        let _ = child.kill();
        let _ = child.wait();
        let output = output.unwrap_or_else(|| panic!("child did not exec for {name:?}"));
        assert!(output.status.success(), "procprism failed for {name:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            !stdout.contains("Code Section:     unavailable"),
            "missing ELF layout for {name:?}:\n{stdout}"
        );
    }
}
