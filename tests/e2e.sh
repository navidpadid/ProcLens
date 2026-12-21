#!/bin/bash
# E2E tests via Docker — no kernel module needed
set -euo pipefail
cd "$(dirname "$0")/.."

PASS=0
FAIL=0

check() {
  local name="$1" haystack="$2" needle="$3"
  if grep -q -- "$needle" <<<"$haystack"; then
    echo "  PASS: $name"
    PASS=$((PASS + 1))
  else
    echo "  FAIL: $name (missing: $needle)"
    FAIL=$((FAIL + 1))
  fi
}

echo "Building Docker image..."
if [[ -n "${PROCPRISM_CA_BUNDLE:-}" ]]; then
  cp "$PROCPRISM_CA_BUNDLE" .ca-bundle.crt
  trap 'rm -f .ca-bundle.crt' EXIT
  docker build --build-arg CA_CERT=.ca-bundle.crt -f Dockerfile.e2e -t procprism-e2e .
else
  docker build -f Dockerfile.e2e -t procprism-e2e .
fi

echo ""
echo "=== Test 1: One-shot with PID 1 ==="
out=$(docker run --rm procprism-e2e ./build/procprism 1 2>&1)
check "memory section" "$out" "Memory Pressure Statistics"
check "network section" "$out" "\[network\]"
check "io section" "$out" "\[io\]"
check "thread section" "$out" "THREAD INFORMATION"

echo ""
echo "=== Test 2: One-shot with self ==="
out=$(docker run --rm procprism-e2e bash -c './build/procprism $$ 2>&1')
check "self process id" "$out" "Process ID:"
check "self cmdline" "$out" "Command line:"

echo ""
echo "=== Test 3: Multi-threaded ==="
out=$(docker run --rm procprism-e2e bash -c '
  ./build/test_multithread &
  TPID=$!
  sleep 1
  ./build/procprism $TPID 2>&1
  wait $TPID
' 2>&1)
check "thread count" "$out" "Total threads: 5"
check "tcp socket" "$out" "Proto: TCP"
check "udp socket" "$out" "Proto: UDP"
check "unix socket" "$out" "Family: AF_UNIX"

echo ""
echo "=== Test 4: Error handling ==="
set +e
out=$(docker run --rm procprism-e2e ./build/procprism 99999 2>&1)
rc=$?
set -e
if [[ $rc -ne 0 ]]; then
  echo "  PASS: non-zero exit for missing PID"
  PASS=$((PASS + 1))
else
  echo "  FAIL: expected non-zero exit for missing PID"
  FAIL=$((FAIL + 1))
fi
check "missing pid message" "$out" "error: no such process: 99999"

echo ""
echo "=== Test 5: Help/Version ==="
out=$(docker run --rm procprism-e2e ./build/procprism --help 2>&1)
check "help usage" "$out" "Usage: procprism"
out=$(docker run --rm procprism-e2e ./build/procprism --version 2>&1)
check "version output" "$out" "procprism"

echo ""
echo "=== Test 6: Cgroup scope ==="
out=$(docker run --rm procprism-e2e ./build/procprism --section cgroup 1 2>&1)
check "cgroup section" "$out" "CGROUP INFORMATION (scope: cgroup)"
check "cgroup availability state" "$out" "Status:"
out=$(docker run --rm procprism-e2e ./build/procprism --section process 1 2>&1)
check "process scope remains distinct" "$out" "PROCESS INFORMATION"

echo ""
echo "E2E results: $PASS passed, $FAIL failed"
[[ $FAIL -eq 0 ]]
