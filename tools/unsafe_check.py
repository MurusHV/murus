# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Set-equality gate between the source scanner and the unsafe inventory.

The probe (`tools/unsafe_sites.py --sites`) enumerates every `unsafe` landing
site in `crates/*/src/*.rs`. The inventory (`tools/unsafe-inventory.tsv`) is a
hand-maintained list that assigns each site a category, an evidence pointer,
and (for macro templates) an expansion count. This script asserts that the two
sets are identical, so any new or removed `unsafe` site that is not reflected in
the inventory fails CI — the F4 "inventory is authoritative" gate.

Beyond set equality, every row must survive three extra checks (round-4 F4
upgrade):

1. **crate whitelist** — `unsafe` is permitted only in `hv-core` and
   `platform-qemu-virt` (ADR-005); a site in any other crate fails.
2. **evidence resolvability** — `self # Safety` requires the host fn to carry a
   `/// # Safety` doc section; `self // SAFETY` requires an inline `// SAFETY:`
   comment in the host fn body. `macro template (...)` is reserved for
   `UNATTRIBUTED` macro-template rows.
3. **category semantics** — `extern-asm-decl` must match `extern`/`asm`/
   `global_asm` in the source line; `call` must be a plain function call (no
   `asm`/`extern`/`volatile`/`*`).

Exit codes: 0 = pass, 1 = mismatch or malformed inventory.
"""

from __future__ import annotations

import sys
from collections import defaultdict
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
INVENTORY_PATH = TOOLS / "unsafe-inventory.tsv"
VALID_CATEGORIES = {
    "mmio",
    "asm",
    "raw-ptr",
    "macro-template",
    "extern-asm-decl",
    "call",
}
ALLOWED_CRATES = {"hv-core", "platform-qemu-virt"}

# Reuse the probe's textual function-boundary scanner so evidence/category
# validation locates the host fn exactly the way the probe does.
sys.path.insert(0, str(TOOLS))
import unsafe_sites  # noqa: E402


def normalize_file(crate: str, file: str) -> str:
    """Reduce the probe's workspace path to the crate-relative path used in the
    inventory (e.g. `crates/hv-core/src/boot.rs` -> `boot.rs`)."""
    marker = f"/{crate}/src/"
    if marker in file:
        return file.split(marker, 1)[1]
    return file


def probe_sites() -> list[tuple[str, str, str, str, int]]:
    """Return `(crate, file, fn, kind, line)` per site (1-based line), in the
    probe's stable order."""
    rows = unsafe_sites.collect(ROOT)
    sites: list[tuple[str, str, str, str, int]] = []
    for crate, rel, _t, _u, raw in rows:
        for idx, kind, owner in raw:
            if kind == "unsafe-attr":
                continue
            sites.append((crate, normalize_file(crate, rel), owner, kind, idx + 1))
    return sites


def keyed(rows: list[tuple[str, str, str, str, int]]) -> dict[tuple[str, str, str, str, int], int]:
    """Assign a stable per-group sequence number to disambiguate repeated
    (crate, file, fn, kind) tuples, mirroring the inventory's `seq` column.
    Returns a map from the inventory key to the 1-based source line."""
    counts: dict[tuple[str, str, str, str], int] = defaultdict(int)
    result: dict[tuple[str, str, str, str, int], int] = {}
    for row in rows:
        base = row[:4]
        counts[base] += 1
        result[(*base, counts[base])] = row[4]
    return result


def load_inventory() -> tuple[set[tuple[str, str, str, str, int]], list[dict]]:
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


def read_source(crate: str, file: str) -> list[str]:
    """Read the source file for `(crate, file)`, normalizing the inventory's
    crate-relative path back to a workspace path."""
    path = ROOT / "crates" / crate / "src" / file
    return path.read_text().splitlines()


def has_safety_doc(lines: list[str], fn_start: int) -> bool:
    """Whether the fn whose signature is at 0-based `fn_start` has a `///` doc
    comment containing `# Safety` (skipping `#[...]` attributes and blanks)."""
    i = fn_start - 1
    while i >= 0:
        s = lines[i].strip()
        if s.startswith("///"):
            if "# Safety" in s:
                return True
            i -= 1
            continue
        if s.startswith("#[") or s == "":
            i -= 1
            continue
        break
    return False


