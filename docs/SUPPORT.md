# Support

ProcPrism support is maintainer- and community-assisted on a best-effort basis.
There is no guaranteed response or resolution SLA. Security vulnerabilities
must use the private process in [SECURITY.md](../SECURITY.md), not public support
channels.

## Platform and Version Scope

| Platform or configuration | Architecture/libc | Support |
|---------------------------|-------------------|---------|
| Linux with glibc 2.35 or newer | `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | Supported one-shot, JSON, classic live, and X-Ray inspection. Release CI builds and tests both architectures on Ubuntu 22.04; Debian 12 and Fedora 40 package installs are exercised. |
| Linux static build | `x86_64-unknown-linux-musl` | Supported portable artifact, smoke-tested in an Alpine container. It does not require a host Rust toolchain. An `aarch64` musl artifact is not currently published; use the glibc build on glibc systems or build from source on Alpine ARM64. |
| Linux with procfs | Other architectures or libc variants | Source builds may work, but no release artifact or support commitment is provided. |
| WSL2 | `x86_64` or `aarch64`, matching the WSL distribution | Supported through the Linux procfs interface. No custom kernel module or kernel rebuild is required. |
| Linux containers | `amd64` or `arm64` | Supported without privileged mode when the caller can see the target procfs/netlink data. `hidepid`, user/PID/network namespaces, seccomp, and orchestrator policy can reduce visibility. |
| macOS | Native host architecture | Native build and platform-safe/fake-procfs tests only. Live process inspection requires a Linux VM or container. |
| Native Windows | Any | Not supported; use WSL2. |
| Legacy ProcLens kernel module | Historical releases only | Unsupported; see [MIGRATION.md](MIGRATION.md). |

Source builds require Rust 1.75 or newer, Cargo, and make. The MSRV is tested in
CI and may only increase in a major release. Stable Rust is also tested. Some
metrics are optional kernel features, so `N/A`, `partial`, and `unavailable` can
be correct outcomes rather than support defects.

## Cgroup and Namespace Behavior

- Cgroup v2 metrics are read from the target process membership and the
  corresponding cgroup filesystem. ProcPrism reports `memory.current`,
  `memory.max`, `cpu.max`, `cpu.stat`, `pids.current`, `pids.max`, and available
  CPU/memory/I/O pressure.
- Cgroup v1-only systems, unreadable membership, missing cgroup files, and
  permission-limited paths produce explicit `N/A`/`unavailable` states. Host
  memory or CPU values are never presented as cgroup limits.
- In a cgroup namespace, the namespace-relative membership path is resolved
  through `/proc/self/mountinfo`. Nested cgroup delegation must be visible to
  the caller; otherwise only the visible boundary is reported.
- Rootless containers may hide some PSI, pids, or cgroup files. ProcPrism keeps
  the remaining process and host data usable instead of failing the whole
  capture.
- Network counters are scoped to the target network namespace. Unix socket
  diagnostics use the target namespace when kernel permissions allow it.
- `PROCPRISM_PROC_DIR` selects a fixture procfs. In that mode,
  `PROCPRISM_CGROUP_DIR` is required to select the matching fixture cgroup tree;
  ProcPrism never silently combines fake procfs data with host cgroups.

## Contract and Release Support

The command, exit codes, section names, scopes, and JSON compatibility rules are
defined in [CONTRACTS.md](CONTRACTS.md). The machine-readable schema is
[`procprism-v1.schema.json`](../schemas/procprism-v1.schema.json).

Before the first ProcPrism release, fixes apply to `main` and the current
`0.1.x` source line. After publication, only the current stable release line
receives fixes unless a release candidate is explicitly announced. Older
versions may be asked to upgrade before a bug is investigated. Historical
ProcLens kernel-module tags do not create ProcPrism support obligations.
Release assets are never overwritten; rollback means installing an older
verified artifact. See [RELEASE.md](RELEASE.md) for artifact verification and
upgrade procedures.

## Getting Help

- **Usage, build, or test questions:** consult [README.md](../README.md),
  [TECHNICAL.md](TECHNICAL.md), and [TESTING.md](TESTING.md) first.
- **Reproducible bugs and regressions:** open a
  [GitHub issue](https://github.com/navidpadid/ProcLens/issues) with sanitized
  details.
- **Contribution workflow:** see [CONTRIBUTING.md](../CONTRIBUTING.md).
- **Release/install integrity or sensitive parser behavior:** use the private
  [security reporting form](https://github.com/navidpadid/ProcLens/security/advisories/new)
  when the issue has security impact.
- **Legacy kernel-module usage:** review migration guidance before opening an
  issue; fixes to the legacy module are not provided.

Please do not include private process/network data in public requests. See
[PRIVACY.md](PRIVACY.md) for export risks.

## What to Include

A useful support request contains:

- `procprism --version` or the exact source commit.
- Distribution, kernel (`uname -a`), architecture, and whether this is WSL,
  Docker, Kubernetes, or another container.
- Rust/Cargo versions for source-build problems.
- The command and target type, without exposing another user's private data.
- Expected behavior, actual behavior, complete error text, and reproducibility.
- Relevant permission context, such as non-root versus `sudo`, `hidepid`, or a
  PID/network namespace boundary.
- Sanitized minimal fake-procfs fixtures when they reproduce the problem.

For code changes, run the focused tests and, when practical, `make check`.
Platform-safe tests use `PROCPRISM_PROC_DIR`; PTY and real-proc tests are
Linux-specific. See [TESTING.md](TESTING.md) for commands and troubleshooting.

## Support Boundaries

Maintainers can help with current ProcPrism behavior, documented build/test
workflows, release artifacts, and migration from ProcLens. They cannot guarantee
support for modified historical tags, undocumented output contracts, custom
kernels, third-party packages, or interpreting heuristic health findings as
security verdicts.

No telemetry or automatic crash upload exists, so actionable reports must be
provided explicitly by the user with sensitive data removed.