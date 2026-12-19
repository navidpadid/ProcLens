# Known Issues and Accuracy Gaps

Last reviewed: 2026-12-19

This file tracks technical issues found during the post-migration implementation
review and the subsequent independent technical audit. Fixed items have numeric
regression coverage; open items must not be assumed accurate just because
structural tests pass.

Status values: `Open`, `In progress`, `Fixed`, `Accepted limitation`.

| ID | Severity | Area | Summary | Status |
|----|----------|------|---------|--------|
| PL-001 | High | CPU | Process/thread CPU is a lifetime average, not current usage | Fixed |
| PL-002 | High | Network | IPv6 addresses are decoded with the wrong byte order | Fixed |
| PL-003 | High | Network | Totals mix lifetime traffic with queue occupancy and double-count shared sockets | Fixed |
| PL-004 | High | Live overview | Rates are per-sample deltas, not per-second rates | Fixed |
| PL-005 | High | Memory | Code/data/ELF-base/BSS identification can select wrong mappings or ranges | Fixed |
| PL-006 | Medium | Network | `net_devices` is inferred rather than observed and can use the wrong namespace | Fixed |
| PL-007 | Medium | Live mode | Initial capture failures are invisible; non-TTY failures exit successfully | Fixed |
| PL-008 | Low | Live rendering | Memory view prints the process preamble twice | Fixed |
| PL-009 | Low | Live rendering | Snapshot start and end timestamps are identical | Fixed |
| PL-010 | Low | Network | Unix socket type/state are hardcoded | Fixed |
| PL-011 | Medium | Parsing | cmdline, maps paths, and PID input have correctness/robustness bugs | Fixed |
| PL-012 | Low | I/O | Every `/proc/<pid>/io` read failure is blamed on `CONFIG_TASK_XACCT` | Fixed |
| PL-013 | Medium | Netlink | A fixed 50 ms deadline can silently return partial TCP statistics | Fixed |
| PL-014 | High | Live mode | Redirected live mode can hang when a controlling terminal is available | Fixed |
| PL-015 | High | Live sampling | PID/TID reuse contaminates CPU, thread, I/O, and network samples | Fixed |
| PL-016 | Medium | Network | UDP/UDP6 drop counters are read but discarded | Fixed |
| PL-017 | Medium | Network | UDP-only workloads report valid zero rates and mixed rates are presented as generic | Fixed |
| PL-018 | Medium | Network | One non-UTF-8 Unix socket path discards the entire Unix socket table | Fixed |
| PL-019 | Medium | Memory | ELF layout uses only the first executable and first writable `PT_LOAD` | Fixed |
| PL-020 | Medium | Network | Queue values combine byte counts, connection counts, and kernel memory accounting | Fixed |
| PL-021 | Medium | Netlink | An IPv6 dump failure discards successful IPv4 TCP statistics | Fixed |
| PL-022 | Medium | Live rendering | Invalid samples are plotted as valid zero values | Fixed |
| PL-023 | Medium | Live terminal | Signal termination bypasses the terminal restore guard | Fixed |
| PL-024 | Low | Threads | Thread fallback fabricates count and thread metadata | Fixed |
| PL-025 | Low | Live mode | A cancelled or invalid PID change clears history | Fixed |
| PL-026 | Low | Live input | Type-ahead can bypass the PID prompt and replay as view commands | Fixed |
| PL-027 | Low | Live sampling | The first sample after history pause averages the whole paused interval | Fixed |
| PL-028 | Low | Network | Unix listening sockets are reported as `UNCONNECTED` | Fixed |
| PL-029 | Low | Network | IPv4-mapped IPv6 loopback addresses are classified as `unknown` | Fixed |
| PL-030 | Low | Network | More than eight inferred network devices are silently omitted | Fixed |
| PL-031 | Low | Memory | Kernel-escaped maps paths do not match executable paths containing newline | Fixed |
| PL-032 | Low | Parsing | Truncated `stat` records are accepted as valid zero-valued samples | Fixed |
| PL-033 | Low | CPU | An uptime read failure becomes zero and can produce impossible CPU percentages | Fixed |
| PL-034 | Low | I/O | A partially parsed `/proc/<pid>/io` file is treated as complete | Fixed |
| PL-035 | Low | Arithmetic | Unchecked additions can wrap or panic in debug builds | Fixed |
| PL-036 | Medium | Network | FD/table read errors silently become an empty socket inventory | Fixed |
| PL-037 | Medium | Network | Connected-socket interface inference uses the local instead of destination address | Fixed |
| PL-038 | Medium/Low | Netlink | Completeness ignores required families and `NLM_F_DUMP_INTR` | Fixed |
| PL-039 | Low | Network | `sockets_total` counts FDs while protocol counts use unique inodes | Fixed |
| PL-040 | Low | Threads | `PRIORITY` shows kernel priority but is documented as nice | Fixed |
| PL-041 | Low/Performance | ELF | Live mode rereads and reparses the executable every second | Fixed |
| PL-042 | Low | Threads | Hotspot sorting ranks invalid CPU samples using fallback values | Fixed |
| PL-043 | Low | CPU | `clk_tck()` casts failed `sysconf` to a huge `u64` | Fixed |
| PL-044 | Low | Visualization | Sparklines use per-window min/max normalization without a visible scale | Fixed |
| PL-045 | Low | Visualization | Memory bars imply an address map and exaggerate tiny regions | Fixed |
| PL-046 | Low | Visualization | Network view lacks per-socket rates and explicit `N/A` reasons | Fixed |
| PL-047 | Low | Visualization | Thread CPU bars/hotspots need a common scale and clear invalid placement | Fixed |
| PL-048 | Medium | Live sampling | Time in the `0` picker contaminates the first post-picker rates | Fixed |
| PL-049 | Medium | Process identity | PID reuse during capture can mix files from two process generations | Fixed |
| PL-050 | Medium | Memory layout | Only the last split `[heap]` or `[stack]` VMA is retained | Fixed |
| PL-051 | Medium | Network inventory | FD/table reads are non-atomic; unknown sockets get fake endpoints and are omitted from protocol counts | Fixed |
| PL-052 | Medium | Network completeness | A missing IPv6 table suppresses valid IPv4-only TCP/UDP metrics | Fixed |
| PL-053 | Low | Process picker | A transient initial scan failure loses the requested preselection | Fixed |
| PL-054 | Low | CLI errors | `Path::exists()` reports inaccessible status files as nonexistent processes | Fixed |
| PL-055 | Low | Terminal UI | Width clipping counts characters instead of terminal display cells | Fixed |
| PL-056 | Low | Documentation | UDP socket-memory accounting is described as queue occupancy | Fixed |
| PL-057 | Low | Documentation | TCP totals are not scoped to currently open, inode-deduplicated sockets | Fixed |
| PL-058 | Low | Documentation | ELF section-preferred/`PT_LOAD`-fallback behavior and BSS source are unclear | Fixed |
| PL-059 | Low | Documentation | `N=Nice` is incorrectly listed as a Linux `stat` state | Fixed |
| PL-060 | Low | Documentation | Invalid-sample sorting is described for the full thread list | Fixed |

## PL-001 — CPU metrics are lifetime averages

**Files:** `src/collector.rs:152-160`, `src/collector.rs:271-287`

