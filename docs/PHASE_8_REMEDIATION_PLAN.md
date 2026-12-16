# Phase 8 — Correctness and Visualization Remediation Plan

Baseline: `rust-userspace-migration` at `3634037` (`fix: complete phase 7 final hardening`).

This plan covers the residual findings from the post-Phase-7 review. It is
self-contained: implement the phases in order, keep each phase independently
reviewable, and do not mark an item fixed without the automated and real-kernel
verification listed below.

## Scope

| ID | Severity | Area | Finding |
|----|----------|------|---------|
| PL-036 | Medium | Network | FD/table read errors silently become an empty socket inventory |
| PL-037 | Medium | Network | Connected-socket interface inference uses the local instead of destination address |
| PL-038 | Medium/Low | Netlink | Completeness ignores which families the target uses; `NLM_F_DUMP_INTR` is ignored |
| PL-039 | Low | Network | `sockets_total` counts FDs while protocol counts use unique inodes |
| PL-040 | Low | Threads | `PRIORITY` shows kernel priority but is documented as nice |
| PL-041 | Low/Performance | ELF | Live mode rereads and reparses the entire executable every second |
| PL-042 | Low | Threads | Hotspot sorting ranks invalid CPU samples using hidden fallback values |
| PL-043 | Low | CPU | `clk_tck()` casts a failed `sysconf` result to a huge `u64` |
| PL-044 | Low | Visualization | Sparklines use per-window min/max normalization with no visible scale |
| PL-045 | Low | Visualization | Memory bars imply an address map and minimum-width bars exaggerate tiny regions |
| PL-046 | Low | Visualization | Network view has no per-socket rates or explicit reason for `N/A` rates |
| PL-047 | Low | Visualization | Thread CPU bars/hotspots need a common scale and clear `N/A` placement |

Out of scope: new kernel dependencies, replacing `/proc` with a daemon, a GUI,
UDP throughput invented from queue memory, and changes to the Rust 1.75 MSRV.

## Execution Rules

1. Add regression tests before or with each fix. Where practical, confirm the
   new test fails against `3634037` before applying the implementation.
2. Keep Phase 8A, 8B, 8C, and 8D as separate commit boundaries. Do not mix
   unrelated refactoring into them.
3. Preserve compatibility of the existing one-shot sections. Where a label must
   change for correctness, update `README.md`, `docs/TECHNICAL.md`, integration
   assertions, and Docker E2E expectations together.
4. Never convert an unavailable measurement into a valid zero. This applies to
   socket inventory, rates, CPU, thread metadata, and visualization gaps.
5. The normal gate after every phase is:

   ```bash
   # If cargo is not already on PATH in the audit environment:
   export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"

   cargo fmt --all -- --check
   cargo clippy --all-targets -- -D warnings
   cargo test --all-targets
   ```

6. During Phase 8D, add PL-036 through PL-047 to `docs/KNOWN_ISSUES.md` with
   evidence and final status. Update `STATUS.md`, `docs/TESTING.md`,
   `docs/TECHNICAL.md`, and the test counts only after the checks pass.

---

## Phase 8A — Network Inventory and Route Correctness

**Issues:** PL-036, PL-037, PL-038, PL-039

### Implementation

#### PL-036: propagate socket inventory failures

- [ ] Change `socket_inodes()` in `src/net.rs` to return a result/status instead
      of silently returning an empty vector when `read_dir()` fails.
- [ ] Change `parse_inet_table()` and `parse_unix_table()` to retain read errors
      instead of returning `Vec::new()` on every failure.
- [ ] Distinguish harmless races from real collection failures:
      `ENOENT` for an FD that disappears between `readdir` and `readlink` may be
      skipped; permission errors and an unreadable FD directory must mark the
      inventory incomplete.
- [ ] Add explicit network collection state to `NetworkBrief`, for example:
      FD-scan completeness, per-table completeness, an overall inventory status,
      and a typed error/reason (`PermissionDenied`, `NotFound`, `InvalidData`,
      `Other`). Avoid error strings as the only source of truth.
