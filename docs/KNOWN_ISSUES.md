# Known Issues and Accuracy Gaps

Last reviewed: 2026-12-14

This file tracks technical issues found during the post-migration implementation
review. Fixed items now have numeric regression coverage; remaining open items
should not be assumed accurate just because structural tests pass.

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
elapsed interval, with `N/A` for the first sample. One-shot CPU is explicitly
labelled as a lifetime average.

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
