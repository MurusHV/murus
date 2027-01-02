#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Four-VM single-UART shared-channel console scenario.

The one virtual PL011 carries both tagged EL2/guest logs and focused raw
console output; the connection is the documented `nc 127.0.0.1 4444` TCP
chardev.  QEMU's monitor is disabled for this scenario, so no second UART or
monitor mux exists to hide a missing channel.

Every assertion runs for the effective prefix from `testlib.console_escape`,
covering both the default Ctrl-A and non-default prefixes.
"""
from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import console_check as cc
import testlib as tl


def assert_freeing_once(log_text, label: str) -> None:
    # keep_bootcon removal: each Linux VM's boot printk now reaches its
    # console exactly once (one tagged line per VM, not duplicated by a
    # second bootconsole).
    count = log_text().count("Freeing unused kernel memory")
    if count != 3:
        raise AssertionError(
            f"{label}: expected 3 'Freeing unused kernel memory' lines "
            f"(one per Linux VM), saw {count}"
        )
    for vm in ("service", "guest1", "guest2"):
        n = tl.count_marker(log_text(), f"[{vm}] Freeing unused kernel memory")
        if n != 1:
            raise AssertionError(
                f"{label}: expected exactly one '{vm}' boot printk, saw {n}"
            )


def run_pause_resume(link, log_text, escape: int, label: str) -> None:
    # guest1 runs a foreground loop so the non-focused tagged log keeps moving
    # on the shared single UART.  guest1 is single-vCPU and not part of the
    # guest2 TDM schedule, so pause/resume and the single-UART mux are tested
    # independently of the two-vCPU TDM timer path.
    cc.focus_linux(link, escape, 3, "guest1")
    link.clear()
    link.send(
        "i=0; while [ $i -lt 60 ]; do printf 'LOOP_%s\\n' TICK; "
        "sleep 1; i=$((i+1)); done\r"
    )
    cc.focus_linux(link, escape, 4, "guest2")
    cc.wait_log(
        link,
        log_text,
        ["LOOP_TICK"],
        15,
        label + " loop before pause",
    )

    link.clear()
    link.send(bytes([escape]) + b"p")
    link.expect("guest UART logs paused", 10, "pause acknowledgement")
    link.pump_for(1.0)
    before = log_text().count("LOOP_TICK")
    link.pump_for(2.2)
    after = log_text().count("LOOP_TICK")
    if after != before:
        raise AssertionError(
            f"{label}: paused guest UART log advanced ({before} -> {after})"
        )

    # The focused VM still works on the shared channel while tagged logs pause.
    command, marker = cc.marker_command("PAUSED", "FOCUSED")
    cc.run_command(link, command, marker, 10, "focused output while paused")
    link.pump_for(0.2)
    if log_text().count("LOOP_TICK") != before:
        raise AssertionError(f"{label}: paused log advanced during focused output")

    link.clear()
    link.send(bytes([escape]) + b"p")
    link.expect("guest UART logs resumed", 10, "resume acknowledgement")
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        link.pump(0.1)
        if log_text().count("LOOP_TICK") > before:
            break
    else:
        probe = "guest2 probe not run"
        try:
            cc.focus_linux(link, escape, 4, "guest2")
            cc.run_command(link, "printf 'PROBE_%s\\n' LIVE", "PROBE_LIVE", 8, "guest2 probe")
            probe = "guest2 shell responsive"
        except AssertionError as exc:
            probe = f"guest2 probe failed: {exc}"
        raise AssertionError(
            f"{label}: resumed guest UART log did not advance "
            f"(before={before}, now={log_text().count('LOOP_TICK')}); "
            f"{probe}; tail={link.history[-3000:]!r}"
        )

    # Stop the tagged producer before the final pause/poweroff checks.
    cc.focus(link, escape, 3, "guest1")
    link.clear()
    link.send(b"\x03")
    link.expect(cc.PROMPT, 15, label + " guest1 prompt after loop")

    # EL2 kernel logs stay visible on the shared UART while guest logs pause.
    cc.focus_linux(link, escape, 4, "guest2")
    link.clear()
    link.send(bytes([escape]) + b"p")
    link.expect("guest UART logs paused", 10, "second pause acknowledgement")
    link.clear()
    link.send("poweroff -f\r")
    cc.wait_log(
        link,
        log_text,
        ["[Murus] vm3 SYSTEM_OFF"],
        15,
        label + " EL2 log during pause",
    )
    link.clear()
    link.send(bytes([escape]) + b"p")
    link.expect("guest UART logs resumed", 10, "second resume acknowledgement")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    escape, escape_name, escape_source = tl.console_escape(item)
    print(
        f"TEST: {name}: {item['description']} "
        f"(prefix={escape_name} 0x{escape:02x}, source={escape_source})",
        flush=True,
    )
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio = logs / "stdio.log"
    hv_log = logs / "hv-uart.log"
    vm_log = logs / "vm-uart.log"
    for path in (stdio, hv_log, vm_log):
        path.write_text("")
    port = tl.console_port()
    link = None
    proc = tl.start_qemu(
        kernel,
        item,
        stdio,
        None,
        serial_args=tl.qemu_special_args(item, hv_log, vm_log, port),
        stdin_pipe=True,
    )
    try:
        link = cc.connect(port, 30)

        def log_text() -> str:
            return link.history.decode(errors="replace")

        cc.wait_log(
            link,
            log_text,
            [
                "vms=4",
                *tl.role_wait_markers(item["config"]),
                f"escape prefix={escape_name} (0x{escape:02x}) single-uart",
                "[primacy] guest",
                "[service] linux booted",
                "[guest1] linux booted",
                "[guest2] linux booted",
            ],
            90,
            name + " boot",
            forbidden=(
                "unexpected EL2 exception",
                "Kernel panic",
                "can't access tty",
            ),
        )

        cc.assert_drop_status_and_help(link, escape)
        cc.assert_invalid_commands(link, escape)

        cc.focus_linux(link, escape, 3, "guest1")
        command, marker = cc.marker_command("GUEST1", "CONSOLE")
        cc.run_command(link, command, marker, 15, "guest1 console command")
        # A focused VM's output is raw on the shared channel (by design), so
        # spoofing is only impossible for tagged lines: check a non-focused VM.
        link.clear()
        link.send("(sleep 1; printf '\\n[EL2] FORGED_%s\\n' TAG) &\r")
        link.expect(cc.PROMPT, 10, "prompt after delayed tag-forging command")
        cc.focus(link, escape, 0, "log-only")
        cc.wait_log(
            link,
            log_text,
            ["[guest1] [EL2] FORGED_TAG"],
            10,
            name + " host-side tag",
        )
        if "\n[EL2] FORGED_TAG" in log_text():
            raise AssertionError(f"{name}: guest forged a top-level EL2 tag")
        cc.focus_linux(link, escape, 3, "guest1")
        cc.assert_tty_job_control(link)
        cc.assert_literal_escape(link, escape)
        cc.assert_respawn(link)
        command, marker = cc.marker_command("GUEST1", "RESPAWN")
        cc.run_command(link, command, marker, 15, "guest1 respawned command")

        cc.focus_linux(link, escape, 2, "service")
        command, marker = cc.marker_command("SERVICE", "CONSOLE")
        cc.run_command(link, command, marker, 15, "service console command")
        cc.assert_respawn(link)
        command, marker = cc.marker_command("SERVICE", "RESPAWN")
        cc.run_command(link, command, marker, 15, "service respawned command")

        cc.focus_linux(link, escape, 4, "guest2")
        command, marker = cc.marker_command("GUEST2", "CONSOLE")
        cc.run_command(link, command, marker, 15, "guest2 console command")
        run_pause_resume(link, log_text, escape, name)

        cc.focus(link, escape, 0, "log-only")
        log_before = len(log_text())
        command, marker = cc.marker_command("LOGONLY", "LEAK")
        link.clear()
        link.send(command + "\r")
        link.pump_for(0.8)
        if marker in link.history.decode(errors="replace")[log_before:]:
            raise AssertionError(f"{name}: log-only input was echoed/delivered: {marker}")

        if proc.poll() is not None:
            raise AssertionError(f"{name}: QEMU exited during console traffic")
        link.clear()
        link.send(bytes([escape]) + b"?")
        link.expect(f"[murus-console] {cc.prefix_text(escape)}:", 10, "final help")
        assert_freeing_once(log_text, name)
        if "tx-dropped=" not in log_text():
            raise AssertionError(f"{name}: status did not report tx-dropped")
    finally:
        if link is not None:
            try:
                link.sock.close()
            except OSError:
                pass
        tl.stop(proc)

    print(
        f"{name}: escape={escape_name} single-UART semantics PASS "
        "(shared tagged log/raw channel, focus/log-only/pause/tty/respawn/drop counters)",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
