#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
# Verify "certified subset only" using the Ferrocene toolchain.
#
# Background: the `ferrocene::unvalidated` lint and the `#[ferrocene::prevalidated]`
# attribute are Ferrocene-only patches on top of rustc; a stock rustc (including the
# official 1.99.1) does not know them and would fail with
#   error[E0710]: unknown tool name `ferrocene`
# The source therefore gates all of those annotations behind a custom cfg named
# `ferrocene` (see the crate-root
# `#![cfg_attr(ferrocene, deny(warnings))]` /
# `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]` lines and
# https://github.com/MurusHV/docs/blob/develop/murus-archive/design/ferrocene-certified-subset.md §7).
#
# The cfg is turned on automatically by each crate's build.rs after a trial compile;
# do NOT use RUSTFLAGS: RUSTFLAGS overrides the [target.*] rustflags in
# .cargo/config.toml wholesale and would drop linker flags such as `-Tlinker.ld`
# (observed as undefined symbol: __stack_top at link time).
#
# Responsibilities of this script:
#   1. Probe whether the current rustc carries the Ferrocene patches (can compile
#      `ferrocene::unvalidated`). If not, fail loudly with exit code 3 and require
#      the Ferrocene certified toolchain — never silently skip the check.
#   2. If it does, run cargo (default `build --release`) with FERROCENE_REQUIRED=1,
#      which makes build.rs panic if the probe fails, preventing a certified build
#      from silently degrading on a stock rustc.
#
# Exit codes: 0 OK; 1 unexpected probe failure; 2 Cargo.toml not found;
#             3 compiler is not Ferrocene; 4 softfloat target requested;
#             5 a crate root is missing the certified cfg_attr annotations.
#
# Usage (run from the Cargo workspace root):
#   tools/ferrocene-check.sh                              # cargo build --release
#   tools/ferrocene-check.sh test                        # host-side unit tests
#   tools/ferrocene-check.sh build --release --target aarch64-unknown-none
#
# Hard prerequisites for a certified build (https://github.com/MurusHV/docs/blob/develop/murus-archive/design/ferrocene-certified-subset.md §3.4):
#   * a Ferrocene 26.11.x binary (subscription tarball; compiling from source does
#     not produce a certified artifact);
#   * execution on an x86_64-unknown-linux-gnu host;
#   * the target must be aarch64-unknown-none (the softfloat variant is not in
#     Ferrocene's supported list).

set -euo pipefail

# Run from the Cargo workspace root by default, but also allow a subdirectory that
# already has a Cargo.toml (e.g. lab).
invoked_from=$PWD
repo_root=$(cd "$(dirname "$0")/.." && pwd)
if [ ! -f "$invoked_from/Cargo.toml" ] && [ -f "$repo_root/Cargo.toml" ]; then
    cd "$repo_root"
fi

# Non-interactive shells (scripts, CI) usually miss rustup's bin directory; add it.
if ! command -v rustc >/dev/null 2>&1; then
    for dir in "${CARGO_HOME:-}" "$HOME/.cargo/bin"; do
        if [ -n "$dir" ] && [ -d "$dir" ]; then
            PATH="$dir:$PATH"
        fi
    done
    export PATH
fi

if ! command -v rustc >/dev/null 2>&1; then
    echo "error: rustc is not on PATH (need the rustup-installed 1.99.1 or a Ferrocene toolchain)" >&2
    exit 2
fi

if [ ! -f Cargo.toml ]; then
    echo "error: no Cargo.toml in the current directory ($(pwd)) nor in the repo root;" >&2
    echo "       run from the Cargo workspace root." >&2
    echo "       Before the Phase 0 skeleton exists, you can try inside lab:" >&2
    echo "       (cd lab/hello-aarch64 && ../../tools/ferrocene-check.sh)" >&2
    exit 2
fi