Process and thread `utime + stime` are divided by the entire time since the
process/thread started. The result is average CPU consumption over the process
lifetime, not current utilization. Live CPU trends therefore barely respond to
current load. The same calculation is repeated for every thread, including a
fresh `/proc/uptime` read and `sysconf` call per thread.

**Expected:** live CPU is based on consecutive CPU-time deltas divided by
monotonic wall-clock elapsed time. One-shot output either takes two samples or
explicitly labels the value as a lifetime average.

**Implemented:** live CPU now uses process/thread tick deltas over a monotonic
elapsed interval. Fresh sampling sessions show a labelled lifetime average until
the first live rate is available; incompatible identity changes keep an invalid
first sample. One-shot CPU is explicitly labelled as a lifetime average.

## PL-002 — IPv6 address decoding is wrong

**File:** `src/net.rs:41-47`

`/proc/net/tcp6` and `udp6` store addresses as four little-endian 32-bit words.
The current parser swaps individual 16-bit chunks, producing incorrect groups.
For example, the kernel representation of `::1` becomes
`0:0:0:0:0:0:1:0`. This also prevents the `[::1]` loopback check from working.

**Expected:** decode each 32-bit word into bytes, construct an `Ipv6Addr`, and
use typed address information for formatting and loopback detection.

**Implemented:** IPv6 addresses are decoded as four little-endian 32-bit words
and formatted through `Ipv6Addr`; loopback classification is typed.

## PL-003 — Network totals combine incompatible meanings

**Files:** `src/net.rs:204-249`, `src/render.rs:205`, `src/collector.rs`

`rx_bytes`/`tx_bytes` sum lifetime TCP counters for currently open sockets with
UDP queue occupancy and TCP queue occupancy when netlink data is missing. These
values are not process-lifetime network traffic:

- closed sockets disappear from the total;
- duplicated FDs referring to one socket can be counted repeatedly;
- a newly opened socket contributes its entire historical counter to the next
  sample;
- TCP fallback queue bytes are not marked `(queued)` in the renderer.

**Expected:** separate lifetime traffic from queue occupancy, deduplicate
statistics by socket inode, and expose the source/availability of each metric.
Do not present the sum as total process network traffic.

**Implemented:** lifetime TCP counters, TCP queues, and UDP queues are separate
fields. Socket statistics are deduplicated by inode; top talkers use lifetime
TCP counters only, and renderers expose the source of each value. Rate validity
is cleared when TCP inode membership changes between samples so short-lived
sockets cannot silently underreport traffic.

## PL-004 — Overview rates are not per-second rates

**File:** `src/live.rs:459-490`

The overview subtracts consecutive cumulative counters but does not divide by
elapsed time. Capture/render work and interactive events make the actual sample
interval differ from one second. Socket churn can also make cumulative network
counters increase or decrease for reasons unrelated to current throughput.

**Expected:** rate calculation uses `delta / elapsed_seconds`, returns an
unknown value for the first sample or counter resets, and is driven by a
monotonic timer rather than key/event frequency.

**Implemented:** network and I/O rates use counter deltas divided by monotonic
elapsed time. Live capture is timer-driven, and the first sample is `N/A`.

## PL-005 — Memory layout can describe unrelated regions

**Files:** `src/collector.rs:186-224`, `src/elf.rs`, `src/procfs.rs:175-188`

Code and data use the first executable/writable file mappings, which may belong
to libraries. `elf_base` is the first `r-xp` mapping start rather than the ELF
load bias. The BSS fallback treats the gap from the first file-backed data
mapping to `[heap]` as BSS, potentially including unrelated mappings or large
unmapped gaps.

`read_maps` also stores only the first whitespace-delimited pathname token.
Paths containing spaces therefore fail exact executable matching in the ELF
parser.

**Expected:** parse the complete maps path, identify mappings belonging to
`/proc/<pid>/exe`, derive code/data/load bias from ELF program headers, and
report exact BSS only when it can be calculated. Never label the data-to-heap
gap as exact BSS.

**Implemented:** maps retains complete pathnames; ELF `PT_LOAD` headers supply
code/data/load bias and `.bss` supplies exact BSS bounds when available. The
data-to-heap BSS fallback has been removed, and unavailable regions are marked
`unavailable`.

## PL-006 — `net_devices` is inferred

**Files:** `src/net.rs:137-148`, `src/net.rs:251-256`

The device is guessed from the local address and the caller's default route. It
does not use the socket's actual interface and reads `/proc/net/route` instead
of the target's `/proc/<pid>/net/route`. Non-default routes, policy routing,
multiple default routes, and different network namespaces can produce incorrect
results. IPv6 loopback is also misclassified.

**Expected:** use the netlink `idiag_if` interface index when available, map it
with `if_indextoname`, use typed loopback checks, and display `unknown` when the
interface cannot be established.

**Implemented:** netlink uses the socket `idiag_if` index when available and
rejects cross-network-namespace netlink data. Interface names come from
`if_indextoname`; fallback lookup uses the target namespace route tables with
longest-prefix matching, otherwise `unknown`.

## PL-007 — Live failure handling is incomplete

**File:** `src/live.rs:532-568`

If the initial interactive capture fails, the ring is empty, so the error is
printed only inside the branch that renders an existing snapshot. The user sees
a blank screen. In non-TTY mode, a capture failure is printed but `run_live`
returns `Ok(())`, producing exit status 0.

**Expected:** always render capture errors, and return an error from non-TTY
live mode so the process exits nonzero.

**Implemented:** capture errors now render even when the live ring buffer is
empty, and non-TTY live failures return an error so the process exits nonzero.

## PL-008 — Memory view duplicates process information

**Files:** `src/live.rs:173`, `src/live.rs:181`, `src/render.rs:274-276`

`print_live_snapshot` prints the process preamble for every view, and
`print_memory_view` prints it again. PID, name, and CPU appear twice in the
Memory view.

**Expected:** each view prints the preamble exactly once.

**Implemented:** the live memory view no longer prints the process preamble a
second time; the shared live header owns that information.

## PL-009 — Snapshot end is not an end timestamp

**Files:** `src/live.rs:115`, `src/live.rs:145-148`, `src/collector.rs`

Only one timestamp is captured, at the start of collection. The footer prints
that same value as both `Snapshot start` and `Snapshot end`.

**Expected:** record a completion timestamp after all collectors finish and use
it for `Snapshot end`, or remove the misleading label.

**Implemented:** snapshots record a completion timestamp after all collectors
finish; the live footer uses it instead of repeating the start timestamp.

## PL-010 — Unix socket metadata is hardcoded

**File:** `src/net.rs:109-127`

Every Unix socket is reported as `STREAM` with state `UNKNOWN`, although
`/proc/net/unix` provides type and state fields. Paths are also truncated at the
first whitespace.

**Expected:** parse type, state, and the complete path, including datagram and
seqpacket sockets.

**Implemented:** Unix socket type, state, and full path are parsed from
`/proc/<pid>/net/unix`.

## PL-011 — Input and parser robustness

**Files:** `src/procfs.rs:147-160`, `src/procfs.rs:175-188`, `src/main.rs:19-25`

