#!/bin/bash
# Pre-commit hook for Rust project

set -e

echo "Running pre-commit checks..."
echo ""

FAILED=0

# Check formatting and lint through the standard Make targets
if command -v make &>/dev/null && command -v cargo &>/dev/null; then
    echo "Checking formatting..."
    if ! make format-check 2>/dev/null; then
        echo "[x] Formatting check failed! Run 'make format' to fix."
        FAILED=1
    else
        echo "[✓] Formatting check passed"
    fi

    echo ""
    echo "Running clippy..."
    if ! make lint; then
        echo "[x] Clippy found issues"
        FAILED=1
    else
        echo "[✓] Clippy passed"
    fi
else
    echo "Skipping checks (make/cargo not found, use devbox shell)"
fi

echo ""
echo "================================================"

if [ $FAILED -eq 1 ]; then
    echo "[x] Pre-commit checks failed!"
    echo "Fix issues or use 'git commit --no-verify' to skip"
    exit 1
else
    echo "[✓] All pre-commit checks passed!"
fi