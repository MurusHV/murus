#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the M3 Linux guest end-to-end tests under QEMU.

Modes:
  normal  three VMs boot; ADAS Linux mounts its virtio-blk rootfs and completes
          the internal net/vsock round trips; no guest faults.
  sa004   the same boot plus SA-004-1 shared-register stress, SA-004-2 service
          halt/drop/guest-alive, and SA-004-3 unauthorized alias write fault.

The guest artifacts are produced by the sibling `guests`/`service-vm` repos at
`<workspace>/tarball/m3`; this script does not rebuild them.
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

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
    raise SystemExit("test-m3: qemu-system-aarch64 not found (set QEMU)")


def build(config: Path) -> Path:
    env = os.environ.copy()
    env.setdefault("PATH", "")
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env['PATH']}"
    env["MURUS_CONFIG"] = str(config)
    subprocess.run(
        [
            "cargo", "build", "--release", "--target", TARGET,
            "-p", "murus-platform-qemu-virt",
        ],
        cwd=REPO,
        env=env,
        check=True,
    )
    return REPO / "target" / TARGET / "release" / "murus"


def wait_for(log: Path, markers: list[str], timeout: float) -> None:
    """Wait for all markers, reporting progress once per 10 seconds."""
    start = time.monotonic()
    deadline = start + timeout
    last_report = start
    while time.monotonic() < deadline:
        if log.exists():
            text = log.read_text(errors="replace")
            if all(m in text for m in markers):
                print(f"test-m3: condition met in {time.monotonic() - start:.1f}s", flush=True)
                return
        now = time.monotonic()
        if now - last_report >= 10:
            missing = [m for m in markers if not (log.exists() and m in log.read_text(errors="replace"))]
            print(f"test-m3: waiting ({now - start:.0f}s/{timeout:.0f}s), missing: {missing}", flush=True)
            last_report = now
        time.sleep(0.5)
    text = log.read_text(errors="replace") if log.exists() else ""
    missing = [m for m in markers if m not in text]
    print(f"test-m3: TIMEOUT after {timeout:.0f}s; missing: {missing}; log: {log}", flush=True)
    print("test-m3: last 20 log lines:\n" + "\n".join(text.splitlines()[-20:]), flush=True)
    raise SystemExit("test-m3: timed out waiting for guest output")


def run(mode: str) -> int:
    image = ARTIFACTS / "Image"
    if not image.is_file():
        raise SystemExit(f"test-m3: missing guest Image {image}")
    config = REPO / "crates/platform-qemu-virt/config" / (
        "m3-sa004.toml" if mode == "sa004" else "m3.toml"
    )
    kernel = build(config)
    qemu = qemu_path()
    with tempfile.TemporaryDirectory(prefix="murus-m3-") as td:
        td = Path(td)
        stdio = td / "stdio.log"
        uart = td / "uart.log"
        proc = subprocess.Popen(
            [
                qemu, "-M", "virt,virtualization=on,gic-version=3",
                "-cpu", "cortex-a72", "-smp", "4", "-m", "2048",
                "-kernel", str(kernel), "-display", "none",
                "-monitor", "none",
                "-serial", f"file:{stdio}",
                "-serial", f"file:{uart}",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            if mode == "sa004":
                wait_for(stdio, ["guest fault vm1"], 140)
            else:
                # Let ADAS complete the round trips and remain alive for a
                # while; a healthy normal run never faults.
                wait_for(uart, ["[adas] vsock test: PASS"], 90)
                time.sleep(5)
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

        failed = False
        def require(text: str, what: str) -> None:
            nonlocal failed
            if text not in both:
                print(f"test-m3: MISSING {what}: {text}", file=sys.stderr)
                failed = True

        require("[adas] linux booted", "ADAS boot")
        require("[adas] switching to virtio-blk rootfs /dev/vda", "virtio-blk root")
        require("[adas] net test: PASS", "net round trip")
        require("[adas] vsock test: PASS", "vsock round trip")
        if mode == "sa004":
            require("[adas] SA-004-1 stress: PASS", "SA-004-1 stress")
            require("[adas] SA-004-2 service halt observed", "SA-004-2 halt")
            require("[adas] SA-004-2 guest still alive", "SA-004-2 liveness")
            require("[adas] SA-004-3 unauthorized alias write", "SA-004-3 attempt")
            require("[Murus] virtio write dropped: service backend halted", "SA-004-2 drop")
            require("[Murus] guest fault vm1", "SA-004-3 guest fault")
            for bad in ("guest survived unauthorized write", "SA-004-3 devmem failed",
                        "SA-004-2 service halt timeout", "SA-004-1 stress: FAIL"):
                if bad in both:
                    print(f"test-m3: unexpected marker: {bad}", file=sys.stderr)
                    failed = True
        else:
            for bad in ("guest fault", "unexpected EL2 exception", "panic"):
                if bad.lower() in both.lower():
                    print(f"test-m3: unexpected failure marker: {bad}", file=sys.stderr)
                    failed = True
        for bad in ("net test: FAIL", "vsock test: FAIL"):
            if bad in both:
                print(f"test-m3: unexpected failure marker: {bad}", file=sys.stderr)
                failed = True
        return 1 if failed else 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=("normal", "sa004"))
    args = ap.parse_args()
    title = "M3 Linux virtio end-to-end" if args.mode == "normal" else "M3 service fault isolation (SA-004)"
    print(f"TEST: {title}", flush=True)
    rc = run(args.mode)
    print(f"RESULT: {'PASS' if rc == 0 else 'FAIL'}", flush=True)
    return rc


if __name__ == "__main__":
    raise SystemExit(main())
