// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Minimal GICv3 distributor/redistributor register emulation.
//!
//! Linux probes and configures the GICv3 distributor (`GICD`) and its
//! redistributor (`GICR`) through MMIO. The hypervisor traps those windows
//! (stage-2 `Access::None`) and keeps a private register file per VM. The
//! virtual CPU interface (`ICH_LR*`) then delivers virtual interrupts; this
//! module only tracks the configuration Linux programs (enable bits, priority,
//! routing, wake state).
//!
//! The emulation is intentionally small: one redistributor, 1024 interrupt
//! IDs, no LPIs/ITS, and no extended SPIs.

/// Distributor base (GICD).
pub(crate) const GIC_DIST_BASE: u64 = 0x0800_0000;
/// Distributor size.
pub(crate) const GIC_DIST_SIZE: u64 = 0x0001_0000;
/// Redistributor base (GICR).
pub(crate) const GIC_REDIST_BASE: u64 = 0x080a_0000;
/// Size of one redistributor frame (RD_base + SGI_base).
pub(crate) const GICR_FRAME_SIZE: u64 = 0x0002_0000;
/// Redistributor region size (four frames, one per possible vCPU).
pub(crate) const GIC_REDIST_SIZE: u64 = 0x0008_0000;

use crate::config::MAX_VCPUS_PER_VM;
use crate::vgic::DEFAULT_PRIORITY;

const IRQS: usize = 1024;
const WORDS: usize = IRQS / 32;

const GICD_CTLR: u32 = 0x0000;
const GICD_TYPER: u32 = 0x0004;
const GICD_IIDR: u32 = 0x0008;
const GICD_TYPER2: u32 = 0x000c;
const GICD_STATUSR: u32 = 0x0010;
const GICD_IGROUPR: u32 = 0x0080;
const GICD_ISENABLER: u32 = 0x0100;
const GICD_ICENABLER: u32 = 0x0180;
const GICD_ISPENDR: u32 = 0x0200;
const GICD_ICPENDR: u32 = 0x0280;
const GICD_ISACTIVER: u32 = 0x0300;
const GICD_ICACTIVER: u32 = 0x0380;
const GICD_IPRIORITYR: u32 = 0x0400;
const GICD_ICFGR: u32 = 0x0c00;
const GICD_IROUTER: u32 = 0x6000;
const GICD_PIDR2: u32 = 0xffe8;

const GICR_CTLR: u32 = 0x0000;
const GICR_IIDR: u32 = 0x0004;
const GICR_TYPER: u32 = 0x0008;
const GICR_WAKER: u32 = 0x0014;
const GICR_PROPBASER: u32 = 0x0070;
const GICR_PENDBASER: u32 = 0x0078;
const GICR_PIDR2: u32 = 0xffe8;

const SGI_BASE: u32 = 0x1_0000;
const GICR_IGROUPR0: u32 = SGI_BASE + 0x0080;
const GICR_ISENABLER0: u32 = SGI_BASE + 0x0100;
const GICR_ICENABLER0: u32 = SGI_BASE + 0x0180;
const GICR_ISPENDR0: u32 = SGI_BASE + 0x0200;
const GICR_ICPENDR0: u32 = SGI_BASE + 0x0280;
const GICR_ISACTIVER0: u32 = SGI_BASE + 0x0300;
const GICR_ICACTIVER0: u32 = SGI_BASE + 0x0380;
const GICR_IPRIORITYR0: u32 = SGI_BASE + 0x0400;
const GICR_ICFGR0: u32 = SGI_BASE + 0x0c00;

const GIC_PIDR2_ARCH_GICV3: u32 = 0x30;
const GICR_TYPER_LAST: u64 = 1 << 4;

/// One redistributor frame (CPU-local SGI/PPI state).
#[derive(Clone, Copy)]
struct Redist {
    ctlr: u32,
    waker: u32,
    group: u32,
    enable: u32,
    pending: u32,
    active: u32,
    priority: [u8; 256],
    config: [u32; 4],
}

impl Redist {
    const fn new() -> Self {
        Self {
            ctlr: 0,
            waker: 2,
            group: 0,
            enable: 0,
            pending: 0,
            active: 0,
            priority: [DEFAULT_PRIORITY; 256],
            config: [0; 4],
        }
    }
}

