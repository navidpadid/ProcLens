# ProcLens — Three-Phase Correctness Remediation Plan

Baseline: `rust-userspace-migration` at `953a5f3`
(`feat: add UID column to process picker`).

This plan covers all findings from the post-UID technical-correctness review.
Implement the phases in order. Each phase must be independently reviewed,
verified, committed, and pushed before starting the next phase. A finding is not
fixed merely because code changed: its regression test and documentation must
also be complete.

## Scope

| ID | Severity | Area | Finding |
|----|----------|------|---------|
| PL-048 | Medium | Live sampling | Time spent in the `0` picker contaminates the first post-picker CPU/network/I/O rates |
| PL-049 | Medium | Process identity | PID reuse during a capture can combine files from two process generations |
| PL-050 | Medium | Memory layout | Only the last split `[heap]` or `[stack]` VMA is retained |
| PL-051 | Medium | Network inventory | FD/table/netlink reads are non-atomic; unknown sockets are invented as `0.0.0.0:0` and omitted from the count breakdown |
| PL-052 | Medium | Network completeness | A missing IPv6 table suppresses valid IPv4-only TCP/UDP metrics |
| PL-053 | Low | Process picker | A transient initial scan failure permanently loses the requested preselection |
| PL-054 | Low | CLI errors | `Path::exists()` reports inaccessible status files as nonexistent processes |
| PL-055 | Low | Terminal UI | Width clipping counts characters instead of terminal display cells |
| PL-056 | Low | Documentation | UDP socket-memory accounting is described as queue occupancy |
| PL-057 | Low | Documentation | TCP socket totals are not explicitly scoped to currently open, inode-deduplicated sockets |
| PL-058 | Low | Documentation | ELF text/data documentation omits the section-preferred/`PT_LOAD`-fallback behavior and BSS source |
| PL-059 | Low | Documentation | `N=Nice` is listed as a Linux `stat` state even though it is not one |
| PL-060 | Low | Documentation | Invalid-sample sorting is described for the full thread list instead of only live hotspots |

Out of scope: replacing procfs with a daemon, adding a kernel dependency,
inventing UDP throughput from kernel socket-memory counters, changing UID
semantics, or changing the Rust 1.75 MSRV.

## Execution Rules

1. Add regression tests with each fix and check they exercise the failure
   mechanism, not just the rendered label.
2. Keep the three phase boundaries in separate commits. Do not mix unrelated
   refactoring into a phase.
3. Never convert unavailable or inconsistent data into valid zeroes. Preserve
   explicit `N/A`, `partial`, and `unavailable` states.
4. Update affected design/status documentation and test counts after the
   corresponding tests pass.
5. Run the normal gate after every phase:

   ```bash
   export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
   cargo fmt --all -- --check
   cargo clippy --all-targets -- -D warnings
   cargo test --all-targets
   ```

6. Complete the phase-specific checks below, commit with the repo's concise
   imperative style, and push using the branch's configured HTTPS credentials.
   Fetch afterward so the local tracking ref is current.
7. After Phase 3, run the complete matrix again: stable, release, and Rust
   1.75 all-target tests; repeated integration and PTY suites; real-`/proc` PTY
   checks; Docker E2E; benchmark; and `cargo audit`.

---

## Phase 1 — Sampling and Process Identity Correctness

**Issues:** PL-048, PL-049

### PL-048: reset live sampling baselines around picker use

- [ ] Add a `Sampler` operation that clears process/CPU/thread/network/I/O
      sampling state and network initialization while retaining the static
      executable cache. Expose it only as widely as needed.
- [ ] When the dashboard `0` picker closes without switching to a new process
      identity (selection of the same identity or cancellation), discard stale
      baselines and schedule an immediate fresh capture. Do not discard the
      visible history.
- [ ] Ensure a freshly selected process already starts with its new sampler and
      does not receive an extra unrelated reset.
- [ ] Keep `last_capture`/forced-capture bookkeeping consistent so the next
      frame is produced from the new baseline rather than waiting out the rest
      of the old interval.
- [ ] Update picker documentation: cancellation preserves visible history, but
      sampling baselines are re-established because the picker paused collection.

Regression coverage:

- [ ] Unit-test that the reset operation removes dynamic baselines while
      retaining the executable cache/identity needed for efficient reuse.
- [ ] Exercise a picker interval in the PTY suite and verify the first
      post-picker sample is treated as a new baseline rather than a rate over
      the picker pause. A short timing-sensitive sleep alone is not sufficient:
      assert the sampler/reset state deterministically where possible.

