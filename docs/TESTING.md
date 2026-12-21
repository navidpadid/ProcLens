# Testing Guide

## Unit Tests

```bash
make test
```

Tests pure helpers and procfs parsing with fake `/proc` fixtures via `PROCPRISM_PROC_DIR`.
Current suite inventory: 245 unit + 37 integration + 20 PTY + 9
release-pipeline + 3 stress + 1 performance-budget tests, plus 17 Docker E2E
assertions. The PTY count includes the ignored long-running soak test, and the
stress/performance tests are opt-in. PTY lifecycle tests and the real-`/proc`
executable-layout test are gated to Linux; fake-procfs unit and integration tests
remain platform-safe.

## Manual Testing

```bash
# One-shot with current shell
./target/release/procprism $$

# Startup chooser -> process list/manual PID -> live dashboard
./target/release/procprism

# Chooser shortcuts: 1/p/l process list, 2/i/m PID, 3/q/Esc quit
# Picker shortcuts: / filter, s sort, r refresh, m manual PID, Enter select
# Live X-Ray: x toggle advanced mode, then 6 insights, 7 system, 8 files, 9 timeline
# X-Ray palette/help: ':' commands, ? or F1 help, Tab/BackTab screen cycle, x classic

# With fake proc for deterministic testing
PROCPRISM_PROC_DIR=/tmp/fake_proc ./target/release/procprism 123
```

## E2E Tests (Docker)

```bash
make e2e
```

Builds a Linux image and runs 17 assertions covering one-shot sections, the
multi-threaded helper, missing-PID errors, cgroup scope, and help/version. If your network
intercepts TLS, provide a CA bundle:

```bash
PROCPRISM_CA_BUNDLE=/path/to/ca-bundle.crt make e2e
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
sudo ./target/release/procprism 1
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
make test-integration
```

Runs the binary against fake `/proc` fixtures and asserts output anchors, missing-PID
behavior, and `status: unavailable` handling. The one test that inspects a live
`/proc/<pid>/exe` is Linux-only.

## Test Coverage

- `util.rs` — CPU/scale ceilings, multi-row zero-based charts with explicit
  ceilings and invalid-sample gaps, saturating region visualization, exact
  bytes/percentages, formatting helpers, display-cell width/truncation for wide
  and combining Unicode, ASCII fallback that preserves ANSI sequences and
  display cells, and `terminal_safe` escaping of C0/C1, bidi/format,
  zero-width, and tag controls
- `config.rs` — theme parsing/cycling, tolerant config-file values, ASCII
  boolean forms, and environment/config precedence helpers
- `json.rs` — versioned stable section projection and explicit optional/source
  states through integration tests
- `procfs.rs` — status/stat/io/maps parsing, strict truncation rejection,
  numeric process enumeration, process summaries with real-UID parsing,
  exec/identity validation, compact affinity-mask formatting, and `clk_tck`
  fallback normalization
- `net.rs` — socket inode mapping, stable FD/table observations and retry,
  unknown-socket accounting, conservative unknown-family coverage, cross-table
  inode-collision rejection, target-filtered table storage with namespace-wide
  duplicate detection, stable bounded top talkers, newline-forged Unix row
  rejection, duplicate FD accounting, destination/local route selection,
  address parsing, and protocol counts
- `netlink.rs` — `tcp_info` parsing, family-scoped completeness,
  `NLM_F_DUMP_INTR` rejection, and newline-safe Unix response conversion
- `elf.rs` — synthetic ELF `.bss` extraction, PIE load bias, static-description
  caching, relocation from cached data, and identity invalidation
- `collector.rs` — reusable per-ID CPU sampling, validity-aware
  CPU/IO/network/per-socket rates, fresh-session lifetime-average fallback,
  counter resets, membership changes, family-scoped coverage reasons, split
  heap/stack aggregation, sampling resets, PID/exec-generation validation,
  standard versus extended capture, system sampler baselines, and ELF cache
  lifecycle
- `system.rs` — CPU/core, load, memory, vmstat, and PSI parsing plus rate
  validity and unavailable-counter behavior
- `process_extra.rs` — extended status/security parsing, schedstat, smaps
  rollup PSS, cgroups with colon-containing paths, namespace identity, LSM
  context, paths, and malformed/missing data handling
- `fd.rs` — target classification, fdinfo flags/positions, limits and
  utilization, deterministic ordering, missing directories, and the 512-detail
  cap versus full counts
- `insights.rs` — CPU/PSI/memory/FD/network/scheduling heuristics, RSS growth
  thresholds, explicit visibility gaps, health summaries, and timeline events
