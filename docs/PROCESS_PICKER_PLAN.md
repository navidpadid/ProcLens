# Interactive Process Picker Plan

Status: complete; Phases 0–5 complete (2026-12-17).

Baseline: `rust-userspace-migration` at `4ba1f14`
(`fix: stabilize live rendering and CPU bars`).

## Progress

| Phase | Status | Verified |
|-------|--------|----------|
| 0 — Shared TUI extraction | Complete (2026-12-17) | fmt, clippy, 82 unit + 19 integration + 6 PTY, 20 PTY repeats |
| 1 — Process enumeration and state | Complete (2026-12-17) | fmt, clippy, 91 unit + 19 integration + 6 PTY, 20 PTY repeats |
| 2 — Picker UI | Complete (2026-12-17) | fmt, clippy, 94 unit + 19 integration + 9 PTY, 20 PTY repeats |
| 3 — Live integration | Complete (2026-12-17) | fmt, clippy, 93 unit + 19 integration + 11 PTY, 20 PTY repeats |
| 4 — CPU and identity polish | Complete (2026-12-17) | fmt, clippy, 97 unit + 19 integration + 11 PTY, 20 PTY repeats, 2,000-process scan |
| 5 — Documentation and final verification | Complete (2026-12-17) | fmt, clippy, stable/release/Rust 1.75 tests (97 unit + 19 integration + 11 PTY), 20 integration/PTY repeats, real-kernel PTY, 14 Docker E2E assertions, audit, benchmark |

## Goal

Replace the interactive no-argument PID prompt with a startup chooser that
can open a built-in process picker or accept a direct PID, then enter the
existing live dashboard. Keep direct PID one-shot operation and non-TTY
behavior unchanged.

## Post-Completion Follow-Up

- Added a no-argument startup chooser with the welcome/release/version/star
  information above live process list, direct PID, and quit actions. Compact
  terminals use a version-only header. Dashboard `0` switching still opens
  the process picker.
- Changed process-list automatic refresh from 1 second to 5 seconds; `r`
  remains the immediate manual refresh.
- Added chooser flow tests, a 5-second auto-refresh PTY test, and a documented
  5-second refresh constant.
- Added the numeric UID column with optional parsing, wide-only rendering, and
  `N/A` fallback. Clarified that resize redraws/re-clips existing rows without
  forcing a process rescan.
- Post-UID correctness follow-up: returning from the `0` picker resets sampling
  baselines without clearing visible history, process captures reject
  mixed-generation stat data, a failed initial scan keeps the requested
  preselection armed for the next successful scan, and chooser/picker clipping
  uses terminal display cells for wide and combining text. Current inventory:
  118 unit, 21 integration, and 15 PTY tests.

The picker must use the existing no-flicker terminal infrastructure, preserve
selection across refreshes, and never turn unreadable or disappearing processes
into a fatal error.

## Non-Goals

- No external `fzf`, `ps`, or other subprocess dependency.
- No process control actions such as kill, renice, or signal.
- No changes to `proclens <PID>` one-shot output.
- No new privileges or attempts to bypass `hidepid`/procfs permissions.
- No mouse support or multi-process selection in the first version.
- No changes to the Rust 1.75 MSRV.

## User Experience

### Entry Points

- `proclens <PID>` remains one-shot inspection.
- `proclens` in an interactive terminal opens the picker instead of the current
  line-oriented PID prompt.
- `proclens` with non-TTY stdin/stdout retains the existing manual PID behavior.
- `m` in the picker opens the existing manual PID prompt.
- `0` in the live dashboard opens the picker with the current process
  preselected. Cancelling returns to the dashboard; cancelling the initial
  picker exits ProcLens.

### Layout

```text
PROC LENS - SELECT PROCESS
Filter: [________________________]  Sort: CPU
  PID       UID   CPU%   RSS      THREADS  COMMAND
> 1234     1000   12.34  128 MB        8  /usr/bin/example --flag
  1250        0    0.00   42 MB        1  sshd: user@pts/0

Up/Down move  PgUp/PgDn page  / filter  s sort  Enter select  Esc cancel
```

