#![cfg(target_os = "linux")]

use libc::{c_char, c_int, pid_t};
use std::ffi::{CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[link(name = "util")]
extern "C" {}

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_procprism"))
}

fn contains(output: &[u8], needle: &[u8]) -> bool {
    output.windows(needle.len()).any(|window| window == needle)
}

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn add_fake_process(root: &Path, pid: u32) {
    let pid = pid.to_string();
    write(
        &root.join(format!("{pid}/status")),
        "Name:\tfoo\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nVmPeak:\t  4096 kB\nVmHWM:\t  1024 kB\nVmRSS:\t  1024 kB\nVmSize:\t  2048 kB\nVmSwap:\t    64 kB\nRssAnon:\t   512 kB\nRssFile:\t   256 kB\nRssShmem:\t   128 kB\nThreads:\t1\nvoluntary_ctxt_switches:\t10\nnonvoluntary_ctxt_switches:\t2\nNoNewPrivs:\t1\nSeccomp:\t2\n",
    );
    write(
        &root.join(format!("{pid}/stat")),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(
        &root.join(format!("{pid}/io")),
        "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
    );
    write(
        &root.join(format!("{pid}/maps")),
        "00400000-0040b000 r--p 00000000 00:00 0 /usr/bin/foo\n0040b000-00410000 r-xp 0000b000 00:00 0 /usr/bin/foo\n00410000-00412000 rw-p 00000000 00:00 0 /usr/bin/foo\n01a00000-01a21000 rw-p 00000000 00:00 0 [heap]\n7ffd12345000-7ffd12366000 rw-p 00000000 00:00 0 [stack]\n",
    );
    write(&root.join(format!("{pid}/cmdline")), "/usr/bin/foo --bar\0");
    write(&root.join(format!("{pid}/oom_score_adj")), "0\n");
    write(
        &root.join(format!("{pid}/task/{pid}/stat")),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(&root.join(format!("{pid}/task/{pid}/status")), "Cpus_allowed_list:\t0-3\n");
    write(
        &root.join(format!("{pid}/net/tcp")),
        "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
    );
    write(
        &root.join(format!("{pid}/net/tcp6")),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n",
    );
    write(
        &root.join(format!("{pid}/net/udp")),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n",
    );
    write(
        &root.join(format!("{pid}/net/udp6")),
        "  sl local_address rem_address st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode ref pointer drops\n",
    );
    write(
        &root.join(format!("{pid}/net/unix")),
        "Num       RefCount Protocol Flags    Type St Inode Path\n",
    );
    fs::create_dir_all(root.join(format!("{pid}/fd"))).unwrap();
    std::os::unix::fs::symlink("socket:[4242]", root.join(format!("{pid}/fd/3"))).unwrap();
    write(&root.join(format!("{pid}/fdinfo/3")), "pos:\t0\nflags:\t02\nino:\t4242\n");
    write(
        &root.join(format!("{pid}/limits")),
        "Max open files            1024                 4096                 files\n",
    );
    write(&root.join(format!("{pid}/schedstat")), "1000000 2000000 42\n");
    write(&root.join(format!("{pid}/cgroup")), "0::/user.slice/demo.scope\n");
    write(
        &root.join(format!("{pid}/smaps_rollup")),
        "00400000-00412000 ---p 00000000 00:00 0 [rollup]\nRss: 1024 kB\nPss: 768 kB\nPrivate_Dirty: 512 kB\n",
    );
}

fn fake_proc(pids: &[u32]) -> TempDir {
    let dir = TempDir::new().unwrap();
    write(&dir.path().join("uptime"), "1000.00 0.00\n");
    write(
        &dir.path().join("stat"),
        "cpu  100 0 50 1000 10 0 5 0 0 0\ncpu0 50 0 25 500 5 0 2 0 0 0\ncpu1 50 0 25 500 5 0 3 0 0 0\nctxt 12345\nprocesses 100\nprocs_running 1\nprocs_blocked 0\nbtime 1700000000\n",
    );
    write(
        &dir.path().join("meminfo"),
        "MemTotal:       16000000 kB\nMemAvailable:    8000000 kB\nMemFree:         4000000 kB\nBuffers:         100000 kB\nCached:         2000000 kB\nSwapTotal:       1000000 kB\nSwapFree:         900000 kB\n",
    );
    write(&dir.path().join("loadavg"), "0.50 0.40 0.30 1/100 123\n");
    write(
        &dir.path().join("vmstat"),
        "pgfault 100\npgmajfault 2\npswpin 0\npswpout 0\noom_kill 0\n",
    );
    write(
        &dir.path().join("pressure/cpu"),
        "some avg10=1.00 avg60=2.00 avg300=3.00 total=10\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
    );
    write(
        &dir.path().join("pressure/memory"),
        "some avg10=0.50 avg60=1.00 avg300=2.00 total=10\nfull avg10=0.25 avg60=0.50 avg300=1.00 total=5\n",
    );
    write(
        &dir.path().join("pressure/io"),
        "some avg10=0.25 avg60=0.50 avg300=1.00 total=10\nfull avg10=0.10 avg60=0.20 avg300=0.30 total=5\n",
    );
    for &pid in pids {
        add_fake_process(dir.path(), pid);
    }
    dir
}

fn child_environment(root: &Path) -> (Vec<CString>, Vec<*const c_char>) {
    let mut entries: Vec<CString> = std::env::vars_os()
        .filter(|(key, _)| key != "PROCPRISM_PROC_DIR" && key != "NO_COLOR")
        .map(|(key, value)| {
            let mut entry = key.as_bytes().to_vec();
            entry.push(b'=');
            entry.extend_from_slice(value.as_bytes());
            CString::new(entry).unwrap()
        })
        .collect();
    entries.push(CString::new(format!("PROCPRISM_PROC_DIR={}", root.display())).unwrap());
    entries.push(CString::new("NO_COLOR=1").unwrap());
    entries.push(CString::new("TERM=xterm-256color").unwrap());
    let mut pointers: Vec<*const c_char> = entries.iter().map(|entry| entry.as_ptr()).collect();
    pointers.push(std::ptr::null());
    (entries, pointers)
}

struct PtyChild {
    pid: pid_t,
    master: RawFd,
    slave: File,
    status: Option<c_int>,
}

impl PtyChild {
    fn send(&self, bytes: &[u8]) {
        let mut written = 0;
        while written < bytes.len() {
            let result = unsafe {
                libc::write(self.master, bytes[written..].as_ptr().cast(), bytes.len() - written)
            };
            assert!(result >= 0, "write to PTY failed: {}", std::io::Error::last_os_error());
            written += result as usize;
        }
    }

    fn read_available(&mut self, output: &mut Vec<u8>, timeout: Duration) -> bool {
        let mut pollfd = libc::pollfd { fd: self.master, events: libc::POLLIN, revents: 0 };
        let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as c_int;
        let ready = unsafe { libc::poll(&mut pollfd, 1, timeout_ms) };
        if ready <= 0 {
            return false;
        }
        let mut received = false;
        loop {
            let mut buffer = [0u8; 8192];
            let count =
                unsafe { libc::read(self.master, buffer.as_mut_ptr().cast(), buffer.len()) };
            if count > 0 {
                output.extend_from_slice(&buffer[..count as usize]);
                received = true;
            } else {
                break;
            }
        }
        received
    }

    fn try_wait(&mut self) -> Option<c_int> {
        if self.status.is_some() {
            return self.status;
        }
        let mut status = 0;
        let result = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
        if result == self.pid {
            self.status = Some(status);
        }
        self.status
    }

    fn pump_until(
        &mut self,
        output: &mut Vec<u8>,
        timeout: Duration,
        mut predicate: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if predicate(output) {
                return true;
            }
            if self.try_wait().is_some() {
                let _ = self.read_available(output, Duration::from_millis(0));
                return predicate(output);
            }
            if Instant::now() >= deadline {
                return false;
            }
            let _ = self.read_available(output, Duration::from_millis(50));
        }
    }

    fn wait_with_output(&mut self, output: &mut Vec<u8>, timeout: Duration) -> Option<c_int> {
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.read_available(output, Duration::from_millis(25));
            if let Some(status) = self.try_wait() {
                let _ = self.read_available(output, Duration::from_millis(0));
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    fn slave_termios(&self) -> libc::termios {
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::tcgetattr(self.slave.as_raw_fd(), &mut termios) };
        assert_eq!(result, 0, "tcgetattr failed: {}", std::io::Error::last_os_error());
        termios
    }

    fn set_winsize(&self, rows: u16, cols: u16) {
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        let result = unsafe { libc::ioctl(self.master, libc::TIOCSWINSZ, &size) };
        assert_eq!(result, 0, "TIOCSWINSZ failed: {}", std::io::Error::last_os_error());
    }

    fn slave_is_raw(&self) -> bool {
        self.slave_termios().c_lflag & libc::ICANON == 0
    }

    fn slave_is_cooked(&self) -> bool {
        let termios = self.slave_termios();
        termios.c_lflag & libc::ICANON != 0 && termios.c_lflag & libc::ECHO != 0
    }
}

impl Drop for PtyChild {
    fn drop(&mut self) {
        if self.status.is_none() {
            unsafe {
                libc::kill(self.pid, libc::SIGKILL);
                libc::waitpid(self.pid, std::ptr::null_mut(), 0);
            }
        }
        unsafe {
            libc::close(self.master);
        }
    }
}

fn open_slave(master: RawFd) -> File {
    let mut buffer = vec![0 as c_char; 256];
    let result = unsafe { libc::ptsname_r(master, buffer.as_mut_ptr(), buffer.len()) };
    assert_eq!(result, 0, "ptsname_r failed: {}", std::io::Error::last_os_error());
    let path = unsafe { CStr::from_ptr(buffer.as_ptr()) };
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(Path::new(std::str::from_utf8(path.to_bytes()).unwrap()))
        .unwrap()
}

fn spawn_pty(proc_root: &Path, redirect: Option<(RawFd, RawFd)>) -> PtyChild {
    let binary = CString::new(binary().as_os_str().as_bytes()).unwrap();
    let argv = [binary.as_ptr(), std::ptr::null()];
    let (_environment, environment_ptr) = child_environment(proc_root);
    let mut master = -1;
    let pid = unsafe {
        libc::forkpty(&mut master, std::ptr::null_mut(), std::ptr::null(), std::ptr::null())
    };
    if pid == 0 {
        unsafe {
            let limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &limit);
            if let Some((stdin_fd, stdout_fd)) = redirect {
                libc::dup2(stdin_fd, libc::STDIN_FILENO);
                libc::dup2(stdout_fd, libc::STDOUT_FILENO);
                libc::dup2(stdout_fd, libc::STDERR_FILENO);
                if stdin_fd > libc::STDERR_FILENO {
                    libc::close(stdin_fd);
                }
                if stdout_fd > libc::STDERR_FILENO {
                    libc::close(stdout_fd);
                }
            }
            libc::execve(binary.as_ptr(), argv.as_ptr(), environment_ptr.as_ptr());
            libc::_exit(127);
        }
    }
    assert!(pid > 0, "forkpty failed: {}", std::io::Error::last_os_error());
    let flags = unsafe { libc::fcntl(master, libc::F_GETFL) };
    unsafe {
        libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    let slave = open_slave(master);
    PtyChild { pid, master, slave, status: None }
}

fn spawn_redirected(proc_root: &Path, input: &[u8], output_path: &Path) -> PtyChild {
    let mut pipe_fds = [0; 2];
    assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
    let mut writer = unsafe { File::from_raw_fd(pipe_fds[1]) };
    writer.write_all(input).unwrap();
    drop(writer);
    let output =
        OpenOptions::new().create(true).truncate(true).write(true).open(output_path).unwrap();
    let child = spawn_pty(proc_root, Some((pipe_fds[0], output.as_raw_fd())));
    unsafe {
        libc::close(pipe_fds[0]);
    }
    child
}

fn wait_for_startup_chooser(child: &mut PtyChild, output: &mut Vec<u8>) {
    assert!(child.pump_until(output, Duration::from_secs(5), |output| {
        contains(output, b"PROC PRISM - CHOOSE TARGET") && contains(output, b"3. Quit")
    }));
}

fn open_process_list(child: &mut PtyChild, output: &mut Vec<u8>) {
    wait_for_startup_chooser(child, output);
    child.send(b"\r");
    assert!(child.pump_until(output, Duration::from_secs(5), |output| contains(
        output,
        b"PROC PRISM - SELECT PROCESS"
    )));
}

#[test]
fn redirected_live_with_controlling_tty_exits_after_one_snapshot() {
    let proc = fake_proc(&[123]);
    let output_path = proc.path().join("redirected.out");
    let mut child = spawn_redirected(proc.path(), b"123\n", &output_path);
    let mut pty_output = Vec::new();
    let status = child
        .wait_with_output(&mut pty_output, Duration::from_secs(5))
        .expect("redirected live mode hung");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(
        libc::WEXITSTATUS(status),
        0,
        "stderr/output: {}",
        String::from_utf8_lossy(&pty_output)
    );
    let output = fs::read_to_string(output_path).unwrap();
    assert!(!output.contains("PROC PRISM - LIVE VIEW"));
    assert!(output.contains("PROCESS INFORMATION"));
    assert!(!output.contains("\u{1b}[H\u{1b}[2J"));
}

#[test]
fn interactive_frames_are_synchronized_and_fit_terminal_height() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    child.set_winsize(12, 80);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"PgUp/PgDn scroll"
    )));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0, "stderr/output: {}", String::from_utf8_lossy(&output));

    let start_marker = b"\x1b[?2026h";
    let end_marker = b"\x1b[?2026l";
    let start = output
        .windows(start_marker.len())
        .rposition(|window| window == start_marker)
        .expect("missing synchronized-update start");
    let end = output[start..]
        .windows(end_marker.len())
        .position(|window| window == end_marker)
        .expect("missing synchronized-update end");
    let frame = &output[start..start + end];
    let line_count = frame.iter().filter(|&&byte| byte == b'\n').count() + 1;
    assert!(line_count <= 12, "frame has {line_count} lines: {frame:?}");
    assert!(!output.windows(4).any(|window| window == b"\x1b[2J"));
}

