#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
#
# N-6 regression: inject a stage-2 fault into a live guest and assert that the
# hypervisor reports it as a fatal event instead of silently continuing.
#
# Mechanism: the guest stub's LOOP reads its counter through `x19`. This script
# sets a software breakpoint at the `guest_loop` symbol (resolved from the
# guest-stub ELF, not a hard-coded address), rewrites `x19` to an unmapped IPA
# (0x10000000), and resumes. A software breakpoint is used because QEMU 11's
# gdbstub does not reliably arm `hbreak` for this guest. The breakpoint is
# deleted before resuming so the injected fault is not masked by a re-hit.
#
# The breakpoint is ignored for the first 2 hits, not more: every gdb stop is a
# round trip that costs roughly one 1 ms quantum, and `test-run` has a fixed
# 12-switch budget. Ignoring 12 hits made the injection race the deterministic
# exit (observed once: the run printed TEST PASS and exited 0 before the 13th
# hit). 2 hits still prove the guest loop is genuinely executing. The next `ldr` then faults with a stage-2 translation fault, which
# must surface as:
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
cd "$ROOT"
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

# Locate an aarch64-capable gdb. CI installs gdb-multiarch; some systems ship a
# plain `gdb` with the target built in, or a cross build such as aarch64-elf-gdb.
# Override explicitly with GDB=/path/to/gdb (e.g. when it is not on PATH).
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
    echo "error: no aarch64-capable gdb found; set GDB=/path/to/gdb or install one" >&2
    exit 1
fi
if [ ! -x "$GDB" ]; then
    echo "error: GDB=$GDB is not executable" >&2
    exit 1
fi
echo "using gdb: $GDB" >&2

echo "building test-run feature ..." >&2
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
"$CARGO" build --release --target "$TARGET" \
    -p murus-platform-qemu-virt --features test-run
# Build the guest-stub ELF as a workspace member so its symbols are readable.
"$CARGO" build --release --target "$TARGET" -p murus-guest-stub

# Resolve the guest LOOP address from symbols (N-22), never a hard-coded offset.
# The stub is linked at 0x0, so `guest_loop`'s ELF value is its offset within
# the partition; adding the first VM's configured base yields the guest IPA.
# Both the base and the symbol are resolved, never hard-coded; a missing value
# is a hard error (no silent fallback to a constant).
RAM_MIB="$(tools/ram_mib.sh)"
VM0_BASE_HEX="$(awk '
    /^\[\[vm\]\]/ { n++ }
    n == 1 && $1 == "ram_base" { gsub(/[_]/, "", $3); print $3; exit }
' crates/platform-qemu-virt/config/default.toml)"
GUEST_STUB_ELF="$ROOT/target/$TARGET/release/guest-stub"
GUEST_LOOP_OFF="$(nm "$GUEST_STUB_ELF" 2>/dev/null \
    | awk '$3 == "guest_loop" { print "0x" $1; exit }')"
if [ -z "$VM0_BASE_HEX" ]; then
    echo "error: failed to derive the first VM ram_base from default.toml" >&2
    exit 1
fi
if [ -z "$GUEST_LOOP_OFF" ]; then
    echo "error: guest_loop symbol not found in $GUEST_STUB_ELF" >&2
    exit 1
fi
GUEST_LOOP_ADDR="$(printf '0x%x' $((VM0_BASE_HEX + GUEST_LOOP_OFF)))"
echo "injecting at guest_loop = $GUEST_LOOP_ADDR (offset $GUEST_LOOP_OFF)" >&2

# GDB batch script: connect to the paused CPU, arm a breakpoint at the guest
# loop, ignore the first 2 hits (so the guest is genuinely running), then
# corrupt x19 on the 3rd and resume.
cat > "$GDB_SCRIPT" <<EOF
set pagination off
set confirm off
target remote localhost:1234
break *$GUEST_LOOP_ADDR
ignore 1 2
continue
set \$x19 = 0x10000000
delete breakpoints
continue
EOF

echo "starting QEMU (paused, gdb stub on :1234) ..." >&2
"$QEMU" -M virt,virtualization=on,gic-version=3 -cpu cortex-a72 -smp 4 -m "$RAM_MIB" \
    -kernel "$KERNEL" \
    -serial "file:$LOG" -serial null \
    -display none \
    -semihosting-config enable=on,target=native \
    -s -S &
QEMU_PID=$!

# Give QEMU a moment to open the gdb port, then inject.
sleep 1
"$GDB" -batch -x "$GDB_SCRIPT" >/dev/null 2>&1 || true

# Wait for the hypervisor to exit via semihosting. The guest-fault path exits
# with semihosting code 4, which QEMU (with target=native) maps onto its own
# process exit status, so we assert on the process code as well as the log.
set +e
wait "$QEMU_PID"
QEMU_RC=$?
set -e

rm -f "$GDB_SCRIPT"

echo "--- serial log ($LOG) ---" >&2
cat "$LOG" >&2
echo "--------------------------" >&2

# Assert the process exit code first (the strongest signal — it catches a
# `TEST FAIL` verdict that still exits 0), then the log evidence.
if [ "$QEMU_RC" -ne 4 ]; then
    echo "FAIL: expected QEMU exit 4 (guest fault), got $QEMU_RC" >&2
    exit 1
fi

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

# N-17: with self-switches no longer counted, the faulted run must terminate on
# the first self-switch (the `TEST FAIL` verdict above). A self-switch would
# repeat the VM id across two consecutive `[switch]` lines, so assert that never
# happens — it catches a regression that re-enables self-switch counting.
prev_vm=""
while IFS= read -r line; do
    vm="$(printf '%s\n' "$line" \
        | sed -n 's/.*\[switch [0-9][0-9]*\] vm=\([0-9][0-9]*\).*/\1/p')"
    [ -n "$vm" ] || continue
    if [ "$vm" = "$prev_vm" ]; then
        echo "FAIL: consecutive switch lines for vm=$vm (self-switch was counted)" >&2
        exit 1
    fi
    prev_vm="$vm"
done < "$LOG"

echo "PASS: injected stage-2 fault surfaced as guest fault + TEST FAIL" >&2
rm -f "$LOG"
exit 0
