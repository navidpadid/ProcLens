# Technical Details

## Architecture

ProcLens is a pure userspace Rust application. It reads directly from standard Linux interfaces:

- `/proc/<pid>/status` — RSS, VSZ, swap, OOM score
- `/proc/<pid>/stat` — CPU times, faults, thread count
- `/proc/<pid>/maps` — complete memory mappings and pathnames
- `/proc/<pid>/io` — I/O accounting (rchar, wchar, syscr, syscw, read/write bytes)
- `/proc/<pid>/cmdline` — command line
- `/proc/<pid>/task/` — thread enumeration
- `/proc/<pid>/fd/` — open file descriptors / sockets
- `/proc/<pid>/net/{tcp,tcp6,udp,udp6,unix}` — socket family, state, addresses, queues
- `NETLINK_SOCK_DIAG` — lifetime TCP bytes/packets/retransmits and interface indices
- `/proc/<pid>/exe` — ELF program headers and `.bss` bounds via `goblin`

No kernel module is required. No `insmod`/`rmmod`. No kernel headers at build time.

## Key Modules

| Module | Purpose |
|--------|---------|
| `main.rs` | CLI entry, arg parsing via `clap` |
| `collector.rs` | Snapshot assembly from all sources |
| `procfs.rs` | `/proc` filesystem readers |
| `net.rs` | Socket inode mapping, `/proc/net` parsing, route lookup, and metric separation |
| `netlink.rs` | Linux `NETLINK_SOCK_DIAG` TCP diagnostics |
| `elf.rs` | ELF program-header layout and exact `.bss` bounds via `goblin` |
| `render.rs` | Output formatting and section filtering |
| `live.rs` | Live dashboard with raw terminal mode |
| `config.rs` | Proc root and color configuration |
| `util.rs` | Pure helpers (formatting, calculations) |

## Memory Information

| Field | Description | Source |
|-------|-------------|--------|
| **Code Section** | Executable `PT_LOAD` segment | ELF program headers |
| **Data Section** | Writable `PT_LOAD` file range | ELF program headers |
| **BSS Section** | `.bss` section bounds | `goblin` on `/proc/pid/exe` |
| **Heap Section** | Dynamic allocation | `maps` [heap] |
| **Stack** | Stack region | `maps` [stack] |
| **ELF Base** | Load bias plus first `PT_LOAD` address | ELF program headers |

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

One-shot mode reports a lifetime average derived from process/thread CPU ticks
and process start time. Live mode uses consecutive tick snapshots divided by a
monotonic elapsed interval; the first live sample is `N/A`.

## I/O Stats

| Field | Description | Source |
|-------|-------------|--------|
| **rchar/wchar** | Syscall bytes | `io` rchar/wchar |
| **syscr/syscw** | Syscall counts | `io` syscr/syscw |
| **read_bytes/write_bytes** | Storage bytes | `io` read_bytes/write_bytes |
| **cancelled_write_bytes** | Truncated bytes | `io` cancelled_write_bytes |
| **avg per syscall** | Average payload | rchar/syscr, wchar/syscw |
| **io_intensity** | Total storage traffic | read_bytes + write_bytes |

If `/proc/<pid>/io` is unavailable, output includes the read-error category rather than assuming `CONFIG_TASK_IO_ACCOUNTING` is disabled.

## Network Stats

| Field | Description | Source |
|-------|-------------|--------|
| **sockets_total** | Total socket FDs | `fd/` scan |
| **tcp/udp/unix** | Socket counts by protocol | `/proc/net/*` inode join |
| **rx/tx bytes/packets** | TCP lifetime counters only | `NETLINK_SOCK_DIAG` |
| **tcp_queue_bytes** | Established TCP queue occupancy | `/proc/net/*` |
| **tcp_listen_backlog** | Pending TCP listener connections | `/proc/net/tcp{,6}` receive queue |
| **udp_kernel_memory** | UDP `sk_wmem_alloc`/`sk_rmem_alloc` accounting, not payload bytes | `/proc/net/udp{,6}` |
| **tcp_retransmits** | Lifetime retransmitted segments | `NETLINK_SOCK_DIAG` |
| **drops** | UDP/UDP6 `sk_drops`; `drops_complete` reports field coverage | `/proc/net/udp{,6}` |
| **rate_scope** | Protocol scope for live rates (`TCP socket counters only` or `unavailable`) | `NETLINK_SOCK_DIAG` TCP coverage |
| **top_talkers** | Top TCP sockets by lifetime bytes | Socket counters |
| **net_devices** | Socket interface index, route lookup, or `unknown`; all observed devices retained | `inet_diag_msg.idiag_if`, `/proc/<pid>/net/*_route` |

## Thread Information

Enumerated via `/proc/<pid>/task/`. Each thread shows TID, name, CPU%, state, priority, nice, and CPU affinity.

## Limitations

- ELF-derived regions show `unavailable` when `/proc/<pid>/exe` is unreadable, not ELF, or lacks matching program headers
- Heap only shows the `[heap]` region, not mmap-based allocations
- Lifetime TCP counters require a complete same-network-namespace `NETLINK_SOCK_DIAG` dump; otherwise queue occupancy is shown separately
- TCP listener receive queues are reported as pending connection counts, never added to queue-byte totals
- UDP receive/transmit values are kernel socket-memory allocation counters, not payload throughput; live rates are explicitly TCP-scoped or unavailable
- UDP/UDP6 `drops` are summed only for sockets owned by the target process; missing drop fields make `drops_complete` false
- UDP interface association uses target route-table lookup and is reported as `unknown` when no safe route exists
