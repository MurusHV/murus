// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Declarative configuration types and validator v1 (M1).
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
/// boot-time M3 end-to-end test rather than a standalone doctest.
pub const VIRTIO_SERVICE_ALIAS_OFFSET: u64 = 0x0100_0000;

/// Returns the service VM notification-alias IPA for a register page.
///
/// # Examples
///
/// No runnable example (AArch64 stage-2 layout helper); the offset is
/// exercised by the M3 boot mapping test instead.
pub const fn virtio_alias_base(reg_base: u64) -> u64 {
    reg_base + VIRTIO_SERVICE_ALIAS_OFFSET
}

/// Stage-2 access and memory-attribute policy for a virtio register page frame.
///
/// The owner frontend and the service notification alias are read-only; only
/// the service VM's canonical backend view is writable. Every virtio mapping is
/// Device-nGnRnE (the fourth argument of [`crate::stage2::Stage2Region::new`]).
///
/// # Examples
///
/// No runnable example (host unit test covered): 主机单测
/// `virtio_stage2_attributes_are_device_and_read_only_for_frontends` 覆盖
/// frontend 只读、service 可写、alias 只读三种组合；QEMU 映射由
/// `tools/test-m3.py` 验证。
pub const fn virtio_stage2_attributes(service: bool, alias: bool) -> (Access, bool) {
    let access = if service && !alias {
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
    /// Validated image bytes (header + payload).
    pub image: &'static [u8],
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

/// Virtio-mmio device description (M3).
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
#[derive(Debug, Clone, Copy)]
pub struct BootGroup {
    /// Group identifier.
    pub id: u8,
    /// Member VM indices.
    pub members: &'static [u8],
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
    /// Whether multi-core scheduling is enabled (M2+).
    pub smp: bool,
    /// Test-only: append the SA-004 service-halt fault-injection bootarg to
    /// Linux guests. Production configurations must leave this false.
    pub sa004_test: bool,
    /// Test-only: emit per-switch TDM budget/actual measurements to the
    /// serial log so the M5 edge-overcommit report can be generated from
    /// `CNTPCT_EL0` records.
    pub tdm_measure: bool,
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
    /// Boot groups.
    pub boot_groups: &'static [BootGroup],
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

/// Validates the generated configuration.
///
/// # Behavior
///
/// Checks all invariants required by the M1 configuration contract: capacity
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

        // Image format, size, alignment, kind.
        let info = image::validate(vm.image).map_err(|_| err(ErrorCode::ImageInvalid, i))?;
        let want_kind = match vm.kind {
            VmKind::BareMetal => image::IMAGE_KIND_BAREMETAL,
            VmKind::Linux => image::IMAGE_KIND_LINUX,
        };
        if info.kind != want_kind {
            return Err(err(ErrorCode::ImageKind, i));
        }
        if vm.load_offset % PAGE_SIZE != 0 || vm.entry_offset % 4 != 0 {
            return Err(err(ErrorCode::ImageLayout, i));
        }
        let Some(load_end) = vm.load_offset.checked_add(info.payload.len() as u64) else {
            return Err(err(ErrorCode::ImageTooLarge, i));
        };
        if load_end > vm.ram_size || load_end > image::IMAGE_MAX_PAYLOAD as u64 {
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
                    info.payload.len() as u64,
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
    fn virtio_stage2_attributes_are_device_and_read_only_for_frontends() {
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

    fn valid_image() -> &'static [u8] {
        let payload = b"test-payload-bytes";
        let mut image = vec![0u8; image::IMAGE_HEADER_SIZE as usize + payload.len()];
        image::write_header(
            &mut image,
            image::IMAGE_KIND_BAREMETAL,
            payload.len() as u32,
            0,
            0,
            image::crc32(payload),
        );
        image[image::IMAGE_HEADER_SIZE as usize..].copy_from_slice(payload);
        Box::leak(image.into_boxed_slice())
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
            image: valid_image(),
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
            tdm_measure: false,
            vms: &[],
            irq_routes: &[],
            virtio: &[],
            mmio: &[],
            tdm: &[],
            boot_groups: &[],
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
            vm("instrument", 0x5000_0000, 0),
            vm("adas", 0x5100_0000, 1),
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
            image: &[],
            ..vm("a", 0x5000_0000, 0)
        }]);
        assert_eq!(
            validate(&with_vms(bad, groups)).unwrap_err().code,
            ErrorCode::ImageInvalid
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
        let android = VmConfig {
            vcpus: 2,
            safety: false,
            pcpu: 3,
            ram_base: 0x5200_0000,
            uart_base: 0x0A00_3000,
            descriptor_base: 0x5200_1000,
            ..vm("android", 0x5200_0000, 3)
        };
        let vms = leak([
            vm("instrument", 0x5000_0000, 0),
            vm("adas", 0x5100_0000, 1),
            android,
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
}
