#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Basic four-VM dual-UART console scenario.

UART0 remains the hypervisor/log terminal and UART1 is the interactive console
mux.  Focus service with Ctrl-A 2 and guest1 with Ctrl-A 3, run a shell command
in each, verify the debug-shell respawn path and return to log-only.  Batch 4
extends this entry with the complete escape/interactive tty assertions.
"""
from __future__ import annotations

import argparse
import socket
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


def recv_until(sock: socket.socket, text: bytes, timeout: float, label: str) -> bytes:
    buf = b""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        sock.settimeout(0.25)
        try:
            chunk = sock.recv(4096)
        except socket.timeout:
            continue
        if not chunk:
            break
        buf += chunk
        if text in buf:
            return buf
    raise AssertionError(
        f"console: timeout waiting for {label} {text!r}; tail={buf[-1200:]!r}"
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    name = item["scenario"]
    print(f"TEST: {name}: {item['description']}", flush=True)
    kernel = tl.build_hypervisor(item, item.get("test_features", []))
    logs = tl.REPO / "target" / f"test-{name}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    stdio = logs / "stdio.log"
    stdio.write_text("")
    port = tl.free_port()
    proc = tl.start_qemu(
        kernel,
        item,
        stdio,
        serial_args=[
            "-monitor",
            "none",
            "-serial",
            f"file:{stdio}",
            "-serial",
            f"tcp:127.0.0.1:{port},server=on,wait=off",
        ],
    )
    try:
        sock = None
        end = time.monotonic() + 15
        while time.monotonic() < end:
            try:
                sock = socket.create_connection(("127.0.0.1", port), timeout=0.5)
                break
            except OSError:
                time.sleep(0.2)
        if sock is None:
            raise AssertionError("console: QEMU UART1 socket did not open")
        try:
            buf = b""
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline and b"focus=guest1" not in buf:
                sock.sendall(b"\x013")
                time.sleep(0.5)
                sock.settimeout(0.2)
                try:
                    buf += sock.recv(4096)
                except socket.timeout:
                    pass
            if b"focus=guest1" not in buf:
                raise AssertionError(f"console: guest1 focus failed; tail={buf[-1000:]!r}")

            recv_until(sock, b"# ", 30, "guest1 shell prompt")
            sock.sendall(b"echo GUEST1_CONSOLE_OK\r")
            recv_until(sock, b"GUEST1_CONSOLE_OK", 10, "guest1 console command")
            sock.sendall(b"exit\r")
            recv_until(sock, b"shell exited; respawning", 10, "guest1 shell respawn notice")
            recv_until(sock, b"# ", 30, "guest1 respawned shell prompt")
            sock.sendall(b"echo GUEST1_RESPAWN_OK\r")
            recv_until(sock, b"GUEST1_RESPAWN_OK", 10, "guest1 respawned console command")

            sock.sendall(b"\x012")
            recv_until(sock, b"focus=service", 10, "service focus")
            sock.sendall(b"\r")
            recv_until(sock, b"# ", 30, "service shell prompt")
            sock.sendall(b"echo SERVICE_CONSOLE_OK\r")
            recv_until(sock, b"SERVICE_CONSOLE_OK", 10, "service console command")
            sock.sendall(b"exit\r")
            recv_until(sock, b"shell exited; respawning", 10, "service shell respawn notice")
            recv_until(sock, b"# ", 30, "service respawned shell prompt")
            sock.sendall(b"echo SERVICE_RESPAWN_OK\r")
            recv_until(sock, b"SERVICE_RESPAWN_OK", 10, "service respawned console command")

            sock.sendall(b"\x010")
            recv_until(sock, b"focus=log-only", 10, "log-only focus")
            sock.close()
        finally:
            if sock is not None:
                sock.close()
    finally:
        tl.stop(proc)
    log = stdio.read_text(errors="replace") if stdio.exists() else ""
    if "[guest1]" not in log or "[service]" not in log:
        print(
            "console: log-only UART0 output is missing generic VM tags",
            file=sys.stderr,
        )
        print(log[-2000:], file=sys.stderr)
        return tl.finish(name, 1)
    print(
        f"{name}: focus/escape/shell respawn evidence with generic VM labels",
        flush=True,
    )
    return tl.finish(name, 0)


if __name__ == "__main__":
    raise SystemExit(main())