#[test]
fn overview_first_frame_has_scaled_lanes_and_gaps() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    child.set_winsize(24, 100);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"scale 0..100.00%")
            && contains(output, b"shared 0..")
            && contains(output, "·".as_bytes())
    }));
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains("(scale 0.."));
    assert!(text.contains("N/A (no TCP lifetime counters)"));
    assert!(!text.contains("CPU Usage:       N/A"));
    child.send(b"\x1b[6~");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"CPU Usage (lifetime avg):")
    }));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn xray_screens_show_extended_data_and_baseline_comparison() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    child.set_winsize(100, 132);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Time: live follow"
    )));

    child.send(b"x");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"PROC PRISM - X-RAY") && contains(output, b"Health overview")
    }));
    child.send(b"7");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"CPU cores") && contains(output, b"Pressure stall information")
    }));
    child.send(b"8");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"File descriptors") && contains(output, b"socket:[4242]")
    }));
    child.send(b"9");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"Event timeline")
    }));

    child.send(b"p");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"Pinned comparison")
    }));
    child.send(b"x");
    let classic_start = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[classic_start..], b"PROC PRISM - LIVE VIEW")
            && contains(&output[classic_start..], b"Current section: Overview")
            && contains(&output[classic_start..], b"Advanced:")
            && contains(&output[classic_start..], b"[x] X-Ray")
    }));

    let xray_restart = output.len();
    child.send(b"x");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[xray_restart..], b"PROC PRISM - X-RAY")
            && contains(&output[xray_restart..], b"Event timeline")
    }));
    let classic_again = output.len();
    child.send(b"x");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[classic_again..], b"PROC PRISM - LIVE VIEW")
            && contains(&output[classic_again..], b"Current section: Overview")
    }));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn xray_command_palette_and_help_navigation() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Time: live follow"
    )));
    child.send(b"x");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"Health overview")
    }));
    child.send(b"7");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"CPU cores")
    }));

    child.send(b":");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, "Enter run · Esc cancel".as_bytes())
    }));
    child.send(b"files\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"File descriptors") && contains(output, b"RLIMIT_NOFILE")
    }));

    child.send(b"?");
    let help_start = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[help_start..], b"Keyboard")
            && contains(&output[help_start..], b"Command palette")
    }));
    child.send(b"\x1b");
    let files_start = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[files_start..], b"File descriptors")
    }));

    child.send(b"?");
    let help_again = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[help_again..], b"Keyboard")
    }));
    child.send(b"q");
    let files_after_help = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[files_after_help..], b"File descriptors")
    }));
    let files_after_help = output.len();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[files_after_help..], b"File descriptors")
            && !contains(&output[files_after_help..], b"Keyboard")
    }));

    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn termination_signals_restore_terminal() {
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        let proc = fake_proc(&[123]);
        let mut child = spawn_pty(proc.path(), None);
        let mut output = Vec::new();
        open_process_list(&mut child, &mut output);
        child.send(b"\r");
        assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
            output,
            b"Time: live follow"
        )));
        assert!(child.slave_is_raw());
        assert_eq!(unsafe { libc::kill(child.pid, signal) }, 0);
        let status = child
            .wait_with_output(&mut output, Duration::from_secs(5))
            .unwrap_or_else(|| panic!("signal {signal} did not terminate child"));
        assert!(libc::WIFSIGNALED(status), "signal {signal} exited normally: {status}");
        assert_eq!(libc::WTERMSIG(status), signal);
        assert!(child.slave_is_cooked(), "signal {signal} left terminal in raw mode");
    }
}

