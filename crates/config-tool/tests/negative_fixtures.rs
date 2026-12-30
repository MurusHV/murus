// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the config validator negative fixture set.
//!
//! Each fixture under `tests/fixtures/` is a complete TOML configuration. The
//! `INVALID` table below names the fixture and the stable error code it must
//! produce; the fixture itself documents the violated invariant in its header.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use murus_config::{generate, load};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "murus-config-fixture-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// (fixture, expected `Error::code`, expected `Error::numeric`).
///
/// `PARSE` is the loader's stable code for name-resolution failures that occur
/// before `murus_hv_core::config::validate` runs.
const INVALID: &[(&str, &str, Option<u16>)] = &[
    ("duplicate_vm_name.toml", "CONFIG", Some(0x005)),
    ("vcpus_over_limit.toml", "CONFIG", Some(0x006)),
    ("ram_overlap.toml", "CONFIG", Some(0x00B)),
    ("image_outside_ram.toml", "CONFIG", Some(0x00D)),
    ("tdm_budget_over_period.toml", "CONFIG", Some(0x01C)),
    ("tdm_safety_vm.toml", "CONFIG", Some(0x01F)),
    ("tdm_unknown_vm.toml", "PARSE", None),
    ("tdm_duplicate_vcpu.toml", "CONFIG", Some(0x01E)),
    ("tdm_bad_period.toml", "CONFIG", Some(0x01B)),
    ("mmio_bad_align.toml", "CONFIG", Some(0x013)),
    ("mmio_bad_size.toml", "CONFIG", Some(0x013)),
    ("virtio_duplicate_region.toml", "CONFIG", Some(0x014)),
    ("virtio_unknown_vm.toml", "PARSE", None),
    ("virtio_irq_unrouted.toml", "CONFIG", Some(0x019)),
    ("staging_overlap_vm.toml", "CONFIG", Some(0x02E)),
    ("staging_overlap_elf.toml", "CONFIG", Some(0x02E)),
    ("staging_overlap_stack.toml", "CONFIG", Some(0x02E)),
    ("staging_overlap_locked_stage2.toml", "CONFIG", Some(0x02E)),
    ("staging_overlap_ipc.toml", "CONFIG", Some(0x02E)),
    ("staging_overlap_pcie_ecam.toml", "CONFIG", Some(0x02E)),
];

#[test]
fn rejects_every_invalid_fixture() {
    let dir = temp_dir("invalid");
    for (i, &(name, code, numeric)) in INVALID.iter().enumerate() {
        let config = fixtures_dir().join(name);
        let err = load(&config).expect_err(&format!("fixture {name} should be rejected"));
        assert_eq!(err.code, code, "fixture {name}: unexpected error code");
        assert_eq!(
            err.numeric, numeric,
            "fixture {name}: unexpected numeric validator code"
        );
        match numeric {
            Some(n) => assert_eq!(
                err.code_string(),
                format!("0x{n:03X}"),
                "fixture {name}: stable printed code"
            ),
            None => assert_eq!(
                err.code_string(),
                code,
                "fixture {name}: stable printed code"
            ),
        }

        // `generate` calls `load` first; an invalid config must not produce
        // any output directory or files.
        let out = dir.join(format!("out-{i}"));
        assert!(
            generate(&config, &out).is_err(),
            "fixture {name}: generate should fail"
        );
        assert!(
            !out.exists(),
            "fixture {name}: invalid config produced output at {}",
            out.display()
        );
    }
}

#[test]
fn accepts_valid_three_vm_fixture() {
    let dir = temp_dir("valid");
    let config = fixtures_dir().join("valid_three_vm.toml");

    let loaded = load(&config).expect("valid 3-VM fixture must be accepted");
    assert_eq!(loaded.config.vms.len(), 3);
    assert_eq!(loaded.config.name, "test");
    assert_eq!(loaded.config.vms[0].name, "vm0");
    assert_eq!(loaded.config.vms[1].name, "vm1");
    assert_eq!(loaded.config.vms[2].name, "vm2");
    assert_ne!(loaded.hash, 0);

    let out = dir.join("out");
    let summary = generate(&config, &out).expect("valid fixture must generate output");
    assert_eq!(summary.vms, 3);
    assert_eq!(summary.hash, loaded.hash);
    assert!(out.join("murus_config.rs").is_file());
    let code = fs::read_to_string(out.join("murus_config.rs")).unwrap();
    assert!(code.contains("ImageSource"));
    let images = fs::read_dir(&out)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("mimg"))
        .count();
    assert_eq!(images, 0, "config generation must not emit guest images");
}

#[test]
fn accepts_valid_four_vm_fixture() {
    let dir = temp_dir("valid-four");
    let config = fixtures_dir().join("valid_four_vm.toml");

    let loaded = load(&config).expect("valid 4-VM fixture must be accepted");
    assert_eq!(loaded.config.vms.len(), 4);
    assert_eq!(loaded.config.name, "test");
    assert_eq!(loaded.config.vms[0].name, "primacy");
    assert_eq!(loaded.config.vms[1].name, "service");
    assert_eq!(loaded.config.vms[2].name, "guest1");
    assert_eq!(loaded.config.vms[3].name, "guest2");
    assert_eq!(loaded.config.vms[0].pcpu, 0);
    assert_eq!(loaded.config.vms[1].pcpu, 1);
    assert_eq!(loaded.config.vms[2].pcpu, 2);
    assert_eq!(loaded.config.vms[3].pcpu, 3);
    assert_ne!(loaded.hash, 0);

    let out = dir.join("out");
    let summary = generate(&config, &out).expect("valid 4-VM fixture must generate output");
    assert_eq!(summary.vms, 4);
    assert_eq!(summary.hash, loaded.hash);
    assert!(out.join("murus_config.rs").is_file());
}
