#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Nested EL2 exception regression for the four-VM stub configuration.

A fault is injected while the vGIC maintenance handler runs; the hypervisor
must identify the nested EL2 exception, preserve the outer frame and exit
deterministically with code 5 without printing TEST PASS.
"""
from __future__ import annotations

import argparse
import subprocess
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
    gdb = tl.require_gdb(item)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    maintenance = tl.symbol_address(kernel, "vgic_handle_maintenance")
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio, uart = logs / "stdio.log", logs / "uart.log"
    for path in (stdio, uart):
        path.write_text("")
    gdb_script = logs / "inject.gdb"
    gdb_out = logs / "gdb.out"
    gdb_script.write_text(
        "set pagination off\n"
        "set confirm off\n"
        "target remote localhost:1234\n"
        f"break *{hex(maintenance)}\n"
        "continue\n"
        "set $pc = 0\n"
        "delete breakpoints\n"
        "continue\n"
    )
    print(
        f"{name}: injecting at vgic_handle_maintenance={hex(maintenance)}", flush=True
    )
    proc = tl.start_qemu(kernel, item, stdio, uart, semihosting=True, paused=True)
    try:
        time.sleep(1.0)
        out = subprocess.run(
            [gdb, "-batch", "-x", str(gdb_script)],
            capture_output=True,
            text=True,
            timeout=30,
        )
        gdb_out.write_text(out.stdout + out.stderr)
        rc = tl.wait_exit(proc, 30, name)
    finally:
        tl.stop(proc)
    text = "".join(p.read_text(errors="replace") for p in (stdio, uart) if p.exists())
    errors = []
    if "Breakpoint 1" not in gdb_out.read_text(errors="replace"):
        errors.append("gdb did not hit vgic_handle_maintenance")
    if rc != 5:
        errors.append(f"expected semihosting exit 5 (nested EL2 exception), got {rc}")
    if "nested EL2 exception" not in text:
        errors.append("missing nested EL2 exception evidence")
    if "TEST PASS" in text:
        errors.append("TEST PASS present despite injected nested fault")
    if errors:
        tl.print_tail([stdio, uart], name)
        for error in errors:
            print(f"{name}: {error}", file=sys.stderr)
        print(f"{name}: gdb output:\n{gdb_out.read_text(errors='replace')}", file=sys.stderr)
        return tl.finish(name, 1)
    print(f"{name}: maintenance-path fault surfaced as nested EL2 exception", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
