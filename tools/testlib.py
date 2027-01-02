#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Shared helpers for semantic QEMU scenarios.

The scenario metadata in ``scenarios.json`` is the single source of truth for
configuration, artifacts, QEMU requirements and success criteria.  Scripts in
this directory use this module for the common build, preflight, wait, timeout
and result-shaping rules so no scenario keeps its own copy.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Iterable, List, Optional, Sequence, Union

REPO = Path(__file__).resolve().parent.parent
WORKSPACE = REPO.parent
TARGET = "aarch64-unknown-none"
METADATA = REPO / "scenarios.json"
ARTIFACTS = WORKSPACE / "tarball" / "artifacts"
CONSOLE_PORT = 4444

# Linux's default CONFIG_PRINTK_TIME prefix, seen after the platform's
# `[vmname] ` tag: `[service] [    0.123456] virtio_blk ...`.  Assertions keep
# the original kernel text but match it with an optional timestamp prefix.
_KERNEL_TIMESTAMP = re.compile(r"(?m)^(\[[^\]\s]+\]) \[\s*\d+\.\d+\] ")


def normalize_kernel_log(text: str) -> str:
    """Remove only the printk timestamp after a VM log tag for matching."""
    return _KERNEL_TIMESTAMP.sub(r"\1 ", text)


def has_marker(text: str, marker: str) -> bool:
    return marker in normalize_kernel_log(text)


def count_marker(text: str, marker: str) -> int:
    return normalize_kernel_log(text).count(marker)


def find_marker(text: str, marker: str) -> int:
    return normalize_kernel_log(text).find(marker)


# Mirrors `murus_hv_core::config::console_escape_name`; tests and Plan output
# must use the effective prefix rather than hard-coding Ctrl-A.
_CONSOLE_ESCAPE_NAMES = {
    0x01: "Ctrl-A",
    0x02: "Ctrl-B",
    0x03: "Ctrl-C",
    0x04: "Ctrl-D",
    0x05: "Ctrl-E",
    0x06: "Ctrl-F",
    0x07: "Ctrl-G",
    0x08: "Ctrl-H",
    0x09: "Ctrl-I",
    0x0A: "Ctrl-J",
    0x0B: "Ctrl-K",
    0x0C: "Ctrl-L",
    0x0D: "Ctrl-M",
    0x0E: "Ctrl-N",
    0x0F: "Ctrl-O",
    0x10: "Ctrl-P",
    0x11: "Ctrl-Q",
    0x12: "Ctrl-R",
    0x13: "Ctrl-S",
    0x14: "Ctrl-T",
    0x15: "Ctrl-U",
    0x16: "Ctrl-V",
    0x17: "Ctrl-W",
    0x18: "Ctrl-X",
    0x19: "Ctrl-Y",
    0x1A: "Ctrl-Z",
    0x1B: "ESC",
    0x1C: "Ctrl-\\",
    0x1D: "Ctrl-]",
    0x1E: "Ctrl-^",
    0x1F: "Ctrl-_",
}

# Mirrors `murus_config_tool::is_allowed_console_escape`.
_ALLOWED_ESCAPES = {
    0x01, 0x02, 0x05, 0x06, 0x07, 0x0B, 0x0C, 0x0E, 0x0F, 0x10, 0x12,
    0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1C, 0x1D, 0x1E, 0x1F,
}
ESCAPE_ALLOWED_TEXT = (
    "allowed: non-printable control bytes 0x01..=0x1f except 0x00 (NUL), "
    "0x03 (Ctrl-C), 0x04 (Ctrl-D), 0x08 (backspace), 0x09 (TAB), 0x0a (LF), "
    "0x0d (CR), 0x11 (Ctrl-Q), 0x13 (Ctrl-S), 0x1a (Ctrl-Z), 0x1b (ESC); "
    "examples: 0x01 (Ctrl-A), 0x02 (Ctrl-B), 0x1d (Ctrl-])"
)


class TestTimeout(RuntimeError):
    pass


class PrecheckError(RuntimeError):
    pass


def metadata() -> dict:
    return json.loads(METADATA.read_text())


def scenarios() -> List[dict]:
    return metadata()["scenarios"]


