// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Build script for `murus-platform-qemu-virt`.
//!
//! Three jobs:
//! 1. The Ferrocene probe (same as every other crate).
//! 2. On `aarch64-unknown-none`, link the final hypervisor image with the
//!    absolute path of `linker.ld` (only for the `murus` bin, not the lib).
//! 3. On `aarch64-unknown-none`, build the `murus-guest-stub` blob, flatten
//!    it with `llvm-objcopy -O binary`, and wrap it in the Murus image format
//!    at `target/murus-images/guest-stub.mimg`.
//! 4. On `aarch64-unknown-none`, build the `murus-smmu-shim` blob the same way
//!    and wrap it at `target/murus-images/smmu-shim.mimg`. Scenario tooling
//!    loads these images into the configured staging sources before reset.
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
    let images = images_dir(&manifest_dir);
    fs::create_dir_all(&images).expect("failed to create murus images directory");
    wrap_image(&stub, &images.join("guest-stub.mimg"));
    wrap_image(&shim, &images.join("smmu-shim.mimg"));
    generate_config(&manifest_dir, &config_path);
}

/// Returns the stable directory where scenario tooling finds generated images.
fn images_dir(manifest_dir: &str) -> PathBuf {
    let target = env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(manifest_dir).join("../..").join("target"));
    target.join("murus-images")
}

/// Wraps a raw EL1 payload in the Murus image format.
fn wrap_image(raw: &Path, out: &Path) {
    let payload = fs::read(raw).expect("failed to read raw EL1 payload");
    let mut bytes = vec![0u8; murus_hv_core::image::IMAGE_HEADER_SIZE as usize + payload.len()];
    murus_hv_core::image::write_header(
        &mut bytes,
        murus_hv_core::image::IMAGE_KIND_BAREMETAL,
        payload.len() as u32,
        0,
        0,
        murus_hv_core::image::crc32(&payload),
    );
    bytes[murus_hv_core::image::IMAGE_HEADER_SIZE as usize..].copy_from_slice(&payload);
    fs::write(out, bytes).expect("failed to write wrapped EL1 image");
}

/// Generates the embedded configuration from the selected config.
fn generate_config(manifest_dir: &str, config: &Path) {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is not set");
    let config = if config.is_absolute() {
        config.to_path_buf()
    } else if config.starts_with("config/") {
        Path::new(manifest_dir).join(config)
    } else {
        Path::new(manifest_dir).join("../..").join(config)
    };
    let gen_dir = PathBuf::from(&out_dir).join("generated");
    let summary = murus_config::generate(&config, &gen_dir)
        .expect("failed to generate embedded guest configuration");
    // Guest images are no longer embedded in the hypervisor image, so only
    // generated inputs need to trigger a rebuild.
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

/// Builds `smmu-shim.bin` into `$OUT_DIR` (service VM EL1 shim).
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
