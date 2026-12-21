#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Exercise the interactive Linux VM console (m3-console.toml).

The hypervisor mux listens on UART1 (a TCP chardev here). Focus ADAS with
Ctrl-A 2, run a shell command, focus service with Ctrl-A 3, and run a shell
command there. UART0 stays the hypervisor/log terminal.
"""
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
ARTIFACTS = REPO.parent / "tarball" / "m3"
TARGET = "aarch64-unknown-none"
CONFIG = REPO / "crates/platform-qemu-virt/config/m3-console.toml"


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
    raise SystemExit("test-console: qemu-system-aarch64 not found (set QEMU)")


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
        cwd=REPO, env=env, check=True,
    )
    return REPO / "target" / TARGET / "release" / "murus"


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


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
    raise SystemExit(
        f"test-console: timeout waiting for {label} {text!r}; tail={buf[-1200:]!r}"
    )


def main() -> int:
    image = ARTIFACTS / "Image"
    if not image.is_file():
        raise SystemExit(f"test-console: missing guest Image {image}; run guests/scripts/build-all.sh")
    kernel = build()
    qemu = qemu_path()
    port = free_port()
    with tempfile.TemporaryDirectory(prefix="murus-console-") as td:
        td = Path(td)
        stdio = td / "stdio.log"
        proc = subprocess.Popen(
            [
                qemu, "-M", "virt,virtualization=on,gic-version=3",
                "-cpu", "cortex-a72", "-smp", "4", "-m", "2048",
                "-kernel", str(kernel), "-display", "none",
                "-monitor", "none",
                "-serial", f"file:{stdio}",
                "-serial", f"tcp:127.0.0.1:{port},server=on,wait=off",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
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
                raise SystemExit("test-console: QEMU UART1 socket did not open")

            # Focus may be sent before the hypervisor poll loop is live; repeat
            # Ctrl-A 2 until the focus acknowledgement arrives.
            buf = b""
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline and b"focus=adas" not in buf:
                sock.sendall(b"\x012")
                time.sleep(0.5)
                sock.settimeout(0.2)
                try:
                    buf += sock.recv(4096)
                except socket.timeout:
                    pass
            if b"focus=adas" not in buf:
                raise SystemExit(f"test-console: ADAS focus failed; tail={buf[-1000:]!r}")

            recv_until(sock, b"# ", 30, "ADAS shell prompt")
            sock.sendall(b"echo ADAS_CONSOLE_OK\r")
            recv_until(sock, b"ADAS_CONSOLE_OK", 10, "ADAS console command")

            # A debug shell must not leave the VM without a console.
            sock.sendall(b"exit\r")
            recv_until(sock, b"shell exited; respawning", 10, "ADAS shell respawn notice")
            recv_until(sock, b"# ", 30, "ADAS respawned shell prompt")
            sock.sendall(b"echo ADAS_RESPAWN_OK\r")
            recv_until(sock, b"ADAS_RESPAWN_OK", 10, "ADAS respawned console command")

            sock.sendall(b"\x013")
            recv_until(sock, b"focus=service", 10, "service focus")
            # The service shell may already have printed its prompt before the
            # focus switch; press Enter to redraw it on the focused stream.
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
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=10)

        log = stdio.read_text(errors="replace") if stdio.exists() else ""
        if "[adas]" not in log or "[service]" not in log:
            print("test-console: log-only UART0 output is missing expected VM tags", file=sys.stderr)
            print(log[-2000:], file=sys.stderr)
            return 1
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