- `xray.rs` — bounded rendering at 24/48/80/132/180 columns, all four X-Ray
  views, multi-row retained trends with first-row labels, health content,
  baseline identity checks and comparison banners, UTF-8-safe wrapping,
  cursor-aware command editing, table commands, history-workspace/baseline
  selection, theme/ASCII commands, and help/palette rendering
- `process_picker.rs` — filter/sort/selection reconciliation, start-time
  identity, CPU refresh/pruning, preservation of last-good rows/selection/scroll
  across a failed scan, numeric UID rendering and `N/A` fallback,
  display-cell-safe narrow rendering of the process explorer, preselection retry
  after a failed initial scan, input handling, and a 2,000-process stress fixture
- `chooser.rs` — startup chooser navigation, shortcuts, descriptive target
  choices, display-cell-safe narrow rendering, small-height selection scrolling,
  and process-list/manual-PID/quit outcomes
- `live.rs` — hotspot ordering, common-scale bars, full-history scale selection,
  event-kind/modifier-aware key classification, escaped capture errors,
  history/time-cursor preservation across classic and X-Ray navigation,
  split time/freshness status, bidirectional classic-view cycling, and
  section headers that follow the selected UI view before the next capture
- `dashboard.rs` — bounded responsive rendering for every live view, overview
  CPU/network/process context, multi-row metric charts and first-row paired
  labels, explicit unavailable I/O states, semantic thread tables, shared
  network/I/O trend scales, partial network inventory reporting, thread/socket
  sorting and filtering, 128-row pagination, compact detail collapse, and
  section bodies rendered from the selected UI view without waiting for a new
  snapshot
- `ui.rs` — display-cell-aware span truncation, responsive panel borders,
  ANSI/OSC stripping and measurement, metric cards, gauges, badges, notices,
  active-tab preservation at narrow widths, legacy section polishing, and filled
  title/selection bars
- `tests/integration.rs` — end-to-end output anchors via `assert_cmd`, including
  unavailable/unstable inventory, unknown-socket accounting, status-access
  errors, `KPRIO`/`NICE`, relative memory sizes, rate reasons, versioned JSON,
  compact/section filtering, persisted theme/ASCII config, and CLI overrides
- `tests/pty_live.rs` — startup chooser navigation/process-list/manual-PID/cancel
  paths, picker navigation/filter/selection/manual fallback, 5-second automatic
  list refresh, chooser scrolling at 80×6, picker cancellation and `0`
  switching, terminal restore, type-ahead/history behavior, first-frame lifetime
  CPU fallback, scaled overview lanes with middle-dot gaps, synchronized bounded
  frames with resize and `PgUp`/`PgDn` viewport support, X-Ray screens,
  descriptor/system/security data, baseline pinning, command palette, help, and
  `NO_COLOR=1`
- `tests/release_pipeline.rs` — local tag-collision failure, release archive
  contents/checksum smoke tests, source-archive and rendered recipe checksum
  agreement, installer `--arch` validation, explicit CA-bundle Docker build
  branches, correct multi-thread example packaging, serialized main-only
  release workflow structure with source-SHA verification gates,
  package/provenance/SBOM checks, version filtering and Cargo version agreement,
  full-SHA action pins, one-leading-`v` version normalization, and Makefile
  failure propagation
- `tests/stress.rs`, `tests/perf_budget.rs`, and the ignored PTY soak test —
  large descriptor/thread inventories, rapid process exit, repeated-capture
  memory bounds, capture/JSON latency budgets, and long-running live input
  latency/memory checks

## Repeated and Real-Kernel Checks

```bash
make format-check
make lint
make test
make test-assets
make validate-schema
make package-check
bash -n tests/e2e.sh packaging/scripts/render.sh .github/scripts/release/*.sh
make fuzz
make test-release
make test-msrv

for run in $(seq 1 20); do
    make test-integration || exit 1
    make test-pty || exit 1
done

# Opt-in bounded-resource and latency checks:
make stress
make perf-budget
PROCPRISM_SOAK_SECS=20 make soak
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
For X-Ray, compare system CPU/memory/PSI with `/proc/stat`, `/proc/meminfo`,
and `/proc/pressure`, compare PSS with `smaps_rollup`, and verify descriptor
counts/targets/flags against `ls -l /proc/<pid>/fd` and `fdinfo`. Exercise
missing/permission-denied sources, finite/unlimited RLIMIT_NOFILE, baseline
pinning across process changes, command-palette navigation, and scrolling of
long System/Files/Timeline screens. Confirm unavailable sources never turn into
zero-valued healthy findings.