/// Per-VM emulated distributor/redistributor state.
pub(crate) struct GicState {
    dist_ctlr: u32,
    dist_group: [u32; WORDS],
    dist_enable: [u32; WORDS],
    dist_pending: [u32; WORDS],
    dist_active: [u32; WORDS],
    dist_priority: [u8; IRQS],
    dist_config: [u32; 64],
    dist_route: [u64; IRQS],

    redist: [Redist; MAX_VCPUS_PER_VM],
    redist_count: u8,
}

impl GicState {
    /// Creates reset-state emulation (distributor off, redistributor asleep).
    pub(crate) const fn new() -> Self {
        Self {
            dist_ctlr: 0,
            dist_group: [0; WORDS],
            dist_enable: [0; WORDS],
            dist_pending: [0; WORDS],
            dist_active: [0; WORDS],
            dist_priority: [DEFAULT_PRIORITY; IRQS],
            dist_config: [0; 64],
            dist_route: [0; IRQS],
            redist: [Redist::new(); MAX_VCPUS_PER_VM],
            redist_count: 1,
        }
    }

    /// Resets this VM's emulated GIC state.
    /// Resets this VM's GIC state with `vcpus` redistributor frames.
    #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
    pub(crate) fn reset_with_vcpus(&mut self, vcpus: u8) {
        *self = Self::new();
        self.redist_count = vcpus.clamp(1, MAX_VCPUS_PER_VM as u8);
    }

    fn read_bytes(bytes: &[u8], offset: usize) -> u32 {
        let mut value = 0u32;
        for i in 0..4 {
            if offset + i < bytes.len() {
                value |= (bytes[offset + i] as u32) << (8 * i);
            }
        }
        value
    }

    fn write_bytes(bytes: &mut [u8], offset: usize, value: u32) {
        for i in 0..4 {
            if offset + i < bytes.len() {
                let byte = (value >> (8 * i)) as u8;
                if i < 4 {
                    bytes[offset + i] = byte;
                }
            }
        }
    }

    fn read_dist_word(&self, offset: u64) -> u32 {
        let off = offset as u32;
        if off < GICD_IGROUPR || off >= GICD_IROUTER + (IRQS as u32) * 8 {
            // ID registers and control/type registers.
            return match off {
                GICD_CTLR => self.dist_ctlr | (1 << 6), // DS=1: single security state
                GICD_TYPER => 0x0048_0000 | 0x1f | (((self.redist_count as u32) - 1) << 5),
                GICD_IIDR => 0,
                GICD_TYPER2 => 0,
                GICD_STATUSR => 0,
                GICD_PIDR2 => GIC_PIDR2_ARCH_GICV3,
                0xffd0..=0xffff => 0,
                _ => 0,
            };
        }
        if off < GICD_ISENABLER {
            return self.dist_group[((off - GICD_IGROUPR) / 4) as usize % WORDS];
        }
        if off < GICD_ICENABLER {
            return self.dist_enable[((off - GICD_ISENABLER) / 4) as usize % WORDS];
        }
        if off < GICD_ISPENDR {
            return self.dist_enable[((off - GICD_ICENABLER) / 4) as usize % WORDS];
        }
        if off < GICD_ICPENDR {
            return self.dist_pending[((off - GICD_ISPENDR) / 4) as usize % WORDS];
        }
        if off < GICD_ISACTIVER {
            return self.dist_pending[((off - GICD_ICPENDR) / 4) as usize % WORDS];
        }
        if off < GICD_ICACTIVER {
            return self.dist_active[((off - GICD_ISACTIVER) / 4) as usize % WORDS];
        }
        if off < GICD_IPRIORITYR {
            return self.dist_active[((off - GICD_ICACTIVER) / 4) as usize % WORDS];
        }
        if off < GICD_IPRIORITYR + IRQS as u32 {
            return Self::read_bytes(&self.dist_priority, (off - GICD_IPRIORITYR) as usize);
        }
        if off < GICD_ICFGR {
            return 0; // ITARGETSR/ICFGR2 etc. are RAZ/WI on GICv3
        }
        if off < GICD_ICFGR + 0x100 {
            return self.dist_config[((off - GICD_ICFGR) / 4) as usize % 64];
        }
        if off >= GICD_IROUTER {
            let index = ((off - GICD_IROUTER) / 8) as usize % IRQS;
            let route = self.dist_route[index];
            if (off - GICD_IROUTER).is_multiple_of(8) {
                return route as u32;
            }
            return (route >> 32) as u32;
        }
        0
    }

