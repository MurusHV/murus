#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Proves staging sources are absent from every guest stage-2 table.

Boots the all-stub configuration, stops at the first VM entry after all
stage-2 tables have been built, dumps the real table pools through the gdb
debug entry, and decodes every L2 block/L3 page descriptor.  None of the
decoded guest-physical-backing intervals may overlap a staging source's
reserved physical range.
"""
from __future__ import annotations

import argparse
import struct
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

STAGE2_SIZE = 16 * 4096
MAX_VMS = 4


def _decode_pool(data: bytes, pool_base: int):
    """Returns mapped (pa, size) intervals from a 4 KiB-granule s2 pool."""
    intervals = []
    problems = []

    def entry(table_off: int, index: int) -> int:
        off = table_off + index * 8
        if off + 8 > len(data):
            problems.append(f"table offset {off} outside pool")
            return 0
        return struct.unpack_from("<Q", data, off)[0]

    def walk(table_off: int, level: int) -> None:
        for index in range(512):
            desc = entry(table_off, index)
            if desc == 0:
                continue
            kind = desc & 0b11
            if level == 2 and kind == 0b01:
                pa = desc & 0x0000_FFFF_FFE0_0000
                intervals.append((pa, 2 * 1024 * 1024))
            elif kind == 0b11 and level < 3:
                next_pa = desc & 0x0000_FFFF_FFFF_F000
                if next_pa < pool_base or next_pa >= pool_base + STAGE2_SIZE:
                    problems.append(
                        f"descriptor at level {level} points outside pool: {next_pa:#x}"
                    )
                    continue
                walk(next_pa - pool_base, level + 1)
            elif kind == 0b11 and level == 3:
                pa = desc & 0x0000_FFFF_FFFF_F000
                intervals.append((pa, 4096))

    if len(data) != STAGE2_SIZE:
        problems.append(f"pool size {len(data)} != {STAGE2_SIZE}")
    # Root table (Level 1) covers the 4 GiB guest physical address space.
    walk(0, 1)
    return intervals, problems


def _overlaps(a: int, alen: int, b: int, blen: int) -> bool:
    return a < b + blen and b < a + alen


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    gdb = tl.require_gdb(item)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))

    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio = logs / "stdio.log"
    uart = logs / "uart.log"
    for path in (stdio, uart):
        path.write_text("")

    vm_stage2 = tl.symbol_address(kernel, "VM_STAGE2")
    locked_stage2 = tl.symbol_address(kernel, "SMMU_LOCKED_STAGE2")
    enter_core = tl.symbol_address(kernel, "enter_core")
    vm_dump = logs / "vm-stage2.bin"
    locked_dump = logs / "locked-stage2.bin"
    gdb_script = logs / "dump-stage2.gdb"
    gdb_script.write_text(
        "set pagination off\n"
        "set confirm off\n"
        "target remote localhost:1234\n"
        f"break *{hex(enter_core)}\n"
        "continue\n"
        f"dump binary memory {vm_dump} {hex(vm_stage2)} "
        f"{hex(vm_stage2 + MAX_VMS * STAGE2_SIZE)}\n"
        f"dump binary memory {locked_dump} {hex(locked_stage2)} "
        f"{hex(locked_stage2 + STAGE2_SIZE)}\n"
        "delete breakpoints\n"
        "detach\n"
        "quit\n"
    )

    proc = tl.start_qemu(kernel, item, stdio, uart, paused=True)
    try:
        result = subprocess.run(
            [gdb, "-batch", "-x", str(gdb_script)],
            capture_output=True,
            text=True,
            timeout=timeout_s(item),
        )
        (logs / "gdb.out").write_text(result.stdout + result.stderr)
        if result.returncode != 0:
            raise AssertionError(
                f"{name}: gdb failed rc={result.returncode}: "
                f"{result.stdout + result.stderr}"
            )
    finally:
        tl.stop(proc)

    staging = []
    for image in tl.staging_images(item["config"]):
        staging.append(
            (
                image["vm"],
                image["base"],
                image["max_len"],
                image["path"],
            )
        )
    print(f"{name}: staging sources: {len(staging)}", flush=True)

    for vm in range(MAX_VMS):
        pool = vm_dump.read_bytes()[vm * STAGE2_SIZE : (vm + 1) * STAGE2_SIZE]
        intervals, problems = _decode_pool(pool, vm_stage2 + vm * STAGE2_SIZE)
        if problems:
            raise AssertionError(f"{name}: vm{vm} decode problems: {problems}")
        if not intervals:
            raise AssertionError(f"{name}: vm{vm} has no populated stage-2 mappings")
        for label, base, max_len, _ in staging:
            for pa, size in intervals:
                if _overlaps(pa, size, base, max_len):
                    raise AssertionError(
                        f"{name}: vm{vm} stage-2 maps staging source {label} "
                        f"([{pa:#x},{pa + size:#x}) overlaps "
                        f"[{base:#x},{base + max_len:#x}))"
                    )
        print(
            f"{name}: vm{vm} descriptors={len(intervals)} staging_overlap=0",
            flush=True,
        )

    locked = locked_dump.read_bytes()
    if any(locked):
        intervals, problems = _decode_pool(locked, locked_stage2)
        if problems:
            raise AssertionError(f"{name}: locked table decode problems: {problems}")
        for label, base, max_len, _ in staging:
            for pa, size in intervals:
                if _overlaps(pa, size, base, max_len):
                    raise AssertionError(
                        f"{name}: locked stage-2 maps staging source {label}"
                    )
        print(
            f"{name}: locked descriptors={len(intervals)} staging_overlap=0",
            flush=True,
        )
    else:
        print(f"{name}: locked stage-2 table absent (no SMMU config)", flush=True)
    print(f"{name}: staging absent from every VM stage-2 mapping", flush=True)
    return tl.finish(name, 0)


def timeout_s(item: dict) -> int:
    # gdb timeout is a little shorter than the scenario timeout; the QEMU
    # process is paused and is always killed in the finally block.
    return max(10, int(item["timeout_s"]) - 5)


if __name__ == "__main__":
    raise SystemExit(main())