### PL-049: reject mixed-generation process snapshots

- [ ] In `capture_snapshot_inner`, retain the initial `stat.starttime` and
      re-read `stat` after all component reads. If the start time differs or
      the final stat cannot be read, fail the capture instead of returning a
      snapshot that mixes process generations.
- [ ] Apply equivalent start/end validation to `read_process_summary` so the
      picker cannot combine a new stat/status/cmdline generation.
- [ ] Preserve the existing handoff check (`handoff_matches`) and sampler
      start-time keying; the new validation closes the within-capture race,
      while those checks continue to guard cross-capture transitions.
- [ ] Use an explicit error message that identifies the identity change, and
      keep transient process disappearance as a normal capture failure.

Regression coverage:

- [ ] Add a deterministic test seam or helper that changes the fake stat start
      time between the initial and final reads; assert capture returns an error
      instead of a snapshot.
- [ ] Test `read_process_summary` with an identity change during collection;
      it must return `None`.
- [ ] Retain normal-success coverage proving identical start times pass.

### Phase 1 exit checks

- [ ] Normal fmt/clippy/test gate passes.
- [ ] New identity tests fail logically without end validation (the test hook
      would return a snapshot or summary), and pass with it.
- [ ] Update `STATUS.md`, `docs/TECHNICAL.md`, and affected picker docs/counts.
- [ ] Commit and push Phase 1.

---

## Phase 2 — Procfs, Network, and CLI Error Correctness

**Issues:** PL-050, PL-051, PL-052, PL-054

### PL-050: aggregate split named memory regions

- [ ] Build `[heap]` bounds from the minimum start and maximum end across all
      matching VMAs, not the last entry.
- [ ] Build `[stack]` as the enclosing range across all stack VMAs while
      preserving the existing `stack_start=high`/`stack_end=low` convention.
- [ ] Keep code/data/BSS behavior unchanged.

Regression coverage:

- [ ] Add a fake maps fixture with adjacent and non-adjacent heap VMAs, plus
      split stack VMAs; assert the enclosing bounds include every matching VMA.

### PL-051: make socket inventory coherent and account for every socket

- [ ] Replace fabricated unknown endpoints (`0.0.0.0:0`) with explicit
      `unknown`/empty display values. Keep such FDs in an `OTHER` bucket.
- [ ] Add an `other` protocol count to `NetworkBrief`; complete and partial
      output must make the breakdown add up to unique `sockets_total` without
      double-counting duplicate FDs.
- [ ] Read FD and protocol/netlink data in a stable order. Take a before/after
      inventory fingerprint (FD socket inode set and protocol-table identity
      information); if it changes, retry a bounded number of times, then retain
      the safest result with a new explicit "inventory unstable" state rather
      than claiming completeness.
- [ ] Ensure netlink data belongs to the same observation attempt as the
      procfs tables/FD scan, or mark TCP counters incomplete when it does not.
- [ ] Do not treat an unknown family as failed data; classify common non-IP
      sockets such as `AF_NETLINK` and `AF_PACKET` as `OTHER` where the current
      tables do not provide addresses. Do not invent unsupported addresses.

Regression coverage:

- [ ] Unit-test stable and changing FD sets. The changing fixture must not
      report a complete inventory even if each individual read succeeds.
- [ ] Add an `AF_NETLINK` fixture with the protocol inode present but no
      TCP/UDP/Unix match: assert an `other` count, `sockets_total` consistency,
      and no `0.0.0.0:0` output.
- [ ] Preserve duplicate-FD deduplication and table-error coverage.
- [ ] Integration-test the complete `sockets_total` breakdown and unknown
      endpoint rendering.

### PL-052: scope table completeness to observed address families

- [ ] Track whether the target has observed IPv4/IPv6 TCP sockets and
      IPv4/IPv6 UDP sockets using the successfully collected FD/table join.
- [ ] Make TCP/UDP count and UDP kernel-memory/drop completeness require only
      tables for families actually used by the target. A missing unused IPv6
      table must not suppress valid IPv4-only metrics.
- [ ] Use the same family-scoped flags for the aggregate TCP counter coverage
      reason, consistent with the existing netlink `complete_for` logic.
- [ ] Keep a table failure for a used family, unknown FD coverage, or an
      unstable inventory explicitly incomplete.

Regression coverage:

- [ ] IPv4-only socket + missing `tcp6`/`udp6`: IPv4 queue/counter/UDP data
      remains usable and the overall table error is still reported.
- [ ] IPv6-only socket + missing IPv4 tables: IPv6 data remains usable.
- [ ] Used-family table failure and unknown-family cases remain incomplete.

