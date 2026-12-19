# ProcLens — Three-Phase Correctness Plan

Baseline: `rust-userspace-migration` at `a7178c8`
(`fix: complete picker and documentation correctness`).

This plan covers the ten findings from the latest correctness review. Phases
must be implemented in order. Each phase requires regression coverage, the
normal formatting/lint/test gate, a separate commit, and a push before the next
phase starts. Run the complete verification matrix after Phase 3.

## Scope

| Issue | Phase | Area | Required outcome |
|---|---|---|---|
| 1 | 1 | Network completeness | Unknown sockets conservatively imply every IP family until their table is known |
| 2 | 1 | Unix socket integrity | Untrusted procfs paths cannot forge socket records or replace inode entries |
| 3 | 2 | Process picker | A failed refresh cannot clear rows or move a preserved selection to row zero |
| 4 | 1 | Process identity | Exec-sensitive identity is checked across snapshots and picker summaries |
| 5 | 2 | Live input | Release events and unintended Ctrl/Alt-modified keys do not trigger commands |
| 6 | 2 | Startup chooser | The selected option remains visible in short terminals |
| 7 | 2 | Terminal safety | Every error/text sink escapes controls and bidi/format characters |
| 8 | 3 | Release workflow | Only tested `main` revisions release; tags/releases cannot be silently overwritten |
| 9 | 3 | E2E portability | `e2e.sh` works with Bash 3.2 under `set -u`, including an empty build-arg list |
| 10 | 3 | Build/test tooling | Make targets fail on errors, match CI, and report one normalized version |

Out of scope: a new runtime dependency, a daemon or kernel component, changes
to the Rust 1.75 MSRV, and replacing the existing manual release model.

## Execution rules

1. Add a regression test with every fix and ensure it exercises the failure
   mechanism rather than only a rendered label.
2. Keep phase boundaries in separate commits. Do not mix unrelated refactoring
   into a phase.
3. Never turn unavailable or inconsistent data into valid zeroes. Preserve
   explicit `partial`, `unavailable`, and `N/A` states.
4. Update affected documentation and test inventory after the tests pass.
5. Use the project toolchain through Devbox:

   ```bash
   devbox run -- cargo fmt --all -- --check
   devbox run -- cargo clippy --all-targets -- -D warnings
   devbox run -- cargo test --all-targets
   ```

---

## Phase 1 — Data Integrity and Security

**Issues:** 1, 2, 4

### Issue 1: fail closed for sockets whose family is unknown

Current family flags are derived only from socket inodes found in the loaded
protocol tables. If `tcp6` or `udp6` cannot be read, an affected socket looks
unknown, no IPv6 requirement is recorded, and family-scoped completeness can
incorrectly pass.

Implementation:

- Teach `required_families` to distinguish classified sockets from unmatched
  FD socket inodes.
- When any FD socket inode is absent from the table index, conservatively mark
  all four TCP/UDP IPv4/IPv6 requirements. This may report a failure for an
  unneeded table, but can never hide a failed table that might contain the
  unknown socket.
- Keep the existing logic when every socket is classified, so an IPv4-only
  target remains unaffected by an unused broken IPv6 table.
- Use the same conservative flags for netlink completeness, UDP drop/memory
  completeness, and aggregate coverage.

Regression coverage:

- A mixed-family fixture where an IPv6 socket is present in the FD scan but its
  `tcp6` row cannot be read must not report complete TCP counters.
- Unknown inodes combined with a missing table must make the corresponding
  coverage incomplete.
- An IPv4-only fixture with an unreadable unused `tcp6`/`udp6` pair retains
  valid IPv4 coverage while still reporting the table errors.
- All classified IPv4/IPv6 sockets continue to use the exact family flags.

### Issue 2: use a trusted Unix inventory and reject inode collisions

