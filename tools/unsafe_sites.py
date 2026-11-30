#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Unsafe-site probe (ported from the round-3 review evidence probe).

Purpose: provide a reproducible, self-verifying counting source for the F4
"unsafe landing-site inventory" gate. The accepted form is *set equality
between the source-scan landing sites and `tools/unsafe-inventory.tsv`*, so this
script's ``--sites`` output is the source of truth: every Rust ``unsafe`` use
must have one row in the inventory, and anything that cannot be attributed to a
function (macro templates, const contexts) is reported as ``UNATTRIBUTED`` —
never silently dropped.

Kind semantics (``--sites`` third column):
  ``unsafe-decl``   ``unsafe fn`` / ``unsafe extern "C" fn`` signature
  ``unsafe-block``  an ``unsafe {`` block
  ``unsafe-impl``   ``unsafe impl`` (none in this repository today)
  ``unsafe-other``  an inline ``unsafe`` keyword in none of the above forms
  ``unsafe-attr``   an attribute line (e.g. ``deny(unsafe_op_in_unsafe_fn)``);
                    a policy declaration, NOT a landing site, reported separately

Known limits (a counting source, not a soundness verdict):
  - brace balancing is textual: ``{``/``}`` inside string/char literals can
    disturb function boundaries (not observed in this repository);
  - ``unsafe`` inside a ``global_asm!`` string is not counted (it is not a Rust
    use site, but IS a bare-assembly operation — covered by the inventory's
    ``category`` column instead);
  - ``unsafe {`` inside a macro template is counted once at the definition, not
    at each expansion — so "definitions < actual uses"; the ``expansion`` column
    of the inventory carries the call-site multiplier (sysregs.rs mrs!/msr!).

Usage:
  python3 tools/unsafe_sites.py <murus-root> --density
  python3 tools/unsafe_sites.py <murus-root> --sites
"""
import re
import sys
from pathlib import Path

MODS = re.compile(
    r'^[ \t]*(?:pub(?:\([a-z]+\))?[ \t]+)?'
    r'(?:(?:const|async|unsafe|extern)\s+(?:"[^"]*"\s+)?)*'
    r'fn[ \t]+([A-Za-z_][A-Za-z0-9_]*)'
)
# Whether the signature line carries `unsafe` in its modifier sequence.
SIG_UNSAFE = re.compile(r'\bunsafe\b')


def strip_comments(line, in_block):
    """Drop ``//`` line comments and ``/* */`` block comments so comment text
    containing ``unsafe`` is never counted as code."""
    out = []
    i = 0
    blk = in_block
    while i < len(line):
        if blk:
            if line.startswith('*/', i):
                blk = False
                i += 2
                continue
            i += 1
            continue
        if line.startswith('//', i):
            break
        if line.startswith('/*', i):
            blk = True
            i += 2
            continue
        out.append(line[i])
        i += 1
    return ''.join(out), blk


def find_functions(lines):
    """Return ``[(start, end, name, sig_unsafe)]`` with ``end`` inclusive."""
    fns = []
    for i, raw in enumerate(lines):
        m = MODS.match(raw)
        if not m:
            continue
        code, blk = strip_comments(raw, False)
        depth = 0
        started = False
        end = i
        for j in range(i, len(lines)):
            c, blk = strip_comments(lines[j], blk)
            depth += c.count('{') - c.count('}')
            if '{' in c:
                started = True
            if started and depth <= 0:
                end = j
                break
        fns.append((i, end, m.group(1), bool(SIG_UNSAFE.search(code))))
    return fns


def classify(seg):
    s = seg.lstrip()
    if s.startswith('#'):
        # Attribute line: policy declaration, not an argument-obligation point.
        return 'unsafe-attr'
    if re.search(r'\bunsafe\s*\{', seg):
        return 'unsafe-block'
    if re.search(r'\bunsafe\s+(?:extern\s+"[^"]*"\s+)?fn\b', seg):
        return 'unsafe-decl'
    if re.search(r'\bunsafe\s+extern\b', seg):
        return 'unsafe-decl'
    if re.search(r'\bunsafe\s+impl\b', seg):
        return 'unsafe-impl'
    return 'unsafe-other'


def scan_file(path, root):
    lines = path.read_text().splitlines()
    fns = find_functions(lines)
    raw = []          # (line_idx, kind, fn_name)
    blk = False
    for i, seg in enumerate(lines):
        code, blk = strip_comments(seg, blk)
        if 'unsafe' not in code:
            continue
        kind = classify(code)
        owner = 'UNATTRIBUTED'
        best = None
        for s, e, name, _su in fns:
            if s <= i <= e:
                width = e - s
                if best is None or width < best:
                    best = width
                    owner = name
        raw.append((i, kind, owner))
    names = {n for _s, _e, n, _u in fns}
    unsafed = {o for _i, _k, o in raw if o != 'UNATTRIBUTED'}
    return len(fns), len(unsafed & names), raw, fns, path.relative_to(root).as_posix()


def collect(root):
    out = []
    for c in sorted((Path(root) / 'crates').iterdir()):
        src = c / 'src'
        if not src.is_dir():
            continue
        for p in sorted(src.rglob('*.rs')):
            if '/tests/' in str(p):
                continue
            t, u, raw, fns, rel = scan_file(p, Path(root))
            if t or raw:
                out.append((c.name, rel, t, u, raw))
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    mode = '--sites' if '--sites' in sys.argv else '--density'
    root = args[0] if args else '.'
    rows = collect(root)
    if mode == '--density':
        per = {}
        for crate, _rel, t, u, _raw in rows:
            a, b = per.get(crate, (0, 0))
            per[crate] = (a + t, b + u)
        gt = gu = 0
        for crate in sorted(per):
            t, u = per[crate]
            gt += t
            gu += u
            print(f'{crate:<22} fns {t:>3}  with-unsafe {u:>3}  density {100.0*u/t if t else 0:5.1f}%')
        print(f'{"total":<22} fns {gt:>3}  with-unsafe {gu:>3}  density {100.0*gu/gt:5.1f}%')
    else:
        print('# crate\tfile\tfn\tkind\tline')
        n = un = attr = 0
        for crate, rel, _t, _u, raw in rows:
            for idx, kind, owner in raw:
                if kind == 'unsafe-attr':
                    attr += 1
                    continue
                n += 1
                if owner == 'UNATTRIBUTED':
                    un += 1
                print(f'{crate}\t{rel}\t{owner}\t{kind}\t{idx + 1}')
        print(f'# landing-sites {n} (UNATTRIBUTED {un}: macro-template / const context, must still be in the inventory)')
        print(f'# attribute lines {attr} mentioning unsafe (policy declarations, not landing sites)')


if __name__ == '__main__':
    main()
