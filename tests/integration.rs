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
    write(
        &root.join("123/net/tcp"),
        "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
    );
    fs::create_dir_all(root.join("123/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[4242]", root.join("123/fd/3")).unwrap();
    dir
}

#[test]
fn one_shot_prints_all_sections() {
    let proc = fake_proc();
    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("Memory Pressure Statistics"))
        .stdout(predicate::str::contains("Memory Layout:"))
        .stdout(predicate::str::contains("Code Section:     unavailable"))
        .stdout(predicate::str::contains("CPU Usage (lifetime avg):"))
        .stdout(predicate::str::contains("[network]"))
        .stdout(predicate::str::contains("sockets_total: 1 (tcp: 1, udp: 0, unix: 0)"))
        .stdout(predicate::str::contains("rx_bytes: 0 (TCP lifetime)"))
        .stdout(predicate::str::contains("tcp_queue_bytes: rx=0 tx=0 (queued)"))
        .stdout(predicate::str::contains("tcp_counters_complete: false"))
        .stdout(predicate::str::contains("net_devices: lo=1"))
        .stdout(predicate::str::contains("Open Sockets:"))
        .stdout(predicate::str::contains("127.0.0.1:8080"))
        .stdout(predicate::str::contains("[io]"))
        .stdout(predicate::str::contains("avg_read_bytes_per_syscall: 100 B"))
        .stdout(predicate::str::contains("io_intensity: 12 KB"))
        .stdout(predicate::str::contains("Total threads: 1"));
}

#[test]
fn missing_process_fails_with_hint() {
    let proc = fake_proc();
    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
        .arg("999")
        .assert()
        .failure()
        .stderr(predicate::str::contains("error: no such process: 999"))
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn missing_io_reports_unavailable() {
    let proc = fake_proc();
    fs::remove_file(proc.path().join("123/io")).unwrap();
    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
        .arg("123")
        .assert()
        .success()
        .stdout(predicate::str::contains("status: unavailable"))
        .stdout(predicate::str::contains("/proc/<pid>/io not found"))
        .stdout(predicate::str::contains("CONFIG_TASK_IO_ACCOUNTING").not());
}

#[test]
fn invalid_pid_is_rejected_before_proc_lookup() {
    let proc = fake_proc();
    for pid in ["../123", "12/34", "+123", "１２３"] {
        Command::cargo_bin("proclens")
            .unwrap()
            .env("PROCLENS_PROC_DIR", proc.path())
            .arg(pid)
            .assert()
            .failure()
            .stderr(predicate::str::contains("invalid PID"));
    }

    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
        .write_stdin("../123\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid PID"));
}

#[test]
fn non_tty_live_capture_failure_is_nonzero() {
    let proc = fake_proc();
    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
        .write_stdin("999\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to capture snapshot"));
}

#[test]
fn version_uses_cargo_version_by_default() {
    Command::cargo_bin("proclens")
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
        Command::cargo_bin("proclens")
            .unwrap()
            .env("PROCLENS_PROC_DIR", proc.path())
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

    Command::cargo_bin("proclens")
        .unwrap()
        .env("PROCLENS_PROC_DIR", proc.path())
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
    Command::cargo_bin("proclens")
        .unwrap()
        .arg("\u{1b}[2J")
        .assert()
        .failure()
        .stderr(predicate::str::contains("\\u{1b}[2J"))
        .stderr(predicate::str::contains("\u{1b}[").not());
}
