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
batch 2 finalizes the SMMU assertion set and derives the expected VM index and
addresses from the selected scenario config instead of duplicating constants.
"""
from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

# The audited register list and stream-table entry width are hypervisor
# constants (crates/hv-core/src/smmu.rs and config.rs), not per-scenario data.
SMMU_REGISTER_COUNT = 21
SMMU_STE_BYTES = 64
SMMU_CR0_OFFSET = 0x20


def _parse_scenario_config(path: Path) -> dict:
    """Read the scalar/table subset needed by this test.

    The host Python may predate ``tomllib``; scenario configs only use
    ``[table]``, ``[[array]]`` and scalar assignments for the fields below.
    """
    data: dict = {}
    current = data
    for raw in path.read_text().splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("[[") and line.endswith("]]"):
            name = line[2:-2].strip()
            current = {}
            data.setdefault(name, []).append(current)
        elif line.startswith("[") and line.endswith("]"):
            name = line[1:-1].strip()
            current = data.setdefault(name, {})
        elif "=" in line:
            key, value = line.split("=", 1)
            value = value.strip()
            if len(value) >= 2 and value[0] == value[-1] == '"':
                parsed: object = value[1:-1]
            else:
                try:
                    parsed = int(value, 0)
                except ValueError:
                    parsed = value
            current[key.strip()] = parsed
    return data


def _expectations(item: dict) -> dict:
    """Derive the four-VM SMMU coordinates from the scenario config."""
    config = _parse_scenario_config(tl.REPO / item["config"])
    vms = config.get("vm", [])
    service = next(
        (pair for pair in enumerate(vms) if pair[1].get("name") == "service"),
        None,
    )
    smmu = config.get("smmu")
    shim = config.get("shim")
    if service is None or not isinstance(smmu, dict):
        raise SystemExit(
            f"config {item['config']}: missing service VM or [smmu] section"
        )
    index, vm = service
    if not isinstance(shim, dict) or shim.get("vm") != vm.get("name"):
        raise SystemExit(
            f"config {item['config']}: missing [shim] for the service VM"
        )
    entries = 1 << int(smmu["log2size"])
    return {
        "service_index": index,
        "service_boot_entry": int(vm["ram_base"]) + int(shim["entry_offset"]),
        "service_entry": int(vm["ram_base"]) + int(vm.get("entry_offset", 0)),
        "service_uart": int(vm["uart_base"]),
        "service_pcpu": int(vm["pcpu"]),
        "far": int(smmu["base"]) + SMMU_CR0_OFFSET,
        "entries": entries,
        "table_bytes": entries * SMMU_STE_BYTES,
    }


def run(mode: str, scenario_name) -> int:
    item = tl.scenario(scenario_name)
    name = item["scenario"]
    expect = _expectations(item)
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
    rootfs = tl.ARTIFACTS / "rootfs.guest1.ext2"
    tl.require_staging_images(item)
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
            *tl.loader_args(item["config"]),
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
    threading.Thread(target=tl.net_peer, args=(net_port, stop), daemon=True).start()
    threading.Thread(target=tl.serial_peer, args=(serial_sock, stop), daemon=True).start()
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
                    *tl.role_wait_markers(item["config"]),
                    "[service] linux booted",
                    "PCI host bridge to bus 0000:00",
                    "[service] virtio_blk virtio0: [vda]",
                    "[guest1] net test: PASS",
                    "[guest1] vsock test: PASS",
                    "[guest2] fp test: PASS",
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
        if not tl.has_marker(both, text):
            print(f"{name}: MISSING {what}: {text}", file=sys.stderr)
            failed = True

    def forbid(text: str, what: str) -> None:
        nonlocal failed
        if tl.has_marker(both, text):
            print(f"{name}: UNEXPECTED {what}: {text}", file=sys.stderr)
            failed = True

    def order(before: str, after: str) -> None:
        nonlocal failed
        first, second = tl.find_marker(both, before), tl.find_marker(both, after)
        if first < 0 or second < 0 or first >= second:
            print(f"{name}: ORDER VIOLATION {before} < {after}", file=sys.stderr)
            failed = True

    def exactly_once(text: str, what: str) -> None:
        nonlocal failed
        count = tl.count_marker(both, text)
        if count != 1:
            print(
                f"{name}: EXPECTED ONE {what}: {text} (found {count})",
                file=sys.stderr,
            )
            failed = True

    if mode == "audit-reject":
        require("[smmu] audit failed", "audit rejection")
        require(
            "[smmu] audit failed: refusing to lock; service VM Linux not entered",
            "refuse lock",
        )
        require(" ids=1 ", "ID snapshot unchanged under audit rejection")
        require(" registers=1 ", "programmable-register audit passed")
        require("table_hash=0 ", "table hash mismatch detected")
        require("state_hash_ok=0", "state hash mismatch detected")
        forbid("[smmu] audit ok", "audit success")
        forbid("[smmu] lock ok", "lock success")
        forbid("[smmu] lock probe fault", "post-lock probe")
        forbid("[smmu] shim->linux switch", "Linux switch")
        forbid("[service] linux booted", "service Linux entry")
        forbid("[guest2] fp test: FAIL", "guest2 FP/SIMD state")
    else:
        require(
            f"[Murus] vm{expect['service_index']} name=\"service\" "
            f"entry={expect['service_boot_entry']:#x} "
            f"uart={expect['service_uart']:#x} pcpu={expect['service_pcpu']}",
            "service VM slot and coordinates",
        )
        require(
            f"[Murus] smmu audit coverage: table={expect['table_bytes']} bytes "
            f"registers={SMMU_REGISTER_COUNT}",
            "stream-table coverage",
        )
        require(
            "[smmu] enumerate channels: mmio=checked alias=N/A qemu-single-window "
            "secure_el3=N/A qemu-no-el3 power_clock_reset=N/A qemu-virt",
            "enumerate channels",
        )
        require(
            f"[smmu] audit ok entries={expect['entries']} "
            f"registers={SMMU_REGISTER_COUNT}",
            "full audit",
        )
        require("table_hash=0x", "table hash evidence")
        require("state_hash=0x", "state hash evidence")
        require(f"[smmu] lock ok vm={expect['service_index']}", "lock")
        require("pcie_mapped=1", "PCIe mapped at lock")
        require("smmu_mmio=AccessNone", "SMMU access revoked")
        require("window_ticks=", "shim window length")
        require(
            f"[smmu] lock probe fault vm{expect['service_index']} write=1",
            "post-lock write fault",
        )
        require(f"far={expect['far']:#x}", "probe target SMMU CR0")
        require("state_unchanged=1", "SMMU state unchanged after fault")
        require(
            f"[smmu] shim->linux switch vm{expect['service_index']} "
            f"entry={expect['service_entry']:#x}",
            "shim->Linux switch",
        )
        order("[smmu] audit ok", "[smmu] lock ok")
        order("[smmu] lock ok", "[smmu] lock probe fault")
        order("[smmu] lock probe fault", "[smmu] shim->linux switch")
        order("[smmu] shim->linux switch", "[service] linux booted")
        order('[Murus] vm0 name="primacy"', '[Murus] vm1 name="service"')
        order('[Murus] vm1 name="service"', '[Murus] vm2 name="guest1"')
        order('[Murus] vm1 name="service"', '[Murus] vm3 name="guest2"')
        require("[primacy] guest", "primacy VM runs in the SMMU scenario")
        for marker in (
            "[smmu] audit ok",
            "[smmu] lock ok",
            "[smmu] lock probe fault",
            "[smmu] shim->linux switch",
            "[service] linux booted",
        ):
            exactly_once(marker, "five-step marker")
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
        require("[guest2] fp test: PASS", "guest2 FP/SIMD state under TDM")
        forbid("smmuv3", "SMMU node in guest DT")
        forbid("arm-smmu", "SMMU driver in guest")
        for bad in (
            "[smmu] audit failed",
            "[Murus] guest fault",
            "[Murus] LOCK FAILED",
            "panic",
            "[guest2] fp test: FAIL",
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
