# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Set-equality gate between the source scanner and the unsafe inventory.

The probe (`tools/unsafe_sites.py --sites`) enumerates every `unsafe` landing
site in `crates/*/src/*.rs`. The inventory (`tools/unsafe-inventory.tsv`) is a
hand-maintained list that assigns each site a category, an evidence pointer,
and (for macro templates) an expansion count. This script asserts that the two
sets are identical, so any new or removed `unsafe` site that is not reflected in
the inventory fails CI — the F4 "inventory is authoritative" gate.

Exit codes: 0 = pass, 1 = mismatch or malformed inventory.
"""

from __future__ import annotations

import subprocess
import sys
from collections import defaultdict
from pathlib import Path

INVENTORY_PATH = Path(__file__).resolve().parent / "unsafe-inventory.tsv"
VALID_CATEGORIES = {"mmio", "asm", "raw-ptr", "macro-template", "extern-asm-decl"}


def normalize_file(crate: str, file: str) -> str:
    """Reduce the probe's workspace path to the crate-relative path used in the
    inventory (e.g. `crates/hv-core/src/boot.rs` -> `boot.rs`)."""
    marker = f"/{crate}/src/" if f"/{crate}/src/" in file else "/src/"
    if marker in file:
        return file.split(marker, 1)[1]
    return file


def probe_sites() -> list[tuple[str, str, str, str]]:
    """Run the probe and return `(crate, file, fn, kind)` per site, in the
    probe's stable (sorted) order."""
    probe = Path(__file__).resolve().parent / "unsafe_sites.py"
    out = subprocess.check_output([sys.executable, str(probe), "--sites"], text=True)
    rows: list[tuple[str, str, str, str]] = []
    for line in out.splitlines():
        if not line or line.startswith("#"):
            continue
        crate, file, fn, kind, _line = line.split("\t")[:5]
        rows.append((crate, normalize_file(crate, file), fn, kind))
    return rows


def keyed(rows: list[tuple[str, str, str, str]]) -> set[tuple[str, str, str, str, int]]:
    """Assign a stable per-group sequence number to disambiguate repeated
    (crate, file, fn, kind) tuples, mirroring the inventory's `seq` column."""
    counts: dict[tuple[str, str, str, str], int] = defaultdict(int)
    result: set[tuple[str, str, str, str, int]] = set()
    for row in rows:
        counts[row] += 1
        result.add((*row, counts[row]))
    return result


def load_inventory() -> tuple[set[tuple[str, str, str, str, int]], list[dict]]:
    # Skip `#` comment lines (SPDX header) and blank lines.
    rows = [
        l for l in INVENTORY_PATH.read_text().splitlines()
        if l.strip() and not l.startswith("#")
    ]
    header = rows[0].split("\t")
    assert header[:5] == ["crate", "file", "fn", "kind", "seq"], f"bad header: {header}"
    keys: set[tuple[str, str, str, str, int]] = set()
    entries: list[dict] = []
    for line in rows[1:]:
        if not line.strip():
            continue
        parts = line.split("\t")
        if len(parts) != 8:
            print(f"MALFORMED inventory row (expected 8 cols): {line!r}", file=sys.stderr)
            sys.exit(1)
        crate, file, fn, kind, seq, category, evidence, expansion = parts
        key = (crate, file, fn, kind, int(seq))
        if key in keys:
            print(f"DUPLICATE inventory key: {key}", file=sys.stderr)
            sys.exit(1)
        keys.add(key)
        entries.append(
            {
                "key": key,
                "category": category,
                "evidence": evidence,
                "expansion": expansion,
            }
        )
    return keys, entries


def main() -> int:
    actual = keyed(probe_sites())
    expected, entries = load_inventory()

    # F4 hard gate: every site must be inventoried, every inventory row must
    # correspond to a real site (set equality, not just subset).
    only_in_code = actual - expected
    only_in_inventory = expected - actual
    if only_in_code or only_in_inventory:
        if only_in_code:
            print("SITES IN CODE BUT NOT IN INVENTORY:")
            for k in sorted(only_in_code):
                print(f"  {k}")
        if only_in_inventory:
            print("SITES IN INVENTORY BUT NOT IN CODE:")
            for k in sorted(only_in_inventory):
                print(f"  {k}")
        print(f"FAIL: {len(actual)} code sites vs {len(expected)} inventory rows")
        return 1

    # Every row must carry a valid category and a non-empty evidence pointer.
    for e in entries:
        if e["category"] not in VALID_CATEGORIES:
            print(f"INVALID category {e['category']!r} for {e['key']}", file=sys.stderr)
            return 1
        if not e["evidence"] or e["evidence"] in {"-", "?"}:
            print(f"EMPTY evidence for {e['key']}", file=sys.stderr)
            return 1

    print(f"OK: {len(actual)} unsafe sites match the inventory exactly")
    return 0


if __name__ == "__main__":
    sys.exit(main())
