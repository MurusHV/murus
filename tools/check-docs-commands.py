#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Check that user-facing documentation commands match the Makefile/scenarios.

The Makefile exposes only the top-level actions; every `make <target>` or
`make ... SCENARIO=<name>` in README.md and CONTRIBUTING.md must reference one
of those actions and an existing scenario metadata entry.
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ALLOWED = {"help", "build", "run", "test", "check", "debug", "clean"}
SCENARIO_RE = re.compile(r"\bSCENARIO=([A-Za-z0-9_.-]+)")
MAKE_RE = re.compile(r"\bmake(?:\s+([A-Za-z0-9_]+=[^\s`]+))*\s+([A-Za-z0-9_-]+)")


def main() -> int:
    data = json.loads((ROOT / "scenarios.json").read_text())
    scenarios = {item["scenario"] for item in data["scenarios"]}
    errors = []
    for rel in (
        "README.md",
        "CONTRIBUTING.md",
        "doc/README.md",
        "doc/user/quickstart.md",
        "doc/user/scenarios.md",
        "doc/user/console.md",
        "doc/user/troubleshooting.md",
    ):
        path = ROOT / rel
        if not path.exists():
            continue
        for lineno, line in enumerate(path.read_text().splitlines(), 1):
            for match in MAKE_RE.finditer(line):
                target = match.group(2)
                if target in ("-C", "-f", "-j"):
                    continue
                if target not in ALLOWED:
                    errors.append(
                        f"{rel}:{lineno}: unknown make target {target!r} in {line.strip()!r}"
                    )
            for match in SCENARIO_RE.finditer(line):
                name = match.group(1)
                if name not in scenarios:
                    errors.append(
                        f"{rel}:{lineno}: unknown scenario {name!r} in {line.strip()!r}"
                    )
    if errors:
        print("docs commands: FAIL")
        for error in errors:
            print(f"  {error}")
        return 1
    print(
        "docs commands: PASS "
        f"({len(ALLOWED)} top-level actions, {len(scenarios)} scenarios)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
