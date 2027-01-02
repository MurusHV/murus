// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Declarative configuration types and validator v1.
//!
//! # Behavior
//!
//! The host build tool (`murus-config`) parses a TOML configuration file,
//! resolves symbolic names to indices, validates it, and generates `'static`
//! const data built into the hypervisor image. The runtime never parses TOML or
//! DTB; it only calls [`validate`] again over the generated data and refuses to
//! boot on any error.
//!
//! All capacities are fixed constants (`MAX_*`); no allocation is used.
//!
//! # Error reporting
//!
//! [`validate`] returns a [`ConfigError`] carrying a stable [`ErrorCode`] and
//! the index of the offending entry. Boot must print the code and halt without
//! starting any VM.

use crate::image;
use crate::ipc::{IPC_MAP_BYTES, MAX_IPC_CHANNELS};
use crate::partition::Access;

/// Maximum number of VMs.
pub const MAX_VMS: usize = 8;
/// Maximum number of physical CPUs.
pub const MAX_PCPUS: usize = 4;
/// Maximum number of vCPUs per VM.
pub const MAX_VCPUS_PER_VM: usize = 4;
/// Maximum TDM slots per physical CPU.
pub const MAX_TDM_SLOTS: usize = 16;
/// Maximum interrupt routes.
pub const MAX_IRQ_ROUTES: usize = 32;
/// Maximum virtio devices.
pub const MAX_VIRTIO_DEVICES: usize = 16;
/// Offset of the service VM's read-only virtio notification alias.
///
/// The service VM maps a device page read-write at `reg_base` (backend view)
/// and read-only at `reg_base + VIRTIO_SERVICE_ALIAS_OFFSET` (notification
/// view). Writes through the alias trap to EL2 and are forwarded to the owner
/// as a virtual interrupt; writes to the canonical mapping update the page
/// directly.
///
/// # Examples
///
/// No runnable example (stage-2 layout constant); its use is covered by the
/// boot-time end-to-end test rather than a standalone doctest.
pub const VIRTIO_SERVICE_ALIAS_OFFSET: u64 = 0x0100_0000;

/// Returns the service VM notification-alias IPA for a register page.
///
/// # Examples
///
/// No runnable example (AArch64 stage-2 layout helper); the offset is
/// exercised by the boot mapping test instead.
pub const fn virtio_alias_base(reg_base: u64) -> u64 {
    reg_base + VIRTIO_SERVICE_ALIAS_OFFSET
}

/// Stage-2 access and memory-attribute policy for a virtio register page frame.
///
/// The owner frontend is read-only (every store traps); the service
/// notification alias is read-only; only the service VM's canonical backend
/// view is writable. Every virtio mapping is Device-nGnRnE (the fourth argument
/// of [`crate::stage2::Stage2Region::new`]).
///
/// # Examples
///
/// No runnable example (host unit test covered): 主机单测
/// `virtio_stage2_attributes` 覆盖 owner 只读、service 可写、alias 只读
/// 三种组合；QEMU 映射由 `tools/scenario.py` 验证。
pub const fn virtio_stage2_attributes(service: bool, alias: bool) -> (Access, bool) {
    let access = if !service {
        // The owner's register page is read-only; every store traps
        // and is forwarded through the service mailbox. Reads are direct.
        Access::ReadOnly
    } else if !alias {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    (access, true)
}
/// Maximum passthrough MMIO regions.
pub const MAX_MMIO_REGIONS: usize = 16;
/// Maximum boot groups.
pub const MAX_BOOT_GROUPS: usize = 8;
/// Maximum members per boot group.
pub const MAX_BOOT_GROUP_MEMBERS: usize = 8;
/// Maximum VM name length in bytes.
pub const MAX_NAME_LEN: usize = 32;
/// Configuration format version accepted by this validator.
pub const CONFIG_VERSION: u32 = 1;
/// Stage-2 page size in bytes.
pub const PAGE_SIZE: u64 = 4096;
/// Stage-2 2 MiB block size in bytes.
pub const BLOCK_SIZE_2M: u64 = 2 * 1024 * 1024;
/// Maximum staging source length (header plus a maximum-size payload, rounded
/// to one page).
pub const IMAGE_STAGING_MAX_LEN: u64 = image::IMAGE_MAX_PAYLOAD as u64 + PAGE_SIZE;
/// Hypervisor ELF reservation on the QEMU virt board (`[base, end)`).
pub const HYPERVISOR_ELF_BASE: u64 = 0x4008_0000;
/// Exclusive end of the hypervisor ELF reservation.
pub const HYPERVISOR_ELF_END: u64 = 0x4400_0000;
/// Base of the guest-image staging region (outside every guest partition).
pub const STAGING_REGION_BASE: u64 = HYPERVISOR_ELF_END;
/// Default distance between adjacent staging slots.
pub const STAGING_SLOT_SIZE: u64 = 0x0200_0000;
/// Default maximum bytes a staging source may hold (header plus payload).
pub const STAGING_MAX_LEN: u64 = STAGING_SLOT_SIZE;
/// EL2 per-core stack area base (`4 * 64 KiB`).
pub const EL2_STACK_BASE: u64 = 0x4EFC_0000;
/// Exclusive end of the EL2 per-core stack area.
pub const EL2_STACK_END: u64 = 0x4F00_0000;
/// Size of the locked service-VM stage-2 pool at
/// [`SMMU_STE_STAGE2_S2TTB`].
pub const LOCKED_STAGE2_SIZE: u64 = 0x1_0000;

/// Guest payload kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmKind {
    /// Bare-metal EL1 image (stub).
    BareMetal,
    /// Linux kernel image.
    Linux,
}

/// Per-VM configuration.
#[derive(Debug, Clone, Copy)]
pub struct VmConfig {
    /// Unique VM name (used as the log tag).
    pub name: &'static str,
    /// Guest payload kind.
    pub kind: VmKind,
    /// Number of vCPUs (1..=MAX_VCPUS_PER_VM).
    pub vcpus: u8,
    /// Home physical CPU (0..MAX_PCPUS-1).
    pub pcpu: u8,
    /// Safety-critical VM (1:1 bound, never part of TDM).
    pub safety: bool,
    /// Stage-2 partition base (IPA==PA), 2 MiB aligned.
    pub ram_base: u64,
    /// Stage-2 partition size, multiple of 2 MiB.
    pub ram_size: u64,
    /// Staging image source (physical base, length bound, expected kind).
    pub image: image::ImageSource,
    /// Entry point offset from the partition base.
    pub entry_offset: u64,
    /// Payload load offset from the partition base.
    pub load_offset: u64,
    /// Virtual PL011 register page base (Device-nGnRnE, read-only to guest).
    pub uart_base: u64,
    /// Virtual PL011 interrupt ID (virtual SPI).
    pub uart_irq: u32,
    /// Boot descriptor page base inside the partition.
    pub descriptor_base: u64,
    /// Boot group id this VM belongs to.
    pub boot_group: u8,
    /// Whether the partition RAM is executable.
    pub executable: bool,
    /// Build-time generated guest device tree (Linux only; empty for bare metal).
    pub dtb: &'static [u8],
}

/// Interrupt route: physical INTID delivered to a (VM, vCPU).
#[derive(Debug, Clone, Copy)]
pub struct IrqRoute {
    /// Physical INTID (SPI: 32..=1019).
    pub intid: u32,
    /// Target VM index.
    pub vm: u8,
    /// Target vCPU within the VM.
    pub vcpu: u8,
    /// Target physical CPU (derived from the binding).
    pub pcpu: u8,
    /// Level-triggered (true) or edge-triggered (false) interrupt.
    pub level: bool,
}

/// Virtio-mmio device description.
#[derive(Debug, Clone, Copy)]
pub struct VirtioDevice {
    /// Owning VM index.
    pub vm: u8,
    /// Device name (`blk`, `net`, `vsock`, ...).
    pub name: &'static str,
    /// Register page base (mapped read-only Device-nGnRnE).
    pub reg_base: u64,
    /// Register region size in bytes (multiple of 4 KiB).
    pub reg_size: u64,
    /// Virtqueue shared-memory base inside the VM partition.
    pub queue_base: u64,
    /// Virtqueue shared-memory size in bytes.
    pub queue_size: u64,
    /// Doorbell register address (inside the register region).
    pub doorbell: u64,
    /// Interrupt ID routed to the owning VM.
    pub irq: u32,
    /// Virtio-net MAC address (ignored for non-net devices).
    pub mac: [u8; 6],
}

/// Static one-way shared-memory IPC channel.
#[derive(Debug, Clone, Copy)]
pub struct IpcChannel {
    /// Channel name (diagnostics and validation).
    pub name: &'static str,
    /// Sender VM index.
    pub from: u8,
    /// Receiver VM index.
    pub to: u8,
    /// Shared region base, `IPC_MAP_BYTES` aligned and inside platform RAM.
    pub base: u64,
    /// Virtual INTID delivered to the receiver when the sender rings.
    pub irq: u32,
}

/// Default virtio-net MAC address.
pub const DEFAULT_NET_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];

/// Maximum number of host PCIe devices behind the SMMU.
pub const MAX_PCIE_DEVICES: usize = 8;
/// Size in bytes of one SMMUv3 stream table entry.
pub const SMMU_STE_SIZE: usize = 64;
/// Number of stream table entries in the static (linear) stream table.
pub const SMMU_MAX_STREAMS: usize = 64;
/// Size in bytes of the static stream table (`SMMU_MAX_STREAMS * SMMU_STE_SIZE`).
pub const SMMU_STREAM_TABLE_SIZE: usize = SMMU_MAX_STREAMS * SMMU_STE_SIZE;
/// `STRTAB_BASE_CFG.LOG2SIZE` for [`SMMU_STREAM_TABLE_SIZE`] (64 entries).
pub const SMMU_STREAM_TABLE_LOG2SIZE: u8 = 6;
/// Size of the reserved Linux DTB window at the end of a Linux partition.
///
/// Mirrors the config-tool DTB buffer size; the validator uses it to prove the
/// shim image, stream table and descriptor never overlap the DTB.
pub const GUEST_DTB_MAX_SIZE: u64 = 8192;
/// Stream table entry for a stream ID that must abort (VALID=1, CONFIG=0).
///
/// The SMMUv3 linear stream table is little-endian; word 0 bit 0 is VALID and
/// bits 1..3 are CONFIG (`0b000` = abort, `0b100` = bypass).
pub const SMMU_STE_ABORT_WORD0: u64 = 0x1;
/// Stream table entry for a bypassed stream ID (VALID=1, CONFIG=0b100).
pub const SMMU_STE_BYPASS_WORD0: u64 = 0x9;
/// Stream table entry for a stage-2 translated stream (VALID=1, CONFIG=0b110).
pub const SMMU_STE_STAGE2_WORD0: u64 = 0xD;
/// Stage-2 VTCR fields used by both the CPU and the SMMU for the locked
/// service-VM page tables (`VTCR_EL2_INIT`, 4 KiB granule, 32-bit IPA, 40-bit PA).
pub const SMMU_STE_STAGE2_VTCR: u64 = 0x23560;
/// Fixed physical address of the locked service-VM stage-2 root table.
///
/// The stream table is built at host build time, so the SMMU entry needs a
/// build-time-known page-table root. The linker places `SMMU_LOCKED_STAGE2`
/// in a dedicated 64 KiB section at this address (see the platform linker
/// script and `boot.rs`).
pub const SMMU_STE_STAGE2_S2TTB: u64 = 0x4F10_0000;

