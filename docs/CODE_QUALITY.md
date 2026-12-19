# Code Quality

## Tools

### cargo fmt

Code formatter — 100-column limit, Rust 2021 edition.

```bash
cargo fmt
cargo fmt -- --check  # CI check
```

Configuration: `rustfmt.toml`

### cargo clippy

Linter for common mistakes and style issues.

```bash
cargo clippy --all-targets -- -D warnings
```

### cargo test

Unit, integration, PTY, and release-pipeline tests.

```bash
cargo test --all-targets
```

## Quick Reference

```bash
make format        # cargo fmt --all
make format-check  # cargo fmt --all -- --check
make check         # fmt check + clippy -D warnings + all-target tests
make clippy        # cargo clippy --all-targets -- -D warnings
make unit          # cargo test --all-targets
make e2e           # Docker end-to-end tests
```

## Pre-commit

Install the pre-commit hook:

```bash
cp .github/pre-commit.sh .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
```

The hook runs `cargo fmt --check` and `cargo clippy`.

## CI

GitHub Actions runs on every push/PR:

- `cargo build --release` — build verification
- `cargo fmt -- --check` — formatting
- `cargo clippy --all-targets -- -D warnings` — linting (warnings are errors)
- `cargo test` — unit and integration tests
- `cargo audit` — RustSec advisory scan
- Docker E2E — release-binary checks on Linux through `make e2e`
