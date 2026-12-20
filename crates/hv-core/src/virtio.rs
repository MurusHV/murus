// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Virtual `virtio-mmio` register pages and cross-VM notification (M3).
//!
//! Every configured device owns one 4 KiB backing page. The page is mapped
//! with no direct guest access into the owning VM (every load/store traps) and
//! read-only into the service notification alias, and read-write into the
//! service VM's canonical view; guest accesses trap to EL2 and are applied to
//! or served from the page. The service VM's backend process implements
//! the virtqueue and device semantics. For the M3 Linux bring-up, the
//! hypervisor also mirrors the selected feature word and queue setup registers
//! into shadow slots so Linux can complete `virtio_mmio` probing without a
//! synchronous service-VM round trip; this is a known deviation from ADR-004
//! (see the ADR-004 implementation note). Writes to `InterruptStatus` through
//! the service alias by the service VM are forwarded to the owner as its
//! configured IRQ.

use crate::config::{Config, VmKind, MAX_VIRTIO_DEVICES, MAX_VMS};
use crate::vm::VmId;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Size of one virtio-mmio register window and its backing page.
pub const VIRTIO_REG_SIZE: u64 = 4096;

/// Magic value at register offset 0x000.
const REG_MAGIC: usize = 0x000;
/// Virtio-mmio version at offset 0x004.
const REG_VERSION: usize = 0x004;
/// Device ID at offset 0x008.
const REG_DEVICE_ID: usize = 0x008;
/// Vendor ID at offset 0x00c.
const REG_VENDOR_ID: usize = 0x00c;
/// Device features at offset 0x010.
const REG_DEVICE_FEATURES: usize = 0x010;
/// Maximum queue size at offset 0x034.
const REG_QUEUE_NUM_MAX: usize = 0x034;
/// Queue selector at offset 0x030.
const REG_QUEUE_SEL: usize = 0x030;
/// Queue size at offset 0x038.
const REG_QUEUE_NUM: usize = 0x038;
/// Queue ready at offset 0x044.
const REG_QUEUE_READY: usize = 0x044;
/// Interrupt status at offset 0x060.
const REG_INTERRUPT_STATUS: usize = 0x060;
/// Device status at offset 0x070.
const REG_STATUS: usize = 0x070;
/// Device config space starts at offset 0x100.
const REG_CONFIG: usize = 0x100;
/// Device feature word selector (0=low, 1=high).
const REG_DEVICE_FEATURES_SEL: usize = 0x014;
/// End of the standard virtio-mmio register window.
const REG_END: usize = 0x110;
/// Net feature bits advertised in the low word: MTU, MAC, link status and
/// control-MAC-address. Linux only uses the control path when a control queue
/// is offered; advertising the feature documents the stable MAC semantics.
const NET_FEATURES_LOW: u32 = (1 << 3) | (1 << 5) | (1 << 16) | (1 << 17) | (1 << 23);
/// Block feature bits required by the M3 contract: FLUSH, CONFIG_WCE,
/// DISCARD, and WRITE_ZEROS. The backend implements all four request types.
const BLK_FEATURES_LOW: u32 = (1 << 9) | (1 << 11) | (1 << 13) | (1 << 14);
/// Every v2 device advertises VIRTIO_F_VERSION_1 in the high word.
const FEATURES_HIGH: u32 = 1;
/// Queue state shadows start here; the service VM backend reads them.
const QUEUE_SLOT_BASE: usize = 0x200;
/// Stride between queue shadows (enough for num/ready/desc/avail/used).
const QUEUE_SLOT_STRIDE: usize = 0x40;
/// Low/high descriptor table address.
const REG_QUEUE_DESC_LOW: usize = 0x080;
const REG_QUEUE_DESC_HIGH: usize = 0x084;
/// Low/high available ring address.
const REG_QUEUE_DRIVER_LOW: usize = 0x090;
const REG_QUEUE_DRIVER_HIGH: usize = 0x094;
/// Low/high used ring address.
const REG_QUEUE_DEVICE_LOW: usize = 0x0A0;
const REG_QUEUE_DEVICE_HIGH: usize = 0x0A4;
/// Queue size advertised to the guest.
const QUEUE_NUM_MAX: u32 = 256;
/// Block capacity advertised through virtio-blk config space: 64 MiB.
const BLK_CAPACITY_SECTORS: u64 = (64 * 1024 * 1024) / 512;

