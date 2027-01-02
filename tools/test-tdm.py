#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM TDM scenario entry.

Modes:
  boot       guest2 boots both vCPUs under the static TDM table and the
             generic guest1 net/vsock tests pass.
  tdm        collect periodic [tdm-measure] samples for guest2 vCPU0/vCPU1.
  test-run   deterministic test-run verdict on the same TDM configuration.
  all        run boot, tdm and test-run in sequence.

The scenario metadata chooses the configuration per mode; no milestone labels
are used in the output, diagnostics or assertions.
"""
from __future__ import annotations

import argparse
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


def _prepare(name: str, mode: str) -> tuple[Path, Path, Path, Path]:
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio = logs / f"{mode}-stdio.log"
    uart = logs / f"{mode}-uart.log"
    for path in (stdio, uart):
        path.write_text("")
    return logs, stdio, uart, Path()


def _run_boot(item: dict, name: str) -> int:
    kernel = tl.build_config(item["config"], item.get("test_features", []))
    _, stdio, uart, _ = _prepare(name, "boot")
    proc = tl.start_qemu(kernel, item, stdio, uart)
    try:
        tl.wait_for(
            [stdio, uart],
            [
                "vms=4",
                *tl.role_wait_markers(item["config"]),
                "[guest2] smp: Brought up 1 node, 2 CPUs",
                "[guest2] CPU1: Booted secondary processor",
                "[guest1] net test: PASS",
                "[guest1] vsock test: PASS",
                "[guest2] fp test: PASS",
            ],
            item["timeout_s"],
            f"{name}/boot",
            forbidden=(
                "[guest1] net test: FAIL",
                "[guest1] vsock test: FAIL",
                "[guest2] fp test: FAIL",
                "unexpected EL2 exception",
                "Kernel panic",
            ),
        )
    finally:
        tl.stop(proc)
    print(f"{name}/boot: guest2 2 vCPU SMP and generic guest1 data path PASS", flush=True)
    return 0


def _run_tdm(item: dict, name: str) -> int:
    budget = "crates/platform-qemu-virt/config/qemu-4vm-tdm-budget.toml"
    kernel = tl.build_config(budget, [])
    _, stdio, uart, _ = _prepare(name, "tdm")
    proc = tl.start_qemu(kernel, item, stdio, uart)
    pattern = re.compile(
        r"\[tdm-measure\] core=\d+ vm=3 vcpu=(\d+) budget_us=1000 actual_us=(\d+)"
    )
    counts = {0: 0, 1: 0}
    deadline = time.monotonic() + min(item["timeout_s"], 90)
    last_report = time.monotonic()
    try:
        while time.monotonic() < deadline and min(counts.values()) < 20:
            text = "".join(
                p.read_text(errors="replace") for p in (stdio, uart) if p.exists()
            )
            counts = {0: 0, 1: 0}
            for match in pattern.finditer(text):
                counts[int(match.group(1))] += 1
            if time.monotonic() - last_report >= 10:
                print(
                    f"{name}/tdm: waiting, samples vcpu0={counts[0]} vcpu1={counts[1]}",
                    flush=True,
                )
                last_report = time.monotonic()
            time.sleep(0.25)
        if min(counts.values()) < 20:
            tl.print_tail([stdio, uart], f"{name}/tdm")
            print(f"{name}/tdm: insufficient samples {counts}", file=sys.stderr)
            return 1
    finally:
        tl.stop(proc)
    print(
        f"{name}/tdm: collected PCPU-timed budget samples vcpu0={counts[0]} "
        f"vcpu1={counts[1]}",
        flush=True,
    )
    return 0


def _run_test_run(item: dict, name: str) -> int:
    kernel = tl.build_config(item["config"], ["test-run"])
    _, stdio, uart, _ = _prepare(name, "test-run")
    proc = tl.start_qemu(kernel, item, stdio, uart, semihosting=True)
    try:
        tl.wait_for(
            [stdio, uart],
            ["vms=4", "[Murus] TEST PASS"],
            item["timeout_s"],
            f"{name}/test-run",
            forbidden=("TEST FAIL", "guest fault", "unexpected EL2 exception"),
        )
        rc = tl.wait_exit(proc, 15, f"{name}/test-run")
        if rc != 0:
            tl.print_tail([stdio, uart], f"{name}/test-run")
            print(f"{name}/test-run: expected exit 0, got {rc}", file=sys.stderr)
            return 1
    finally:
        tl.stop(proc)
    print(f"{name}/test-run: deterministic TEST PASS", flush=True)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    parser.add_argument("--mode", choices=("boot", "tdm", "test-run", "all"), default="all")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name} mode={args.mode}: {item['description']}", flush=True)
    failures = 0
    if args.mode in ("boot", "all"):
        failures += 1 if _run_boot(item, name) else 0
    if args.mode in ("tdm", "all"):
        failures += 1 if _run_tdm(item, name) else 0
    if args.mode in ("test-run", "all"):
        failures += 1 if _run_test_run(item, name) else 0
    return tl.finish(name, 1 if failures else 0)


if __name__ == "__main__":
    raise SystemExit(main())
