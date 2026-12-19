# Testing Guide

## Unit Tests

```bash
cargo test
# or
make unit
```

Tests pure helpers and procfs parsing with fake `/proc` fixtures via `PROCLENS_PROC_DIR`.
Current suite inventory: 132 unit + 27 integration + 16 PTY tests, plus 14 Docker
E2E assertions.

## Manual Testing

```bash
# One-shot with current shell
./target/release/proclens $$

# Startup chooser -> process list/manual PID -> live dashboard
./target/release/proclens

# Chooser shortcuts: 1/p/l process list, 2/i/m PID, 3/q/Esc quit
# Picker shortcuts: / filter, s sort, r refresh, m manual PID, Enter select

# With fake proc for deterministic testing
PROCLENS_PROC_DIR=/tmp/fake_proc ./target/release/proclens 123
```

## E2E Tests (Docker)

```bash
./tests/e2e.sh
```

Builds a Linux image and runs 14 assertions covering one-shot sections, the
multi-threaded helper, missing-PID errors, and help/version. If your network
intercepts TLS, provide a CA bundle:

```bash
PROCLENS_CA_BUNDLE=/path/to/ca-bundle.crt ./tests/e2e.sh
```

## Multi-threaded Test

```bash
make build-multithread
make run-multithread
```

Builds `test_multithread` (Rust helper with 4 threads + TCP/UDP/Unix sockets) and validates output.

## Troubleshooting

### No such process

```
error: no such process: 1234
hint: check PID or try sudo for other users' processes
```

The process may have exited or you lack permission. Try `ps aux | grep <name>`.

### Permission denied

Reading other users' processes may require `sudo`:

```bash
sudo ./target/release/proclens 1
```

### Missing I/O stats

```
[io]
status: unavailable (/proc/<pid>/io not found)
```

The reason reflects the actual read failure: unsupported/empty I/O accounting,
permission denied, missing file, invalid data, or another OS error. On kernels
without task I/O accounting, the file is normally absent or empty.

## Integration Tests

```bash
cargo test --test integration
```

Runs the binary against fake `/proc` fixtures and asserts output anchors, missing-PID
behavior, and `status: unavailable` handling.

## Test Coverage

- `util.rs` — CPU/scale ceilings, zero-based sparklines with explicit ceilings,
  saturating region visualization, exact bytes/percentages, formatting helpers,
  display-cell width/truncation for wide and combining Unicode, and
  `terminal_safe` escaping of C0/C1, bidi/format, zero-width, and tag controls
- `procfs.rs` — status/stat/io/maps parsing, strict truncation rejection,
  numeric process enumeration, process summaries with real-UID parsing,
  exec/identity validation, and `clk_tck` fallback normalization
- `net.rs` — socket inode mapping, stable FD/table observations and retry,
  unknown-socket accounting, conservative unknown-family coverage, cross-table
  inode-collision rejection, newline-forged Unix row rejection, duplicate FD
  accounting, destination/local route selection, address parsing, and protocol counts
- `netlink.rs` — `tcp_info` parsing, family-scoped completeness,
  `NLM_F_DUMP_INTR` rejection, and newline-safe Unix response conversion
- `elf.rs` — synthetic ELF `.bss` extraction, PIE load bias, static-description
  caching, relocation from cached data, and identity invalidation
- `collector.rs` — reusable per-ID CPU sampling, validity-aware
  CPU/IO/network/per-socket rates, fresh-session lifetime-average fallback,
  counter resets, membership changes, family-scoped coverage reasons, split
  heap/stack aggregation, sampling resets, PID/exec-generation validation, and
  ELF cache lifecycle
- `process_picker.rs` — filter/sort/selection reconciliation, start-time
  identity, CPU refresh/pruning, preservation of last-good rows/selection/scroll
  across a failed scan, numeric UID rendering and `N/A` fallback,
  display-cell-safe narrow rendering, preselection retry after a failed initial
  scan, input handling, and a 2,000-process stress fixture
- `chooser.rs` — startup chooser navigation, shortcuts, display-cell-safe narrow
  rendering, small-height selection scrolling, and
  process-list/manual-PID/quit outcomes
- `live.rs` — hotspot ordering, common-scale bars, full-history scale selection,
  event-kind/modifier-aware key classification, and escaped capture errors
- `tests/integration.rs` — end-to-end output anchors via `assert_cmd`, including
  unavailable/unstable inventory, unknown-socket accounting, status-access
  errors, `KPRIO`/`NICE`, relative memory sizes, and rate reasons
- `tests/pty_live.rs` — startup chooser navigation/process-list/manual-PID/cancel
  paths, picker navigation/filter/selection/manual fallback, 5-second automatic
  list refresh, chooser scrolling at 80×6, picker cancellation and `0`
  switching, terminal restore, type-ahead/history behavior, first-frame lifetime
  CPU fallback, scaled overview lanes with middle-dot gaps, synchronized bounded
  frames with resize and `PgUp`/`PgDn` viewport support, and `NO_COLOR=1`
- `tests/release_pipeline.rs` — local tag-collision failure, release archive
  contents/checksum smoke tests, installer `--arch` validation, explicit
  CA-bundle Docker build branches, serialized main-only release workflow
  structure with source-SHA verification gates, one-leading-`v` version
  normalization, and Makefile failure propagation

## Repeated and Real-Kernel Checks

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
bash -n tests/e2e.sh .github/scripts/release/*.sh
cargo test --release --all-targets
cargo +1.75.0 test --all-targets

for run in $(seq 1 20); do
    cargo test --test integration --quiet || exit 1
    cargo test --test pty_live --quiet || exit 1
done
```

For the final real-kernel matrix, run the release binary as a non-root user
against PID 1, a duplicated-FD socket, a nice-adjusted process, a multithreaded
CPU load, and a TCP traffic generator. Compare TCP counters/backlog with
`ss -tinp`/`ss -ltn`, kernel priority with `stat` field 18, nice with
`ps -o ni=`, and ELF layout with `readelf -SW`/`readelf -lW`. On multi-homed or
network-namespace setups compare `net_devices` with `ip route get <remote>`.
Verify repeated live captures do not reread the executable, exec/ASLR changes
refresh the layout, constant RSS keeps an explicit non-full scale, and invalid
rates/hotspots explain their reason with `N/A` last. For the picker, compare
the visible list against `ps -e -o pid,uid,comm,args`, confirm the numeric UID
column (or `N/A`), confirm the first CPU value is a labelled lifetime average
when available and later samples are plausible, check short-lived and
permission-limited processes, and exercise `0` switching plus cancellation.
