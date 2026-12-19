# Scripts

## Devbox

This project uses [Devbox](https://www.jetpack.io/devbox) for reproducible dev environments.

```bash
devbox shell          # enter dev environment
devbox run build      # cargo build --release
devbox run test       # cargo test --all-targets
devbox run fmt        # cargo fmt --all
devbox run lint       # cargo clippy --all-targets -- -D warnings
devbox run check      # fmt --check + CI clippy + all-target tests
```

`devbox.json` provides: `rustup`, `gcc`, `gnumake`, `pkg-config`.

## Pre-commit Hook

```bash
cp .github/pre-commit.sh .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
```

Runs `cargo fmt --check` and `cargo clippy` before each commit.

## Docker E2E

```bash
./tests/e2e.sh
```

Builds a Linux image and runs 14 assertions. Behind a TLS-intercepting proxy:

```bash
PROCLENS_CA_BUNDLE=/path/to/ca-bundle.crt ./tests/e2e.sh
```
