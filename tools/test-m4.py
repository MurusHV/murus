#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the M4 SMMUv3 two-stage service VM end-to-end tests under QEMU.

Modes:
  normal  QEMU `virt` with `iommu=smmuv3` and host PCIe devices
          (virtio-blk-pci, virtio-net-pci, virtio-serial-pci + Unix socket
          chardev). The service VM's EL1 shim programs the static stream
          table; EL2 audits and locks the SMMU, the shim's post-lock write
          faults at stage 2, and only then does service Linux run and
          enumerate the host PCIe devices.
  sa003   The shim injects one unauthorized stream-table entry after copying
          it; EL2's full audit must reject it and refuse to lock / enter
          Linux (SA-003-1).

The guest artifacts are consumed from `<workspace>/tarball/m3`; this script
does not rebuild the sibling guests/service-vm repos.
"""
import argparse
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
WORKSPACE = REPO.parent
ARTIFACTS = WORKSPACE / "tarball" / "m3"
TARGET = "aarch64-unknown-none"
SMMU = "0x9050020"  # CR0 MMIO offset; the shim writes here after the lock.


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
    raise SystemExit("test-m4: qemu-system-aarch64 not found (set QEMU)")


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def build(config: Path) -> Path:
    env = os.environ.copy()
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env.get('PATH', '')}"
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


def wait_for(logs: list[Path], markers: list[str], timeout: float) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        text = ""
        for log in logs:
            if log.exists():
                text += log.read_text(errors="replace")
        if all(m in text for m in markers):
            return True
        time.sleep(0.5)
    return False


def run(mode: str) -> int:
    image = ARTIFACTS / "Image"
    rootfs = ARTIFACTS / "rootfs.ext2"
    if not image.is_file() or not rootfs.is_file():
        raise SystemExit(f"test-m4: missing guest artifacts in {ARTIFACTS}")
    config = REPO / "crates/platform-qemu-virt/config" / (
        "m4-sa003.toml" if mode == "sa003" else "m4.toml"
    )
    kernel = build(config)
    qemu = qemu_path()
    with tempfile.TemporaryDirectory(prefix="murus-m4-") as td:
        td = Path(td)
        stdio = td / "stdio.log"
        uart = td / "uart.log"
        serial_sock = td / "serial.sock"
        net_port = free_port()
        proc = subprocess.Popen(
            [
                qemu, "-M", "virt,virtualization=on,gic-version=3,iommu=smmuv3",
                "-cpu", "cortex-a72", "-smp", "4", "-m", "2048",
                "-kernel", str(kernel), "-display", "none",
                "-monitor", "none",
                "-serial", f"file:{stdio}",
                "-serial", f"file:{uart}",
                "-drive", f"file={rootfs},if=none,id=m4blk,format=raw,readonly=on",
                "-device", "virtio-blk-pci,drive=m4blk",
                "-netdev", f"socket,id=m4net,listen=127.0.0.1:{net_port}",
                "-device", "virtio-net-pci,netdev=m4net",
                "-chardev", f"socket,id=m4ser,path={serial_sock},server=on,wait=off",
                "-device", "virtio-serial-pci",
                "-device", "virtserialport,chardev=m4ser,name=org.murus.serial",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            if mode == "sa003":
                wait_for([stdio, uart], ["[smmu] audit failed"], 90)
                time.sleep(2)
            else:
                wait_for(
                    [stdio, uart],
                    [
                        "[smmu] audit ok",
                        "[smmu] lock ok",
                        "[smmu] lock probe fault",
                        "[smmu] shim->linux switch",
                        "[service] linux booted",
                        "PCI host bridge to bus 0000:00",
                        "[service] virtio_blk virtio0: [vda]",
                    ],
                    120,
                )
                # Give virtio-net / virtio-console time to bind.
                time.sleep(8)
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
                print(f"test-m4: MISSING {what}: {text}", file=sys.stderr)
                failed = True

        def forbid(text: str, what: str) -> None:
            nonlocal failed
            if text in both:
                print(f"test-m4: UNEXPECTED {what}: {text}", file=sys.stderr)
                failed = True

        def order(before: str, after: str) -> None:
            nonlocal failed
            if before in both and after in both and both.index(before) > both.index(after):
                print(f"test-m4: ORDER VIOLATION {before} should precede {after}",
                      file=sys.stderr)
                failed = True

        if mode == "sa003":
            require("[smmu] audit failed", "audit rejection")
            require("[smmu] audit failed: refusing to lock; service VM Linux not entered",
                    "refuse lock")
            forbid("[smmu] audit ok", "audit success")
            forbid("[smmu] lock ok", "lock success")
            forbid("[smmu] lock probe fault", "post-lock probe")
            forbid("[smmu] shim->linux switch", "Linux switch")
            forbid("[service] linux booted", "service Linux entry")
        else:
            # Five-step evidence: map/configure (shim) -> audit -> lock ->
            # post-lock probe fault with unchanged state -> Linux.
            require("[smmu] audit ok entries=64 registers=21", "full audit")
            require("table_hash=0x", "table hash evidence")
            require("[smmu] lock ok vm=2", "lock")
            require("pcie_mapped=1", "PCIe mapped at lock")
            require("smmu_mmio=AccessNone", "SMMU access revoked")
            require("window_ticks=", "shim window length")
            require("[smmu] lock probe fault vm2 write=1", "post-lock write fault")
            require(f"far={SMMU}", "probe target SMMU CR0")
            require("state_unchanged=1", "SMMU state unchanged after fault")
            require("[smmu] shim->linux switch vm2 entry=0x61000000",
                    "shim->Linux switch")
            order("[smmu] audit ok", "[smmu] lock ok")
            order("[smmu] lock ok", "[smmu] lock probe fault")
            order("[smmu] lock probe fault", "[smmu] shim->linux switch")
            order("[smmu] shim->linux switch", "[service] linux booted")
            # Host PCIe devices enumerated in the service VM.
            require("PCI host bridge to bus 0000:00", "PCI host bridge")
            require("ECAM at [mem 0xc0000000-0xcfffffff]", "ECAM window")
            require("[service] virtio_blk virtio0: [vda]", "virtio-blk-pci")
            require("[service] virtio-pci 0000:00:02.0: enabling device",
                    "virtio-net-pci")
            require("[service] virtio-pci 0000:00:03.0: enabling device",
                    "virtio-serial-pci")
            # The guest DT must not expose a probeable SMMU.
            forbid("smmuv3", "SMMU node in guest DT")
            forbid("arm-smmu", "SMMU driver in guest")
            for bad in ("[smmu] audit failed", "[Murus] guest fault",
                        "[Murus] LOCK FAILED", "panic"):
                forbid(bad, f"failure marker {bad}")
        return 1 if failed else 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=("normal", "sa003"))
    args = ap.parse_args()
    return run(args.mode)


if __name__ == "__main__":
    raise SystemExit(main())
