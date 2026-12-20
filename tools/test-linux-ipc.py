#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the Linux VM static-IPC acceptance test under QEMU.

The ADAS Linux guest is the sender and the service Linux guest is the receiver.
Both discover a `murus,ipc` platform device from the host-generated DTB; the
sender writes "ping", rings HVC #4 and the receiver validates the ring after
its virtual IRQ.  The guest artifacts must already include the built-in kernel
driver and the static `murus-ipc-test` binary.
"""
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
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
    raise SystemExit("test-linux-ipc: qemu-system-aarch64 not found (set QEMU)")


def build(config: Path) -> Path:
    env = os.environ.copy()
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env.get('PATH', '')}"
    env["MURUS_CONFIG"] = str(config)
    subprocess.run(
        ["cargo", "build", "--release", "--target", TARGET,
         "-p", "murus-platform-qemu-virt"],
        cwd=REPO, env=env, check=True,
    )
    return REPO / "target" / TARGET / "release" / "murus"


def run() -> int:
    config = REPO / "crates/platform-qemu-virt/config" / "ipc-linux.toml"
    kernel = build(config)
    with tempfile.TemporaryDirectory(prefix="murus-ipc-linux-") as td:
        td = Path(td)
        stdio = td / "stdio.log"
        uart = td / "uart.log"
        proc = subprocess.Popen(
            [
                qemu_path(), "-M", "virt,virtualization=on,gic-version=3",
                "-cpu", "cortex-a72", "-smp", "4", "-m", "2048",
                "-kernel", str(kernel), "-display", "none",
                "-monitor", "none",
                "-serial", f"file:{stdio}",
                "-serial", f"file:{uart}",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 150
        text = ""
        try:
            while time.monotonic() < deadline:
                text = (uart.read_text(errors="replace") if uart.exists() else "")
                if "[ipc-linux] send PASS" in text and "[ipc-linux] recv PASS" in text:
                    break
                if "[ipc-linux] send FAIL" in text or "[ipc-linux] recv FAIL" in text:
                    break
                time.sleep(0.5)
            time.sleep(2)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=10)
        stdio_text = stdio.read_text(errors="replace") if stdio.exists() else ""
        uart_text = uart.read_text(errors="replace") if uart.exists() else ""
        both = stdio_text + uart_text
        print(both)

        errors = []
        for required in (
            "vms=3",
            "[adas] linux booted",
            "[service] linux booted",
            "[ipc-linux] send PASS",
            "[ipc-linux] recv PASS",
        ):
            if required not in both:
                errors.append(f"missing {required!r}")
        for bad in (
            "unexpected EL2 exception", "guest fault", "Kernel panic",
            "[ipc-linux] send FAIL", "[ipc-linux] recv FAIL",
            "FAIL (no /dev/murus-ipc", "linux ipc test exit 1",
        ):
            if bad in both:
                errors.append(f"unexpected {bad!r}")
        print(f"Linux IPC: {'PASS' if not errors else 'FAIL'}")
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(run())
