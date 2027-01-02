#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Batch-5 machine checks: naming, config truth, scenario truth, CI and docs.

Run with no arguments from anywhere; exits non-zero on the first failing
category and prints every failure it found for that category.
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Dict, List, Tuple

REPO = Path(__file__).resolve().parent.parent
CONFIG_DIR = REPO / "crates/platform-qemu-virt/config"
VM_ORDER = ["primacy", "service", "guest1", "guest2"]
VM_EXPECT = {
    "primacy": (0, 0x0A000000, 0x50000000, 0x08000000, True),
    "service": (1, 0x0A001000, 0x58000000, 0x10000000, False),
    "guest1": (2, 0x0A002000, 0x68000000, 0x10000000, False),
    "guest2": (3, 0x0A003000, 0x78000000, 0x40000000, False),
}
OLD_TARGETS = [
    "console", "test-console", "test-m3", "test-m3-sa004", "test-m4",
    "test-m4-sa003", "test-m5", "test-4vm", "test-tdm-budget", "test-ipc",
    "test-run", "test-inject", "test-smoke", "test-linux-virtio",
    "test-service-fault-isolation", "test-smmu-pcie",
    "test-smmu-audit-reject", "test-4vm-deterministic", "test-list",
]
OLD_SCRIPTS = [
    "test-m3.py", "test-m4.py", "test-m5.py", "test-linux-ipc.py",
    "inject-stage2-fault.sh", "inject-el2-nested.sh",
]
OLD_CONFIGS = [
    "default.toml", "m3.toml", "m3-sa004.toml", "m3-console.toml",
    "m4.toml", "m4-sa003.toml", "m5.toml", "m5-measure.toml", "ipc.toml",
    "ipc-linux.toml",
]
ROLE_IMAGES = {
    "service": "service-linux.img",
    "guest1": "guest1-linux.img",
    "guest2": "guest2-linux.img",
}
PRIMACY_STUB_IMAGE = "primacy-stub.img"
IRQ_PRIMACY_IMAGE = "guest1-linux.img"
LEGACY_SHARED_IMAGES = ("guest-linux.img", "Image")
ROLE_WHITELIST = (
    "doc/user/quickstart.md", "CHANGELOG.md",
    "NOTES.md", "tools/check-rename.py",
)
SOCAT_ALLOW = ("tools/check-rename.py",)
ESCAPE_DOC_ALLOW = (
    "CHANGELOG.md", "NOTES.md",
    "tools/check-rename.py",
)


def files() -> List[str]:
    out = subprocess.run(
        ["git", "-C", str(REPO), "ls-files", "-z"], capture_output=True, text=True, check=True
    ).stdout
    return [p for p in out.split("\0") if p]


def git_grep(pattern: str) -> List[Tuple[str, int, str]]:
    proc = subprocess.run(
        ["git", "-C", str(REPO), "-c", "core.quotePath=false", "grep", "-nE", pattern], capture_output=True, text=True
    )
    if proc.returncode not in (0, 1):
        raise SystemExit(f"git grep failed: {proc.stderr}")
    hits = []
    for line in proc.stdout.splitlines():
        parts = line.split(":", 2)
        if len(parts) == 3:
            hits.append((parts[0], int(parts[1]), parts[2]))
    return hits


def fail(category: str, errors: List[str]) -> None:
    if errors:
        print(f"{category}: FAIL")
        for error in errors:
            print(f"  {error}")
        raise SystemExit(1)


def check_names() -> None:
    errors = []
    for path, lineno, text in git_grep(r"\b(instrument|adas|android)\b"):
        if not path.startswith(ROLE_WHITELIST):
            errors.append(f"{path}:{lineno}: old role name: {text.strip()}")
    # English role names in the current Chinese-role words are covered by the
    # code/config/test surfaces below (docs carry the mapping in historical text).
    for path, lineno, text in git_grep(r"仪表|ADAS|Android"):
        if path.startswith(ROLE_WHITELIST) or path.startswith("doc/"):
            continue
        errors.append(f"{path}:{lineno}: role-specific word in current surface: {text.strip()}")
    fail("role names", errors)