/// One 4 KiB-backed virtio register page.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct VirtioPage([u8; VIRTIO_REG_SIZE as usize]);

/// BSS-backed register pages; indexed like `config.virtio`.
static mut VIRTIO_PAGES: [VirtioPage; MAX_VIRTIO_DEVICES] =
    [VirtioPage([0; VIRTIO_REG_SIZE as usize]); MAX_VIRTIO_DEVICES];

/// Pending virtio interrupt per VM, written by a backend VM's core and drained
/// by the owner VM's core. Zero means "none".
static VIRTIO_PENDING: [AtomicU32; MAX_VMS] = [const { AtomicU32::new(0) }; MAX_VMS];

/// Index of the service VM (Linux VM named `service`), or `MAX_VMS` when absent.
static SERVICE_VM: AtomicUsize = AtomicUsize::new(MAX_VMS);

/// Count of owner writes dropped because the service backend has halted.
static VIRTIO_DROPPED: AtomicU64 = AtomicU64::new(0);

/// Returns the physical address of device `index`'s backing page.
pub(crate) fn page_pa(index: usize) -> u64 {
    // SAFETY: `index` is validated by the configuration validator; the array
    // has `MAX_VIRTIO_DEVICES` entries.
    unsafe {
        core::ptr::addr_of!(VIRTIO_PAGES)
            .cast::<VirtioPage>()
            .add(index) as u64
    }
}

/// Returns the low/high device feature words for a configured device.
fn feature_words(name: &str) -> (u32, u32) {
    let low = match name {
        "net" => NET_FEATURES_LOW,
        "blk" => BLK_FEATURES_LOW,
        "vsock" => 0,
        _ => 0,
    };
    (low, FEATURES_HIGH)
}

/// Makes the selected feature word visible through the `DeviceFeatures`
/// register. Only the owner guest may change the selector.
fn load_features(page: *mut u8, name: &str, selected: u32) {
    let (low, high) = feature_words(name);
    let word = if selected & 1 == 0 { low } else { high };
    write_bytes(page, REG_DEVICE_FEATURES, 4, word as u64);
}

/// Returns the virtio device ID for a configured device name.
fn device_id(name: &str) -> u32 {
    match name {
        "net" => 1,
        "blk" => 2,
        "vsock" => 19,
        _ => 0,
    }
}

/// Writes `value` to `page[offset..offset+size]` as little-endian bytes.
///
/// Byte-wise volatile stores avoid both alignment requirements and any chance
/// of the compiler emitting vector instructions at EL2.
fn write_bytes(page: *mut u8, offset: usize, size: usize, mut value: u64) {
    let mut i = 0usize;
    while i < size {
        // SAFETY: the caller sized `page` and `offset + i` inside its bounds.
        unsafe { core::ptr::write_volatile(page.add(offset + i), (value & 0xff) as u8) };
        value >>= 8;
        i += 1;
    }
}

