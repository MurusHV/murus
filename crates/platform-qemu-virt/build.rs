// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Build script for `murus-platform-qemu-virt`.
//!
//! Three jobs:
//! 1. The Ferrocene probe (same as every other crate).
//! 2. On `aarch64-unknown-none`, link the final hypervisor image with the
//!    absolute path of `linker.ld` (only for the `murus` bin, not the lib).
//! 3. On `aarch64-unknown-none`, build the `murus-guest-stub` blob and flatten
//!    it with `llvm-objcopy -O binary` into `$OUT_DIR/guest-stub.bin`, which the
//!    library embeds via `include_bytes!`.
//! 4. On `aarch64-unknown-none`, build the `murus-smmu-shim` blob the same way
//!    (`$OUT_DIR/smmu-shim.bin`) and pass it to the config generator (M4).
//!
//! The stub build is a nested `cargo build` into a private target directory so
//! it never contends with the parent build's lock. Both `$CARGO` and `$RUSTC`
//! are injected by cargo and are used directly (they are not on `PATH`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Declare the `ferrocene` cfg so rustc's `unexpected_cfgs` lint stays quiet.
    println!("cargo:rustc-check-cfg=cfg(ferrocene)");

    let ferrocene = probe_ferrocene();
    if ferrocene {
        println!("cargo:rustc-cfg=ferrocene");
    } else if env::var("FERROCENE_REQUIRED").as_deref() == Ok("1") {
        panic!("Ferrocene was required (FERROCENE_REQUIRED=1) but the probe did not compile");
    }

    println!("cargo:rerun-if-env-changed=MURUS_CONFIG");
    println!("cargo:rerun-if-env-changed=CONSOLE_ESCAPE");
    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-changed=../guest-stub/src/main.rs");
    println!("cargo:rerun-if-changed=../guest-stub/src/entry.s");
    println!("cargo:rerun-if-changed=../guest-stub/build.rs");
    println!("cargo:rerun-if-changed=../guest-stub/linker.ld");
    println!("cargo:rerun-if-changed=../guest-stub/Cargo.toml");
    println!("cargo:rerun-if-changed=../smmu-shim/src/main.rs");
    println!("cargo:rerun-if-changed=../smmu-shim/src/entry.s");
    println!("cargo:rerun-if-changed=../smmu-shim/build.rs");
    println!("cargo:rerun-if-changed=../smmu-shim/linker.ld");
    println!("cargo:rerun-if-changed=../smmu-shim/Cargo.toml");
    let config_path = env::var("MURUS_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new("config/qemu-4vm.toml").to_path_buf());
    println!("cargo:rerun-if-changed={}", config_path.display());

    let target = env::var("TARGET").unwrap_or_default();
    if target != "aarch64-unknown-none" {
        // Host builds (e.g. `cargo test` on the lib) need neither the linker
        // script nor the embedded stub.
        return;
    }

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set");
    println!(
        "cargo:rustc-link-arg-bin=murus=-T{}/linker.ld",
        manifest_dir
    );

    let stub = build_guest_stub(&manifest_dir);
    let shim = build_smmu_shim(&manifest_dir);
    generate_config(&manifest_dir, &stub, &shim, &config_path);
}

/// Generates the embedded configuration + guest images from the selected config.
fn generate_config(manifest_dir: &str, stub: &Path, shim: &Path, config: &Path) {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
    let config = if config.is_absolute() {
        config.to_path_buf()
    } else if config.starts_with("config/") {
        Path::new(manifest_dir).join(config)
    } else {
        Path::new(manifest_dir).join("../..").join(config)
    };
    let gen_dir = PathBuf::from(&out_dir).join("generated");
    let summary = murus_config::generate_with_shim(&config, stub, Some(shim), &gen_dir)
        .expect("failed to generate embedded guest configuration");
    // The generated code embeds guest images with include_bytes!, but Cargo's
    // build-script dependency set must name those images explicitly so a new
    // guest Image or initramfs rebuilds the hypervisor.
    for input in &summary.inputs {
        println!("cargo:rerun-if-changed={}", input.display());
    }
}