def check_socat() -> None:
    errors = []
    for path, lineno, text in git_grep("socat"):
        if not path.startswith(SOCAT_ALLOW):
            errors.append(f"{path}:{lineno}: socat reference: {text.strip()}")
    fail("connection scheme", errors)


def check_escape() -> None:
    errors = []
    literal = re.compile(r"\\x01|\\u0001")
    for path, lineno, text in git_grep(r"\\x01"):
        if path.startswith(ESCAPE_DOC_ALLOW):
            continue
        errors.append(f"{path}:{lineno}: literal 0x01 byte: {text.strip()}")
    for path, lineno, text in git_grep("Ctrl-A"):
        if path.startswith(ESCAPE_DOC_ALLOW):
            continue
        allowed = (
            path in (
                "README.md", "doc/user/console.md", "doc/user/scenarios.md",
                "doc/user/troubleshooting.md",
                "crates/hv-core/src/config.rs", "crates/config-tool/src/lib.rs",
                "tools/testlib.py", "tools/console_check.py",
                "tools/test-console.py", "tools/test-single-uart.py",
                "tools/check-rename.py",
            )
        )
        if not allowed:
            errors.append(f"{path}:{lineno}: Ctrl-A outside generated message/default table: {text.strip()}")
    for rel in ("tools/test-console.py", "tools/test-single-uart.py"):
        text = (REPO / rel).read_text()
        if "tl.console_escape(item)" not in text:
            errors.append(f"{rel}: does not read the effective escape prefix")
        if re.search(r"bytes\(\[1\]\)|bytes\(\[0x01\]\)", text):
            errors.append(f"{rel}: hard-codes the default escape byte")
    fail("console escape", errors)


def staging_value(value: object) -> int | None:
    """Normalize a scenario staging number (TOML int or JSON 0x string)."""
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, str):
        try:
            return int(value, 0)
        except ValueError:
            return None
    return None


def cfg_parse(path: Path) -> Dict[str, object]:
    data: Dict[str, object] = {}
    current: Dict[str, object] = data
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
            if value.startswith("[") and value.endswith("]"):
                parsed: object = [v.strip().strip('"') for v in value[1:-1].split(",") if v.strip()]
            elif value.startswith('"') and value.endswith('"'):
                parsed = value[1:-1]
            elif value in ("true", "false"):
                parsed = value == "true"
            else:
                try:
                    parsed = int(value, 0)
                except ValueError:
                    parsed = value
            current[key.strip()] = parsed
    return data


