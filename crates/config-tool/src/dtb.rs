// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Minimal flattened device-tree writer and Murus Linux guest DTB generator.
//!
//! Linux guests need a device tree describing their virtual platform. The
//! hypervisor has no heap, so this module writes the FDT directly into a
//! caller-provided buffer using a small, fixed-layout writer. The layout is:
//!
//! * header (40 bytes),
//! * memory-reservation map (one terminating entry, 16 bytes),
//! * structure block (grows from offset 56 towards `STRINGS_OFF`),
//! * strings block (fixed offset [`STRINGS_OFF`]).
//!
//! The generator is host-testable: it only depends on the configuration types.

use murus_hv_core::config::PAGE_SIZE;
use murus_hv_core::config::{virtio_alias_base, Config, VmKind};
use murus_hv_core::ipc::IPC_MAP_BYTES;

pub const GIC_DIST_BASE: u64 = 0x0800_0000;
pub const GIC_DIST_SIZE: u64 = 0x0001_0000;
pub const GIC_REDIST_BASE: u64 = 0x080a_0000;
pub const GIC_REDIST_SIZE: u64 = 0x0008_0000;

use core::mem::MaybeUninit;

/// Zero an uninitialized byte array without letting LLVM turn the store into
/// a NEON `movi`/`stp q0` pair. EL2 traps on FP/SIMD and the compiler's
/// aggregate-zeroing idiom bypasses the loop/SLP vectorizer flags.
fn zeroed_array<const N: usize>(slot: &mut MaybeUninit<[u8; N]>) -> &mut [u8; N] {
    // The builder runs on the host, not at EL2, so a plain array write is safe
    // and cannot introduce FP/SIMD into the hypervisor executable.
    slot.write([0u8; N])
}

/// Size of the FDT header.
pub const FDT_HEADER_SIZE: usize = 40;
/// Size of the terminating memory-reservation entry.
const RSVMAP_SIZE: usize = 16;
/// Offset of the structure block.
const STRUCT_OFF: usize = FDT_HEADER_SIZE + RSVMAP_SIZE;
/// Offset of the strings block.
pub const STRINGS_OFF: usize = 4096;
/// Maximum FDT size produced by this writer.
pub const FDT_MAX_SIZE: usize = 8192;

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_END: u32 = 9;

const GIC_PHANDLE: u32 = 1;
const CLOCK_PHANDLE: u32 = 2;
const UART_CLOCK_HZ: u32 = 24_000_000;
const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writer for a flattened device tree.
pub struct FdtWriter<'a> {
    buf: &'a mut [u8],
    struct_len: usize,
    strings_len: usize,
}

impl<'a> FdtWriter<'a> {
    /// Creates a writer over `buf`, which must be at least
    /// [`FDT_MAX_SIZE`] bytes long.
    pub fn new(buf: &'a mut [u8]) -> Option<Self> {
        if buf.len() < FDT_MAX_SIZE {
            return None;
        }
        for byte in buf.iter_mut() {
            *byte = 0;
        }
        Some(Self {
            buf,
            struct_len: 0,
            strings_len: 0,
        })
    }

    fn align4(value: usize) -> usize {
        (value + 3) & !3
    }

    fn struct_write_u32(&mut self, value: u32) -> bool {
        let pos = Self::align4(self.struct_len);
        if pos + 4 > STRINGS_OFF {
            return false;
        }
        for _ in self.struct_len..pos {
            self.buf[STRUCT_OFF + self.struct_len] = 0;
            self.struct_len += 1;
        }
        self.buf[STRUCT_OFF + pos..STRUCT_OFF + pos + 4].copy_from_slice(&value.to_be_bytes());
        self.struct_len = pos + 4;
        true
    }

    fn struct_write_bytes(&mut self, data: &[u8]) -> bool {
        // Byte runs are contiguous: node names must be followed immediately
        // by their NUL terminator, and string property values by their own
        // terminator, before any alignment padding is inserted.
        let pos = self.struct_len;
        if pos + data.len() > STRINGS_OFF {
            return false;
        }
        self.buf[STRUCT_OFF + pos..STRUCT_OFF + pos + data.len()].copy_from_slice(data);
        self.struct_len = pos + data.len();
        true
    }

