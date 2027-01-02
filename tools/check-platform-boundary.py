#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Static reverse-dependency check for the frozen platform trait boundary.

The platform crate may reference only items re-exported/public in
`murus_hv_core`'s crate root and public modules (ADR-002). This is a textual
check, not a substitute for the compiler; it catches accidental imports of
core-internal module paths and is wired into CI.
"""
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
LIB = REPO / "crates/hv-core/src/lib.rs"
PLATFORM_DIRS = [REPO / "crates/platform-qemu-virt/src", REPO / "crates/smmu-shim/src"]


def public_roots() -> set:
    text = LIB.read_text()
    # Stable platform contract only: the trait and its interrupt enum, the
    # generated configuration types, the core entry point, and the ADR-018
    # external-command/status contract types (platform-trait-1.3.0). Other
    # public modules are internal to hv-core and must not be imported.
    roots = {"Platform", "El2Irq", "config", "boot", "lifecycle"}
    # Keep the parser honest about the crate root actually exporting these.
    exports = set()
    for m in re.finditer(r"^pub\s+use\s+([^;]+);", text, re.M):
        exports.update(re.findall(r"([A-Za-z_][A-Za-z0-9_]*)", m.group(1)))
    for m in re.finditer(r"^pub\s+mod\s+(\w+)", text, re.M):
        exports.add(m.group(1))
    return roots & exports


def main() -> int:
    allowed = public_roots()
    bad = []
    for directory in PLATFORM_DIRS:
        if not directory.is_dir():
            continue
        for path in sorted(directory.rglob("*.rs")):
            for lineno, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
                for m in re.finditer(r"murus_hv_core::([A-Za-z_][A-Za-z0-9_]*)", line):
                    root = m.group(1)
                    if root not in allowed:
                        bad.append((path.relative_to(REPO).as_posix(), lineno, root))
    if bad:
        print("platform boundary: FAIL")
        for path, line, root in bad:
            print(f"  {path}:{line}: non-public/non-frozen root murus_hv_core::{root}")
        return 1
    print(f"platform boundary: PASS (public roots: {', '.join(sorted(allowed))})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
