#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
# fp-audit.sh — disassembly audit: confirm the ARM64 artifacts contain no
# floating-point / SIMD / SVE instructions.
#
# Why this check exists:
#   The hypervisor runs at EL2. As long as its code executes no FP/SIMD instruction,
#   the guest's floating-point state (V0–V31, FPCR, FPSR) survives the
#   "trap into EL2 → return to guest" round trip untouched, so the trap path never
#   has to save/restore it. The moment EL2 code touches FP/SIMD registers (even a
#   NEON sequence the compiler emits for memcpy / struct copies), it corrupts the
#   guest's floating-point context.
#
#   Note that CPTR_EL2.TFP only traps FP/SIMD access from EL0/EL1 — it does NOT
#   cover EL2 itself — so this static audit is the only guarantee that the
#   hypervisor never touches floating-point state.
#
# Only executable sections (TEXT: .text / .text.boot / .vectors, ...) are
# disassembled; data sections (e.g. the embedded guest-stub, eh_frame) are bytes,
# not instructions, and disassembling them would produce false FP/SIMD hits.
#
# Usage:
#   tools/fp-audit.sh                       # auto-scan final ELFs under ./target and repo-root target
#   tools/fp-audit.sh path/to/kernel.elf    # audit specific file(s)
#   tools/fp-audit.sh -v path/to/kernel.elf # also print the per-file instruction count
#
# Exit codes: 0 = clean; 1 = FP/SIMD/SVE found; 2 = usage error or no auditable file.

set -euo pipefail

verbose=0
files=()
for arg in "$@"; do
    case "$arg" in
        -v|--verbose) verbose=1 ;;
        -h|--help)
            awk 'NR > 2 { if ($0 ~ /^set -euo/) exit; sub(/^# ?/, ""); print }' "$0"
            exit 0
            ;;
        -*)
            echo "fp-audit: unknown option $arg (-h for usage)" >&2
            exit 2
            ;;
        *) files+=("$arg") ;;
    esac
done

# ---- locate llvm-objdump -----------------------------------------------------
# Prefer the copy shipped with the active toolchain (same version as the compiler,
# consistent mnemonic format), then llvm-objdump on PATH, then GNU objdump.
find_objdump() {
    local rustc_bin
    rustc_bin=$(command -v rustc || true)
    if [ -n "$rustc_bin" ]; then
        local sysroot host
        sysroot=$("$rustc_bin" --print sysroot)
        host=$("$rustc_bin" -vV | sed -n 's/^host: //p')
        if [ -x "$sysroot/lib/rustlib/$host/bin/llvm-objdump" ]; then
            echo "$sysroot/lib/rustlib/$host/bin/llvm-objdump"
            return
        fi
    fi
    if command -v llvm-objdump >/dev/null 2>&1; then
        command -v llvm-objdump
        return
    fi
    if command -v objdump >/dev/null 2>&1; then
        command -v objdump
        return
    fi
    return 1
}

OBJDUMP=$(find_objdump) || {
    echo "fp-audit: cannot find llvm-objdump or objdump (check the Rust toolchain install)" >&2
    exit 2
}

# Both objdump variants support --no-show-raw-insn (drops the hex byte column,
# making parsing more robust).
if "$OBJDUMP" --help 2>/dev/null | grep -q -- "--no-show-raw-insn"; then
    DISASM_ARGS=(-d --no-show-raw-insn)
else
    DISASM_ARGS=(-d)
fi