def scenario(name: Optional[str]) -> dict:
    data = metadata()
    name = name or os.environ.get("MURUS_SCENARIO") or data["default"]
    for item in data["scenarios"]:
        if item["scenario"] == name:
            return item
    raise SystemExit(f"unknown scenario {name!r}; run `make help`")


def paths() -> List[Path]:
    base = REPO / metadata()["artifact_dir"]
    return [base / p for p in metadata()["artifact_files"]]


def artifact_missing() -> List[Path]:
    return [p for p in paths() if not p.is_file()]


def require_artifacts(item: dict) -> None:
    if not item["needs_artifacts"]:
        return
    missing = artifact_missing()
    if missing:
        data = metadata()
        lines = "\n".join(f"  {p}" for p in missing)
        raise PrecheckError(
            f"scenario {item['scenario']}: missing guest artifacts:\n{lines}\n"
            f"build them with: {data['artifact_build_command']}\n"
            f"guide: {data['artifact_guide']}\n"
            "artifacts are never rebuilt automatically and freshness is not checked"
        )


def cargo() -> str:
    env = os.environ.get("CARGO")
    if env:
        return env
    local = Path.home() / ".cargo/bin/cargo"
    if local.is_file():
        return str(local)
    return shutil.which("cargo") or "cargo"


def qemu() -> str:
    env = os.environ.get("QEMU")
    if env:
        return env
    local = Path.home() / ".local/qemu/bin/qemu-system-aarch64"
    if local.is_file():
        return str(local)
    found = shutil.which("qemu-system-aarch64")
    if found:
        return found
    raise PrecheckError("qemu-system-aarch64 not found (set QEMU or install QEMU)")


def qemu_version() -> str:
    """Return the QEMU version string, e.g. ``11.1.3``."""
    try:
        out = subprocess.run(
            [qemu(), "--version"], capture_output=True, text=True, timeout=10, check=True
        ).stdout
    except (OSError, subprocess.SubprocessError) as exc:
        raise PrecheckError(f"cannot run {qemu()} --version: {exc}") from exc
    match = re.search(r"version\s+([0-9][0-9.]*)", out)
    if not match:
        raise PrecheckError(f"cannot parse QEMU version from: {out.strip()!r}")
    return match.group(1).rstrip(".")


def gdb_candidates() -> List[Path]:
    candidates = [
        Path.home() / ".local/gdb-aarch64/bin/aarch64-elf-gdb",
        Path.home() / ".local/bin/aarch64-elf-gdb",
    ]
    for name in (
        "gdb-multiarch",
        "aarch64-elf-gdb",
        "aarch64-none-elf-gdb",
        "aarch64-linux-gnu-gdb",
    ):
        found = shutil.which(name)
        if found:
            candidates.append(Path(found))
    return candidates


def gdb() -> Optional[str]:
    env = os.environ.get("GDB")
    if env:
        if Path(env).is_file() and os.access(env, os.X_OK):
            return env
        raise PrecheckError(f"GDB={env} is not executable")
    for candidate in gdb_candidates():
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


def require_gdb(item: dict) -> Optional[str]:
    if not item["needs_gdb"]:
        return None
    found = gdb()
    if not found:
        raise PrecheckError(
            f"scenario {item['scenario']}: no aarch64-capable gdb found "
            "(set GDB=/path/to/gdb, put one on PATH, or install "
            "~/.local/gdb-aarch64/bin/aarch64-elf-gdb)"
        )
    return found


def ram_mib() -> str:
    script = subprocess.run(
        ["bash", str(REPO / "tools/ram_mib.sh")],
        capture_output=True,
        text=True,
        cwd=REPO,
    )
    if script.returncode != 0 or not script.stdout.strip():
        raise PrecheckError("failed to derive RAM size from platform memory.rs")
    return script.stdout.strip()


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def console_port() -> int:
    """Port for the guest console TCP chardev (CONSOLE_PORT overrides)."""
    env = os.environ.get("CONSOLE_PORT")
    if env:
        try:
            port = int(env, 0)
        except ValueError as exc:
            raise PrecheckError(f"CONSOLE_PORT={env!r} is not a port number") from exc
        if not 1 <= port <= 65535:
            raise PrecheckError(f"CONSOLE_PORT={port} is outside 1..=65535")
        return port
    return int(metadata().get("console_port", CONSOLE_PORT))


