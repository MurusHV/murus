// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Build script for `murus-guest-stub`.
//!
//! Three jobs:
//! 1. The same Ferrocene probe as every other crate (enables `cfg(ferrocene)`).
//! 2. On `aarch64-unknown-none`, assemble `src/entry.s` (the `_start` entry
//!    point) with the host C compiler targeting `aarch64-none-elf`, so `main.rs`
//!    can carry `#![forbid(unsafe_code)]` without tripping the `unsafe_code`
//!    lint on `global_asm!` (F4).
//! 3. On `aarch64-unknown-none`, pass the absolute path of `linker.ld` so the
//!    stub is linked at address `0x0` and flattened to a position-independent
//!    blob.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Declare the `ferrocene` cfg so rustc's `unexpected_cfgs` lint stays quiet.
    println!("cargo:rustc-check-cfg=cfg(ferrocene)");
    println!("cargo:rerun-if-env-changed=FERROCENE_REQUIRED");

    let ferrocene = probe_ferrocene();
    if ferrocene {
        println!("cargo:rustc-cfg=ferrocene");
    } else if env::var("FERROCENE_REQUIRED").as_deref() == Ok("1") {
        panic!("Ferrocene was required (FERROCENE_REQUIRED=1) but the probe did not compile");
    }

    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-changed=src/entry.s");

    let target = env::var("TARGET").unwrap_or_default();
    if target == "aarch64-unknown-none" {
        let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set");
        let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
        let out_dir = PathBuf::from(&out_dir);

        let entry_obj = assemble_entry(Path::new(&manifest_dir), &out_dir);
        println!("cargo:rustc-link-arg={}", entry_obj.display());
        println!("cargo:rustc-link-arg=-T{}/linker.ld", manifest_dir);
    }
}

/// Assembles `src/entry.s` into `OUT_DIR/entry.o` for `aarch64-none-elf` and
/// returns the object path.
fn assemble_entry(manifest_dir: &Path, out_dir: &Path) -> PathBuf {
    let asm_path = manifest_dir.join("src").join("entry.s");
    let obj_path = out_dir.join("entry.o");

    // Only clang understands the `-target aarch64-none-elf` triple used for
    // this bare-metal assembly. On macOS `cc` is Apple clang and is accepted;
    // on Linux a plain `cc` is usually GCC and is rejected with a clear error.
    let compiler = ["clang", "cc"]
        .iter()
        .find(|c| {
            Command::new(c)
                .arg("--version")
                .output()
                .map(|o| {
                    o.status.success()
                        && String::from_utf8_lossy(&o.stdout)
                            .to_ascii_lowercase()
                            .contains("clang")
                })
                .unwrap_or(false)
        })
        .unwrap_or_else(|| {
            panic!(
                "no clang-compatible assembler found to assemble {}; install clang \
                 (macOS: Xcode Command Line Tools; Debian/Ubuntu: apt install clang)",
                asm_path.display()
            )
        });

    let output = Command::new(compiler)
        .arg("-target")
        .arg("aarch64-none-elf")
        .arg("-c")
        .arg(&asm_path)
        .arg("-o")
        .arg(&obj_path)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {compiler} for {}: {e}", asm_path.display()));

    assert!(
        output.status.success(),
        "assembling {} with {compiler} failed: {}",
        asm_path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    obj_path
}

/// Returns true if the `ferrocene::unvalidated` lint is available.
fn probe_ferrocene() -> bool {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
    let probe_dir = PathBuf::from(&out_dir).join("ferrocene-probe");
    let _ = fs::remove_dir_all(&probe_dir);
    fs::create_dir_all(&probe_dir).expect("failed to create probe directory");

    let probe_rs = probe_dir.join("probe.rs");
    fs::write(
        &probe_rs,
        "#![warn(ferrocene::unvalidated)]\nfn main() {}\n",
    )
    .expect("failed to write probe source");

    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let status = Command::new(rustc)
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg(&probe_rs)
        .arg("--out-dir")
        .arg(&probe_dir)
        .status();

    match status {
        Ok(s) => s.success(),
        Err(_) => false,
    }
}
