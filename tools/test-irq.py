#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM virtual interrupt admission scenario (batch 6, ADR-017 INV-7).

Route A: all four VMs run Linux role images.  primacy uses the single-vCPU
guest1 role image (the only one that carries the guest IRQ selftest), service
and guest2 use their own role images.  primacy owns a virtio-mmio net device
(SPI 49) and guest2 owns a virtio-mmio blk device (SPI 48); service and guest1
have no virtio device and demonstrate that those SPIs are not misdelivered.  The guest interrupt program checks GIC priority order, active
preemption and EOI on single-vCPU guests, exercises the HVC #6 negative
boundaries, and exchanges one SGI in each direction between guest2's two
vCPUs.  Every assertion below is made on a complete per-VM logical log, never
on a single grep of the interleaved console.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

VM_NAMES = ("primacy", "service", "guest1", "guest2")
TAGGED = re.compile(r"\[(primacy|service|guest1|guest2)\] ")
SPI_ROUTE = re.compile(r"^\[irq\] spi route vm=(\w+) intid=(\d+) count=(\d+)$", re.M)
OVERFLOW = re.compile(r"^\[irq\] overflow count=(\d+)$", re.M)


def split_vm_logs(text: str) -> dict[str, str]:
    """Extracts each VM's own tagged lines from the interleaved console.

    A VM line longer than the EL2 line buffer is flushed in two chunks without
    a leading newline for the second chunk, and another VM's tagged line can
    therefore begin mid-physical-line.  Scan every tag occurrence rather than
    only tags at the start of a line; a line's content ends at the next VM tag
    or newline so a split neighbor is never attributed to the previous VM.
    """
    out = {name: [] for name in VM_NAMES}
    text = tl.normalize_kernel_log(text)
    tags = list(TAGGED.finditer(text))
    for index, match in enumerate(tags):
        start = match.end()
        end = tags[index + 1].start() if index + 1 < len(tags) else len(text)
        newline = text.find("\n", start, end)
        if newline != -1:
            end = newline
        out[match.group(1)].append(text[start:end].rstrip("\r"))
    return {name: "\n".join(lines) for name, lines in out.items()}


def require(log: str, marker: str, context: str) -> None:
    if marker not in log:
        raise AssertionError(f"{context}: missing marker {marker!r}")


def require_exactly(log: str, marker: str, context: str, count: int = 1) -> None:
    seen = log.count(marker)
    if seen != count:
        raise AssertionError(
            f"{context}: expected {count} occurrence(s) of {marker!r}, saw {seen}"
        )


def assert_single_vcpu_vm(log: str, vm: str) -> None:
    ctx = f"{vm} virtual IRQ log"
    for marker in (
        "[irq] info version=1 vcpus=1 early_ok=1",
        "[irq] group1 disable state=ok",
        "[irq] prio order hi=10 lo=8",
        "[irq] preempt hi=10 preempted=8",
        "[irq] eoi intid=10 state=ok",
        "[irq] eoi intid=9 state=ok",
        "[irq] eoi intid=8 state=ok",
        "[irq] sgi send from_vcpu=0 to_vcpu=1 intid=8 status=INVALID",
        "[irq] sgi send from_vcpu=0 to_vcpu=0 intid=16 status=INVALID",
        "RESULT: PASS",
    ):
        require(log, marker, ctx)
    # The priority test must observe high/default/low strictly in that order.
    hi = log.index("[irq] eoi intid=10 state=ok")
    default = log.index("[irq] eoi intid=9 state=ok")
    low = log.index("[irq] eoi intid=8 state=ok")
    if not hi < default < low:
        raise AssertionError(
            f"{ctx}: expected eoi order high(10) < default(9) < low(8), "
            f"saw {hi}, {default}, {low}"
        )


def assert_guest2(log: str) -> None:
    ctx = "guest2 virtual IRQ log"
    for marker in (
        "[irq] info version=1 vcpus=2 early_ok=1",
        "[irq] group1 disable state=ok",
        "[irq] sgi send from_vcpu=0 to_vcpu=2 intid=8 status=INVALID",
        "[irq] sgi send from_vcpu=0 to_vcpu=0 intid=16 status=INVALID",
        "[irq] sgi send from_vcpu=0 to_vcpu=1 intid=9 status=NOT_READY",
        "[irq] sgi send from_vcpu=0 to_vcpu=1 intid=8 status=OK",
        "[irq] sgi send from_vcpu=1 to_vcpu=0 intid=9 status=OK",
        "[irq] sgi recv vcpu=0 intid=9 count=1",
        "[irq] sgi recv vcpu=1 intid=8 count=1",
        "RESULT: PASS",
    ):
        require(log, marker, ctx)
    # Bidirectional injection must happen exactly once in each direction and
    # each receive must be counted exactly once.
    require_exactly(
        log,
        "[irq] sgi send from_vcpu=0 to_vcpu=1 intid=8 status=OK",
        ctx,
    )
    require_exactly(
        log,
        "[irq] sgi send from_vcpu=1 to_vcpu=0 intid=9 status=OK",
        ctx,
    )
    require_exactly(log, "[irq] sgi recv vcpu=0 intid=9 count=1", ctx)
    require_exactly(log, "[irq] sgi recv vcpu=1 intid=8 count=1", ctx)
    if log.count("sgi recv") != 2:
        raise AssertionError(f"{ctx}: expected exactly two SGI receive markers")
    if re.search(r"sgi recv .* count=(?!1\b)\d+", log):
        raise AssertionError(f"{ctx}: a duplicate SGI reception was counted")