- [ ] Treat an FD-scan failure as an unavailable inventory, not zero sockets.
      Set `tcp_counters_complete = false` and suppress network rates when the
      inventory is too incomplete to trust counter coverage.
- [ ] Let unrelated table failures retain their scope. A Unix-table failure
      should not invalidate a fully observed TCP table, but must make Unix counts
      and total inventory partial/unknown.
- [ ] In `src/render.rs` and `src/live.rs`, print `No open sockets` only when
      collection completed successfully and the inventory is genuinely empty.
      Otherwise print a message such as
      `socket inventory: unavailable (permission denied)` or
      `socket inventory: partial (...)`; do not print a confident zero count.
- [ ] Reuse the existing I/O availability pattern where practical rather than
      creating a second unrelated error-rendering convention.

#### PL-037: use destination routing for connected sockets

- [ ] Replace the local-address-only `inferred_interface()` input with a helper
      that chooses the route-lookup address by socket state:
  - connected TCP sockets: use the non-unspecified remote/destination address;
  - listeners and unconnected sockets: use the local/bind address;
  - UDP: use remote only when the socket is connected, otherwise local;
  - keep netlink `idiag_if` as the preferred source and IPv4-mapped IPv6
    normalization intact.
- [ ] If destination route lookup fails for a connected socket, report
      `unknown`; do not silently fall back to an interface that describes a
      different route. Document that `/proc/net/route` remains route-table
      inference and is not a full `RTM_GETROUTE`/policy-routing implementation.

#### PL-038: scope netlink completeness and reject interrupted dumps

- [ ] Add a required-family-aware API such as
      `TcpDiagSnapshot::complete_for(need_ipv4, need_ipv6)`. Derive the required
      families from the target's observed TCP sockets in `src/net.rs`.
- [ ] An IPv6 dump failure must not invalidate rates for a target with only
      IPv4 TCP sockets. A failure for a family the target actually uses must
      still suppress validity for affected sockets.
- [ ] Consider querying only the needed family, but do not let an optimization
      change the per-family error semantics.
- [ ] In the Linux netlink receive loop, inspect every `response.header.flags`
      for `NLM_F_DUMP_INTR`. Return an explicit interrupted/incomplete result
      (or retry and then return that result); never pass an interrupted dump to
      `finish_dump()` as complete.
- [ ] Keep existing timeout, overrun, malformed-message, and nonzero
      `NLMSG_DONE` handling.

#### PL-039: distinguish unique sockets from socket FDs

- [ ] Make `NetworkBrief.sockets_total` mean unique socket inodes, matching the
      meaning of `tcp_count`, `udp_count`, and `unix_count`.
- [ ] Add `socket_fds` for the number of FD entries. Increment it before inode
      deduplication and `sockets_total` from the deduplicated set.
- [ ] Keep the existing human-readable first line stable for the common
      one-FD-per-socket case, and add an explicit FD line, e.g.:

      ```text
      sockets_total: 1 (tcp: 1, udp: 0, unix: 0)
      socket_fds: 2
      ```

- [ ] Update `docs/TECHNICAL.md:94`, README output notes, and any fixtures or
      assertions that describe the field as total FDs.

### Automated Verification

- [ ] Add `net::tests` coverage for:
  - missing FD directory: inventory incomplete with a typed error, not
    `sockets_total == 0` presented as a complete empty result;
  - FD path is a regular file: collection error, not panic or empty success;
  - permission-error mapping with a directly injected `io::Error`; do not rely
    on `chmod(000)` because tests may run as root;
  - an FD that vanishes (`ENOENT`) is ignored without invalidating an otherwise
    complete scan;
  - missing/unreadable protocol table: affected coverage is false while
    unrelated successfully parsed tables remain usable;
  - duplicated FD symlinks to one inode: `sockets_total == 1`, `socket_fds == 2`,
    and the protocol count is one;
  - connected TCP fixture: local address resolves to `eth1`, remote resolves to
    the default route on `eth0`, and `net_devices` contains `eth0`;
  - listener fixture with the same local address: `net_devices` still uses the
    local route;
  - unconnected UDP local route and connected UDP remote route;
  - IPv4-mapped IPv6 connected peer keeps IPv4 route behavior.