    fn pad_struct(&mut self) {
        let aligned = Self::align4(self.struct_len);
        if aligned <= STRINGS_OFF {
            for pos in self.struct_len..aligned {
                self.buf[STRUCT_OFF + pos] = 0;
            }
            self.struct_len = aligned;
        }
    }

    /// Starts a node with the given name (`""` for the root node).
    pub fn begin_node(&mut self, name: &str) -> bool {
        if !self.struct_write_u32(FDT_BEGIN_NODE) {
            return false;
        }
        if !self.struct_write_bytes(name.as_bytes()) {
            return false;
        }
        if !self.struct_write_bytes(&[0]) {
            return false;
        }
        self.pad_struct();
        true
    }

    /// Ends the current node.
    pub fn end_node(&mut self) -> bool {
        self.struct_write_u32(FDT_END_NODE)
    }

    fn add_string(&mut self, name: &str) -> Option<u32> {
        let end = STRINGS_OFF + self.strings_len + name.len() + 1;
        if end > self.buf.len() {
            return None;
        }
        let offset = self.strings_len as u32;
        self.buf[STRINGS_OFF + self.strings_len..STRINGS_OFF + self.strings_len + name.len()]
            .copy_from_slice(name.as_bytes());
        self.strings_len += name.len();
        self.buf[STRINGS_OFF + self.strings_len] = 0;
        self.strings_len += 1;
        Some(offset)
    }

    fn begin_prop(&mut self, name: &str, len: usize) -> bool {
        let nameoff = match self.add_string(name) {
            Some(offset) => offset,
            None => return false,
        };
        if !self.struct_write_u32(FDT_PROP)
            || !self.struct_write_u32(len as u32)
            || !self.struct_write_u32(nameoff)
        {
            return false;
        }
        true
    }

    /// Adds an empty property.
    pub fn property_empty(&mut self, name: &str) -> bool {
        self.begin_prop(name, 0)
    }

    /// Adds a property with raw bytes.
    #[allow(dead_code)]
    pub fn property_bytes(&mut self, name: &str, data: &[u8]) -> bool {
        self.begin_prop(name, data.len()) && self.struct_write_bytes(data)
    }

    /// Adds a property containing a NUL-terminated string.
    pub fn property_str(&mut self, name: &str, value: &str) -> bool {
        if !self.begin_prop(name, value.len() + 1) {
            return false;
        }
        if !self.struct_write_bytes(value.as_bytes()) {
            return false;
        }
        self.struct_write_bytes(&[0])
    }

    /// Adds a single 32-bit cell property.
    pub fn property_u32(&mut self, name: &str, value: u32) -> bool {
        self.property_cells(name, &[value])
    }

    /// Adds a sequence of 32-bit cells.
    pub fn property_cells(&mut self, name: &str, cells: &[u32]) -> bool {
        if !self.begin_prop(name, cells.len() * 4) {
            return false;
        }
        for cell in cells {
            if !self.struct_write_bytes(&cell.to_be_bytes()) {
                return false;
            }
        }
        true
    }

    /// Finalizes the tree and returns its total size in bytes.
    pub fn finish(mut self) -> Option<usize> {
        if !self.struct_write_u32(FDT_END) {
            return None;
        }
        self.pad_struct();
        let totalsize = STRINGS_OFF + self.strings_len;
        if totalsize > self.buf.len() {
            return None;
        }
        let fields = [
            FDT_MAGIC,
            totalsize as u32,
            STRUCT_OFF as u32,
            STRINGS_OFF as u32,
            40,
            17,
            16,
            0,
            self.strings_len as u32,
            self.struct_len as u32,
        ];
        for (index, value) in fields.iter().enumerate() {
            let offset = index * 4;
            self.buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        }
        Some(totalsize)
    }
}

