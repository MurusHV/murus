#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Whole-machine rejection tests for staged guest images.

Injects damaged staging content through QEMU's ``-device loader`` and requires
the real EL2 validation path to reject startup with the stable error code,
without starting any VM.  A final unmodified boot proves recovery.
"""
from __future__ import annotations

import argparse
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


def _set_u16(data: bytearray, offset: int, value: int) -> None:
    data[offset : offset + 2] = struct.pack("<H", value)


def _set_u32(data: bytearray, offset: int, value: int) -> None:
    data[offset : offset + 4] = struct.pack("<I", value)


def _mutations(original: bytes):
    """Returns (case, expected code, bytes-or-None-to-omit) tuples."""
    magic = bytearray(original)
    magic[0] ^= 0xFF
    version = bytearray(original)
    _set_u16(version, 4, 2)
    kind = bytearray(original)
    _set_u16(kind, 6, 3)
    crc = bytearray(original)
    crc[-1] ^= 0xFF
    over_64m = bytearray(original)
    _set_u32(over_64m, 16, 64 * 1024 * 1024 + 1)
    _set_u32(over_64m, 24, 64 * 1024 * 1024)
    over_staging = bytearray(original)
    _set_u32(over_staging, 16, 0x7000)
    _set_u32(over_staging, 24, 0x7000)
    return [
        # Staging sources have a fixed physical bound, so a file shorter than
        # 64 bytes is observed as zero-filled header bytes (BadMagic), just
        # like an absent image.
        ("missing", 0x102, None),
        ("short", 0x102, b"\0" * 32),
        ("bad_magic", 0x102, bytes(magic)),
        ("bad_version", 0x103, bytes(version)),
        ("kind_mismatch", 0x10B, bytes(kind)),
        ("crc", 0x109, bytes(crc)),
        ("payload_over_64m", 0x107, bytes(over_64m)),
        ("payload_over_staging", 0x10C, bytes(over_staging)),
    ]


def _loader_args(images, target: int, replacement: Path | None) -> list[str]:
    args: list[str] = []
    for index, image in enumerate(images):
        if index == target and replacement is None:
            continue
        path = replacement if index == target and replacement is not None else image["path"]
        args += [
            "-device",
            f"loader,file={path},addr=0x{image['base']:x},force-raw=on",
        ]
    return args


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
    images = tl.staging_images(item["config"])
    target = 0
    original = images[target]["path"].read_bytes()

    for case, code, payload in _mutations(original):
        stdio, uart = logs / f"{case}.stdio.log", logs / f"{case}.uart.log"
        for path in (stdio, uart):
            path.write_text("")
        replacement = None
        if payload is not None:
            replacement = logs / f"{case}.mimg"
            replacement.write_bytes(payload)
        staging_args = _loader_args(images, target, replacement)
        proc = tl.start_qemu(
            kernel,
            item,
            stdio,
            uart,
            semihosting=True,
            staging_args=staging_args,
        )
        try:
            marker = f"[Murus] config error code=0x{code:x} index={target}"
            tl.wait_for(
                [stdio, uart],
                [marker],
                item["timeout_s"],
                f"{name}/{case}",
                forbidden=("vm0 name=", "TEST PASS"),
            )
            rc = tl.wait_exit(proc, 15, f"{name}/{case}")
            if rc == 0:
                tl.print_tail([stdio, uart], name)
                print(f"{name}: {case} exited 0 instead of a refusal status", file=sys.stderr)
                return tl.finish(name, 1)
        finally:
            tl.stop(proc)
        print(f"{name}: {case} rejected with code 0x{code:x}", flush=True)

    stdio, uart = logs / "recovery.stdio.log", logs / "recovery.uart.log"
    for path in (stdio, uart):
        path.write_text("")
    proc = tl.start_qemu(kernel, item, stdio, uart, semihosting=True)
    try:
        tl.wait_for(
            [stdio, uart],
            ["vms=4", "TEST PASS (switches = 12)"],
            item["timeout_s"],
            f"{name}/recovery",
            forbidden=("[Murus] config error", "TEST FAIL"),
        )
        rc = tl.wait_exit(proc, 15, f"{name}/recovery")
        if rc != 0:
            tl.print_tail([stdio, uart], name)
            return tl.finish(name, 1)
    finally:
        tl.stop(proc)
    print(f"{name}: all eight image defects rejected; restored boot passes", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