- [ ] Add `netlink::tests` coverage for:
  - IPv4 required + IPv6 failure => `complete_for(true, false)` is true;
  - IPv4 and IPv6 required + one failure => false;
  - IPv6-only target is unaffected by an IPv4 failure;
  - a helper that validates dump flags accepts zero/`NLM_F_DUMP` and rejects
    `NLM_F_DUMP_INTR` with an interrupted/incomplete error.
- [ ] Add integration tests asserting:
  - incomplete inventory prints `unavailable`/`partial` and not
    `No open sockets`;
  - relevant rate/completeness fields are false or `N/A`, never a valid zero;
  - duplicate FD output distinguishes unique sockets from `socket_fds`;
  - the normal fake-proc case still prints the original one-line socket summary.

### Real-Kernel Verification

- [ ] As a non-root user, run `target/release/proclens 1`. Reading PID 1's FD
      directory must produce an explicit unavailable/partial socket inventory,
      not `sockets_total: 0`, `tcp_counters_complete: true`, or
      `No open sockets`.
- [ ] Create a listening socket and duplicate its FD with `dup()` (a small
      Python/C helper is sufficient). Verify unique count is one, FD count is
      two, and TCP statistics are not doubled.
- [ ] On a multi-homed, VPN, or network-namespace setup, create a connected
      socket whose local-address route and remote-destination route differ.
      Compare the chosen device with `ip route get <remote>`. If full policy
      routing parity is required, record the `RTM_GETROUTE` follow-up rather than
      claiming the route-table fallback handles it.
- [ ] Generate TCP traffic and compare per-socket lifetime values against
      `ss -tinp`; also compare listener backlog with `ss -ltn`.

### Exit Criteria

- [ ] No error path in the network section can present missing data as a valid
      empty inventory or valid zero rate.
- [ ] All automated tests above, the normal phase gate, and integration tests
      pass. No regression in existing IPv6, Unix socket, UDP drop, or backlog
      behavior.

---

## Phase 8B — CPU, Thread, Priority, and ELF Cache Correctness

**Issues:** PL-040, PL-041, PL-042, PL-043

### Implementation

#### PL-040: make priority semantics explicit

- [ ] Keep the raw `/proc/<pid>/task/<tid>/stat` priority in `ThreadInfo`; do
      not derive it by adding/subtracting a constant.
- [ ] Rename the displayed `PRIORITY` column to `KPRIO` (or an equally explicit
      kernel-priority label) in both `src/render.rs` and `src/live.rs`.
      Preserve the separate `NICE` column as the nice-value source.
- [ ] Update `README.md:310` and `docs/TECHNICAL.md` to explain that normal
      threads commonly show kernel priority `nice + 20`, so nice 0 normally
      appears as kernel priority 20.
- [ ] Do not attempt to special-case real-time policies without parsing the
      scheduling policy; the raw value must remain diagnostic.

#### PL-041: cache static ELF parsing, not process-specific load bias

- [ ] Split `src/elf.rs` parsing into:
  1. a small owned static executable description (ELF type, relevant load
     segments/section virtual ranges, BSS presence/range);
  2. a layout step that combines that static description with the **current**
     maps and executable path.
- [ ] Cache only the static description, not the whole executable bytes. Use a
      cache owned by `Sampler` for live captures; one-shot capture still needs
      only one parse.
- [ ] Key the cache by process identity plus executable file identity
      (`st_dev`, `st_ino`, size, and mtime or equivalent). PID/start-time alone
      is insufficient because `execve()` can replace the executable while
      preserving the process start time.
- [ ] Recompute load bias from current maps on every capture. Re-exec with the
      same file can change ASLR placement even when the file identity is equal.
- [ ] Invalidate/reload on metadata failure or identity change; failure to stat
      or read must produce the existing `unavailable` layout, not stale data.
