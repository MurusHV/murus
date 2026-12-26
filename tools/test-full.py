#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
"""Cumulative four-VM product-form scenario skeleton.

Batch 1 provides only the configuration, scenario metadata and this entry
point.  The combined IPC + virtio + SMMU/PCIe + console acceptance is batch 5;
this script deliberately does not report a pass before that acceptance exists.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testlib as tl


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario")
    args = parser.parse_args()
    item = tl.scenario(args.scenario)
    print(f"TEST: {item['scenario']}: {item['description']}", flush=True)
    print(
        f"{item['scenario']}: batch 1 skeleton only; combined acceptance is batch 5",
        flush=True,
    )
    print(
        f"RESULT: NOT ACCEPTED (scenario={item['scenario']}; combined acceptance batch 5)",
        flush=True,
    )
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
