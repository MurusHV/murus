#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM virtio data-path scenario.

Uses the generic guest labels: the Linux guest's UART output is tagged by the
EL2 with the configured VM names.  The scenario requires the generic guest
net and vsock tests to pass under the guest1 tag while the service VM owns
the virtio backend.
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
                *tl.role_wait_markers(item["config"]),
                "[service] linux booted",
                "[guest1] linux booted",
                "[guest1] net test: PASS",
                "[guest1] vsock test: PASS",
            ],
            item["timeout_s"],
            name,
            forbidden=(
                "[guest1] net test: FAIL",
                "[guest1] vsock test: FAIL",
                "[guest1] guest fault",
                "unexpected EL2 exception",
                "Kernel panic",
            ),
        )
    finally:
        tl.stop(proc)
    print(f"{name}: generic guest labels; net/vsock PASS; no guest fault", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