- [ ] Add an injectable parser/read counter or equivalent test seam so a test
      can prove two identical captures read/parse the file once. Do not add a
      timing-only unit test.

#### PL-042: sort invalid hotspot CPU values last

- [ ] Extract a small hotspot-sorting helper in `src/live.rs`.
- [ ] Sort valid CPU samples first by descending CPU. If both samples are valid,
      use TID as a deterministic tie-break. If either is invalid, valid comes
      first; when both are invalid, use TID and never compare their fallback
      values.
- [ ] Keep the full Threads view in deterministic TID order unless a separate
      sort mode is intentionally added.

#### PL-043: handle `sysconf(_SC_CLK_TCK)` failure

- [ ] Add a pure helper, for example `normalize_clk_tck(raw: libc::c_long)`.
      Accept only values `> 0` that fit in `u64`; otherwise use an explicit
      fallback (100 is the Linux USER_HZ convention) rather than casting `-1`.
- [ ] Keep callers' `.max(1)` guards. Document the fallback and test `-1`, `0`,
      and a normal value such as `100`.

### Automated Verification

- [ ] `procfs::tests`:
  - `normalize_clk_tck(-1)` and `normalize_clk_tck(0)` never return a huge value
    and match the documented fallback;
  - a positive value is preserved.
- [ ] `elf::tests`:
  - two captures with identical identity call the file loader/parser once;
  - two different map load biases produce correctly relocated layouts from the
    cached static description;
  - changed file identity invalidates the cache;
  - a same-identity process-exec scenario with changed maps never reuses stale
    absolute addresses;
  - existing multi-`PT_LOAD`, section-name, BSS, and escaped-path tests remain
    green.
- [ ] `collector::tests`:
  - a sampler resets its executable cache when process identity changes;
  - one-shot capture does not depend on sampler cache state.
- [ ] `live::tests`:
  - an invalid thread with `cpu_permyriad = u64::MAX` sorts after valid threads;
  - valid values remain descending;
  - all-invalid input is ordered by TID, not fallback values;
  - ties are deterministic.
- [ ] Integration:
  - thread output contains `KPRIO` and `NICE`; a fake nice-0 thread shows
    kernel priority 20 and nice 0;
  - existing fallback-thread output still shows `N/A`, not fabricated priority.

### Real-Kernel Verification

- [ ] Run `nice -n 5 sleep 60`, compare ProcLens `KPRIO` to field 18 of
      `/proc/<pid>/task/<tid>/stat`, and compare `NICE` to `ps -o ni=`. Repeat
      for a negative nice value if permitted.
- [ ] Run a live session against a large executable (the audit used an
      approximately 185 MB binary). After warm-up, verify that `/proc/<pid>/exe`
      is not reopened/reread every second; use `strace` where available or the
      parser/read counter test. Record CPU/RSS before and after the change.
- [ ] Run a helper that `execve()`s a different executable without changing
      PID, then confirm the next layout corresponds to the new file. Re-exec the
      same PIE and confirm load bias is recalculated.
- [ ] Compare a real process's code/data/BSS values against `readelf -SW` and
      `readelf -lW`; they must still match after caching.

### Exit Criteria

- [ ] Invalid CPU cannot outrank valid CPU in hotspots.
- [ ] Kernel priority and nice are unambiguous in output and documentation.
- [ ] Live ELF parsing is demonstrably cached while ASLR/exec changes remain
      correct.
- [ ] All targeted tests and the normal phase gate pass.

---

## Phase 8C — Sparkline and Visualization Improvements

**Issues:** PL-044, PL-045, PL-046, PL-047

This phase depends on the Phase 8A network validity/error state. Keep TCP rate
scope explicit; do not use these UI changes to imply that queue occupancy or UDP
kernel memory is throughput.

### Implementation

#### PL-044: zero-based, explicitly scaled sparklines

- [ ] Replace the current min/max normalization in
      `render_optional_sparkline()` with one canonical scaled implementation,
      e.g. `render_optional_sparkline_scaled(values, ceiling)`.
- [ ] Preserve `None` as a middle-dot gap and exclude it from scale
      calculations. Preserve empty input and all-invalid behavior.
