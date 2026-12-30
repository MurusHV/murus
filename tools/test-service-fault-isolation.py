#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM service-fault-isolation scenario.

The service virtio backend exposes a test-only halt control port.  After
guest1's network, vsock and shared-register stress tests pass, guest1 must send
the halt request explicitly; the service VM then powers off.  Guest1 must
continue running after the backend stops and the unauthorized alias write must
be denied.  The assertions use the generic VM names from the scenario metadata;
batch 3 finalizes the IPC and batch 2 the SMMU portions of the shared checks.
"""
from __future__ import annotations

import argparse
import sys
import time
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
    deadline = time.monotonic() + item["timeout_s"]

    def remaining() -> float:
        return max(0.1, deadline - time.monotonic())

    failures = (
        "[guest1] isolation-1 stress: FAIL",
        "[guest1] isolation-2 service halt timeout",
        "[guest1] isolation-3 devmem failed",
        "[guest1] guest survived unauthorized write",
        "[guest1] net test: FAIL",
        "[guest1] vsock test: FAIL",
        "[guest1] isolation-2 halt request failed",
    )
    try:
        # Wait for service readiness and for the guest1 pre-halt self-tests in
        # causal order.  Only after these have passed may guest1 ask the
        # service VM to stop.
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                *tl.role_wait_markers(item["config"]),
                "[service] linux booted",
                "[murus-service] test halt control ready",
                "[guest1] linux booted",
                "[guest1] net test: PASS",
                "[guest1] vsock test: PASS",
                "[guest1] isolation-1 stress: PASS",
            ],
            remaining(),
            f"{name}: guest1 pre-halt checks and service readiness",
            forbidden=failures,
        )
        tl.wait_for(
            [stdio, uart],
            [
                "[guest1] isolation-2 halt request sent",
                "[murus-service] isolation-2 halt requested",
            ],
            remaining(),
            f"{name}: explicit guest1 -> service halt request",
            forbidden=failures,
        )
        # The backend is now expected to stop.  Assert the post-halt isolation
        # evidence, including the EL2 drop/fault markers, and retain every
        # original timeout guard.
        tl.wait_for(
            [stdio, uart],
            [
                "[guest1] isolation-2 service halt observed",
                "[guest1] isolation-2 guest still alive",
                "[guest1] isolation-3 unauthorized alias write",
                "[Murus] virtio write dropped: service backend halted",
                "[Murus] guest fault vm2",
            ],
            remaining(),
            f"{name}: post-halt isolation evidence",
            forbidden=failures,
        )
    finally:
        tl.stop(proc)
    print(
        f"{name}: service halt observed, guest1 survived, unauthorized write denied",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
