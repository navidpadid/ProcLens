# Technical Details

## Architecture

ProcPrism is a pure userspace Rust application. It reads directly from standard Linux interfaces:

- `/proc/<pid>/status` — RSS, VSZ, swap, OOM score
- `/proc/<pid>/stat` — CPU times, faults, thread count
- `/proc/<pid>/maps` — complete memory mappings and pathnames
- `/proc/<pid>/io` — I/O accounting (rchar, wchar, syscr, syscw, read/write bytes)
- `/proc/<pid>/cmdline` — command line
- `/proc/<pid>/task/` — thread enumeration
- `/proc/<pid>/fd/` — open file descriptors / sockets
- `/proc/<pid>/net/{tcp,tcp6,udp,udp6}` — socket family, state, addresses, queues
- `NETLINK_SOCK_DIAG` — lifetime TCP bytes/packets/retransmits, interface indices, and trusted Unix socket records
- `/proc/<pid>/net/unix` — Unix socket fixture input only; real Linux uses length-delimited netlink names
- `/proc/<pid>/exe` — ELF `.text`/`.data`/`.bss` sections, `PT_LOAD` fallback ranges and load bias, with `.bss` bounds read via `goblin`
- `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/vmstat` — system CPU, memory, load, and VM activity
- `/proc/pressure/{cpu,memory,io}` — system-wide PSI stall averages
- `/proc/<pid>/smaps_rollup` — PSS and proportional memory accounting
- `/proc/<pid>/{schedstat,cgroup,ns/*,limits,fdinfo/*}` — scheduling, isolation, descriptor limits, and FD metadata

No kernel module is required. No `insmod`/`rmmod`. No kernel headers at build time.

## Key Modules

| Module | Purpose |
|--------|---------|
| `main.rs` | CLI entry, arg parsing via `clap` |
| `chooser.rs` | Startup target chooser for the process list, direct PID entry, or quit |
| `collector.rs` | Snapshot assembly, standard/extended capture modes, and reusable per-ID CPU/system tick sampling |
| `procfs.rs` | `/proc` filesystem readers, process enumeration, and numeric UID parsing |
| `system.rs` | System CPU/core rates, load, memory, swap, vmstat counters/rates, and PSI |
| `process_extra.rs` | Extended status, schedstat, smaps-rollup PSS, cgroups, namespaces, credentials, capabilities, security, and paths |
| `fd.rs` | Bounded FD inventory, target classification, fdinfo flags/positions, and RLIMIT_NOFILE |
| `insights.rs` | Rule-based health findings, visibility notes, and timeline event detection |
| `xray.rs` | X-Ray Insights, System, Files, Timeline, baseline comparison, help, and command palette rendering |
| `net.rs` | Socket inode mapping, `/proc/net` parsing, route lookup, and metric separation |
| `netlink.rs` | Linux `NETLINK_SOCK_DIAG` TCP counters and trusted Unix socket diagnostics |
| `elf.rs` | ELF section/program-header layout and exact `.bss` bounds via `goblin` |
| `render.rs` | One-shot text formatting, compact output, and section filtering |
| `json.rs` | Stable versioned one-shot JSON schema and section projection |
| `live.rs` | Live dashboard and X-Ray event loop, bounded background capture worker, history workspace, picker handoff, terminal-sized viewport, and synchronized frame output |
| `dashboard.rs` | Responsive classic live-view composition: metric cards, trends, gauges, process/thread summaries, socket tables, and detail panels |
| `process_picker.rs` | Interactive process list, filtering/sorting/selection state, CPU refresh, and handoff |
| `tui.rs` | Shared alternate-screen terminal ownership and fixed-header/body frame rendering |
| `ui.rs` | Semantic colors, styled spans, top bars, tabs, badges, panels, cards, gauges, key hints, and legacy live-output section polishing |
| `frame.rs` | Buffered, atomically written frames with optional ASCII terminal adaptation |
| `config.rs` | Proc root, theme, ASCII mode, and persisted configuration |
| `util.rs` | Pure helpers (formatting, calculations) |

## Memory Information