- [ ] Use a zero baseline for every metric. Never subtract the window minimum.
      Use an explicit ceiling:
  - CPU: 100% (`10_000` permyriad) when all values fit; otherwise round up to
    the next whole 100% so multi-core processes are not clipped.
  - RSS/bytes/rates: a deterministic "headroom" ceiling strictly greater than
    the observed maximum when possible, such as the next power of two with
    saturation; zero-only data gets a small nonzero unit scale.
- [ ] Compute byte/rate ceilings from the full retained ring history, not only
      the 32 visible samples, so the scale does not jump merely because an old
      sample leaves the visible window.
- [ ] Render the scale in every overview lane, for example
      `CPU% |...| 12.34% (scale 0..100.00%)` and
      `RSS |...| 904 KB (scale 0..1 MB)`. Keep the current value separate from
      the scale label.
- [ ] Use overflow-safe `u128` arithmetic. Preserve a visible non-zero glyph
      for a nonzero value while ensuring a value equal to the ceiling reaches
      `█` and zero reaches ` `.
- [ ] Keep a compatibility wrapper only if it delegates to the same scaled
      implementation; there must not be two normalization algorithms.

#### PL-045: memory visualization is a size chart, not an address map

- [ ] Rename the section to
      `Memory Region Sizes (relative; not an address map):`.
- [ ] Remove or explicitly qualify the `Low:`/`High:` visualization labels.
      The per-region address table above remains the source of exact addresses.
- [ ] Add an explanatory line stating that bars are normalized to the sum of
      available region sizes; unmapped gaps and regions without exact bounds
      are omitted.
- [ ] Pass the known total into region rendering and show exact bytes plus
      percentage for each region. Retain one cell as a visibility marker for a
      nonzero region, but make the numeric size/percentage authoritative.
- [ ] Keep saturating arithmetic for the total and handle `u64::MAX` inputs
      without overflow or panic.

#### PL-046: per-socket rates and explicit N/A reasons

- [ ] Extend per-socket sampled state with RX B/s, TX B/s, retransmits/s,
      validity, and a typed reason. Extend `CounterSample` to retain the
      previous `tcp_retransmits` counter.
- [ ] Compute per-socket rates from consecutive samples of the same inode using
      monotonic elapsed time. Reject counter resets and require two samples.
- [ ] Reuse the same completeness/membership policy as aggregate rates. If a
      socket set changes, a dump is incomplete, or netlink is unavailable, do
      not show a partial per-socket number as if it were complete.
- [ ] In one-shot mode, per-socket rates must be explicitly `N/A` (for example
      `needs two live samples`); one-shot lifetime counters remain valid.
- [ ] Render per-socket rates on a separate line from lifetime counters, e.g.
      `Rates: RX=.../s TX=.../s retransmits=.../s`, or
      `Rates: N/A (<reason>)`.
- [ ] Improve overview network labels so `N/A` has a short reason such as
      `first sample`, `no TCP lifetime counters`, `socket set changed`,
      `TCP counters incomplete`, or the Phase 8A inventory error.
- [ ] Do not fabricate UDP rates from UDP socket-memory fields.

#### PL-047: common-scale thread CPU bars

- [ ] Add a shared renderer used by both the full Threads view and live
      hotspots, with a CPU ceiling computed from all displayed threads:
      100% for values up to 100%, otherwise the next whole 100%.
- [ ] Render valid CPU bars on that common scale with a visible
      `scale 0..N%` label. Invalid values render `N/A` without a bar.
- [ ] Hotspots use the Phase 8B valid-first ordering. The full Threads view
      retains deterministic TID order unless a future sort mode is added.
- [ ] Ensure bar rendering is terminal-safe, works with `NO_COLOR`, and does
      not rely on color to distinguish valid from invalid data.

### Automated Verification

