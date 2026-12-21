# ProcPrism

![Project Banner](docs/procprism.png)

[![CI](https://img.shields.io/github/actions/workflow/status/navidpadid/ProcLens/ci.yml?branch=main&style=for-the-badge&logo=github&logoColor=white&label=Build)](https://github.com/navidpadid/ProcLens/actions/workflows/ci.yml)
[![Last Commit](https://img.shields.io/github/last-commit/navidpadid/ProcLens?style=for-the-badge&logo=git&logoColor=white)](https://github.com/navidpadid/ProcLens/commits/main)
[![License](https://img.shields.io/badge/License-MIT-blue?style=for-the-badge)](LICENSE)

> A pure userspace Rust process inspector — memory layout, CPU usage, network/socket activity, per-process I/O accounting, and live section-based inspection. No kernel module required.
>
> ProcPrism originated as the Rust userspace implementation of [ProcLens](https://github.com/navidpadid/ProcLens). ProcLens remains the original project; ProcPrism is the current implementation and continues that work in this repository.


## Live Demo

![Live Demo](docs/demo.gif)

## Table of Contents

- [Features](#features)
- [Quick Start](#quick-start)
- [Startup Chooser and Process Picker](#interactive-process-picker)
- [Release Binaries](#release-binaries)
- [Makefile Targets](#makefile-targets)
- [Testing](#testing)
- [Architecture Diagram](#architecture-diagram)
- [Project Structure](#project-structure)
- [Output Notes](#output-notes)
- [Code Quality](#code-quality)
- [Documentation](#documentation)
- [Contributing](#contributing)
- [License](#license)

## Features

- **Process Memory Layout**: Code, Data, BSS, Heap, and Stack addresses
- **Memory Pressure Monitoring**: RSS, VSZ, swap usage, page faults (major/minor), and OOM score adjustment
- **Visual Memory Map**: Proportional bar chart visualization of memory regions
- **Open Sockets**: List all open sockets with family, type, state, protocol, addresses, and per-socket traffic stats
- **Network Stats (Brief)**: Per-process lifetime TCP counters, separate TCP queue occupancy and UDP kernel socket-memory accounting, socket counts, net devices, and top talkers
- **I/O Stats**: Per-process I/O accounting (`rchar`, `wchar`, `syscr`, `syscw`, storage bytes) with averages and intensity
- **Thread Information**: List all threads with TID, state, CPU usage, priority, and CPU affinity
- **CPU Usage Tracking**: Live CPU percentage per process and thread from tick deltas, with a labelled lifetime-average fallback for fresh sessions; one-shot output is also labelled as a lifetime average
- **ELF Section Analysis**: Binary base address and section boundaries
- **Pure Userspace**: No kernel module — reads directly from `/proc` (status, stat, maps, io, task, fd, net)
- **One-shot Formats**: Default reports are unchanged, while `--compact`, repeatable/comma-separated `--section` filters, and versioned `--json` output support focused terminal or machine-readable use.
- **Live Dashboard Mode**: No-arg mode samples on a monotonic 1s timer with a bounded background capture worker, so slow procfs reads do not block input. It shows per-second network/I/O rates, recent trend plots, and switchable Memory, Network, Threads, and I/O sections. A semantic color theme, section tabs, framed panels, key hints, and a status bar keep dense metrics readable. Thread and socket tables support live sorting, filtering, and bounded 128-row pages; short terminals collapse secondary cards automatically. Alternate-screen synchronized rendering avoids full-screen flicker, and oversized views scroll with `PgUp`/`PgDn`.
- **X-Ray Live Diagnostics**: Press `x` for a separate Advanced X-Ray mode with automated health insights, system-wide CPU/memory/PSI/vmstat, file-descriptor and security inventories, and a timeline with pinned baselines. Use `6`-`9` inside X-Ray to switch screens, `x` to return to classic, `:` for a command palette, `?` for help, and `p` to pin a comparison snapshot.
- **History Workspace**: The X-Ray timeline lists retained samples with CPU/RSS context; browse with `Up`/`Down`, pin the selected sample with `p`, or pin any retained index with `:compare N`.
- **Persistent Presentation**: `--theme dark|light|mono`, `--ascii`, and `--save-config` persist through a small config file; interactive `:theme` and `:ascii` commands apply and save immediately.
- **Interactive Process Picker**: No-argument startup offers a chooser for a live, sortable/filterable process list or direct PID entry; CPU rates appear after two samples and PID reuse is guarded by process start time.
- **Comprehensive Testing**: Unit tests with Devbox
- **Code Quality**: `make check` runs formatting, clippy, and tests with CI enforcement

## Quick Start

### Prerequisites

- **Rust** 1.75+ or **Devbox** (`devbox shell` sets up everything)
- Linux with `/proc` filesystem for live process inspection (any distro, no kernel headers needed)

### Development

#### macOS

On macOS there is no `/proc` filesystem, so you can build and run unit tests natively, but live process inspection requires Docker or a Linux VM.

```bash
# Install Devbox (if not already installed)
curl -fsSL https://get.jetpack.io/devbox | bash

# Enter dev environment (installs Rust toolchain automatically)
devbox shell

# Build
make build

# Platform-safe tests (Linux-only PTY/live-proc tests are skipped)
make test

# Code quality
make format
make lint
make check                     # format check + CI clippy + all-target tests
```

For E2E testing with real processes on macOS, use Docker:

```bash
make e2e                                              # all E2E tests in Docker
docker build -f Dockerfile.e2e -t procprism-e2e .      # manual build
docker run --rm procprism-e2e ./build/procprism 1       # one-shot with PID 1
docker run --rm -it procprism-e2e ./build/procprism     # live dashboard (interactive)
```

With fake `/proc` (works on any platform, no Docker needed):

```bash
PROCPRISM_PROC_DIR=/tmp/fake_proc ./target/release/procprism 123
```

#### Linux (Native)

On Linux, all features work natively including live process inspection:

```bash
# Option 1: Devbox (recommended — reproducible environment)
devbox shell
make build
./target/release/procprism $$        # one-shot with current shell
./target/release/procprism           # live dashboard

# Option 2: Direct Rust install (requires make)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
make build
make test
sudo make install                   # install to /usr/local/bin
```

#### WSL (Windows Subsystem for Linux)

WSL2 provides a full Linux kernel with `/proc`, so ProcPrism works natively:

```bash
# Inside WSL2 Ubuntu/Debian
devbox shell                        # or install Rust/make directly
make build
./target/release/procprism $$        # works — WSL has /proc
./target/release/procprism           # live dashboard works

# Docker also works inside WSL if Docker Desktop is configured
make e2e
```

> **Note:** No kernel module needed on any platform. The binary reads directly from `/proc` — works on any Linux distro/WSL without headers or `insmod`.

### Uninstall

```bash
sudo make uninstall
# or
sudo rm /usr/local/bin/procprism
```


## One-shot Output and Configuration

The default `procprism <PID>` report keeps its original full layout. Focused
formats are opt-in:

```bash
procprism --section memory,network 123   # repeatable or comma-separated sections
procprism --compact --section io 123     # concise key/value report
procprism --json 123                     # versioned machine-readable document
procprism --json --section threads 123   # selected JSON sections
```

Section names are `all`, `process`, `memory`, `network`, `io`, and `threads`.
Filtered, compact, and JSON output omit the decorative banner. JSON always
includes `schema_version: 1`, PID/capture metadata, and explicit `null` values
for unavailable optional metrics; `available`/`complete` flags retain source
coverage instead of turning missing data into zeroes.

Presentation defaults can be stored in a config file:

```bash
procprism --theme light --ascii --save-config
procprism --theme dark --no-ascii --save-config
```

`--save-config` without a PID writes the file and exits. The path is selected by
`--config PATH`, `PROCPRISM_CONFIG`, `$XDG_CONFIG_HOME/procprism/config`, or
`~/.config/procprism/config`. CLI flags override `PROCPRISM_THEME` and
`PROCPRISM_ASCII`, which override the file. In the live dashboard, `:theme`,
`:theme dark|light|mono`, `:ascii`, and `:ascii on|off` apply and save the same
settings. ASCII mode affects terminal rendering; JSON remains standard JSON.

## Interactive Process Picker

Running `procprism` without a PID in an interactive terminal opens the startup
chooser. `procprism <PID>` remains the one-shot interface, and redirected/non-TTY
no-argument use keeps the original manual PID prompt.

```text
╭─ PROC PRISM - CHOOSE TARGET ──────── userspace procfs inspector ─╮
│ Select a process list or enter a PID.                           │
╰─────────────────────────────────────────────────────────────────╯
Up/Down move  Enter select  p list  i PID  q/Esc cancel
> 1. Live process list  Browse, filter, and sort running processes
  2. Enter a PID        Open a known process ID directly
  3. Quit               Leave ProcPrism
```

The chooser accepts `Up`/`Down` (or `j`/`k`) and `Enter`; `1`/`p`/`l` opens the
process list, `2`/`i`/`m` opens the PID prompt, and `3`/`q`/`Esc` exits. When
the terminal has room, the welcome banner, release page, version, and GitHub
star info appear above the selection; smaller terminals use a compact version
header. Choosing the process list opens the picker:

```text
PROC PRISM - SELECT PROCESS                                  ● AUTO 5s
╭─ PROCESS EXPLORER ────────────── 12 of 12 processes  •  5s refresh ─╮
│ Filter: [________________________]                         Sort: CPU │
│      PID        UID    CPU%        RSS  THREADS  COMMAND           │
╰────────────────────────────────────────────────────────────────────╯
>   1234      1000   12.34       1 MB        8  /usr/bin/example --flag

Up/Down move  / filter  s sort  r refresh  m PID  Enter select  q/Esc cancel
```

The picker refreshes every 5 seconds; press `r` to refresh immediately.
Resizing redraws and re-clips the current rows; process data updates on the
next scheduled or manual scan. Wide terminals include a numeric UID parsed
from the real `Uid:` value in `/proc/<pid>/status`; missing or malformed values
show `N/A`, and usernames are not resolved. The first CPU sample is a labelled
lifetime average when available; later samples use the same tick-delta formula
as live process/thread CPU. Rows are identified by `(pid, start_time_ticks)`, so
a recycled PID cannot silently attach the dashboard to a different process.
Unreadable or vanished procfs
entries are skipped and counted instead of failing the whole list; `hidepid`
and permissions determine which processes are visible.

| Key | Action |
|-----|--------|
| `Up`/`Down`, `j`/`k` | Move selection |
| `PgUp`/`PgDn`, `Home`/`End` | Page or jump through the process list |
| `/` | Filter by PID, name, or command line |
| `s` | Cycle CPU, RSS, PID, and name sorting |
| `r` | Refresh immediately |
| `Enter` | Open the selected process in the live dashboard |
| `m` | Use the manual PID prompt |
| `Esc`, `q` | Cancel; inside the dashboard, `0` opens the picker first |

From the live dashboard, `0` reopens the picker with the current process
preselected. Selecting a different process resets the sampler, history, and
network baselines. Cancelling returns to the current dashboard and history,
but sampling baselines are re-established immediately so rates never average
the time spent in the picker. The first dashboard frame after selection shows
the labelled lifetime average until a fresh live rate is ready.

## Live X-Ray Diagnostics

The classic views remain on `1`-`5`. `x` toggles a separate Advanced X-Ray mode
with four screens; while X-Ray is active, `6`-`9` select its screens. `x` again
returns to classic. One-shot output is unchanged:

| Key | Screen | Contents |
|-----|--------|----------|
| `6` | Insights | Health summary, process CPU/memory/thread/FD cards, PSS and memory peaks, and rule-based findings with explicit visibility notes |
| `7` | System | Load, per-core CPU rates, memory and swap, PSI stalls, vmstat activity, uptime, and source errors |
| `8` | Files | Bounded descriptor inventory, open targets and flags, RLIMIT_NOFILE use, cwd/root/exe, cgroups, namespaces, credentials, capabilities, seccomp, and scheduler counters |
| `9` | Timeline | History workspace with retained samples, CPU/RSS/system/network trends, process state-change events, and delta comparison against a pinned baseline |

X-Ray captures use an extended mode so expensive descriptor and process-extra
reads happen only when these screens need them. Classic live sampling keeps its
standard mode. Descriptor details are capped at the lowest 512 FDs while totals
still count every discovered descriptor. Missing `smaps_rollup`, PSI, permissions,
or other sources are reported as `N/A`/partial rather than filled with zeroes.

| Key | Action |
|-----|--------|
| `x` | Toggle Advanced X-Ray / classic mode |
| `6`-`9` | Switch X-Ray screens while X-Ray is active |
| `Tab` / `BackTab` | Cycle classic views or X-Ray screens in the active mode |
| `p` | Pin or clear the selected snapshot as baseline; banners appear in both modes |
| `:` | Open the command palette (navigation, table sort/filter, `compare N`, theme, ASCII, baseline, follow, refresh, help, quit) |
| `?` / `F1` | Open keyboard help |
| `d` | Toggle secondary detail cards in classic views |
| `s`, `n`/`N`, `/` | Sort, change page, or filter thread/socket tables in classic views |
| `Up`/`Down`, `PgUp`/`PgDn` | Browse retained snapshots or scroll the current view |
| `f` | Resume live follow after history browsing |

## Release Binaries

Download verified ProcPrism artifacts from the
[GitHub Releases page](https://github.com/navidpadid/ProcLens/releases). The
repository name remains `ProcLens`, but current release assets use the
`procprism` name. Historical ProcLens kernel-module assets are not ProcPrism
packages; if no ProcPrism release is listed yet, build from source using the
instructions above.

Release assets include glibc binaries for `x86_64` and `aarch64`, a static
`x86_64` musl binary, Debian/RPM packages, a source archive, a CycloneDX SBOM,
shell completions, a man page, Homebrew and AUR recipes, and signed provenance
attestations. There is no kernel-version restriction.

After downloading the binary archive, verify it and use the bundled installer:

```bash
tar xzf procprism-vX.Y.Z-linux.tar.gz
sha256sum -c procprism-vX.Y.Z-linux.tar.gz.sha256
cd procprism-vX.Y.Z-linux
sha256sum -c SHA256SUMS
sudo ./install.sh
procprism --version
```

`install.sh` supports `--arch amd64|arm64|amd64-musl` and `--prefix DIR`;
`uninstall.sh` accepts `--prefix`. Manual execution remains possible:

```bash
./amd64/procprism <PID>  # x86_64 glibc
./arm64/procprism <PID>  # aarch64 glibc
./amd64-musl/procprism   # static x86_64 musl
```

Package-channel commands and `gh attestation verify` examples for provenance,
SBOM, source, and package attestations are documented in
[docs/RELEASE.md](docs/RELEASE.md). A local Nix flake is also provided:

```bash
nix profile install .#
# or, after the first release tag exists:
nix profile install github:navidpadid/ProcLens/v0.1.0
```

See `procprism --help` for usage.



## Makefile Targets

```bash
Build Targets:
  make build             - Build Rust binary
  make build-multithread - Build multi-threaded test program (Rust)

Run Targets:
  make run               - Build and run one-shot with current PID
  make install           - Install binary to /usr/local/bin
  make uninstall         - Remove binary

Test Targets:
  make test              - Run all Rust tests
  make test-release      - Run all Rust tests in release mode
  make test-msrv         - Run all Rust tests with Rust 1.75
  make test-integration  - Run integration tests
  make test-pty          - Run PTY tests
  make e2e               - Run Docker end-to-end tests
  make run-multithread   - Test with multi-thread program

Code Quality Targets:
  make check             - Run format check, clippy -D warnings, and all tests
  make lint              - Run clippy --all-targets -- -D warnings
  make format            - Format with cargo fmt
  make format-check      - Check formatting
  make audit             - Run cargo audit
  make bench             - Run the snapshot benchmark

Cleanup Targets:
  make clean             - Remove build artifacts
```

## Testing

### Unit Tests

Runs platform-safe tests on macOS, Linux, and WSL. PTY lifecycle tests and the
real-`/proc` executable-layout test are Linux-only; the rest use fake `/proc`
fixtures and need no kernel headers:

```bash
make test
```

Tests pure helpers and procfs parsing with fake `/proc` fixtures via `PROCPRISM_PROC_DIR`.

### Manual Testing (Linux / WSL)

```bash
./target/release/procprism $$        # one-shot with current shell
./target/release/procprism           # live dashboard
```

### Manual Testing (macOS — Fake Proc)

```bash
PROCPRISM_PROC_DIR=/tmp/fake_proc ./target/release/procprism 123  # with fake proc
```

### Multi-threaded Test (Linux / Docker)

```bash
make run-multithread                # Linux/WSL native
make e2e                            # Docker (works on macOS too)
```

### E2E Testing (Docker — All Platforms)

```bash
make e2e                            # build + run all E2E tests in Docker (Bash 3.2 compatible)
# Behind a TLS-intercepting proxy, pass your corporate CA bundle:
PROCPRISM_CA_BUNDLE=/path/to/ca-bundle.crt make e2e
# or manually:
docker build -f Dockerfile.e2e -t procprism-e2e .
docker run --rm procprism-e2e ./build/procprism 1
docker run --rm procprism-e2e bash -c './build/test_multithread & sleep 1; ./build/procprism $!; wait'
```

For live dashboard testing, run interactively:

```bash
docker run --rm -it procprism-e2e ./build/procprism
```

## Architecture Diagram

```mermaid
flowchart TB
    subgraph UserSpace[User Space - Rust Binary]
        CLI["<b>procprism</b> CLI<br/>one-shot · live dashboard"]
        Collect["<b>Collector</b><br/>Snapshot assembly"]
        ProcFS["<b>ProcFS Reader</b><br/>status · stat · maps · io · cmdline · task"]
        NetDiag["<b>Socket Reader</b><br/>fd inode + /proc/net + NETLINK_SOCK_DIAG"]
        Elf["<b>ELF Reader</b><br/>goblin .bss bounds"]
        Render["<b>Render</b><br/>section filtering · overview · sparklines"]
    end

    subgraph KernelProvided[Kernel-Provided Interfaces]
        ProcFiles["<b>/proc filesystem</b><br/>standard procfs"]
        NetlinkSock["<b>Socket interfaces</b><br/>/proc/net · NETLINK_SOCK_DIAG"]
        ExeLink["<b>/proc/pid/exe</b><br/>ELF binary"]
    end

    CLI --> Collect
    Collect --> ProcFS
    Collect --> NetDiag
    Collect --> Elf
    ProcFS --> ProcFiles
    NetDiag --> NetlinkSock
    Elf --> ExeLink
    Collect --> Render
    Render -->|formatted output| CLI
```

## Project Structure

```
ProcLens/
├── .github/            # CI/CD workflows, issue templates, release scripts
├── docs/               # Contracts, support, security, release, and design docs
├── schemas/            # Versioned public JSON Schema
├── packaging/          # Nix, Homebrew, and AUR packaging
├── fuzz/               # Parser fuzz targets
├── examples/           # Asset generator and multi-thread test helper
├── src/                # Rust source (collector, procfs, dashboard, xray, insights, live, ui)
│   ├── system.rs       # System CPU, memory, vmstat, load, and PSI sampling
│   ├── process_extra.rs # Extended status, smaps rollup, cgroups, namespaces, security
│   ├── cgroup.rs       # Target cgroup v2 discovery, limits, and pressure
│   ├── scope.rs        # Process, cgroup, network-namespace, and host scope labels
│   ├── cli.rs          # Stable CLI definition and generated-asset source
│   └── fd.rs           # Bounded file-descriptor inventory and limits
├── Cargo.toml          # Rust manifest
├── devbox.json         # Devbox toolchain environment
├── build/              # Build artifacts
└── Makefile            # Task interface (build/test/lint/e2e/package)
```

## Output Notes

- **Memory Region Sizes**: Each region's bar is normalized to the sum of available region sizes, with exact bytes and percentage. This is a relative-size chart, not an address map; unmapped gaps and regions without exact bounds are omitted.
- Sizes are automatically displayed in appropriate units (B, KB, MB, or GB), and tiny nonzero regions retain a one-cell visibility marker.
- Code and data prefer the ELF `.text`/`.data` sections, with executable/writable `PT_LOAD` ranges as fallbacks; BSS bounds come from the `.bss` section via `goblin`. ELF load bias comes from `PT_LOAD` headers. Static ELF data is cached by executable identity, while load bias is recomputed from current maps. Regions that cannot be established are shown as `unavailable`.
- **Open Sockets**: Shows file descriptor, socket family, type, state, protocol, addresses, traffic stats, and rate availability for TCP/UDP sockets.
- Socket families: AF_INET (IPv4), AF_INET6 (IPv6), AF_UNIX (Unix domain); other socket FDs are reported as unknown.
- `sockets_total` counts unique socket inodes; `socket_fds` counts socket FD entries, so a duplicated FD does not double socket counters. Non-TCP/UDP/Unix sockets are included as `other` with `unknown` endpoints. FD/table read failures or a concurrently changing inventory produce `unavailable` or `partial` coverage instead of a false empty inventory.
- UDP `sk_rmem_alloc`/`sk_wmem_alloc` values are kernel socket-memory accounting, not queue occupancy or payload throughput. TCP traffic uses lifetime counters from `NETLINK_SOCK_DIAG` when available, with TCP queue occupancy reported separately; socket counters are deduplicated by inode and labelled with their source.
- TCP byte/packet totals and top-talker rankings cover only currently open sockets owned by the target process, deduplicated by socket inode. They are not totals for every socket the process has ever owned.
- Live aggregate and per-socket rates are TCP-scoped and require two compatible samples. One-shot per-socket rates are explicitly `N/A`; invalid rates include a reason such as first sample, socket-set change, counter reset, or incomplete coverage. UDP socket memory is never presented as throughput.
- **Top Talkers**: The `[network]` section includes up to three TCP sockets ranked by lifetime `RX + TX` bytes. `net_devices` uses the socket interface index when available, then destination-based route lookup for connected sockets and local-route lookup for listeners/unconnected sockets, otherwise `unknown`.
- **I/O Stats**: The `[io]` section includes syscall bytes/counters, storage bytes, derived average bytes per syscall, and `io_intensity` (`read_bytes + write_bytes`). All byte-count fields are displayed with human-readable units (B, KB, MB, GB).
- If `/proc/<pid>/io` cannot be read, the I/O section prints `status: unavailable` with the specific reason (unsupported accounting, permissions, missing file, or invalid data) instead of guessing.
- Thread STATE: R=Running, S=Sleeping, D=Uninterruptible, T=Stopped, t=Traced, Z=Zombie, X=Dead, I=Idle, K=Wakekill, W=Waking, P=Parked. Nice is reported separately in `NICE`, not as a process state.
- KPRIO: Raw kernel priority from `stat`; normal threads commonly show `nice + 20` (nice 0 appears as 20). NICE is the separate nice value (-20 to 19).
- CPU_AFFINITY: Shows which CPUs the thread can run on. The full live thread table defaults to TID order; `s` cycles TID, CPU, name, and state sorting, `/` filters by TID/name, and `n`/`N` page through at most 128 rows at a time. The hotspot list always sorts valid CPU samples first and invalid samples last. Thread/hotspot CPU bars share a zero-based 100% scale; per-thread samples cap at one CPU, tiny nonzero bars keep a one-cell marker, and invalid samples show `N/A` without a bar. Live frames use synchronized alternate-screen updates and `PgUp`/`PgDn` scrolling when content exceeds the terminal height.
- Live metric charts use four-row block plots (three rows in the X-Ray timeline), explicit scale labels, and `·` gaps for invalid samples. Charts are zero-based and their ceilings use the full retained history, so constant nonzero data is not rendered as unlabeled full scale. Network RX/TX and I/O read/write lanes share the same scale for honest visual comparison.
- X-Ray PSS comes from `smaps_rollup` and is proportional accounting, not an extra value to add to RSS. X-Ray health findings are threshold/heuristic diagnostics, not security or leak verdicts. Descriptor detail is bounded at the lowest 512 FDs; all discovered FDs still contribute to counts.

## Code Quality

### Static Analysis Tools

#### make format
Runs `cargo fmt --all` with the repository's 100-column, Rust 2021 configuration.

#### make lint
Runs `cargo clippy --all-targets -- -D warnings` for style, correctness, and
performance checks.

#### make test
Runs all unit, integration, PTY, and release-pipeline tests.

## Documentation

- [CONTRACTS.md](docs/CONTRACTS.md) - Stable CLI, output, JSON schema, and deprecation contracts
- [TESTING.md](docs/TESTING.md) - Unit tests, stress/soak checks, and troubleshooting
- [TECHNICAL.md](docs/TECHNICAL.md) - Userspace data sources, memory layout, limitations
- [KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) - Current limitations and issue-tracking status
- [SUPPORT.md](docs/SUPPORT.md) - Platform, libc, container, and release support policy
- [DESIGN_PLAN.md](docs/DESIGN_PLAN.md) - Accepted roadmap and production-readiness milestones
- [CODE_QUALITY.md](docs/CODE_QUALITY.md) - Static analysis, code formatting, best practices
- [SCRIPTS.md](docs/SCRIPTS.md) - Devbox and automation scripts
- [RELEASE.md](docs/RELEASE.md) - Release, verification, upgrade, and rollback procedures
- [PRIVACY.md](docs/PRIVACY.md) - Local-only data policy and safe diagnostic sharing
- [MIGRATION.md](docs/MIGRATION.md) - Moving from the legacy ProcLens kernel module
- [AGENTS.md](AGENTS.md) - Repository guidance for contributors and coding agents

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md), use the bug/feature issue forms, and
follow [GOVERNANCE.md](GOVERNANCE.md) for release and maintenance policy.
Suspected vulnerabilities must use the private process in
[SECURITY.md](SECURITY.md). The project includes:
- Devbox for reproducible dev environments (`devbox shell`)
- Make targets for build, test, lint, and Docker E2E workflows
- `make check` with CI enforcement
- GitHub Actions CI/CD

## License

MIT License. See [LICENSE](LICENSE) for full terms.