/// One host PCIe device behind the SMMUv3.
#[derive(Debug, Clone, Copy)]
pub struct PcieDevice {
    /// Device name (`blk`, `net`, `vsock`, ...).
    pub name: &'static str,
    /// PCI requester ID (bus/device/function); equals the SMMU stream ID in
    /// the QEMU `virt` topology (`iommu-map` maps RID 1:1 to SID).
    pub rid: u16,
    /// `true`: stream bypasses translation (allowed device); `false`: the
    /// stream is translated through the service VM's locked stage-2 table.
    /// Stream IDs that are not listed abort.
    pub bypass: bool,
}

/// Host PCIe root complex configuration.
#[derive(Debug, Clone, Copy)]
pub struct PcieConfig {
    /// VM that owns the host PCIe devices and sees the ECAM/MMIO windows.
    pub host_vm: u8,
    /// ECAM base physical address (host physical, may be above 4 GiB).
    pub ecam_pa: u64,
    /// ECAM base guest IPA. The stage-2 tables use a 32-bit IPA, so the host
    /// ECAM is forwarded to the owner VM at this 32-bit alias.
    pub ecam_ipa: u64,
    /// ECAM size in bytes.
    pub ecam_size: u64,
    /// 32-bit PCIe MMIO window base (identity mapped to the host VM).
    pub mmio_pa: u64,
    /// 32-bit PCIe MMIO window size in bytes.
    pub mmio_size: u64,
    /// 64-bit PCIe MMIO window base physical address (host physical).
    pub mmio64_pa: u64,
    /// 64-bit PCIe MMIO window base guest IPA (32-bit IPA alias).
    pub mmio64_ipa: u64,
    /// 64-bit PCIe MMIO window size in bytes.
    pub mmio64_size: u64,
    /// PCIe I/O port window base.
    pub io_pa: u64,
    /// PCIe I/O port window size in bytes.
    pub io_size: u64,
    /// Host PCIe devices behind the SMMU.
    pub devices: &'static [PcieDevice],
}

/// SMMUv3 program-then-lock configuration.
#[derive(Debug, Clone, Copy)]
pub struct SmmuConfig {
    /// VM whose shim programs the SMMU.
    pub owner_vm: u8,
    /// SMMUv3 MMIO base physical address.
    pub base: u64,
    /// SMMUv3 MMIO size in bytes.
    pub size: u64,
    /// Physical address of the stream table staged inside the owner partition.
    pub stream_table_base: u64,
    /// Build-time expected stream table bytes (linear, 64 entries).
    pub stream_table: &'static [u8],
    /// Expected `STRTAB_BASE_CFG.LOG2SIZE`.
    pub log2size: u8,
    /// FNV-1a 64 hash of [`Self::stream_table`].
    pub hash: u64,
    /// Build-time FNV-1a 64 hash over the stream table and every programmable
    /// audited SMMUv3 register (see [`crate::smmu::state_hash`]).
    pub state_hash: u64,
    /// Test-only SA-003-1 injection: tell the shim to corrupt one stream table
    /// entry after copying, so the EL2 audit must reject the lock. Production
    /// configurations must leave this false.
    pub inject_unauthorized: bool,
}

/// EL1 SMMU configuration shim metadata (part of the service VM image).
#[derive(Debug, Clone, Copy)]
pub struct ShimConfig {
    /// VM whose partition hosts the shim (must equal the SMMU owner).
    pub vm: u8,
    /// Staging source of the shim image (expected kind BareMetal).
    pub image: image::ImageSource,
    /// Entry offset from the partition base.
    pub entry_offset: u64,
    /// Payload load offset from the partition base.
    pub load_offset: u64,
}

/// Passthrough MMIO region mapped into a VM stage-2.
#[derive(Debug, Clone, Copy)]
pub struct MmioRange {
    /// Owning VM index.
    pub vm: u8,
    /// Region base (4 KiB aligned).
    pub base: u64,
    /// Region size (multiple of 4 KiB).
    pub size: u64,
    /// Device-nGnRnE attribute (true) or Normal (false).
    pub device: bool,
}

/// One TDM slot on a time-shared physical CPU.
#[derive(Debug, Clone, Copy)]
pub struct TdmSlot {
    /// Scheduled VM index.
    pub vm: u8,
    /// Scheduled vCPU within the VM.
    pub vcpu: u8,
    /// Static budget in microseconds.
    pub budget_us: u32,
}

/// TDM budget for one physical CPU.
#[derive(Debug, Clone, Copy)]
pub struct TdmPcpu {
    /// Physical CPU index.
    pub pcpu: u8,
    /// Period in microseconds.
    pub period_us: u32,
    /// Ordered slots.
    pub slots: &'static [TdmSlot],
}

/// Boot group (VMs launched together, ADR-010).
///
/// Configuration, validation, generation and DTB only: the runtime boot path
/// orders VMs by index and the fixed PSCI order and does not consume this
/// table to stage launches. Grouped launch remains a Phase-2 item.
#[derive(Debug, Clone, Copy)]
pub struct BootGroup {
    /// Group identifier.
    pub id: u8,
    /// Member VM indices.
    pub members: &'static [u8],
}

/// Default serial-console mux escape prefix byte (Ctrl-A).
pub const CONSOLE_ESCAPE_DEFAULT: u8 = 0x01;

/// Returns the human-readable key name of a console escape prefix byte.
///
/// `hv-core` uses this for console prompts so user-facing text always reflects
/// the configured prefix instead of a hard-coded key name.
pub const fn console_escape_name(byte: u8) -> &'static str {
    match byte {
        0x01 => "Ctrl-A",
        0x02 => "Ctrl-B",
        0x03 => "Ctrl-C",
        0x04 => "Ctrl-D",
        0x05 => "Ctrl-E",
        0x06 => "Ctrl-F",
        0x07 => "Ctrl-G",
        0x08 => "Ctrl-H",
        0x09 => "Ctrl-I",
        0x0a => "Ctrl-J",
        0x0b => "Ctrl-K",
        0x0c => "Ctrl-L",
        0x0d => "Ctrl-M",
        0x0e => "Ctrl-N",
        0x0f => "Ctrl-O",
        0x10 => "Ctrl-P",
        0x11 => "Ctrl-Q",
        0x12 => "Ctrl-R",
        0x13 => "Ctrl-S",
        0x14 => "Ctrl-T",
        0x15 => "Ctrl-U",
        0x16 => "Ctrl-V",
        0x17 => "Ctrl-W",
        0x18 => "Ctrl-X",
        0x19 => "Ctrl-Y",
        0x1a => "Ctrl-Z",
        0x1b => "ESC",
        0x1c => "Ctrl-\\",
        0x1d => "Ctrl-]",
        0x1e => "Ctrl-^",
        0x1f => "Ctrl-_",
        0x00 => "NUL",
        0x7f => "DEL",
        _ => "Ctrl-?",
    }
}

/// Complete generated configuration.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// Configuration name.
    pub name: &'static str,
    /// Configuration format version.
    pub version: u32,
    /// FNV-1a 64 hash of the normalized TOML source, printed at boot.
    pub hash: u64,
    /// Physical RAM base.
    pub ram_base: u64,
    /// Physical RAM size.
    pub ram_size: u64,
    /// Whether multi-core scheduling is enabled.
    pub smp: bool,
    /// Test-only: append the SA-004 service-halt fault-injection bootarg to
    /// Linux guests. Production configurations must leave this false.
    pub sa004_test: bool,
    /// Test-only: ask the common Linux /init to run the IPC smoke test instead
    /// of the normal role workload. Production configurations must leave this
    /// false.
    pub ipc_test: bool,
    /// Test-only: emit per-switch TDM budget/actual measurements to the
    /// serial log so the edge-overcommit report can be generated from
    /// `CNTPCT_EL0` records.
    pub tdm_measure: bool,
    /// Test-only: run the guest IRQ/SGI acceptance program
    /// (`murus.irq_test=1`). Production configurations leave this false.
    pub irq_test: bool,
    /// Test-only: run the guest FP/SIMD state acceptance program
    /// (`murus.fp_test=1`). Production configurations leave this false.
    pub fp_test: bool,
    /// Serial-console mux escape prefix byte (default Ctrl-A, 0x01).
    pub console_escape: u8,
    /// When true, Linux guests boot an interactive shell on their console for
    /// the QEMU UART1 mux (`murus.console=shell`). Production configs leave
    /// this false; it does not change the test output format.
    pub console_shell: bool,
    /// When true, the hypervisor uses a single physical UART backend for both
    /// EL2 logs and the interactive console mux (the ADR-016 target shape).
    /// Dual-UART boards keep this false.
    pub single_uart: bool,
    /// Build-time static allow-list of VM names that an external platform
    /// command may restart (ADR-018).
    ///
    /// Empty means every external restart request is rejected. EL2 never
    /// consults runtime data for this policy; it is validated here and
    /// compiled into the image. An entry must name a configured VM and must
    /// not be repeated.
    pub restart_allowlist: &'static [&'static str],
    /// VMs.
    pub vms: &'static [VmConfig],
    /// Interrupt routes.
    pub irq_routes: &'static [IrqRoute],
    /// Virtio devices.
    pub virtio: &'static [VirtioDevice],
    /// Passthrough MMIO regions.
    pub mmio: &'static [MmioRange],
    /// TDM budgets.
    pub tdm: &'static [TdmPcpu],
    /// Boot groups (configured/validated/generated, not consumed by the
    /// runtime boot path; grouped launch is Phase-2 work).
    pub boot_groups: &'static [BootGroup],
    /// Static shared-memory IPC channels.
    pub ipc: &'static [IpcChannel],
    /// Host PCIe root complex (`None` when absent).
    pub pcie: Option<&'static PcieConfig>,
    /// SMMUv3 program-then-lock configuration (`None` when absent).
    pub smmu: Option<&'static SmmuConfig>,
    /// EL1 SMMU configuration shim (`None` when absent).
    pub shim: Option<&'static ShimConfig>,
}

