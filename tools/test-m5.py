#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the M5 4-VM/TDM acceptance tests under QEMU.

Modes:
  boot      m5.toml: all four VMs boot; Android brings up its second vCPU,
            ADAS completes net/vsock round trips.
  tdm       m5-measure.toml: verify both vCPU0 and vCPU1 run in pCPU3 TDM
            slots and report measured CNTPCT_EL0 quanta.
  test-run  m5.toml with --features test-run: deterministic TEST PASS with
            four configured VMs.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import List, Optional

REPO = Path(__file__).resolve().parent.parent
WORKSPACE = REPO.parent
ARTIFACTS = WORKSPACE / "tarball" / "m3"
TARGET = "aarch64-unknown-none"


def qemu_path() -> str:
    env = os.environ.get("QEMU")
    if env:
        return env
    local = Path.home() / ".local/qemu/bin/qemu-system-aarch64"
    if local.is_file():
        return str(local)
    found = shutil.which("qemu-system-aarch64")
    if found:
        return found
    raise SystemExit("test-m5: qemu-system-aarch64 not found (set QEMU)")


def build(config: Path, features: Optional[List[str]] = None) -> Path:
    env = os.environ.copy()
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env.get('PATH', '')}"
    env["MURUS_CONFIG"] = str(config)
    cmd = [
        "cargo", "build", "--release", "--target", TARGET,
        "-p", "murus-platform-qemu-virt",
    ]
    if features:
        cmd += ["--features", ",".join(features)]
    subprocess.run(cmd, cwd=REPO, env=env, check=True)
    return REPO / "target" / TARGET / "release" / "murus"


def start_qemu(
    kernel: Path, stdio: Path, uart: Path, semihosting: bool = False
) -> subprocess.Popen:
    args = [
        qemu_path(), "-M", "virt,virtualization=on,gic-version=3",
        "-cpu", "cortex-a72", "-smp", "4", "-m", "2048",
        "-kernel", str(kernel), "-display", "none", "-monitor", "none",
        "-serial", f"file:{stdio}", "-serial", f"file:{uart}",
    ]
    if semihosting:
        args += ["-semihosting-config", "enable=on,target=native"]
    return subprocess.Popen(
        args,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def stop(proc: subprocess.Popen) -> None:
    proc.terminate()
    try:
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=10)


def wait_for(log: Path, markers: list[str], timeout: float) -> str:
    """Wait for all markers, printing progress and a timeout tail."""
    start = time.monotonic()
    deadline = start + timeout
    last_report = start
    text = ""
    while time.monotonic() < deadline:
        if log.exists():
            text = log.read_text(errors="replace")
            if all(m in text for m in markers):
                print(f"test-m5: condition met in {time.monotonic() - start:.1f}s", flush=True)
                return text
        now = time.monotonic()
        if now - last_report >= 10:
            print(f"test-m5: waiting ({now - start:.0f}s/{timeout:.0f}s), missing: {[m for m in markers if m not in text]}", flush=True)
            last_report = now
        time.sleep(1.0)
    print(f"test-m5: TIMEOUT after {timeout:.0f}s; missing: {[m for m in markers if m not in text]}; log: {log}", flush=True)
    print("test-m5: last 20 log lines:\n" + "\n".join(text.splitlines()[-20:]), flush=True)
    return text


def check_logs(stdio: str, uart: str) -> list[str]:
    both = stdio + uart
    errors = []
    for needle in ("unexpected EL2 exception", "guest fault", "Kernel panic"):
        if needle in both:
            errors.append(f"found {needle!r}")
    return errors


def preserve_logs(mode: str, files: list[Path]) -> None:
    """Copy failing QEMU logs out of the temporary directory for diagnosis."""
    dest = REPO / "target" / "test-m5-logs" / f"{mode}-{time.strftime('%Y%m%d-%H%M%S')}"
    dest.mkdir(parents=True, exist_ok=True)
    for path in files:
        if path.exists():
            shutil.copy2(path, dest / path.name)
    print(f"  logs preserved: {dest}")


