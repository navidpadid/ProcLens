# Code Quality

## Tools

### Formatting

`make format` runs `cargo fmt --all`; `make format-check` verifies formatting
without changing files. The configuration in `rustfmt.toml` uses Rust 2021 and
a 100-column limit.

### Linting

`make lint` runs `cargo clippy --all-targets -- -D warnings`, so warnings fail
the check.

### Tests

`make test` runs `cargo test --all-targets`, covering unit, integration, PTY,
and release-pipeline tests.

## Quick Reference

```bash
make format        # cargo fmt --all
make format-check  # cargo fmt --all -- --check
make lint          # cargo clippy --all-targets -- -D warnings
make test          # cargo test --all-targets
make check         # format check + lint + tests
make e2e           # Docker end-to-end tests
```

## Pre-commit

Install the pre-commit hook:

```bash
cp .github/pre-commit.sh .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
```

The hook runs `make format-check` and `make lint`.

## CI

GitHub Actions uses the same Make targets:

- `make build` — release build verification
- `make format-check` — formatting
- `make lint` — clippy with warnings denied
- `make test` — unit, integration, PTY, and release-pipeline tests
- `make test-msrv` — the same suite with Rust 1.75
- `make audit` — RustSec advisory scan
- `make e2e` — Docker release-binary checks on Linux