| Field | Description | Source |
|-------|-------------|--------|
| **Code Section** | `.text` section; fallback aggregates executable `PT_LOAD` segments | ELF section/program headers |
| **Data Section** | `.data` section; fallback aggregates writable `PT_LOAD` file ranges | ELF section/program headers |
| **BSS Section** | `.bss` section bounds | `goblin` on `/proc/pid/exe` |
| **Heap Section** | Enclosing bounds of all `maps` `[heap]` VMAs | `maps` [heap] |
| **Stack** | Enclosing bounds of all `maps` `[stack]` VMAs | `maps` [stack] |
| **ELF Base** | Load bias plus first `PT_LOAD` address | ELF program headers |

The memory visualization is a relative-size chart, not an address map. Bars are
normalized to the saturating sum of available region sizes, with exact bytes
and percentages printed for each region; unmapped gaps and regions without
exact bounds are omitted. Static ELF descriptions (type, load ranges, and
section ranges) are cached by executable device/inode/size/mtime identity.
Per-capture load bias is always recomputed from the current maps, so ASLR or
`execve()` changes cannot reuse stale absolute addresses. Metadata/read
failures invalidate the cache and report the layout as unavailable.

## Memory Pressure Statistics

| Field | Description | Source |
|-------|-------------|--------|
| **RSS (Resident)** | Physical memory used | `status` VmRSS |
| **Anonymous** | Private pages | `status` RssAnon |
| **File-backed** | Mapped file pages | `status` RssFile |
| **Shared Mem** | Shared pages | `status` RssShmem |
| **VSZ (Virtual)** | Virtual memory | `status` VmSize |
| **Swap Usage** | Swapped pages | `status` VmSwap |
| **Page Faults** | Major/minor faults | `stat` minflt/majflt |
| **OOM Score Adj** | OOM killer adjustment | `oom_score_adj` |

## CPU Usage

One-shot mode reports a lifetime average derived from process/thread CPU ticks,
process start time, and `/proc/uptime`. If uptime is unavailable or invalid,
lifetime CPU is `N/A` rather than a fabricated percentage. Live mode uses
consecutive tick snapshots divided by a monotonic elapsed interval. A fresh
sampling session uses the explicitly labelled lifetime average until its first
live rate is available; incompatible process identity changes keep the first
post-change sample `N/A`. Thread count comes from `stat.num_threads`; when task
enumeration fails, available fallback metadata is marked with validity flags
and rendered as `N/A`; process-wide CPU is never presented as a synthetic
per-thread value. ELF map identity compares raw pathnames first and then the
canonical kernel newline escape (`\012`), preserving literal backslashes,
literal `\012` names, tabs, and trailing carriage returns. A failed
`sysconf(_SC_CLK_TCK)` uses the documented Linux USER_HZ fallback of 100
instead of casting `-1` to a large unsigned value.

## One-shot Formats and Configuration

Without presentation flags, `procprism <PID>` retains the original complete
report and banner. `--compact`, `--section`, and `--json` skip the banner.
`--section` accepts `all`, `process`, `memory`, `network`, `io`, or `threads`;
it can be repeated or comma-separated. Text section filtering reuses the
standalone section renderers, while compact output emits stable `key: value`
lines for shells and logs.

`json.rs` wraps a snapshot with `schema_version: 1` and stable top-level groups:
`process`, `memory` (`pressure` and `layout`), `network` (`summary` and
`sockets`), `io`, `threads` (`count` and `items`), `system`, `process_extra`,
and `fd_inventory`, plus PID/capture metadata. Selecting `process` also includes
`process_extra` and `fd_inventory` and upgrades JSON capture to extended mode;
`system` is included in the full document. Optional values serialize as JSON
`null`, and availability/completeness booleans
remain explicit. Missing procfs sources are never converted to healthy zeroes.
JSON is written directly to stdout rather than through the terminal frame
writer, so terminal ASCII adaptation cannot alter its contents.

Configuration precedence is CLI flags, then `PROCPRISM_THEME`/
`PROCPRISM_ASCII`, then the config file, then dark Unicode defaults. The file
uses simple `theme=...` and `ascii=...` lines. `--config PATH` overrides
`PROCPRISM_CONFIG`, `$XDG_CONFIG_HOME/procprism/config`, and
`~/.config/procprism/config`. `--save-config` persists the effective settings
and exits when no PID is supplied. Interactive `:theme` and `:ascii` commands
apply and save immediately. `frame.rs` performs ASCII fallback on terminal
writes, preserving ANSI escapes and display-cell widths for borders, bars,
sparklines, arrows, bullets, and non-ASCII process text.

## Interactive Process Picker