# ---- auto-discover artifacts -------------------------------------------------
if [ ${#files[@]} -eq 0 ]; then
    repo_root=$(cd "$(dirname "$0")/.." && pwd)
    search_dirs=()
    [ -d "$PWD/target" ] && search_dirs+=("$PWD/target")
    [ -d "$repo_root/target" ] && search_dirs+=("$repo_root/target")
    if [ ${#search_dirs[@]} -eq 0 ]; then
        echo "fp-audit: no target/ in the current directory or repo root; build first or pass an ELF path" >&2
        exit 2
    fi
    while IFS= read -r f; do
        # Only accept finally-linked ELF executables:
        #   floating-point code inside .o units (e.g. core/alloc's float formatting)
        #   does not represent the final artifact; those sections are reclaimed by
        #   --gc-sections at link time, so the audit target must be the ELF.
        if file "$f" 2>/dev/null | grep -q "ELF 64-bit LSB executable.*ARM aarch64"; then
            files+=("$f")
        fi
    done < <(find "${search_dirs[@]}" -type f -path "*aarch64-unknown-none*" \
                  ! -name "*.d" ! -name "*.rlib" ! -name "*.rmeta" 2>/dev/null | sort -u)
    if [ ${#files[@]} -eq 0 ]; then
        echo "fp-audit: no aarch64-unknown-none ELF artifacts under target/" >&2
        echo "          build first (e.g. cargo build --release) or pass an ELF path" >&2
        exit 2
    fi
fi

# ---- violation rules ----------------------------------------------------------
# Only the mnemonic and operand columns are considered:
#   1) mnemonic starting with 'f': fadd/fsub/fmul/fdiv/fmov/fcmp/fcvt/fmla/frint*...
#   2) operands containing FP/SIMD/SVE registers: q/d/s/h/b (scalar float), v (SIMD),
#      z/p (SVE); word boundaries exclude false positives from integer registers
#      such as sp/x29;
#   3) explicit reads/writes of the floating-point control register: msr/mrs fpcr|fpsr.
FP_REG_RE='(^|[^[:alnum:]_.])([qdsvh]|z|p)[0-9]{1,2}([^[:alnum:]_]|$)'

violations=0
scanned=0

for f in "${files[@]}"; do
    if [ ! -f "$f" ]; then
        echo "fp-audit: file not found: $f" >&2
        exit 2
    fi
    if ! file "$f" 2>/dev/null | grep -q "ELF.*ARM aarch64"; then
        echo "fp-audit: not an ARM64 ELF file: $f" >&2
        exit 2
    fi

    # Disassemble executable (TEXT) sections only. Data-section bytes are not
    # instructions and would produce false FP/SIMD hits. If an ELF has no section
    # flagged TEXT (rare), fall back to .text.
    sections=$("$OBJDUMP" -h "$f" 2>/dev/null | awk '$NF == "TEXT" { print $2 }')
    if [ -z "$sections" ]; then
        sections=".text"
    fi

    all_results=""
    for sec in $sections; do
        sec_results=$("$OBJDUMP" "${DISASM_ARGS[@]}" --section="$sec" "$f" 2>/dev/null | awk -v re="$FP_REG_RE" '
            # Only parse instruction lines shaped like "  40080000:        ldr     x0, [x1]"
            match($0, /^[ \t]*[0-9a-f]+:[ \t]+/) == 0 { next }
            {
                addr = substr($0, RSTART, RLENGTH)
                gsub(/[ \t:]/, "", addr)
                line = substr($0, RSTART + RLENGTH)
                n = split(line, parts, "\t")
                mnem = parts[1]
                sub(/[ \t]+$/, "", mnem)
                # Handle objdump without --no-show-raw-insn: the first column is then
                # the 8-hex-digit machine word (AArch64 instructions are fixed 4 bytes)
                # and the real mnemonic is in the next column.
                if (mnem ~ /^[0-9a-f]{8}$/ && n > 1) {
                    mnem = parts[2]
                    sub(/[ \t]+$/, "", mnem)
                    operands = (n > 2) ? parts[3] : ""
                } else {
                    operands = (n > 1) ? parts[2] : ""
                }
                if (mnem == "") next
                total++

                display = mnem
                if (operands != "") display = display " " operands

                fp_mnem = (mnem ~ /^f[a-z0-9]+$/)
                fp_reg  = (operands ~ re)
                fp_ctrl = ((mnem == "msr" || mnem == "mrs") && operands ~ /(^|[^[:alnum:]_])(fpcr|fpsr)([^[:alnum:]_]|$)/)
                if (fp_mnem || fp_reg || fp_ctrl) printf "H\t%s\t%s\n", addr, display
            }
            END { printf "T\t%d\n", total }
        ')
        all_results="${all_results}${sec_results}"$'\n'
    done

    total=$(printf '%s\n' "$all_results" | sed -n 's/^T\t//p' | awk '{s+=$1} END {print s+0}')
    hits=$(printf '%s\n' "$all_results" | sed -n 's/^H\t//p')
    count=$(printf '%s\n' "$hits" | grep -c . || true)
    scanned=$((scanned + 1))

    if [ "$count" -gt 0 ]; then
        echo "fp-audit: FAIL $f ($total instructions, $count hits)"
        printf '%s\n' "$hits" | awk -F'\t' '{ printf "  %-12s %s\n", $1, $2 }'
    elif [ "$verbose" -eq 1 ]; then
        echo "fp-audit: OK $f ($total instructions, 0 FP/SIMD)"
    fi
    violations=$((violations + count))
done

if [ "$violations" -gt 0 ]; then
    echo "fp-audit: scanned $scanned file(s), found $violations FP/SIMD/SVE instruction(s)." >&2
    echo "          hypervisor code must never touch FP/SIMD: check for f32/f64 usage," >&2
    echo "          for calls to vectorizable memcpy/memset, or disable the vectorization." >&2
    exit 1
fi

if [ "$verbose" -eq 0 ]; then
    echo "fp-audit: OK scanned $scanned file(s), no FP/SIMD/SVE instructions found."
fi
exit 0
