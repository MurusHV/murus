#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM mixed IPC scenario entry (batch 3).

Boots primacy (stub), service (Linux, no IPC endpoints), guest1 (Linux) and
guest2 (Linux, 2 vCPU under TDM) with the six static unidirectional channels and
asserts the paired send/receive evidence for every channel:

  ch0 primacy -> guest1     ch3 guest2 -> primacy
  ch1 guest1 -> primacy     ch4 guest1 -> guest2
  ch2 primacy -> guest2     ch5 guest2 -> guest1

Every success line must appear exactly once, which proves that multi-vCPU TDM
delivery for guest2 neither drops nor duplicates a doorbell.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

# One sender-side and one receiver-side marker per static channel.
CHANNELS = {
    "ch0 primacy->guest1": (
        "[primacy] ipc sent c0",
        "[guest1] [ipc-linux] recv PASS channel=0 from=0",
    ),
    "ch1 guest1->primacy": (
        "[guest1] [ipc-linux] send PASS channel=1 to=0",
        "[primacy] ipc recv c1 m2-c1",
    ),
    "ch2 primacy->guest2": (
        "[primacy] ipc sent c2",
        "[guest2] [ipc-linux] recv PASS channel=2 from=0",
    ),
    "ch3 guest2->primacy": (
        "[guest2] [ipc-linux] send PASS channel=3 to=0",
        "[primacy] ipc recv c3 m3-c3",
    ),
    "ch4 guest1->guest2": (
        "[guest1] [ipc-linux] send PASS channel=4 to=3",
        "[guest2] [ipc-linux] recv PASS channel=4 from=2",
    ),
    "ch5 guest2->guest1": (
        "[guest2] [ipc-linux] send PASS channel=5 to=2",
        "[guest1] [ipc-linux] recv PASS channel=5 from=3",
    ),
}

FORBIDDEN = (
    "[ipc-linux] send FAIL",
    "[ipc-linux] recv FAIL",
    "[primacy] ipc error",
    "[primacy] ipc FAIL",
    "linux ipc test exit 1",
    "linux ipc test: FAIL",
    "unexpected EL2 exception",
    "Kernel panic",
)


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

    markers = [
        "vms=4",
        *tl.role_wait_markers(item["config"]),
        "[service] linux booted",
        "[service] service VM staying alive",
        "[guest1] linux booted",
        "[guest2] linux booted",
        "[primacy] guest",
        # The IPC stub must retain the same periodic liveness heartbeat as the
        # other stub roles; its first period is five seconds.
        "[primacy] stub alive uptime=5s",
        "[guest1] linux ipc test exit 0",
        "[guest2] linux ipc test exit 0",
    ]
    for sender, receiver in CHANNELS.values():
        markers += [sender, receiver]

    proc = tl.start_qemu(kernel, item, stdio, uart)
    try:
        tl.wait_for(
            [stdio, uart],
            markers,
            item["timeout_s"],
            name,
            forbidden=FORBIDDEN,
        )
    finally:
        tl.stop(proc)

    text = uart.read_text(errors="replace")
    if tl.has_marker(text, "[service] [ipc-linux]") or "[service] linux ipc test" in text:
        print_tail = "\n".join(text.splitlines()[-40:])
        raise AssertionError(
            "service VM must have no IPC endpoints and must not run the IPC test\n"
            + print_tail
        )
    for label, (sender, receiver) in CHANNELS.items():
        for marker in (sender, receiver):
            count = tl.count_marker(text, marker)
            if count != 1:
                raise AssertionError(
                    f"{name}: {label}: expected exactly one {marker!r}, saw {count}"
                )
    print(
        f"{name}: 6 static channels paired; primacy stub + service/guest1/guest2 alive; "
        "every doorbell delivered exactly once under guest2 2-vCPU TDM",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