- `cmdline` is decoded by casting each byte to `char`, corrupting valid UTF-8.
- `maps` truncates pathnames at whitespace.
- PID input is truncated by byte index, which can panic on multibyte UTF-8.
  Nonnumeric values and path-like values are not rejected before joining them
  to the proc path.

**Expected:** decode cmdline with `String::from_utf8_lossy`, preserve full maps
paths, and validate PIDs as numeric `u32` values before any filesystem access.

**Implemented:** maps pathnames are preserved, proc text is read as bytes with
lossy UTF-8 decoding (including arbitrary process/thread names), malformed
`stat` boundaries return errors instead of panicking, and CLI/live PID inputs
are validated as numeric `u32` values before filesystem access. Process- and
kernel-controlled text is escaped for control bytes before terminal rendering.

## PL-012 — I/O unavailable reason is misleading

**Files:** `src/procfs.rs:120-125`, `src/render.rs:221`, `src/live.rs:386`

Any failure to read `/proc/<pid>/io` is reported as
`CONFIG_TASK_XACCT disabled`. Permission errors, process exit, and a genuinely
missing accounting feature all produce the same explanation.

**Expected:** retain the read error category and distinguish unsupported I/O
accounting from permission/not-found/transient failures.

**Implemented:** I/O reads retain an error category (unsupported, invalid data,
permission denied, not found, or another OS error); rendering reports that
reason instead of blaming every failure on kernel configuration. Malformed
known numeric fields return `InvalidData` instead of becoming zero.

## PL-013 — Netlink collection can be silently partial

**File:** `src/netlink.rs:68-110`

A fixed 50 ms nonblocking receive deadline is used per address family. A large
socket table or slow dump can hit the deadline after receiving only part of the
response. The partial map is returned as if successful, causing per-socket
fallbacks and inconsistent totals.

**Expected:** report timeout/error explicitly and either retry with a longer
bounded deadline or mark the entire netlink sample incomplete. Do not silently
mix a partial netlink sample with queue fallback without an indicator.

**Implemented:** netlink returns explicit errors for timeout, early EOF,
malformed/truncated responses, overruns, kernel error replies, and nonzero
`NLMSG_DONE` status codes. The bounded deadline is 250 ms per family; callers
fall back instead of treating a partial map as complete.

## Additional final-hardening coverage

- Live history plots now stop at the selected historical snapshot.
- Non-interactive live mode with no PID supplied exits nonzero.
- Terminal output repair uses the same `/dev/tty` descriptor as crossterm.
- OOM adjustment, ELF page alignment, Linux idle/parked thread states, and
  broken-pipe exits are handled without false values, fixed-page assumptions,
  misleading states, or Rust panics.

## Post-audit remediation plan

This plan covers the independent technical audit performed after `PL-001` through
`PL-013` were fixed. Work is ordered so that live-mode identity and terminal
safety are established before network accuracy, followed by parser/ELF hardening.
Each phase must be committed separately. An issue may move from `Open` to
`Fixed` only when its targeted regression check is automated or, where a PTY or
real kernel behavior is required, has a repeatable integration test with the
manual reproduction retained below.

