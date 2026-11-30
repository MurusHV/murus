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

    // Prefer `clang` (explicit cross-target support), fall back to `cc` (which
    // is Apple clang on macOS). Both understand `-target aarch64-none-elf`.
    let compiler = ["clang", "cc"]
        .iter()
        .find(|c| {
            Command::new(c)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
        .expect("no C compiler found to assemble src/entry.s");

    let status = Command::new(compiler)
        .arg("-target")
        .arg("aarch64-none-elf")
        .arg("-c")
        .arg(&asm_path)
        .arg("-o")
        .arg(&obj_path)
        .status()
        .expect("failed to run the assembler");

    assert!(
        status.success(),
        "assembling {} failed",
        asm_path.display()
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