def check_configs() -> None:
    errors = []
    configs = sorted(CONFIG_DIR.glob("*.toml"))
    names = [p.name for p in configs]
    for old in OLD_CONFIGS:
        if old in names:
            errors.append(f"old config filename still present: {old}")
    by_name = {}
    for path in configs:
        cfg = cfg_parse(path)
        by_name[path.name] = cfg
        vms = cfg.get("vm", [])
        if not isinstance(vms, list) or len(vms) != 4:
            errors.append(f"{path.name}: expected exactly 4 VMs")
            continue
        if [vm.get("name") for vm in vms] != VM_ORDER:
            errors.append(f"{path.name}: VM names/order must be {VM_ORDER}")
            continue
        for vm in vms:
            name = vm["name"]
            pcpu, uart, ram, ram_size, safety = VM_EXPECT[name]
            checks = {
                "pcpu": pcpu, "uart_base": uart, "ram_base": ram, "ram_size": ram_size,
                "safety": safety,
            }
            for key, want in checks.items():
                if vm.get(key) != want:
                    errors.append(f"{path.name}: {name}.{key}={vm.get(key)!r}, want {want!r}")
            want_vcpus = 1 if path.name == "qemu-4vm.toml" else (2 if name == "guest2" else 1)
            if vm.get("vcpus") != want_vcpus:
                errors.append(f"{path.name}: {name}.vcpus={vm.get('vcpus')!r}, want {want_vcpus}")
            kind = vm.get("kind")
            image = str(vm.get("image", ""))
            if path.name == "qemu-4vm.toml":
                if kind != "stub" or "guest-stub" not in image:
                    errors.append(f"{path.name}: {name} must be a guest-stub payload")
            else:
                if image in LEGACY_SHARED_IMAGES:
                    errors.append(f"{path.name}: {name} still uses legacy shared image {image}")
                if name == "primacy":
                    if path.name == "qemu-4vm-irq.toml":
                        # Route A needs a Linux primacy that can run the guest
                        # IRQ selftest; guest1 is the only single-vCPU Linux
                        # role image.  This exception is recorded in 05-report.
                        if kind != "linux" or image != IRQ_PRIMACY_IMAGE:
                            errors.append(
                                f"{path.name}: primacy must be linux with {IRQ_PRIMACY_IMAGE}"
                            )
                    elif kind != "stub" or image != PRIMACY_STUB_IMAGE:
                        errors.append(
                            f"{path.name}: primacy must be stub with {PRIMACY_STUB_IMAGE}"
                        )
                else:
                    expected = ROLE_IMAGES.get(name)
                    if kind != "linux" or image != expected:
                        errors.append(
                            f"{path.name}: {name} must be linux with {expected} (got {kind!r} {image!r})"
                        )
            for key in ("staging_base", "staging_max_len"):
                if not isinstance(vm.get(key), int):
                    errors.append(f"{path.name}: {name}.{key} must be an integer staging descriptor")
        if path.name != "qemu-4vm.toml":
            role_images = {
                vm["name"]: str(vm.get("image", "")) for vm in vms if vm["name"] in ROLE_IMAGES
            }
            if len(set(role_images.values())) != len(ROLE_IMAGES):
                errors.append(
                    f"{path.name}: service/guest1/guest2 must use distinct role images"
                )
        groups = cfg.get("boot_group", [])
        if not isinstance(groups, list) or len(groups) != 1:
            errors.append(f"{path.name}: expected exactly one boot_group")
        else:
            members = groups[0].get("members", [])
            if (
                groups[0].get("id") != 0
                or not isinstance(members, list)
                or members[0:1] != ["primacy"]
                or sorted(members) != sorted(VM_ORDER)
                or members.index("service") > members.index("guest1")
                or members.index("service") > members.index("guest2")
            ):
                errors.append(f"{path.name}: boot_group must start with primacy and contain all four VMs")
        for item in cfg.get("virtio", []):
            if path.name == "qemu-4vm-irq.toml":
                if item.get("vm") not in ("primacy", "guest2"):
                    errors.append(f"{path.name}: virtio {item.get('name')} bound to {item.get('vm')}")
            elif item.get("vm") != "guest1":
                errors.append(f"{path.name}: virtio {item.get('name')} bound to {item.get('vm')}")
        if path.name == "qemu-4vm-irq.toml":
            owners = {item.get("vm") for item in cfg.get("virtio", [])}
            if "primacy" not in owners or "guest2" not in owners:
                errors.append(f"{path.name}: route A requires virtio on primacy and guest2")
            for key in ("shim", "pcie", "smmu"):
                if cfg.get(key):
                    errors.append(f"{path.name}: route A must not enable {key}")
        if hyp_irq_test := cfg.get("hypervisor", {}).get("irq_test"):
            if path.name != "qemu-4vm-irq.toml":
                errors.append(f"{path.name}: irq_test enabled outside its scenario")
        elif path.name == "qemu-4vm-irq.toml":
            errors.append(f"{path.name}: irq_test must be enabled")
        for item in cfg.get("ipc", []):
            if item.get("from") not in VM_ORDER or item.get("to") not in VM_ORDER or item.get("from") == item.get("to"):
                errors.append(f"{path.name}: invalid IPC endpoint {item}")
        shim = cfg.get("shim")
        if isinstance(shim, dict) and shim.get("vm") != "service":
            errors.append(f"{path.name}: shim must target the service VM")
        pcie = cfg.get("pcie")
        if isinstance(pcie, dict) and pcie.get("host_vm") != "service":
            errors.append(f"{path.name}: pcie host_vm must be the service VM")
        tdm = cfg.get("tdm", [])
        slots = cfg.get("tdm.slots", [])
        if path.name == "qemu-4vm.toml":
            for key in ("virtio", "ipc", "tdm", "tdm.slots", "shim", "pcie", "smmu"):
                if cfg.get(key):
                    errors.append(f"{path.name}: baseline stub config must not enable {key}")
        else:
            if not isinstance(tdm, list) or not tdm:
                errors.append(f"{path.name}: Linux scenarios need a TDM service")
            if not isinstance(slots, list) or sorted(
                (s.get("vm"), s.get("vcpu")) for s in slots
            ) != [("guest2", 0), ("guest2", 1)]:
                errors.append(f"{path.name}: TDM must rotate guest2 vCPU 0 and 1")
        # test-only switches may only be true in their dedicated single-feature config.
        hyp = cfg.get("hypervisor", {})
        smmu = cfg.get("smmu", {})
        if hyp.get("sa004_test") and path.name != "qemu-4vm-service-fault-isolation.toml":
            errors.append(f"{path.name}: sa004_test enabled outside its scenario")
        if hyp.get("tdm_measure") and path.name != "qemu-4vm-tdm-budget.toml":
            errors.append(f"{path.name}: tdm_measure enabled outside its scenario")
        if isinstance(smmu, dict) and smmu.get("inject_unauthorized") and path.name != "qemu-4vm-smmu-audit-reject.toml":
            errors.append(f"{path.name}: inject_unauthorized enabled outside its scenario")
    full = by_name.get("qemu-4vm-full.toml")
    if full is None:
        errors.append("qemu-4vm-full.toml is missing")
    else:
        if sorted(v.get("name") for v in full.get("virtio", [])) != ["blk", "net", "vsock"]:
            errors.append("qemu-4vm-full.toml must enable virtio blk/net/vsock on guest1")
        if len(full.get("ipc", [])) < 6:
            errors.append("qemu-4vm-full.toml must enable at least six IPC endpoints")
        if not isinstance(full.get("shim"), dict) or not isinstance(full.get("smmu"), dict):
            errors.append("qemu-4vm-full.toml must enable shim and SMMU")
        if not isinstance(full.get("pcie"), dict) or not full.get("pcie.device"):
            errors.append("qemu-4vm-full.toml must enable virtual PCIe devices")
        fhyp = full.get("hypervisor", {})
        for key in ("sa004_test", "tdm_measure"):
            if key in fhyp and fhyp[key] is not False:
                errors.append(f"qemu-4vm-full.toml: {key} must be false")
        fsmmu = full.get("smmu", {})
        if isinstance(fsmmu, dict) and fsmmu.get("inject_unauthorized") is not False:
            errors.append("qemu-4vm-full.toml: inject_unauthorized must be false")
        if fhyp.get("ipc_test") is not True:
            errors.append("qemu-4vm-full.toml: ipc_test must activate the guest IPC payload")
        if fhyp.get("console_escape") is None or fhyp.get("console_shell") is not False:
            errors.append("qemu-4vm-full.toml must enable console without a test shell")
        if fhyp.get("console_escape") != 1:
            errors.append("qemu-4vm-full.toml: unexpected console_escape value")
    fail("config truth", errors)