The normal gate for every implementation phase is:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo +1.75.0 test --all-targets
```

### Phase 4 — Live-mode identity and terminal correctness

**Issues:** `PL-014`, `PL-015`, `PL-022`, `PL-023`, `PL-025`, `PL-026`, `PL-027`

**Implementation order:**

1. Define interactive mode from the actual stdin/stdout terminal state, not from
   whether a controlling `/dev/tty` can be opened (`PL-014`).
2. Give sampled process/thread identity a start-time component and reset all
   dependent sampler state when that identity changes (`PL-015`).
3. Preserve validity separately from numeric history values; rate `N/A` must not
   become a plotted zero (`PL-022`).
4. Route `SIGTERM`, `SIGHUP`, and `SIGQUIT` through terminal cleanup and define
   the resulting exit status (`PL-023`).
5. Make prompt/history state transitions transactional and use one input path
   for both the dashboard and the PID prompt (`PL-025`, `PL-026`).
6. Rebase or reset rate sampling when leaving historical mode (`PL-027`).

**Verification:** add state-machine tests for invalid samples and PID changes;
add PTY tests for redirected execution, signal cleanup, and prompt type-ahead;
add a same-PID/different-start-time sampler test. Run:

```bash
timeout 3 sh -c "printf '1\\n' | ./target/debug/proclens > /tmp/proclens-redirect.out"
# expected after fix: one snapshot, exit 0, no raw-mode escape sequences
cargo test live::tests
cargo test --test integration
```

The PTY signal check must launch a live dashboard, send `SIGTERM`, and confirm
that `ICANON` and `ECHO` are restored on the slave terminal. The PID-reuse check
must feed two different start times with non-decreasing CPU counters for one PID
and verify that the first sample of the new process is `N/A`, not a lifetime
spike. A cancelled PID input must leave the selected PID and all history intact.

**Completed:** 2026-12-15. `tests/pty_live.rs` now covers redirected execution
under a controlling PTY, `SIGTERM`/`SIGHUP`/`SIGQUIT` terminal restoration,
type-ahead with trailing-command rejection, and cancelled-PID history
preservation. Collector tests cover same-PID/different-start-time reset and
thread start-time changes. Full stable and MSRV 1.75 suites, fmt, clippy
`-D warnings`, and 14/14 Docker E2E assertions passed. Benchmark remains within
target at about 0.079 ms per capture; `cargo audit` has only the pre-existing
`paste` unmaintained warning.

### Phase 5 — Network and socket accuracy

**Issues:** `PL-016`, `PL-017`, `PL-018`, `PL-020`, `PL-021`, `PL-028`,
`PL-029`, `PL-030`

**Implementation order:**

1. Parse UDP and UDP6 `sk_drops`; remove the corresponding claim that drops are
   unavailable from `docs/TECHNICAL.md` (`PL-016`).
2. Make network-rate validity and scope explicit. Do not label TCP-only counters
   as generic interface throughput; UDP-only activity must be `N/A` unless a
   real UDP lifetime-counter source is implemented (`PL-017`).
3. Parse Unix socket records as bytes with lossy display paths so one malformed
   path cannot hide all listeners (`PL-018`).
4. Separate TCP queue bytes from listener backlog counts and label UDP kernel
   socket-memory accounting honestly (`PL-020`).
5. Keep successfully collected IPv4 netlink data when IPv6 fails and expose that
   the combined sample is partial (`PL-021`).
6. Use Unix socket flags for listener state, normalize IPv4-mapped IPv6
   loopback, and remove or explicitly report the eight-device display cap
   (`PL-028`, `PL-029`, `PL-030`).

**Verification:** add byte-oriented fixtures for UDP drops, non-UTF-8 Unix paths,
Unix listener flags, and IPv4-mapped addresses; add netlink error-injection
coverage; add a nine-device truncation test. Run:

```bash
cargo test net::tests
cargo test netlink::tests
cargo test --test integration
# UDP socket with a deliberately small receive buffer and a dropping receiver:
# compare ProcLens drops with the sk_drops field from /proc/net/udp{,6} or ss -u -a -m.
# UDP-only traffic must produce N/A rates, or explicitly UDP-scoped rates, not 0 B/s.
# Create a listener with one pending connection: backlog must not increase bytes.
```

The netlink test must make IPv4 succeed and IPv6 fail, then assert that IPv4
records remain usable and coverage/completeness is false. The Unix socket test
must include an invalid UTF-8 path and still find a valid listener in the same
table.

**Completed:** 2026-12-15. UDP/UDP6 drops are parsed as decimal `sk_drops`,
rate scope is explicit, non-UTF-8 Unix tables are parsed as bytes, TCP listener
backlog and UDP kernel socket memory have separate fields, netlink family
results merge with per-family coverage, Unix `SO_ACCEPTCON` listeners report
`LISTEN`, mapped IPv4 addresses use IPv4 classification, and the device cap is
removed. Added 53 unit, 11 integration, and 4 PTY tests. A real UDP drop
reproduction matched ProcLens (`14998`) to the kernel `sk_drops` field; a real
non-UTF-8 Unix socket path remained visible alongside an ordinary listener.
Stable and MSRV 1.75 suites, fmt, clippy `-D warnings`, and 14/14 Docker E2E
assertions passed. The benchmark remains about 0.078 ms per capture; `cargo
audit` has only the pre-existing `paste` unmaintained warning.

### Phase 6 — ELF, procfs, thread, and arithmetic robustness

**Issues:** `PL-019`, `PL-024`, `PL-031`, `PL-032`, `PL-033`, `PL-034`, `PL-035`

**Implementation order:**

1. Select ELF code/data ranges from all relevant load segments or section
   metadata rather than the first executable/writable segment (`PL-019`).
2. Use `stat.num_threads` when task enumeration is unavailable and mark
   unavailable per-thread fields as unknown instead of zero (`PL-024`).
3. Decode/compare kernel-escaped maps pathnames and require complete procfs
   records before declaring a sample valid (`PL-031`, `PL-032`).
4. Propagate uptime and partial-I/O failures into validity state (`PL-033`,
   `PL-034`).
5. Replace audited unchecked additions with checked or saturating arithmetic
   (`PL-035`).

**Verification:** add a multi-`PT_LOAD` ELF fixture and compare its output to
`readelf -lW`/`readelf -SW`; add maps paths containing newline; add task-directory
permission/read failure coverage; add truncated `stat`, missing `/proc/uptime`,
partial `/proc/<pid>/io`, and `u64::MAX` arithmetic tests. Run:

```bash
cargo test elf::tests
cargo test procfs::tests
cargo test collector::tests
cargo test --test integration
readelf -lW target/debug/proclens
readelf -SW target/debug/proclens
```

The ELF regression must compare the actual `.text` and `.data` ranges of a
multi-load-segment test binary, not merely assert that values are nonzero. The
malformed-record tests must fail closed as invalid/partial and must not change
CPU, memory, fault, or I/O totals.

**Completed:** 2026-12-15. ELF ranges now prefer `.text`/`.data` sections and
fall back to all matching load segments; maps identity uses raw paths and the
kernel's newline escaping; thread count comes from `stat.num_threads` with
validity-aware fallback metadata; strict stat/IO completeness and optional
uptime propagate failures; audited additions saturate. The multi-load fixture
matches its `.text`/`.data`/`.bss` layout, and real helper binaries with
newline, tab, backslash, literal `\012`, and trailing-carriage-return executable
paths retained their ELF layout. The suite includes truncated stat, missing
uptime, partial I/O, fallback-thread, and `u64::MAX` regressions. Stable,
release, and MSRV 1.75 tests, fmt, clippy `-D warnings`, and 14/14 Docker E2E
assertions passed; `cargo audit` has only the pre-existing `paste` warning.
Benchmark is about 0.083 ms per capture. Phase 7 subsequently replaced the
generic maps decoder with exact raw/canonical matching and added a real-kernel
path regression; the final suite has 60 unit, 15 integration, and 4 PTY tests.

### Phase 7 — Full verification and release readiness

**Issues:** all issues above; no new scope.

**Implementation:** rerun the complete regression suite, update each issue's
status and evidence, update `STATUS.md`, `docs/TECHNICAL.md`, and testing
counts, and perform a fresh independent review. Do not mark an item fixed based
only on code inspection.

**Verification:**

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo +1.75.0 test --all-targets
cargo audit
cargo bench --bench snapshot
./e2e.sh
docker build -f Dockerfile.e2e -t proclens-e2e:local .
```

Re-run all four audit reproductions: controlling-TTY redirection, PID reuse,
UDP-only/dropping-socket traffic, and multi-`PT_LOAD` layout inspection. Confirm
no open High or Medium items remain before the release branch is considered
ready. Any accepted residual limitation must be documented as such with its
user-visible effect.

**Completed:** 2026-12-15. Stable, release, and MSRV 1.75 test suites, fmt,
clippy `-D warnings`, benchmark, and 14/14 Docker E2E assertions passed;
`cargo audit` reports only the pre-existing `paste` warning. The controlling-
TTY/PID-reuse/signal/UDP/live-gap reproductions passed, as did real multi-load
ELF layout checks. A fresh independent review found and fixed three residual
Low issues: synthetic-thread CPU validity, exact real-kernel maps escaping
(including literal backslashes, `\012`, and trailing carriage returns), and
saturating memory-region totals. The final suite has 60 unit, 15 integration,
and 4 PTY tests; 20 repeated parallel integration runs passed. No open High,
Medium, or unaddressed Low findings remain.

## PL-014 — Redirected live mode can hang with a controlling terminal

**Phase:** 4 · **Status:** Fixed

**Implemented:** Interactivity now requires both stdin and stdout to be TTYs; redirected invocations always take the one-shot path.

**Files:** `src/live.rs:561-577`, `src/live.rs:31-45`

`has_controlling_tty()` probes `/dev/tty` by calling `enable_raw_mode()`. A
successful probe is treated as proof that the user interface is interactive even
when stdin is a pipe and stdout is a file. In a PTY-controlled audit,
`printf '1\n' | proclens > out` kept producing dashboards until the external
timeout killed it.

**Implementation:** determine interactivity from `stdin().is_terminal()` and
`stdout().is_terminal()` before entering raw mode. A piped command must use the
one-shot path; terminal-repair support must not change that decision.

**Verification:** run the command above under a controlling PTY with a timeout.
It must exit 0 after one snapshot, with no raw-mode escape sequences and no
`Raw mode enabled` diagnostic. Preserve existing behavior for a genuinely
interactive terminal and for non-interactive execution without a controlling
TTY.

## PL-015 — PID/TID reuse contaminates live samples

**Phase:** 4 · **Status:** Fixed

**Implemented:** Sampler identity is keyed by PID and process start time. Process/thread CPU and I/O/network baselines reset on a new process generation; live history is cleared when the start time changes.

**Files:** `src/collector.rs:198-244`, `src/collector.rs:247-274`,
`src/live.rs:546`, `src/procfs.rs` (`ProcStat.starttime`)

Sampler keys contain PID/TID/inode but not process identity. If the kernel reuses
a PID, an old lifetime CPU value can be subtracted from the new process value.
The audit produced live CPU `99.79%` for a new process whose fresh lifetime
average was `20.00%`; I/O rates were also contaminated.

**Implementation:** key process identity by PID plus `starttime` (with boot ID if
available), and retain thread start times where needed. On a mismatch, reset the
process, thread, I/O, and network baselines and invalidate the first new-process
sample rather than mixing generations.

