#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""INV-9 asynchronous single-VM fault containment scenario.

A real lower-EL FIQ is delivered to the core that runs the primacy stub: the
test pends GIC Group-0 SGI 15 in the target core's redistributor through the
QEMU gdb stub (the ARMV GIC fixture used by `make test`).  This is a genuine
asynchronous exception taken at EL2 — no EL2 function is called directly and
no test-only hypervisor branch is used.

The hypervisor must attribute the FIQ to the running VM, mark the whole VM
halted, publish the lifecycle state, and keep scheduling the other three VMs.
It must not take the old whole-machine `p.exit(3)` path, reset the platform, or
emit the test-run `TEST FAIL` verdict.
"""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

# QEMU virt machine constants (see platform-qemu-virt/src/memory.rs and gic.rs).
GICR_BASE = 0x080A0000
GICR_STRIDE = 0x20000
GICR_SGI_BASE = 0x10000
GICR_ISPENDR0 = 0x200
FIQ_FIXTURE_SGI = 15


def gdb_script(hv_handler: int, cpu: int) -> str:
    gicr = GICR_BASE + cpu * GICR_STRIDE + GICR_SGI_BASE + GICR_ISPENDR0
    return (
        "set pagination off\n"
        "set confirm off\n"
        "target remote localhost:1234\n"
        f"break *{hex(hv_handler)}\n"
        "continue\n"
        f"set *(unsigned int*){hex(gicr)} = {hex(1 << FIQ_FIXTURE_SGI)}\n"
        "delete breakpoints\n"
        "detach\n"
        "quit\n"
    )


def run_gdb(gdb: str, script: Path, timeout: int = 40) -> subprocess.CompletedProcess:
    return subprocess.run(
        [gdb, "-batch", "-x", str(script)],
        capture_output=True,
        text=True,
        timeout=timeout,
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    gdb = tl.require_gdb(item)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    handler = tl.symbol_address(kernel, "hv_irq_handler")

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

    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio, uart = logs / "stdio.log", logs / "uart.log"
    for path in (stdio, uart):
        path.write_text("")

    # The gdb server is enabled while QEMU runs freely; the test attaches only
    # after the four VMs have been created, sets a breakpoint in the EL2 timer
    # IRQ handler, and pends the Group-0 FIQ from that EL2 stop point.
    proc = tl.start_qemu(kernel, item, stdio, uart, extra_args=["-s"])
    try:
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                *tl.role_wait_markers(item["config"]),
                "[service] linux booted",
                "[guest1] linux booted",
                "[guest1] net test: PASS",
            ],
            item["timeout_s"],
            name,
            forbidden=(
                "unexpected lower-EL exception",
                "platform exit status=3",
                "TEST FAIL",
                "Kernel panic",
            ),
        )
        script = logs / "inject-fiq.gdb"
        script.write_text(gdb_script(handler, 0))
        print(
            f"{name}: pending Group-0 SGI {FIQ_FIXTURE_SGI} on CPU0 at EL2 handler "
            f"{hex(handler)}",
            flush=True,
        )
        out = run_gdb(gdb, script)
        (logs / "gdb.out").write_text(out.stdout + out.stderr)
        if out.returncode != 0:
            print(f"{name}: gdb injector failed rc={out.returncode}", file=sys.stderr)
            print(out.stdout + out.stderr, file=sys.stderr)
            return tl.finish(name, 1)

        tl.wait_for(
            [stdio, uart],
            [
                '[Murus] guest async fault vm0 name="primacy" kind=fiq core=0',
                "[Murus] vm-state vm=primacy idx=0 state=guest-fault reason=async-fault seq=0",
                "[Murus] vm-state vm=primacy idx=0 state=halted reason=async-fault seq=0",
                "[guest1] vsock test: PASS",
                "[guest2] linux booted",
                "[guest2] smp: Brought up 1 node, 2 CPUs",
            ],
            item["timeout_s"],
            name,
            forbidden=(
                "unexpected lower-EL exception",
                "platform exit status=3",
                "TEST FAIL",
                "[Murus] guest fault",
                "Kernel panic",
            ),
        )
        # Give the scheduler a few more ticks: the halted primacy VM must stay
        # out of rotation and the other VMs must not restart or report faults.
        time.sleep(1.0)
        text = "".join(p.read_text(errors="replace") for p in (stdio, uart) if p.exists())
        errors = []
        state_lines = [
            line
            for line in text.splitlines()
            if "vm-state vm=primacy" in line and "reason=async-fault" in line
        ]
        if len(state_lines) != 2:
            errors.append(
                f"expected exactly guest-fault + halted state publications for primacy, got {state_lines}"
            )
        if text.count("[Murus] guest async fault") != 1:
            errors.append("more than one async fault recorded")
        # After the fault line, primacy must not be reported running again.
        after_fault = text.split("[Murus] guest async fault", 1)[1]
        if "vm-state vm=primacy" in after_fault and "state=running" in after_fault:
            errors.append("primacy was published running after the async fault")
        if "state=halted" not in after_fault:
            errors.append("primacy halted state not published after the fault")
        if errors:
            tl.print_tail([stdio, uart], name)
            for error in errors:
                print(f"{name}: {error}", file=sys.stderr)
            return tl.finish(name, 1)
    finally:
        tl.stop(proc)
    print(
        f"{name}: FIQ attributed to primacy; VM halted; other VMs kept booting and passed",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