- [ ] `util::tests` for scaled sparklines:
  - empty input is empty; all-`None` input is all gaps;
  - zero with any ceiling is ` `;
  - a value at the ceiling is `█`;
  - `render_optional_sparkline_scaled(&[Some(5), Some(5), None], 10)` is
    exactly `▄▄·` under the chosen floor/eight-level formula;
  - a constant nonzero series is not automatically all `█`;
  - a `None` point does not affect the ceiling and remains visible as `·`;
  - `u64::MAX` values do not overflow.
- [ ] Scale-selection tests:
  - CPU ceiling: 9,966 -> 10,000; 10,000 -> 10,000; 10,001 -> 20,000;
    39,834 -> 40,000;
  - byte/rate ceiling is zero-safe, strictly above ordinary observed maxima,
    and saturates at `u64::MAX`;
  - an old large sample just outside the 32-point visible window still
    influences the full-history ceiling;
  - live output includes the scale label for every lane.
- [ ] Memory visualization tests:
  - output contains the relative-size/not-an-address-map note;
  - each region includes exact bytes and percentage;
  - a tiny nonzero region keeps the visibility marker but reports a very small
    percentage;
  - a large `u64::MAX` total does not panic or wrap;
  - no unqualified `Low:`/`High:` address-map implication remains.
- [ ] `collector::tests` for per-socket rates:
  - first sample is invalid with a first-sample reason;
  - second stable sample gives the expected RX/TX/retransmits per second;
  - counter reset is invalid, not zero;
  - new/removed socket membership invalidates the affected/whole scope as
    designed;
  - queue/UDP/unavailable sources never get numeric rates.
- [ ] `render`/integration tests:
  - per-socket lifetime and rate lines are distinct;
  - one-shot output says rates need live samples;
  - fake netlink-unavailable output shows a reason, not a valid `0 B/s`;
  - thread bars use the same ceiling for all rows and invalid rows say `N/A`;
  - hotspot `N/A` rows are below valid rows while full thread output retains
    deterministic TID ordering.
- [ ] PTY tests:
  - the first overview frame has `N/A` values/reasons and middle-dot gaps;
  - a stable non-zero RSS series does not become an unlabeled all-`█` line;
  - scale labels survive terminal redraw and `NO_COLOR=1`;
  - existing redirection, signal, prompt, and history tests remain green.

### Real-Kernel Verification

- [ ] Run live overview against an idle `sleep` process and verify RSS remains
      visually near a stable height with an explicit ceiling; it must not look
      like a full-scale value merely because the window minimum equals its
      current value.
- [ ] Run a CPU-bound multi-threaded process and verify the CPU scale expands
      to the next whole 100%, bars use one common scale, and the hotspot order
      matches `ps -L`/`top -H` samples within sampling tolerance.
- [ ] Generate TCP traffic, compare per-socket rates qualitatively with
      `ss -tinp` counter movement, and verify a counter/socket membership change
      produces a reason instead of a misleading zero.
- [ ] Inspect a binary with tiny BSS/data regions. Confirm exact bytes and
      percentages are visible and the bars are labeled as relative sizes.

### Exit Criteria

- [ ] No chart can be interpreted as full-scale merely because its input is
      constant and nonzero.
- [ ] All `N/A` network/thread visualizations explain whether the issue is
      sampling, coverage, inventory, or unsupported scope.
- [ ] One-shot lifetime values remain correct and distinct from live rates.
- [ ] All targeted tests, PTY tests, and the normal phase gate pass.

---

## Phase 8D — Full Verification and Release Readiness

### Documentation and Status

- [ ] Add PL-036 through PL-047 details, implementation notes, and evidence to
      `docs/KNOWN_ISSUES.md`; mark each fixed only after its checks pass.
- [ ] Update `STATUS.md` with the new phase status and fresh test counts.
- [ ] Update `docs/TECHNICAL.md` for network availability, `sockets_total` vs
      `socket_fds`, destination-based route inference, family-scoped netlink
      completeness, kernel-priority naming, ELF caching, and chart scales.
- [ ] Update `README.md` output notes, especially priority semantics and the
      memory visualization wording.
- [ ] Update `docs/TESTING.md` with the new unit/integration/PTY coverage and
      the real-kernel commands below.
