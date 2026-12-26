#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM SMMUv3/PCIe scenario entry.

Modes:
  normal       service runs the EL1 shim, audits and locks the static SMMU
               state, faults the post-lock write, then enters Linux; guest1
               exercises the generic net/vsock data path.
  audit-reject the shim injects an unauthorized stream-table entry; EL2 must
               refuse to lock and must not enter the service Linux image.

Batch 1 switches the scenario to the four-VM config and generic VM labels;
batch 2 finalizes the SMMU assertion set.
"""
from __future__ import annotations

import argparse
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

SMMU_CR0 = "0x9050020"


def _recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError
        buf += chunk
    return buf


def _checksum(data: bytes) -> int:
    if len(data) & 1:
        data += b"\x00"
    total = sum(int.from_bytes(data[i:i + 2], "big") for i in range(0, len(data), 2))
    while total >> 16:
        total = (total & 0xffff) + (total >> 16)
    return (~total) & 0xffff


def _net_peer(port: int, stop: threading.Event) -> None:
    peer_mac = bytes.fromhex("525400123457")
    peer_ip = bytes([10, 0, 2, 2])
    sock = None
    while not stop.is_set() and sock is None:
        try:
            sock = socket.create_connection(("127.0.0.1", port), timeout=0.5)
            sock.settimeout(0.5)
        except OSError:
            time.sleep(0.1)
    if sock is None:
        return
    while not stop.is_set():
        try:
            frame = _recv_exact(sock, int.from_bytes(_recv_exact(sock, 4), "big"))
        except (socket.timeout, OSError, EOFError):
            continue
        if len(frame) < 14:
            continue
        dst, src, etype = frame[0:6], frame[6:12], int.from_bytes(frame[12:14], "big")
        payload = frame[14:]
        out = None
        if etype == 0x0806 and len(payload) >= 28:
            op = int.from_bytes(payload[6:8], "big")
            sha, spa, tpa = payload[8:14], payload[14:18], payload[24:28]
            if op == 1 and tpa == peer_ip:
                out = (
                    src
                    + peer_mac
                    + (0x0806).to_bytes(2, "big")
                    + (1).to_bytes(2, "big")
                    + (0x0800).to_bytes(2, "big")
                    + (6).to_bytes(1, "big")
                    + (4).to_bytes(1, "big")
                    + (2).to_bytes(2, "big")
                    + peer_mac
                    + peer_ip
                    + sha
                    + spa
                )
        elif etype == 0x0800 and len(payload) >= 20:
            ihl = (payload[0] & 0xF) * 4
            if (
                payload[9] == 1
                and payload[16:20] == peer_ip
                and len(payload) >= ihl + 8
                and payload[ihl] == 8
            ):
                ip = bytearray(payload[:ihl])
                ip[12:16], ip[16:20] = ip[16:20], ip[12:16]
                ip[10:12] = b"\x00\x00"
                ip[10:12] = _checksum(bytes(ip)).to_bytes(2, "big")
                icmp = bytearray(payload[ihl:])
                icmp[0] = 0
                icmp[2:4] = b"\x00\x00"
                icmp[2:4] = _checksum(bytes(icmp)).to_bytes(2, "big")
                out = src + peer_mac + (0x0800).to_bytes(2, "big") + bytes(ip) + bytes(icmp)
        if out is not None:
            try:
                sock.sendall(len(out).to_bytes(4, "big") + out)
            except OSError:
                pass


def _serial_peer(path: Path, stop: threading.Event) -> None:
    sock = None
    while not stop.is_set() and sock is None:
        try:
            sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            sock.settimeout(0.5)
            sock.connect(str(path))
        except OSError:
            sock = None
            time.sleep(0.1)
    if sock is None:
        return
    while not stop.is_set():
        try:
            data = sock.recv(4096)
        except socket.timeout:
            continue
        except OSError:
            break
        if not data:
            break
        try:
            sock.sendall(data)
        except OSError:
            break


def run(mode: str, scenario_name) -> int:
    item = tl.scenario(scenario_name)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio, uart = logs / "stdio.log", logs / "uart.log"
    serial_sock = logs / "serial.sock"
    if serial_sock.exists():
        serial_sock.unlink()
    for path in (stdio, uart):
        path.write_text("")
    net_port = tl.free_port()
    rootfs = tl.ARTIFACTS / "rootfs.ext2"
    proc = subprocess.Popen(
        [
            tl.qemu(),
            "-M",
            item["qemu_machine"],
            "-cpu",
            "cortex-a72",
            "-smp",
            "4",
            "-m",
            tl.ram_mib(),
            "-kernel",
            str(kernel),
            "-display",
            "none",
            "-monitor",
            "none",
            "-serial",
            f"file:{stdio}",
            "-serial",
            f"file:{uart}",
            "-drive",
            f"file={rootfs},if=none,id=svcblk,format=raw,snapshot=on",
            "-device",
            "virtio-blk-pci,drive=svcblk",
            "-netdev",
            f"socket,id=svcnet,listen=127.0.0.1:{net_port}",
            "-device",
            "virtio-net-pci,netdev=svcnet",
            "-chardev",
            f"socket,id=svcser,path={serial_sock},server=on,wait=off",
            "-device",
            "virtio-serial-pci",
            "-device",
            "virtserialport,chardev=svcser,name=org.murus.serial",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    stop = threading.Event()
    threading.Thread(target=_net_peer, args=(net_port, stop), daemon=True).start()
    threading.Thread(target=_serial_peer, args=(serial_sock, stop), daemon=True).start()
    try:
        if mode == "audit-reject":
            tl.wait_for(
                [stdio, uart],
                [
                    "[smmu] audit failed",
                    "[smmu] audit failed: refusing to lock; service VM Linux not entered",
                ],
                min(item["timeout_s"], 90),
                name,
                forbidden=("[smmu] audit ok", "[smmu] lock ok", "[service] linux booted"),
            )
        else:
            tl.wait_for(
                [stdio, uart],
                [
                    "[smmu] audit ok",
                    "[smmu] lock ok",
                    "[smmu] lock probe fault",
                    "[smmu] shim->linux switch",
                    "[service] linux booted",
                    "PCI host bridge to bus 0000:00",
                    "[service] virtio_blk virtio0: [vda]",
                    "[guest1] net test: PASS",
                    "[guest1] vsock test: PASS",
                ],
                item["timeout_s"],
                name,
            )
    finally:
        stop.set()
        tl.stop(proc)
    both = "".join(p.read_text(errors="replace") for p in (stdio, uart) if p.exists())
    print(both)
    failed = False

    def require(text: str, what: str) -> None:
        nonlocal failed
        if text not in both:
            print(f"{name}: MISSING {what}: {text}", file=sys.stderr)
            failed = True

    def forbid(text: str, what: str) -> None:
        nonlocal failed
        if text in both:
            print(f"{name}: UNEXPECTED {what}: {text}", file=sys.stderr)
            failed = True

    if mode == "audit-reject":
        require("[smmu] audit failed", "audit rejection")
        require(
            "[smmu] audit failed: refusing to lock; service VM Linux not entered",
            "refuse lock",
        )
        forbid("[smmu] audit ok", "audit success")
        forbid("[smmu] lock ok", "lock success")
        forbid("[smmu] lock probe fault", "post-lock probe")
        forbid("[smmu] shim->linux switch", "Linux switch")
        forbid("[service] linux booted", "service Linux entry")
    else:
        require("[smmu] audit ok entries=64 registers=21", "full audit")
        require("table_hash=0x", "table hash evidence")
        require("[smmu] lock ok vm=1", "lock")
        require("pcie_mapped=1", "PCIe mapped at lock")
        require("smmu_mmio=AccessNone", "SMMU access revoked")
        require("window_ticks=", "shim window length")
        require("[smmu] lock probe fault vm1 write=1", "post-lock write fault")
        require(f"far={SMMU_CR0}", "probe target SMMU CR0")
        require("state_unchanged=1", "SMMU state unchanged after fault")
        require(
            "[smmu] shim->linux switch vm1 entry=0x58000000", "shim->Linux switch"
        )
        require("PCI host bridge to bus 0000:00", "PCI host bridge")
        require("ECAM at [mem 0xc0000000-0xcfffffff]", "ECAM window")
        require("[service] virtio_blk virtio0: [vda]", "virtio-blk-pci")
        require(
            "[service] virtio-pci 0000:00:02.0: enabling device", "virtio-net-pci"
        )
        require(
            "[service] virtio-pci 0000:00:03.0: enabling device", "virtio-serial-pci"
        )
        require("[guest1] net test: PASS", "generic guest net data path")
        require("[guest1] vsock test: PASS", "generic guest vsock data path")
        forbid("smmuv3", "SMMU node in guest DT")
        forbid("arm-smmu", "SMMU driver in guest")
        for bad in (
            "[smmu] audit failed",
            "[Murus] guest fault",
            "[Murus] LOCK FAILED",
            "panic",
        ):
            forbid(bad, f"failure marker {bad}")
    return tl.finish(name, 1 if failed else 0)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    parser.add_argument("--mode", choices=("normal", "audit-reject"), default="normal")
    args = parser.parse_args()
    return run(args.mode, args.scenario)


if __name__ == "__main__":
    raise SystemExit(main())