/// Clears and initializes every configured device page.
///
/// # Safety
/// Must be called once on the primary core before any VM is entered.
pub(crate) unsafe fn init(config: &Config) {
    if let Some(service) = config
        .vms
        .iter()
        .position(|vm| vm.kind == VmKind::Linux && vm.name == "service")
    {
        SERVICE_VM.store(service, Ordering::Relaxed);
    }
    for (index, dev) in config.virtio.iter().enumerate() {
        let base = page_pa(index) as *mut u8;
        let mut i = 0usize;
        while i < VIRTIO_REG_SIZE as usize {
            unsafe { core::ptr::write_volatile(base.add(i), 0) };
            i += 1;
        }
        let id = device_id(dev.name);
        write_bytes(base, REG_MAGIC, 4, 0x7472_6976);
        write_bytes(base, REG_VERSION, 4, 2);
        write_bytes(base, REG_DEVICE_ID, 4, id as u64);
        write_bytes(base, REG_VENDOR_ID, 4, 0x4D55);
        write_bytes(base, REG_DEVICE_FEATURES_SEL, 4, 0);
        load_features(base, dev.name, 0);
        write_bytes(base, REG_QUEUE_NUM_MAX, 4, QUEUE_NUM_MAX as u64);
        match dev.name {
            "blk" => write_bytes(base, REG_CONFIG, 8, BLK_CAPACITY_SECTORS),
            "net" => {
                // Configured MAC, link up, one queue pair, MTU 1500.
                let mac = (dev.mac[5] as u64) << 40
                    | (dev.mac[4] as u64) << 32
                    | (dev.mac[3] as u64) << 24
                    | (dev.mac[2] as u64) << 16
                    | (dev.mac[1] as u64) << 8
                    | dev.mac[0] as u64;
                write_bytes(base, REG_CONFIG, 6, mac);
                write_bytes(base, REG_CONFIG + 6, 2, 1); // VIRTIO_NET_S_LINK_UP
                write_bytes(base, REG_CONFIG + 8, 2, 1); // max_virtqueue_pairs
                write_bytes(base, REG_CONFIG + 10, 2, 1500);
            }
            "vsock" => write_bytes(base, REG_CONFIG, 8, 3), // guest CID
            _ => {}
        }
    }
}

/// Requests that VM `vm` receive virtio interrupt `intid` as soon as its core
/// next injects virtual interrupts.
pub(crate) fn request_irq(vm: usize, intid: u32) {
    if vm < MAX_VMS {
        VIRTIO_PENDING[vm].store(intid, Ordering::Release);
    }
}

/// Takes (and clears) a pending virtio interrupt for VM `vm`.
pub(crate) fn take_pending(vm: usize) -> u32 {
    if vm < MAX_VMS {
        VIRTIO_PENDING[vm].swap(0, Ordering::AcqRel)
    } else {
        0
    }
}

/// Number of virtqueues a device type actually uses.
fn queue_count(name: &str) -> usize {
    match name {
        "blk" => 1,
        "net" => 3,
        "vsock" => 3,
        _ => 0,
    }
}

/// Maps a standard queue register offset to its per-queue shadow offset.
fn queue_shadow_offset(offset: usize) -> Option<usize> {
    let within = match offset {
        REG_QUEUE_NUM => 0x00,
        REG_QUEUE_READY => 0x04,
        REG_QUEUE_DESC_LOW => 0x08,
        REG_QUEUE_DESC_HIGH => 0x0c,
        REG_QUEUE_DRIVER_LOW => 0x10,
        REG_QUEUE_DRIVER_HIGH => 0x14,
        REG_QUEUE_DEVICE_LOW => 0x18,
        REG_QUEUE_DEVICE_HIGH => 0x1c,
        _ => return None,
    };
    Some(within)
}

/// Reads a little-endian integer from a page without alignment assumptions.
fn read_value(page: *const u8, offset: usize, size: usize) -> u64 {
    let mut value = 0u64;
    let mut shift = 0u32;
    let mut i = 0usize;
    while i < size {
        // SAFETY: the caller sized `page` and `offset + i` inside its bounds.
        let byte = unsafe { core::ptr::read_volatile(page.add(offset + i)) } as u64;
        value |= byte << shift;
        shift += 8;
        i += 1;
    }
    value
}

/// Copies the selected queue shadow into the standard register window.
fn load_selected_queue(page: *mut u8, selected: usize, count: usize) {
    if selected >= count {
        return;
    }
    let slot = QUEUE_SLOT_BASE + selected * QUEUE_SLOT_STRIDE;
    let registers = [
        REG_QUEUE_NUM,
        REG_QUEUE_READY,
        REG_QUEUE_DESC_LOW,
        REG_QUEUE_DESC_HIGH,
        REG_QUEUE_DRIVER_LOW,
        REG_QUEUE_DRIVER_HIGH,
        REG_QUEUE_DEVICE_LOW,
        REG_QUEUE_DEVICE_HIGH,
    ];
    let mut i = 0usize;
    while i < registers.len() {
        let value = read_value(page, slot + i * 4, 4);
        write_bytes(page, registers[i], 4, value);
        i += 1;
    }
}