/// Builds `guest-stub.bin` into `$OUT_DIR`.
fn build_guest_stub(manifest_dir: &str) -> PathBuf {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
    let out_dir = PathBuf::from(&out_dir);
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());

    let stub_manifest = Path::new(manifest_dir)
        .join("../guest-stub/Cargo.toml")
        .canonicalize()
        .expect("failed to resolve guest-stub/Cargo.toml");
    let stub_target_dir = out_dir.join("guest-stub-target");

    // 1. Compile the stub for aarch64-unknown-none.
    let status = Command::new(&cargo)
        .arg("build")
        .arg("--release")
        .arg("--manifest-path")
        .arg(&stub_manifest)
        .arg("--target")
        .arg("aarch64-unknown-none")
        .env("CARGO_TARGET_DIR", &stub_target_dir)
        .status()
        .expect("failed to spawn cargo for guest-stub");
    assert!(status.success(), "cargo build of murus-guest-stub failed");

    // 2. Flatten the ELF to a raw binary.
    let elf = stub_target_dir.join("aarch64-unknown-none/release/guest-stub");
    let bin = out_dir.join("guest-stub.bin");
    let objcopy = locate_objcopy();
    let status = Command::new(&objcopy)
        .arg("-O")
        .arg("binary")
        .arg(&elf)
        .arg(&bin)
        .status()
        .expect("failed to spawn llvm-objcopy");
    assert!(status.success(), "llvm-objcopy of guest-stub failed");

    println!("cargo:rerun-if-env-changed=FERROCENE_REQUIRED");
    bin
}

/// Builds `smmu-shim.bin` into `$OUT_DIR` (M4 service VM EL1 shim).
fn build_smmu_shim(manifest_dir: &str) -> PathBuf {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
    let out_dir = PathBuf::from(&out_dir);
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());

    let manifest = Path::new(manifest_dir)
        .join("../smmu-shim/Cargo.toml")
        .canonicalize()
        .expect("failed to resolve smmu-shim/Cargo.toml");
    let target_dir = out_dir.join("smmu-shim-target");

    let status = Command::new(&cargo)
        .arg("build")
        .arg("--release")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target")
        .arg("aarch64-unknown-none")
        .env("CARGO_TARGET_DIR", &target_dir)
        .status()
        .expect("failed to spawn cargo for smmu-shim");
    assert!(status.success(), "cargo build of murus-smmu-shim failed");

    let elf = target_dir.join("aarch64-unknown-none/release/smmu-shim");
    let bin = out_dir.join("smmu-shim.bin");
    let objcopy = locate_objcopy();
    let status = Command::new(&objcopy)
        .arg("-O")
        .arg("binary")
        .arg(&elf)
        .arg(&bin)
        .status()
        .expect("failed to spawn llvm-objcopy");
    assert!(status.success(), "llvm-objcopy of smmu-shim failed");
    bin
}

/// Locates `llvm-objcopy` inside the active Rust toolchain's `llvm-tools-preview`
/// component, using the `RUSTC` that cargo injects into build scripts.
fn locate_objcopy() -> PathBuf {
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());

    let sysroot = Command::new(&rustc)
        .arg("--print")
        .arg("sysroot")
        .output()
        .expect("failed to run rustc --print sysroot");
    assert!(sysroot.status.success(), "rustc --print sysroot failed");
    let sysroot = String::from_utf8(sysroot.stdout).expect("non-UTF-8 sysroot");
    let sysroot = sysroot.trim();

    let host = Command::new(&rustc)
        .args(["-vV"])
        .output()
        .expect("failed to run rustc -vV");
    assert!(host.status.success(), "rustc -vV failed");
    let host = String::from_utf8(host.stdout).expect("non-UTF-8 rustc -vV output");
    let host = host
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("rustc -vV had no host line")
        .trim();

    let objcopy = PathBuf::from(sysroot)
        .join("lib/rustlib")
        .join(host)
        .join("bin/llvm-objcopy");
    assert!(
        objcopy.exists(),
        "llvm-objcopy not found at {}",
        objcopy.display()
    );
    objcopy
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
