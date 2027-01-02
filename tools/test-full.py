#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Cumulative four-VM product-form scenario (batch 5).

Boots the reference product configuration: four VMs under static TDM, the
service VM owning SMMUv3/PCIe and the virtio backend, guest1 running the
generic net/vsock data plane, all six static IPC channels, and the dual-UART
console mux using the same QEMU wiring as `make run`.

The scenario asserts every batch 1-4 acceptance in one boot:
  * four-VM boot and VM coordinates;
  * SMMU audit, lock, post-lock probe fault, shim->Linux switch, PCIe/ECAM and
    virtio block/net/serial devices;
  * guest1 net and vsock data paths plus all six IPC channels paired exactly
    once (guest2 runs both vCPUs under the static TDM table);
  * console focus/help/pause commands over the real TCP console channel, with
    guest tags on UART1 and EL2 logs on UART0.
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import console_check as cc
import testlib as tl

SMMU_REGISTER_COUNT = 21
SMMU_STE_BYTES = 64
SMMU_CR0_OFFSET = 0x20

CHANNELS = {
    "ch0 primacy->guest1": (
        "[primacy] ipc sent c0",
        "[guest1] [ipc-linux] recv PASS channel=0 from=0",
    ),
    "ch1 guest1->primacy": (
        "[guest1] [ipc-linux] send PASS channel=1 to=0",
        "[primacy] ipc recv c1 m2-c1",
    ),
    "ch2 primacy->guest2": (
        "[primacy] ipc sent c2",
        "[guest2] [ipc-linux] recv PASS channel=2 from=0",
    ),
    "ch3 guest2->primacy": (
        "[guest2] [ipc-linux] send PASS channel=3 to=0",
        "[primacy] ipc recv c3 m3-c3",
    ),
    "ch4 guest1->guest2": (
        "[guest1] [ipc-linux] send PASS channel=4 to=3",
        "[guest2] [ipc-linux] recv PASS channel=4 from=2",
    ),
    "ch5 guest2->guest1": (
        "[guest2] [ipc-linux] send PASS channel=5 to=2",
        "[guest1] [ipc-linux] recv PASS channel=5 from=3",
    ),
}

FORBIDDEN = (
    "[smmu] audit failed",
    "[Murus] guest fault",
    "[Murus] LOCK FAILED",
    "panic",
    "[ipc-linux] send FAIL",
    "[ipc-linux] recv FAIL",
    "[primacy] ipc error",
    "[primacy] ipc FAIL",
    "linux ipc test exit 1",
    "linux ipc test: FAIL",
    "[guest2] fp test: FAIL",
    "net test: FAIL",
    "vsock test: FAIL",
    "unexpected EL2 exception",
    "Kernel panic",
    "can't access tty",
)


def _parse_scenario_config(path: Path) -> dict:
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
    config = _parse_scenario_config(tl.REPO / item["config"])
    vms = config.get("vm", [])
    service = next(
        (pair for pair in enumerate(vms) if pair[1].get("name") == "service"),
        None,
    )
    smmu = config.get("smmu")
    shim = config.get("shim")
    if service is None or not isinstance(smmu, dict):
        raise SystemExit(f"config {item['config']}: missing service VM or [smmu] section")
    index, vm = service
    if not isinstance(shim, dict) or shim.get("vm") != vm.get("name"):
        raise SystemExit(f"config {item['config']}: missing [shim] for the service VM")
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