With no PID argument and both stdin/stdout attached to a terminal, ProcPrism
first shows a startup chooser. Its header reuses the welcome banner and
release/version/GitHub information when the terminal is at least 79 columns by
20 rows, and falls back to a compact version header on smaller terminals. Its
default action opens the process picker; the other actions are direct PID entry
and quit. The chooser keeps the selected option visible at short terminal
heights by maintaining its own scroll offset and reserving the same status row
as the shared frame renderer. Dashboard `0` switching opens the picker directly,
while non-TTY no-argument use retains the manual PID prompt. Numeric `/proc` directories are
enumerated through `PROCPRISM_PROC_DIR`
when set; each summary combines `stat`, `status`, and `cmdline`. The summary
keeps the real UID from the first `Uid:` value as `Option<u32>`; missing or
malformed values render as `N/A` and usernames are not resolved. The UID column
is shown on wide terminals. Non-directory/non-numeric entries, per-process
races, and unreadable records are skipped without aborting the scan. Display
text is escaped before it reaches the terminal.

Picker rows are keyed by `(pid, start_time_ticks)`. Selection follows that
identity across refreshes, filtering, sorting, and PID reuse; disappearing rows
choose the nearest surviving position. The handoff to the dashboard rechecks
the start time, and `0` can return to the picker with the current identity
preselected. A refresh failure keeps the last complete rows, CPU values,
selection, and scroll position while displaying the error; the next successful
scan resumes normal reconciliation. Cancellation leaves the existing dashboard and history visible,
but dynamic sampling baselines are reset and an immediate capture establishes
a fresh baseline; rates never average the time spent in the picker. Snapshot
assembly also re-reads `stat`, `cmdline`, and `exe` identity after its component
reads. It rejects a start-time change (PID reuse) or an executable/command-line
change (exec), so neither a reused PID nor a concurrent `execve()` can produce a
mixed-generation result. An exec of the identical image with identical argv is
indistinguishable through these procfs fields.

CPU columns use `CpuTracker`, a reusable per-ID tick sampler shared with the
collector's sampling primitives. The picker scans immediately and then every
5 seconds; `r` forces an immediate scan. Terminal resize only redraws and
re-clips the current rows; it does not rescan process data. The first sample
uses a labelled lifetime average when `/proc/uptime` is available; later samples
divide the tick delta by the monotonic elapsed interval and procfs clock ticks.
Disappeared IDs are pruned. Filtering, sorting, and selection reconciliation
are pure state operations covered without a terminal.

## I/O Stats

| Field | Description | Source |
|-------|-------------|--------|
| **rchar/wchar** | Syscall bytes | `io` rchar/wchar |
| **syscr/syscw** | Syscall counts | `io` syscr/syscw |
| **read_bytes/write_bytes** | Storage bytes | `io` read_bytes/write_bytes |
| **cancelled_write_bytes** | Truncated bytes | `io` cancelled_write_bytes |
| **avg per syscall** | Average payload | rchar/syscr, wchar/syscw |
| **io_intensity** | Total storage traffic | read_bytes + write_bytes |

All seven `io` fields are required for a complete sample. Missing or malformed
fields produce an unavailable/invalid sample and suppress I/O rates instead of
fabricating zeroes. If `/proc/<pid>/io` is unavailable, output includes the
read-error category rather than assuming `CONFIG_TASK_IO_ACCOUNTING` is
disabled. Aggregates such as I/O intensity and total faults saturate on
overflow.

## Network Stats

| Field | Description | Source |
|-------|-------------|--------|
| **sockets_total** | Unique socket inodes, including protocol counts | `fd/` inode deduplication |
| **socket_fds** | Socket directory entries, including duplicate FDs for one socket | `fd/` scan |
| **tcp/udp/unix/other** | Unique sockets by protocol, or `?` when that family is incomplete; `other` contains non-TCP/UDP/Unix sockets | `/proc/net/*` inode join |
| **socket_inventory** | Stable FD scan and per-table coverage; failures are `unavailable`/`partial`, not zero sockets | repeated `fd/` and `/proc/net/*` observations |
| **rx/tx bytes/packets** | Lifetime counters for currently open, target-owned, inode-deduplicated TCP sockets; `N/A` when scoped counters are unavailable | `NETLINK_SOCK_DIAG` |
| **tcp_queue_bytes** | Established TCP queue occupancy | `/proc/net/*` |
| **tcp_listen_backlog** | Pending TCP listener connections | `/proc/net/tcp{,6}` receive queue |
| **udp_kernel_memory** | UDP `sk_wmem_alloc`/`sk_rmem_alloc` accounting, not payload bytes | `/proc/net/udp{,6}` |
| **tcp_retransmits** | Lifetime retransmitted segments | `NETLINK_SOCK_DIAG` |
| **drops** | UDP/UDP6 `sk_drops`; `drops_complete` reports field/table coverage | `/proc/net/udp{,6}` |
| **rate_scope** | Protocol scope for live rates (`TCP socket counters only` or `unavailable`) | `NETLINK_SOCK_DIAG` TCP coverage |
| **rate_reason** | Why a live rate is `N/A` (first sample, inventory/counter coverage, membership change, reset) | Sampler validity state |
| **top_talkers** | Currently open target-owned TCP sockets ranked by lifetime bytes | Socket counters |
| **net_devices** | Socket interface index, route lookup, or `unknown`; all observed devices retained | `inet_diag_msg.idiag_if`, `/proc/<pid>/net/*_route` |

