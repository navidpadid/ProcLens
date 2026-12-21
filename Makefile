# ProcPrism Makefile — Rust userspace

CARGO ?= cargo
BUILD_DIR := build
ASSETS_DIR := $(BUILD_DIR)/assets
TARGET ?=
TARGET_RELEASE_DIR := target/$(if $(TARGET),$(TARGET)/)release
CARGO_TARGET_FLAG := $(if $(TARGET),--target $(TARGET))
CARGO_VERSION := $(shell sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
PROCPRISM_VERSION ?= $(shell git tag --sort=-version:refname 2>/dev/null | while read -r tag; do if git show "$$tag:Cargo.toml" 2>/dev/null | grep -q '^name = "procprism"$$'; then echo "$$tag"; break; fi; done)
ifeq ($(strip $(PROCPRISM_VERSION)),)
PROCPRISM_VERSION := $(CARGO_VERSION)
endif

.PHONY: clean build install uninstall run test help e2e check format \
        format-check lint audit bench test-release test-msrv test-integration \
        test-pty build-multithread run-multithread stress soak perf-budget \
        validate-schema fuzz assets test-assets package-assets package-deb \
        package-rpm sbom policy package-check

build:
	@echo "Building procprism (Rust)..."
	@mkdir -p $(BUILD_DIR)
	PROCPRISM_VERSION=$(PROCPRISM_VERSION) $(CARGO) build --release $(CARGO_TARGET_FLAG)
	@tmp=$(BUILD_DIR)/.procprism.$$$$; \
	cp $(TARGET_RELEASE_DIR)/procprism "$$tmp" && \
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

test: test-assets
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

stress:
	@echo "Running stress and bounded-collection tests..."
	$(CARGO) test --release --test stress -- --ignored --nocapture --test-threads=1

soak:
	@echo "Running live PTY soak test..."
	PROCPRISM_SOAK_SECS=$${PROCPRISM_SOAK_SECS:-20} \
		$(CARGO) test --release --test pty_live live_soak_tracks_memory_growth_and_input_latency -- --ignored --nocapture

perf-budget:
	@echo "Checking capture and JSON render budgets..."
	$(CARGO) test --release --test perf_budget -- --ignored --nocapture

assets:
	@echo "Generating shell completions and man page..."
	@mkdir -p $(ASSETS_DIR)
	PROCPRISM_VERSION=$(PROCPRISM_VERSION) $(CARGO) run --quiet --features asset-gen \
		--example generate_assets -- $(ASSETS_DIR)

test-assets: assets
	@echo "Validating generated CLI assets..."
	@for file in procprism.bash _procprism procprism.fish procprism.elv \
		_procprism.ps1 man/procprism.1; do \
		test -s "$(ASSETS_DIR)/$$file" || { echo "missing $$file"; exit 1; }; \
	done
	@grep -q '\\-\\-json' $(ASSETS_DIR)/man/procprism.1
	@bash -n $(ASSETS_DIR)/procprism.bash
	@groff -man -z $(ASSETS_DIR)/man/procprism.1
	@echo "CLI assets passed validation"

package-assets: assets
	@rm -rf $(BUILD_DIR)/package
	@mkdir -p $(BUILD_DIR)/package/completions $(BUILD_DIR)/package/man
	cp $(ASSETS_DIR)/procprism.bash $(BUILD_DIR)/package/completions/
	cp $(ASSETS_DIR)/_procprism $(BUILD_DIR)/package/completions/
	cp $(ASSETS_DIR)/procprism.fish $(BUILD_DIR)/package/completions/
	cp $(ASSETS_DIR)/procprism.elv $(BUILD_DIR)/package/completions/
	cp $(ASSETS_DIR)/_procprism.ps1 $(BUILD_DIR)/package/completions/
	cp $(ASSETS_DIR)/man/procprism.1 $(BUILD_DIR)/package/man/

package-check:
	@echo "Checking crates.io package contents..."
	$(CARGO) package --locked --allow-dirty

package-deb: build assets
	@echo "Building Debian package..."
	$(CARGO) deb --no-build $(if $(TARGET),--target $(TARGET))

package-rpm: build assets
	@echo "Building RPM package..."
	$(CARGO) generate-rpm $(if $(TARGET),--target $(TARGET))

sbom:
	@echo "Generating CycloneDX SBOM..."
	@mkdir -p $(BUILD_DIR)
	$(CARGO) cyclonedx --format json --spec-version 1.5 --all \
		--override-filename procprism-sbom.cdx
	mv -f procprism-sbom.cdx.json $(BUILD_DIR)/procprism-sbom.cdx.json

policy:
	@echo "Checking dependency policy..."
	$(CARGO) deny check

validate-schema: build
	@echo "Validating one-shot JSON against the published schema..."
	@work=$$(mktemp -d); \
	trap 'rm -rf "$$work"' EXIT HUP INT TERM; \
	bash -c './build/procprism --json $$$$' > "$$work/snapshot.json"; \
	npm install --ignore-scripts --no-audit --no-fund --prefix "$$work" \
		ajv@8.20.0 ajv-formats@3.0.1 >/dev/null; \
	NODE_PATH="$$work/node_modules" node .github/scripts/validate-schema.cjs \
		schemas/procprism-v1.schema.json "$$work/snapshot.json"

fuzz:
	@echo "Building fuzz targets..."
	$(CARGO) check --manifest-path fuzz/Cargo.toml

e2e:
	@echo "Running Docker E2E tests..."
	./tests/e2e.sh

build-multithread:
	@echo "Building multi-threaded test program (Rust)..."
	@mkdir -p $(BUILD_DIR)
	PROCPRISM_VERSION=$(PROCPRISM_VERSION) $(CARGO) build --release $(CARGO_TARGET_FLAG) --example test_multithread
	@tmp=$(BUILD_DIR)/.test_multithread.$$$$; \
	cp $(TARGET_RELEASE_DIR)/examples/test_multithread "$$tmp" && \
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
	@echo "  make stress            - Run large-count and churn stress tests"
	@echo "  make soak              - Run the live PTY memory/latency soak"
	@echo "  make perf-budget       - Check capture and JSON render budgets"
	@echo "  make validate-schema   - Validate JSON against the published schema"
	@echo "  make fuzz              - Build fuzz targets"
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