**Verification:** unit-test a PID transition from high lifetime counters and an
old start time to lower counters and a new start time. Assert CPU/rates are
invalid on the first sample and correct on the next. Run a real sampler handoff
between two different processes; no old thread IDs, I/O rates, or network rates
may survive.

## PL-016 — UDP/UDP6 drops are discarded

**Phase:** 5 · **Status:** Fixed

**Files:** `src/net.rs:79-107`, `src/collector.rs:109`,
`src/render.rs:183`, `docs/TECHNICAL.md:101`

The UDP parser reads inode, local address, queues, and UID but ignores
`sk_drops`. `NetworkBrief.drops` is therefore always zero. The audit created
`19989` drops in the kernel while ProcLens reported zero.

**Implementation:** parse `sk_drops` from both `/proc/net/udp` and
`/proc/net/udp6`, aggregate with checked arithmetic, and expose coverage if a
field is absent. Correct the technical documentation that currently says drops
are unavailable.

**Verification:** add fixtures with a nonzero drop field for UDP and UDP6 and
assert the displayed/JSON total. Re-run a small-receive-buffer UDP drop
reproduction and compare with `ss -u -a -m` or the raw proc field.

## PL-017 — UDP-only rates are false zeroes and mixed rates are mislabeled

**Phase:** 5 · **Status:** Fixed

**Files:** `src/collector.rs:212-244`, `src/collector.rs:427-430`,
`src/live.rs:370-380`

Rate sampling uses only TCP lifetime counters. A UDP-only process still gets a
valid `0 B/s`, while a mixed TCP/UDP process displays the TCP-only values under
generic network labels.

**Implementation:** carry a protocol-scope/validity field into one-shot and live
renderers. Either implement a trustworthy UDP counter source or mark UDP-only
rates unavailable; for mixed processes, label the values as TCP-only.

**Verification:** generate only UDP traffic and assert that ProcLens does not
claim a valid zero-rate measurement. Generate mixed TCP/UDP traffic and check
that all labels/JSON fields match the actual counter scope.

## PL-018 — Non-UTF-8 Unix paths hide the entire socket table

**Phase:** 5 · **Status:** Fixed

**File:** `src/net.rs:143-147`

`/proc/<pid>/net/unix` is read with `read_to_string()`. A Unix socket path
containing invalid UTF-8 makes the whole file unreadable to ProcLens, producing
`unix: 0` and marking unrelated sockets unknown.

**Implementation:** read bytes, split records/fields as bytes, and use
`String::from_utf8_lossy` only for the display pathname. Keep numeric parsing
strict for fields that must be valid.

**Verification:** create one Unix socket with a non-UTF-8 path and one ordinary
listener in the same table. Assert the ordinary listener remains visible,
counts/states are retained, and the malformed path is rendered with replacement
characters.

## PL-019 — ELF code/data ranges use only the first matching load segment

**Phase:** 6 · **Status:** Fixed

**File:** `src/elf.rs:62-75`

The parser keeps only the first executable `PT_LOAD` and first writable
`PT_LOAD`. Multi-load binaries can have data in a later segment. For the audited
Rust binary, ProcLens reported Data as `base+0x5cfb0..base+0x5ff38`, while the
actual `.data` range was `base+0x60f38..base+0x61988` in a second RW segment.

**Implementation:** inspect all relevant load segments and preferably use
section metadata for `.text`/`.data`; if multiple segments are aggregated, keep
their load bias and permissions correct.

**Verification:** add a multi-`PT_LOAD` fixture and compare output with
`readelf -lW` and `readelf -SW`. Include a binary whose first writable segment
is not the segment containing `.data`; assert BSS remains separate and
non-overlapping.

## PL-020 — Queue values mix bytes, connection counts, and kernel memory

**Phase:** 5 · **Status:** Fixed

**Files:** `src/net.rs:93-95`, `src/net.rs:69-107`, render/JSON field names

Established TCP queues are byte counts, but a listener's receive queue is the
`sk_ack_backlog` connection count. UDP queue values come from `sk_rmem_alloc`
and include kernel socket-memory accounting, not just payload bytes. Summing or
labeling all of these as queue bytes is misleading.

**Implementation:** exclude listener backlog from byte queues and expose it as
a connection count if retained. Either expose UDP values as kernel socket-memory
occupancy with corrected units/labels, or obtain a true receive-queue metric
from an appropriate kernel source.

**Verification:** fixtures must distinguish an established TCP entry, a listener
with one pending connection, and a UDP entry with nonzero `sk_rmem_alloc`.
Assert field names, units, and values independently; one pending connection
must not add `1` to a byte total.

## PL-021 — IPv6 netlink failure discards successful IPv4 data

**Phase:** 5 · **Status:** Fixed

**File:** `src/netlink.rs:190-194`

`tcp_stats` returns the result of the IPv6 dump with `?`, so an IPv6 error
discards an already successful IPv4 dump. The caller then falls back or marks
the entire sample unavailable even when useful IPv4 data exists.

**Implementation:** merge per-family results independently. Preserve IPv4 on
IPv6 failure and return/display explicit partial-coverage metadata; avoid
silently mixing partial data into a supposedly complete sample.

**Verification:** inject an IPv4 success followed by IPv6 failure. Assert the
IPv4 map is present, completeness is false, and the error names IPv6. Also test
the opposite case and the both-success case.

## PL-022 — Invalid samples become zero-valued sparkline points

**Phase:** 4 · **Status:** Fixed

**Implemented:** Trend series carry optional values. Invalid samples render as middle-dot gaps and are excluded from min/max scaling.

**File:** `src/live.rs:500-522`

CPU/rate option values are converted with `unwrap_or(0.0)`. Thus a valid-looking
zero is pushed into CPU and network history when the process is gone, the first
rate baseline is unavailable, or an I/O error occurred. Text may show `N/A`
while the chart shows a drop to zero.

**Implementation:** retain per-sample validity or split sparkline series at
invalid points. Do not coerce invalid measurements to numeric zero. Apply the
same fix to any other live trend backed by optional metrics.

**Verification:** construct a history with valid, invalid, valid samples. Assert
the invalid point is a gap/unknown marker and does not affect the chart's zero
baseline or min/max scaling. Exercise first-frame CPU/rate output in a PTY.

## PL-023 — Signals bypass terminal restoration

**Phase:** 4 · **Status:** Fixed

**Implemented:** SIGTERM, SIGHUP, SIGQUIT, and SIGINT use cleanup-aware handlers. The loop exits, drops the terminal guard, restores prior handlers, and re-raises the original signal.

**File:** `src/live.rs:31-45`

Raw mode is restored by `Drop`, but only handled paths reach `Drop`. In the PTY
audit, `SIGTERM` terminated ProcLens while leaving `ICANON` and `ECHO` disabled.

**Implementation:** install cleanup-aware signal handling for `SIGTERM`,
`SIGHUP`, and `SIGQUIT` (and review `SIGINT` behavior). The handler should set a
termination flag/self-pipe or perform only async-signal-safe operations; normal
loop exit must restore termios and optionally report the terminating signal.