FD and table reads carry typed errors. An FD that disappears between `readdir`
and `readlink` is ignored, but permission/read failures make the inventory
partial or unavailable. Collection compares repeated FD snapshots and protocol
table identities; a bounded retry handles concurrent socket creation/teardown,
and persistent changes are marked `partial (inventory changed during
collection)` instead of being presented as a coherent snapshot. A Unix-table
failure does not invalidate complete TCP coverage. Real Linux Unix sockets come
from `NETLINK_SOCK_DIAG` in the target network namespace, whose length-delimited
names prevent pathname newlines from forging records; if that trusted dump is
unavailable, Unix coverage is incomplete rather than falling back to the
forgeable procfs text. The synthetic proc parser is retained only for
`PROCPRISM_PROC_DIR` fixtures. Duplicate inode records are rejected across all
protocol tables instead of allowing a later table to overwrite an earlier one.
Protocol-table storage is limited to inodes referenced by the target FD scan,
while duplicate detection still observes every namespace row. `sockets_total`
and protocol counts are unique inodes while `socket_fds` counts
directory entries, so `dup()` does not double counters. Unknown non-IP sockets
are counted in `other` and shown with `unknown` endpoints rather than fabricated
`0.0.0.0:0` addresses.
Connected TCP/UDP route inference uses the destination address; listeners and
unconnected sockets use the local/bind address. Route-table lookup remains a
fallback, not full policy-routing parity.

Netlink and protocol-table completeness are scoped to the address families used
by the target. An unused IPv6 failure does not invalidate IPv4-only TCP/UDP
metrics, while a used-family failure remains incomplete. An FD socket inode
missing from every successfully loaded table is conservatively treated as a
possible member of every TCP/UDP IPv4/IPv6 family; an unreadable table can
therefore never be hidden by the fact that its socket could not be classified.
Netlink
`NLM_F_DUMP_INTR` rejects the affected dump instead of accepting interrupted
results. Aggregate and per-socket rates require two samples of the same TCP
socket set. One-shot per-socket rates are `N/A (needs two live samples)`;
lifetime counters cover only currently open, target-owned, inode-deduplicated
sockets, not every socket the process has ever owned. They stay separate from
queue occupancy and UDP socket memory.

## Thread Information

Enumerated via `/proc/<pid>/task/`. Each thread shows TID, name, CPU%, state,
raw kernel priority (`KPRIO`), nice value (`NICE`), CPU affinity, and a CPU bar.
Normal threads commonly have kernel priority `nice + 20`, so nice 0 normally
shows `KPRIO=20`. Live thread rows default to deterministic TID order and can
cycle through CPU, name, and state sorting with `s`; `/` filters by TID or name.
The socket table similarly supports observed/byte/protocol/state/endpoint sorts
and endpoint/protocol/state filters. Both tables use 128-row pages with `n`/`N`;
state belongs to `XrayState`, so it survives classic/X-Ray mode switches without
resampling. Invalid CPU samples sort last, and the hotspot list independently
keeps valid CPU values first. Per-thread CPU samples are capped at one fully
used CPU (100%) to keep sampling-boundary jitter from changing the bar scale.
CPU bars share a zero-based 100% ceiling; nonzero values below one character
cell retain a one-cell marker, and invalid rows show `N/A` without a bar.

## Live Trends and Rendering