#[test]
fn picker_consumes_typeahead_without_replaying_commands() {
    let proc = fake_proc(&[123, 456]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b"PID: 123")));
    let picker_start = output.len();
    child.send(b"0456\n3");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[picker_start..],
        b"PROC PRISM - LIVE VIEW"
    )));
    assert!(!contains(&output[picker_start..], b"Current section: Threads"));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn cancelled_picker_preserves_history() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Snapshot index: 2/2"
    )));

    let picker_start = output.len();
    child.send(b"0");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[picker_start..],
        b"PROC PRISM - SELECT PROCESS"
    )));
    let after_picker = output.len();
    child.send(b"q");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        let tail = &output[after_picker..];
        (contains(tail, b"Snapshot index: 2/2") || contains(tail, b"Snapshot index: 3/3"))
            && contains(tail, b"PID: 123")
    }));
    assert!(!contains(&output[after_picker..], b"Snapshot index: 1/1"));
    assert!(contains(&output[after_picker..], b"PID: 123"));

    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn picker_switches_process_and_resets_history() {
    let proc = fake_proc(&[123, 456]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Snapshot index: 2/2"
    )));

    let switch_start = output.len();
    child.send(b"0");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[switch_start..],
        b"PROC PRISM - SELECT PROCESS"
    )));
    child.send(b"j\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        let tail = &output[switch_start..];
        contains(tail, b"PID: 456") && contains(tail, b"Snapshot index: 1/1")
    }));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn picker_manual_pid_entry_switches_process() {
    let proc = fake_proc(&[123, 456]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b"PID: 123")));

    let switch_start = output.len();
    child.send(b"0");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[switch_start..],
        b"PROC PRISM - SELECT PROCESS"
    )));
    child.send(b"m");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[switch_start..],
        b"Enter process ID"
    )));
    child.send(b"456\n");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[switch_start..],
        b"PID: 456"
    )));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn picker_automatically_refreshes_process_list() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);

    let refresh_start = output.len();
    let incoming = TempDir::new().unwrap();
    add_fake_process(incoming.path(), 456);
    fs::rename(incoming.path().join("456"), proc.path().join("456")).unwrap();
    assert!(
        child.pump_until(&mut output, Duration::from_secs(8), |output| contains(
            &output[refresh_start..],
            b"456"
        )),
        "process list did not auto-refresh: {}",
        String::from_utf8_lossy(&output[refresh_start..])
    );
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn picker_navigates_filters_and_opens_selected_process() {
    let proc = fake_proc(&[123, 456]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    assert!(
        child.pump_until(&mut output, Duration::from_secs(5), |output| {
            contains(output, b"UID") && contains(output, b"1000")
        }),
        "picker did not render UID information: {}",
        String::from_utf8_lossy(&output)
    );
    child.send(b"j");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b">    456")));

    let filter_start = output.len();
    child.send(b"/456\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[filter_start..],
        b"Filter: [456]"
    )));
    child.send(b"\r");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b"PID: 456")));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn startup_chooser_scrolls_selected_option_into_view_at_80x6() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    child.set_winsize(6, 80);
    let mut output = Vec::new();
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"PROC PRISM - CHOOSE TARGET")
            && contains(output, b"> 1. Live process list")
    }));

    let second_start = output.len();
    child.send(b"j");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[second_start..], b"> 2. Enter a PID")
    }));

    let third_start = output.len();
    child.send(b"j");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(&output[third_start..], b"> 3. Quit")
    }));

    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("chooser did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn startup_chooser_navigates_and_opens_process_list() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    wait_for_startup_chooser(&mut child, &mut output);
    assert!(contains(&output, b"Live process list"));
    assert!(contains(&output, b"Enter a PID"));
    assert!(contains(&output, b"releases:"));
    assert!(contains(&output, b"version:"));
    assert!(contains(&output, b"like ProcPrism?"));

    child.send(b"j");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"> 2. Enter a PID"
    )));
    child.send(b"k\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"PROC PRISM - SELECT PROCESS"
    )));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn startup_chooser_enters_pid_directly() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    wait_for_startup_chooser(&mut child, &mut output);
    child.send(b"2");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Enter process ID"
    )));
    child.send(b"123\n");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b"PID: 123")));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn startup_manual_pid_rejects_invalid_input_without_closing_prompt() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    wait_for_startup_chooser(&mut child, &mut output);
    child.send(b"2");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"Enter process ID"
    )));
    child.send(b"not-a-pid\n");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| {
        contains(output, b"error:") && contains(output, b"numeric PID")
    }));
    child.send(b"\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f123\n");
    assert!(child
        .pump_until(&mut output, Duration::from_secs(5), |output| contains(output, b"PID: 123")));
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("child did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn startup_chooser_cancel_restores_terminal() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    wait_for_startup_chooser(&mut child, &mut output);
    assert!(child.slave_is_raw());
    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("chooser did not cancel");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
    assert!(child.slave_is_cooked(), "chooser left terminal in raw mode");
}

