#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Scenario metadata entry point: help, preflight, plan, run, test and debug."""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path
from typing import List

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


# Mirror of hv-core's staging descriptor limits (PAGE_SIZE and
# IMAGE_STAGING_MAX_LEN) so the scenario metadata cannot drift silently.
STAGING_PAGE = 4096
STAGING_MAX_LEN = 64 * 1024 * 1024 + STAGING_PAGE
STAGING_KINDS = (2, 3)


def staging_number(image: dict, config: str, key: str) -> int:
    value = image[key]
    if isinstance(value, bool) or not isinstance(value, (int, str)):
        raise AssertionError(
            f"staging {config} {image.get('vm')}: {key}={value!r} is not a number"
        )
    try:
        return value if isinstance(value, int) else int(value, 0)
    except ValueError as exc:
        raise AssertionError(
            f"staging {config} {image.get('vm')}: {key}={value!r} is not a number"
        ) from exc


def validate_metadata() -> None:
    data = tl.metadata()
    names = set()
    staging = data.get("staging")
    assert isinstance(staging, dict), "missing config staging map"
    for config, images in staging.items():
        assert (tl.REPO / config).is_file(), f"staging: missing config {config}"
        for image in images:
            for key in ("image", "vm", "base", "max_len", "kind"):
                assert key in image, f"staging {config}: missing {key}"
            base = staging_number(image, config, "base")
            max_len = staging_number(image, config, "max_len")
            kind = staging_number(image, config, "kind")
            assert base % STAGING_PAGE == 0, (
                f"staging {config} {image.get('vm')}: base={image['base']!r} "
                "is not page aligned"
            )
            assert max_len % STAGING_PAGE == 0, (
                f"staging {config} {image.get('vm')}: max_len={image['max_len']!r} "
                "is not page aligned"
            )
            assert STAGING_PAGE <= max_len <= STAGING_MAX_LEN, (
                f"staging {config} {image.get('vm')}: max_len={image['max_len']!r} "
                f"is outside [{STAGING_PAGE:#x}, {STAGING_MAX_LEN:#x}]"
            )
            assert kind in STAGING_KINDS, (
                f"staging {config} {image.get('vm')}: kind={image['kind']!r} "
                f"must be one of {STAGING_KINDS}"
            )
    for item in data["scenarios"]:
        name = item["scenario"]
        assert name not in names, f"duplicate scenario {name}"
        names.add(name)
        configs = item.get("configs", [item["config"]])
        for config in configs:
            assert (tl.REPO / config).is_file(), f"{name}: missing config {config}"
            assert config in staging, f"{name}: missing staging metadata for {config}"
        script = tl.REPO / item["script"]
        assert script.is_file(), f"{name}: missing script {script}"
        for key in (
            "description",
            "layout",
            "config",
            "build_hypervisor",
            "needs_artifacts",
            "needs_gdb",
            "qemu_machine",
            "qemu_version",
            "qemu_special_args",
            "estimated_duration_s",
            "success",
            "timeout_s",
            "script",
            "kind",
        ):
            assert key in item, f"{name}: missing metadata field {key}"
    assert data["default"] in names, "default scenario missing"


def cmd_help(_: argparse.Namespace) -> int:
    validate_metadata()
    data = tl.metadata()
    print("Murus scenarios (single source: scenarios.json)")
    print(f"default interactive scenario: {data['default']}")
    for title, predicate in (
        ("Interactive scenarios (make run SCENARIO=...)", lambda s: s["kind"] in ("both", "run")),
        ("Automated scenarios (make test SCENARIO=...)", lambda s: s["kind"] in ("both", "auto")),
    ):
        print(f"\n{title}")
        for s in data["scenarios"]:
            if not predicate(s):
                continue
            mark = " [default]" if s.get("default") else ""
            print(f"\n  {s['scenario']}{mark}")
            print(f"    goal: {s['description']}")
            print(f"    layout: {s['layout']}")
            print(f"    config: {', '.join(s.get('configs', [s['config']]))}")
            print(f"    builds hypervisor: {'yes' if s['build_hypervisor'] else 'no'}")
            if s["needs_artifacts"]:
                print(
                    f"    guest artifacts: yes (build: {data['artifact_build_command']}; "
                    f"never rebuilt automatically, freshness not checked; guide: {data['artifact_guide']})"
                )
            else:
                print("    guest artifacts: no")
            print(
                f"    qemu: {s['qemu_machine']}; version: {s['qemu_version']}; "
                f"special args: {' '.join(s['qemu_special_args']) or 'none'}"
            )
            print(f"    gdb: {'yes' if s['needs_gdb'] else 'no'}")
            print(
                f"    estimated duration: {s['estimated_duration_s']}s "
                f"(timeout {s['timeout_s']}s)"
            )
            print(f"    success: {s['success']}")
            if s.get("complete_batch"):
                print(f"    full assertions complete in batch {s['complete_batch']}")
    return 0