def console_escape_name(byte: int) -> str:
    return _CONSOLE_ESCAPE_NAMES.get(byte, f"0x{byte:02x}")


def validate_console_escape(byte: int) -> int:
    if byte not in _ALLOWED_ESCAPES:
        raise PrecheckError(
            f"console_escape 0x{byte:02x} ({console_escape_name(byte)}) is not "
            f"usable; {ESCAPE_ALLOWED_TEXT}"
        )
    return byte


def parse_console_escape_spec(spec: str) -> int:
    """Parses hex/decimal/Ctrl-X/^X notation just like the Rust config tool."""
    text = spec.strip()
    if not text:
        raise PrecheckError(f"console_escape override is empty; {ESCAPE_ALLOWED_TEXT}")
    lower = text.lower()
    raw: Optional[int] = None
    if lower.startswith("0x"):
        try:
            raw = int(lower[2:], 16)
        except ValueError:
            raw = None
    elif lower.startswith(("ctrl-", "ctrl+")):
        key = text[5:]
        if len(key) == 1:
            ch = key.upper()
            if "A" <= ch <= "Z":
                raw = ord(ch) - ord("A") + 1
            elif ch in "[\\]^_":
                raw = {"[": 0x1B, "\\": 0x1C, "]": 0x1D, "^": 0x1E, "_": 0x1F}[ch]
    elif text.startswith("^") and len(text) == 2:
        key = text[1]
        if "A" <= key.upper() <= "Z":
            raw = ord(key.upper()) - ord("A") + 1
        elif key in "[\\]^_":
            raw = {"[": 0x1B, "\\": 0x1C, "]": 0x1D, "^": 0x1E, "_": 0x1F}[key]
    else:
        try:
            raw = int(text, 10)
        except ValueError:
            raw = None
    if raw is None:
        raise PrecheckError(
            f"console_escape override {spec!r} is not understood; {ESCAPE_ALLOWED_TEXT}"
        )
    if not 0 <= raw <= 0xFF:
        raise PrecheckError(
            f"console_escape value 0x{raw:x} is out of range; {ESCAPE_ALLOWED_TEXT}"
        )
    return validate_console_escape(raw)


def config_console_escape(config: str) -> int:
    """Reads the numeric [hypervisor] console_escape value from a config file."""
    path = REPO / config
    text = path.read_text()
    try:
        section = text.split("[hypervisor]", 1)[1].split("\n[", 1)[0]
    except IndexError:
        return 0x01
    match = re.search(r"^\s*console_escape\s*=\s*([^\s#]+)", section, re.M)
    if not match:
        return 0x01
    value = match.group(1).replace("_", "")
    try:
        raw = int(value, 0)
    except ValueError:
        raw = parse_console_escape_spec(value)
    if not 0 <= raw <= 0xFF:
        raise PrecheckError(
            f"{config}: console_escape value 0x{raw:x} is out of range; "
            f"{ESCAPE_ALLOWED_TEXT}"
        )
    return validate_console_escape(raw)


def console_escape(item: Optional[dict] = None) -> tuple:
    """Returns (effective byte, human name, source) for a scenario.

    `CONSOLE_ESCAPE` is the build-time override; otherwise the scenario's
    `[hypervisor] console_escape` applies.
    """
    env = os.environ.get("CONSOLE_ESCAPE")
    if env is not None:
        byte = parse_console_escape_spec(env)
        return byte, console_escape_name(byte), "CONSOLE_ESCAPE"
    if item is None:
        item = scenario(None)
    byte = config_console_escape(item["config"])
    return byte, console_escape_name(byte), item["config"]


def qemu_echr(escape: int) -> int:
    """QEMU mux escape byte that never equals the EL2 console prefix."""
    return 0x1D if escape != 0x1D else 0x02


