#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the generic inter-VM IPC doorbell test under QEMU.

The test boots two bare-metal stubs on separate pCPUs.  The configured sender
writes "ping" into a static shared ring and rings HVC #4; the receiver must get
its virtual IRQ and print the payload.  No Linux guest artifacts are needed.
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
CONFIG = REPO / "crates" / "platform-qemu-virt" / "config" / "ipc.toml"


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
    raise SystemExit("test-ipc: qemu-system-aarch64 not found (set QEMU)")


def build() -> Path:
    env = os.environ.copy()
    env.setdefault("PATH", "")
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env['PATH']}"
    env["MURUS_CONFIG"] = str(CONFIG)
    subprocess.run(
        ["cargo", "build", "--release", "--target", TARGET,
         "-p", "murus-platform-qemu-virt"],
        cwd=REPO,
        env=env,
        check=True,
    )
    return REPO / "target" / TARGET / "release" / "murus"


def main() -> int:
    kernel = build()
    qemu = qemu_path()
    with tempfile.TemporaryDirectory(prefix="murus-ipc-") as td:
        td = Path(td)
        stdio = td / "stdio.log"
        uart = td / "uart.log"
        proc = subprocess.Popen(
            [
                qemu, "-M", "virt,virtualization=on,gic-version=3",
                "-cpu", "cortex-a72", "-smp", "2", "-m", "1024",
                "-kernel", str(kernel), "-display", "none",
                "-monitor", "none",
                "-serial", f"file:{stdio}",
                "-serial", f"file:{uart}",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 15
        try:
            while time.monotonic() < deadline:
                if uart.exists():
                    text = uart.read_text(errors="replace")
                    if (
                        "[ipc-tx] ipc sent" in text
                        and "[ipc-rx] ipc recv ping" in text
                    ):
                        break
                time.sleep(0.25)
            text = uart.read_text(errors="replace") if uart.exists() else ""
            if "[ipc-tx] ipc sent" not in text:
                print("test-ipc: sender did not ring the doorbell", file=sys.stderr)
                print(text, file=sys.stderr)
                return 1
            if "[ipc-rx] ipc recv ping" not in text:
                print("test-ipc: receiver did not print the IPC payload", file=sys.stderr)
                print(text, file=sys.stderr)
                return 1
            if "ipc error" in text:
                print("test-ipc: doorbell returned an error", file=sys.stderr)
                print(text, file=sys.stderr)
                return 1
            if "guest fault" in text or "panic" in text.lower():
                print("test-ipc: unexpected guest fault/debug output", file=sys.stderr)
                print(text, file=sys.stderr)
                return 1
            print("IPC TEST PASS")
            return 0
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()


if __name__ == "__main__":
    raise SystemExit(main())
