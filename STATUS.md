# ProcLens — Migration Status

Last updated: 2026-12-19
Branch: `rust-userspace-migration`

## Current State

The pure userspace Rust migration is functionally complete and validated.
The kernel module, C CLI, C tests, Kbuild, QEMU harness, and devcontainer are
removed. The Rust binary builds, all tests pass, clippy is clean with
`-D warnings`, `cargo audit` has only the pre-existing `paste` warning, and
Docker E2E passes on real Linux.
Post-migration accuracy gaps are tracked in `docs/KNOWN_ISSUES.md`. Phase 1
numeric-correctness, Phase 2 robustness, and Phase 3 final hardening work are
implemented. Phase 4 of the post-audit remediation plan is complete: live-mode
PID reuse, redirected-PTY behavior, invalid chart samples, signal cleanup, and
prompt/history state transitions are fixed and verified. Phase 5 network
accuracy is also complete: UDP drops/rate scope, Unix byte parsing and listener
state, queue/backlog/kernel-memory separation, partial netlink coverage,
mapped IPv4 classification, and device-list truncation are fixed. Phase 6 and
Phase 7 robustness/final-review work is complete. The independent audit found
34 additional issues (`PL-014` through `PL-047`); all are now fixed. Phase 8
completes the residual network validity, CPU/priority/ELF-cache, and
visualization work, including explicit rate/inventory reasons, zero-based
full-history chart scales, relative memory-size bars, and common-scale thread
bars. No open High, Medium, or unaddressed Low issues remain.

## Completed

- [x] Kernel module and C sources removed
- [x] Procfs collectors: status, stat, maps, io, cmdline, task, fd, net
- [x] Network collector (`src/net.rs`): fd inode → `/proc/net/*` join,
      family/type/state/addresses, protocol counts, TCP queues/backlog, UDP
      kernel memory and drops, inode-deduplicated lifetime TCP counters,
      net_devices, and top_talkers
- [x] NETLINK_SOCK_DIAG (`src/netlink.rs`): lifetime TCP bytes/packets/
      retransmits with explicit timeout/error handling, same-netns validation,
      per-family partial coverage, and interface indices
- [x] ELF parser (`src/elf.rs`): `.text`/`.data` section bounds with
      executable/writable `PT_LOAD` fallback, load bias from `PT_LOAD` headers,
      and exact `.bss` bounds via `goblin`
- [x] Memory pressure, memory layout + visualization, I/O stats, threads
- [x] Live dashboard: raw mode, 120-entry ring, 1s refresh, views 1-5,
      PID switch, history browse, follow, 32-sample sparklines, overview
- [x] Terminal hardening: Drop guard, Ctrl+C modifier, q/Esc quit,
      capture-error display, non-TTY fallback, control-byte escaping,
      `/dev/tty` output repair, and broken-pipe handling
- [x] Phase 4 live correctness: stdin/stdout interactivity, start-time-keyed
      sampler identity, validity-aware chart gaps, cleanup-aware signal
      termination, and transactional PID/history transitions
- [x] Phase 5 network accuracy: UDP/UDP6 drops, TCP-scoped rate validity,
      byte-safe Unix socket parsing, listener flags, queue/backlog/kernel-memory
      separation, per-family netlink coverage, mapped IPv4 classification, and
      uncapped observed device names
- [x] Phase 6 robustness: section-aware multi-load ELF ranges, canonical maps
      path identity, stat-based thread-count fallback with validity flags,
      strict stat/IO records, optional uptime propagation, and saturating
      aggregate arithmetic
- [x] Phase 7 final review: fallback CPU validity, real-kernel maps escaping
      (including literal backslashes and trailing carriage returns),
      saturating memory-region totals, and misleading thread CPU footer
- [x] Phase 8 correctness and visualization: scoped network inventory/netlink
      validity, unique-socket versus FD accounting, destination route
      inference, `KPRIO`/`NICE`, cached static ELF descriptions, safe CLK_TCK
      fallback, valid-first hotspots, explicit per-socket rate reasons, and
      zero-based/full-history/common-scale visualizations