The header, filter, and key help stay fixed. Only process rows scroll when the
list exceeds the terminal height. `NO_COLOR` and narrow terminals must remain
usable.

### Keys

| Key | Action |
|-----|--------|
| `Up`/`Down`, `j`/`k` | Move selection |
| `PgUp`/`PgDn` | Move by a viewport page |
| `Home`/`End` | Jump to first/last visible row |
| `/` | Start or edit the filter |
| Printable characters in filter mode | Append to filter |
| `Backspace` | Delete filter character |
| `Enter` | Apply filter, or select the highlighted process |
| `Esc` | Leave filter mode first; then cancel picker |
| `r` | Refresh immediately |
| `s` | Cycle sort: CPU, RSS, PID, name |
| `m` | Open manual PID entry |
| `q` | Quit picker when not editing the filter |

Filter matching is case-insensitive against PID, process name, and command
line. Filtering and sorting always use stable PID ordering as the final
tie-breaker.

## Architecture

### `src/procfs.rs`: Process Enumeration

Add a public summary reader and numeric-directory enumerator, for example
`read_process_ids()` and `read_process_summary(pid)`. Both must use
`config::proc_root()` so `PROCLENS_PROC_DIR` continues to work.

A process summary should contain:

- `pid: u32`
- `start_time_ticks: u64`
- `name: String`
- `cmdline: String`
- `rss_kb: u64`
- `thread_count: u64`
- `uid: Option<u32>` parsed from the real UID in `status` `Uid:`

Enumeration rules:

- Accept only numeric directory names.
- Ignore non-directory entries and malformed records.
- Treat `ENOENT` and other per-process races as harmless skips.
- Keep permission/read failures from aborting the entire scan; retain a skipped
  count for an optional status line.
- Use the `(pid, start_time_ticks)` pair as the process identity.
- Pass all process-controlled text through `util::terminal_safe()` before
  rendering. `read_cmdline()` already handles lossy UTF-8 and NUL replacement.

`Status.uid` holds the first (real) value from `Uid:`. Missing or malformed
values remain `None` and render as `N/A`, never a fabricated zero. Username
lookup through `/etc/passwd` is intentionally not performed.

### `src/tui.rs`: Shared Terminal Session

Move terminal-specific code out of `live.rs` so the picker does not duplicate
or weaken the rendering fixes:

- `TerminalGuard`
- terminal size detection
- synchronized alternate-screen frame output
- line clearing and width-safe rendering
- terminal-height clipping and viewport scrolling

`frame.rs` remains the buffered-output capture mechanism. The picker and
live dashboard must both use the same terminal session and frame writer.

The picker should ideally have a fixed header/filter area and a separately
clipped process-list viewport, rather than scrolling the entire frame.

### `src/process_picker.rs`: State and UI

Keep this module separate from `live.rs`. It owns:

- `ProcessSummary` rows and the filtered/sorted indices.
- Filter text, sort mode, selected identity, and viewport offset.
- Refresh timing and immediate refresh requests.
- Input handling and rendering.
- `PickerOutcome::{Selected(ProcessChoice), ManualPid, Cancelled}`.

`ProcessChoice` must include both PID and start time. Selection is tracked by
identity, not row index. If the selected process disappears, move to the
nearest surviving row deterministically.

Suggested state shape:

```text
PickerState {
    rows: Vec<ProcessSummary>
    filtered: Vec<usize>
    filter: String
    sort: SortMode
    selected: Option<(pid, start_time_ticks)>
    scroll: usize
    page_rows: usize
    skipped_processes: usize
    cpu_tracker: CpuTracker
}
```

Keep filtering, sorting, and selection reconciliation as pure functions with
unit tests. Terminal input and procfs reads should be thin wrappers around that
state.

### `src/live.rs`: Integration

Split the existing no-argument flow into two stages:

1. Choose a process through the picker or manual PID fallback.
2. Run the existing dashboard for the selected PID.