    fn write_dist_word(&mut self, offset: u64, value: u32) {
        let off = offset as u32;
        if off < GICD_IGROUPR || off >= GICD_IROUTER + (IRQS as u32) * 8 {
            match off {
                GICD_CTLR => self.dist_ctlr = value & !(1 << 31),
                GICD_IIDR | GICD_TYPER | GICD_TYPER2 | GICD_STATUSR | GICD_PIDR2 => {}
                _ => {}
            }
            return;
        }
        if off < GICD_ISENABLER {
            let i = ((off - GICD_IGROUPR) / 4) as usize % WORDS;
            self.dist_group[i] = value;
        } else if off < GICD_ICENABLER {
            let i = ((off - GICD_ISENABLER) / 4) as usize % WORDS;
            self.dist_enable[i] |= value;
        } else if off < GICD_ISPENDR {
            let i = ((off - GICD_ICENABLER) / 4) as usize % WORDS;
            self.dist_enable[i] &= !value;
        } else if off < GICD_ICPENDR {
            let i = ((off - GICD_ISPENDR) / 4) as usize % WORDS;
            self.dist_pending[i] |= value;
        } else if off < GICD_ISACTIVER {
            let i = ((off - GICD_ICPENDR) / 4) as usize % WORDS;
            self.dist_pending[i] &= !value;
        } else if off < GICD_ICACTIVER {
            let i = ((off - GICD_ISACTIVER) / 4) as usize % WORDS;
            self.dist_active[i] |= value;
        } else if off < GICD_IPRIORITYR {
            let i = ((off - GICD_ICACTIVER) / 4) as usize % WORDS;
            self.dist_active[i] &= !value;
        } else if off < GICD_IPRIORITYR + IRQS as u32 {
            Self::write_bytes(
                &mut self.dist_priority,
                (off - GICD_IPRIORITYR) as usize,
                value,
            );
        } else if off < GICD_ICFGR {
            // RAZ/WI
        } else if off < GICD_ICFGR + 0x100 {
            let i = ((off - GICD_ICFGR) / 4) as usize % 64;
            self.dist_config[i] = value;
        } else if off >= GICD_IROUTER {
            let index = ((off - GICD_IROUTER) / 8) as usize % IRQS;
            let route = self.dist_route[index];
            if (off - GICD_IROUTER).is_multiple_of(8) {
                self.dist_route[index] = (route & 0xffff_ffff_0000_0000) | value as u64;
            } else {
                self.dist_route[index] = (route & 0xffff_ffff) | ((value as u64) << 32);
            }
        }
    }

    fn read_redist_word(&self, offset: u64) -> u32 {
        let frame = (offset / GICR_FRAME_SIZE) as usize;
        if frame >= MAX_VCPUS_PER_VM {
            return 0;
        }
        let r = &self.redist[frame];
        let off = (offset % GICR_FRAME_SIZE) as u32;
        if off < SGI_BASE {
            return match off {
                GICR_CTLR => r.ctlr & !(1 << 3),
                GICR_IIDR => 0,
                GICR_TYPER => {
                    if frame + 1 == self.redist_count as usize {
                        GICR_TYPER_LAST as u32
                    } else {
                        0
                    }
                }
                0x000c => frame as u32,
                GICR_WAKER => {
                    let sleep = r.waker & 2;
                    sleep | (sleep << 1)
                }
                GICR_PROPBASER | GICR_PENDBASER => 0,
                GICR_PIDR2 => GIC_PIDR2_ARCH_GICV3,
                _ => 0,
            };
        }
        if off < SGI_BASE + 0x10000 {
            if off == GICR_IGROUPR0 {
                return r.group;
            }
            if off == GICR_ISENABLER0 || off == GICR_ICENABLER0 {
                return r.enable;
            }
            if off == GICR_ISPENDR0 || off == GICR_ICPENDR0 {
                return r.pending;
            }
            if off == GICR_ISACTIVER0 || off == GICR_ICACTIVER0 {
                return r.active;
            }
            if (GICR_IPRIORITYR0..=GICR_IPRIORITYR0 + 0xfc).contains(&off) {
                return Self::read_bytes(&r.priority, (off - GICR_IPRIORITYR0) as usize);
            }
            if (GICR_ICFGR0..=GICR_ICFGR0 + 0x0c).contains(&off) {
                return r.config[((off - GICR_ICFGR0) / 4) as usize % 4];
            }
            return 0;
        }
        0
    }