def check_scenarios() -> None:
    errors = []
    data = json.loads((REPO / "scenarios.json").read_text())
    scenarios = data["scenarios"]
    names = {s["scenario"] for s in scenarios}
    if len(names) != len(scenarios):
        errors.append("duplicate scenario metadata entries")
    referenced = set()
    for item in scenarios:
        name = item["scenario"]
        cfg = item["config"]
        referenced.add(cfg)
        if not (REPO / cfg).is_file():
            errors.append(f"{name}: missing config {cfg}")
        if not (REPO / item["script"]).is_file():
            errors.append(f"{name}: missing script {item['script']}")
        for key in ("scenario", "config", "script", "needs_artifacts", "kind"):
            if key not in item:
                errors.append(f"{name}: metadata missing {key}")
    for path in CONFIG_DIR.glob("*.toml"):
        rel = str(path.relative_to(REPO))
        if rel not in referenced:
            errors.append(f"config {rel} is not referenced by scenario metadata")
    if "qemu-4vm-full" not in names:
        errors.append("qemu-4vm-full scenario is not registered")
    if data.get("default") != "qemu-4vm":
        errors.append("default scenario must remain qemu-4vm")
    # Scenario metadata must not resurrect shared compatibility images, and its
    # staging table must stay in lockstep with the configuration files.
    artifact_files = set(data.get("artifact_files", []))
    for legacy in ("Image", "guest-linux.img", "initramfs.cpio.gz", "rootfs.ext2"):
        if legacy in artifact_files:
            errors.append(f"artifact_files still lists legacy shared artifact {legacy}")
    staging = data.get("staging", {})
    for path in CONFIG_DIR.glob("*.toml"):
        rel = str(path.relative_to(REPO))
        if rel not in staging:
            errors.append(f"staging metadata missing config {rel}")
    for cfg_rel, entries in staging.items():
        cfg_path = REPO / cfg_rel
        if not cfg_path.is_file():
            errors.append(f"staging metadata references missing config {cfg_rel}")
            continue
        cfg = cfg_parse(cfg_path)
        cfg_images = {
            vm.get("name"): Path(str(vm.get("image", ""))).name for vm in cfg.get("vm", [])
        }
        # Numeric staging descriptors are a second copy of the configuration
        # truth; compare base/max_len/kind field by field (normalized).
        cfg_staging: Dict[str, Dict[str, object]] = {
            str(vm.get("name")): {
                "base": vm.get("staging_base"),
                "max_len": vm.get("staging_max_len"),
                "kind": 3 if vm.get("kind") == "linux" else 2,
            }
            for vm in cfg.get("vm", [])
        }
        shim = cfg.get("shim")
        if isinstance(shim, dict) and shim.get("image"):
            cfg_images["shim"] = Path(str(shim["image"])).name
            cfg_staging["shim"] = {
                "base": shim.get("staging_base"),
                "max_len": shim.get("staging_max_len"),
                "kind": 2,
            }
        seen = set()
        for entry in entries:
            vm_name = entry.get("vm")
            image = Path(str(entry.get("image", ""))).name
            seen.add(vm_name)
            if vm_name not in cfg_images:
                errors.append(f"{cfg_rel}: staging has unknown VM {vm_name!r}")
            elif image != cfg_images[vm_name]:
                errors.append(
                    f"{cfg_rel}: staging image for {vm_name} is {image!r}, config uses {cfg_images[vm_name]!r}"
                )
            expected = cfg_staging.get(str(vm_name))
            if expected is not None:
                for key in ("base", "max_len", "kind"):
                    want = expected[key]
                    got = staging_value(entry.get(key))
                    if not isinstance(want, int):
                        continue
                    if got != want:
                        errors.append(
                            f"{cfg_rel}: staging {vm_name} {key}={entry.get(key)!r}, "
                            f"config uses {want!r}"
                        )
            if image in ("Image", "guest-linux.img", "initramfs.cpio.gz", "rootfs.ext2"):
                errors.append(f"{cfg_rel}: staging still references legacy artifact {image}")
        if seen != set(cfg_images):
            errors.append(f"{cfg_rel}: staging VMs differ from config VMs")
        for image in cfg_images.values():
            if image in ("guest-stub.mimg", "smmu-shim.mimg"):
                continue
            if image not in artifact_files:
                errors.append(f"{cfg_rel}: image {image} is not listed in artifact_files")
    # make help is generated from the metadata; check both directions.
    proc = subprocess.run(
        [sys.executable, "tools/scenario.py", "help"], cwd=REPO,
        capture_output=True, text=True,
    )
    if proc.returncode != 0:
        errors.append(f"scenario.py help failed: {proc.stderr.strip()}")
    else:
        helped = {
            m.group(1)
            for m in re.finditer(r"^  ([a-z0-9][a-z0-9-]*)(?: \[default\])?$", proc.stdout, re.M)
        }
        for name in sorted(names - helped):
            errors.append(f"make help does not list scenario {name}")
        for name in sorted(helped - names):
            errors.append(f"make help lists unknown scenario {name}")
    # Makefile must not keep old top-level targets.
    makefile = (REPO / "Makefile").read_text()
    for target in OLD_TARGETS:
        if re.search(rf"(?<![A-Za-z0-9_-]){re.escape(target)}(?:[A-Za-z0-9_-]*)", makefile):
            errors.append(f"Makefile still references old target name {target!r}")
    for script in OLD_SCRIPTS:
        if (REPO / "tools" / script).exists():
            errors.append(f"tools/{script} still exists")
    fail("scenario truth", errors)


