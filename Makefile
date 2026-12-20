# ProcPrism Makefile — Rust userspace

CARGO ?= cargo
BUILD_DIR := build
PROCPRISM_VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo "dev")

.PHONY: clean build install uninstall run test help e2e check format \
        format-check lint audit bench test-release test-msrv test-integration \
        test-pty build-multithread run-multithread

build:
	@echo "Building procprism (Rust)..."
	@mkdir -p $(BUILD_DIR)
	PROCPRISM_VERSION=$(PROCPRISM_VERSION) $(CARGO) build --release
	@tmp=$(BUILD_DIR)/.procprism.$$$$; \
	cp target/release/procprism "$$tmp" && \
	mv -f "$$tmp" $(BUILD_DIR)/procprism
	@echo "Build complete: $(BUILD_DIR)/procprism"

install: build
	@echo "Installing procprism to /usr/local/bin (requires sudo)..."
	@sudo sh -eu -c 'tmp=$$(mktemp /usr/local/bin/.procprism.XXXXXX); trap "rm -f -- \"$$tmp\"" EXIT HUP INT TERM; install -m 755 "$$1" "$$tmp"; mv -f "$$tmp" /usr/local/bin/procprism' sh "$(CURDIR)/$(BUILD_DIR)/procprism"
	@echo "Installed."

uninstall:
	@echo "Removing procprism..."
	sudo rm -f /usr/local/bin/procprism
	@echo "Uninstalled."

run: build
	@echo "Running procprism (one-shot, current shell PID $$$$)..."
	$(BUILD_DIR)/procprism $$$$

test:
	@echo "Running Rust tests..."
	$(CARGO) test --all-targets

test-release:
	@echo "Running Rust tests in release mode..."
	$(CARGO) test --release --all-targets

test-msrv:
	@echo "Running Rust tests with MSRV 1.75..."
	$(CARGO) +1.75.0 test --all-targets

test-integration:
	@echo "Running integration tests..."
	$(CARGO) test --test integration

test-pty:
	@echo "Running PTY tests..."
	$(CARGO) test --test pty_live

e2e:
	@echo "Running Docker E2E tests..."
	./tests/e2e.sh

build-multithread:
	@echo "Building multi-threaded test program (Rust)..."
	@mkdir -p $(BUILD_DIR)
	PROCPRISM_VERSION=$(PROCPRISM_VERSION) $(CARGO) build --release --bin test_multithread
	@tmp=$(BUILD_DIR)/.test_multithread.$$$$; \
	cp target/release/test_multithread "$$tmp" && \
	mv -f "$$tmp" $(BUILD_DIR)/test_multithread
	@echo "Built $(BUILD_DIR)/test_multithread"

run-multithread: build build-multithread
	@echo "Running multi-threaded test..."
	@set -e; \
	$(BUILD_DIR)/test_multithread & \
	TEST_PID=$$!; \
	echo "Started test_multithread (PID: $$TEST_PID)"; \
	sleep 1; \
	status=0; \
	$(BUILD_DIR)/procprism $$TEST_PID || status=$$?; \
	wait $$TEST_PID; \
	if [ $$status -ne 0 ]; then exit $$status; fi; \
	echo "Multi-threaded test completed."

clean:
	@echo "Cleaning..."
	$(CARGO) clean 2>/dev/null || true
	rm -rf $(BUILD_DIR)
	@echo "Clean complete!"

check: format-check lint test

lint:
	@echo "Running clippy..."
	$(CARGO) clippy --all-targets -- -D warnings

format:
	@echo "Formatting with cargo fmt..."
	$(CARGO) fmt --all

format-check:
	@echo "Checking formatting..."
	$(CARGO) fmt --all -- --check

audit:
	@echo "Running cargo audit..."
	$(CARGO) audit

bench:
	@echo "Running snapshot benchmark..."
	$(CARGO) bench --bench snapshot

help:
	@echo "ProcPrism - Build Targets (Rust):"
	@echo ""
	@echo "Build Targets:"
	@echo "  make build             - Build Rust binary (default)"
	@echo "  make build-multithread - Build multi-threaded test program"
	@echo ""
	@echo "Run Targets:"
	@echo "  make run               - Build and run one-shot with current PID"
	@echo "  make install           - Install binary to /usr/local/bin"
	@echo "  make uninstall         - Remove binary"
	@echo ""
	@echo "Test Targets:"
	@echo "  make test              - Run all Rust tests"
	@echo "  make test-release      - Run all Rust tests in release mode"
	@echo "  make test-msrv         - Run all Rust tests with Rust 1.75"
	@echo "  make test-integration  - Run integration tests"
	@echo "  make test-pty          - Run PTY tests"
	@echo "  make e2e               - Run Docker end-to-end tests"
	@echo "  make run-multithread   - Test with multi-thread program"
	@echo ""
	@echo "Code Quality Targets:"
	@echo "  make check             - Run format check, clippy -D warnings, and tests"
	@echo "  make lint              - Run clippy"
	@echo "  make format            - Format with cargo fmt"
	@echo "  make format-check      - Check formatting"
	@echo "  make audit             - Run cargo audit"
	@echo "  make bench             - Run the snapshot benchmark"
	@echo ""
	@echo "Cleanup Targets:"
	@echo "  make clean             - Remove build artifacts"