    fn write_redist_word(&mut self, offset: u64, value: u32) {
        let frame = (offset / GICR_FRAME_SIZE) as usize;
        if frame >= MAX_VCPUS_PER_VM {
            return;
        }
        let r = &mut self.redist[frame];
        let off = (offset % GICR_FRAME_SIZE) as u32;
        if off < SGI_BASE {
            match off {
                GICR_CTLR => r.ctlr = value & !(1 << 3),
                GICR_WAKER => r.waker = value & !0x4,
                GICR_PROPBASER | GICR_PENDBASER => {}
                _ => {}
            }
            return;
        }
        if off < SGI_BASE + 0x10000 {
            if off == GICR_IGROUPR0 {
                r.group = value;
            } else if off == GICR_ISENABLER0 {
                r.enable |= value;
            } else if off == GICR_ICENABLER0 {
                r.enable &= !value;
            } else if off == GICR_ISPENDR0 {
                r.pending |= value;
            } else if off == GICR_ICPENDR0 {
                r.pending &= !value;
            } else if off == GICR_ISACTIVER0 {
                r.active |= value;
            } else if off == GICR_ICACTIVER0 {
                r.active &= !value;
            } else if (GICR_IPRIORITYR0..=GICR_IPRIORITYR0 + 0xfc).contains(&off) {
                Self::write_bytes(&mut r.priority, (off - GICR_IPRIORITYR0) as usize, value);
            } else if (GICR_ICFGR0..=GICR_ICFGR0 + 0x0c).contains(&off) {
                r.config[((off - GICR_ICFGR0) / 4) as usize % 4] = value;
            }
        }
    }

    fn read_word(&self, addr: u64) -> u32 {
        if (GIC_DIST_BASE..GIC_DIST_BASE + GIC_DIST_SIZE).contains(&addr) {
            self.read_dist_word(addr - GIC_DIST_BASE)
        } else if (GIC_REDIST_BASE..GIC_REDIST_BASE + GIC_REDIST_SIZE).contains(&addr) {
            self.read_redist_word(addr - GIC_REDIST_BASE)
        } else {
            0
        }
    }

    fn write_word(&mut self, addr: u64, value: u32) {
        if (GIC_DIST_BASE..GIC_DIST_BASE + GIC_DIST_SIZE).contains(&addr) {
            self.write_dist_word(addr - GIC_DIST_BASE, value);
        } else if (GIC_REDIST_BASE..GIC_REDIST_BASE + GIC_REDIST_SIZE).contains(&addr) {
            self.write_redist_word(addr - GIC_REDIST_BASE, value);
        }
    }

    /// Reads `size` bytes (1, 2, 4, or 8) at absolute `addr`.
    pub(crate) fn read(&mut self, addr: u64, size: usize) -> u64 {
        let size = size.clamp(1, 8);
        if size == 8 {
            let low = self.read_word(addr & !3) as u64;
            let high = self.read_word((addr & !3) + 4) as u64;
            return low | (high << 32);
        }
        let word = self.read_word(addr & !3) as u64;
        let shift = ((addr & 3) * 8) as u32;
        let mask = if size == 4 {
            u64::MAX
        } else {
            (1u64 << (size * 8)) - 1
        };
        (word >> shift) & mask
    }

    /// Writes `size` bytes (1, 2, 4, or 8) at absolute `addr`.
    pub(crate) fn write(&mut self, addr: u64, size: usize, value: u64) {
        let size = size.clamp(1, 8);
        if size == 8 {
            let aligned = addr & !3;
            self.write_word(aligned, value as u32);
            self.write_word(aligned + 4, (value >> 32) as u32);
            return;
        }
        if size == 4 {
            self.write_word(addr & !3, value as u32);
            return;
        }
        let aligned = addr & !3;
        let current = self.read_word(aligned);
        let shift = ((addr & 3) * 8) as u32;
        let mask = ((1u64 << (size * 8)) - 1) as u32;
        let updated = (current & !(mask << shift)) | (((value as u32) & mask) << shift);
        self.write_word(aligned, updated);
    }