/// Clears all queue shadows and standard queue registers on device reset.
fn reset_queues(page: *mut u8, count: usize) {
    let mut selected = 0usize;
    while selected < count {
        let slot = QUEUE_SLOT_BASE + selected * QUEUE_SLOT_STRIDE;
        let mut field = 0usize;
        while field < 0x20 {
            write_bytes(page, slot + field, 4, 0);
            field += 4;
        }
        selected += 1;
    }
    let registers = [
        REG_QUEUE_NUM,
        REG_QUEUE_READY,
        REG_QUEUE_DESC_LOW,
        REG_QUEUE_DESC_HIGH,
        REG_QUEUE_DRIVER_LOW,
        REG_QUEUE_DRIVER_HIGH,
        REG_QUEUE_DEVICE_LOW,
        REG_QUEUE_DEVICE_HIGH,
    ];
    let mut i = 0usize;
    while i < registers.len() {
        write_bytes(page, registers[i], 4, 0);
        i += 1;
    }
}

/// Outcome of a trapped virtio register write.
enum WriteOutcome {
    /// The write was applied and the instruction should be skipped.
    Handled,
    /// The service backend acknowledged an interrupt for the owner.
    Irq(usize, u32),
    /// The writer/address/width is not authorized; the guest must fault.
    Denied,
}

/// Applies a trapped register write from `current` to its device page.
///
/// The owner guest may write the standard register window; only the service VM
/// may write `InterruptStatus` through the notification alias. Any other
/// writer, address, or width is denied and must fault in the guest rather than
/// being silently forwarded. Queue configuration is mirrored into a per-queue
/// shadow region so the backend can read every queue even after the guest
/// selects another queue.
fn apply_write(config: &Config, current: VmId, ipa: u64, size: usize, value: u64) -> WriteOutcome {
    if size == 0 || size > 8 {
        return WriteOutcome::Denied;
    }
    for (index, dev) in config.virtio.iter().enumerate() {
        let alias = crate::config::virtio_alias_base(dev.reg_base);
        let in_canonical = ipa >= dev.reg_base && ipa < dev.reg_base + dev.reg_size;
        let in_alias = ipa >= alias && ipa < alias + dev.reg_size;
        if !in_canonical && !in_alias {
            continue;
        }
        let offset = if in_canonical {
            (ipa - dev.reg_base) as usize
        } else {
            (ipa - alias) as usize
        };
        if offset + size > dev.reg_size as usize {
            return WriteOutcome::Denied;
        }
        let page = page_pa(index) as *mut u8;
        let count = queue_count(dev.name);
        let is_owner = current.index() == dev.vm as usize;
        if !is_owner {
            // Only the service VM may write the notification alias, and only
            // InterruptStatus. A write from any other VM is never forwarded.
            let service = SERVICE_VM.load(Ordering::Relaxed);
            if current.index() != service
                || !in_alias
                || offset != REG_INTERRUPT_STATUS
                || size != 4
            {
                return WriteOutcome::Denied;
            }
            let existing = read_value(page, REG_INTERRUPT_STATUS, 4);
            write_bytes(page, REG_INTERRUPT_STATUS, 4, existing | value);
            if (value & 1) != 0 {
                return WriteOutcome::Irq(dev.vm as usize, dev.irq);
            }
            return WriteOutcome::Handled;
        }
        if in_alias {
            // Owners never map the backend notification alias.
            return WriteOutcome::Denied;
        }
        let service = SERVICE_VM.load(Ordering::Relaxed);
        if is_owner
            && service < MAX_VMS
            && crate::boot::vm_is_halted(service)
            && !(offset == REG_STATUS && size == 4 && value == 0)
        {
            // Backend halted: drop the write, count it, and let the guest
            // driver time out and reset the device. Device reset (status 0)
            // remains available so recovery is possible.
            if VIRTIO_DROPPED.fetch_add(1, Ordering::Relaxed) == 0 {
                // SAFETY: `platform()` is initialized and the UART is available
                // from EL2 trap context.
                unsafe {
                    crate::boot::platform()
                        .puts("[Murus] virtio write dropped: service backend halted\n")
                };
            }
            return WriteOutcome::Handled;
        }
        if offset >= QUEUE_SLOT_BASE || offset + size > REG_END {
            return WriteOutcome::Denied;
        }
        if offset == REG_INTERRUPT_STATUS {
            // Virtio uses write-1-to-clear interrupt status.
            let existing = read_value(page, REG_INTERRUPT_STATUS, 4);
            write_bytes(page, REG_INTERRUPT_STATUS, 4, existing & !value);
            return WriteOutcome::Handled;
        }
        if offset == REG_STATUS && size == 4 && value == 0 {
            reset_queues(page, count);
            write_bytes(page, REG_DEVICE_FEATURES_SEL, 4, 0);
            load_features(page, dev.name, 0);
            write_bytes(page, REG_STATUS, 4, 0);
            return WriteOutcome::Handled;
        }
        if offset == REG_DEVICE_FEATURES_SEL && size == 4 {
            write_bytes(page, offset, size, value);
            load_features(page, dev.name, value as u32);
            return WriteOutcome::Handled;
        }
        write_bytes(page, offset, size, value);
        if offset == REG_QUEUE_SEL {
            load_selected_queue(page, (value as usize) & 0xffff, count);
        } else if let Some(shadow) = queue_shadow_offset(offset) {
            let selected = read_value(page, REG_QUEUE_SEL, 4) as usize;
            if selected < count {
                let slot = QUEUE_SLOT_BASE + selected * QUEUE_SLOT_STRIDE + shadow;
                write_bytes(page, slot, size, value);
            }
        }
        return WriteOutcome::Handled;
    }
    WriteOutcome::Denied
}