impl VmConfig {
    /// Returns the partition descriptor view of this VM.
    ///
    /// # Examples
    ///
    /// No runnable example: partition construction is covered by the boot
    /// integration test under QEMU.
    pub fn partition(&self) -> crate::Partition {
        crate::Partition {
            base: self.ram_base,
            size: self.ram_size,
            access: Access::ReadWrite,
            executable: self.executable,
            memattr: 0b1111,
        }
    }

    /// Returns the guest entry address (`ram_base + entry_offset`).
    ///
    /// # Examples
    ///
    /// No runnable example: used by the loader; covered by the boot integration
    /// test under QEMU.
    pub const fn entry(&self) -> u64 {
        self.ram_base + self.entry_offset
    }

    /// Returns the guest counter address (first page after the descriptor).
    ///
    /// # Examples
    ///
    /// No runnable example: used by the guest ABI and the boot test under QEMU.
    pub const fn counter_addr(&self) -> u64 {
        self.ram_base + crate::partition::GUEST_COUNTER_OFFSET
    }

    /// Returns the guest IPC region address.
    ///
    /// # Examples
    ///
    /// No runnable example: used by the guest ABI and the boot test under QEMU.
    pub const fn ipc_addr(&self) -> u64 {
        self.ram_base + crate::partition::GUEST_IPC_OFFSET
    }

    /// Returns the guest EL1 stack top address.
    ///
    /// # Examples
    ///
    /// No runnable example: used by the guest ABI and the boot test under QEMU.
    pub const fn guest_stack_addr(&self) -> u64 {
        self.ram_base + crate::partition::GUEST_STACK_OFFSET
    }
}

/// Stable validator error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Configuration format version mismatch.
    Version,
    /// VM count is zero or exceeds capacity.
    VmCount,
    /// VM name is empty or too long.
    NameLength,
    /// VM name contains characters outside `[A-Za-z0-9_-]`.
    NameChars,
    /// VM name is not unique.
    DuplicateName,
    /// vCPU count is zero or exceeds capacity.
    Vcpus,
    /// pCPU index is out of range.
    Pcpu,
    /// Partition base is not 2 MiB aligned or IPAs are unaligned.
    RamAlign,
    /// Partition size is zero / too small / not a multiple of 2 MiB.
    RamSize,
    /// Partition is not fully inside platform RAM.
    RamRange,
    /// VM partitions overlap.
    PartitionOverlap,
    /// Guest image failed format/CRC validation.
    ImageInvalid,
    /// Guest image does not fit the partition or exceeds the size limit.
    ImageTooLarge,
    /// Guest image kind does not match the VM kind.
    ImageKind,
    /// Image load/entry offset is misaligned or outside the partition.
    ImageLayout,
    /// Boot descriptor page is misaligned, outside RAM, or overlaps the image.
    Descriptor,
    /// UART page is misaligned or outside the device IPA space.
    Uart,
    /// UART page overlaps RAM, another UART, or another device.
    UartOverlap,
    /// Device region (MMIO/virtio) is misaligned or empty.
    Device,
    /// Device regions overlap each other or RAM.
    DeviceOverlap,
    /// Interrupt ID is out of the SPI range.
    IrqRange,
    /// Interrupt ID is routed twice.
    IrqDuplicate,
    /// Interrupt targets a nonexistent VM/vCPU or a mismatched pCPU.
    IrqTarget,
    /// Virtio device description is invalid.
    Virtio,
    /// Virtio device interrupt is not routed to its owning VM.
    VirtioIrq,
    /// TDM entry duplicates a pCPU or is out of range.
    TdmPcpu,
    /// TDM period is zero or exceeds the limit.
    TdmPeriod,
    /// TDM slot budget sum exceeds the period or a budget is zero.
    TdmBudget,
    /// TDM slot references a nonexistent VM/vCPU.
    TdmRef,
    /// A vCPU is scheduled in more than one slot.
    TdmDuplicateSlot,
    /// A safety VM appears in the TDM table.
    TdmSafety,
    /// TDM slots do not match the VM's vCPU set or pCPU binding.
    TdmBinding,
    /// A non-TDM VM shares its pCPU with another exclusive owner or a TDM VM.
    BindingConflict,
    /// Boot group is empty, duplicated, or has unknown members.
    BootGroup,
    /// A static table exceeds its fixed capacity.
    Capacity,
    /// Platform RAM description is invalid.
    Ram,
    /// PCIe host configuration is invalid (range, alignment, or device list).
    Pcie,
    /// PCIe/SMMU windows overlap RAM, each other, or another device.
    PcieOverlap,
    /// SMMUv3 configuration is invalid (SMMU MMIO, stream table, or hash).
    Smmu,
    /// EL1 shim configuration is invalid (image, placement, or owner).
    Shim,
    /// Static IPC channel is invalid (endpoint, name, alignment, or range).
    Ipc,
    /// An IPC channel region overlaps RAM, a device, or another channel.
    IpcOverlap,
    /// An IPC channel interrupt is out of range or conflicts with the receiver.
    IpcIrq,
    /// External-restart static allow-list entry is unknown or repeated.
    RestartAllowlist,
    /// Staging source descriptor is misaligned, empty, above the size limit,
    /// or outside platform RAM.
    Staging,
    /// Staging source overlaps a partition, reserved region, MMIO/ECAM/shared
    /// region, or another staging source.
    StagingOverlap,
}

impl ErrorCode {
    /// Returns the stable numeric code printed in boot logs.
    ///
    /// # Examples
    ///
    /// No runnable example: error codes are stable log tokens and are checked
    /// by the validator unit tests.
    pub const fn as_u16(self) -> u16 {
        match self {
            ErrorCode::Version => 0x001,
            ErrorCode::VmCount => 0x002,
            ErrorCode::NameLength => 0x003,
            ErrorCode::NameChars => 0x004,
            ErrorCode::DuplicateName => 0x005,
            ErrorCode::Vcpus => 0x006,
            ErrorCode::Pcpu => 0x007,
            ErrorCode::RamAlign => 0x008,
            ErrorCode::RamSize => 0x009,
            ErrorCode::RamRange => 0x00A,
            ErrorCode::PartitionOverlap => 0x00B,
            ErrorCode::ImageInvalid => 0x00C,
            ErrorCode::ImageTooLarge => 0x00D,
            ErrorCode::ImageKind => 0x00E,
            ErrorCode::ImageLayout => 0x00F,
            ErrorCode::Descriptor => 0x010,
            ErrorCode::Uart => 0x011,
            ErrorCode::UartOverlap => 0x012,
            ErrorCode::Device => 0x013,
            ErrorCode::DeviceOverlap => 0x014,
            ErrorCode::IrqRange => 0x015,
            ErrorCode::IrqDuplicate => 0x016,
            ErrorCode::IrqTarget => 0x017,
            ErrorCode::Virtio => 0x018,
            ErrorCode::VirtioIrq => 0x019,
            ErrorCode::TdmPcpu => 0x01A,
            ErrorCode::TdmPeriod => 0x01B,
            ErrorCode::TdmBudget => 0x01C,
            ErrorCode::TdmRef => 0x01D,
            ErrorCode::TdmDuplicateSlot => 0x01E,
            ErrorCode::TdmSafety => 0x01F,
            ErrorCode::TdmBinding => 0x020,
            ErrorCode::BindingConflict => 0x021,
            ErrorCode::BootGroup => 0x022,
            ErrorCode::Capacity => 0x023,
            ErrorCode::Ram => 0x024,
            ErrorCode::Pcie => 0x025,
            ErrorCode::PcieOverlap => 0x026,
            ErrorCode::Smmu => 0x027,
            ErrorCode::Shim => 0x028,
            ErrorCode::Ipc => 0x029,
            ErrorCode::IpcOverlap => 0x02A,
            ErrorCode::IpcIrq => 0x02B,
            ErrorCode::RestartAllowlist => 0x02C,
            ErrorCode::Staging => 0x02D,
            ErrorCode::StagingOverlap => 0x02E,
        }
    }
}

/// Validator failure: stable code plus the offending entry index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigError {
    /// Stable error code.
    pub code: ErrorCode,
    /// Index of the offending entry (0 when not applicable).
    pub index: u16,
}

const fn err(code: ErrorCode, index: usize) -> ConfigError {
    ConfigError {
        code,
        index: index as u16,
    }
}

/// Checks whether `[a, a+sa)` overlaps `[b, b+sb)`.
const fn overlaps(a: u64, sa: u64, b: u64, sb: u64) -> bool {
    let a_end = a + sa;
    let b_end = b + sb;
    a < b_end && b < a_end
}

/// Checks that `size` is a non-zero multiple of `align`.
const fn aligned_size(size: u64, align: u64) -> bool {
    size != 0 && size.is_multiple_of(align)
}

/// Checks a staging descriptor's shape and placement bounds.
fn valid_staging_descriptor(source: &image::ImageSource, ram_base: u64, ram_end: u64) -> bool {
    (source.kind == image::IMAGE_KIND_BAREMETAL || source.kind == image::IMAGE_KIND_LINUX)
        && source.base.is_multiple_of(PAGE_SIZE)
        && source.max_len.is_multiple_of(PAGE_SIZE)
        && source.max_len >= PAGE_SIZE
        && source.max_len <= IMAGE_STAGING_MAX_LEN
        && source.base >= ram_base
        && source
            .base
            .checked_add(source.max_len)
            .is_some_and(|end| end <= ram_end)
}

/// Checks a name's length and character set.
fn valid_name(name: &str) -> Result<(), ErrorCode> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(ErrorCode::NameLength);
    }
    for b in name.bytes() {
        if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err(ErrorCode::NameChars);
        }
    }
    Ok(())
}