def parse_spi_routes(text: str) -> dict[tuple[str, int], int]:
    """Collects each route's cumulative delivery count.

    EL2 emits one marker per delivery with a monotonically increasing count;
    the last marker for a route is its total.
    """
    routes: dict[tuple[str, int], int] = {}
    for match in SPI_ROUTE.finditer(text):
        vm, intid, count = match.group(1), int(match.group(2)), int(match.group(3))
        key = (vm, intid)
        if key in routes and count <= routes[key]:
            raise AssertionError(
                f"non-increasing SPI route marker for {key}: {routes[key]} -> {count}"
            )
        routes[key] = count
    return routes


def assert_host_log(text: str) -> None:
    routes = parse_spi_routes(text)
    for key in (("primacy", 49), ("guest2", 48)):
        if key not in routes:
            raise AssertionError(f"host log: missing SPI route delivery {key}; saw {routes}")
        if routes[key] < 1:
            raise AssertionError(f"host log: SPI route {key} count was {routes[key]}")
    # service/guest1 own no virtio devices, so the two inspected SPIs must not
    # be attributed to them (non-misdelivery).
    for vm in ("service", "guest1"):
        for intid in (48, 49):
            if (vm, intid) in routes:
                raise AssertionError(f"host log: SPI {intid} misdelivered to {vm}")
        if any(route_vm == vm for route_vm, _ in routes):
            raise AssertionError(f"host log: unexpected routed SPI delivered to {vm}")

    overflows = [int(value) for value in OVERFLOW.findall(text)]
    if not overflows:
        raise AssertionError("host log: no '[irq] overflow count=' marker")
    if any(value != 0 for value in overflows):
        raise AssertionError(f"host log: non-zero overflow counts: {overflows}")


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
    role_markers = tl.role_markers(item["config"])
    try:
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                *[role["marker"] for role in role_markers],
                "[service] linux booted",
                "[primacy] linux booted",
                "[guest1] linux booted",
                "[guest2] linux booted",
                "[primacy] RESULT: PASS",
                "[guest1] RESULT: PASS",
                "[guest2] RESULT: PASS",
                "[irq] spi route vm=primacy intid=49 count=",
                "[irq] spi route vm=guest2 intid=48 count=",
                "[guest2] [irq] sgi send from_vcpu=0 to_vcpu=1 intid=8 status=OK",
                "[guest2] [irq] sgi send from_vcpu=1 to_vcpu=0 intid=9 status=OK",
                "[guest2] [irq] sgi recv vcpu=0 intid=9 count=1",
                "[guest2] [irq] sgi recv vcpu=1 intid=8 count=1",
            ],
            item["timeout_s"],
            name,
            forbidden=(
                "guest fault",
                "unexpected EL2 exception",
                "Kernel panic",
                "RESULT: FAIL",
            ),
        )
    finally:
        tl.stop(proc)

    text = "".join(p.read_text(errors="replace") for p in (stdio, uart))
    per_vm = split_vm_logs(text)
    for role in role_markers:
        expected = (
            "primacy" if role["stub"] else f"murus-role: {role['role']}"
        )
        require(per_vm[role["vm"]], expected, f"{role['vm']} role identity")
        if role["stub"]:
            require(per_vm[role["vm"]], "stub alive uptime=", f"{role['vm']} stub heartbeat")
    assert_single_vcpu_vm(per_vm["primacy"], "primacy")
    assert_single_vcpu_vm(per_vm["guest1"], "guest1")
    assert_guest2(per_vm["guest2"])
    if "RESULT:" in per_vm["service"]:
        raise AssertionError("service VM ran the guest IRQ test program")
    assert_host_log(text)
    print(
        f"{name}: vGIC priority/preempt/EOI PASS; SPI routing PASS; "
        "HVC #6 negatives and bidirectional SGI PASS",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