def qemu_special_args(
    item: dict,
    hv_uart_log: Union[str, Path],
    vm_uart_log: Union[str, Path],
    port: Optional[int] = None,
    extra_fields: Optional[dict] = None,
) -> List[str]:
    """Formats the scenario's QEMU console wiring exactly as `make run` does."""
    port = console_port() if port is None else port
    escape, _, _ = console_escape(item)
    fields = {
        "hv_uart_log": str(hv_uart_log),
        "vm_uart_log": str(vm_uart_log),
        "console_port": str(port),
        "qemu_echr": str(qemu_echr(escape)),
    }
    # Defaults for optional product-form device fields used by qemu-4vm-full.
    if "rootfs_artifact" not in fields:
        fields["rootfs_artifact"] = str(ARTIFACTS / "rootfs.guest1.ext2")
    if "net_port" not in fields:
        fields["net_port"] = str(free_port())
    if "serial_sock" not in fields:
        sock = REPO / "target" / f"console-serial-{os.getpid()}.sock"
        if sock.exists():
            sock.unlink()
        fields["serial_sock"] = str(sock)
    if extra_fields:
        fields.update({key: str(value) for key, value in extra_fields.items()})
    return [arg.format(**fields) for arg in item.get("qemu_special_args", [])]


def hypervisor_build_command(item: dict, features: Optional[Iterable[str]] = None) -> List[str]:
    features = list(features if features is not None else item.get("build_features", []))
    cmd = [cargo(), "build", "--release", "--target", TARGET, "-p", "murus-platform-qemu-virt"]
    if features:
        cmd += ["--features", ",".join(features)]
    return cmd


def build_hypervisor(item: dict, features: Optional[Iterable[str]] = None) -> Path:
    env = os.environ.copy()
    env.setdefault("PATH", "")
    cargo_home = Path.home() / ".cargo/bin"
    if cargo_home.is_dir():
        env["PATH"] = f"{cargo_home}:{env['PATH']}"
    env["MURUS_CONFIG"] = str(REPO / item["config"])
    cmd = hypervisor_build_command(item, features)
    subprocess.run(cmd, cwd=REPO, env=env, check=True)
    return REPO / "target" / TARGET / "release" / "murus"


def build_config(config: str, features: Optional[Iterable[str]] = None) -> Path:
    return build_hypervisor({"config": config}, features)


def print_plan(item: dict, action: str, script_args: Sequence[str] = ()) -> None:
    data = metadata()
    print(f"Plan: scenario={item['scenario']} action={action}", flush=True)
    print(f"  target: {item['description']}", flush=True)
    print(f"  layout: {item['layout']}", flush=True)
    for config in item.get("configs", [item["config"]]):
        print(f"  config: {config}", flush=True)
    if item["build_hypervisor"]:
        features = (
            item.get("test_features", []) if action == "test" else item.get("build_features", [])
        )
        cmd = " ".join(
            [f"MURUS_CONFIG={item['config']}"] + hypervisor_build_command(item, features)
        )
        print(f"  build: {cmd}", flush=True)
    if item["needs_artifacts"]:
        print(
            f"  guest artifacts: required (never rebuilt automatically; "
            f"freshness not checked); build: {data['artifact_build_command']}; "
            f"guide: {data['artifact_guide']}",
            flush=True,
        )
    else:
        print("  guest artifacts: not required", flush=True)
    print(f"  qemu: {item['qemu_machine']} (QEMU {item['qemu_version']})", flush=True)
    escape, escape_name, escape_source = console_escape(item)
    print(
        f"  console escape: {escape_name} (0x{escape:02x}); source: {escape_source}",
        flush=True,
    )
    if escape_source == "CONSOLE_ESCAPE":
        print(
            "  note: CONSOLE_ESCAPE overrides [hypervisor] console_escape at build "
            "time; the hypervisor is rebuilt with this prefix",
            flush=True,
        )
    if item.get("console") in ("dual", "single"):
        print(
            f"  guest console connection: stty raw -echo; stty opost onlcr; "
            f"nc 127.0.0.1 {console_port()}; stty sane "
            "(CONSOLE_PORT or --console-port overrides the port)",
            flush=True,
        )
    pending_gdb = "not required"
    if item["needs_gdb"]:
        pending_gdb = gdb() or "MISSING (would fail preflight)"
    print(f"  gdb: {pending_gdb}", flush=True)
    print(
        f"  timeout: {item['timeout_s']}s; estimated duration: "
        f"{item['estimated_duration_s']}s; success: {item['success']}",
        flush=True,
    )
    if action == "test":
        cmd = [sys.executable, item["script"], "--scenario", item["scenario"]]
        cmd += list(script_args or item.get("script_args", []))
        print(f"  script: {' '.join(cmd)}", flush=True)
    else:
        print(f"  qemu args: special={item['qemu_special_args']}", flush=True)