Create the terminal guard once around both stages. Moving from picker to
dashboard must not leave and re-enter the alternate screen.

`0 change PID` should open the picker with the current `(pid, start_time)`
preselected. On selection, reset the sampler, network baselines, history, and
scroll state before starting the new process. Cancelling preserves the visible
history but resets dynamic sampler baselines and forces a fresh capture so the
picker pause is not included in rate intervals.

### `src/main.rs`

Keep direct PID parsing and one-shot behavior unchanged. The interactive
no-argument entry may delegate directly to `live::run_live()`; the picker should
be the default TTY experience rather than a separate command.

## CPU Sampling

CPU is useful in a picker, but the first sample must not be presented as a
rate. Extract the generic sampling operation from `collector::Sampler` into a
small reusable `CpuTracker`:

- It stores per-PID ticks, start time, and `Instant`.
- It returns `Some(permyriad)` only when a compatible previous sample exists.
- It removes entries that disappear from the process list.
- Thread sampling and process-list sampling use the same formula.

Do not reuse a single `Sampler` for the whole process list: `begin_process()`
intentionally resets state when its selected identity changes.

Until two samples exist, show a labelled lifetime average when `/proc/uptime`
is available, otherwise `N/A`. After that, sort CPU-descending by default, with
`N/A` last and PID ascending as the tie-breaker. Other sort modes must remain
deterministic and preserve the selected identity.

## Refresh and Selection Rules

- Scan immediately when the picker opens.
- Refresh process rows every 5 seconds while the picker is active.
- Refresh immediately on `r` or when returning from cancelled manual PID entry.
- Redraw and re-clip existing rows on terminal resize; process data refreshes
  on the next scheduled or manual scan.
- Do not reset filter, sort, or selection on refresh.
- Preserve selection by `(pid, start_time_ticks)`.
- If the selected process exits, choose the nearest row by sorted position,
  then fall back to the first row.
- If no processes remain, show an empty-state message and keep manual PID entry
  available.
- Pause dashboard capture while the picker is open; resume only after a
  selection or cancellation.

## Phases

### Phase 0 — Shared TUI Extraction

Status: complete.

- Add `src/tui.rs` and move terminal-specific code from `live.rs`.
- Keep `frame.rs` responsible for buffered capture.
- Preserve all current alternate-screen, synchronized-update, resize, clipping,
  and `PgUp`/`PgDn` behavior.
- Add a fixed-header/body-viewport abstraction suitable for the picker.

Gate: existing 82 unit, 19 integration, and 6 PTY tests pass; clippy and fmt are
clean; manual 16-row PTY check still emits bounded frames.

### Phase 1 — Process Enumeration and State

Status: complete.

- Add procfs process enumeration and summary parsing.
- Add `ProcessSummary` and pure picker state/filter/sort/reconciliation logic.
- Handle vanished processes, permission failures, empty cmdlines, and malformed
  non-numeric proc entries.
- Add unit tests using isolated temporary proc roots.

Gate: picker state tests pass without a terminal; existing tests remain green.

### Phase 2 — Picker UI

Status: complete. No-argument picker entry and manual fallback were wired
early so the UI could be exercised through PTY tests; Phase 3 still owns
picker-based `0` switching and identity handoff.

- Implement picker rendering with PID, RSS, threads, and command columns.
- Add filter mode, sort controls, selection highlighting, fixed header, and
  viewport scrolling.
- Use `comm` when `cmdline` is empty and sanitize all displayed strings.
- Add `NO_COLOR`, narrow-terminal, and empty-list handling.

Gate: PTY tests can navigate, filter, resize, and cancel; terminal restores to
cooked mode and leaves the alternate screen.

### Phase 3 — Live Integration

Status: complete.

- Make interactive no-argument `proclens` open the picker.
- Connect selection to the existing dashboard with one terminal session.
- Keep direct PID and non-TTY paths unchanged.
- Replace `0 change PID` with picker-based process switching and manual PID
  fallback.