`/proc/net/unix` exposes the raw path byte sequence. A local process can bind a
pathname containing a newline and a forged record for another socket inode.
The procfs parser then reads the forged line as a real row, and loading Unix
entries last lets it overwrite TCP/UDP entries with the same inode.

Implementation:

- Add a Linux `NETLINK_SOCK_DIAG` Unix dump using `UnixRequest` and
  `UnixResponse`. Request names, peer/queue information, and all supported
  states. Map the response kind, state, inode, and NLA name into `NetEntry`.
- Use netlink Unix data whenever procfs is the real `/proc` on Linux. The
  name is length-delimited by netlink, so newlines cannot create records.
- If the trusted Unix netlink dump is unavailable on real Linux procfs, do not
  fall back to the forgeable procfs table: return a `unix` table error and no
  entries. Retain the procfs parser only for synthetic `PROCLENS_PROC_DIR`
  fixtures, where it is deterministic test input.
- Build the combined index without silent overwrites. Detect duplicate inode
  records within and across protocol tables, mark the affected table as
  invalid, and exclude every colliding record so neither forged nor real data
  is selected by load order.

Regression coverage:

- Unit-test netlink Unix response conversion, including a name containing a
  newline and listener state.
- A synthetic Unix path containing a newline plus a forged TCP inode row must
  not replace the real TCP entry; the collision must be reported.
- Duplicate Unix inode rows must be rejected independently of ordering.
- Missing/short Unix netlink responses produce an error rather than partial
  data.
- Existing synthetic Unix fixture parsing and real E2E Unix discovery continue
  to pass.

### Issue 4: reject exec-generation mixed snapshots

`starttime` identifies a PID generation but does not change across `execve()`.
An exec during collection can combine the old command line with new mappings,
executable data, or thread state.

Implementation:

- Add an exec-sensitive identity from `/proc/<pid>/exe` (device/inode, with a
  deliberate missing-value state) to procfs helpers.
- Capture the executable identity and command line at the start of
  `capture_snapshot_inner_with_probe`. Re-read the final stat, executable
  identity, and command line before accepting the snapshot. Reject a changed
  executable or command line, and retain the existing start-time/PID-reuse
  check and error behavior.
- Apply the same executable/command-line validation to
  `read_process_summary_with_probe` so picker rows cannot mix pre-exec and
  post-exec metadata.
- Missing `/proc/<pid>/exe` access is not by itself a fatal error, but a change
  between present identities is. Document that an exec of the identical image
  with identical argv cannot be distinguished through these procfs fields;
  maps/executable parsing still uses one best-effort snapshot.

Regression coverage:

- A probe replaces the fake `exe` target between reads; capture fails with an
  exec-specific error.
- A probe changes `cmdline`; capture and process-summary validation fail.
- Existing PID-reuse tests continue to fail for start-time changes.
- Identical fake executable/argv data passes.

### Phase 1 exit checks

- Normal fmt/clippy/test gate passes.
- Add targeted integration coverage where a fake proc fixture can exercise the
  full path.
- Update `STATUS.md`, `docs/TECHNICAL.md`, and `docs/TESTING.md`.
- Commit as `fix: harden snapshot and socket integrity`; push.

---

## Phase 2 — Interactive and Terminal Correctness

**Issues:** 3, 5, 6, 7

### Issue 3: retain picker rows and selection on scan failure

`refresh_processes` currently calls `set_rows(Vec::new())` on error. That
clears identity and scroll state; the next successful scan can select row zero
instead of the operator's prior target.

Implementation:

- On scan error, preserve existing rows, CPU data, selection, and scroll state.
  Keep reporting the error and do not clear `first_refresh` before a successful
  scan.
- Initial failures with no rows remain an empty list with manual PID entry
  available.
- Keep successful-scan reconciliation and prune behavior unchanged.

Regression coverage:

- Seed a picker, select a nonzero identity, force a scan error, and assert rows
  and selection are unchanged.