**Verification:** start a dashboard in a PTY, send each supported signal, wait
for exit, and inspect termios on the slave descriptor. `ICANON` and `ECHO` must
be restored. Repeat with `q`, `Esc`, `Ctrl+C`, stdout failure, and panic paths.

## PL-024 — Thread fallback fabricates count and metadata

**Phase:** 6 · **Status:** Fixed

**Files:** `src/collector.rs:459-520`, `src/render.rs:327`

When task enumeration fails, one synthetic thread is created with priority 0,
nice 0, and no affinity. `stat.num_threads` is ignored, so a real four-thread
process with an unreadable task directory is reported as one thread with
misleading metadata.

**Implementation:** retain `stat.num_threads` independently of task listing.
Render unavailable thread records as unknown/unavailable and use `Option` or
validity flags for priority, nice, affinity, and CPU values. Phase 7 review
found that the synthetic record still claimed process-wide CPU as per-thread
CPU in one-shot mode. Fallback CPU is now always invalid, and the lifetime-
average footer only appears when at least one displayed thread CPU value is
valid.

**Verification:** create a four-thread process, make task enumeration fail in a
fixture, and assert the process thread count remains four while unavailable
per-thread metadata is not shown as zero. Exercise the normal readable path to
ensure no regression.

## PL-025 — Cancelled/invalid PID change clears history

**Phase:** 4 · **Status:** Fixed

**Implemented:** Only a different valid PID with a successful capture replaces the current PID/history. Cancelled, invalid, same-PID, and failed-switch paths leave history intact.

**Files:** `src/live.rs:679-681` and PID-change call sites

The PID switch path clears the history ring before validating that a different
valid PID was actually selected. Typing `0` or an invalid PID therefore leaves
the old process selected with an empty history.

**Implementation:** perform parsing and target capture first. Clear/replace
history only after a successful switch to a different process; cancellation
must be a no-op.

**Verification:** populate history, open the PID prompt, cancel with `0`, and
submit invalid/non-numeric input. Assert PID, view, history count, and current
snapshot remain unchanged. A valid switch must still reset history exactly once.

## PL-026 — Type-ahead bypasses the PID prompt

**Phase:** 4 · **Status:** Fixed

**Implemented:** The PID prompt uses the crossterm event stream, handles raw-mode Enter/Ctrl+J, and drains trailing queued input so it cannot replay as dashboard commands.

**Files:** `src/live.rs:525-543`, `src/live.rs:621-625`

The dashboard consumes crossterm events, but the PID prompt reads a byte line
from another buffered input path. Bytes already queued by crossterm can bypass
the prompt and later replay as view commands. The audit entered threads view
instead of PID `123`.

**Implementation:** use the crossterm event stream for the prompt as well, or
explicitly drain/synchronize queued input before and after the prompt. Do not
leave bytes that were intended for prompt editing queued as dashboard commands.

**Verification:** under a PTY, send `0`, a PID, Enter, and additional bytes in
one write burst. Assert only the intended PID action occurs; no trailing bytes
switch views or trigger other commands. Repeat with UTF-8, backspace, cancel,
and input longer than the fixed buffer.

## PL-027 — Post-history rates average across the paused interval

**Phase:** 4 · **Status:** Fixed

**Implemented:** Leaving history through follow, stepping down to live, or changing views resets the sampler and forces a fresh baseline.

**Files:** `src/live.rs` history browse/follow transition and sampler timing

While historical browsing is active, sampling/rates are not advanced normally.
The first sample after resuming follow mode can use a baseline from before the
pause but is rendered as the normal one-second `N/A` replacement value.

**Implementation:** on resume, either take a fresh baseline and suppress the
first rate, or carry an explicit elapsed interval through to the renderer. Do
not label a multi-second pause average as a normal refresh.

**Verification:** pause for at least three sample intervals, resume, and assert
the first CPU value is a labelled lifetime average while network/I/O rates
remain `N/A`; subsequent samples return to one-second rates. Also check
sparkline validity around the transition.

## PL-028 — Unix listeners report `UNCONNECTED`

**Phase:** 5 · **Status:** Fixed

**File:** `src/net.rs:151-157`

Unix socket state is copied from the state column, but listening Unix sockets
keep state `01` (`UNCONNECTED`) and carry listener identity in flags
(`SO_ACCEPTCON`/`00010000`). Those flags are discarded.

**Implementation:** retain flags and classify a Unix socket with the
accept-connection flag as `LISTEN`; preserve path and type information.

**Verification:** add a raw fixture with flags `00010000`, state `01`, and a
path. Assert `LISTEN`. Also open a real Unix listener and check one-shot text
and JSON output.

## PL-029 — IPv4-mapped IPv6 loopback is unknown

**Phase:** 5 · **Status:** Fixed

**File:** `src/net.rs` address classification/interface inference

`Ipv6Addr::is_loopback()` does not treat `::ffff:127.0.0.1` as loopback. A
dual-stack listener bound to that mapped address is therefore labeled `unknown`
instead of `lo`.

**Implementation:** normalize IPv4-mapped IPv6 addresses to IPv4 before
loopback/interface classification, while retaining the original display address
if needed.

**Verification:** unit-test `::ffff:127.0.0.1` as `lo` and a mapped non-loopback
address as non-loopback. Add an integration case with an IPv6 dual-stack socket.

## PL-030 — Network device list silently truncates at eight

**Phase:** 5 · **Status:** Fixed

**Files:** `src/net.rs:16`, `src/net.rs:349-355`

`add_netdev` silently ignores unique names after `MAX_NET_DEVICES = 8`. A host
with nine observed interfaces can report an incomplete network scope with no
warning.

**Implementation:** either remove the fixed cap and collect all unique devices,
or return an explicit total/truncated state that text and JSON expose.

**Verification:** inject nine unique interface mappings and assert all nine are
present, or that the output explicitly says only eight of nine were retained.
The preferred behavior is no silent loss of observed device names.

## PL-031 — Escaped maps paths break ELF matching

**Phase:** 6 · **Status:** Fixed

**Files:** `src/procfs.rs:265`, `src/elf.rs:30-32`

Kernel maps output escapes newline as `\012`. ProcLens originally compared that
escaped string directly with the raw `read_link("/proc/<pid>/exe")` path, so an
executable filename containing a newline lost its maps/ELF layout. A later
generic decoder also treated literal backslashes and `\012` sequences as
escapes; `str::lines()` additionally discarded a filename's trailing carriage
return.

**Implementation:** compare the raw maps path first, then compare against the
canonical kernel form with newline replaced by `\012`. Do not decode literal
backslashes or octal-looking filename bytes. Parse maps records with a
newline-only splitter so trailing carriage returns are preserved.

**Verification:** create copies of a test executable with newline, backslash,
literal `\012`, tab, space, and trailing-carriage-return names; execute each and
assert its ELF layout is available. Unit coverage uses the corresponding real
kernel maps spellings.

## PL-032 — Truncated `stat` records are accepted as zero-valued

**Phase:** 6 · **Status:** Fixed

**File:** `src/procfs.rs:97-106`

The parser requires `fields.len() >= 20` but later reads through index 21 and
uses `unwrap_or(0)` for fields. A record truncated after field 19 can therefore
produce a valid-looking stat with zero priority/nice/start time.

