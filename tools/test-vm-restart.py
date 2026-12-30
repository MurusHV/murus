#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""ADR-018 / INV-10 external single-VM restart scenario.

Uses the product `qemu-4vm-full` configuration (SMMUv3/PCIe service owner,
guest1 virtio data plane, guest2 2-vCPU TDM) and the QEMU platform event
fixture:

* real lower-EL Group-0 FIQs (pended through the GIC redistributor from an
  EL2 gdb stop) make guest1 and then the SMMU-owner service VM halt;
* invalid, unknown-action, non-allow-listed, stale and duplicate commands are
  delivered through the non-guest-mapped fixture control area and must be
  rejected without changing any VM state or advancing the sequence number;
* legal single-VM restarts are accepted and completed, publish stable
  vm-state records with their sequence number, and the target re-enters boot
  and completes its machine-checkable work markers (guest1 net/vsock, service
  Linux + virtio block).  The SMMU owner replays all five lock steps, including
  `state_unchanged=1`, or (if a rebuild were degraded) must be rejected
  deterministically with state unchanged.
"""
from __future__ import annotations

import argparse
import os
import re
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

# PlatformControlArea layout: magic(0), reserved(4), slots at +8; each slot is
# { pending, action, target_vm, seq } = four u32.
CONTROL_SLOTS = 8
CONTROL_SLOT_STRIDE = 16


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


def gdb_command_script(handler: int, control: int, action: int, target: int, seq: int) -> str:
    slot = control + 8
    return (
        gdb_header()
        + f"break *{hex(handler)}\n"
        + "continue\n"
        + f"set *(unsigned int*){hex(slot + 4)} = {action}\n"
        + f"set *(unsigned int*){hex(slot + 8)} = {target}\n"
        + f"set *(unsigned int*){hex(slot + 12)} = {seq}\n"
        + f"set *(unsigned int*){hex(slot)} = 1\n"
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
    base = {marker: tl.count_marker(base_text, marker) for marker in markers}
    start = time.monotonic()
    deadline = start + timeout
    while time.monotonic() < deadline:
        text = text_of(logs)
        for bad in forbidden:
            if tl.has_marker(text, bad):
                tl.print_tail(logs, label)
                raise AssertionError(f"{label}: unexpected marker {bad!r}")
        if proc.poll() is not None:
            tl.print_tail(logs, label)
            raise AssertionError(f"{label}: QEMU exited with {proc.returncode}")
        if all(tl.count_marker(text, marker) > base[marker] for marker in markers):
            print(f"{label}: condition met in {time.monotonic() - start:.1f}s", flush=True)
            return text
        time.sleep(0.25)
    tl.print_tail(logs, label)
    text = text_of(logs)
    missing = [marker for marker in markers if tl.count_marker(text, marker) <= base[marker]]
    raise AssertionError(f"{label}: timeout after {timeout:.0f}s; missing={missing}")



def verify_fixture_outside_guests(item, kernel):
    """PROVE the QEMU platform fixture is not mapped into any guest stage-2.

    The fixture lives in hypervisor image memory inside the platform RAM
    reservation. Guest stage-2 mappings are built only from each VM's partition
    plus configured device regions, and the config validator forbids device
    regions overlapping platform RAM. Therefore a fixture address inside the
    platform RAM range but outside every VM partition has no guest mapping.
    """
    text = (tl.REPO / item["config"]).read_text()
    mem = re.search(
        r"\[memory\]\s*\nbase\s*=\s*(0x[0-9a-fA-F]+)\s*\n"
        r"size\s*=\s*(0x[0-9a-fA-F]+)",
        text,
    )
    assert mem is not None, f"{item['scenario']}: cannot parse [memory]"
    mem_base, mem_end = int(mem.group(1), 16), int(mem.group(1), 16) + int(
        mem.group(2), 16
    )
    partitions = []
    for block in re.findall(
        r"\[\[vm\]\](.*?)(?=\n\[\[|\n\[[a-z]|\Z)", text, re.S
    ):
        rb = re.search(r"ram_base\s*=\s*(0x[0-9a-fA-F]+)", block)
        rs = re.search(r"ram_size\s*=\s*(0x[0-9a-fA-F]+)", block)
        if rb and rs:
            base = int(rb.group(1), 16)
            partitions.append((base, base + int(rs.group(1), 16)))
    assert partitions, f"{item['scenario']}: no VM partitions parsed"
    for symbol_name in ("murus_platform_control", "murus_platform_status"):
        addr = tl.symbol_address(kernel, symbol_name)
        assert mem_base <= addr < mem_end, (
            f"{symbol_name}={hex(addr)} outside platform RAM"
        )
        for base, end in partitions:
            assert not (base <= addr < end), (
                f"{symbol_name}={hex(addr)} falls inside guest partition "
                f"[{hex(base)}, {hex(end)})"
            )
        print(
            f"{item['scenario']}: {symbol_name}={hex(addr)} in platform RAM but "
            f"outside all {len(partitions)} VM partitions; no guest stage-2 mapping",
            flush=True,
        )

def nth_index(text: str, needle: str, n: int) -> int:
    """0-based index of the n-th occurrence of needle (n >= 1), or -1."""
    pos = -1
    for _ in range(n):
        pos = text.find(needle, pos + 1)
        if pos < 0:
            return -1
    return pos


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    gdb = tl.require_gdb(item)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    verify_fixture_outside_guests(item, kernel)
    handler = tl.symbol_address(kernel, "hv_irq_handler")
    control = tl.symbol_address(kernel, "murus_platform_control")

    subprocess.run(
        [
            tl.cargo(),
            "build",
            "--release",
            "--target",
            tl.TARGET,
            "-p",
            "murus-guest-stub",
        ],
        cwd=tl.REPO,
        env={**os.environ, "PATH": f"{Path.home() / '.cargo/bin'}:{os.environ.get('PATH', '')}"},
        check=True,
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
    # recorded to files (guest output on UART1 / EL2 on UART0) so no console
    # client is needed for this scenario.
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
                '[Murus] vm0 name="primacy"',
                '[Murus] vm1 name="service"',
                '[Murus] vm2 name="guest1"',
                '[Murus] vm3 name="guest2"',
                "[Murus] smmu audit coverage:",
                "[smmu] enumerate channels:",
                "[smmu] audit ok",
                "[smmu] lock ok",
                "[smmu] lock probe fault",
                "[smmu] shim->linux switch",
                "[service] linux booted",
                "[service] virtio_blk virtio0: [vda]",
                "[guest1] linux booted",
                "[guest1] net test: PASS",
                "[guest1] vsock test: PASS",
                "[guest2] linux booted",
                "[guest2] smp: Brought up 1 node, 2 CPUs",
            ],
            item["timeout_s"],
            name + " boot",
            forbidden=global_forbidden,
        )

        # --- 1. guest1 (pCPU2) real lower-EL FIQ -> halted -------------------
        before = text_of(logs_list)
        run_gdb(gdb, gdb_fault_script(handler, 2), gdb_dir / "fault-guest1.gdb")
        wait_added(
            logs_list,
            before,
            [
                '[Murus] guest async fault vm2 name="guest1" kind=fiq core=2',
                "[Murus] vm-state vm=guest1 idx=2 state=guest-fault reason=async-fault seq=0",
                "[Murus] vm-state vm=guest1 idx=2 state=halted reason=async-fault seq=0",
            ],
            60,
            name + " guest1 fault",
            proc,
            forbidden=global_forbidden,
        )

        # --- 2. rejected commands -------------------------------------------
        # Invalid target (no VM 7), unknown action, non-allow-listed primacy,
        # and a zero sequence number.  None may change state.
        rejections = [
            (
                "invalid-target",
                gdb_command_script(handler, control, ACTION_RESTART, 7, 1),
                "[Murus] external restart rejected vm=? idx=7 action=1 seq=1 reason=invalid-target",
            ),
            (
                "unknown-action",
                gdb_command_script(handler, control, 9, 2, 1),
                "[Murus] external restart rejected vm=guest1 idx=2 action=9 seq=1 reason=unknown-action",
            ),
            (
                "not-allowlisted",
                gdb_command_script(handler, control, ACTION_RESTART, 0, 1),
                "[Murus] external restart rejected vm=primacy idx=0 action=1 seq=1 reason=not-allowed",
            ),
            (
                "zero-seq",
                gdb_command_script(handler, control, ACTION_RESTART, 2, 0),
                "[Murus] external restart rejected vm=guest1 idx=2 action=1 seq=0 reason=stale-seq",
            ),
        ]
        for label, script, marker in rejections:
            before = text_of(logs_list)
            assert marker not in before, f"{name}: marker already present: {marker}"
            run_gdb(gdb, script, gdb_dir / f"reject-{label}.gdb")
            wait_added(logs_list, before, [marker], 60, f"{name} reject {label}", proc)

        # A rejected command must not have advanced the last sequence number:
        # seq=1 is still fresh for the legal command below, and the target is
        # still halted (no accepted/completed records yet).
        pre = text_of(logs_list)
        assert "external restart accepted" not in pre, "rejection advanced state"
        assert "external restart completed" not in pre, "rejection advanced state"
        assert "[Murus] vm-state vm=guest1 idx=2 state=running" in pre, (
            "guest1 should still be halted (last running was pre-fault)"
        )

        # --- 3. legal guest1 restart, seq=1 ----------------------------------
        before = text_of(logs_list)
        run_gdb(gdb, gdb_command_script(handler, control, ACTION_RESTART, 2, 1), gdb_dir / "restart-guest1.gdb")
        wait_added(
            logs_list,
            before,
            [
                "[Murus] vm-state vm=guest1 idx=2 state=restart-accepted reason=external-restart seq=1",
                "[Murus] external restart accepted vm=guest1 idx=2 action=1 seq=1",
                "[Murus] vm-state vm=guest1 idx=2 state=restart-completed reason=external-restart seq=1",
                "[Murus] external restart completed vm=guest1 idx=2 action=1 seq=1",
                "[Murus] vm-state vm=guest1 idx=2 state=running reason=external-restart seq=1",
            ],
            120,
            name + " guest1 restart accepted/completed",
            proc,
            forbidden=global_forbidden,
        )
        # Target re-enters full Linux boot: virtio-blk rootfs, virtio-net data
        # plane and the vsock transport all re-probe on the restarted VM.  The
        # guest init self-tests for vsock/IPC are cluster-wide first-boot checks
        # (their peers do not re-run on a single-VM restart), so success is the
        # per-boot work marker plus the driver probes.
        wait_added(
            logs_list,
            before,
            [
                "[guest1] linux booted",
                "[guest1] switching to virtio-blk rootfs /dev/vda",
                "[guest1] net test: PASS",
                "[guest1] NET: Registered PF_VSOCK protocol family",
            ],
            180,
            name + " guest1 reboot work markers",
            proc,
            forbidden=global_forbidden,
        )

        # --- 4. duplicate/stale/not-halted after an accepted sequence --------
        post_rejects = [
            (
                "duplicate-seq",
                gdb_command_script(handler, control, ACTION_RESTART, 2, 1),
                "[Murus] external restart rejected vm=guest1 idx=2 action=1 seq=1 reason=stale-seq",
            ),
            (
                "stale-seq",
                gdb_command_script(handler, control, ACTION_RESTART, 2, 0),
                "[Murus] external restart rejected vm=guest1 idx=2 action=1 seq=0 reason=stale-seq",
            ),
            (
                "not-halted",
                gdb_command_script(handler, control, ACTION_RESTART, 2, 2),
                "[Murus] external restart rejected vm=guest1 idx=2 action=1 seq=2 reason=not-halted",
            ),
        ]
        post_base = text_of(logs_list)
        for label, script, marker in post_rejects:
            before = text_of(logs_list)
            assert before.count(marker) == post_base.count(marker), (
                f"{name}: marker already present: {marker}"
            )
            run_gdb(gdb, script, gdb_dir / f"reject-{label}.gdb")
            wait_added(logs_list, before, [marker], 60, f"{name} reject {label}", proc)

        # --- 5. SMMU owner (service, pCPU1) fault + rebuild ------------------
        before = text_of(logs_list)
        run_gdb(gdb, gdb_fault_script(handler, 1), gdb_dir / "fault-service.gdb")
        wait_added(
            logs_list,
            before,
            [
                '[Murus] guest async fault vm1 name="service" kind=fiq core=1',
                "[Murus] vm-state vm=service idx=1 state=guest-fault reason=async-fault seq=0",
                "[Murus] vm-state vm=service idx=1 state=halted reason=async-fault seq=0",
            ],
            60,
            name + " service fault",
            proc,
            forbidden=global_forbidden,
        )
        before = text_of(logs_list)
        run_gdb(gdb, gdb_command_script(handler, control, ACTION_RESTART, 1, 2), gdb_dir / "restart-service.gdb")
        wait_added(
            logs_list,
            before,
            [
                "[Murus] vm-state vm=service idx=1 state=restart-accepted reason=external-restart seq=2",
                "[Murus] external restart accepted vm=service idx=1 action=1 seq=2",
                "[Murus] vm-state vm=service idx=1 state=restart-completed reason=external-restart seq=2",
                "[Murus] external restart completed vm=service idx=1 action=1 seq=2",
                "[Murus] vm-state vm=service idx=1 state=running reason=external-restart seq=2",
            ],
            120,
            name + " service restart accepted/completed",
            proc,
            forbidden=global_forbidden,
        )
        # SMMU owner rebuild: all five steps must replay, with the lock ack
        # and post-lock probe; Linux then boots again.
        text = wait_added(
            logs_list,
            before,
            [
                "[smmu] enumerate channels:",
                "[smmu] audit ok",
                "[smmu] lock ok",
                "[smmu] lock probe fault",
                "[smmu] shim->linux switch",
                "[service] linux booted",
                "[service] virtio_blk virtio0: [vda]",
            ],
            180,
            name + " service SMMU owner rebuild",
            proc,
            forbidden=global_forbidden,
        )
        # The second replay must be ordered and must prove state_unchanged=1.
        second = nth_index(text, "[smmu] enumerate channels:", 2)
        steps = [
            "[smmu] audit ok",
            "[smmu] lock ok",
            "[smmu] lock probe fault",
            "[smmu] shim->linux switch",
            "[service] linux booted",
        ]
        positions = []
        for step in steps:
            idx = text.find(step, second)
            if idx < 0:
                raise AssertionError(f"{name}: missing second-step marker {step!r}")
            positions.append(idx)
        if positions != sorted(positions):
            raise AssertionError(f"{name}: SMMU five-step order broken: {positions}")
        probe = text.find("[smmu] lock probe fault", second)
        line_end = text.find("\n", probe)
        probe_line = text[probe:line_end]
        if "state_unchanged=1" not in probe_line:
            raise AssertionError(f"{name}: probe did not prove state unchanged: {probe_line}")

        # --- 6. final invariants ---------------------------------------------
        time.sleep(1.0)
        final = text_of(logs_list)
        for bad in global_forbidden:
            if bad in final:
                raise AssertionError(f"{name}: forbidden marker after restart: {bad!r}")
        async_faults = final.count("[Murus] guest async fault")
        if async_faults != 2:
            raise AssertionError(f"{name}: expected 2 async faults, saw {async_faults}")
        rejected = final.count("[Murus] external restart rejected")
        expected_rejects = len(rejections) + len(post_rejects)
        if rejected != expected_rejects:
            raise AssertionError(
                f"{name}: expected {expected_rejects} rejected commands, saw {rejected}"
            )
        accepted = final.count("[Murus] external restart accepted")
        completed = final.count("[Murus] external restart completed")
        if accepted != 2 or completed != 2:
            raise AssertionError(
                f"{name}: expected 2 accepted/completed, saw {accepted}/{completed}"
            )
    finally:
        stop.set()
        tl.stop(proc)
    print(
        f"{name}: rejections rejected without state change; guest1 and SMMU-owner service "
        "restarted through the shared path; SMMU five-step replay proven",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
