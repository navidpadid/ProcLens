# Testing Guide

## Unit Tests

```bash
cargo test
# or
make unit
```

Tests pure helpers and procfs parsing with fake `/proc` fixtures via `PROCLENS_PROC_DIR`.

## Manual Testing

```bash
# One-shot with current shell
./target/release/proclens $$

# Live dashboard
./target/release/proclens

# With fake proc for deterministic testing
PROCLENS_PROC_DIR=/tmp/fake_proc ./target/release/proclens 123
```

## E2E Tests (Docker)

```bash
./e2e.sh
```

Builds a Linux image and runs 14 assertions covering one-shot sections, the
multi-threaded helper, missing-PID errors, and help/version. If your network
intercepts TLS, provide a CA bundle:

```bash
PROCLENS_CA_BUNDLE=/path/to/ca-bundle.crt ./e2e.sh
```

## Multi-threaded Test

```bash
make build-multithread
make run-multithread
```

Builds `test_multithread` (Rust helper with 4 threads + TCP/UDP/Unix sockets) and validates output.

## Troubleshooting

### No such process

```
error: no such process: 1234
hint: check PID or try sudo for other users' processes
```

The process may have exited or you lack permission. Try `ps aux | grep <name>`.

### Permission denied

Reading other users' processes may require `sudo`:

```bash
sudo ./target/release/proclens 1
```

### Missing I/O stats

```
[io]
status: unavailable (/proc/<pid>/io not found)
```

The reason reflects the actual read failure: unsupported/empty I/O accounting,
permission denied, missing file, invalid data, or another OS error. On kernels
without task I/O accounting, the file is normally absent or empty.

## Integration Tests

```bash
cargo test --test integration
```

Runs the binary against fake `/proc` fixtures and asserts output anchors, missing-PID
behavior, and `status: unavailable` handling.

## Test Coverage

- `util.rs` — pure helpers (CPU, formatting, sparklines)
- `procfs.rs` — status/stat/io/maps parsing with fake proc fixtures
- `net.rs` — socket inode mapping, address parsing, protocol counts
- `netlink.rs` — `tcp_info` lifetime counter parsing
- `elf.rs` — synthetic ELF `.bss` extraction, including PIE load bias
- `tests/integration.rs` — end-to-end output anchors via `assert_cmd`