def cmd_plan(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    tl.print_plan(item, args.action)
    return 0


def cmd_config(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    print(item["config"])
    return 0


def cmd_precheck(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    print(f"Precheck: scenario={item['scenario']}", flush=True)
    try:
        tl.precheck(item)
    except tl.PrecheckError as exc:
        print(f"PRECHECK FAILED: {exc}", file=sys.stderr)
        return 2
    print("Precheck: OK", flush=True)
    return 0


def _run_hypervisor(item: dict, action: str, debug: bool = False) -> int:
    kernel = tl.build_hypervisor(item, item.get("build_features", []))
    log_dir = tl.REPO / "target"
    log_dir.mkdir(parents=True, exist_ok=True)
    hv_uart_log = log_dir / "murus-hv-uart.log"
    vm_uart_log = log_dir / "murus-vm-uart.log"
    port = tl.console_port()
    args = [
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
    ]
    args += tl.loader_args(item["config"])
    tl.require_staging_images(item)
    special = tl.qemu_special_args(item, hv_uart_log, vm_uart_log, port)
    if special:
        args += special
    elif item.get("console") == "single":
        args += ["-monitor", "none", "-serial", "mon:stdio"]
    else:
        args += ["-monitor", "none", "-serial", "mon:stdio", "-serial", f"file:{vm_uart_log}"]
    if debug:
        args += ["-s", "-S"]
    print(f"Plan action={action} scenario={item['scenario']}", flush=True)
    print("  exec:", " ".join(args), flush=True)
    if action == "run":
        escape, escape_name, escape_source = tl.console_escape(item)
        print(
            f"Interactive console: connect with "
            f"`stty raw -echo; stty opost onlcr; nc 127.0.0.1 {port}; "
            f"stty sane` (override port with CONSOLE_PORT or --console-port).",
            flush=True,
        )
        print(
            f"EL2 console prefix: {escape_name} (0x{escape:02x}); source: "
            f"{escape_source}",
            flush=True,
        )
        if escape_source == "CONSOLE_ESCAPE":
            print(
                "  CONSOLE_ESCAPE is compiled into the hypervisor; this run "
                "rebuilds it with the configured prefix.",
                flush=True,
            )
        if item.get("console") == "dual":
            print(
                "QEMU monitor is attached to this terminal's stdin/stdout and is "
                "a different channel from the guest console: type `quit` in the "
                "monitor to exit QEMU. QEMU's mux escape is disabled/diverted "
                f"with -echr {tl.qemu_echr(escape)} so it cannot equal the EL2 "
                f"prefix {escape_name}; the EL2 prefix is consumed from the "
                "nc/TCP console, not from the monitor.",
                flush=True,
            )
        else:
            print(
                "QEMU monitor is disabled (-monitor none); the single UART "
                "carries EL2 logs, tagged VM logs and the console mux.",
                flush=True,
            )
        print(
            f"Hypervisor/VM log output: {hv_uart_log}"
            + (f"; shared single-UART console is also on nc 127.0.0.1 {port}."
               if item.get("console") == "single" else
               f"; focused VM raw output: stty raw -echo; stty opost onlcr; "
               f"nc 127.0.0.1 {port}; stty sane."),
            flush=True,
        )
    try:
        return subprocess.run(args, cwd=tl.REPO).returncode
    except KeyboardInterrupt:
        return 130


def cmd_run(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    if item["kind"] not in ("both", "run"):
        print(
            f"scenario {item['scenario']} is automated; use `make test SCENARIO={item['scenario']}`",
            file=sys.stderr,
        )
        return 2
    try:
        tl.precheck(item)
    except tl.PrecheckError as exc:
        print(f"PRECHECK FAILED: {exc}", file=sys.stderr)
        return 2
    tl.print_plan(item, "run")
    return _run_hypervisor(item, "run")


def cmd_test(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    try:
        tl.precheck(item)
    except tl.PrecheckError as exc:
        print(f"PRECHECK FAILED: {exc}", file=sys.stderr)
        return 2
    tl.print_plan(item, "test")
    cmd = [
        sys.executable,
        str(tl.REPO / item["script"]),
        "--scenario",
        item["scenario"],
    ]
    cmd += item.get("script_args", [])
    env = os.environ.copy()
    env["MURUS_SCENARIO"] = item["scenario"]
    print("  exec:", " ".join(cmd), flush=True)
    return subprocess.run(cmd, cwd=tl.REPO, env=env).returncode


def cmd_debug(args: argparse.Namespace) -> int:
    validate_metadata()
    item = tl.scenario(args.name)
    try:
        tl.precheck(item)
    except tl.PrecheckError as exc:
        print(f"PRECHECK FAILED: {exc}", file=sys.stderr)
        return 2
    tl.print_plan(item, "debug")
    return _run_hypervisor(item, "debug", debug=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("help").set_defaults(func=cmd_help)
    for name, func in (("plan", cmd_plan), ("precheck", cmd_precheck), ("config", cmd_config)):
        p = sub.add_parser(name)
        p.add_argument("name", nargs="?")
        if name == "plan":
            p.add_argument("--action", default="test", choices=["run", "test", "debug"])
        if name == "plan":
            p.add_argument("--console-port", type=int)
        p.set_defaults(func=func)
    for name, func in (("run", cmd_run), ("test", cmd_test), ("debug", cmd_debug)):
        p = sub.add_parser(name)
        p.add_argument("name", nargs="?")
        p.add_argument("--console-port", type=int)
        p.set_defaults(func=func)
    args = parser.parse_args()
    port = getattr(args, "console_port", None)
    if port is not None:
        if not 1 <= port <= 65535:
            parser.error("--console-port must be in 1..=65535")
        os.environ["CONSOLE_PORT"] = str(port)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