def precheck(item: dict) -> None:
    require_artifacts(item)
    require_staging_images(item, allow_generated_missing=item["build_hypervisor"])
    require_gdb(item)
    qemu()
    version = qemu_version()
    allowed = metadata()["qemu_versions"]
    if version not in set(allowed.values()):
        raise PrecheckError(
            f"unsupported QEMU {version}; supported versions are "
            + ", ".join(f"{label} {value}" for label, value in allowed.items())
        )


def wait_for(
    logs: Union[Path, Sequence[Path]],
    markers: Sequence[str],
    timeout: float,
    label: str,
    interval: float = 0.25,
    forbidden: Sequence[str] = (),
) -> str:
    if isinstance(logs, Path):
        logs = [logs]
    logs = list(logs)
    start = time.monotonic()
    deadline = start + timeout
    last_report = start
    text = ""
    while time.monotonic() < deadline:
        text = "".join(
            p.read_text(errors="replace") if p.exists() else "" for p in logs
        )
        normalized = normalize_kernel_log(text)
        if all(m in normalized for m in markers):
            print(f"{label}: condition met in {time.monotonic() - start:.1f}s", flush=True)
            return text
        normalized = normalize_kernel_log(text)
        for bad in forbidden:
            if bad in normalized:
                print_tail(logs, label)
                raise AssertionError(f"{label}: unexpected marker {bad!r}")
        now = time.monotonic()
        if now - last_report >= 10:
            missing = [m for m in markers if m not in normalized]
            print(
                f"{label}: waiting ({now - start:.0f}s/{timeout:.0f}s), missing: {missing}",
                flush=True,
            )
            last_report = now
        time.sleep(interval)
    text = "".join(p.read_text(errors="replace") if p.exists() else "" for p in logs)
    normalized = normalize_kernel_log(text)
    missing = [m for m in markers if m not in normalized]
    print_tail(logs, label)
    raise TestTimeout(f"{label}: timeout after {timeout:.0f}s; missing: {missing}")


def print_tail(logs: Sequence[Path], label: str, lines: int = 20) -> None:
    text = "".join(p.read_text(errors="replace") if p.exists() else "" for p in logs)
    print(f"{label}: log paths: {', '.join(str(p) for p in logs)}", flush=True)
    print(f"{label}: last {lines} log lines:\n" + "\n".join(text.splitlines()[-lines:]), flush=True)


def wait_exit(proc: subprocess.Popen, timeout: float, label: str) -> int:
    try:
        return proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        stop(proc)
        raise TestTimeout(f"{label}: process did not exit within {timeout:.0f}s")


def stop(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=10)