/// Reads a register from the owner VM's trapped virtio page.
///
/// Only the owner VM reaches this path (the service VM's canonical view is
/// direct-mapped and its alias is write-only for notifications). Reads are
/// limited to the standard register window; the per-queue shadow region is an
/// implementation detail and must not be read by the guest.
fn apply_read(config: &Config, current: VmId, ipa: u64, size: usize) -> Option<u64> {
    if size == 0 || size > 8 {
        return None;
    }
    for (index, dev) in config.virtio.iter().enumerate() {
        if current.index() != dev.vm as usize {
            continue;
        }
        if ipa < dev.reg_base || ipa >= dev.reg_base + dev.reg_size {
            continue;
        }
        let offset = (ipa - dev.reg_base) as usize;
        if offset + size > dev.reg_size as usize || offset >= QUEUE_SLOT_BASE {
            return None;
        }
        let page = page_pa(index) as *mut u8;
        return Some(read_value(page, offset, size));
    }
    None
}

/// Emulates a trapped access to a virtio-mmio register page.
///
/// Only single-instruction loads/stores are handled (`ESR_EL2.ISV`). Both
/// loads and stores are served by EL2; a backend VM's write of `InterruptStatus`
/// is reported to the owner through [`request_irq`].
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
pub(crate) unsafe fn emulate(
    ctx: *mut crate::vm::GuestContext,
    esr: u64,
    current: VmId,
    config: &Config,
) -> bool {
    unsafe {
        let far = crate::arch::sysregs::read_far_el2();
        let hpfar = crate::arch::sysregs::read_hpfar_el2();
        let ipa = ((hpfar & 0x0000_0FFF_FFFF_FFF0) << 8) | (far & 0xFFF);
        if (esr >> 24) & 1 == 0 {
            return false;
        }
        let size = 1usize << ((esr >> 22) & 0x3);
        let is_write = (esr >> 6) & 1 == 1;
        let srt = ((esr >> 16) & 0x1F) as usize;
        if !is_write {
            let value = match apply_read(config, current, ipa, size) {
                Some(value) => value,
                None => return false,
            };
            if srt < 31 {
                (*ctx).x[srt] = value;
            }
            (*ctx).pc = (*ctx).pc.wrapping_add(4);
            return true;
        }
        let value = if srt == 31 { 0 } else { (*ctx).x[srt] };
        match apply_write(config, current, ipa, size, value) {
            WriteOutcome::Handled => {
                (*ctx).pc = (*ctx).pc.wrapping_add(4);
                true
            }
            WriteOutcome::Irq(owner, intid) => {
                request_irq(owner, intid);
                (*ctx).pc = (*ctx).pc.wrapping_add(4);
                true
            }
            WriteOutcome::Denied => false,
        }
    }
}
