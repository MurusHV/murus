#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM mixed IPC scenario entry.

The configuration boots primacy (stub) and service/guest1/guest2 (Linux) with
the static IPC channels.  Batch 1 keeps this entry runnable with the generic
VM labels and records the observed send/receive evidence; the full six-pair
IPC acceptance belongs to batch 3.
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
    proc = tl.start_qemu(kernel, item, stdio, uart)
    try:
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                "[service] linux booted",
                "[guest1] linux booted",
                "[guest2] linux booted",
                "[ipc-linux] send PASS",
                "[ipc-linux] recv PASS",
            ],
            item["timeout_s"],
            name,
            forbidden=(
                "[ipc-linux] send FAIL",
                "[ipc-linux] recv FAIL",
                "FAIL (no /dev/murus-ipc",
                "linux ipc test exit 1",
                "unexpected EL2 exception",
                "Kernel panic",
            ),
        )
    finally:
        tl.stop(proc)
    print(f"{name}: 4-VM boot and generic IPC send/receive evidence", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