**Implementation:** require all fields consumed by `ProcStat`, reject absent or
invalid numeric values as `InvalidData`, and apply the same validation to thread
stat records.

**Verification:** truncate a real stat line at multiple boundaries. Every
truncated input must return an error or invalid sample; no zero-valued CPU,
priority, nice, or start time may reach process/thread output.

## PL-033 — Uptime failure yields impossible lifetime CPU percentages

**Phase:** 6 · **Status:** Fixed

**Files:** `src/procfs.rs:348-352` and lifetime CPU calculation

`/proc/uptime` errors are converted to `uptime = 0.0` in the stat path. Since
process start time and current uptime then share a zero base, lifetime CPU can
be calculated over an absurd interval (the audit produced about `3000%`).

**Implementation:** propagate uptime failure as `None`/error and mark CPU
samples invalid. Do not use zero as an uptime fallback.

**Verification:** simulate a missing/unreadable uptime source and assert CPU
text/JSON is unavailable with a capture/component error, not a percentage. The
normal path must still match independently calculated lifetime CPU.

## PL-034 — Partial `/proc/<pid>/io` is treated as complete

**Phase:** 6 · **Status:** Fixed

**Files:** `src/procfs.rs:146-214`

Any recognized field sets `available = true`; absent remaining fields default to
zero. A file containing only `rchar` is therefore reported as a complete I/O
sample.

**Implementation:** track required-field presence and completeness. Missing
fields must produce a partial/invalid sample (or optional fields with explicit
coverage), not implicit zeroes.

**Verification:** feed an I/O fixture containing only `rchar`, and another with
only a subset of byte counters. Assert `available`/coverage is false and rates
are not calculated from fabricated zeroes. Verify the full valid fixture still
works.

## PL-035 — Checked addition is missing in aggregate metrics

**Phase:** 6 · **Status:** Fixed

**Files:** `src/util.rs:98-100`, `src/render.rs:89`, related aggregate helpers

I/O intensity adds read and write bytes with `+`; fault totals add minor and
major faults with `+`. Hostile or corrupt proc values can wrap in release or
panic in debug builds.

**Implementation:** use saturating or explicitly checked arithmetic for every
audited aggregate and define the overflow display behavior. Phase 7 also found
the memory-region `.sum()` used for visualization; it now uses a saturating
sum helper.

**Verification:** test `u64::MAX` plus a nonzero value in both debug and release
tests. The result must saturate or return an explicit overflow/invalid state;
it must never wrap to a small number or panic. This includes memory-region
visualization totals.

## PL-036 — Socket inventory failures become empty/zero results

**Phase:** 8 · **Status:** Fixed

**Files:** `src/net.rs`, `src/collector.rs`, `src/render.rs`, `src/live.rs`

**Implementation:** FD directory and protocol-table reads return typed coverage
errors. Vanished FDs are ignored, while permission/other read failures make the
inventory partial or unavailable, suppress scoped counters/rates, and prevent
`No open sockets` or `drops_complete: true` from being printed. Independent
Unix/TCP/UDP table coverage remains scoped.

**Verification:** fake-proc tests cover missing FD directories, regular-file FD
paths, missing UDP tables, and rendered failures. A non-root real-kernel run
against PID 1 reports `permission denied` rather than zero sockets.

## PL-037 — Connected-socket interface uses the wrong route

**Phase:** 8 · **Status:** Fixed

**File:** `src/net.rs`

**Implementation:** connected TCP/UDP sockets use the remote destination for
route lookup; listeners and unconnected sockets use the local/bind address.
IPv4-mapped IPv6 is normalized first. A failed destination route reports
`unknown` instead of falling back to a different interface.

**Verification:** route fixtures place the local route on `eth1` and the
default/destination route on `eth0`; listener coverage remains local. A real
UDP `connect` to `8.8.8.8` reported `eth0`, matching `ip route get 8.8.8.8`.

## PL-038 — Netlink completeness ignores required family and interruption

**Phase:** 8 · **Status:** Fixed

**File:** `src/netlink.rs`

**Implementation:** `TcpDiagSnapshot::complete_for(need_ipv4, need_ipv6)` scopes
coverage to families observed for the target. Every response header is checked
for `NLM_F_DUMP_INTR`; interrupted dumps return an error instead of completing.

**Verification:** unit tests preserve IPv4-only results across an IPv6 failure,
reject an unused-family failure, and reject interrupted flags.

## PL-039 — Unique sockets and socket FDs are conflated

**Phase:** 8 · **Status:** Fixed

**Files:** `src/collector.rs`, `src/net.rs`, `src/render.rs`

**Implementation:** `sockets_total` and protocol counts use deduplicated
inodes; `socket_fds` counts directory entries before deduplication.

**Verification:** duplicate symlink fixtures assert one unique socket/two FDs
and one protocol count. A real `dup()` socket reproduced the same distinction
without doubled TCP counters.

## PL-040 — Kernel priority is mislabeled as nice

**Phase:** 8 · **Status:** Fixed

**Files:** `src/render.rs`, `src/live.rs`

**Implementation:** the raw stat priority column is named `KPRIO`; `NICE` stays
separate. Documentation explains normal `nice + 20` values.

**Verification:** fake nice-0 output exposes kernel priority 20 and nice 0. A
real `nice -n 5 sleep` run matched stat field 18 (`25`) and `ps -o ni=` (`5`).

## PL-041 — Live ELF parsing repeats whole-file work

**Phase:** 8 · **Status:** Fixed

**Files:** `src/elf.rs`, `src/collector.rs`

**Implementation:** static ELF descriptions are cached by executable
device/inode/size/mtime identity in the sampler. Current maps are applied on
every capture for load bias; identity changes invalidate the cache.

**Verification:** parser/read counters prove two identical captures parse once,
relocated maps reuse the static description with a new bias, replacement
executables invalidate, and metadata failure never reuses stale data. A
strace real-kernel live run opened `/proc/<sleep-pid>/exe` once across several
captures.

## PL-042 — Invalid hotspot CPU values sort first

**Phase:** 8 · **Status:** Fixed

**File:** `src/live.rs`

**Implementation:** valid CPU samples sort ahead of invalid samples by
descending CPU; TID breaks ties and orders all-invalid rows.

**Verification:** an invalid `u64::MAX` sample is placed after every valid
sample, valid ties use TID, and full thread output remains TID ordered.

## PL-043 — `sysconf` failure becomes a huge clock rate

**Phase:** 8 · **Status:** Fixed

**File:** `src/procfs.rs`

**Implementation:** `normalize_clk_tck()` accepts only positive values that fit
in `u64`; otherwise it uses the Linux USER_HZ fallback of 100.

**Verification:** unit tests cover `-1`, zero, and ordinary positive values.

## PL-044 — Sparklines have no trustworthy scale

**Phase:** 8 · **Status:** Fixed

**Files:** `src/util.rs`, `src/live.rs`

**Implementation:** one zero-based scaled renderer is used with explicit CPU
and byte/rate ceilings computed over full retained history. Every lane prints
its scale; invalid samples remain gaps.

**Verification:** exact glyph tests cover zero/ceiling/gaps/`u64::MAX`, CPU
ceilings, headroom saturation, and an old large sample outside the visible
32-point window. PTY output checks scale labels and gaps under `NO_COLOR`.

