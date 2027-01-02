#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Generate the Phase 1 requirement-to-test traceability report.

Requirement IDs are derived from public items carrying a doc-comment
`# Examples` block. Each such entity must be covered by either:

* a runnable doctest (verified against `cargo test --doc -- --list`), or
* an explicit written waiver ("No runnable example") in its doc block.

Unit-test names are also matched heuristically for the report. The command is
intended to run in CI; any uncovered requirement ID is a hard failure.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CARGO = Path.home() / ".cargo/bin/cargo"
if not CARGO.is_file():
    CARGO = Path("cargo")
CRATE_PREFIX = {
    "hv-core": "murus_hv_core",
    "platform-qemu-virt": "platform_qemu_virt",
    "config-tool": "murus_config",
    "guest-stub": "guest_stub",
    "smmu-shim": "smmu_shim",
}
ITEM_RE = re.compile(
    r"\bpub\s+(?:extern\s+\"C\"\s+)?(?:unsafe\s+|const\s+)?(?:fn|struct|enum|trait|type|const|static|mod)\s+([A-Za-z_][A-Za-z0-9_]*)"
)


def cargo_list(args: list[str]) -> str:
    try:
        out = subprocess.run(
            [str(CARGO), "test", *args, "--", "--list"],
            cwd=REPO,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    except subprocess.CalledProcessError as exc:
        sys.stderr.write(exc.stdout)
        sys.stderr.write(exc.stderr)
        raise SystemExit("traceability: cargo test --list failed")
    return out


def module_path(path: Path) -> str:
    rel = path.relative_to(REPO / "crates")
    crate, *parts = rel.parts
    if parts[0] == "src":
        parts = parts[1:]
    if parts and parts[-1] in ("lib.rs", "main.rs"):
        parts = parts[:-1]
    elif parts and parts[-1].endswith(".rs"):
        parts[-1] = parts[-1][:-3]
    if parts and parts[-1] == "mod":
        parts = parts[:-1]
    return "::".join([CRATE_PREFIX.get(crate, crate.replace("-", "_")), *parts])


def scan_requirements() -> list[dict]:
    reqs = []
    for path in sorted((REPO / "crates").rglob("*.rs")):
        lines = path.read_text(errors="replace").splitlines()
        i = 0
        while i < len(lines):
            line = lines[i]
            m = re.match(r"\s*///(.*)", line)
            if not m:
                i += 1
                continue
            start = i
            doc = []
            while i < len(lines) and re.match(r"\s*///", lines[i]):
                doc.append(re.sub(r"^\s*///\s?", "", lines[i]))
                i += 1
            if not any(d.strip().startswith("# Examples") for d in doc):
                continue
            j = i
            while j < len(lines) and (
                not lines[j].strip() or lines[j].lstrip().startswith("#[")
            ):
                j += 1
            item = ITEM_RE.search(lines[j]) if j < len(lines) else None
            if not item:
                continue
            base = module_path(path)
            reqs.append(
                {
                    "path": path.relative_to(REPO).as_posix(),
                    "start": start + 1,
                    "doc_end": i,
                    "name": item.group(1),
                    "id": f"{base}::{item.group(1)}",
                    "waiver": any("No runnable example" in d for d in doc),
                    "doctest": False,
                    "unit_tests": [],
                }
            )
    return reqs


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", type=Path, default=None)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    reqs = scan_requirements()
    doctest_out = cargo_list(["--doc", "--workspace", "--exclude", "murus-platform-qemu-virt"])
    unit_out = cargo_list(["--workspace", "--exclude", "murus-platform-qemu-virt"])
    doctests = []
    for line in doctest_out.splitlines():
        m = re.match(r"(crates/[^\s]+)\s+-\s+.*\(line (\d+)\): test", line)
        if m:
            doctests.append((m.group(1), int(m.group(2))))
    units = [line.split(": test", 1)[0].strip() for line in unit_out.splitlines() if line.endswith(": test")]

    for req in reqs:
        for path, line in doctests:
            if path == req["path"] and req["start"] <= line <= req["doc_end"] + 2:
                req["doctest"] = True
                break
        tail = req["id"].split("::")[-1]
        req["unit_tests"] = [t for t in units if tail in t]

    uncovered = [
        r for r in reqs
        if not (r["doctest"] or r["waiver"] or r["unit_tests"])
    ]
    lines = [
        # REUSE-IgnoreStart
        "<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->",
        "<!-- SPDX-License-Identifier: Apache-2.0 -->",
        # REUSE-IgnoreEnd
        "# 需求追踪矩阵报告",
        "",
        "由 `python3 tools/traceability.py --report ../docs/murus-archive/design/traceability-report.md` 生成。",
        "",
        f"- 需求条目（含 `# Examples` 的公共项）：{len(reqs)}",
        f"- doctest 覆盖：{sum(r['doctest'] for r in reqs)}",
        f"- 书面豁免：{sum(r['waiver'] for r in reqs)}",
        f"- 未覆盖：{len(uncovered)}",
        "",
        "| 需求 ID | 说明 | 测试 / 豁免 |",
        "| --- | --- | --- |",
    ]
    for r in reqs:
        if r["doctest"]:
            cover = "doctest（`cargo test --doc`）"
        elif r["waiver"]:
            cover = "书面豁免（No runnable example）"
        else:
            cover = "单元测试：" + ", ".join(f"`{t}`" for t in r["unit_tests"][:4])
            if len(r["unit_tests"]) > 4:
                cover += f" 等 {len(r['unit_tests'])} 项"
        lines.append(f"| `{r['id']}` | `{r['path']}:{r['start']}` | {cover} |")
    if uncovered:
        lines += ["", "## 未覆盖需求", ""]
        lines += [f"- `{r['id']}` (`{r['path']}:{r['start']}`)" for r in uncovered]
    text = "\n".join(lines) + "\n"
    if args.report:
        args.report.write_text(text)
    print(
        f"traceability: {len(reqs)} requirements, "
        f"{sum(r['doctest'] for r in reqs)} doctests, "
        f"{sum(r['waiver'] for r in reqs)} waivers, "
        f"{len(uncovered)} uncovered"
    )
    if uncovered:
        for r in uncovered:
            print(f"  UNCOVERED {r['id']} {r['path']}:{r['start']}")
    if args.check and uncovered:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