for arg in "$@"; do
    case "$arg" in
        *softfloat*)
            echo "error: '$arg' is not a Ferrocene certified target:" >&2
            echo "       aarch64-unknown-none-softfloat is not in Ferrocene's supported" >&2
            echo "       list (of 35 supported targets only aarch64r82/aarch64v8r have" >&2
            echo "       softfloat variants). Use aarch64-unknown-none for the hypervisor." >&2
            exit 4
            ;;
    esac
done

probe_dir=$(mktemp -d)
trap 'rm -rf "$probe_dir"' EXIT

cat >"$probe_dir/probe.rs" <<'RS'
#![warn(ferrocene::unvalidated)]
fn main() {}
RS

if ! rustc --edition 2021 "$probe_dir/probe.rs" -o "$probe_dir/probe" >"$probe_dir/log" 2>&1; then
    if grep -qE 'E0710|unknown tool name .ferrocene.' "$probe_dir/log"; then
        {
            echo "error: the current compiler does not support ferrocene::unvalidated"
            echo "       $(rustc --version -v | head -1) ($(command -v rustc))"
            echo "       This is a stock rustc without Ferrocene's certification patches."
            echo "       Certified-subset checks must run under a Ferrocene 26.11.x toolchain"
            echo "       (subscription binary + x86_64-unknown-linux-gnu host,"
            echo "       target aarch64-unknown-none)."
            echo "       See https://github.com/MurusHV/docs/blob/develop/murus-archive/design/ferrocene-certified-subset.md §7 and §3.4."
        } >&2
        exit 3
    fi
    echo "error: unexpected failure while probing the ferrocene lint:" >&2
    cat "$probe_dir/log" >&2
    exit 1
fi

echo "==> compiler supports ferrocene::unvalidated: $(rustc --version)"

# Compiler support is not the same as every crate having the check enabled: the
# build.rs probe only affects crates that have a build.rs. A newly added crate that
# forgets to copy build.rs / the crate-root cfg_attr would silently skip the check.
# Enumerate all crate roots via cargo metadata and confirm the deny annotations.
if ! crate_roots=$(cargo metadata --no-deps --format-version 1 2>/dev/null \
    | grep -o '"src_path":"[^"]*"' | sed 's/.*:"//; s/"$//'); then
    crate_roots=""
fi
if [ -z "$crate_roots" ]; then
    echo "warning: cannot enumerate crate roots via cargo metadata; skipping the crate-root annotation check" >&2
else
    missing=""
    for root in $crate_roots; do
        case "$root" in
            */build.rs|*/tests/*|*/benches/*|*/examples/*) continue ;;
        esac
        if ! grep -q 'cfg_attr(ferrocene, deny(ferrocene::unvalidated))' "$root"; then
            missing="$missing
  $root"
        fi
    done
    if [ -n "$missing" ]; then
        echo "error: the following crate roots are missing the Ferrocene certification" >&2
        echo "       annotations (the two-state build is incomplete):$missing" >&2
        echo "       Each crate root needs:" >&2
        echo '         #![cfg_attr(ferrocene, deny(warnings))]' >&2
        echo '         #![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]' >&2
        echo "       plus a matching build.rs (template in lab/hello-aarch64/build.rs)." >&2
        echo "       See https://github.com/MurusHV/docs/blob/develop/murus-archive/design/ferrocene-certified-subset.md §7." >&2
        exit 5
    fi
fi

# Do not inject RUSTFLAGS (it overrides the target rustflags in .cargo/config.toml).
# Certified mode is enabled by each build.rs's rustc-cfg=ferrocene; FERROCENE_REQUIRED=1
# makes build.rs panic when the probe fails, so a "certified build" can never silently
# degrade on a stock rustc.
export FERROCENE_REQUIRED=1

if [ "$#" -eq 0 ]; then
    set -- build --release
fi

echo "==> cargo $*"
echo "    FERROCENE_REQUIRED=1 (certified lints: deny(warnings) + deny(ferrocene::unvalidated))"
exec cargo "$@"