- A later successful scan restores normal refresh behavior.
- Existing first-scan retry/preselection coverage remains green.

### Issue 5: make live key dispatch event-aware

The live loop reduces every key event to `KeyCode`, losing release state and
modifiers. A released `1`, Ctrl-modified shortcut, or Alt-modified key can
therefore trigger actions.

Implementation:

- Classify the complete `KeyEvent` before dispatch.
- Ignore `Release` events; accept normal press/repeat events.
- Preserve Ctrl+C as cancellation. Ignore other Ctrl-modified and Alt-modified
  shortcuts rather than treating them as their unmodified key.
- Keep all existing navigation/view behavior for ordinary keys.

Regression coverage:

- Unit-test the classifier: press/repeat `1` is a command, release `1` is
  ignored, Alt+1 and Ctrl+1 are ignored, and Ctrl+C cancels.
- Add a PTY regression if the existing harness can distinguish modifier/release
  input without relying on timing alone.

### Issue 6: scroll the chooser to its selected option

The chooser always passes scroll zero to `draw_fixed_frame`. At 80×6 the
four-line header leaves one body row plus a status line, so selections 2 and 3
can be invisible.

Implementation:

- Add chooser scroll/page state and a helper that computes body capacity from
  terminal height, header lines, and whether a status row is needed.
- Ensure the selected option is visible before drawing, using the same capacity
  semantics as `tui::draw_fixed_frame`.
- Preserve selection clamping and shortcuts.

Regression coverage:

- At 80×6, selecting options 2 and 3 updates scroll so the selected line is
  within the visible body range.
- At normal height scroll stays zero and all three options render.

### Issue 7: escape all unsafe formatting at every sink

`render_live_frame` emits `capture_error` without `terminal_safe`, unlike the
standalone error view. `terminal_safe` also leaves bidi/format controls such as
U+202E and U+2066 untouched.

Implementation:

- Sanitize the capture error in `render_live_frame`.
- Extend `terminal_safe` to escape Unicode bidi/format controls, including at
  least U+061C, U+200E/U+200F, U+202A..U+202E, U+2066..U+2069, U+FEFF, and
  tag characters. Preserve printable Unicode and existing control escaping.
- Audit adjacent live/picker/chooser sink paths for the same guarantee.

Regression coverage:

- `terminal_safe` escapes bidi overrides/isolates, BOM/zero-width formatting,
  and tag characters; ordinary Unicode remains unchanged.
- Render a live frame with an error containing ESC and U+202E and assert the
  captured output contains escaped representations only.

### Phase 2 exit checks

- Normal fmt/clippy/test gate passes.
- Targeted PTY checks cover live key/modifier behavior where practical.
- Update picker/chooser/live documentation and `docs/TESTING.md`.
- Commit as `fix: harden interactive terminal handling`; push.

---

## Phase 3 — Build and Release Reliability

**Issues:** 8, 9, 10

### Issue 8: make releases main-only, tested, and non-overwriting

A manual dispatch can run from any branch, an existing tag is treated as
success, release jobs are not serialized, and binaries/packages are published
without running tests. A stale or parallel run can therefore replace release
assets.

Implementation:

- Serialize release runs with a repository-wide concurrency group and queue
  rather than cancel an in-progress release.
- Require manual releases to run on `refs/heads/main`; PR releases continue to
  use the merged PR's merge commit on `main`.
- Resolve one source SHA in `prepare_release` and check out that identical SHA
  in verification, binary builds, and publication.
- Add a verification job before binary publication that runs formatting,
  clippy with warnings denied, all-target tests, and Docker E2E.
- Make `create-and-push-tag.sh` fail when the local or remote tag already
  exists; never treat a collision as success.
- Add a publish-time guard against an existing GitHub release, disable asset
  overwriting, and smoke-test the archive contents, checksum, native binary
  `--version`, and installer argument validation before creating the release.

Regression coverage:

- Shell-level test for tag collision failure when a local tag exists.
- Package test confirms a missing `--arch` value fails with a clear message and
  an archive/checksum smoke test succeeds.
- Workflow inspection confirms `main` restriction, concurrency, source-SHA
  propagation, and `verify` as a dependency of publication.

### Issue 9: support Bash 3.2 in `e2e.sh`

An empty array expansion under `set -u` fails on macOS's Bash 3.2.

Implementation:

- Replace the empty-array expansion with an explicit branch:

  ```bash
  if [[ -n "${PROCLENS_CA_BUNDLE:-}" ]]; then
      docker build --build-arg CA_CERT=.ca-bundle.crt -f Dockerfile.e2e -t proclens-e2e .
  else
      docker build -f Dockerfile.e2e -t proclens-e2e .
  fi
  ```

- Preserve CA-bundle cleanup and quoting.

Regression coverage:

- Run `bash -n e2e.sh`.
- Where Bash 3.2 is available, run the script far enough to parse the Docker
  build invocation; otherwise assert the empty-argument path structurally.
- Run the normal Docker E2E suite on Linux.

### Issue 10: make build/test/version behavior truthful and consistent

`make test` masks a failed one-shot run with `|| true`; `make check` omits
formatting, warnings-as-errors, and tests; `run-multithread` also masks failure.
Version strings come from Cargo, raw `git describe`, and a release tag with a
`v` prefix without normalization, and the generated installer's `--arch`
accepts a missing value until `shift` fails opaquely.

Implementation:

- Remove failure-masking `|| true` from `make test` and `run-multithread`.
- Make `make check` run formatting, CI-equivalent clippy, and all-target tests.
  Make `make unit` use `cargo test --all-targets`.
- Normalize a single leading `v` from `PROCLENS_VERSION` in `build.rs`; Cargo
  default, Makefile, and release builds then display the same semantic version
  form. Keep release tags/package names as `vX.Y.Z`.
- Parse installer arguments before the root check so help/argument errors are
  testable unprivileged. Require a nonempty value for `--arch` and reject
  leftover arguments with a clear message.

Regression coverage:

- Makefile targets propagate failure (or a shell-level dry-run/inspection
  check where executing the target would be recursive).
- `build.rs` normalization is covered by a focused test or an integration
  assertion against a versioned build.
- Installer missing `--arch` value fails with the new message; valid `--arch`
  selection still passes archive smoke testing.
- Cargo's default version test remains valid.

### Phase 3 exit checks

- Normal fmt/clippy/test gate passes, including all-target tests.
- Shell syntax checks pass for all release scripts and `e2e.sh`.
- Update `README.md`, `docs/RELEASE.md`, `docs/TESTING.md`, and
  `docs/TECHNICAL.md` as affected.
- Commit as `fix: harden build and release pipeline`; push.

---

## Final verification

After all three pushed phase commits, run and report:

```bash
# Normal gate
devbox run -- cargo fmt --all -- --check
devbox run -- cargo clippy --all-targets -- -D warnings
devbox run -- cargo test --all-targets

# Release-mode and MSRV coverage
devbox run -- cargo test --release --all-targets
devbox run -- cargo +1.75.0 test --all-targets

# Repeated timing-sensitive suites
for run in $(seq 1 20); do
    devbox run -- cargo test --test integration --quiet || exit 1
    devbox run -- cargo test --test pty_live --quiet || exit 1
done

# Shell/package checks
bash -n e2e.sh .github/scripts/release/*.sh

# Build and end-to-end behavior
devbox run -- cargo build --release
./e2e.sh

# Security/maintenance checks available in the environment
devbox run -- cargo audit
devbox run -- cargo bench --no-run
```

If the MSRV toolchain, `cargo-audit`, or Docker is unavailable, record that
specifically rather than treating the check as passing. Finish by confirming
the working tree is clean and the branch matches `origin`.