Live metric charts use multi-row block columns instead of a single sparkline
row: classic dashboard plots are four rows tall, while X-Ray retained-trend
plots are three rows tall. They are zero-based and print an explicit ceiling
for every lane. CPU uses 100% or the next whole 100%; byte/rate lanes use a
deterministic headroom ceiling (normally the next power of two). Ceilings are
computed from the full retained history. Invalid samples remain `·` gaps and
never affect the scale. Current values are printed separately from their scale
labels; paired network/I/O lanes share a scale and put their labels on the
first plot row.

Live capture runs on a dedicated worker thread with a bounded command channel
and generation-tagged responses. The UI requests one capture at a time, polls
results between input events, and keeps rendering/input responsive while procfs
reads or extended capture are in progress. Generation tags discard results from a previous
process instance or cancelled picker handoff; sampler resets are ordered before
the next capture. Periodic capture pauses while browsing history, and `f`
returns to live follow.

Interactive live output uses the alternate screen, hidden cursor, disabled
line wrapping, and buffered frames. The shared `ui.rs` presentation layer applies
semantic truecolor colors with an ANSI-256 fallback, section tabs, framed panels,
key hints, selected-row highlighting, and width-safe legacy section headings
without changing one-shot report text or layout. `dashboard.rs` composes those
primitives into responsive metric-card grids for Overview, Memory, Network, I/O,
and Threads, with compact and narrow-terminal fallbacks. Classic section switches
render the selected UI view from the latest available snapshot instead of waiting
for the next periodic capture, so the header, body, and footer change on the same
input frame while capture metadata continues to describe the sample itself.
Hotspot selection keeps only the best three threads, and table sorting orders
only the visible 128-row page. Rendered lines cache display-cell widths and
terminal style prefixes instead of remeasuring text or rebuilding escape
sequences for every frame.
Redraws happen only after a capture, input, or resize. Each redraw is wrapped in a
synchronized terminal update (`CSI ?2026`), replaces line contents with `EL`/`ED`
instead of clearing the whole screen, and is written in one operation. Frames larger than the terminal
are clipped to a stable viewport with a `PgUp`/`PgDn` scrollable status line,
so tall views never scroll the terminal during refresh. Classic and X-Ray
rendering split a fixed navigation/status header from the scrollable body, so
section tabs and time/data-quality indicators remain visible while scrolling.
At 20 rows or fewer, classic views hide secondary metric cards automatically;
`d` overrides the choice for the session. Table footers keep the current range,
page, sort, and filter visible, with a compact narrow-width form.
The picker uses the same terminal session and frame writer, with a fixed
header/filter/help area and an independently scrollable process body. Live key dispatch uses complete
key events: release events and Alt/Ctrl-modified shortcuts are ignored, except
Ctrl+C cancellation, so released or modified shortcuts cannot trigger ordinary
commands. Non-TTY capture remains plain, one-shot output.

Process-controlled text and capture errors are escaped with `terminal_safe`
before reaching either the live frame or the standalone error view. In addition
to C0/C1 controls, the escaping covers Unicode bidi overrides/isolates,
zero-width/BOM formatting, and tag characters while preserving printable
Unicode.

## X-Ray Live Diagnostics

X-Ray is a live-only extension of the classic dashboard. `CaptureMode::Standard`
keeps the existing one-shot and classic capture path; `CaptureMode::Extended`
adds `system`, `process_extra`, and `fd_inventory` fields to the same snapshot.
The system collectors run in both modes so system baselines stay valid across
process changes, while expensive process-extra and FD reads occur only for
X-Ray screens. The sampler owns independent system CPU and vmstat baselines, so
PID changes reset process rates without invalidating system rates.

Classic live sections remain on `1`-`5`. `x` toggles a separate Advanced X-Ray
mode; `6`-`9` switch screens only while that mode is active, and `x` returns to
the previous classic view. The retained ring and `browse_offset` survive mode
and section changes. If a selected historical sample was captured in standard
mode, X-Ray keeps it selected and labels extended panels unavailable instead of
fabricating data or silently jumping to live. Wide headers show time state
(`LIVE`/`HISTORY`) separately from data freshness (`CURRENT`/`STALE`).

The four X-Ray views are intentionally separate from the one-shot `View` enum:

- **Insights** applies documented thresholds to live samples: CPU/PSI pressure,
  available memory, swap, D-state threads, run-queue wait, descriptor-limit use,
  retransmits, and visibility gaps. Missing sources produce informational
  `Visibility notes`; they do not produce a fabricated healthy state.
