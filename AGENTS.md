# ProcPrism Agent and Contributor Guide

## Project Snapshot

ProcPrism is a pure userspace Rust CLI that inspects running processes through
Linux procfs. It supports one-shot reports (`procprism <PID>`) and an interactive
live dashboard (`procprism`). It reports memory pressure/layout, network and
socket statistics, I/O, ELF regions, thread information, system CPU/memory/PSI,
PSS, descriptor inventories, and live health timelines. There is no kernel
module and no requirement for kernel headers, QEMU, or privileged containers.

The userspace migration and planned correctness remediation are complete. No
open correctness defects are currently tracked. The remaining milestone is the
first userspace release.

## Architecture and Key Files

| File | Purpose |
|------|---------|
| `src/main.rs`, `src/cli.rs` | CLI entry and stable argument parsing via `clap` |
| `src/collector.rs` | Standard/extended snapshot assembly and reusable sampling state |
| `src/procfs.rs` | Procfs readers and parsers |
| `src/system.rs` | System CPU, memory, load, vmstat, and PSI sampling |
| `src/process_extra.rs` | Extended process memory, scheduling, isolation, security, and paths |
| `src/cgroup.rs` | Target-process cgroup v2 membership, limits, statistics, and pressure |
| `src/scope.rs` | Explicit process, cgroup, network-namespace, and host scope labels |
| `src/fd.rs` | Bounded file-descriptor inventory and limit reporting |
| `src/insights.rs` | Health findings, visibility notes, and timeline events |
| `src/xray.rs` | X-Ray screens, baseline comparison, command palette, and help |
| `src/live.rs` | Interactive classic/X-Ray event loop, history navigation, and picker handoff |
| `src/dashboard.rs` | Responsive classic-view metric cards, trends, tables, and detail panels |
| `src/chooser.rs`, `src/process_picker.rs` | Startup chooser and process selection |
| `src/render.rs` | One-shot output formatting and section filtering |
| `src/net.rs` | Socket inode mapping and `/proc/net` parsing |
| `src/netlink.rs` | `NETLINK_SOCK_DIAG` lifetime TCP counters |
| `src/elf.rs` | ELF parsing for section and `.bss` bounds |
| `src/tui.rs`, `src/frame.rs` | Shared terminal UI and frame rendering |
| `src/ui.rs` | Semantic theme, panels, cards, gauges, badges, tabs, and width-safe TUI primitives |
| `src/config.rs`, `src/util.rs` | Configuration and deterministic helpers |
| `examples/test_multithread.rs` | Multi-thread test helper |

## Development Environment

- Use Devbox (`devbox.json`) for the canonical toolchain; `devbox shell`
  provides Rust, gcc, make, and pkg-config.
- Make is the single task interface. Run `make <target>` inside `devbox shell`,
  or prefix it with `devbox run --` outside the shell.
- Rust 2021 edition, MSRV 1.75, 100-column formatting (`rustfmt.toml`).
- The locked test/bench dependency versions must remain Rust 1.75 compatible:
  `tempfile 3.14.0`, `assert_cmd 2.0.16`, `half 2.4.1`, `rayon 1.10.0`,
  and `rayon-core 1.12.1`.
- Do not bump the MSRV or these constraints without updating `Cargo.toml`,
  `Dockerfile.e2e`, `devbox.json`, and this file.

## Build, Test, and Quality Commands

```bash
make build
make test
make test-release
make test-msrv
make check
make format
make lint
make e2e
make audit
make bench
```

`make help` lists all targets, including focused integration and PTY tests.
`make audit` may report the accepted `paste` unmaintained warning
(`RUSTSEC-2024-0436`); other findings should be addressed.

## Testing Requirements

- Add or update tests when changing helpers, parsers, output formats, or procfs
  behavior. Unit tests live beside their modules; integration, PTY, and
  release-pipeline tests live under `tests/`.
- Use `PROCPRISM_PROC_DIR` for deterministic fake-procfs tests.
- Cover edge cases, invalid data, and division-by-zero behavior.
- Preserve exact output strings where tests assert formatting contracts.
- Run formatting, clippy, and relevant tests after code changes; use repeated
  PTY runs when touching interactive terminal behavior.

## Documentation

- `README.md`: user-facing behavior and examples
- `docs/TECHNICAL.md`: data sources, implementation details, limitations
- `docs/CONTRACTS.md`: stable CLI, output, JSON schema, and deprecation contracts
- `docs/SUPPORT.md`: supported platforms, libcs, architectures, and release lines
- `docs/TESTING.md`: test inventory and validation procedures
- `docs/CODE_QUALITY.md`: formatting, linting, and CI checks
- `docs/SCRIPTS.md`: Devbox and automation scripts
- `docs/RELEASE.md`: release process and labels
- `docs/KNOWN_ISSUES.md`: current limitations and issue-tracking status

Update affected docs with code changes. Keep links local and valid, and avoid
duplicating architecture or process details across documents.

## Release Workflow

- Releases are label-driven on merged PRs or manual dispatch.
- Use exactly one of `release:major`, `release:minor`, or `release:patch`;
  `not-a-release` skips release creation.
- Manual releases run on `main`. Verification and publication use one source
  SHA, and existing tags/releases are never overwritten.
- See `docs/RELEASE.md` for the complete process.

## Do / Don't

- Preserve explicit `N/A`, `partial`, and `unavailable` states; never fabricate
  metrics from missing or inconsistent data.
- Keep helpers in `src/util.rs` deterministic and side-effect free.
- Do not assume a successful build means lint-clean; run clippy.
- Do not introduce kernel, privileged-container, or QEMU dependencies.
- Do not make formatting-only changes that break asserted output strings.