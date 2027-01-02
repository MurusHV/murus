// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Build script for `murus-hv-core`.
//!
//! This script performs the Ferrocene probe (see https://github.com/MurusHV/docs/blob/develop/murus-archive/design/ferrocene-certified-subset.md
//! §7): it tries to compile a snippet using the `ferrocene::unvalidated` lint and,
//! on success, emits `cargo:rustc-cfg=ferrocene` so that every crate can opt into
//! `#![cfg_attr(ferrocene, deny(warnings))]` and
//! `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`.
//!
//! When the `FERROCENE_REQUIRED` environment variable is set to `1`, the build
//! fails if the probe does not succeed.

use std::env;
use std::fs;
use std::path::PathBuf;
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