/// Returns true when a staging source overlaps any VM partition, device,
/// shared channel, MMIO, PCIe window or SMMU region.
///
/// Staging-to-staging overlaps are checked separately because they depend on
/// the set of all sources.
fn staging_conflicts(source: &image::ImageSource, config: &Config) -> bool {
    let (base, len) = (source.base, source.max_len);
    let reserved = [
        (
            HYPERVISOR_ELF_BASE,
            HYPERVISOR_ELF_END - HYPERVISOR_ELF_BASE,
        ),
        (EL2_STACK_BASE, EL2_STACK_END - EL2_STACK_BASE),
        (SMMU_STE_STAGE2_S2TTB, LOCKED_STAGE2_SIZE),
    ];
    if reserved
        .iter()
        .any(|&(rbase, rlen)| overlaps(base, len, rbase, rlen))
    {
        return true;
    }
    for vm in config.vms {
        if overlaps(base, len, vm.ram_base, vm.ram_size)
            || overlaps(base, len, vm.uart_base, PAGE_SIZE)
        {
            return true;
        }
    }
    for dev in config.virtio {
        if overlaps(base, len, dev.reg_base, dev.reg_size)
            || overlaps(base, len, dev.queue_base, dev.queue_size)
        {
            return true;
        }
    }
    for ch in config.ipc {
        if overlaps(base, len, ch.base, IPC_MAP_BYTES as u64) {
            return true;
        }
    }
    for mmio in config.mmio {
        if overlaps(base, len, mmio.base, mmio.size) {
            return true;
        }
    }
    if let Some(pcie) = config.pcie {
        let windows = [
            (pcie.ecam_pa, pcie.ecam_size),
            (pcie.mmio_pa, pcie.mmio_size),
            (pcie.mmio64_pa, pcie.mmio64_size),
            (pcie.io_pa, pcie.io_size),
        ];
        if windows
            .iter()
            .any(|&(wbase, wsize)| overlaps(base, len, wbase, wsize))
        {
            return true;
        }
    }
    if let Some(smmu) = config.smmu {
        if overlaps(base, len, smmu.base, smmu.size)
            || overlaps(
                base,
                len,
                smmu.stream_table_base,
                SMMU_STREAM_TABLE_SIZE as u64,
            )
        {
            return true;
        }
    }
    false
}

