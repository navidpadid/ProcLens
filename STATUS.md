# ProcLens — Migration Status

Last updated: 2026-12-14
Branch: `rust-userspace-migration`

## Current State

The pure userspace Rust migration is functionally complete and validated.
The kernel module, C CLI, C tests, Kbuild, QEMU harness, and devcontainer are
removed. The Rust binary builds, all tests pass, clippy is clean with
`-D warnings`, `cargo audit` is clean, and Docker E2E passes on real Linux.
Post-migration accuracy gaps are tracked in `docs/KNOWN_ISSUES.md`; the passing
test suite does not yet validate numeric correctness.

## Completed

- [x] Kernel module and C sources removed
- [x] Procfs collectors: status, stat, maps, io, cmdline, task, fd, net
- [x] Network collector (`src/net.rs`): fd inode → `/proc/net/*` join,
      family/type/state/addresses, protocol counts, queue bytes, net_devices,
      top_talkers
- [x] NETLINK_SOCK_DIAG (`src/netlink.rs`): lifetime TCP bytes/packets/
      retransmits with procfs queue fallback
- [x] ELF parser (`src/elf.rs`): exact `.bss` bounds via `goblin` with maps
      fallback and PIE load-bias handling
- [x] Memory pressure, memory layout + visualization, I/O stats, threads
- [x] Live dashboard: raw mode, 120-entry ring, 1s refresh, views 1-5,
      PID switch, history browse, follow, 32-sample sparklines, overview
- [x] Terminal hardening: Drop guard, Ctrl+C modifier, q/Esc quit,
      capture-error display, non-TTY fallback
- [x] Version plumbing: `build.rs` injects `PROCLENS_VERSION`
- [x] Release pipeline: binary-only `proclens-vX.Y.Z-linux.tar.gz` with
      userspace install/uninstall scripts
- [x] Devbox, Makefile shim, Docker E2E with optional corporate CA bundle
- [x] CI: build, fmt, clippy `-D warnings`, test, cargo-audit, Docker E2E
- [x] Tests: 16 unit + 4 integration + 14 Docker E2E assertions
- [x] Benchmark: `capture_snapshot` ~0.54ms (target <20ms)
- [x] Docs: README, TECHNICAL, TESTING, CODE_QUALITY, SCRIPTS, RELEASE,
      copilot-instructions, update-docs-agent

## Next Steps

1. **Address tracked accuracy gaps** — work through
   `docs/KNOWN_ISSUES.md`, starting with CPU sampling, IPv6 decoding, network
   metric semantics, and memory-layout identification.
2. **Merge to `main`** — open a PR from `rust-userspace-migration`, review,
   and merge.
3. **Cut the first userspace release** — apply a `release:minor` label (or
   manual dispatch) to produce `proclens-vX.Y.Z-linux.tar.gz`.
4. **Release dry-run** — local packaging script validation is complete;
   optionally push a scratch tag and exercise workflow dispatch before the
   first real release.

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