    /// Returns the priority configured by guest Linux for `intid`.
    ///
    /// SGI/PPI priorities live in the target vCPU's redistributor; SPI
    /// priorities live in the distributor. Reset state and unimplemented
    /// INTIDs report the architectural default (`0xA0`).
    #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
    pub(crate) fn priority(&self, vcpu: usize, intid: u32) -> u8 {
        if intid < 32 {
            if vcpu < MAX_VCPUS_PER_VM {
                self.redist[vcpu].priority[intid as usize]
            } else {
                DEFAULT_PRIORITY
            }
        } else if (intid as usize) < IRQS {
            self.dist_priority[intid as usize]
        } else {
            DEFAULT_PRIORITY
        }
    }

    /// Returns whether guest Linux has enabled `intid`.
    pub(crate) fn irq_enabled(&self, intid: u32) -> bool {
        if intid < 32 {
            (self.redist[0].enable & (1 << intid)) != 0
        } else if (intid as usize) < IRQS {
            let word = (intid / 32) as usize;
            (self.dist_enable[word] & (1 << (intid % 32))) != 0
        } else {
            false
        }
    }

    /// Returns whether guest Linux enabled `intid` on redistributor `vcpu`.
    #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
    pub(crate) fn irq_enabled_for(&self, vcpu: usize, intid: u32) -> bool {
        if intid < 32 && vcpu < MAX_VCPUS_PER_VM {
            (self.redist[vcpu].enable & (1 << intid)) != 0
        } else {
            self.irq_enabled(intid)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_gic_sequence_is_emulated() {
        let mut g = GicState::new();
        assert_eq!(g.read(GIC_DIST_BASE + GICD_PIDR2 as u64, 4), 0x30);
        assert_eq!(g.read(GIC_REDIST_BASE + GICR_PIDR2 as u64, 4), 0x30);
        assert_eq!(g.read(GIC_REDIST_BASE + GICR_TYPER as u64, 8), 0x10);
        // Disable then enable distributor with ARE + Group1.
        g.write(GIC_DIST_BASE + GICD_CTLR as u64, 4, 0);
        g.write(GIC_DIST_BASE + GICD_CTLR as u64, 4, 0x13);
        assert_eq!(g.read(GIC_DIST_BASE + GICD_CTLR as u64, 4) & 0x13, 0x13);
        // Enable PPI 27 via the redistributor set-enable register.
        g.write(GIC_REDIST_BASE + GICR_ICENABLER0 as u64, 4, !0);
        g.write(GIC_REDIST_BASE + GICR_ISENABLER0 as u64, 4, 1 << 27);
        assert!(g.irq_enabled(27));
        assert_eq!(
            g.read(GIC_REDIST_BASE + GICR_ISENABLER0 as u64, 4) & (1 << 27),
            1 << 27
        );
        // Wake: clear ProcessorSleep, ChildrenAsleep clears too.
        g.write(GIC_REDIST_BASE + GICR_WAKER as u64, 4, 0);
        assert_eq!(g.read(GIC_REDIST_BASE + GICR_WAKER as u64, 4) & 0x6, 0);
        // SPI enable and priority round-trip.
        g.write(GIC_DIST_BASE + GICD_ISENABLER as u64 + 4, 4, 1 << (33 % 32));
        assert!(g.irq_enabled(33));
        g.write(GIC_DIST_BASE + GICD_IPRIORITYR as u64 + 33, 1, 0x80);
        assert_eq!(g.read(GIC_DIST_BASE + GICD_IPRIORITYR as u64 + 33, 1), 0x80);
    }

    #[test]
    fn priorities_default_and_are_per_vcpu() {
        let mut g = GicState::new();
        // Reset state reports the documented default priority.
        assert_eq!(g.priority(0, 8), DEFAULT_PRIORITY);
        assert_eq!(g.priority(1, 8), DEFAULT_PRIORITY);
        assert_eq!(g.priority(0, 48), DEFAULT_PRIORITY);
        // Program SGI 8 priority differently on vCPU 0 and vCPU 1.
        g.write(GIC_REDIST_BASE + GICR_IPRIORITYR0 as u64 + 8, 1, 0x40);
        g.write(
            GIC_REDIST_BASE + GICR_FRAME_SIZE + GICR_IPRIORITYR0 as u64 + 8,
            1,
            0xC0,
        );
        assert_eq!(g.priority(0, 8), 0x40);
        assert_eq!(g.priority(1, 8), 0xC0);
        // SPI priority is distributor-wide.
        g.write(GIC_DIST_BASE + GICD_IPRIORITYR as u64 + 48, 1, 0x60);
        assert_eq!(g.priority(0, 48), 0x60);
        assert_eq!(g.priority(1, 48), 0x60);
    }
}