def mode_boot() -> int:
    config = REPO / "crates/platform-qemu-virt/config/m5.toml"
    kernel = build(config)
    with tempfile.TemporaryDirectory(prefix="murus-m5-boot-") as td:
        td = Path(td)
        stdio, uart = td / "stdio.log", td / "uart.log"
        proc = start_qemu(kernel, stdio, uart)
        try:
            text = wait_for(
                uart,
                [
                    "[android] smp: Brought up 1 node, 2 CPUs",
                    "[adas] [adas] net test: PASS",
                    "[adas] [adas] vsock test: PASS",
                ],
                200,
            )
        finally:
            stop(proc)
        stdio_text = stdio.read_text(errors="replace") if stdio.exists() else ""
        errors = check_logs(stdio_text, text)
        for required in (
            "vms=4",
            "[android] CPU1: Booted secondary processor",
            "[adas] [adas] net test: PASS",
            "[adas] [adas] vsock test: PASS",
        ):
            if required not in (stdio_text + text):
                errors.append(f"missing {required!r}")
        if errors:
            preserve_logs("boot", [stdio, uart])
        print(f"M5 boot: {'PASS' if not errors else 'FAIL'}")
        for e in errors:
            print(f"  - {e}")
        return 1 if errors else 0


def mode_tdm() -> int:
    config = REPO / "crates/platform-qemu-virt/config/m5-measure.toml"
    kernel = build(config)
    with tempfile.TemporaryDirectory(prefix="murus-m5-tdm-") as td:
        td = Path(td)
        stdio, uart = td / "stdio.log", td / "uart.log"
        proc = start_qemu(kernel, stdio, uart)
        try:
            time.sleep(25)
        finally:
            stop(proc)
        stdio_text = stdio.read_text(errors="replace") if stdio.exists() else ""
        uart_text = uart.read_text(errors="replace") if uart.exists() else ""
        errors = check_logs(stdio_text, uart_text)
        samples = {0: [], 1: []}
        for line in stdio_text.splitlines():
            if "[tdm-measure]" not in line:
                continue
            fields = dict(part.split("=", 1) for part in line.split() if "=" in part)
            try:
                vcpu = int(fields["vcpu"])
                budget = int(fields["budget_us"])
                actual = int(fields["actual_us"])
            except (KeyError, ValueError):
                continue
            if budget == 1000 and vcpu in samples:
                samples[vcpu].append(actual)
        for vcpu in (0, 1):
            values = sorted(samples[vcpu])
            if len(values) < 20:
                errors.append(f"too few TDM samples for vCPU{vcpu}: {len(values)}")
                continue
            p50 = values[len(values) // 2]
            p99 = values[min(len(values) - 1, int(len(values) * 0.99))]
            print(
                f"vCPU{vcpu}: n={len(values)} budget_us=1000 "
                f"mean_us={statistics.mean(values):.0f} p50_us={p50} "
                f"p99_us={p99} max_us={values[-1]}"
            )
        print(f"M5 TDM: {'PASS' if not errors else 'FAIL'}")
        for e in errors:
            print(f"  - {e}")
        if errors:
            preserve_logs("tdm", [stdio, uart])
        return 1 if errors else 0


def mode_test_run() -> int:
    config = REPO / "crates/platform-qemu-virt/config/m5.toml"
    kernel = build(config, ["test-run"])
    with tempfile.TemporaryDirectory(prefix="murus-m5-test-") as td:
        td = Path(td)
        stdio, uart = td / "stdio.log", td / "uart.log"
        proc = start_qemu(kernel, stdio, uart, semihosting=True)
        try:
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline and proc.poll() is None:
                if stdio.exists() and "TEST PASS" in stdio.read_text(errors="replace"):
                    break
                time.sleep(0.5)
        finally:
            stop(proc)
        text = stdio.read_text(errors="replace") if stdio.exists() else ""
        errors = check_logs(text, "")
        if "vms=4" not in text:
            errors.append("missing vms=4")
        if "TEST PASS" not in text:
            errors.append("missing TEST PASS")
        print(f"M5 test-run: {'PASS' if not errors else 'FAIL'}")
        for e in errors:
            print(f"  - {e}")
        if errors:
            preserve_logs("test-run", [stdio, uart])
        return 1 if errors else 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", nargs="?", default="all", choices=["all", "boot", "tdm", "test-run"])
    args = parser.parse_args()
    if not (ARTIFACTS / "Image").is_file():
        raise SystemExit(f"test-m5: missing guest Image {ARTIFACTS / 'Image'}")
    rc = 0
    modes = ["boot", "tdm", "test-run"] if args.mode == "all" else [args.mode]
    titles = {"boot": "M5 4-VM boot with TDM vCPU1", "tdm": "M5 TDM budget measurement", "test-run": "M5 deterministic 4-VM smoke"}
    for mode in modes:
        print(f"TEST: {titles[mode]}", flush=True)
        one = {"boot": mode_boot, "tdm": mode_tdm, "test-run": mode_test_run}[mode]()
        print(f"RESULT: {'PASS' if one == 0 else 'FAIL'}", flush=True)
        rc |= one
    return rc


if __name__ == "__main__":
    sys.exit(main())
