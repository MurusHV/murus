#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
#
# Print the guest RAM size in MiB, taken from the single source of truth
# (`RAM_SIZE_MIB` in crates/platform-qemu-virt/src/memory.rs). Every `-m` entry
# point (Makefile and the Python runners through testlib.ram_mib) derives its
# value from here so they can never drift (C2 / N-18).
#
# Fails loudly (exit 1) if the constant cannot be derived, rather than silently
# falling back to a hard-coded value.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/crates/platform-qemu-virt/src/memory.rs"

RAM_MIB="$(sed -n 's/^const RAM_SIZE_MIB: u64 = \([0-9][0-9]*\);.*/\1/p' "$SRC")"

if [ -z "$RAM_MIB" ]; then
    echo "error: failed to derive RAM_SIZE_MIB from $SRC" >&2
    exit 1
fi

printf '%s\n' "$RAM_MIB"