- [x] Post-Phase 8 live hardening: one-CPU thread sampling cap for stable bar
      scales, one-cell markers for tiny nonzero CPU bars, buffered synchronized
      alternate-screen frames without full-screen clears, and terminal-height
      clipping with `PgUp`/`PgDn` scrolling
- [x] Interactive picker Phase 0: terminal ownership, synchronized frame
      output, clipping, and viewport scrolling are shared in `src/tui.rs`;
      fixed-header/scrollable-body rendering is ready for the picker
- [x] Interactive picker Phase 1: numeric `/proc` enumeration, validated
      process summaries, and pure picker state for filtering, sorting,
      identity-preserving selection, paging, and CPU-ready row data
- [x] Interactive picker Phase 2: responsive fixed-header picker UI with
      filter/sort/navigation keys, manual fallback, no-argument TTY entry,
      narrow-safe rows, and synchronized resize-safe rendering
- [x] Interactive picker Phase 3: picker-based `0` process switching with
      current-process preselection, manual fallback, cancellation back to
      the dashboard, typeahead draining, and sampler/history resets
- [x] Interactive picker Phase 4: reusable per-process CPU sampling with
      first-sample lifetime fallback, CPU sorting/rates, start-time identity
      handoff, disappeared-process pruning, and a 2,000-process scan fixture
- [x] Interactive picker Phase 5: README, technical/testing guides, and
      status document keys, non-TTY/permission behavior, and process-identity
      handling; stable/release/Rust 1.75, real-kernel, repeated PTY, Docker
      E2E, audit, and benchmark final verification passed
- [x] Startup chooser follow-up: no-argument interactive startup shows the
      welcome banner/release info above live process list, direct PID entry,
      and quit actions, with a compact header on small terminals; process-list
      auto-refresh is 5 seconds with `r` for immediate refresh
- [x] Optional UID column: numeric real UID from `status` `Uid:`, wide-only
      picker rendering with `N/A` for missing/malformed values, and no username
      lookup
- [x] Post-UID correctness Phase 1: picker-pause sampling baselines are reset
      on return, and process snapshots/summaries reject start-time changes
      during collection instead of mixing PID generations
- [x] Post-UID correctness Phase 2: split heap/stack VMAs are aggregated,
      unstable socket inventories are retried or marked partial, unknown
      sockets are counted without fake endpoints, table completeness is scoped
      to observed address families, and status access errors are distinct from
      missing processes
- [x] Post-UID correctness Phase 3: picker preselection survives a failed
      initial scan, chooser/picker clipping uses terminal display cells for
      wide/combining text, and network, ELF, state, and thread-order
      documentation matches the implementation
- [x] Version plumbing: `build.rs` injects `PROCLENS_VERSION`
- [x] Release pipeline: serialized main-only `proclens-vX.Y.Z-linux.tar.gz`
      with verified source, non-overwriting tags/assets, smoke-tested
      installers, and userspace install/uninstall scripts
- [x] Devbox, Makefile shim, Docker E2E with optional corporate CA bundle
- [x] CI: build, fmt, clippy `-D warnings`, test, cargo-audit, Docker E2E
- [x] Tests: 132 unit + 27 integration + 16 PTY + 14 Docker E2E assertions
- [x] Benchmark: `capture_snapshot` ~0.08ms (target <20ms)
- [x] Docs: README, TECHNICAL, TESTING, CODE_QUALITY, SCRIPTS, RELEASE,
      copilot-instructions, update-docs-agent

## Next Steps

1. **Phase 4 — complete (2026-12-15)** — redirected PTY behavior, PID-reuse
   sampler identity, signal cleanup, validity-aware charts, and prompt/history
   transitions are fixed (`PL-014`, `PL-015`, `PL-022`, `PL-023`,
   `PL-025`–`PL-027`). Stable/MSRV tests, clippy, benchmark, and Docker E2E
   passed.