#[test]
fn picker_cancel_restores_terminal() {
    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    assert!(child.slave_is_raw());
    child.send(b"q");
    let status =
        child.wait_with_output(&mut output, Duration::from_secs(5)).expect("picker did not cancel");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
    assert!(child.slave_is_cooked(), "picker left terminal in raw mode");
}

#[test]
fn picker_resize_keeps_synchronized_frame_bounded() {
    let proc = fake_proc(&[123, 456]);
    let mut child = spawn_pty(proc.path(), None);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);

    let resize_start = output.len();
    child.set_winsize(6, 24);
    child.send(b"r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        &output[resize_start..],
        b"PROC PRISM"
    )));
    child.send(b"q");
    let mut status = child.wait_with_output(&mut output, Duration::from_secs(5));
    if status.is_none() {
        child.send(b"q");
        status = child.wait_with_output(&mut output, Duration::from_secs(5));
    }
    let status = status.expect("picker did not exit after resize");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
    assert!(child.slave_is_cooked(), "resized picker left terminal in raw mode");

    let start_marker = b"\x1b[?2026h";
    let end_marker = b"\x1b[?2026l";
    let start = output[resize_start..]
        .windows(start_marker.len())
        .rposition(|window| window == start_marker)
        .map(|position| position + resize_start)
        .expect("missing resized synchronized-update start");
    let end = output[start..]
        .windows(end_marker.len())
        .position(|window| window == end_marker)
        .expect("missing resized synchronized-update end");
    let frame = &output[start..start + end];
    let line_count = frame.iter().filter(|&&byte| byte == b'\n').count() + 1;
    assert!(line_count <= 6, "resized frame has {line_count} lines: {frame:?}");
}