fn write_hex(bytes: &mut [u8], value: u64) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut digits_slot = MaybeUninit::<[u8; 16]>::uninit();
    let digits = zeroed_array(&mut digits_slot);
    let mut count = 0usize;
    let mut v = value;
    if v == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while v != 0 {
            digits[count] = HEX[(v & 0xf) as usize];
            count += 1;
            v >>= 4;
        }
    }
    let mut out = 0usize;
    while count > 0 {
        count -= 1;
        bytes[out] = digits[count];
        out += 1;
    }
    out
}

fn append_bytes(out: &mut [u8], len: &mut usize, bytes: &[u8]) -> bool {
    if *len + bytes.len() > out.len() {
        return false;
    }
    let mut i = 0usize;
    while i < bytes.len() {
        out[*len + i] = bytes[i];
        i += 1;
    }
    *len += bytes.len();
    true
}

fn append_hex(out: &mut [u8], len: &mut usize, value: u64) -> bool {
    let mut digits = [0u8; 16];
    let mut count = 0usize;
    let mut v = value;
    while v != 0 {
        digits[count] = HEX[(v & 0xf) as usize];
        count += 1;
        v >>= 4;
    }
    if !append_bytes(out, len, b"0x") {
        return false;
    }
    while count > 0 {
        count -= 1;
        if !append_bytes(out, len, &digits[count..count + 1]) {
            return false;
        }
    }
    true
}

fn build_node_name<'a>(
    block: &'a mut [u8; 48],
    prefix: &[u8],
    suffix: &[u8],
    value: u64,
) -> &'a [u8] {
    let mut len = 0usize;
    for &byte in prefix {
        block[len] = byte;
        len += 1;
    }
    len += write_hex(&mut block[len..], value);
    for &byte in suffix {
        block[len] = byte;
        len += 1;
    }
    &block[..len]
}