- Reset sampler, history, network baselines, and scroll state on switch.

Gate: PTY tests select a fake PID and reach the dashboard; cancellation from
startup exits and cancellation from `0` returns to the current dashboard.

### Phase 4 — CPU and Identity Polish

Status: complete.

- Extract the reusable `CpuTracker` from collector sampling.
- Add per-process CPU rates, CPU sorting, and stale-entry cleanup.
- Verify selection and handoff use `(pid, start_time_ticks)`.
- Parse the numeric real UID from `status` and show it on wide terminals,
  with `N/A` for missing/malformed values and no username lookup.
- Add stress coverage for large process lists.

Gate: CPU is a labelled lifetime average on the first sample when available,
valid afterward, stable across refreshes, and never fabricated for vanished
processes.

### Phase 5 — Documentation and Final Verification

Status: complete. Stable, release, and Rust 1.75 suites pass; 20 repeated
integration/PTY runs, real-kernel picker handoff/switch/cancel checks, Docker
E2E, fmt, clippy, audit, and benchmark also pass.

- Update `README.md`, `docs/TECHNICAL.md`, `docs/TESTING.md`, and `STATUS.md`.
- Document picker keys, non-TTY behavior, permissions, and identity handling.
- Run fmt, clippy `-D warnings`, stable/release/MSRV tests, repeated PTY tests,
  and the real-kernel checks below.

Gate: all checks pass, the test counts are updated, and no known picker issue
remains open.

## Test Plan

### Unit Tests

- Numeric `/proc` directory filtering ignores files and non-numeric names.
- Vanished and unreadable process entries are skipped.
- Filtering is case-insensitive and matches PID, name, and command.
- Sorting is deterministic for every mode.
- Selection survives refresh and filtering by identity.
- Disappearing selections choose the correct fallback row.
- CPU sampling uses a labelled lifetime average first when available, then valid
  per-second values.
- Terminal text from process data is escaped before display.

### Integration and PTY Tests

- Build a fake proc tree with several PIDs and edge-case records.
- Enter picker from no-argument interactive startup.
- Navigate, filter, sort, page, refresh, and select.
- Verify selection opens the expected dashboard PID.
- Verify `m` manual PID fallback still works.
- Verify `0` switching and `Esc` return behavior.
- Verify terminal restoration and alternate-screen exit on every exit path.
- Verify narrow terminals do not overflow the viewport and header stays
  visible.
- Verify non-TTY/redirected behavior remains free of picker output.
- Add a stress fixture with thousands of process directories.

### Real-Kernel Checks

- Compare the picker list with `ps -e -o pid,comm,args`.
- Select a short-lived process and confirm a clean error/refresh when it exits.
- Confirm permission-limited processes do not abort the list.
- Exercise a multithreaded process, kernel threads, and empty cmdlines.
- Verify CPU ordering against repeated `top`/`ps` observations without treating
  small ordering differences as failures.
- Run on a small terminal and confirm no flicker, wrapping, or cursor artifacts.

## Risks and Mitigations

- **Large `/proc` scans:** keep scanning simple, avoid per-process allocations
  beyond displayed data, and measure a large fixture.
- **PID reuse:** always carry start time and revalidate on handoff.
- **Refresh moving the user's selection:** reconcile by identity, not index.
- **Permission differences:** skip unreadable fields/rows and surface a count;
  never fabricate zeroes.
- **Filter-key ambiguity:** make filter mode explicit and keep `q` available
  only outside filter editing.
- **Renderer regression:** reuse the synchronized TUI layer rather than adding
  a separate clear-screen loop.
- **Scope growth:** ship selection/filtering first; keep user lookup, mouse
  support, and process actions out of the initial implementation.

## Recommended First Slice

The smallest useful deliverable is Phases 0–3 with PID, RSS, threads, and
command columns. It gives users a reliable interactive picker without waiting
for CPU sampling. Phase 4 then adds the most useful sorting metric and identity
polish without changing the established interaction model.