fn child_rss_kib(pid: pid_t) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
}

#[test]
#[ignore = "soak test; run through make soak"]
fn live_soak_tracks_memory_growth_and_input_latency() {
    let seconds = std::env::var("PROCPRISM_SOAK_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(20);
    let max_growth_kib = std::env::var("PROCPRISM_SOAK_MAX_RSS_GROWTH_KIB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(32 * 1024);
    let max_latency_ms = std::env::var("PROCPRISM_SOAK_MAX_LATENCY_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(750);

    let proc = fake_proc(&[123]);
    let mut child = spawn_pty(proc.path(), None);
    child.set_winsize(32, 120);
    let mut output = Vec::new();
    open_process_list(&mut child, &mut output);
    child.send(b"\r");
    assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
        output,
        b"PROC PRISM - LIVE VIEW"
    )));

    let warmup = Instant::now();
    while warmup.elapsed() < Duration::from_secs(2) {
        let _ = child.read_available(&mut output, Duration::from_millis(100));
    }
    let baseline = child_rss_kib(child.pid).unwrap_or(0);
    let mut max_latency = Duration::ZERO;
    let mut xray = false;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        output.clear();
        let input_started = Instant::now();
        if xray {
            child.send(b"1");
            assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
                output,
                b"PROC PRISM - LIVE VIEW"
            )));
        } else {
            child.send(b"x");
            assert!(child.pump_until(&mut output, Duration::from_secs(5), |output| contains(
                output,
                b"PROC PRISM - X-RAY"
            )));
        }
        max_latency = max_latency.max(input_started.elapsed());
        xray = !xray;
        let _ = child.read_available(&mut output, Duration::from_millis(200));
    }
    let final_rss = child_rss_kib(child.pid).unwrap_or(baseline);

    child.send(b"q");
    let status = child
        .wait_with_output(&mut output, Duration::from_secs(5))
        .expect("live process did not exit after q");
    assert!(libc::WIFEXITED(status), "child did not exit normally: {status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
    assert!(child.slave_is_cooked(), "live mode left terminal in raw mode");

    let growth = final_rss.saturating_sub(baseline);
    println!(
        "{{\"duration_s\":{seconds},\"baseline_rss_kib\":{baseline},\"final_rss_kib\":{final_rss},\"growth_kib\":{growth},\"max_input_latency_ms\":{}}}",
        max_latency.as_millis()
    );
    assert!(growth <= max_growth_kib, "RSS grew by {growth} KiB");
    assert!(
        max_latency <= Duration::from_millis(max_latency_ms),
        "input latency reached {:?}",
        max_latency
    );
}