### PL-054: distinguish inaccessible status files from missing processes

- [ ] Replace `Path::exists()` with `fs::metadata` (or equivalent) error
      handling. `NotFound` retains the existing no-such-process error/hint;
      other errors report failure to access/read the process and preserve the
      underlying OS reason.
- [ ] Avoid implying that `sudo` can fix a genuinely nonexistent PID.

Regression coverage:

- [ ] Keep the missing-PID integration assertion.
- [ ] Add a deterministic non-`NotFound` metadata failure fixture (for example
      an `ENOTDIR` proc-root path), assert it does not print
      `no such process`, and verify the underlying error is visible.

### Phase 2 exit checks

- [ ] Normal fmt/clippy/test gate passes.
- [ ] Network breakdown totals remain internally consistent in complete and
      partial fixtures.
- [ ] Update `README.md`, `STATUS.md`, `docs/TECHNICAL.md`,
      `docs/TESTING.md`, and test counts.
- [ ] Commit and push Phase 2.

---

## Phase 3 — Picker, Terminal Width, and Documentation Correctness

**Issues:** PL-053, PL-055, PL-056 through PL-060

### PL-053: preserve initial picker selection after transient failures

- [ ] Clear `first_refresh` only after a successful scan. A failed scan may
      clear rows/error state, but the requested initial identity must be applied
      by the next successful scan.
- [ ] Preserve identity-aware selection after the retry; do not blindly select
      row zero if the requested identity is genuinely absent.

Regression coverage:

- [ ] Unit-test initial scan failure followed by a successful scan containing
      the requested identity; assert the requested row is selected.
- [ ] Add/adjust a PTY check if needed to prove the retry path is reachable in
      the real event loop without requiring a timing-only assertion.

### PL-055: clip and lay out text by display cells

- [ ] Add a small display-width helper (using an existing dependency only if
      it is already compatible with the locked dependency set/MSRV) or a
      deliberate minimal implementation for wide Unicode scalar values.
- [ ] Use the helper for picker and chooser `fit_width` clipping and ensure
      picker column truncation never exceeds the requested terminal cell width.
- [ ] Preserve control-character escaping before width calculation; the
      escaped ASCII representation, not the raw control byte, determines
      display width.
- [ ] Keep all existing narrow-terminal and synchronized-frame guarantees.

Regression coverage:

- [ ] Unit-test CJK/wide characters and combining sequences where supported;
      each rendered line must fit the requested display-cell width and retain
      valid UTF-8 without splitting an escape sequence.
- [ ] Update existing character-count assertions to display-cell assertions.

### Documentation corrections

- [ ] PL-056: In both README network summaries, describe UDP fields as kernel
      socket-memory accounting (`sk_rmem_alloc`/`sk_wmem_alloc`), not queue
      occupancy; keep TCP queue occupancy separate.
- [ ] PL-057: State that TCP totals cover currently open sockets owned by the
      target and are inode-deduplicated, not every socket the process ever had.
- [ ] PL-058: Document `.text`/`.data` preference with executable/writable
      `PT_LOAD` fallback and `.bss` section bounds via `goblin`.
- [ ] PL-059: Remove `N=Nice` from the state list; retain `K`/`W`/`P` only if
      supported by the current state mapping, and keep nice as a separate
      field.
- [ ] PL-060: Explain that the full thread table stays TID-ordered while only
      the live hotspot list sorts valid CPU values first and invalid samples
      last.

### Phase 3 exit checks

- [ ] Normal fmt/clippy/test gate passes.
- [ ] README statements match behavior observed in fixtures and code.
- [ ] Update `STATUS.md`, `docs/KNOWN_ISSUES.md`, `docs/TECHNICAL.md`,
      `docs/TESTING.md`, and test counts.
- [ ] Commit and push Phase 3.

---

## Final Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] stable `cargo test --all-targets`
- [ ] release `cargo test --release --all-targets`
- [ ] Rust 1.75 `cargo test --all-targets`
- [ ] integration and PTY suites repeated 20 times each without flake
- [ ] real-kernel UID/process-picker PTY check and the new identity/sampling
      regression checks
- [ ] `./e2e.sh` (all Docker E2E assertions)
- [ ] `cargo bench --bench snapshot` against the existing target
- [ ] `cargo audit`; only the previously accepted `paste` warning may remain
- [ ] `git status --short` clean, `git log` shows three phase commits (plus any
      explicitly separated plan commit), and the branch plus tracking ref match
      after push/fetch