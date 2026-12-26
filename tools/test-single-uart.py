#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM single-UART scenario entry.

Batch 1 establishes the four-VM configuration, scenario metadata and a runnable
entry: the generic service and guest1 Linux images must boot in the four-VM
layout.  Single-UART routing, escape and interactive tty assertions are owned
by batch 4; this script does not claim those checks.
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
    print(f"{name}: batch 1 entry checks only; full single-UART semantics in batch 4", flush=True)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio, uart = logs / "stdio.log", logs / "uart.log"
    for path in (stdio, uart):
        path.write_text("")
    proc = tl.start_qemu(kernel, item, stdio, uart)
    try:
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                "[service] linux booted",
                "[guest1] linux booted",
            ],
            item["timeout_s"],
            name,
            forbidden=("unexpected EL2 exception", "Kernel panic"),
        )
    finally:
        tl.stop(proc)
    print(f"{name}: four-VM layout boots for the single-UART entry", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
