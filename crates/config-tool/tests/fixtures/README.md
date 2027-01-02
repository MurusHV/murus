<!--
SPDX-FileCopyrightText: 2026 Murus contributors
SPDX-License-Identifier: Apache-2.0
-->

# Config validator fixtures

Each TOML file here is a complete configuration loaded through
`murus_config::load(path, Some(stub))` by
`crates/config-tool/tests/negative_fixtures.rs`. Fixtures use
`image = "guest-stub"` so the test supplies the raw guest payload.

Every invalid fixture documents the violated invariant and its expected stable
error code in its header comment. `CONFIG` errors carry a numeric validator
code (`murus_hv_core::config::ErrorCode::as_u16`); `PARSE` marks failures
during TOML parsing or symbolic name resolution, before the validator runs.

## Invalid fixtures

| Fixture | Expected code | Violated invariant |
| --- | --- | --- |
| `duplicate_vm_name.toml` | `CONFIG` 0x005 | Two VMs share the name `vm0` |
| `vcpus_over_limit.toml` | `CONFIG` 0x006 | `vcpus = 5` exceeds `MAX_VCPUS_PER_VM` (4) |
| `ram_overlap.toml` | `CONFIG` 0x00B | `vm1` and `vm0` partitions overlap |
| `image_outside_ram.toml` | `CONFIG` 0x00D | Image load offset extends past the VM partition |
| `tdm_budget_over_period.toml` | `CONFIG` 0x01C | Slot budgets sum to 12000 us > 10000 us period |
| `tdm_safety_vm.toml` | `CONFIG` 0x01F | Safety VM `vm0` appears in a TDM slot |
| `tdm_unknown_vm.toml` | `PARSE` | TDM slot references unknown VM `ghost` |
| `tdm_duplicate_vcpu.toml` | `CONFIG` 0x01E | `vm2` vCPU 0 is scheduled in two slots |
| `tdm_bad_period.toml` | `CONFIG` 0x01B | TDM period is zero |
| `mmio_bad_align.toml` | `CONFIG` 0x013 | MMIO region base is not 4 KiB aligned |
| `mmio_bad_size.toml` | `CONFIG` 0x013 | MMIO region size is not a 4 KiB multiple |
| `virtio_duplicate_region.toml` | `CONFIG` 0x014 | Two virtio devices share a register region |
| `virtio_unknown_vm.toml` | `PARSE` | Virtio device references unknown VM `ghost` |
| `virtio_irq_unrouted.toml` | `CONFIG` 0x019 | Virtio INTID 36 is not routed to its VM |
| `staging_overlap_vm.toml` | `CONFIG` 0x02E | `vm1` image staging overlaps the `vm0` partition |
| `staging_overlap_elf.toml` | `CONFIG` 0x02E | `vm0` image staging overlaps the hypervisor ELF image |
| `staging_overlap_stack.toml` | `CONFIG` 0x02E | `vm0` image staging overlaps the EL2 stack |
| `staging_overlap_locked_stage2.toml` | `CONFIG` 0x02E | `vm0` image staging overlaps the locked stage-2 pool |
| `staging_overlap_ipc.toml` | `CONFIG` 0x02E | `vm2` image staging overlaps an IPC shared region |
| `staging_overlap_pcie_ecam.toml` | `CONFIG` 0x02E | `vm0` image staging overlaps the PCIe ECAM window |

## Positive fixture

| Fixture | Expected result |
| --- | --- |
| `valid_three_vm.toml` | Accepted 3-VM boundary fixture (vm0 + vm1 + vm2) matching the crate's unit-test base |
| `valid_four_vm.toml` | Accepted 4-VM baseline fixture (primacy + service + guest1 + guest2) |