/// Validates the generated configuration.
///
/// # Behavior
///
/// Checks all invariants required by the configuration contract: capacity
/// limits, unique names, aligned/non-overlapping partitions inside RAM, image
/// format/CRC/size, descriptor placement, non-overlapping UART and device
/// regions, interrupt routing, virtio descriptions, TDM budgets (including the
/// safety rule and per-vCPU uniqueness), and boot groups. Returns the first
/// violation with a stable code; the caller must not start any VM on error.
///
/// # Examples
///
/// No runnable example in this module (it would require a full generated
/// configuration); the validator is covered by the host unit tests and the
/// negative configuration fixtures in `crates/config-tool/tests/fixtures`.
///
/// # Panics
///
/// Does not panic for any input; indices are always bounds-checked.
pub fn validate(config: &Config) -> Result<(), ConfigError> {
    if config.version != CONFIG_VERSION {
        return Err(err(ErrorCode::Version, 0));
    }
    if !config.ram_base.is_multiple_of(PAGE_SIZE) || config.ram_size < PAGE_SIZE {
        return Err(err(ErrorCode::Ram, 0));
    }
    let Some(ram_end) = config.ram_base.checked_add(config.ram_size) else {
        return Err(err(ErrorCode::Ram, 0));
    };
    if ram_end > (1u64 << 32) {
        return Err(err(ErrorCode::Ram, 0));
    }
    let vms = config.vms;
    if vms.is_empty() || vms.len() > MAX_VMS {
        return Err(err(ErrorCode::VmCount, 0));
    }
    if config.irq_routes.len() > MAX_IRQ_ROUTES {
        return Err(err(ErrorCode::Capacity, 0));
    }
    if config.virtio.len() > MAX_VIRTIO_DEVICES {
        return Err(err(ErrorCode::Capacity, 1));
    }
    if config.ipc.len() > MAX_IPC_CHANNELS {
        return Err(err(ErrorCode::Capacity, 4));
    }
    if config.mmio.len() > MAX_MMIO_REGIONS {
        return Err(err(ErrorCode::Capacity, 2));
    }
    if config.boot_groups.len() > MAX_BOOT_GROUPS {
        return Err(err(ErrorCode::Capacity, 3));
    }

    // Per-VM checks.
    for (i, vm) in vms.iter().enumerate() {
        valid_name(vm.name).map_err(|c| err(c, i))?;
        for other in &vms[..i] {
            if other.name == vm.name {
                return Err(err(ErrorCode::DuplicateName, i));
            }
        }
        if vm.vcpus == 0 || vm.vcpus as usize > MAX_VCPUS_PER_VM {
            return Err(err(ErrorCode::Vcpus, i));
        }
        if vm.pcpu as usize >= MAX_PCPUS {
            return Err(err(ErrorCode::Pcpu, i));
        }
        if vm.ram_base % BLOCK_SIZE_2M != 0 {
            return Err(err(ErrorCode::RamAlign, i));
        }
        if vm.ram_size % BLOCK_SIZE_2M != 0 || vm.ram_size < BLOCK_SIZE_2M {
            return Err(err(ErrorCode::RamSize, i));
        }
        let Some(vm_end) = vm.ram_base.checked_add(vm.ram_size) else {
            return Err(err(ErrorCode::RamRange, i));
        };
        if vm.ram_base < config.ram_base || vm_end > ram_end {
            return Err(err(ErrorCode::RamRange, i));
        }
        for other in &vms[..i] {
            if overlaps(vm.ram_base, vm.ram_size, other.ram_base, other.ram_size) {
                return Err(err(ErrorCode::PartitionOverlap, i));
            }
        }

        // Staging image descriptor: expected kind must match the VM kind. The
        // staging bounds themselves are checked after all partitions and
        // regions are known.
        let want_kind = match vm.kind {
            VmKind::BareMetal => image::IMAGE_KIND_BAREMETAL,
            VmKind::Linux => image::IMAGE_KIND_LINUX,
        };
        if vm.image.kind != want_kind {
            return Err(err(ErrorCode::ImageKind, i));
        }
        if vm.load_offset % PAGE_SIZE != 0 || vm.entry_offset % 4 != 0 {
            return Err(err(ErrorCode::ImageLayout, i));
        }
        // Use the maximum possible payload length (staging bound minus header)
        // for the static layout checks so every valid image fits.
        let image_len = vm
            .image
            .max_len
            .saturating_sub(image::IMAGE_HEADER_SIZE as u64);
        let Some(load_end) = vm.load_offset.checked_add(image_len) else {
            return Err(err(ErrorCode::ImageTooLarge, i));
        };
        if load_end > vm.ram_size || image_len > image::IMAGE_MAX_PAYLOAD as u64 {
            return Err(err(ErrorCode::ImageTooLarge, i));
        }
        if vm.entry_offset >= vm.ram_size {
            return Err(err(ErrorCode::ImageLayout, i));
        }
        // Descriptor page inside the partition and clear of the payload.
        // Linux guests are entered with x0 = DTB and never read the Murus
        // descriptor, so they may leave descriptor_base = 0.
        if vm.kind != VmKind::Linux {
            if vm.descriptor_base % PAGE_SIZE != 0
                || vm.descriptor_base < vm.ram_base
                || vm.descriptor_base + PAGE_SIZE > vm_end
                || overlaps(
                    vm.descriptor_base,
                    PAGE_SIZE,
                    vm.ram_base + vm.load_offset,
                    image_len,
                )
            {
                return Err(err(ErrorCode::Descriptor, i));
            }
        } else if vm.descriptor_base != 0
            && (vm.descriptor_base % PAGE_SIZE != 0
                || vm.descriptor_base < vm.ram_base
                || vm.descriptor_base + PAGE_SIZE > vm_end)
        {
            return Err(err(ErrorCode::Descriptor, i));
        }
        // UART page must be 4 KiB aligned and outside RAM.
        if vm.uart_base % PAGE_SIZE != 0 || vm.uart_base < PAGE_SIZE {
            return Err(err(ErrorCode::Uart, i));
        }
        if vm.uart_base + PAGE_SIZE > (1u64 << 32) {
            return Err(err(ErrorCode::Uart, i));
        }
        if overlaps(vm.uart_base, PAGE_SIZE, config.ram_base, config.ram_size)
            || overlaps(vm.uart_base, PAGE_SIZE, vm.ram_base, vm.ram_size)
        {
            return Err(err(ErrorCode::UartOverlap, i));
        }
        for other in &vms[..i] {
            if overlaps(vm.uart_base, PAGE_SIZE, other.uart_base, PAGE_SIZE) {
                return Err(err(ErrorCode::UartOverlap, i));
            }
        }
    }

    // External-restart static allow-list: every entry names a configured VM
    // and appears at most once (ADR-018). An empty list rejects every command.
    if config.restart_allowlist.len() > MAX_VMS {
        return Err(err(ErrorCode::RestartAllowlist, 0));
    }
    for (i, &name) in config.restart_allowlist.iter().enumerate() {
        if !vms.iter().any(|vm| vm.name == name) {
            return Err(err(ErrorCode::RestartAllowlist, i));
        }
        for other in &config.restart_allowlist[..i] {
            if *other == name {
                return Err(err(ErrorCode::RestartAllowlist, i));
            }
        }
    }

    // Device regions: no overlap with platform RAM, with each VM's UART, or
    // with each other.
    for (i, dev) in config.virtio.iter().enumerate() {
        if dev.vm as usize >= vms.len() || dev.name.is_empty() {
            return Err(err(ErrorCode::Virtio, i));
        }
        let vm = &vms[dev.vm as usize];
        if dev.reg_base % PAGE_SIZE != 0
            || !aligned_size(dev.reg_size, PAGE_SIZE)
            || dev.reg_base + dev.reg_size > (1u64 << 32)
        {
            return Err(err(ErrorCode::Device, i));
        }
        if overlaps(dev.reg_base, dev.reg_size, config.ram_base, config.ram_size) {
            return Err(err(ErrorCode::DeviceOverlap, i));
        }
        for other in vms {
            if overlaps(dev.reg_base, dev.reg_size, other.uart_base, PAGE_SIZE)
                || overlaps(dev.reg_base, dev.reg_size, other.ram_base, other.ram_size)
            {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
        }
        if dev.doorbell < dev.reg_base || dev.doorbell >= dev.reg_base + dev.reg_size {
            return Err(err(ErrorCode::Virtio, i));
        }
        if dev.queue_base % PAGE_SIZE != 0
            || !aligned_size(dev.queue_size, PAGE_SIZE)
            || dev.queue_base < vm.ram_base
            || dev.queue_base + dev.queue_size > vm.ram_base + vm.ram_size
        {
            return Err(err(ErrorCode::Virtio, i));
        }
        for other in &config.virtio[..i] {
            if overlaps(dev.reg_base, dev.reg_size, other.reg_base, other.reg_size) {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
            if overlaps(
                dev.reg_base,
                dev.reg_size,
                other.queue_base,
                other.queue_size,
            ) {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
        }
        if dev.irq < 32 || dev.irq > 1019 {
            return Err(err(ErrorCode::IrqRange, i));
        }
        let routed = config
            .irq_routes
            .iter()
            .any(|r| r.intid == dev.irq && r.vm == dev.vm);
        if !routed {
            return Err(err(ErrorCode::VirtioIrq, i));
        }
    }
    // Static IPC channels: distinct endpoints, a page-aligned region in
    // platform RAM outside every VM partition and device, and a virtual IRQ
    // that cannot alias the receiver's UART or virtio interrupts.
    for (i, ch) in config.ipc.iter().enumerate() {
        if ch.name.is_empty()
            || ch.from as usize >= vms.len()
            || ch.to as usize >= vms.len()
            || ch.from == ch.to
        {
            return Err(err(ErrorCode::Ipc, i));
        }
        let base_ok = ch.base % crate::config::PAGE_SIZE == 0;
        let Some(end) = ch.base.checked_add(IPC_MAP_BYTES as u64) else {
            return Err(err(ErrorCode::Ipc, i));
        };
        if !base_ok
            || ch.base < config.ram_base
            || end > ram_end
            || ch.base % (IPC_MAP_BYTES as u64) != 0
        {
            return Err(err(ErrorCode::Ipc, i));
        }
        for vm in vms {
            if overlaps(ch.base, IPC_MAP_BYTES as u64, vm.ram_base, vm.ram_size)
                || overlaps(ch.base, IPC_MAP_BYTES as u64, vm.uart_base, PAGE_SIZE)
            {
                return Err(err(ErrorCode::IpcOverlap, i));
            }
        }
        for dev in config.virtio {
            if overlaps(ch.base, IPC_MAP_BYTES as u64, dev.reg_base, dev.reg_size)
                || overlaps(
                    ch.base,
                    IPC_MAP_BYTES as u64,
                    dev.queue_base,
                    dev.queue_size,
                )
            {
                return Err(err(ErrorCode::IpcOverlap, i));
            }
        }
        for mmio in config.mmio {
            if overlaps(ch.base, IPC_MAP_BYTES as u64, mmio.base, mmio.size) {
                return Err(err(ErrorCode::IpcOverlap, i));
            }
        }
        for other in &config.ipc[..i] {
            if overlaps(
                ch.base,
                IPC_MAP_BYTES as u64,
                other.base,
                IPC_MAP_BYTES as u64,
            ) {
                return Err(err(ErrorCode::IpcOverlap, i));
            }
        }
        if ch.irq < 32 || ch.irq > 1019 {
            return Err(err(ErrorCode::IpcIrq, i));
        }
        let receiver = &vms[ch.to as usize];
        if ch.irq == receiver.uart_irq {
            return Err(err(ErrorCode::IpcIrq, i));
        }
        for dev in config.virtio {
            if dev.vm == ch.to && dev.irq == ch.irq {
                return Err(err(ErrorCode::IpcIrq, i));
            }
        }
        for other in &config.ipc[..i] {
            if other.to == ch.to && other.irq == ch.irq {
                return Err(err(ErrorCode::IpcIrq, i));
            }
        }
    }

    for (i, r) in config.mmio.iter().enumerate() {
        if r.vm as usize >= vms.len() {
            return Err(err(ErrorCode::Device, i));
        }
        if r.base % PAGE_SIZE != 0
            || !aligned_size(r.size, PAGE_SIZE)
            || r.base + r.size > (1u64 << 32)
        {
            return Err(err(ErrorCode::Device, i));
        }
        if overlaps(r.base, r.size, config.ram_base, config.ram_size) {
            return Err(err(ErrorCode::DeviceOverlap, i));
        }
        for vm in vms {
            if overlaps(r.base, r.size, vm.ram_base, vm.ram_size)
                || overlaps(r.base, r.size, vm.uart_base, PAGE_SIZE)
            {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
        }
        for dev in config.virtio {
            if overlaps(r.base, r.size, dev.reg_base, dev.reg_size) {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
        }
        for other in &config.mmio[..i] {
            if overlaps(r.base, r.size, other.base, other.size) {
                return Err(err(ErrorCode::DeviceOverlap, i));
            }
        }
    }

    // Interrupt routes.
    for (i, r) in config.irq_routes.iter().enumerate() {
        if r.intid < 32 || r.intid > 1019 {
            return Err(err(ErrorCode::IrqRange, i));
        }
        for other in &config.irq_routes[..i] {
            if other.intid == r.intid {
                return Err(err(ErrorCode::IrqDuplicate, i));
            }
        }
        if r.vm as usize >= vms.len() {
            return Err(err(ErrorCode::IrqTarget, i));
        }
        let vm = &vms[r.vm as usize];
        if r.vcpu >= vm.vcpus || r.pcpu != vm.pcpu {
            return Err(err(ErrorCode::IrqTarget, i));
        }
    }

    // TDM table.
    if config.tdm.len() > MAX_PCPUS {
        return Err(err(ErrorCode::Capacity, 4));
    }
    // Track scheduled vCPUs per VM in one u32 (4 bits per VM, MAX_VMS <= 8)
    // and scheduled pCPUs in a u8 mask. Using scalars avoids zero-initialized
    // local arrays, which LLVM lowers to NEON stores that would trap at EL2.
    let mut scheduled: u32 = 0;
    let mut tdm_pcpus: u8 = 0;
    for (i, t) in config.tdm.iter().enumerate() {
        if t.pcpu as usize >= MAX_PCPUS {
            return Err(err(ErrorCode::TdmPcpu, i));
        }
        let pcpu_bit = 1u8 << t.pcpu;
        if tdm_pcpus & pcpu_bit != 0 {
            return Err(err(ErrorCode::TdmPcpu, i));
        }
        tdm_pcpus |= pcpu_bit;
        if t.period_us == 0 || t.period_us > 1_000_000 {
            return Err(err(ErrorCode::TdmPeriod, i));
        }
        if t.slots.len() > MAX_TDM_SLOTS {
            return Err(err(ErrorCode::Capacity, 5));
        }
        let mut sum: u64 = 0;
        let mut seen: u32 = 0;
        for (s, slot) in t.slots.iter().enumerate() {
            if slot.budget_us == 0 {
                return Err(err(ErrorCode::TdmBudget, s));
            }
            sum += slot.budget_us as u64;
            if sum > t.period_us as u64 {
                return Err(err(ErrorCode::TdmBudget, s));
            }
            if slot.vm as usize >= vms.len() {
                return Err(err(ErrorCode::TdmRef, s));
            }
            let vm = &vms[slot.vm as usize];
            if slot.vcpu >= vm.vcpus {
                return Err(err(ErrorCode::TdmRef, s));
            }
            if vm.safety {
                return Err(err(ErrorCode::TdmSafety, s));
            }
            if vm.pcpu != t.pcpu {
                return Err(err(ErrorCode::TdmBinding, s));
            }
            let bit = 1u32 << slot.vcpu;
            let shift = (slot.vm as u32) * 4;
            if seen & bit != 0 || scheduled & (bit << shift) != 0 {
                return Err(err(ErrorCode::TdmDuplicateSlot, s));
            }
            seen |= bit;
            scheduled |= bit << shift;
        }
        // Every TDM VM on this pCPU must have all vCPUs scheduled.
        for (vi, vm) in vms.iter().enumerate() {
            let sched = (scheduled >> (vi as u32 * 4)) & 0xF;
            if sched != 0 && vm.pcpu == t.pcpu {
                let all = (1u32 << vm.vcpus) - 1;
                if sched != all {
                    return Err(err(ErrorCode::TdmBinding, i));
                }
            }
        }
    }

    // Binding rules: every VM with vcpus>1 must be fully TDM-scheduled; a VM
    // with no TDM slots owns its pCPU exclusively.
    for (vi, vm) in vms.iter().enumerate() {
        let all = (1u32 << vm.vcpus) - 1;
        let sched = (scheduled >> (vi as u32 * 4)) & 0xF;
        if vm.vcpus > 1 && sched != all {
            return Err(err(ErrorCode::TdmBinding, vi));
        }
        if sched == 0 {
            for other in &vms[..vi] {
                if other.pcpu == vm.pcpu {
                    return Err(err(ErrorCode::BindingConflict, vi));
                }
            }
            for other in config.tdm {
                if other.pcpu == vm.pcpu && !other.slots.is_empty() {
                    return Err(err(ErrorCode::BindingConflict, vi));
                }
            }
        }
    }

    // ---- PCIe root complex, SMMUv3 program-then-lock, EL1 shim ----
    if config.pcie.is_some() != config.smmu.is_some()
        || config.smmu.is_some() != config.shim.is_some()
    {
        return Err(err(ErrorCode::Smmu, 0));
    }
    if let (Some(pcie), Some(smmu), Some(shim)) = (config.pcie, config.smmu, config.shim) {
        if pcie.host_vm as usize >= vms.len()
            || smmu.owner_vm as usize >= vms.len()
            || shim.vm as usize >= vms.len()
        {
            return Err(err(ErrorCode::Smmu, 0));
        }
        if pcie.host_vm != smmu.owner_vm || smmu.owner_vm != shim.vm {
            return Err(err(ErrorCode::Shim, 0));
        }
        let owner = &vms[smmu.owner_vm as usize];
        if owner.kind != VmKind::Linux {
            return Err(err(ErrorCode::Shim, 0));
        }
        if pcie.devices.len() > MAX_PCIE_DEVICES {
            return Err(err(ErrorCode::Pcie, 0));
        }

        // PCIe windows: ECAM is 64-bit, the MMIO and I/O windows stay inside
        // the 32-bit IPA space because the stage-2 tables map a 32-bit IPA.
        if pcie.ecam_pa % PAGE_SIZE != 0
            || !aligned_size(pcie.ecam_size, PAGE_SIZE)
            || pcie
                .ecam_pa
                .checked_add(pcie.ecam_size)
                .is_none_or(|end| end > (1u64 << 48))
        {
            return Err(err(ErrorCode::Pcie, 0));
        }
        if pcie.mmio_pa % PAGE_SIZE != 0
            || !aligned_size(pcie.mmio_size, PAGE_SIZE)
            || pcie
                .mmio_pa
                .checked_add(pcie.mmio_size)
                .is_none_or(|e| e > (1u64 << 32))
            || pcie.io_pa % PAGE_SIZE != 0
            || !aligned_size(pcie.io_size, PAGE_SIZE)
            || pcie
                .io_pa
                .checked_add(pcie.io_size)
                .is_none_or(|e| e > (1u64 << 32))
        {
            return Err(err(ErrorCode::Pcie, 1));
        }
        if pcie.ecam_ipa % PAGE_SIZE != 0
            || pcie
                .ecam_ipa
                .checked_add(pcie.ecam_size)
                .is_none_or(|end| end > (1u64 << 32))
        {
            return Err(err(ErrorCode::Pcie, 0));
        }
        if pcie.mmio64_pa % PAGE_SIZE != 0
            || !aligned_size(pcie.mmio64_size, PAGE_SIZE)
            || pcie
                .mmio64_pa
                .checked_add(pcie.mmio64_size)
                .is_none_or(|e| e > (1u64 << 48))
            || pcie.mmio64_ipa % PAGE_SIZE != 0
            || pcie
                .mmio64_ipa
                .checked_add(pcie.mmio64_size)
                .is_none_or(|e| e > (1u64 << 32))
        {
            return Err(err(ErrorCode::Pcie, 2));
        }
        let pcie_windows = [
            (pcie.ecam_ipa, pcie.ecam_size),
            (pcie.mmio_pa, pcie.mmio_size),
            (pcie.mmio64_ipa, pcie.mmio64_size),
            (pcie.io_pa, pcie.io_size),
        ];
        for (ri, &(base, size)) in pcie_windows.iter().enumerate() {
            if overlaps(base, size, config.ram_base, config.ram_size) {
                return Err(err(ErrorCode::PcieOverlap, ri));
            }
            for vm in vms {
                if overlaps(base, size, vm.ram_base, vm.ram_size)
                    || overlaps(base, size, vm.uart_base, PAGE_SIZE)
                {
                    return Err(err(ErrorCode::PcieOverlap, ri));
                }
            }
            for dev in config.virtio {
                if overlaps(base, size, dev.reg_base, dev.reg_size) {
                    return Err(err(ErrorCode::PcieOverlap, ri));
                }
            }
            for mmio in config.mmio {
                if overlaps(base, size, mmio.base, mmio.size) {
                    return Err(err(ErrorCode::PcieOverlap, ri));
                }
            }
            for other in &pcie_windows[..ri] {
                if overlaps(base, size, other.0, other.1) {
                    return Err(err(ErrorCode::PcieOverlap, ri));
                }
            }
        }

        // SMMUv3 MMIO window: page aligned, inside the physical address space,
        // and disjoint from every other mapped region.
        if smmu.base % PAGE_SIZE != 0
            || !aligned_size(smmu.size, PAGE_SIZE)
            || smmu
                .base
                .checked_add(smmu.size)
                .is_none_or(|end| end > (1u64 << 48))
        {
            return Err(err(ErrorCode::Smmu, 0));
        }
        if overlaps(smmu.base, smmu.size, config.ram_base, config.ram_size) {
            return Err(err(ErrorCode::Smmu, 0));
        }
        for vm in vms {
            if overlaps(smmu.base, smmu.size, vm.ram_base, vm.ram_size)
                || overlaps(smmu.base, smmu.size, vm.uart_base, PAGE_SIZE)
            {
                return Err(err(ErrorCode::Smmu, 0));
            }
        }
        for dev in config.virtio {
            if overlaps(smmu.base, smmu.size, dev.reg_base, dev.reg_size) {
                return Err(err(ErrorCode::Smmu, 0));
            }
        }
        for mmio in config.mmio {
            if overlaps(smmu.base, smmu.size, mmio.base, mmio.size) {
                return Err(err(ErrorCode::Smmu, 0));
            }
        }
        for &(base, size) in &pcie_windows {
            if overlaps(smmu.base, smmu.size, base, size) {
                return Err(err(ErrorCode::Smmu, 0));
            }
        }

        // Stream table: linear, 64 entries, hash and every entry must match
        // the static device topology.
        if crate::smmu::validate_stream_table(
            smmu.stream_table,
            smmu.log2size,
            smmu.hash,
            pcie.devices,
            u16::from(smmu.owner_vm) + 1,
        )
        .is_err()
        {
            return Err(err(ErrorCode::Smmu, 1));
        }
        // Build-time expected state hash: stream table + all programmable
        // audited registers for the configured stream-table placement.
        let expected = crate::smmu::expected_registers(smmu.stream_table_base, smmu.log2size);
        if smmu.state_hash != crate::smmu::state_hash(smmu.stream_table, &expected) {
            return Err(err(ErrorCode::Smmu, 1));
        }

        // EL1 shim staging descriptor: expected kind BareMetal. The staging
        // bounds themselves are checked in the staging-layout pass.
        if shim.image.kind != image::IMAGE_KIND_BAREMETAL {
            return Err(err(ErrorCode::Shim, 0));
        }
        if shim.load_offset % PAGE_SIZE != 0 || shim.entry_offset % 4 != 0 {
            return Err(err(ErrorCode::Shim, 0));
        }
        // Use the maximum payload length allowed by each staging source so
        // the static placement checks cover every valid image.
        let shim_len = shim
            .image
            .max_len
            .saturating_sub(image::IMAGE_HEADER_SIZE as u64);
        let Some(shim_end) = shim.load_offset.checked_add(shim_len) else {
            return Err(err(ErrorCode::Shim, 0));
        };
        if shim_end > owner.ram_size {
            return Err(err(ErrorCode::Shim, 0));
        }
        if shim.entry_offset < shim.load_offset || shim.entry_offset >= shim_end {
            return Err(err(ErrorCode::Shim, 0));
        }
        let linux_len = owner
            .image
            .max_len
            .saturating_sub(image::IMAGE_HEADER_SIZE as u64);
        let Some(linux_end) = owner.load_offset.checked_add(linux_len) else {
            return Err(err(ErrorCode::Shim, 0));
        };
        if linux_end > owner.ram_size {
            return Err(err(ErrorCode::Shim, 0));
        }
        let st_len = SMMU_STREAM_TABLE_SIZE as u64;
        let Some(st_end) = smmu.stream_table_base.checked_add(st_len) else {
            return Err(err(ErrorCode::Smmu, 1));
        };
        let Some(owner_end) = owner.ram_base.checked_add(owner.ram_size) else {
            return Err(err(ErrorCode::Smmu, 1));
        };
        if smmu.stream_table_base % PAGE_SIZE != 0
            || smmu.stream_table_base < owner.ram_base
            || st_end > owner_end
        {
            return Err(err(ErrorCode::Smmu, 1));
        }
        let desc = owner.descriptor_base;
        let desc_size = 2 * PAGE_SIZE; // shim descriptor page + staged stream-table page
        if desc == 0
            || !desc.is_multiple_of(PAGE_SIZE)
            || desc < owner.ram_base
            || desc
                .checked_add(desc_size)
                .is_none_or(|end| end > owner_end)
        {
            return Err(err(ErrorCode::Shim, 1));
        }
        let regions = [
            (owner.ram_base + shim.load_offset, shim_len),
            (owner.ram_base + owner.load_offset, linux_len),
            (smmu.stream_table_base, st_len),
            (desc, desc_size),
            (
                owner_end - GUEST_DTB_MAX_SIZE.min(owner.ram_size),
                GUEST_DTB_MAX_SIZE.min(owner.ram_size),
            ),
        ];
        for (i, &(base, size)) in regions.iter().enumerate() {
            for &(obase, osize) in &regions[..i] {
                if overlaps(base, size, obase, osize) {
                    return Err(err(ErrorCode::Shim, 1));
                }
            }
        }
    }

    // Staging sources: each descriptor is page-aligned, page-multiple, within
    // platform RAM and the maximum length, and overlaps no VM partition, UART,
    // device, shared or reserved region.
    let mut staging_sources: [(u64, u64, usize); MAX_VMS + 1] = [(0, 0, 0); MAX_VMS + 1];
    let mut staging_count = 0usize;
    for (i, vm) in vms.iter().enumerate() {
        if !valid_staging_descriptor(&vm.image, config.ram_base, ram_end) {
            return Err(err(ErrorCode::Staging, i));
        }
        staging_sources[staging_count] = (vm.image.base, vm.image.max_len, i);
        staging_count += 1;
    }
    if let Some(shim) = config.shim {
        if !valid_staging_descriptor(&shim.image, config.ram_base, ram_end) {
            return Err(err(ErrorCode::Staging, shim.vm as usize));
        }
        staging_sources[staging_count] = (shim.image.base, shim.image.max_len, shim.vm as usize);
        staging_count += 1;
    }
    for s in 0..staging_count {
        let (base, len, index) = staging_sources[s];
        let source = image::ImageSource {
            base,
            max_len: len,
            kind: image::IMAGE_KIND_BAREMETAL,
        };
        if staging_conflicts(&source, config) {
            return Err(err(ErrorCode::StagingOverlap, index));
        }
        for &(other_base, other_len, _) in &staging_sources[..s] {
            if overlaps(base, len, other_base, other_len) {
                return Err(err(ErrorCode::StagingOverlap, index));
            }
        }
    }

    // Boot groups: every VM is in exactly one group and group membership is
    // consistent with the VM's boot_group field.
    let mut seen_vm: u8 = 0;
    for (i, g) in config.boot_groups.iter().enumerate() {
        if g.members.is_empty() || g.members.len() > MAX_BOOT_GROUP_MEMBERS {
            return Err(err(ErrorCode::BootGroup, i));
        }
        for &m in g.members {
            let bit = 1u8 << m;
            if m as usize >= vms.len() || seen_vm & bit != 0 || vms[m as usize].boot_group != g.id {
                return Err(err(ErrorCode::BootGroup, i));
            }
            seen_vm |= bit;
        }
    }
    for (vi, _vm) in vms.iter().enumerate() {
        if seen_vm & (1u8 << vi) == 0 {
            return Err(err(ErrorCode::BootGroup, vi));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::virtio_stage2_attributes;
    use crate::partition::Access;

    #[test]
    fn virtio_stage2_attributes_policy() {
        assert_eq!(
            virtio_stage2_attributes(false, false),
            (Access::ReadOnly, true)
        );
        assert_eq!(
            virtio_stage2_attributes(true, true),
            (Access::ReadOnly, true)
        );
        assert_eq!(
            virtio_stage2_attributes(true, false),
            (Access::ReadWrite, true)
        );
    }
    use super::*;

    fn leak<T>(value: T) -> &'static T {
        Box::leak(Box::new(value))
    }

    fn staging(kind: u16, base: u64) -> image::ImageSource {
        image::ImageSource {
            base,
            max_len: PAGE_SIZE,
            kind,
        }
    }

    fn vm(name: &'static str, base: u64, pcpu: u8) -> VmConfig {
        VmConfig {
            name,
            kind: VmKind::BareMetal,
            vcpus: 1,
            pcpu,
            safety: true,
            ram_base: base,
            ram_size: BLOCK_SIZE_2M * 4,
            image: staging(
                image::IMAGE_KIND_BAREMETAL,
                0x4800_0000 + (pcpu as u64) * PAGE_SIZE,
            ),
            entry_offset: 0,
            load_offset: 0,
            uart_base: 0x0A00_0000 + (pcpu as u64) * PAGE_SIZE,
            uart_irq: 32 + pcpu as u32,
            descriptor_base: base + PAGE_SIZE,
            boot_group: 0,
            executable: true,
            dtb: &[],
        }
    }

    fn base_config() -> Config {
        Config {
            name: "test",
            version: CONFIG_VERSION,
            hash: 0,
            ram_base: 0x4000_0000,
            ram_size: 0x8000_0000,
            smp: false,
            sa004_test: false,
            ipc_test: false,
            tdm_measure: false,
            irq_test: false,
            fp_test: false,
            console_escape: 0x01,
            console_shell: false,
            single_uart: false,
            restart_allowlist: &[],
            vms: &[],
            irq_routes: &[],
            virtio: &[],
            ipc: &[],
            mmio: &[],
            tdm: &[],
            boot_groups: &[],
            pcie: None,
            smmu: None,
            shim: None,
        }
    }

    fn with_vms(vms: &'static [VmConfig], groups: &'static [BootGroup]) -> Config {
        Config {
            vms,
            boot_groups: groups,
            ..base_config()
        }
    }

    fn three_vms() -> &'static [VmConfig] {
        leak([
            vm("primacy", 0x5000_0000, 0),
            vm("guest1", 0x5100_0000, 1),
            vm("service", 0x5200_0000, 2),
        ])
    }

    const GROUP3: &[u8] = &[0, 1, 2];

    #[test]
    fn accepts_valid_three_vm_config() {
        let c = with_vms(
            three_vms(),
            leak([BootGroup {
                id: 0,
                members: GROUP3,
            }]),
        );
        assert_eq!(validate(&c), Ok(()));
    }

    #[test]
    fn rejects_empty_vm_list() {
        let c = base_config();
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::VmCount);
    }

    #[test]
    fn rejects_bad_version_and_ram() {
        let mut c = with_vms(
            three_vms(),
            leak([BootGroup {
                id: 0,
                members: GROUP3,
            }]),
        );
        c.version = 2;
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Version);
        let mut c = base_config();
        c.ram_size = 0;
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Ram);
    }

    #[test]
    fn rejects_image_errors_and_bad_kind() {
        let vms = leak([vm("a", 0x5000_0000, 0)]);
        let groups = leak([BootGroup {
            id: 0,
            members: &[0],
        }]);
        let bad = leak([VmConfig {
            image: staging(image::IMAGE_KIND_BAREMETAL, 0x4800_0001),
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(bad, groups)).unwrap_err().code,
            ErrorCode::Staging
        );
        let wrong = leak([VmConfig {
            kind: VmKind::Linux,
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(wrong, groups)).unwrap_err().code,
            ErrorCode::ImageKind
        );
        assert_eq!(validate(&with_vms(vms, groups)), Ok(()));
    }

    #[test]
    fn rejects_overlapping_partitions() {
        let vms = leak([vm("a", 0x5000_0000, 0), vm("b", 0x5000_0000, 1)]);
        let groups = leak([BootGroup {
            id: 0,
            members: &[0, 1],
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::PartitionOverlap
        );
    }

    #[test]
    fn rejects_out_of_ram_and_unaligned() {
        let groups = leak([BootGroup {
            id: 0,
            members: &[0],
        }]);
        let vms = leak([VmConfig {
            ram_base: 0xE000_0000,
            descriptor_base: 0xE000_1000,
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::RamRange
        );
        let vms = leak([VmConfig {
            ram_base: 0x5000_1000,
            descriptor_base: 0x5000_2000,
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::RamAlign
        );
    }

    #[test]
    fn rejects_duplicate_pcpu_binding() {
        let vms = leak([
            vm("a", 0x5000_0000, 0),
            VmConfig {
                uart_base: 0x0A00_2000,
                ..vm("b", 0x5100_0000, 0)
            },
        ]);
        let groups = leak([BootGroup {
            id: 0,
            members: &[0, 1],
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::BindingConflict
        );
    }

    #[test]
    fn validates_tdm_and_rejects_safety_or_over_budget() {
        let guest2 = VmConfig {
            vcpus: 2,
            safety: false,
            pcpu: 3,
            ram_base: 0x5200_0000,
            uart_base: 0x0A00_3000,
            descriptor_base: 0x5200_1000,
            ..vm("guest2", 0x5200_0000, 3)
        };
        let vms = leak([
            vm("primacy", 0x5000_0000, 0),
            vm("guest1", 0x5100_0000, 1),
            guest2,
        ]);
        let groups = leak([BootGroup {
            id: 0,
            members: GROUP3,
        }]);
        let slots = leak([
            TdmSlot {
                vm: 2,
                vcpu: 0,
                budget_us: 5000,
            },
            TdmSlot {
                vm: 2,
                vcpu: 1,
                budget_us: 5000,
            },
        ]);
        let tdm = leak([TdmPcpu {
            pcpu: 3,
            period_us: 10000,
            slots,
        }]);
        let c = Config {
            tdm,
            ..with_vms(vms, groups)
        };
        assert_eq!(validate(&c), Ok(()));

        // Safety VM (vm 0 on pcpu 0) in TDM.
        let bad_slots = leak([TdmSlot {
            vm: 0,
            vcpu: 0,
            budget_us: 5000,
        }]);
        let bad_tdm = leak([TdmPcpu {
            pcpu: 0,
            period_us: 10000,
            slots: bad_slots,
        }]);
        let c = Config {
            tdm: bad_tdm,
            ..with_vms(vms, groups)
        };
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::TdmSafety);

        // Budget exceeds period.
        let over_slots = leak([
            TdmSlot {
                vm: 2,
                vcpu: 0,
                budget_us: 7000,
            },
            TdmSlot {
                vm: 2,
                vcpu: 1,
                budget_us: 7000,
            },
        ]);
        let over = leak([TdmPcpu {
            pcpu: 3,
            period_us: 10000,
            slots: over_slots,
        }]);
        let c = Config {
            tdm: over,
            ..with_vms(vms, groups)
        };
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::TdmBudget);

        // TDM vCPU must all be scheduled (missing vcpu=1).
        let partial = leak([TdmSlot {
            vm: 2,
            vcpu: 0,
            budget_us: 5000,
        }]);
        let partial_tdm = leak([TdmPcpu {
            pcpu: 3,
            period_us: 10000,
            slots: partial,
        }]);
        let c = Config {
            tdm: partial_tdm,
            ..with_vms(vms, groups)
        };
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::TdmBinding);
    }

    #[test]
    fn rejects_duplicate_irq_and_uart_overlap() {
        let vms = leak([vm("a", 0x5000_0000, 0)]);
        let groups = leak([BootGroup {
            id: 0,
            members: &[0],
        }]);
        let routes = leak([
            IrqRoute {
                intid: 33,
                vm: 0,
                vcpu: 0,
                pcpu: 0,
                level: false,
            },
            IrqRoute {
                intid: 33,
                vm: 0,
                vcpu: 0,
                pcpu: 0,
                level: false,
            },
        ]);
        let c = Config {
            irq_routes: routes,
            ..with_vms(vms, groups)
        };
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::IrqDuplicate);

        let vms = leak([
            vm("a", 0x5000_0000, 0),
            VmConfig {
                uart_base: 0x0A00_0000,
                ..vm("b", 0x5100_0000, 1)
            },
        ]);
        let groups = leak([BootGroup {
            id: 0,
            members: &[0, 1],
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::UartOverlap
        );
    }

    #[test]
    fn rejects_uart_inside_ram_and_descriptor_over_image() {
        let groups = leak([BootGroup {
            id: 0,
            members: &[0],
        }]);
        let vms = leak([VmConfig {
            uart_base: 0x5000_0000,
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::UartOverlap
        );
        let vms = leak([VmConfig {
            descriptor_base: 0x5000_0000,
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(vms, groups)).unwrap_err().code,
            ErrorCode::Descriptor
        );
    }

    // ---- PCIe/SMMU validation tests ----
    const HOST_PCIE_DEVICES: &[PcieDevice] = &[
        PcieDevice {
            name: "blk",
            rid: 0x8,
            bypass: true,
        },
        PcieDevice {
            name: "net",
            rid: 0x10,
            bypass: true,
        },
        PcieDevice {
            name: "serial",
            rid: 0x18,
            bypass: true,
        },
    ];

    fn host_pcie_stream_table() -> &'static [u8] {
        let mut table = vec![0u8; SMMU_STREAM_TABLE_SIZE];
        for sid in 0..SMMU_MAX_STREAMS {
            let entry = crate::smmu::expected_entry(HOST_PCIE_DEVICES, sid, 3);
            for (word, value) in entry.iter().enumerate() {
                let start = sid * SMMU_STE_SIZE + word * 8;
                table[start..start + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        Box::leak(table.into_boxed_slice())
    }

    fn pcie_config() -> Config {
        let owner = VmConfig {
            name: "service",
            kind: VmKind::Linux,
            vcpus: 1,
            pcpu: 2,
            safety: false,
            ram_base: 0x6100_0000,
            ram_size: 0x1000_0000,
            image: staging(image::IMAGE_KIND_LINUX, 0x4800_0000 + 2 * PAGE_SIZE),
            entry_offset: 0,
            load_offset: 0,
            uart_base: 0x0A00_2000,
            uart_irq: 34,
            descriptor_base: 0x6100_6000,
            boot_group: 0,
            executable: true,
            dtb: &[],
        };
        let vms = leak([
            VmConfig {
                dtb: &[],
                ..vm("primacy", 0x5000_0000, 0)
            },
            VmConfig {
                dtb: &[],
                ..vm("guest1", 0x5100_0000, 1)
            },
            owner,
        ]);
        let table = host_pcie_stream_table();
        let pcie = leak(PcieConfig {
            host_vm: 2,
            ecam_pa: 0x40_1000_0000,
            ecam_ipa: 0xC000_0000,
            ecam_size: 0x1000_0000,
            mmio_pa: 0x1000_0000,
            mmio_size: 0x2EFF_0000,
            mmio64_pa: 0x80_0000_0000,
            mmio64_ipa: 0xE000_0000,
            mmio64_size: 0x1000_0000,
            io_pa: 0x3EFF_0000,
            io_size: 0x0001_0000,
            devices: HOST_PCIE_DEVICES,
        });
        let smmu = leak(SmmuConfig {
            owner_vm: 2,
            base: 0x0905_0000,
            size: 0x0002_0000,
            stream_table_base: 0x7000_0000,
            stream_table: table,
            log2size: SMMU_STREAM_TABLE_LOG2SIZE,
            hash: crate::smmu::fnv1a64(table),
            state_hash: crate::smmu::state_hash(
                table,
                &crate::smmu::expected_registers(0x7000_0000, SMMU_STREAM_TABLE_LOG2SIZE),
            ),
            inject_unauthorized: false,
        });
        let shim = leak(ShimConfig {
            vm: 2,
            image: staging(image::IMAGE_KIND_BAREMETAL, 0x4800_8000),
            entry_offset: 0x0800_0000,
            load_offset: 0x0800_0000,
        });
        Config {
            vms,
            boot_groups: leak([BootGroup {
                id: 0,
                members: &[0, 1, 2],
            }]),
            pcie: Some(pcie),
            smmu: Some(smmu),
            shim: Some(shim),
            ..base_config()
        }
    }

    #[test]
    fn accepts_valid_pcie_config() {
        assert_eq!(validate(&pcie_config()), Ok(()));
    }

    #[test]
    fn rejects_partial_pcie_configuration() {
        let mut c = pcie_config();
        c.shim = None;
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Smmu);
        let mut c = pcie_config();
        c.pcie = None;
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Smmu);
    }

    #[test]
    fn rejects_corrupt_stream_table_and_hash() {
        let mut c = pcie_config();
        // Bad hash (table bytes intact): the build-time expectation is the
        // authoritative record and must match.
        let bad = leak(SmmuConfig {
            hash: 0,
            ..*c.smmu.unwrap()
        });
        c.smmu = Some(bad);
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Smmu);
        // Semantically corrupted entry (extra bypass) with matching hash.
        let mut table = vec![0u8; SMMU_STREAM_TABLE_SIZE];
        for sid in 0..SMMU_MAX_STREAMS {
            let entry = crate::smmu::expected_entry(HOST_PCIE_DEVICES, sid, 3);
            for (word, value) in entry.iter().enumerate() {
                let start = sid * SMMU_STE_SIZE + word * 8;
                table[start..start + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        table[0x30 * SMMU_STE_SIZE..0x30 * SMMU_STE_SIZE + 8]
            .copy_from_slice(&SMMU_STE_BYPASS_WORD0.to_le_bytes());
        let table: &'static [u8] = leak(table.into_boxed_slice());
        let corrupt = leak(SmmuConfig {
            stream_table: table,
            hash: crate::smmu::fnv1a64(table),
            ..*c.smmu.unwrap()
        });
        let mut c = pcie_config();
        c.smmu = Some(corrupt);
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Smmu);
    }

    #[test]
    fn rejects_shim_overlap_and_bad_owner() {
        let mut c = pcie_config();
        let shim = leak(ShimConfig {
            load_offset: 0,
            entry_offset: 0,
            ..*c.shim.unwrap()
        });
        c.shim = Some(shim);
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Shim);

        // Owner must be a Linux VM.
        let mut c = pcie_config();
        let vms = leak([
            vm("primacy", 0x5000_0000, 0),
            vm("guest1", 0x5100_0000, 1),
            VmConfig {
                name: "service",
                ..vm("s", 0x6100_0000, 2)
            },
        ]);
        c.vms = vms;
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::Shim);
    }

    #[test]
    fn rejects_pcie_and_smmu_window_overlaps() {
        let mut c = pcie_config();
        let pcie = leak(PcieConfig {
            mmio_pa: 0x0905_0000,
            ..*c.pcie.unwrap()
        });
        c.pcie = Some(pcie);
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::PcieOverlap);
        let mut c = pcie_config();
        let pcie = leak(PcieConfig {
            ecam_ipa: 0x5000_0000,
            ..*c.pcie.unwrap()
        });
        c.pcie = Some(pcie);
        assert_eq!(validate(&c).unwrap_err().code, ErrorCode::PcieOverlap);
    }
    fn ipc_base(channel: IpcChannel) -> Config {
        let vms: &'static [VmConfig] =
            leak([vm("ipc-tx", 0x5000_0000, 0), vm("ipc-rx", 0x5100_0000, 1)]);
        Config {
            vms,
            boot_groups: leak([BootGroup {
                id: 0,
                members: &[0, 1],
            }]),
            ipc: leak([channel]),
            ..base_config()
        }
    }

    fn valid_ipc() -> IpcChannel {
        IpcChannel {
            name: "ping",
            from: 0,
            to: 1,
            base: 0x5400_0000,
            irq: 51,
        }
    }

    #[test]
    fn accepts_valid_ipc_channel() {
        assert_eq!(validate(&ipc_base(valid_ipc())), Ok(()));
    }

    #[test]
    fn rejects_ipc_self_channel_and_bad_owner() {
        let mut c = valid_ipc();
        c.to = 0;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::Ipc,
                index: 0
            })
        );
        let mut c = valid_ipc();
        c.from = 2;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::Ipc,
                index: 0
            })
        );
    }

    #[test]
    fn rejects_ipc_region_overlap() {
        let mut c = valid_ipc();
        c.base = 0x5100_0000;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::IpcOverlap,
                index: 0
            })
        );
        let mut c = valid_ipc();
        c.base = 0x5400_0001;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::Ipc,
                index: 0
            })
        );
    }

    #[test]
    fn rejects_ipc_irq_conflict() {
        let mut c = valid_ipc();
        c.irq = 33;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::IpcIrq,
                index: 0
            })
        );
        let mut c = valid_ipc();
        c.irq = 31;
        assert_eq!(
            validate(&ipc_base(c)),
            Err(ConfigError {
                code: ErrorCode::IpcIrq,
                index: 0
            })
        );
    }
    fn pcie_windows(ecam_pa: u64, mmio_pa: u64, mmio64_pa: u64, io_pa: u64) -> PcieConfig {
        PcieConfig {
            host_vm: 0,
            ecam_pa,
            ecam_ipa: 0xC000_0000,
            ecam_size: 0x1000,
            mmio_pa,
            mmio_size: 0x1000,
            mmio64_pa,
            mmio64_ipa: 0xE000_0000,
            mmio64_size: 0x1000,
            io_pa,
            io_size: 0x1000,
            devices: &[],
        }
    }

    #[test]
    fn staging_conflicts_cover_platform_regions() {
        let base = with_vms(
            three_vms(),
            leak([BootGroup {
                id: 0,
                members: GROUP3,
            }]),
        );
        assert!(!staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
            &base
        ));

        // VM partition.
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, 0x5000_0000),
            &base
        ));
        // Hypervisor ELF image.
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, HYPERVISOR_ELF_BASE),
            &base
        ));
        // EL2 stack.
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, EL2_STACK_BASE),
            &base
        ));
        // Locked stage-2 pool.
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, SMMU_STE_STAGE2_S2TTB),
            &base
        ));

        let mut c = base;
        c.ipc = leak([IpcChannel {
            name: "shared",
            from: 0,
            to: 1,
            base: 0xB900_0000,
            irq: 51,
        }]);
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, 0xB900_0000),
            &c
        ));

        let mut c = base;
        c.mmio = leak([MmioRange {
            vm: 0,
            base: 0x4400_0000,
            size: 0x1000,
            device: true,
        }]);
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
            &c
        ));

        for pcie in [
            pcie_windows(0x4400_0000, 0x1000_0000, 0x8000_0000_0000, 0x3EFF_0000),
            pcie_windows(0x4010_0000_0000, 0x4400_0000, 0x8000_0000_0000, 0x3EFF_0000),
            pcie_windows(0x4010_0000_0000, 0x1000_0000, 0x4400_0000, 0x3EFF_0000),
            pcie_windows(0x4010_0000_0000, 0x1000_0000, 0x8000_0000_0000, 0x4400_0000),
        ] {
            let mut c = base;
            c.pcie = Some(leak(pcie));
            assert!(staging_conflicts(
                &staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
                &c
            ));
        }

        let mut c = base;
        c.smmu = Some(leak(SmmuConfig {
            owner_vm: 0,
            base: 0x4400_0000,
            size: 0x1000,
            stream_table_base: 0x5000_0000,
            stream_table: &[],
            log2size: 0,
            hash: 0,
            state_hash: 0,
            inject_unauthorized: false,
        }));
        assert!(staging_conflicts(
            &staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
            &c
        ));
    }

    #[test]
    fn rejects_overlapping_staging_sources() {
        let vms = leak([
            VmConfig {
                image: staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
                ..vm("a", 0x5000_0000, 0)
            },
            VmConfig {
                image: staging(image::IMAGE_KIND_BAREMETAL, 0x4400_0000),
                ..vm("b", 0x5100_0000, 1)
            },
        ]);
        assert_eq!(
            validate(&with_vms(
                vms,
                leak([BootGroup {
                    id: 0,
                    members: &[0, 1],
                }])
            )),
            Err(ConfigError {
                code: ErrorCode::StagingOverlap,
                index: 1
            })
        );
    }
}