def has_safety_inline(lines: list[str], fn_start: int, fn_end: int) -> bool:
    """Whether the fn body `[fn_start, fn_end]` contains an inline `// SAFETY:`."""
    for j in range(fn_start, fn_end + 1):
        if "// SAFETY:" in lines[j]:
            return True
    return False


def find_host(fns: list, name: str, line0: int):
    """Return `(start, end)` of the fn named `name` whose 0-based range contains
    `line0`, or `None`."""
    for s, e, n, _su in fns:
        if n == name and s <= line0 <= e:
            return s, e
    return None


def validate_entry(e: dict, key_to_line: dict) -> int:
    """Validate one inventory entry. Returns 0 on success, 1 on failure."""
    crate, file, fn, kind, seq = e["key"]
    category = e["category"]
    evidence = e["evidence"]

    # 1. crate whitelist.
    if crate not in ALLOWED_CRATES:
        print(f"CRATE {crate!r} not in ALLOWED_CRATES for {e['key']}", file=sys.stderr)
        return 1

    # 2. category validity.
    if category not in VALID_CATEGORIES:
        print(f"INVALID category {category!r} for {e['key']}", file=sys.stderr)
        return 1

    # 3. evidence non-empty.
    if not evidence or evidence in {"-", "?"}:
        print(f"EMPTY evidence for {e['key']}", file=sys.stderr)
        return 1

    # Macro-template rows are UNATTRIBUTED (no host fn to resolve); nothing
    # else may use that evidence form.
    if evidence.startswith("macro template"):
        if fn != "UNATTRIBUTED":
            print(f"macro-template evidence on non-UNATTRIBUTED row {e['key']}", file=sys.stderr)
            return 1
        return 0

    if fn == "UNATTRIBUTED":
        print(f"UNATTRIBUTED row {e['key']} must use macro-template evidence", file=sys.stderr)
        return 1

    line = key_to_line.get(e["key"])
    if line is None:
        print(f"NO SOURCE LINE for {e['key']}", file=sys.stderr)
        return 1

    lines = read_source(crate, file)
    fns = unsafe_sites.find_functions(lines)
    host = find_host(fns, fn, line - 1)
    if host is None:
        print(f"HOST FN {fn!r} not found for {e['key']}", file=sys.stderr)
        return 1
    fn_start, fn_end = host
    site_line = lines[line - 1]

    # 4. evidence resolvability.
    if evidence == "self # Safety":
        if not has_safety_doc(lines, fn_start):
            print(f"evidence 'self # Safety' but {fn!r} lacks '/// # Safety' ({crate}/{file})", file=sys.stderr)
            return 1
    elif evidence == "self // SAFETY":
        if not has_safety_inline(lines, fn_start, fn_end):
            print(f"evidence 'self // SAFETY' but {fn!r} lacks '// SAFETY:' ({crate}/{file})", file=sys.stderr)
            return 1
    else:
        print(f"UNRECOGNIZED evidence {evidence!r} for {e['key']}", file=sys.stderr)
        return 1

    # 5. category semantics.
    code, _blk = unsafe_sites.strip_comments(site_line, False)
    if category == "extern-asm-decl":
        if not any(tok in code for tok in ("extern", "asm", "global_asm")):
            print(f"category 'extern-asm-decl' but source line lacks extern/asm: {site_line.strip()!r}", file=sys.stderr)
            return 1
    elif category == "call":
        if "(" not in code or any(tok in code for tok in ("asm", "extern", "volatile", "*", "addr_of")):
            print(f"category 'call' but source line is not a plain call: {site_line.strip()!r}", file=sys.stderr)
            return 1

    return 0


def main() -> int:
    key_to_line = keyed(probe_sites())
    actual = set(key_to_line.keys())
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

    for e in entries:
        if validate_entry(e, key_to_line):
            return 1

    print(f"OK: {len(actual)} unsafe sites match the inventory exactly")
    return 0


if __name__ == "__main__":
    sys.exit(main())
