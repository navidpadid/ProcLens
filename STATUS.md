# ProcLens — Migration Status

Last updated: 2026-12-13
Branch: `rust-userspace-migration`

## Current State

The pure userspace Rust migration is functionally complete and validated.
The kernel module, C CLI, C tests, Kbuild, QEMU harness, and devcontainer are
removed. The Rust binary builds, all tests pass, clippy is clean with
`-D warnings`, `cargo audit` is clean, and Docker E2E passes on real Linux.

## Completed

- [x] Kernel module and C sources removed
- [x] Procfs collectors: status, stat, maps, io, cmdline, task, fd, net
- [x] Network collector (`src/net.rs`): fd inode → `/proc/net/*` join,
      family/type/state/addresses, protocol counts, queue bytes, net_devices,
      top_talkers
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
- [x] Tests: 14 unit + 4 integration + 14 Docker E2E assertions
- [x] Benchmark: `capture_snapshot` ~0.54ms (target <20ms)
- [x] Docs: README, TECHNICAL, TESTING, CODE_QUALITY, SCRIPTS, RELEASE,
      copilot-instructions, update-docs-agent

## Next Steps

1. **Merge to `main`** — open a PR from `rust-userspace-migration`, review,
   and merge. This is the only blocking step.
2. **Cut the first userspace release** — apply a `release:minor` label (or
   manual dispatch) to produce `proclens-vX.Y.Z-linux.tar.gz`.
3. **NETLINK_SOCK_DIAG** (optional, post-merge) — lifetime TCP
   bytes/packets/retransmits and `sk_drops`; procfs queue-byte fallback is
   already in place.
4. **ELF parsing via `goblin`** (optional, post-merge) — exact `.bss` bounds
   instead of the maps heuristic.
5. **Release dry-run on a scratch tag** — validate the full release workflow
   end-to-end before the first real release.

## Validation Commands

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo audit
cargo bench --bench snapshot
./e2e.sh   # Docker; set PROCLENS_CA_BUNDLE behind a TLS proxy
```
