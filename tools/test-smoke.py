#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Deterministic four-VM smoke test using the all-stub qemu-4vm config.

Builds the hypervisor with the test-run feature (no guest artifacts), boots
the four-VM configuration, and requires the deterministic test-run verdict
after exactly 12 scheduling rounds.  The marker strings come from the scenario
metadata so the scenario definition stays the single source of truth.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio, uart = logs / "stdio.log", logs / "uart.log"
    for path in (stdio, uart):
        path.write_text("")
    proc = tl.start_qemu(kernel, item, stdio, uart, semihosting=True)
    try:
        tl.wait_for(
            [stdio, uart],
            [
                'vms=4',
                'primacy',
                'service',
                'guest1',
                'guest2',
                'TEST PASS (rounds = 12)',
            ],
            item["timeout_s"],
            name,
            forbidden=("TEST FAIL", "guest fault", "unexpected EL2 exception"),
        )
        rc = tl.wait_exit(proc, 15, name)
        if rc != 0:
            tl.print_tail([stdio, uart], name)
            print(f"{name}: expected semihosting exit 0, got {rc}", file=sys.stderr)
            return tl.finish(name, 1)
    finally:
        tl.stop(proc)
    print(f"{name}: 4-VM banner, 12-round deterministic TEST PASS", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