- [ ] Review the diff for accidental changes to stale phase notes, generated
      files, target artifacts, or unrelated formatting.

### Complete Automated Gate

Run from a clean checkout of the completed branch:

```bash
export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"

cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --release --all-targets
cargo +1.75.0 test --all-targets

# Repeat the process/PTY-sensitive suites to catch flakes.
for run in $(seq 1 20); do
    cargo test --test integration --quiet || exit 1
    cargo test --test pty_live --quiet || exit 1
done

cargo audit
cargo bench --bench snapshot
./e2e.sh
docker build -f Dockerfile.e2e -t proclens-e2e:local .
```

If Docker Hub/TLS is intercepted, use the existing `PROCLENS_CA_BUNDLE`
mechanism documented in `docs/TESTING.md`. The only acceptable `cargo audit`
finding is the pre-existing `paste` unmaintained warning; any new advisory is a
release blocker.

### Required Real-Kernel Regression Matrix

Repeat all of these on the final binary, not only under `cargo test`:

1. **PID 1 permissions:** non-root `proclens 1` reports an unavailable/partial
   socket inventory and invalid network rates; it must not report a complete
   zero-socket/complete-counter result.
2. **TCP counters:** real TCP traffic values match `ss -tinp` lifetime counters;
   listener backlog matches `ss -ltn` pending connections.
3. **UDP/Unix:** UDP drop and socket-memory values remain distinct and match
   `/proc/net/udp{,6}` or `ss -u -a -m`; Unix listener state and non-UTF-8 paths
   remain visible.
4. **Duplicate FDs:** one socket referenced by two FDs yields one unique socket,
   two FDs, and no doubled TCP counters.
5. **Connected route:** on the multi-homed/VPN/netns reproduction, the selected
   device agrees with the actual destination route; `unknown` is used when it
   cannot be established.
6. **Netlink failure injection:** the automated tests show family-scoped
   completeness and rejection of `NLM_F_DUMP_INTR`; normal real-kernel netlink
   counters remain complete for IPv4 and IPv6 TCP.
7. **CPU/priority:** one-shot process CPU matches an independent lifetime
   calculation from `/proc/stat` and `/proc/uptime`; live sampled CPU responds
   to load; `KPRIO` matches raw thread stat and `NICE` matches `ps -o ni=`.
8. **ELF cache/exec:** repeated live captures avoid rereading the executable;
   replacing the executable and re-exec with changed ASLR layout updates code,
   data, BSS, and ELF base correctly; values match `readelf`.
9. **Sparklines:** constant nonzero RSS is not rendered as an unlabeled full
   scale; gaps remain `·`; scales are printed; CPU/byte/rate values match their
   numeric labels.
10. **Memory chart:** exact region bytes/percentages are present, no address-map
    implication remains, and tiny regions are not misrepresented as large.
11. **Per-socket network/thread UI:** stable TCP rates use elapsed time, invalid
    samples display reasons, thread hotspot `N/A` is last, and all bars share a
    documented scale.
12. **Existing terminal behavior:** redirected live mode exits after one
    snapshot, signals restore termios, type-ahead is consumed, and cancelled PID
    changes preserve history.

## Definition of Done

- [ ] PL-036 through PL-047 are implemented or explicitly documented as an
      accepted residual limitation; no item is silently dropped.
- [ ] Stable, release, and MSRV 1.75 tests pass; fmt and clippy `-D warnings`
      are clean.
- [ ] Twenty repeated integration and PTY runs pass without flakes.
- [ ] Benchmark remains within the project's `<20 ms` capture target and the
      ELF cache improvement is demonstrated independently of timing flakiness.
- [ ] Docker E2E passes and the real-kernel matrix above has been executed.
- [ ] `README.md`, `STATUS.md`, `docs/TECHNICAL.md`, `docs/TESTING.md`, and
      `docs/KNOWN_ISSUES.md` agree with the code and with each other.
- [ ] A fresh independent review finds no remaining false-zero, misleading
      validity, stale-cache, or unlabeled-scale issue in the changed paths.
