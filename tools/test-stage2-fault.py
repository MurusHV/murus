#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Stage-2 fault injection regression for the four-VM stub configuration.

The guest stub's loop counter is corrupted through the QEMU gdb stub so its
next load faults at stage 2.  The hypervisor must report the guest fault and
the deterministic test-run verdict must fail with exit code 4, without
printing TEST PASS or counting a self-switch.
"""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
import tempfile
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
    subprocess.run(
        [
            tl.cargo(),
            "build",
            "--release",
            "--target",
            tl.TARGET,
            "-p",
            "murus-guest-stub",
        ],
        cwd=tl.REPO,
        env={**os.environ, "PATH": f"{Path.home() / '.cargo/bin'}:{os.environ.get('PATH', '')}"},
        check=True,
    )
    guest_elf = tl.REPO / "target" / tl.TARGET / "release" / "guest-stub"
    loop = tl.first_vm_ram_base(item["config"]) + tl.symbol_address(guest_elf, "guest_loop")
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
        f"break *{hex(loop)}\n"
        "continue\n"
        "set $x19 = 0x10000000\n"
        "delete breakpoints\n"
        # Execute the counter load before any EL2 timer preemption can
        # restore the saved guest context.  A bare continue after deleting
        # the software breakpoint races with that preemption and can let the
        # old x19 re-enter, making this regression flaky.
        "stepi\n"
        "continue\n"
    )
    print(f"{name}: injecting at guest_loop={hex(loop)}", flush=True)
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
    if rc != 4:
        errors.append(f"expected semihosting exit 4 (guest fault), got {rc}")
    if "guest fault" not in text:
        errors.append("missing guest fault evidence")
    if "TEST FAIL" not in text:
        errors.append("missing TEST FAIL verdict")
    if "TEST PASS" in text:
        errors.append("TEST PASS present despite injected fault")
    previous = None
    import re

    for match in re.finditer(r"\[switch \d+\] vm=(\d+)", text):
        vm = match.group(1)
        if vm == previous:
            errors.append(f"consecutive switches for vm={vm} (self-switch counted)")
            break
        previous = vm
    if errors:
        tl.print_tail([stdio, uart], name)
        for error in errors:
            print(f"{name}: {error}", file=sys.stderr)
        print(f"{name}: gdb output:\n{gdb_out.read_text(errors='replace')}", file=sys.stderr)
        return tl.finish(name, 1)
    print(f"{name}: injector fault surfaced as guest fault + TEST FAIL", flush=True)
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
