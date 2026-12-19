# Scripts

## Devbox

This project uses [Devbox](https://www.jetpack.io/devbox) for reproducible dev
environments. Devbox supplies the toolchain; it does not define a separate task
interface.

```bash
devbox shell          # enter the environment
make check            # run tasks inside the shell
```

To run one task without entering an interactive shell:

```bash
devbox run -- make check
```

`devbox.json` provides `rustup`, `gcc`, `gnumake`, and `pkg-config`.

## Make Targets

Make is the single task interface for local development and CI:

```bash
make build             # release binary
make test              # all Rust tests
make test-release      # all Rust tests in release mode
make test-msrv         # all Rust tests with Rust 1.75
make test-integration  # integration tests only
make test-pty          # PTY tests only
make check             # format check + clippy + all tests
make format            # format Rust code
make format-check      # check formatting
make lint              # clippy with warnings denied
make e2e               # Docker end-to-end tests
make audit             # RustSec advisory scan
make bench             # snapshot benchmark
```

`make help` lists these and the specialized install/multithread targets.

## Pre-commit Hook

```bash
cp .github/pre-commit.sh .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
```

Runs `make format-check` and `make lint` before each commit.

## Docker E2E

```bash
make e2e
```

Builds a Linux image and runs 14 assertions. Behind a TLS-intercepting proxy:

```bash
PROCPRISM_CA_BUNDLE=/path/to/ca-bundle.crt make e2e
```