def job_block(text: str, job: str) -> str:
    match = re.search(rf"^  {re.escape(job)}:\s*$", text, re.M)
    if not match:
        return ""
    rest = text[match.end():]
    nxt = re.search(r"^  [A-Za-z0-9_-]+:\s*$", rest, re.M)
    return rest[: nxt.start()] if nxt else rest


def check_ci() -> None:
    errors = []
    path = REPO / ".github/workflows/ci.yml"
    text = path.read_text()
    jobs = set(re.findall(r"^  ([A-Za-z0-9_-]+):\s*$", text, re.M))
    for required in ("build-and-test", "qemu-guest-scenarios"):
        if required not in jobs:
            errors.append(f"CI missing logical job {required}")
    for gone in ("m3-end-to-end", "m4-end-to-end"):
        if gone in jobs:
            errors.append(f"CI still has old job {gone}")
    build = job_block(text, "build-and-test")
    guest = job_block(text, "qemu-guest-scenarios")
    if not build or not guest:
        fail("CI structure", errors)
    if "make check" not in build:
        errors.append("build-and-test must run make check")
    if "check-rename.py" not in text:
        errors.append("CI must run tools/check-rename.py")
    data = json.loads((REPO / "scenarios.json").read_text())
    for item in data["scenarios"]:
        name = item["scenario"]
        if item["kind"] != "auto":
            continue
        if item["needs_artifacts"]:
            if f"SCENARIO={name}" not in guest:
                errors.append(f"qemu-guest-scenarios does not run {name}")
            if f"SCENARIO={name}" in build:
                errors.append(f"build-and-test must not run artifact scenario {name}")
        elif f"SCENARIO={name}" not in build:
            errors.append(f"build-and-test does not run {name}")
    if text.count("build-all.sh") != 1:
        errors.append("CI must build guest artifacts exactly once")
    if "build-all.sh" in build:
        errors.append("build-and-test must not build guest artifacts")
    if "tools/test-" in text:
        errors.append("CI invokes test scripts directly instead of make test SCENARIO=...")
    for marker in ("10.2.1", "11.1.3"):
        if marker not in text:
            errors.append(f"CI must document/assert QEMU version {marker}")
    if ".github/actions/setup" not in build or ".github/actions/setup" not in guest:
        errors.append("CI jobs must share the setup composite action/script")
    if not (REPO / ".github/actions/setup/action.yml").is_file():
        errors.append("missing shared setup composite action")
    for target in OLD_TARGETS:
        if re.search(
            rf"(?<![A-Za-z0-9_-]){re.escape(target)}(?:[A-Za-z0-9_-]*)(?![A-Za-z0-9_.-])",
            text,
        ):
            errors.append(f"CI still references old target name {target!r}")
    for script in OLD_SCRIPTS:
        if script in text:
            errors.append(f"CI still references old script {script}")
    if re.search(r"vms=3|for vm in instrument|vm=\[0-2\]", text):
        errors.append("CI still asserts the old 3-VM layout")
    fail("CI structure", errors)


def check_docs() -> None:
    errors = []
    required = [
        "README.md", "CONTRIBUTING.md", "NOTES.md", "CHANGELOG.md",
        "doc/README.md", "doc/user/quickstart.md", "doc/user/scenarios.md",
        "doc/user/console.md", "doc/user/troubleshooting.md",
    ]
    for rel in required:
        if not (REPO / rel).is_file():
            errors.append(f"missing document {rel}")
    scenarios = json.loads((REPO / "scenarios.json").read_text())["scenarios"]
    scenarios_doc = (REPO / "doc/user/scenarios.md").read_text() if (REPO / "doc/user/scenarios.md").is_file() else ""
    for item in scenarios:
        if item["scenario"] not in scenarios_doc:
            errors.append(f"doc/user/scenarios.md does not cover {item['scenario']}")
    fail("documentation", errors)


def main() -> int:
    check_names()
    check_socat()
    check_escape()
    check_configs()
    check_scenarios()
    check_ci()
    check_docs()
    print("check-rename: PASS (role names, connection scheme, escape, config truth, scenarios, CI, docs)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
