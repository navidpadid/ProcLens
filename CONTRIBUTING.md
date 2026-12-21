# Contributing to ProcPrism

Thanks for helping improve ProcPrism, the current pure-userspace Linux process
inspector. ProcLens refers to the original kernel-module implementation; see
[the migration guide](docs/MIGRATION.md) for the distinction.

All participants must follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report
suspected vulnerabilities privately as described in [SECURITY.md](SECURITY.md),
not through public issues.

## Start Here

- Read [AGENTS.md](AGENTS.md) for architecture, repository conventions, and
  contributor/agent guidance.
- Read [docs/TESTING.md](docs/TESTING.md) for the test inventory, fixtures,
  platform gates, and troubleshooting.
- Use [docs/TECHNICAL.md](docs/TECHNICAL.md) to understand procfs, netlink, ELF,
  and rendering data sources before changing collectors or output.
- Keep changes focused. Open an issue before a large feature or behavior change
  so the approach can be discussed first.

## Development Environment

ProcPrism uses Rust 2021 and supports Rust 1.75 as its MSRV. Linux and WSL2
provide live procfs inspection. On macOS, native builds and platform-safe tests
are supported, but live inspection requires a Linux VM or container; the
fake-procfs tests run without Linux.

The recommended setup is [Devbox](https://www.jetpack.io/devbox), which supplies
Rust, gcc, make, and pkg-config:

```bash
devbox shell
```

Alternatively, install a current stable Rust toolchain, Rust 1.75 for MSRV
checks, make, gcc, and pkg-config using your platform's normal packages.

## Build and Validate

Make is the canonical task interface:

```bash
make build             # Release build
make format            # Apply rustfmt
make format-check      # Check formatting without changing files
make lint              # clippy --all-targets -- -D warnings
make test              # All unit, integration, PTY, and release-pipeline tests
make test-release      # Tests in release mode
make test-msrv         # Tests with Rust 1.75
make test-integration  # Focused integration tests
make test-pty          # Focused PTY tests
make e2e               # Docker end-to-end tests
make audit             # RustSec dependency audit
make check             # format-check + lint + test
```

The equivalent core Cargo commands are:

```bash
cargo build --release
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Run `make check` before submitting a change. Run `make test-msrv` when changing
dependencies or using language/library features that may affect the MSRV. Run
`make e2e` for collector, CLI, packaging, or real-process changes, and repeat
PTY tests when touching terminal behavior. `make audit` may report the accepted
`paste` unmaintained warning (`RUSTSEC-2024-0436`); address other findings.

## Tests and Fixtures

- Add or update tests for parser, helper, CLI, output, procfs, netlink, or
  release behavior changes.
- Use `PROCPRISM_PROC_DIR` for deterministic fake-procfs tests. This hook is a
  test facility, not a security boundary.
- Cover malformed, truncated, missing, and changing data, including arithmetic
  edge cases. Preserve explicit `N/A`, `partial`, and `unavailable` states rather
  than converting missing data to zero.
- Preserve exact output strings where tests define formatting contracts.
  Versioned JSON uses `schema_version: 1`; do not change its structure casually.
- Keep unit tests beside their modules and integration/PTY/release tests under
  `tests/`, following the existing suites.

## Change Guidelines

- Do not add a kernel module, kernel-header build requirement, QEMU requirement,
  privileged-container requirement, daemon, or cloud dependency.
- Respect kernel permissions, `hidepid`, namespaces, and cgroup visibility.
  ProcPrism must not bypass access controls.
- Treat process-controlled strings and exported diagnostics as untrusted and
  potentially sensitive. Preserve terminal escaping and avoid adding telemetry.
- Keep collection bounded and avoid blocking the interactive UI on procfs reads.
- Match the existing Rust style and 100-column formatting. Do not add comments
  unless they explain something the code cannot express clearly.
- Update affected documentation and the `Unreleased` section of
  [CHANGELOG.md](CHANGELOG.md) for user-facing changes. Do not invent release
  version numbers.

## Pull Requests

1. Create a focused branch and make the smallest coherent change.
2. Add tests and update documentation where behavior or contracts change.
3. Run formatting, linting, and relevant tests; include the commands you ran in
   the pull-request description.
4. Describe the user impact, limitations, and any security/privacy implications.
   Include sanitized output rather than private process or network data.
5. Use a conventional, descriptive commit subject where practical, such as
   `fix: handle truncated procfs stat data`.

Maintainers apply exactly one `release:major`, `release:minor`, or
`release:patch` label when a merged PR should release, or `not-a-release` when
it should not. See [docs/RELEASE.md](docs/RELEASE.md) for the release process.

Unless explicitly stated otherwise, contributions are accepted under the
repository's [MIT License](LICENSE).