## PL-045 — Memory bars imply address layout and exaggerate regions

**Phase:** 8 · **Status:** Fixed

**Files:** `src/util.rs`, `src/render.rs`

**Implementation:** the chart is labeled as relative region sizes, removes
Low/High address implications, prints exact bytes and percentages, retains a
visibility marker for tiny regions, and uses saturating totals.

**Verification:** integration output checks the note, exact bytes, 50.0000%
shares, and absence of Low/High; utility tests cover `u64::MAX` totals and
`<0.0001%` tiny regions.

## PL-046 — Per-socket rates are absent or misleading

**Phase:** 8 · **Status:** Fixed

**Files:** `src/collector.rs`, `src/render.rs`, `src/live.rs`

**Implementation:** per-socket state keeps RX/TX/retransmit counters and
validity/reasons. Rates require compatible consecutive samples; one-shot output
says they need live samples. Network overview labels explain unavailable rates.

**Verification:** collector tests cover first sample, expected per-second rates,
counter reset, and membership changes. Integration/PTY checks keep lifetime
and rate lines distinct, preserve UDP/queue `N/A`, and show reasons. A real
loopback client/server showed distinct live RX/TX rates on both connected TCP
sockets, with zero listener rates.

## PL-047 — Thread bars/hotspots lack a common scale

**Phase:** 8 · **Status:** Fixed

**Files:** `src/render.rs`, `src/live.rs`

**Implementation:** full thread and hotspot views share a renderer with a
100%-or-next-whole-100% ceiling. Invalid rows show `N/A` without bars, and
hotspots use valid-first ordering.

**Verification:** renderer tests check one common ceiling and invalid rows;
integration and PTY checks assert the scale label and hotspot behavior.

## PL-048 — Picker pause contaminates live sampling baselines

**Phase:** Post-UID 1 · **Status:** Fixed

**Files:** `src/collector.rs`, `src/live.rs`, `src/process_picker.rs`

**Implementation:** `Sampler::reset_samples` clears process/CPU/thread/network/I/O
baselines while retaining the static executable cache. Returning from the `0`
picker by cancellation or same-process selection resets dynamic baselines and
forces a fresh capture without discarding visible history. A different process
keeps its newly created sampler without an extra reset.

**Verification:** deterministic sampler reset, picker-return, and first-capture
state tests prove no rate spans the picker pause.

## PL-049 — A capture can mix process generations

**Phase:** Post-UID 1 · **Status:** Fixed

**Files:** `src/collector.rs`, `src/procfs.rs`

**Implementation:** snapshot assembly records the initial `stat.starttime` and
re-reads `stat` after all component reads. A missing final stat or changed start
time rejects the capture. `read_process_summary` applies the same validation so
the picker cannot combine new and old stat/status/cmdline data.

**Verification:** fake-proc hooks change identity between reads and assert both
capture and summary fail closed; unchanged identities still succeed.

## PL-050 — Split heap/stack VMAs are truncated

**Phase:** Post-UID 2 · **Status:** Fixed

**File:** `src/collector.rs`

**Implementation:** heap bounds use the minimum start and maximum end across all
matching VMAs. Stack keeps its high-start/low-end convention while enclosing all
matching stack VMAs. Code/data/BSS behavior is unchanged.

**Verification:** adjacent and non-adjacent split heap/stack fixtures assert the
enclosing bounds include every matching VMA.

## PL-051 — Socket inventory is incoherent and incomplete

**Phase:** Post-UID 2 · **Status:** Fixed

**Files:** `src/net.rs`, `src/collector.rs`, `src/render.rs`

**Implementation:** unknown sockets use explicit `UNKNOWN`/`OTHER` identity with
`unknown` endpoints and an `other` count, never fabricated `0.0.0.0:0` addresses.
FD/table observations are fingerprinted and retried up to three times; persistent
changes report `inventory_stable=false`, suppress complete/rate claims, and
retain the safest result. Unique inode counts and FD counts remain distinct.

**Verification:** unit and integration fixtures cover stable/changing FD sets,
`AF_NETLINK`-style unknown sockets, duplicate descriptors, complete protocol
breakdowns, and absence of fabricated endpoints.

## PL-052 — Unused-family table failures suppress valid metrics

**Phase:** Post-UID 2 · **Status:** Fixed

**Files:** `src/net.rs`, `src/collector.rs`

**Implementation:** TCP/UDP count, UDP kernel-memory/drop, and aggregate TCP
counter completeness require only tables for address families actually used by
the target. IPv4-only and IPv6-only metrics survive unused-family failures;
used-family failures, unknown FD coverage, and unstable inventories remain
incomplete.

**Verification:** missing IPv4/IPv6 table fixtures prove unused-family coverage
while used-family and unknown-family failures stay incomplete.

## PL-053 — Failed initial scan loses picker preselection

**Phase:** Post-UID 3 · **Status:** Fixed

**File:** `src/process_picker.rs`

**Implementation:** `first_refresh` clears only after a successful scan. A failed
scan still clears stale rows and reports the error, but the requested
`ProcessIdentity` is applied by the next successful identity-aware scan.

**Verification:** `initial_selection_retries_after_scan_failure` performs a failed
scan followed by a successful fixture scan and asserts the requested row is
selected.

## PL-054 — Inaccessible status files look like missing processes

**Phase:** Post-UID 2 · **Status:** Fixed

**File:** `src/main.rs`

**Implementation:** process status lookup uses `fs::metadata` error categories.
`NotFound` keeps the no-such-process message; other errors report failure to
access the process and preserve the underlying OS reason without implying the
PID is nonexistent.

**Verification:** `inaccessible_process_status_is_not_reported_as_missing` uses
an `ENOTDIR` fixture and checks the underlying error is visible.

## PL-055 — Terminal clipping counts characters, not display cells

**Phase:** Post-UID 3 · **Status:** Fixed

**Files:** `src/util.rs`, `src/process_picker.rs`, `src/chooser.rs`

**Implementation:** shared display-width and truncation helpers account for
zero-width combining/format marks, wide CJK/fullwidth/emoji scalar ranges, and
ordinary text. Picker/chooser `fit_width` uses these helpers after terminal-safe
escaping, so rendered lines do not exceed the requested cell width.

**Verification:** utility and rendering tests cover CJK, combining sequences,
control escaping, narrow widths, and exact display-cell bounds.

## PL-056 through PL-060 — Documentation accuracy corrections

**Phase:** Post-UID 3 · **Status:** Fixed

**Files:** `README.md`, `docs/TECHNICAL.md`, `STATUS.md`, `docs/TESTING.md`

**Implementation:** README and technical documentation now distinguish UDP
`sk_rmem_alloc`/`sk_wmem_alloc` kernel socket memory from TCP queue occupancy
(`PL-056`), scope TCP totals to currently open target-owned inode-deduplicated
sockets (`PL-057`), describe `.text`/`.data` preference with `PT_LOAD` fallback
and `.bss` via `goblin` (`PL-058`), remove nonexistent `N=Nice` stat state while
keeping nice separate (`PL-059`), and limit valid-first/invalid-last ordering to
live hotspots while the full thread table remains TID-ordered (`PL-060`).

**Verification:** documentation statements were checked against the fake-proc
fixtures and the final test suite.
