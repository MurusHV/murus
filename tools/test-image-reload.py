#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Reverse injection: a reload must not bypass staging validation.

Uses the product `qemu-4vm-full` configuration and the QEMU platform event
fixture. After guest1 faults, its staging image CRC is corrupted through the
gdb debug entry; an ADR-018 external restart then reaches the shared
`reset_vm` reload path and must be rejected deterministically with
`rebuild-failed` before touching VM state. Restoring the CRC and issuing the
next sequence proves the same path then completes the reload. The same
sequence then runs for the SMMU owner (`service`), whose reset reloads both
the shim and its Linux image: a corrupt owner image must be rejected before
state is cleared, with the other VMs untouched.
"""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl

GICR_BASE = 0x080A0000
GICR_STRIDE = 0x20000
GICR_SGI_BASE = 0x10000
GICR_ISPENDR0 = 0x200
FIQ_FIXTURE_SGI = 15
ACTION_RESTART = 1
IMAGE_CRC_OFFSET = 28
SERVICE_INDEX = 1
SERVICE_CORE = 1


def text_of(paths) -> str:
    return "".join(p.read_text(errors="replace") if p.exists() else "" for p in paths)


def gdb_header() -> str:
    return (
        "set pagination off\n"
        "set confirm off\n"
        "target remote localhost:1234\n"
    )


def gdb_fault_script(handler: int, cpu: int) -> str:
    gicr = GICR_BASE + cpu * GICR_STRIDE + GICR_SGI_BASE + GICR_ISPENDR0
    return (
        gdb_header()
        + f"break *{hex(handler)}\n"
        + "continue\n"
        + f"set *(unsigned int*){hex(gicr)} = {hex(1 << FIQ_FIXTURE_SGI)}\n"
        + "delete breakpoints\n"
        + "detach\n"
        + "quit\n"
    )


def gdb_command_script(handler: int, control: int, target: int, seq: int) -> str:
    slot = control + 8
    return (
        gdb_header()
        + f"break *{hex(handler)}\n"
        + "continue\n"
        + f"set *(unsigned int*){hex(slot + 4)} = {ACTION_RESTART}\n"
        + f"set *(unsigned int*){hex(slot + 8)} = {target}\n"
        + f"set *(unsigned int*){hex(slot + 12)} = {seq}\n"
        + f"set *(unsigned int*){hex(slot)} = 1\n"
        + "delete breakpoints\n"
        + "detach\n"
        + "quit\n"
    )


def gdb_flip_script(handler: int, crc_addr: int) -> str:
    return (
        gdb_header()
        + f"break *{hex(handler)}\n"
        + "continue\n"
        + f"set *(unsigned int*){hex(crc_addr)} = *(unsigned int*){hex(crc_addr)} ^ 1\n"
        + "delete breakpoints\n"
        + "detach\n"
        + "quit\n"
    )


def run_gdb(gdb: str, script_text: str, path: Path, timeout: int = 40) -> None:
    path.write_text(script_text)
    out = subprocess.run(
        [gdb, "-batch", "-x", str(path)],
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    (path.with_suffix(".out")).write_text(out.stdout + out.stderr)
    if out.returncode != 0:
        raise AssertionError(
            f"gdb failed rc={out.returncode}: {out.stdout + out.stderr}"
        )


def wait_added(paths, base_text, markers, timeout, label, proc, forbidden=()) -> str:
    logs = list(paths)
    base = {marker: base_text.count(marker) for marker in markers}
    start = time.monotonic()
    deadline = start + timeout
    while time.monotonic() < deadline:
        text = text_of(logs)
        for bad in forbidden:
            if bad in text:
                tl.print_tail(logs, label)
                raise AssertionError(f"{label}: unexpected marker {bad!r}")
        if proc.poll() is not None:
            tl.print_tail(logs, label)
            raise AssertionError(f"{label}: QEMU exited with {proc.returncode}")
        if all(text.count(marker) > base[marker] for marker in markers):
            print(f"{label}: condition met in {time.monotonic() - start:.1f}s", flush=True)
            return text
        time.sleep(0.25)
    tl.print_tail(logs, label)
    text = text_of(logs)
    missing = [marker for marker in markers if text.count(marker) <= base[marker]]
    raise AssertionError(f"{label}: timeout after {timeout:.0f}s; missing={missing}")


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
    control = tl.symbol_address(kernel, "murus_platform_control")
    guest1 = next(
        image for image in tl.staging_images(item["config"]) if image["vm"] == "guest1"
    )
    crc_addr = guest1["base"] + IMAGE_CRC_OFFSET
    service = next(
        image for image in tl.staging_images(item["config"]) if image["vm"] == "service"
    )
    service_crc_addr = service["base"] + IMAGE_CRC_OFFSET
    print(
        f"{name}: guest1 staging base={hex(guest1['base'])} crc_addr={hex(crc_addr)}",
        flush=True,
    )
    print(
        f"{name}: service staging base={hex(service['base'])} crc_addr={hex(service_crc_addr)}",
        flush=True,
    )

    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    hv_log = logs / "hv-uart.log"
    vm_log = logs / "vm-uart.log"
    hv_log.write_text("")
    vm_log.write_text("")
    serial_sock = logs / "serial.sock"
    if serial_sock.exists():
        serial_sock.unlink()
    net_port = tl.free_port()
    # Same product-form device wiring as qemu-4vm-full, but both UARTs are
    # recorded to files so no console client is needed for this scenario.
    serial_args = [
        "-monitor", "none",
        "-serial", f"file:{hv_log}",
        "-serial", f"file:{vm_log}",
        "-drive", f"file={tl.ARTIFACTS / 'rootfs.guest1.ext2'},if=none,id=svcblk,format=raw,snapshot=on",
        "-device", "virtio-blk-pci,drive=svcblk",
        "-netdev", f"socket,id=svcnet,listen=127.0.0.1:{net_port}",
        "-device", "virtio-net-pci,netdev=svcnet",
        "-chardev", f"socket,id=svcser,path={serial_sock},server=on,wait=off",
        "-device", "virtio-serial-pci",
        "-device", "virtserialport,chardev=svcser,name=org.murus.serial",
    ]
    proc = tl.start_qemu(
        kernel, item, hv_log, vm_log, serial_args=serial_args, extra_args=["-s"]
    )
    stop = threading.Event()
    threading.Thread(target=tl.net_peer, args=(net_port, stop), daemon=True).start()
    threading.Thread(target=tl.serial_peer, args=(serial_sock, stop), daemon=True).start()
    logs_list = [hv_log, vm_log]
    gdb_dir = logs / "gdb"
    gdb_dir.mkdir(exist_ok=True)
    global_forbidden = (
        "[Murus] guest fault",
        "unexpected lower-EL exception",
        "unexpected EL2 exception",
        "platform exit status=",
        "TEST FAIL",
        "Kernel panic",
        "[smmu] audit failed",
        "[Murus] LOCK FAILED",
    )
    try:
        tl.wait_for(
            logs_list,
            [
                "vms=4",
                *tl.role_wait_markers(item["config"]),
                "[smmu] audit ok",
                "[smmu] lock ok",
                "[smmu] lock probe fault",
                "[smmu] shim->linux switch",
                "[service] linux booted",
                "[guest1] linux booted",
                "[guest1] net test: PASS",
                "[guest1] vsock test: PASS",
                "[guest2] linux booted",
            ],
            item["timeout_s"],
            name + " boot",
            forbidden=global_forbidden,
        )

        # Halt guest1 through the real lower-EL Group-0 FIQ fixture.
        before = text_of(logs_list)
        run_gdb(gdb, gdb_fault_script(handler, 2), gdb_dir / "fault-guest1.gdb")
        wait_added(
            logs_list,
            before,
            [
                '[Murus] guest async fault vm2 name="guest1" kind=fiq core=2',
                "[Murus] vm-state vm=guest1 idx=2 state=halted reason=async-fault seq=0",
            ],
            60,
            name + " guest1 fault",
            proc,
            forbidden=global_forbidden,
        )

        # Corrupt the staged image CRC, then request a restart of the halted VM.
        run_gdb(gdb, gdb_flip_script(handler, crc_addr), gdb_dir / "corrupt-crc.gdb")
        before = text_of(logs_list)
        run_gdb(gdb, gdb_command_script(handler, control, 2, 1), gdb_dir / "restart-bad.gdb")
        wait_added(
            logs_list,
            before,
            [
                "[Murus] external restart accepted vm=guest1 idx=2 action=1 seq=1",
                "[Murus] vm-state vm=guest1 idx=2 state=restart-rejected reason=rebuild-failed seq=1",
                "[Murus] external restart rejected vm=guest1 idx=2 action=1 seq=1 reason=rebuild-failed",
            ],
            60,
            name + " corrupt reload rejected",
            proc,
            forbidden=global_forbidden,
        )
        rejected = text_of(logs_list)
        if "[Murus] external restart completed vm=guest1 idx=2 action=1 seq=1" in rejected:
            raise AssertionError(f"{name}: corrupt reload reported completion")

        # Restore the CRC and retry through the same reset_vm path.
        run_gdb(gdb, gdb_flip_script(handler, crc_addr), gdb_dir / "restore-crc.gdb")
        before = text_of(logs_list)
        run_gdb(gdb, gdb_command_script(handler, control, 2, 2), gdb_dir / "restart-good.gdb")
        wait_added(
            logs_list,
            before,
            [
                "[Murus] vm-state vm=guest1 idx=2 state=restart-accepted reason=external-restart seq=2",
                "[Murus] external restart accepted vm=guest1 idx=2 action=1 seq=2",
                "[Murus] vm-state vm=guest1 idx=2 state=restart-completed reason=external-restart seq=2",
                "[Murus] external restart completed vm=guest1 idx=2 action=1 seq=2",
                "[Murus] vm-state vm=guest1 idx=2 state=running reason=external-restart seq=2",
            ],
            120,
            name + " restored reload accepted/completed",
            proc,
            forbidden=global_forbidden,
        )
        wait_added(
            logs_list,
            before,
            [
                "[guest1] linux booted",
                "[guest1] net test: PASS",
            ],
            180,
            name + " restored guest1 boot",
            proc,
            forbidden=global_forbidden,
        )

        # Second segment: the SMMU owner (`service`). `reset_vm` must validate
        # the owner's Linux image as well as the shim before clearing state;
        # a corrupt owner image must reject the restart without touching the
        # other three VMs, and restoring it must replay the SMMU sequence.
        before = text_of(logs_list)
        run_gdb(gdb, gdb_fault_script(handler, SERVICE_CORE), gdb_dir / "fault-service.gdb")
        wait_added(
            logs_list,
            before,
            [
                '[Murus] guest async fault vm1 name="service" kind=fiq core=1',
                "[Murus] vm-state vm=service idx=1 state=halted reason=async-fault seq=0",
            ],
            60,
            name + " service fault",
            proc,
            forbidden=global_forbidden,
        )

        run_gdb(
            gdb,
            gdb_flip_script(handler, service_crc_addr),
            gdb_dir / "corrupt-service-crc.gdb",
        )
        before = text_of(logs_list)
        run_gdb(
            gdb,
            gdb_command_script(handler, control, SERVICE_INDEX, 3),
            gdb_dir / "restart-service-bad.gdb",
        )
        wait_added(
            logs_list,
            before,
            [
                "[Murus] external restart accepted vm=service idx=1 action=1 seq=3",
                "[Murus] vm-state vm=service idx=1 state=restart-rejected reason=rebuild-failed seq=3",
                "[Murus] external restart rejected vm=service idx=1 action=1 seq=3 reason=rebuild-failed",
            ],
            60,
            name + " corrupt owner reload rejected",
            proc,
            forbidden=global_forbidden,
        )
        rejected = text_of(logs_list)
        if "[Murus] external restart completed vm=service idx=1 action=1 seq=3" in rejected:
            raise AssertionError(f"{name}: corrupt owner reload reported completion")
        time.sleep(1.0)
        still_alive = text_of(logs_list)
        if proc.poll() is not None:
            raise AssertionError(f"{name}: QEMU exited after owner restart rejection")
        if still_alive.count("Type-1 hypervisor booting") != 1:
            raise AssertionError(f"{name}: owner restart rejection reset the machine")

        # Restore the owner image and retry the same reset_vm path.
        run_gdb(
            gdb,
            gdb_flip_script(handler, service_crc_addr),
            gdb_dir / "restore-service-crc.gdb",
        )
        before = text_of(logs_list)
        run_gdb(
            gdb,
            gdb_command_script(handler, control, SERVICE_INDEX, 4),
            gdb_dir / "restart-service-good.gdb",
        )
        wait_added(
            logs_list,
            before,
            [
                "[Murus] vm-state vm=service idx=1 state=restart-accepted reason=external-restart seq=4",
                "[Murus] external restart accepted vm=service idx=1 action=1 seq=4",
                "[Murus] vm-state vm=service idx=1 state=restart-completed reason=external-restart seq=4",
                "[Murus] external restart completed vm=service idx=1 action=1 seq=4",
                "[Murus] vm-state vm=service idx=1 state=running reason=external-restart seq=4",
            ],
            120,
            name + " restored owner reload accepted/completed",
            proc,
            forbidden=global_forbidden,
        )
        wait_added(
            logs_list,
            before,
            [
                "[smmu] audit ok",
                "[smmu] lock ok",
                "[smmu] lock probe fault",
                "[smmu] shim->linux switch",
                "[service] linux booted",
            ],
            180,
            name + " restored owner SMMU replay and boot",
            proc,
            forbidden=global_forbidden,
        )

        time.sleep(1.0)
        final = text_of(logs_list)
        for bad in global_forbidden:
            if bad in final:
                raise AssertionError(f"{name}: forbidden marker after reload: {bad!r}")
        if final.count("[Murus] external restart completed") != 2:
            raise AssertionError(f"{name}: expected exactly two completed reloads")
        if final.count("[Murus] external restart rejected") != 2:
            raise AssertionError(f"{name}: expected exactly two rejected reloads")
        if final.count("Type-1 hypervisor booting") != 1:
            raise AssertionError(f"{name}: unexpected hypervisor reboot")
    finally:
        stop.set()
        tl.stop(proc)
    print(
        f"{name}: corrupt staging reloads rejected with rebuild-failed for "
        "guest1 and the SMMU owner service; restored images reloaded "
        "through reset_vm",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
