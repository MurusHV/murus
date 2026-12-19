#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
#
# M2 nested-trap regression: inject a fault into the vGIC maintenance handler
# and assert that EL2 reports a nested trap deterministically instead of
# hanging or corrupting the outer stack frame.
#
# Mechanism: break at the EL2 `vgic_handle_maintenance` symbol (resolved from
# the hypervisor ELF, never hard-coded), rewrite PC to an unmapped EL2 address
# (0), and resume. The resulting instruction abort is taken at EL2 while the
# maintenance trap handler is active, so the EL2 unexpected path must identify
# it as nested, preserve the outer frame (no SP reset on EL2 exceptions), log
# `nested EL2 exception`, and exit through the deterministic test-run status 5.
# The normal run (`make test-run`) prints `[vgic maint]` and exits 0.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TARGET=aarch64-unknown-none
KERNEL="$ROOT/target/$TARGET/release/murus"
LOG="$(mktemp -t murus-nested.XXXXXX.log)"
GDB_SCRIPT="$(mktemp -t murus-nested.XXXXXX.gdb)"
GDB_OUT="$(mktemp -t murus-nested.XXXXXX.out)"

if [ -x "$HOME/.local/qemu/bin/qemu-system-aarch64" ]; then
    QEMU="$HOME/.local/qemu/bin/qemu-system-aarch64"
elif command -v qemu-system-aarch64 >/dev/null 2>&1; then
    QEMU="$(command -v qemu-system-aarch64)"
else
    echo "error: qemu-system-aarch64 not found" >&2
    exit 1
fi

GDB="${GDB:-}"
if [ -z "$GDB" ]; then
    for cand in gdb-multiarch aarch64-elf-gdb aarch64-none-elf-gdb aarch64-linux-gnu-gdb gdb; do
        if command -v "$cand" >/dev/null 2>&1; then
            GDB="$(command -v "$cand")"
            break
        fi
    done
fi
if [ -z "$GDB" ]; then
    echo "error: no aarch64-capable gdb found; set GDB=/path/to/gdb" >&2
    exit 1
fi
[ -x "$GDB" ] || { echo "error: GDB=$GDB is not executable" >&2; exit 1; }
echo "using gdb: $GDB" >&2

echo "building test-run feature ..." >&2
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
"$CARGO" build --release --target "$TARGET" \
    -p murus-platform-qemu-virt --features test-run

MAINT_ADDR="$(nm -an "$KERNEL" 2>/dev/null \
    | awk '/vgic_handle_maintenance/ { print "0x" $1; exit }')"
if [ -z "$MAINT_ADDR" ]; then
    echo "error: vgic_handle_maintenance symbol not found in $KERNEL" >&2
    exit 1
fi
echo "injecting nested EL2 fault at vgic_handle_maintenance = $MAINT_ADDR" >&2

cat > "$GDB_SCRIPT" <<GDB
set pagination off
set confirm off
target remote localhost:1234
break *$MAINT_ADDR
continue
set \$pc = 0
delete breakpoints
continue
GDB

echo "starting QEMU (paused, gdb stub on :1234) ..." >&2
"$QEMU" -M virt,virtualization=on,gic-version=3 -cpu cortex-a72 -smp 4 -m 2048 \
    -kernel "$KERNEL" \
    -serial "file:$LOG" -serial null \
    -display none \
    -semihosting-config enable=on,target=native \
    -s -S &
QEMU_PID=$!

sleep 1
"$GDB" -batch -x "$GDB_SCRIPT" >"$GDB_OUT" 2>&1 || true

set +e
wait "$QEMU_PID"
QEMU_RC=$?
set -e

rm -f "$GDB_SCRIPT"

echo "--- serial log ($LOG) ---" >&2
cat "$LOG" >&2
echo "--------------------------" >&2

if ! grep -q "Breakpoint 1" "$GDB_OUT"; then
    echo "FAIL: gdb did not hit vgic_handle_maintenance" >&2
    echo "--- gdb output ---" >&2
    cat "$GDB_OUT" >&2
    exit 1
fi
if [ "$QEMU_RC" -ne 5 ]; then
    echo "FAIL: expected QEMU exit 5 (nested EL2 exception), got $QEMU_RC" >&2
    exit 1
fi
if ! grep -q "nested EL2 exception" "$LOG"; then
    echo "FAIL: no 'nested EL2 exception' evidence in serial log" >&2
    exit 1
fi
if grep -q "TEST PASS" "$LOG"; then
    echo "FAIL: 'TEST PASS' present despite injected nested fault" >&2
    exit 1
fi

echo "PASS: injected maintenance-path fault surfaced as nested EL2 exception (exit 5)" >&2
