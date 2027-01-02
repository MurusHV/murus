#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Shared socket-based assertions for the dual-UART and single-UART console tests.

The guest console is exercised over its documented `nc 127.0.0.1 4444` TCP
chardev (same wiring as `make run`), never through a log-only substitute.  The
escape prefix and its user-facing name are always passed in from
`testlib.console_escape`, so no test hard-codes Ctrl-A.
"""
from __future__ import annotations

import re
import socket
import time
import typing

import testlib as tl

PROMPT = b"# "


class Link:
    """A TCP console connection that retains everything it has seen."""

    def __init__(self, sock: socket.socket) -> None:
        self.sock = sock
        self.buf = b""
        self.history = b""
        self.closed = False

    def pump(self, timeout: float = 0.05) -> None:
        self.sock.settimeout(timeout)
        try:
            while True:
                chunk = self.sock.recv(4096)
                if not chunk:
                    self.closed = True
                    break
                self.buf += chunk
                self.history += chunk
        except (socket.timeout, BlockingIOError):
            pass
        except OSError:
            self.closed = True

    def probe(self, timeout: float = 0.2) -> None:
        """Reads pending bytes once and records whether the peer already closed."""
        self.sock.settimeout(timeout)
        try:
            chunk = self.sock.recv(4096)
        except (socket.timeout, BlockingIOError):
            return
        except OSError:
            self.closed = True
            return
        if not chunk:
            self.closed = True
            return
        self.buf += chunk
        self.history += chunk

    def pump_for(self, seconds: float) -> None:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.pump(min(0.1, max(0.01, end - time.monotonic())))
            time.sleep(0.02)

    def clear(self) -> None:
        self.pump(0.01)
        self.buf = b""

    def send(self, data: typing.Union[str, bytes]) -> None:
        if isinstance(data, str):
            data = data.encode()
        self.sock.sendall(data)

    def expect(
        self, text: typing.Union[str, bytes], timeout: float, label: str
    ) -> bytes:
        if isinstance(text, str):
            text = text.encode()
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            self.pump(0.1)
            index = self.buf.find(text)
            if index >= 0:
                stop = index + len(text)
                segment = self.buf[:stop]
                self.buf = self.buf[stop:]
                return segment
            if self.closed:
                raise AssertionError(
                    f"console: peer closed while waiting for {label} {text!r}; "
                    f"tail={self.history[-1500:]!r}"
                )
        raise AssertionError(
            f"console: timeout waiting for {label} {text!r}; "
            f"tail={self.history[-1500:]!r}"
        )

    def expect_regex(
        self, pattern: bytes, timeout: float, label: str
    ) -> re.Match:
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            self.pump(0.1)
            match = re.search(pattern, self.buf)
            if match is not None:
                self.buf = self.buf[match.end():]
                return match
            if self.closed:
                raise AssertionError(
                    f"console: peer closed while waiting for regex {label} {pattern!r}; "
                    f"tail={self.history[-1500:]!r}"
                )
        raise AssertionError(
            f"console: timeout waiting for regex {label} {pattern!r}; "
            f"tail={self.history[-1500:]!r}"
        )


def connect(port: int, timeout: float = 20.0) -> Link:
    end = time.monotonic() + timeout
    last_error: typing.Optional[object] = None
    accepted_closed = 0
    while time.monotonic() < end:
        try:
            sock = socket.create_connection(("127.0.0.1", port), timeout=0.5)
        except OSError as exc:
            last_error = exc
            time.sleep(0.2)
            continue
        link = Link(sock)
        # The QEMU TCP chardev can accept a connection and close it right away
        # during startup. Probe once so a dead link is never handed to a test;
        # one reconnect rides out that transient race, while a peer that keeps
        # closing fails fast with an explicit `peer closed` error.
        link.probe(0.3)
        if link.closed:
            accepted_closed += 1
            try:
                sock.close()
            except OSError:
                pass
            last_error = f"peer closed the console connection after accept (attempt {accepted_closed})"
            if accepted_closed >= 2:
                raise AssertionError(
                    f"console: peer closed 127.0.0.1:{port}: {last_error}"
                )
            time.sleep(0.2)
            continue
        sock.settimeout(0.2)
        return link
    raise AssertionError(
        f"console: could not connect to 127.0.0.1:{port}: {last_error}"
    )


def wait_log(
    link: Link,
    log_text: typing.Callable[[], str],
    markers: typing.Sequence[str],
    timeout: float,
    label: str,
    forbidden: typing.Sequence[str] = (),
) -> str:
    end = time.monotonic() + timeout
    text = ""
    while time.monotonic() < end:
        link.pump(0.1)
        text = log_text()
        if all(marker in text for marker in markers):
            return text
        for bad in forbidden:
            if bad in text:
                raise AssertionError(f"{label}: unexpected marker {bad!r}")
        if link.closed:
            missing = [marker for marker in markers if marker not in text]
            raise AssertionError(
                f"{label}: peer closed; missing={missing}; "
                f"tail={text[-1500:]!r}"
            )
        time.sleep(0.05)
    missing = [marker for marker in markers if marker not in text]
    raise AssertionError(
        f"{label}: timeout after {timeout:.0f}s; missing={missing}; "
        f"tail={text[-1500:]!r}"
    )


def prefix_text(escape: int) -> str:
    return f"prefix={tl.console_escape_name(escape)} (0x{escape:02x})"


def escape_bytes(escape: int) -> bytes:
    return bytes([escape])


def focus(link: Link, escape: int, digit: int, name: str, timeout: float = 10.0) -> None:
    link.clear()
    link.send(escape_bytes(escape) + str(digit).encode())
    link.expect(
        f"focus={name} {prefix_text(escape)}",
        timeout,
        f"focus={name}",
    )


def focus_linux(link: Link, escape: int, digit: int, name: str, timeout: float = 30.0) -> None:
    focus(link, escape, digit, name, min(timeout, 10.0))
    # Enter gets a fresh shell prompt from the newly focused VM even if its
    # prompt was printed (tagged) before the focus switch.
    link.send(b"\r")
    link.expect(PROMPT, timeout, f"{name} shell prompt")


def run_command(
    link: Link,
    command: str,
    expected: str,
    timeout: float = 15.0,
    label: typing.Optional[str] = None,
) -> None:
    link.clear()
    link.send(command + "\r")
    link.expect(expected, timeout, label or f"output of {command!r}")
    link.expect(PROMPT, timeout, f"prompt after {command!r}")


def marker_command(prefix: str, tag: str) -> tuple:
    """Returns a command whose printed output is unique versus its own echo."""
    return (
        f"printf '{prefix}_%s\\n' {tag}",
        f"{prefix}_{tag}",
    )


def assert_respawn(link: Link, timeout: float = 30.0) -> None:
    link.clear()
    link.send("exit\r")
    link.expect("shell exited; respawning", timeout, "shell respawn notice")
    link.expect(PROMPT, timeout, "respawned shell prompt")


def assert_tty_job_control(link: Link, timeout: float = 15.0) -> None:
    run_command(link, "/bin/busybox tty", "/dev/ttyAMA0", timeout, "shell tty")
    link.clear()
    link.send("/bin/busybox sleep 30 &\r")
    link.expect(PROMPT, timeout, "prompt after background sleep")
    run_command(link, "jobs", "sleep 30", timeout, "job control listing")
    link.clear()
    link.send("kill %1\r")
    link.expect(PROMPT, timeout, "prompt after killing background job")
    link.clear()
    link.send("/bin/busybox sleep 30\r")
    time.sleep(0.5)
    link.send(b"\x03")
    link.expect(PROMPT, timeout, "prompt after Ctrl-C to foreground sleep")


def assert_literal_escape(link: Link, escape: int, timeout: float = 15.0) -> None:
    link.clear()
    link.send(
        "/bin/busybox stty raw -echo; printf 'RAW_%s\\n' READY; "
        "/bin/busybox od -An -tx1 -N1; /bin/busybox stty sane\r"
    )
    link.expect("RAW_READY", timeout, "guest raw mode ready")
    link.send(escape_bytes(escape) * 2)
    link.expect(f"{escape:02x}", timeout, "literal prefix byte delivered to guest")
    link.expect(PROMPT, timeout, "prompt after literal prefix round-trip")


def assert_drop_status_and_help(link: Link, escape: int, timeout: float = 15.0) -> None:
    name = tl.console_escape_name(escape)
    focus(link, escape, 1, "primacy", min(timeout, 10.0))
    # The primacy stub never reads its virtual UART RX FIFO; 320 bytes exceeds
    # the 256-byte static FIFO and must become visible in the status counters.
    link.clear()
    link.send(b"y" * 320)
    time.sleep(0.2)
    link.clear()
    link.send(escape_bytes(escape) + b"?")
    link.expect(f"[murus-console] {prefix_text(escape)}:", timeout, "help prefix")
    link.expect(f"{name} 0=log-only", timeout, "help uses effective prefix")
    link.expect(f"{name} {name}=literal prefix", timeout, "help literal-prefix text")
    match = link.expect_regex(
        rb"rx-dropped primacy=([1-9][0-9]*)", timeout, "RX drop counter"
    )
    if int(match.group(1)) <= 0:
        raise AssertionError("console: primacy RX drop counter did not increase")
    link.expect("tx-dropped=", timeout, "TX drop counter")


def assert_invalid_commands(link: Link, escape: int, timeout: float = 10.0) -> None:
    name = tl.console_escape_name(escape)
    link.clear()
    link.send(escape_bytes(escape) + b"9")
    link.expect(f"no such VM; press {name} ?", timeout, "no-such-VM message")
    link.clear()
    link.send(escape_bytes(escape) + b"z")
    link.expect(f"unknown command; press {name} ?", timeout, "unknown command message")


def assert_log_only_no_input(link: Link, escape: int, timeout: float = 10.0) -> None:
    focus(link, escape, 0, "log-only", timeout)
    link.clear()
    command, marker = marker_command("LOGONLY", "LEAK")
    link.send(command + "\r")
    link.pump_for(0.8)
    if marker.encode() in link.history:
        # The marker may already have been printed while a VM was focused;
        # callers compare a snapshot taken immediately before this helper.
        raise AssertionError(f"console: log-only leaked input to a guest: {marker}")
