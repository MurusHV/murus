#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
#
# N-6 regression: inject a stage-2 fault into a live guest and assert that the
# hypervisor reports it as a fatal event instead of silently continuing.
#
# Mechanism: the guest stub's LOOP (`ldr x20, [x19]` at 0x5000000c) reads its
# counter through `x19`. This script breaks at that instruction, rewrites `x19`
# to an unmapped IPA (0x10000000), and resumes. The next `ldr` then faults with
# a stage-2 translation fault, which must surface as:
#
#   [guest fault] ...        (the fatal-event evidence line)
#   [Murus] TEST FAIL (vm halted = 1)
#
# and the hypervisor must exit with a non-zero semihosting code (4), NOT print
# `TEST PASS`. Without the injection, `make test-run` prints `TEST PASS` and
# exits 0 — the positive control in CI.
#
# Requires gdb-multiarch (used by CI) or an aarch64-capable gdb on the local
# machine, plus a QEMU build with a gdb stub (`-s -S`).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET=aarch64-unknown-none
KERNEL="$ROOT/target/$TARGET/release/murus"
LOG="$(mktemp -t murus-inject.XXXXXX.log)"
GDB_SCRIPT="$(mktemp -t murus-inject.XXXXXX.gdb)"

# Locate QEMU the same way the Makefile does.
if [ -x "$HOME/.local/qemu/bin/qemu-system-aarch64" ]; then
    QEMU="$HOME/.local/qemu/bin/qemu-system-aarch64"
elif command -v qemu-system-aarch64 >/dev/null 2>&1; then
    QEMU="$(command -v qemu-system-aarch64)"
else
    echo "error: qemu-system-aarch64 not found" >&2
    exit 1
fi

# Locate an aarch64-capable gdb (CI installs gdb-multiarch; some systems ship
# `gdb` with the aarch64 target built in).
GDB=""
for cand in gdb-multiarch gdb; do
    if command -v "$cand" >/dev/null 2>&1; then
        GDB="$cand"
        break
    fi
done
if [ -z "$GDB" ]; then
    echo "error: no gdb-multiarch/gdb found; install gdb-multiarch to run this" >&2
    exit 1
fi

echo "building test-run feature ..." >&2
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
"$CARGO" build --release --target "$TARGET" \
    -p murus-platform-qemu-virt --features test-run

# GDB batch script: connect to the paused CPU, arm a hardware breakpoint at the
# guest LOOP, ignore the first 12 hits (so the guest is genuinely running), then
# corrupt x19 on the 13th and resume.
cat > "$GDB_SCRIPT" <<'EOF'
set pagination off
set confirm off
target remote localhost:1234
hbreak *0x5000000c
ignore 1 12
continue
set $x19 = 0x10000000
delete breakpoints
continue
EOF

echo "starting QEMU (paused, gdb stub on :1234) ..." >&2
"$QEMU" -M virt,virtualization=on,gic-version=3 -cpu cortex-a72 -m 2048 \
    -kernel "$KERNEL" \
    -serial "file:$LOG" \
    -display none \
    -semihosting-config enable=on,target=native \
    -s -S &
QEMU_PID=$!

# Give QEMU a moment to open the gdb port, then inject.
sleep 1
"$GDB" -batch -x "$GDB_SCRIPT" >/dev/null 2>&1 || true

# Wait for the hypervisor to exit via semihosting (the guest fault path exits
# with code 4). QEMU itself always returns 0 for a semihosting exit, so the
# assertion is on the serial log, not QEMU's exit code.
wait "$QEMU_PID" || true

rm -f "$GDB_SCRIPT"

echo "--- serial log ($LOG) ---" >&2
cat "$LOG" >&2
echo "--------------------------" >&2

# Assert the fatal-event evidence and the failure verdict, and that TEST PASS
# was NOT printed.
if ! grep -q "guest fault" "$LOG"; then
    echo "FAIL: no 'guest fault' evidence in serial log" >&2
    exit 1
fi
if ! grep -q "TEST FAIL" "$LOG"; then
    echo "FAIL: no 'TEST FAIL' verdict in serial log" >&2
    exit 1
fi
if grep -q "TEST PASS" "$LOG"; then
    echo "FAIL: 'TEST PASS' present despite injected fault" >&2
    exit 1
fi

echo "PASS: injected stage-2 fault surfaced as guest fault + TEST FAIL" >&2
rm -f "$LOG"
exit 0