def wait_combined(
    link: cc.Link,
    hv_log: Path,
    markers: list,
    timeout: float,
    label: str,
    proc: subprocess.Popen,
) -> tuple:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        link.pump(0.1)
        hv = hv_log.read_text(errors="replace") if hv_log.exists() else ""
        uart1 = link.history.decode(errors="replace")
        both = hv + uart1
        if proc.poll() is not None:
            missing = [marker for marker in markers if not tl.has_marker(both, marker)]
            raise AssertionError(
                f"{label}: QEMU exited with {proc.returncode} before markers; "
                f"missing={missing}; tail={both[-2000:]!r}"
            )
        for bad in FORBIDDEN:
            if tl.has_marker(both, bad):
                raise AssertionError(f"{label}: unexpected marker {bad!r}")
        if all(tl.has_marker(both, marker) for marker in markers):
            return hv, uart1
        time.sleep(0.05)
    hv = hv_log.read_text(errors="replace") if hv_log.exists() else ""
    uart1 = link.history.decode(errors="replace")
    both = hv + uart1
    missing = [marker for marker in markers if not tl.has_marker(both, marker)]
    raise AssertionError(
        f"{label}: timeout after {timeout:.0f}s; missing={missing}; "
        f"tail={both[-2000:]!r}"
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    escape, escape_name, _ = tl.console_escape(item)
    print(
        f"TEST: {name}: {item['description']} "
        f"(prefix={escape_name} 0x{escape:02x})",
        flush=True,
    )
    expect = _expectations(item)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    hv_log = logs / "hv-uart.log"
    vm_log = logs / "vm-uart.log"
    serial_sock = logs / "serial.sock"
    if serial_sock.exists():
        serial_sock.unlink()
    hv_log.write_text("")
    vm_log.write_text("")
    port = tl.console_port()
    net_port = tl.free_port()
    fields = {
        "rootfs_artifact": tl.ARTIFACTS / "rootfs.guest1.ext2",
        "net_port": net_port,
        "serial_sock": serial_sock,
    }
    serial_args = tl.qemu_special_args(item, hv_log, vm_log, port, fields)
    proc = tl.start_qemu(kernel, item, hv_log, vm_log, serial_args=serial_args, stdin_pipe=True)
    stop = threading.Event()
    threading.Thread(target=tl.net_peer, args=(net_port, stop), daemon=True).start()
    threading.Thread(target=tl.serial_peer, args=(serial_sock, stop), daemon=True).start()
    link = None
    failed = False
    try:
        link = cc.connect(port, 30)
        markers = [
            "vms=4",
            '[Murus] vm0 name="primacy"',
            '[Murus] vm1 name="service"',
            '[Murus] vm2 name="guest1"',
            '[Murus] vm3 name="guest2"',
            "[smmu] audit ok",
            "[smmu] lock ok",
            "[smmu] lock probe fault",
            "[smmu] shim->linux switch",
            "[primacy] guest",
            "[service] linux booted",
            "[guest1] linux booted",
            "[guest2] linux booted",
            "[service] virtio_blk virtio0: [vda]",
            "[guest1] net test: PASS",
            "[guest1] vsock test: PASS",
            "[guest1] linux ipc test exit 0",
            "[guest2] linux ipc test exit 0",
            "[guest2] fp test: PASS",
            "[guest2] smp: Brought up 1 node, 2 CPUs",
            "[guest2] CPU1: Booted secondary processor",
        ]
        role_markers = tl.role_markers(item["config"])
        for role in role_markers:
            markers.append(role["marker"])
            if role["stub"]:
                markers.append(role["heartbeat"])
        for sender, receiver in CHANNELS.values():
            markers += [sender, receiver]
        hv, uart1 = wait_combined(
            link, hv_log, markers, item["timeout_s"], name + " boot", proc
        )

        def require(haystack: str, text: str, what: str) -> None:
            nonlocal failed
            if not tl.has_marker(haystack, text):
                print(f"{name}: MISSING {what}: {text}", file=sys.stderr)
                failed = True

        def forbid(haystack: str, text: str, what: str) -> None:
            nonlocal failed
            if tl.has_marker(haystack, text):
                print(f"{name}: FORBIDDEN {what}: {text}", file=sys.stderr)
                failed = True

        def exactly_once(haystack: str, text: str, what: str) -> None:
            nonlocal failed
            count = tl.count_marker(haystack, text)
            if count != 1:
                print(f"{name}: expected once {what}: {text} (saw {count})", file=sys.stderr)
                failed = True

        def order(text: str, first: str, second: str) -> None:
            nonlocal failed
            if not (0 <= tl.find_marker(text, first) < tl.find_marker(text, second)):
                print(f"{name}: ORDER {first} -> {second}", file=sys.stderr)
                failed = True

        # Each VM must report the identity of its staged role image: the Linux
        # role marker from /etc/murus-role, or the bare-metal stub marker plus
        # its heartbeat for primacy.
        for role in role_markers:
            require(uart1, role["marker"], f"{role['vm']} role marker")
            if role["stub"]:
                require(uart1, role["heartbeat"], f"{role['vm']} stub heartbeat")

        # CONFIG_PRINTK_TIME puts a timestamp ahead of each kernel message
        # while the platform tag stays first. Keep at least one timestamped
        # line per Linux VM as a regression check for the defconfig option.
        for vm_tag in ("service", "guest1", "guest2"):
            if not re.search(rf"\[{vm_tag}\] \[\s*\d+\.\d+\] ", uart1):
                print(f"{name}: MISSING printk timestamp in [{vm_tag}] output", file=sys.stderr)
                failed = True

        # Four-VM coordinates and SMMU/PCIe evidence are EL2 output on UART0.
        require(
            hv,
            f"[Murus] vm{expect['service_index']} name=\"service\" "
            f"entry={expect['service_boot_entry']:#x} "
            f"uart={expect['service_uart']:#x} pcpu={expect['service_pcpu']}",
            "service VM slot and coordinates",
        )
        require(
            hv,
            f"[Murus] smmu audit coverage: table={expect['table_bytes']} bytes "
            f"registers={SMMU_REGISTER_COUNT}",
            "stream-table coverage",
        )
        require(hv, "[smmu] enumerate channels:", "enumerate channels")
        require(hv, f"[smmu] audit ok entries={expect['entries']} registers={SMMU_REGISTER_COUNT}", "full audit")
        require(hv, "table_hash=0x", "table hash evidence")
        require(hv, "state_hash=0x", "state hash evidence")
        require(hv, f"[smmu] lock ok vm={expect['service_index']}", "lock")
        require(hv, "pcie_mapped=1", "PCIe mapped at lock")
        require(hv, "smmu_mmio=AccessNone", "SMMU access revoked")
        require(hv, "window_ticks=", "shim window length")
        require(hv, f"[smmu] lock probe fault vm{expect['service_index']} write=1", "post-lock write fault")
        require(hv, f"far={expect['far']:#x}", "probe target SMMU CR0")
        require(hv, "state_unchanged=1", "SMMU state unchanged after fault")
        require(hv, f"[smmu] shim->linux switch vm{expect['service_index']} entry={expect['service_entry']:#x}", "shim->Linux switch")
        order(hv, "[smmu] audit ok", "[smmu] lock ok")
        order(hv, "[smmu] lock ok", "[smmu] lock probe fault")
        order(hv, "[smmu] lock probe fault", "[smmu] shim->linux switch")
        # EL2 logs stay on UART0 while guest Linux output is on UART1; the
        # shim switch is emitted by EL2 before service Linux can print.
        # Compare across the concatenated log (same convention as test-smmu.py)
        # because the two UARTs are captured as separate streams.
        order(hv + uart1, "[smmu] shim->linux switch", "[service] linux booted")

        # Guest output and the console channel are UART1; EL2 logs stay on UART0.
        require(uart1, "PCI host bridge to bus 0000:00", "PCI host bridge")
        require(uart1, "ECAM at [mem 0xc0000000-0xcfffffff]", "ECAM window")
        require(uart1, "[service] virtio_blk virtio0: [vda]", "virtio-blk-pci")
        require(uart1, "[service] virtio-pci 0000:00:02.0: enabling device", "virtio-net-pci")
        require(uart1, "[service] virtio-pci 0000:00:03.0: enabling device", "virtio-serial-pci")
        for marker in (
            "[smmu] audit ok",
            "[smmu] lock ok",
            "[smmu] lock probe fault",
            "[smmu] shim->linux switch",
            "[service] linux booted",
        ):
            exactly_once(hv if marker.startswith("[smmu]") else uart1, marker, "five-step marker")
        require(uart1, "[primacy] guest", "primacy VM runs")
        require(uart1, "[guest1] net test: PASS", "generic guest net data path")
        require(uart1, "[guest1] vsock test: PASS", "generic guest vsock data path")
        require(uart1, "[guest2] fp test: PASS", "guest2 FP/SIMD state under TDM")
        for label, (sender, receiver) in CHANNELS.items():
            for marker in (sender, receiver):
                exactly_once(uart1, marker, label)
                require(uart1, marker, label)
        if "[service] [ipc-linux]" in uart1 or "[service] linux ipc test" in uart1:
            print(f"{name}: service VM must have no IPC endpoints", file=sys.stderr)
            failed = True

        # Dual-UART routing: guest tags never appear in the EL2-only UART0 log.
        for tag in ("[primacy]", "[service]", "[guest1]", "[guest2]"):
            forbid(hv, tag, "guest tag on EL2 UART0")
        forbid(uart1, "[Murus] vm0 name=", "EL2 boot line on guest UART1")
        forbid(uart1, "smmuv3", "SMMU node in guest DT")
        forbid(uart1, "arm-smmu", "SMMU driver in guest")

        # Real console channel commands (the same nc/TCP wiring as `make run`).
        for digit, target in ((3, "guest1"), (2, "service"), (4, "guest2"), (0, "log-only")):
            link.clear()
            link.send(bytes([escape]) + str(digit).encode())
            link.expect(
                f"[murus-console] focus={target} prefix={escape_name} (0x{escape:02x})",
                10,
                f"focus={target}",
            )
        link.clear()
        link.send(bytes([escape]) + b"p")
        link.expect("guest UART logs paused", 10, "pause acknowledgement")
        link.send(bytes([escape]) + b"p")
        link.expect("guest UART logs resumed", 10, "resume acknowledgement")
        link.clear()
        link.send(bytes([escape]) + b"?")
        link.expect(f"[murus-console] prefix={escape_name} (0x{escape:02x}):", 10, "help")
        if proc.poll() is not None:
            raise AssertionError(f"{name}: QEMU exited during console traffic")
        if b"[murus-console] focus=guest1" not in link.history:
            raise AssertionError(f"{name}: console focus response not on UART1")
        if proc.stdin is None:
            raise AssertionError(f"{name}: QEMU monitor stdin is not a pipe")
        proc.stdin.write(b"quit\n")
        proc.stdin.flush()
        tl.wait_exit(proc, 10, name + " monitor quit")
    except Exception:
        try:
            (logs / "uart1.log").write_bytes(link.history)
        except Exception:
            pass
        raise
    finally:
        stop.set()
        if proc.poll() is None:
            tl.stop(proc)
        # Keep the raw UART1 history for both pass and fail runs so timestamp
        # and console-mux evidence can be inspected after a successful test.
        if link is not None:
            try:
                (logs / "uart1.log").write_bytes(link.history)
            except Exception:
                pass
    if failed:
        print(f"{name}: FAIL", file=sys.stderr)
        return tl.finish(name, 1)
    print(
        f"{name}: 4 VMs, SMMU/PCIe + virtio, 6 paired IPC channels, guest2 2-vCPU TDM, "
        "dual-UART console mux and focus/pause/help verified",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