2. **Phase 5 — complete (2026-12-15)** — UDP/UDP6 drops, TCP-scoped rates,
   byte-safe Unix parsing and listener state, queue/backlog/kernel-memory
   separation, per-family netlink coverage, mapped IPv4 classification, and
   uncapped devices are fixed (`PL-016`–`PL-018`, `PL-020`–`PL-021`,
   `PL-028`–`PL-030`).
3. **Phase 6 — complete (2026-12-15)** — multi-load ELF ranges, thread fallback,
   escaped maps paths, strict stat/partial-I/O validation, optional uptime, and
   saturating aggregate arithmetic are fixed (`PL-019`, `PL-024`,
   `PL-031`–`PL-035`). Stable, release, and MSRV suites, clippy, benchmark,
   and Docker E2E passed.
4. **Phase 7 — complete (2026-12-15)** — stable/release/MSRV tests, clippy,
   audit, benchmark, Docker E2E, original audit reproductions, and independent
   review passed. Final review fixes are covered by real-kernel path fixtures
   and 20 repeated parallel integration runs.
5. **Phase 8 — complete (2026-12-15)** — network inventory/route/netlink
   correctness (`PL-036`–`PL-039`), CPU/priority/ELF/cache correctness
   (`PL-040`–`PL-043`), and explicitly scaled/reasoned visualizations
   (`PL-044`–`PL-047`) are fixed and verified.
6. **Interactive process picker — complete (2026-12-17)** — shared TUI,
   process enumeration/state, picker UI, dashboard switching, CPU/identity
   sampling, documentation, and final verification are complete. Stable,
   release, and Rust 1.75 suites pass (104 unit + 19 integration + 15 PTY),
   with startup chooser and 5-second refresh coverage, 20 integration/PTY
   repeats, real-kernel PTY checks, and 14 Docker E2E assertions. Details
   are in `docs/PROCESS_PICKER_PLAN.md`.
7. **Post-UID correctness remediation — complete (2026-12-19)** — picker pause
   baselines and process identity (`PL-048`/`PL-049`), split VMA/network
   coherence/CLI access errors (`PL-050`–`PL-052`, `PL-054`), and picker retry,
   terminal display-cell width, and documentation (`PL-053`, `PL-055`–`PL-060`)
   are fixed. A follow-up three-phase plan tracks the remaining data,
   interactive, and release findings. Phase 1 added conservative socket-family
   completeness, trusted Unix netlink records, and exec-aware snapshots.
   Follow-up Phase 2 now preserves picker data across transient scan failures,
   scrolls the startup chooser to its selection, dispatches live keys by
   kind/modifier, and escapes bidi/format controls in live/terminal output.
   Follow-up Phase 3 now serializes main-only releases, verifies one source SHA
   before building, refuses tag/release collisions and asset overwrites, smokes
   release archives, supports Bash 3.2 E2E, makes Make/devbox checks
   CI-equivalent with unmasked failures, and normalizes one leading `v` from
   version overrides. Current inventory after follow-up Phase 3: 132 unit + 27
   integration + 16 PTY tests.
8. **Cut the first userspace release** — apply a `release:minor` label (or
   manual dispatch) to produce `proclens-vX.Y.Z-linux.tar.gz` after the
   remediation phases are complete.

## Toolchain Notes

- MSRV remains Rust 1.75. The `time` dependency was removed because the
  available `time 0.3.47`/`time-macros 0.2.27` packages require edition2024;
  local time formatting now uses `libc::localtime_r` directly.
- Test/bench dependency versions are locked for Rust 1.75 compatibility:
  `tempfile 3.14.0`, `assert_cmd 2.0.16`, `half 2.4.1`, `rayon 1.10.0`,
  `rayon-core 1.12.1`.
- Do not bump MSRV without updating `Cargo.toml`, `Dockerfile.e2e`,
  `devbox.json`, and this file.

## Validation Commands

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo audit
cargo bench --bench snapshot
./e2e.sh   # Docker; set PROCLENS_CA_BUNDLE behind a TLS proxy
```