- **System** renders load/uptime, aggregate and per-core CPU rates, memory and
  swap, vmstat event rates, and PSI some/full averages. Rates require two valid
  samples; counters that reset or disappear invalidate the affected rate.
- **Files** shows process paths, cwd/root/exe, cgroup and namespace membership,
  UID/GID/capabilities/seccomp/LSM context, scheduling counters, memory peaks,
  PSS breakdown, and descriptor details. Descriptor details keep the lowest
  512 FDs in deterministic order while counts include all discovered entries.
- **Timeline** is a history workspace: it lists the latest retained samples
  with CPU/RSS context alongside CPU/RSS/system/network trends and state
  transitions. `Up`/`Down` chooses a historical sample, `p` pins it, and
  `:compare N` pins retained index `N` without changing the current view. A
  pinned snapshot supports deltas; unavailable metrics are labelled instead of
  being compared as zero.

X-Ray `health` is a heuristic triage label, not a security or leak verdict.
`smaps_rollup` PSS is proportional accounting and must not be added to RSS.
RLIMIT_NOFILE percentages use only a finite soft limit. The command palette is
available from both modes and supports cursor editing and `Tab` completion;
classic `:help`/`?` renders in the same fixed-header frame. `p` pins a baseline
globally, and the banner compares only matching PID/start-time identities.
The command palette and help preserve width bounds, synchronized updates, and
terminal restoration behavior.

## Build and Release Integrity

`build.rs` accepts a `PROCPRISM_VERSION` override and strips one leading `v`, so
Cargo defaults, `git describe` values, Makefile builds, and `vX.Y.Z` release
tags all report the same semantic version form. `make test` runs all targets;
`make check` runs the formatting check, CI-equivalent clippy with warnings
denied, and all-target tests; CI and release verification also run the suite on
the Rust 1.75 MSRV. `make run` and `make run-multithread` propagate
the command exit status instead of masking failures. `make e2e` runs
`tests/e2e.sh`, which uses explicit CA/non-CA Docker build branches and is
compatible with Bash 3.2.

The release workflow is serialized with a repository-wide concurrency group
that never cancels an in-progress release. Manual dispatches must run on
`main`. A prepare job resolves one source SHA, and verification, both binary
builds, and publication check out that exact SHA. Verification runs formatting,
clippy, all-target tests on stable and Rust 1.75, shell syntax checks, and Docker
E2E before binary publication. Installation uses an atomic same-filesystem
rename after writing a temporary file beside the destination binary. Packaging verifies required archive entries, checksum, native
binary `--version`, and installer `--arch` handling. Existing local/remote tags
and existing GitHub releases fail the workflow, and assets are not overwritten.

## Limitations

- ELF-derived regions show `unavailable` when `/proc/<pid>/exe` is unreadable, not ELF, or lacks matching program headers
- Heap only shows the `[heap]` region, not mmap-based allocations
- TCP lifetime counters cover only currently open, target-owned, inode-deduplicated sockets; they require a complete same-network-namespace `NETLINK_SOCK_DIAG` dump, otherwise they are `N/A` while queue occupancy remains separate
- TCP listener receive queues are reported as pending connection counts, never added to queue-byte totals
- UDP receive/transmit values are kernel socket-memory allocation counters, not payload throughput; live rates are explicitly TCP-scoped or unavailable
- UDP/UDP6 `drops` are summed only for sockets owned by the target process; missing drop fields or UDP table/FD coverage make `drops_complete` false
- Unix socket names come from a same-network-namespace netlink dump on real Linux; if that dump is unavailable, Unix data is explicitly incomplete instead of trusting forgeable procfs text
- UDP interface association uses target route-table lookup and is reported as `unknown` when no safe route exists
- Connected-socket interface inference uses `/proc/net/route`/`ipv6_route`, not a full `RTM_GETROUTE` policy-routing implementation
- PSI depends on kernel configuration and may be unavailable; X-Ray reports this rather than synthesizing pressure values
- X-Ray extended inventory can add procfs reads for `smaps_rollup`, descriptors, namespaces, and fdinfo; hidepid/container permissions may make individual sources unavailable
- X-Ray descriptor details are capped at 512 entries even though totals count all discovered FDs
- Health findings are threshold-based triage, not proof of a memory leak, intrusion, or root cause
- PSS and RSS answer different accounting questions and must not be added together