/// Builds the Linux guest device tree into `buf` and returns its size.
///
/// The caller copies the resulting bytes into guest RAM at the address passed
/// to the kernel in `x0`.
pub fn build_linux_dtb(config: &Config, index: usize, buf: &mut [u8]) -> Option<usize> {
    let vm = config.vms.get(index)?;
    if vm.kind != VmKind::Linux {
        return None;
    }
    let mut w = FdtWriter::new(buf)?;
    if !w.begin_node("") {
        return None;
    }

    w.property_u32("#address-cells", 2);
    w.property_u32("#size-cells", 2);
    w.property_str("compatible", "murus,virt");
    w.property_str("model", "Murus Virtual Machine");
    w.property_u32("murus,vm-index", index as u32);
    w.property_str("murus,vm-name", vm.name);
    w.property_u32("interrupt-parent", GIC_PHANDLE);

    if !w.begin_node("chosen") {
        return None;
    }
    let mut args_slot = MaybeUninit::<[u8; 512]>::uninit();
    let args = zeroed_array(&mut args_slot);
    let mut args_len = 0usize;
    if !append_bytes(
        args,
        &mut args_len,
        b"console=ttyAMA0,115200 earlycon rdinit=/init",
    ) {
        return None;
    }
    if config.sa004_test && !append_bytes(args, &mut args_len, b" murus.sa004_test=halt") {
        return None;
    }
    let has_ipc_endpoint = config
        .ipc
        .iter()
        .any(|ch| ch.from as usize == index || ch.to as usize == index);
    if config.ipc_test
        && has_ipc_endpoint
        && !append_bytes(args, &mut args_len, b" murus.ipc_test=1")
    {
        return None;
    }
    if config.console_shell && !append_bytes(args, &mut args_len, b" murus.console=shell") {
        return None;
    }
    if config.irq_test && !append_bytes(args, &mut args_len, b" murus.irq_test=1") {
        return None;
    }
    if config.fp_test && !append_bytes(args, &mut args_len, b" murus.fp_test=1") {
        return None;
    }
    // A guest switches to /dev/vda only when the platform supplies its own
    // role rootfs through the service VM's host block device (the PCIe blk
    // device driven by the QEMU fixture). Without that backend the
    // virtio-mmio blk device is backed by the service VM's RAM disk, which is
    // the service role's rootfs, not a guest rootfs; such guests keep running
    // from their own embedded initramfs instead of switching into another
    // role's rootfs.
    let host_guest_rootfs = config.pcie.is_some_and(|pcie| {
        pcie.devices
            .iter()
            .any(|dev| dev.name == "blk" && !dev.bypass)
    });
    if vm.name == "service" {
        if !append_bytes(args, &mut args_len, b" murus.role=service") {
            return None;
        }
        for dev in config.virtio {
            if dev.vm as usize == index {
                continue;
            }
            if !append_bytes(args, &mut args_len, b" murus.virtio=")
                || !append_hex(args, &mut args_len, dev.reg_base)
                || !append_bytes(args, &mut args_len, b" murus.virtio_notify=")
                || !append_hex(args, &mut args_len, virtio_alias_base(dev.reg_base))
            {
                return None;
            }
            let owner = config.vms.get(dev.vm as usize)?;
            if !append_bytes(args, &mut args_len, b" murus.peer_ram=")
                || !append_hex(args, &mut args_len, owner.ram_base)
                || !append_bytes(args, &mut args_len, b":")
                || !append_hex(args, &mut args_len, owner.ram_size)
            {
                return None;
            }
        }
    } else if host_guest_rootfs && !append_bytes(args, &mut args_len, b" root=/dev/vda") {
        return None;
    }
    // Phase 1 has no vGIC ITS/LPI model. Guest PCIe devices use legacy INTx
    // (SPIs 35..38); do not force pci=nomsi globally.
    w.property_str("bootargs", core::str::from_utf8(&args[..args_len]).ok()?);
    w.property_str("stdout-path", "serial0:115200n8");
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("aliases") {
        return None;
    }
    let mut path_slot = MaybeUninit::<[u8; 48]>::uninit();
    let path = zeroed_array(&mut path_slot);
    let mut len = 0usize;
    path[len] = b'/';
    len += 1;
    let mut alias_slot = MaybeUninit::<[u8; 48]>::uninit();
    let alias_block = zeroed_array(&mut alias_slot);
    let node = build_node_name(alias_block, b"pl011@", b"\0", vm.uart_base);
    for &byte in node {
        if byte != 0 {
            path[len] = byte;
            len += 1;
        }
    }
    w.property_str("serial0", core::str::from_utf8(&path[..len]).ok()?);
    if !w.end_node() {
        return None;
    }

    // /memory@<base>
    let mut name_slot = MaybeUninit::<[u8; 48]>::uninit();
    let name_block = zeroed_array(&mut name_slot);
    let name = build_node_name(name_block, b"memory@", b"\0", vm.ram_base);
    if !w.begin_node(core::str::from_utf8(&name[..name.len() - 1]).ok()?) {
        return None;
    }
    w.property_str("device_type", "memory");
    w.property_cells(
        "reg",
        &[
            (vm.ram_base >> 32) as u32,
            vm.ram_base as u32,
            (vm.ram_size >> 32) as u32,
            vm.ram_size as u32,
        ],
    );
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("cpus") {
        return None;
    }
    w.property_u32("#address-cells", 1);
    w.property_u32("#size-cells", 0);
    for vcpu in 0..vm.vcpus {
        let mut cpu_slot = MaybeUninit::<[u8; 48]>::uninit();
        let cpu_block = zeroed_array(&mut cpu_slot);
        let name = build_node_name(cpu_block, b"cpu@", b"", vcpu as u64);
        if !w.begin_node(core::str::from_utf8(&name[..name.len()]).ok()?) {
            return None;
        }
        w.property_str("device_type", "cpu");
        w.property_str("compatible", "arm,armv8");
        w.property_cells("reg", &[vcpu as u32]);
        w.property_str("enable-method", "psci");
        if !w.end_node() {
            return None;
        }
    }
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("psci") {
        return None;
    }
    w.property_str("compatible", "arm,psci-1.0");
    w.property_str("method", "hvc");
    w.property_u32("cpu_suspend", 0x8400_0001);
    w.property_u32("cpu_off", 0x8400_0002);
    w.property_u32("cpu_on", 0xc400_0003);
    w.property_u32("migrate", 0x8400_0006);
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("timer") {
        return None;
    }
    w.property_str("compatible", "arm,armv8-timer");
    w.property_empty("always-on");
    w.property_cells(
        "interrupts",
        &[
            1, 13, 0xf08, // secure physical timer
            1, 14, 0xf08, // non-secure physical timer
            1, 11, 0xf08, // virtual timer (PPI 27)
            1, 10, 0xf08, // hypervisor timer (PPI 26)
        ],
    );
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("interrupt-controller@8000000") {
        return None;
    }
    w.property_str("compatible", "arm,gic-v3");
    w.property_u32("#interrupt-cells", 3);
    w.property_empty("interrupt-controller");
    w.property_u32("phandle", GIC_PHANDLE);
    w.property_cells(
        "reg",
        &[
            (GIC_DIST_BASE >> 32) as u32,
            GIC_DIST_BASE as u32,
            (GIC_DIST_SIZE >> 32) as u32,
            GIC_DIST_SIZE as u32,
            (GIC_REDIST_BASE >> 32) as u32,
            GIC_REDIST_BASE as u32,
            (GIC_REDIST_SIZE >> 32) as u32,
            GIC_REDIST_SIZE as u32,
        ],
    );
    w.property_u32("#redistributor-regions", 1);
    // GIC maintenance interrupt: PPI 9 (INTID 25), level-triggered.
    w.property_cells("interrupts", &[1, 9, 0xf08]);
    if !w.end_node() {
        return None;
    }

    if !w.begin_node("clk24mhz") {
        return None;
    }
    w.property_str("compatible", "fixed-clock");
    w.property_u32("#clock-cells", 0);
    w.property_u32("clock-frequency", UART_CLOCK_HZ);
    w.property_str("clock-output-names", "clk24mhz");
    w.property_u32("phandle", CLOCK_PHANDLE);
    if !w.end_node() {
        return None;
    }

    let mut uart_slot = MaybeUninit::<[u8; 48]>::uninit();
    let uart_block = zeroed_array(&mut uart_slot);
    let uart_name = build_node_name(uart_block, b"pl011@", b"\0", vm.uart_base);
    let uart_name = core::str::from_utf8(&uart_name[..uart_name.len() - 1]).ok()?;
    if !w.begin_node(uart_name) {
        return None;
    }
    w.property_bytes("compatible", b"arm,pl011\0arm,primecell\0");
    // The virtual PL011's ID registers are not emulated; tell the AMBA bus the
    // standard PL011 peripheral ID so the driver binds without reading them.
    w.property_u32("arm,primecell-periphid", 0x0004_1011);
    w.property_cells(
        "reg",
        &[
            (vm.uart_base >> 32) as u32,
            vm.uart_base as u32,
            0,
            PAGE_SIZE as u32,
        ],
    );
    // DT GIC SPI specifiers are relative to INTID 32, like the virtio nodes.
    w.property_cells("interrupts", &[0, vm.uart_irq.saturating_sub(32), 4]);
    w.property_cells("clocks", &[CLOCK_PHANDLE, CLOCK_PHANDLE]);
    w.property_bytes("clock-names", b"uartclk\0apb_pclk\0");
    if !w.end_node() {
        return None;
    }

    for dev in config.virtio {
        if dev.vm as usize != index {
            continue;
        }
        let mut dev_slot = MaybeUninit::<[u8; 48]>::uninit();
        let dev_block = zeroed_array(&mut dev_slot);
        let dev_name = build_node_name(dev_block, b"virtio_mmio@", b"\0", dev.reg_base);
        let dev_name = core::str::from_utf8(&dev_name[..dev_name.len() - 1]).ok()?;
        if !w.begin_node(dev_name) {
            return None;
        }
        w.property_str("compatible", "virtio,mmio");
        w.property_cells(
            "reg",
            &[
                (dev.reg_base >> 32) as u32,
                dev.reg_base as u32,
                (dev.reg_size >> 32) as u32,
                dev.reg_size as u32,
            ],
        );
        // DT GIC SPI specifiers use the SPI index, not the INTID.
        w.property_cells("interrupts", &[0, dev.irq.saturating_sub(32), 4]);
        if !w.end_node() {
            return None;
        }
    }

    // Static IPC endpoints. A Linux guest discovers one platform device per
    // configured one-way channel endpoint. Receivers get the channel virtual
    // interrupt; senders only need the doorbell capability.
    for (ch_index, ch) in config.ipc.iter().enumerate() {
        let role = if ch.from as usize == index {
            "sender"
        } else if ch.to as usize == index {
            "receiver"
        } else {
            continue;
        };
        let mut ipc_slot = MaybeUninit::<[u8; 48]>::uninit();
        let ipc_block = zeroed_array(&mut ipc_slot);
        let ipc_name = build_node_name(ipc_block, b"ipc@", b"\0", ch.base);
        let ipc_name = core::str::from_utf8(&ipc_name[..ipc_name.len() - 1]).ok()?;
        if !w.begin_node(ipc_name) {
            return None;
        }
        w.property_str("compatible", "murus,ipc");
        w.property_cells(
            "reg",
            &[
                (ch.base >> 32) as u32,
                ch.base as u32,
                (IPC_MAP_BYTES >> 32) as u32,
                IPC_MAP_BYTES as u32,
            ],
        );
        w.property_u32("murus,channel-id", ch_index as u32);
        w.property_str("murus,role", role);
        let peer = if ch.from as usize == index {
            ch.to
        } else {
            ch.from
        };
        w.property_u32("murus,peer-vm", peer as u32);
        if role == "receiver" {
            w.property_cells("interrupts", &[0, ch.irq.saturating_sub(32), 4]);
        }
        if !w.end_node() {
            return None;
        }
    }

    // ---- PCIe root complex for the host VM ----
    //
    // Only the VM that owns the host PCIe devices sees the ECAM/MMIO windows.
    // The node deliberately has no `iommu-map`/`msi-map` and no SMMU child:
    // the guest must not be able to probe or reprogram the SMMU; DMA behind
    // the SMMU is configured once by the EL1 shim and locked by EL2.
    if let Some(pcie) = config.pcie {
        if pcie.host_vm as usize == index {
            let mut ecam_slot = MaybeUninit::<[u8; 48]>::uninit();
            let ecam_block = zeroed_array(&mut ecam_slot);
            let ecam_name = build_node_name(ecam_block, b"pcie@", b"\0", pcie.ecam_ipa);
            let ecam_name = core::str::from_utf8(&ecam_name[..ecam_name.len() - 1]).ok()?;
            if !w.begin_node(ecam_name) {
                return None;
            }
            w.property_str("compatible", "pci-host-ecam-generic");
            w.property_str("device_type", "pci");
            w.property_u32("#address-cells", 3);
            w.property_u32("#size-cells", 2);
            w.property_u32("#interrupt-cells", 1);
            w.property_cells("bus-range", &[0, 0xff]);
            w.property_u32("linux,pci-domain", 0);
            w.property_empty("dma-coherent");
            w.property_cells(
                "reg",
                &[
                    (pcie.ecam_ipa >> 32) as u32,
                    pcie.ecam_ipa as u32,
                    (pcie.ecam_size >> 32) as u32,
                    pcie.ecam_size as u32,
                ],
            );
            // The bus addresses match the QEMU `virt` PCIe host: the I/O
            // child base is 0, the 32-bit MMIO child base is the window base
            // and the 64-bit window child base is 0x80_0000_0000. The 64-bit
            // window is forwarded through a 32-bit guest IPA alias.
            // Each `ranges` entry is 7 cells: three PCI child address
            // cells (flags + mid + low), two CPU address cells and two size
            // cells. The 64-bit window's CPU address is the 32-bit guest
            // alias that stage 2 forwards to the host 64-bit window.
            let mut ranges = [0u32; 21];
            ranges[0] = 0x0100_0000;
            ranges[1] = 0;
            ranges[2] = 0;
            ranges[3] = (pcie.io_pa >> 32) as u32;
            ranges[4] = pcie.io_pa as u32;
            ranges[5] = (pcie.io_size >> 32) as u32;
            ranges[6] = pcie.io_size as u32;
            ranges[7] = 0x0200_0000;
            ranges[8] = 0;
            ranges[9] = (pcie.mmio_pa & 0xFFFF_FFFF) as u32;
            ranges[10] = (pcie.mmio_pa >> 32) as u32;
            ranges[11] = pcie.mmio_pa as u32;
            ranges[12] = (pcie.mmio_size >> 32) as u32;
            ranges[13] = pcie.mmio_size as u32;
            let mut range_cells = 14usize;
            if pcie.mmio64_size != 0 {
                ranges[14] = 0x0300_0000;
                ranges[15] = (pcie.mmio64_pa >> 32) as u32;
                ranges[16] = pcie.mmio64_pa as u32;
                ranges[17] = (pcie.mmio64_ipa >> 32) as u32;
                ranges[18] = pcie.mmio64_ipa as u32;
                ranges[19] = (pcie.mmio64_size >> 32) as u32;
                ranges[20] = pcie.mmio64_size as u32;
                range_cells = 21;
            }
            w.property_cells("ranges", &ranges[..range_cells]);
            // INTx routing: QEMU `virt` wires the four root-port INTx lines to
            // GIC SPIs 3..6 (INTIDs 35..38), rotating per root-port slot. The
            // same map is used for both the physical and virtual GIC so the
            // EL2 SPI forwarder can inject the identical INTID.
            w.property_cells("interrupt-map-mask", &[0x1800, 0, 0, 7]);
            let mut imap = [0u32; 16 * 8];
            let mut k = 0usize;
            let mut slot = 0u32;
            while slot < 4 {
                let mut pin = 1u32;
                while pin <= 4 {
                    // Child unit address (slot in bits 14:11), child interrupt.
                    imap[k] = (slot << 11) & 0x1800;
                    imap[k + 1] = 0;
                    imap[k + 2] = 0;
                    imap[k + 3] = pin;
                    // Parent: GIC phandle + SPI specifier.
                    imap[k + 4] = GIC_PHANDLE;
                    imap[k + 5] = 0;
                    imap[k + 6] = 3 + ((slot + pin - 1) & 3);
                    imap[k + 7] = 4;
                    k += 8;
                    pin += 1;
                }
                slot += 1;
            }
            w.property_cells("interrupt-map", &imap);
            if !w.end_node() {
                return None;
            }
        }
    }

    if !w.end_node() {
        return None;
    }
    let size = w.finish()?;
    Some(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use murus_hv_core::config::*;
    use murus_hv_core::image::ImageSource;

    fn test_config() -> Config {
        let image = ImageSource {
            base: 0x4400_0000,
            max_len: 0x0200_0000,
            kind: murus_hv_core::image::IMAGE_KIND_LINUX,
        };
        let vms = Box::leak(
            vec![VmConfig {
                name: "linux",
                kind: VmKind::Linux,
                vcpus: 1,
                pcpu: 0,
                safety: false,
                ram_base: 0x5100_0000,
                ram_size: 0x1000_0000,
                image,
                entry_offset: 0,
                load_offset: 0x40,
                uart_base: 0x0a00_1000,
                uart_irq: 33,
                descriptor_base: 0x5100_6000,
                boot_group: 0,
                executable: true,
                dtb: &[],
            }]
            .into_boxed_slice(),
        );
        Config {
            name: "test",
            version: CONFIG_VERSION,
            hash: 1,
            ram_base: 0x5000_0000,
            ram_size: 0x1000_0000,
            smp: true,
            sa004_test: false,
            ipc_test: false,
            tdm_measure: false,
            irq_test: false,
            fp_test: false,
            console_escape: 1,
            console_shell: false,
            single_uart: false,
            restart_allowlist: &[],
            vms,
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

    #[test]
    fn writes_valid_header_and_expected_strings() {
        let config = test_config();
        let mut buf = [0u8; FDT_MAX_SIZE];
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        assert!(size > FDT_HEADER_SIZE && size <= FDT_MAX_SIZE);
        assert_eq!(
            u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]),
            FDT_MAGIC
        );
        let total = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
        assert_eq!(total, size);
        // String table is at a fixed offset; check generated property names.
        let strings = core::str::from_utf8(&buf[STRINGS_OFF..size]).unwrap();
        assert!(strings.contains("compatible"));
        assert!(strings.contains("#interrupt-cells"));
        assert!(strings.contains("bootargs"));
    }

    #[test]
    #[ignore]
    fn dump_dtb_for_external_validation() {
        extern crate std;
        let config = test_config();
        let mut buf = [0u8; FDT_MAX_SIZE];
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        std::fs::write("/tmp/murus-fdt-test.dtb", &buf[..size]).unwrap();
    }

    #[test]
    fn emits_ipc_endpoint_node_and_bootarg() {
        let mut config = test_config();
        config.ipc_test = true;
        config.ipc = Box::leak(
            vec![IpcChannel {
                name: "self",
                from: 0,
                to: 0,
                base: 0x6000_0000,
                irq: 51,
            }]
            .into_boxed_slice(),
        );
        let mut buf = [0u8; FDT_MAX_SIZE];
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        let all = &buf[..size];
        let contains = |needle: &[u8]| all.windows(needle.len()).any(|w| w == needle);
        assert!(contains(b"ipc@60000000"));
        assert!(contains(b"murus,ipc"));
        assert!(contains(b"sender"));
        assert!(contains(b"murus.ipc_test=1"));
        let strings = core::str::from_utf8(&buf[STRINGS_OFF..size]).unwrap();
        assert!(strings.contains("murus,channel-id"));
        assert!(strings.contains("murus,role"));
        assert!(strings.contains("murus,peer-vm"));
        assert!(contains(b"murus,vm-index"));
    }

    #[test]
    fn omits_ipc_test_bootarg_without_ipc_endpoints() {
        let mut config = test_config();
        config.ipc_test = true;
        let mut buf = [0u8; FDT_MAX_SIZE];
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        let all = &buf[..size];
        let contains = |needle: &[u8]| all.windows(needle.len()).any(|w| w == needle);
        assert!(contains(b"murus,vm-index"));
        assert!(!contains(b"murus.ipc_test=1"));
    }

    #[test]
    fn emits_fp_test_bootarg() {
        let mut config = test_config();
        config.fp_test = true;
        let mut buf = [0u8; FDT_MAX_SIZE];
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        let all = &buf[..size];
        let contains = |needle: &[u8]| all.windows(needle.len()).any(|w| w == needle);
        assert!(contains(b"murus.fp_test=1"));

        config.fp_test = false;
        let size = build_linux_dtb(&config, 0, &mut buf).unwrap();
        let all = &buf[..size];
        let contains = |needle: &[u8]| all.windows(needle.len()).any(|w| w == needle);
        assert!(!contains(b"murus.fp_test=1"));
    }

    #[test]
    fn rejects_non_linux() {
        let mut config = test_config();
        let mut vm = *config.vms.first().unwrap();
        vm.kind = VmKind::BareMetal;
        let vms = Box::leak(vec![vm].into_boxed_slice());
        config.vms = vms;
        let mut buf = [0u8; FDT_MAX_SIZE];
        assert!(build_linux_dtb(&config, 0, &mut buf).is_none());
    }
}