def start_qemu(
    kernel: Path,
    item: dict,
    stdio: Path,
    uart: Optional[Path] = None,
    *,
    semihosting: bool = False,
    paused: bool = False,
    serial_args: Optional[Sequence[str]] = None,
    extra_args: Optional[Sequence[str]] = None,
    staging_args: Optional[Sequence[str]] = None,
    stdin_pipe: bool = False,
) -> subprocess.Popen:
    args = [
        qemu(),
        "-M",
        item["qemu_machine"],
        "-cpu",
        "cortex-a72",
        "-smp",
        "4",
        "-m",
        ram_mib(),
        "-kernel",
        str(kernel),
        "-display",
        "none",
    ]
    args += list(staging_args) if staging_args is not None else loader_args(item["config"])
    if serial_args is None:
        args += ["-monitor", "none", "-serial", f"file:{stdio}"]
        if uart is not None:
            args += ["-serial", f"file:{uart}"]
    else:
        args += list(serial_args)
    if semihosting:
        args += ["-semihosting-config", "enable=on,target=native"]
    if paused:
        args += ["-s", "-S"]
    if extra_args:
        args += list(extra_args)
    return subprocess.Popen(
        args,
        stdin=subprocess.PIPE if stdin_pipe else None,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def finish(name: str, rc: int) -> int:
    print(f"RESULT: {'PASS' if rc == 0 else 'FAIL'} (scenario={name})", flush=True)
    return rc


def first_vm_ram_base(config: str) -> int:
    text = (REPO / config).read_text()
    section = text.split("[[vm]]", 1)[1]
    match = re.search(r"^\s*ram_base\s*=\s*([^\s#]+)", section, re.M)
    if not match:
        raise PrecheckError(f"cannot find first VM ram_base in {config}")
    return int(match.group(1).replace("_", ""), 0)


def _toml_sections(config: str) -> List[dict]:
    """Returns the [[vm]] and [shim] tables of a TOML config, flattened."""
    sections: List[dict] = []
    current: Optional[dict] = None
    for raw in (REPO / config).read_text().splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line == "[[vm]]":
            current = {"_kind": "vm"}
            sections.append(current)
            continue
        if line == "[shim]":
            current = {"_kind": "shim"}
            sections.append(current)
            continue
        if line.startswith("["):
            current = {"_kind": "other"}
            continue
        if current is None or "=" not in line:
            continue
        key, value = line.split("=", 1)
        current[key.strip()] = value.strip().strip('"')
    return sections


def _staging_int(table: dict, key: str, default: int) -> int:
    value = table.get(key)
    if value is None:
        return default
    return int(str(value).replace("_", "").strip().strip('"'), 0)


def _image_path(name: str, config: str) -> Path:
    generated = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO / "target")))
    generated = generated / "murus-images"
    if name in ("guest-stub", "guest-stub.mimg"):
        return generated / "guest-stub.mimg"
    if name in ("smmu-shim", "smmu-shim.mimg"):
        return generated / "smmu-shim.mimg"
    path = Path(name)
    if path.is_absolute():
        return path
    # Artifact images (role Linux wrappers, the primacy stub wrapper, the
    # compatibility wrapper) live in the shared artifact directory listed in
    # scenarios.json.  Everything else is a config-relative image path.
    if name in set(metadata()["artifact_files"]):
        return REPO / metadata()["artifact_dir"] / name
    return (REPO / config).parent / path


def staging_images(config: str) -> List[dict]:
    """Returns per-image staging descriptors (path, base, max_len, kind)."""
    sections = _toml_sections(config)
    vms = [s for s in sections if s["_kind"] == "vm"]
    shim = next((s for s in sections if s["_kind"] == "shim"), None)
    region = 0x4400_0000
    slot = 0x0200_0000
    limit = 0x0200_0000
    images: List[dict] = []
    for index, vm in enumerate(vms):
        ram_size = _staging_int(vm, "ram_size", 0)
        base = _staging_int(vm, "staging_base", region + index * slot)
        max_len = _staging_int(vm, "staging_max_len", min(limit, ram_size))
        kind = 3 if vm.get("kind") in ("linux",) else 2
        images.append(
            {
                "path": _image_path(vm["image"], config),
                "base": base,
                "max_len": max_len,
                "kind": kind,
                "vm": vm.get("name", f"vm{index}"),
            }
        )
    if shim is not None:
        owner = next((v for v in vms if v.get("name") == shim.get("vm")), {})
        ram_size = _staging_int(owner, "ram_size", 0)
        base = _staging_int(shim, "staging_base", region + len(vms) * slot)
        max_len = _staging_int(shim, "staging_max_len", min(limit, ram_size))
        images.append(
            {
                "path": _image_path(shim["image"], config),
                "base": base,
                "max_len": max_len,
                "kind": 2,
                "vm": "shim",
            }
        )
    return images


_ROLE_ARTIFACT_ROLES = {
    "service-linux.img": "service",
    "guest1-linux.img": "guest1",
    "guest2-linux.img": "guest2",
}


def role_markers(config: str) -> List[dict]:
    """Identity markers expected from each VM's staged role artifact.

    Linux role images report their role from /etc/murus-role; a bare-metal
    stub reports the primacy identity plus a heartbeat.  The markers are
    prefixed by the platform with the VM tag from the configuration.
    """
    sections = _toml_sections(config)
    markers: List[dict] = []
    for vm in [s for s in sections if s["_kind"] == "vm"]:
        name = vm.get("name", "")
        image = Path(vm.get("image", "")).name
        entry = {"vm": name, "image": image}
        if image in _ROLE_ARTIFACT_ROLES:
            role = _ROLE_ARTIFACT_ROLES[image]
            entry.update(
                role=role,
                marker=f"[{name}] murus-role: {role}",
                stub=False,
            )
        else:
            entry.update(
                role="stub",
                marker=f"[{name}] primacy",
                stub=True,
                heartbeat=f"[{name}] stub alive uptime=",
            )
        markers.append(entry)
    return markers


def role_wait_markers(config: str) -> List[str]:
    """Markers that prove every VM staged and ran its expected role image."""
    markers: List[str] = []
    for role in role_markers(config):
        markers.append(role["marker"])
        if role["stub"]:
            markers.append(role["heartbeat"])
    return markers


def assert_role_markers(text: str, config: str) -> None:
    missing = [
        marker
        for marker in role_wait_markers(config)
        if not has_marker(text, marker)
    ]
    if missing:
        raise AssertionError(
            "missing role identity markers: " + ", ".join(repr(m) for m in missing)
        )


def require_staging_images(item: dict, allow_generated_missing: bool = False) -> None:
    config = item["config"]
    missing = []
    for image in staging_images(config):
        path = image["path"]
        generated = path.parent.name == "murus-images"
        if not path.is_file():
            if allow_generated_missing and generated:
                continue
            missing.append(path)
            continue
        if path.stat().st_size > image["max_len"]:
            raise PrecheckError(
                f"image {path} is {path.stat().st_size} bytes, "
                f"staging source {image['vm']} allows {image['max_len']}"
            )
    if missing:
        lines = "\n".join(f"  {p}" for p in missing)
        raise PrecheckError(
            f"scenario {item['scenario']}: missing guest images:\n{lines}\n"
            "build generated images with: make build\n"
            f"guest artifacts: {metadata()['artifact_build_command']}"
        )


def loader_args(config: str) -> List[str]:
    args: List[str] = []
    for image in staging_images(config):
        if not image["path"].is_file():
            raise PrecheckError(
                f"missing guest image {image['path']} for {image['vm']} "
                "(run make build to generate it)"
            )
        args += [
            "-device",
            f"loader,file={image['path']},addr=0x{image['base']:x},force-raw=on",
        ]
    return args


def symbol_address(elf: Path, symbol: str) -> int:
    out = subprocess.run(["nm", str(elf)], capture_output=True, text=True)
    rows = []
    for line in out.stdout.splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[0]:
            try:
                rows.append((int(parts[0], 16), parts[2]))
            except ValueError:
                continue
    matches = [addr for addr, name in rows if name == symbol]
    if not matches:
        matches = [addr for addr, name in rows if symbol in name]
    if len(matches) == 1:
        return matches[0]
    if not matches:
        raise PrecheckError(f"symbol {symbol!r} not found in {elf}")
    raise PrecheckError(f"symbol {symbol!r} is ambiguous in {elf}")


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError
        buf += chunk
    return buf


def ipv4_checksum(data: bytes) -> int:
    if len(data) & 1:
        data += b"\x00"
    total = sum(int.from_bytes(data[i:i + 2], "big") for i in range(0, len(data), 2))
    while total >> 16:
        total = (total & 0xffff) + (total >> 16)
    return (~total) & 0xffff


def net_peer(port: int, stop: threading.Event) -> None:
    """Answers ARP and ICMP echo for the service VM virtio-net backend."""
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
            frame = recv_exact(sock, int.from_bytes(recv_exact(sock, 4), "big"))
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
                ip[10:12] = ipv4_checksum(bytes(ip)).to_bytes(2, "big")
                icmp = bytearray(payload[ihl:])
                icmp[0] = 0
                icmp[2:4] = b"\x00\x00"
                icmp[2:4] = ipv4_checksum(bytes(icmp)).to_bytes(2, "big")
                out = src + peer_mac + (0x0800).to_bytes(2, "big") + bytes(ip) + bytes(icmp)
        if out is not None:
            try:
                sock.sendall(len(out).to_bytes(4, "big") + out)
            except OSError:
                break


def serial_peer(path: Path, stop: threading.Event) -> None:
    """Echoes bytes from the service VM virtio-serial port."""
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
