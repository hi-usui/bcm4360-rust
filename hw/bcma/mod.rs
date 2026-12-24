// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next's `bcma-next`: the BCMA backplane of a PCIe-hosted
//! BCM4360 (EROM scan, core enable/disable, ChipCommon/PMU, PCIe Gen2 and the
//! SPROM). Only the PCI host is supported.

pub mod regs;
pub mod sprom;
pub mod sprom_types;

pub use regs::*;
pub use sprom_types::*;

use crate::hw::util::{field_get, field_prep, warn_on, EILSEQ, EINVAL, ENODEV, ENOENT, ENOMEM, ENXIO, EOPNOTSUPP, EPROTO, ESPIPE};
use crate::platform::Io;


pub const MAX_CORES: usize = 16;

/// `BCMN_CORE_PCIE2_SPROM(wordoffset)`
pub const fn core_pcie2_sprom(wordoffset: u32) -> u32 {
    0x800 + wordoffset * 2
}

#[derive(Clone, Copy, Default, Debug)]
pub struct CoreId {
    pub manuf: u16,
    pub id: u16,
    pub rev: u8,
    pub class: u8,
}

/// `struct bcmn_device`: one backplane core.
#[derive(Clone, Copy, Default, Debug)]
pub struct Core {
    pub id: CoreId,
    pub core_index: u8,
    pub core_unit: u8,
    pub addr: u32,
    pub addr_s: [u32; 8],
    pub wrap: u32,
    pub wrap2: u32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct ChipInfo {
    pub id: u16,
    pub rev: u8,
    pub pkg: u8,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct BoardInfo {
    pub vendor: u16,
    pub r#type: u16,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Pmu {
    /// Index into `Bus::cores`.
    pub core: usize,
    pub rev: u32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct DrvCc {
    /// Index into `Bus::cores`.
    pub core: usize,
    pub status: u32,
    pub capabilities: u32,
    pub capabilities_ext: u32,
    pub setup_done: bool,
    pub early_setup_done: bool,
    pub pmu: Pmu,
    pub ticks_per_ms: u32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct DrvPcie2 {
    pub core: Option<usize>,
    pub reqsize: u32,
    /// `PCIE2_CLKC_SPERST | PCIE2_CLKC_DISSPROMLD` before
    /// `Bus::pcie2_survive_perst()` set them.
    pub clkc_saved: u32,
}

/// `enum bcmn_clkmode`
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClkMode {
    Fast,
    Dynamic,
}

/// `struct bcmn_bus` for a PCI host.
pub struct Bus {
    pub io: Io,
    pub chipinfo: ChipInfo,
    pub boardinfo: BoardInfo,
    pub cores: [Core; MAX_CORES],
    pub nr_cores: usize,
    pub drv_cc: DrvCc,
    pub drv_pcie2: DrvPcie2,
    pub sprom: Sprom,
    pub host_is_pcie2: bool,
    /// Not in bcma-next: a core kept backplane transactions pending and was
    /// not reset (`core_disable()`); no core is reset or enabled any more
    /// until the chip is reset (`chip_reset()`).
    pub wedged: bool,
}

impl Bus {
    pub fn new(io: Io, subsystem_vendor: u16, subsystem_device: u16) -> Self {
        Bus {
            io,
            chipinfo: ChipInfo::default(),
            boardinfo: BoardInfo { vendor: subsystem_vendor, r#type: subsystem_device },
            cores: [Core::default(); MAX_CORES],
            nr_cores: 0,
            drv_cc: DrvCc::default(),
            drv_pcie2: DrvPcie2::default(),
            sprom: Sprom::zeroed(),
            host_is_pcie2: false,
            wedged: false,
        }
    }

    // ---- host accessors (bcmn_read*/bcmn_write*/bcmn_aread32/...) ----

    pub fn read8(&mut self, core: usize, off: impl Into<u32>) -> u8 {
        let c = self.cores[core];
        self.io.read8(&c, off.into() as u16)
    }
    pub fn read16(&mut self, core: usize, off: impl Into<u32>) -> u16 {
        let c = self.cores[core];
        self.io.read16(&c, off.into() as u16)
    }
    pub fn read32(&mut self, core: usize, off: impl Into<u32>) -> u32 {
        let c = self.cores[core];
        self.io.read32(&c, off.into() as u16)
    }
    pub fn write8(&mut self, core: usize, off: impl Into<u32>, v: u8) {
        let c = self.cores[core];
        self.io.write8(&c, off.into() as u16, v)
    }
    pub fn write16(&mut self, core: usize, off: impl Into<u32>, v: u16) {
        let c = self.cores[core];
        self.io.write16(&c, off.into() as u16, v)
    }
    pub fn write32(&mut self, core: usize, off: impl Into<u32>, v: u32) {
        let c = self.cores[core];
        self.io.write32(&c, off.into() as u16, v)
    }
    pub fn aread32(&mut self, core: usize, off: impl Into<u32>) -> u32 {
        let c = self.cores[core];
        self.io.aread32(&c, off.into() as u16)
    }
    pub fn awrite32(&mut self, core: usize, off: impl Into<u32>, v: u32) {
        let c = self.cores[core];
        self.io.awrite32(&c, off.into() as u16, v)
    }
    pub fn maskset32(&mut self, core: usize, off: impl Into<u32>, mask: u32, set: u32) {
        let off = off.into();
        let v = (self.read32(core, off) & mask) | set;
        self.write32(core, off, v)
    }
    pub fn set32(&mut self, core: usize, off: impl Into<u32>, set: u32) {
        self.maskset32(core, off, !0, set)
    }
    pub fn mask32(&mut self, core: usize, off: impl Into<u32>, mask: u32) {
        self.maskset32(core, off, mask, 0)
    }

    pub fn find_core(&self, coreid: u32) -> Option<usize> {
        (0..self.nr_cores).find(|&i| self.cores[i].id.id as u32 == coreid)
    }
    pub fn find_core_unit(&self, coreid: u32, unit: u8) -> Option<usize> {
        (0..self.nr_cores).find(|&i| self.cores[i].id.id as u32 == coreid && self.cores[i].core_unit == unit)
    }
    fn find_core_reverse(&self, coreid: u16) -> Option<usize> {
        (0..self.nr_cores).rev().find(|&i| self.cores[i].id.id == coreid)
    }
    fn find_core_by_index(&self, index: usize) -> Option<usize> {
        (0..self.nr_cores).find(|&i| self.cores[i].core_index as usize == index)
    }

    // ---- scan.c ----

    /// `bcmn_detect_chip`
    pub fn detect_chip(&mut self) {
        self.io.scan_switch_core(BCMN_ADDR_BASE);
        let tmp = self.io.scan_read32(BCMN_CC_ID as u16);
        self.chipinfo.id = field_get(BCMN_CC_ID_ID, tmp) as u16;
        self.chipinfo.rev = field_get(BCMN_CC_ID_REV, tmp) as u8;
        self.chipinfo.pkg = field_get(BCMN_CC_ID_PKG, tmp) as u8;
        hw_info!(
            "bcma: Found chip with id 0x{:04X}, rev 0x{:02X} and package 0x{:02X}\n",
            self.chipinfo.id,
            self.chipinfo.rev,
            self.chipinfo.pkg
        );
    }

    /// `bcmn_bus_scan`
    pub fn bus_scan(&mut self) -> Result<(), i32> {
        if self.nr_cores != 0 {
            return Ok(());
        }
        let erombase = self.io.scan_read32(BCMN_CC_EROM as u16);
        let mut erom = Erom { pos: 0 };
        let eromend = (BCMN_CORE_SIZE / 4) as usize;
        self.io.scan_switch_core(erombase);
        let mut core_num = 0usize;
        while erom.pos < eromend {
            let mut core = Core::default();
            match self.get_next_core(&mut erom, core_num, &mut core) {
                Err(e) if e == -ENODEV => {
                    core_num += 1;
                    continue;
                }
                Err(e) if e == -ENXIO => continue,
                Err(e) if e == -ESPIPE => break,
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            if self.nr_cores >= MAX_CORES {
                return Err(-ENOMEM);
            }
            core.core_index = core_num as u8;
            core_num += 1;
            core.core_unit = match self.find_core_reverse(core.id.id) {
                None => 0,
                Some(o) => self.cores[o].core_unit + 1,
            };
            hw_info!(
                "bcma: Core {} found: manuf 0x{:03X}, id 0x{:03X}, rev 0x{:02X}, class 0x{:X}\n",
                core.core_index,
                core.id.manuf,
                core.id.id,
                core.id.rev,
                core.id.class
            );
            self.cores[self.nr_cores] = core;
            self.nr_cores += 1;
        }
        Ok(())
    }

    fn erom_get_ent(&mut self, e: &mut Erom) -> u32 {
        let ent = self.io.scan_read32((e.pos * 4) as u16);
        e.pos += 1;
        ent
    }

    fn erom_get_ci(&mut self, e: &mut Erom) -> Result<u32, i32> {
        let ent = self.erom_get_ent(e);
        if ent & SCAN_ER_VALID == 0 {
            return Err(-ENOENT);
        }
        if ent & SCAN_ER_TAG != SCAN_ER_TAG_CI {
            return Err(-ENOENT);
        }
        Ok(ent)
    }

    fn erom_is_end(&mut self, e: &mut Erom) -> bool {
        let ent = self.erom_get_ent(e);
        e.pos -= 1;
        ent == (SCAN_ER_TAG_END | SCAN_ER_VALID)
    }

    fn erom_is_bridge(&mut self, e: &mut Erom) -> bool {
        let ent = self.erom_get_ent(e);
        e.pos -= 1;
        (ent & SCAN_ER_VALID) != 0
            && (ent & SCAN_ER_TAGX) == SCAN_ER_TAG_ADDR
            && (ent & SCAN_ADDR_TYPE) == SCAN_ADDR_TYPE_BRIDGE
    }

    fn erom_skip_component(&mut self, e: &mut Erom) {
        loop {
            let ent = self.erom_get_ent(e);
            if (ent & SCAN_ER_VALID) != 0 && (ent & SCAN_ER_TAG) == SCAN_ER_TAG_CI {
                break;
            }
            if ent == (SCAN_ER_TAG_END | SCAN_ER_VALID) {
                break;
            }
        }
        e.pos -= 1;
    }

    fn erom_get_mst_port(&mut self, e: &mut Erom) -> Result<u32, i32> {
        let ent = self.erom_get_ent(e);
        if ent & SCAN_ER_VALID == 0 {
            return Err(-ENOENT);
        }
        if ent & SCAN_ER_TAG != SCAN_ER_TAG_MP {
            return Err(-ENOENT);
        }
        Ok(ent)
    }

    /// `bcmn_erom_get_addr_desc`; `None` is the C code's `(u32)-EINVAL`.
    fn erom_get_addr_desc(&mut self, e: &mut Erom, ty: u32, port: u32) -> Option<u32> {
        let ent = self.erom_get_ent(e);
        if (ent & SCAN_ER_VALID) == 0
            || (ent & SCAN_ER_TAGX) != SCAN_ER_TAG_ADDR
            || (ent & SCAN_ADDR_TYPE) != ty
            || field_get(SCAN_ADDR_PORT, ent) != port
        {
            e.pos -= 1;
            return None;
        }
        let addrl = ent & SCAN_ADDR_ADDR;
        if ent & SCAN_ADDR_AG32 != 0 {
            self.erom_get_ent(e);
        }
        if (ent & SCAN_ADDR_SZ) == SCAN_ADDR_SZ_SZD {
            let size = self.erom_get_ent(e);
            if size & SCAN_SIZE_SG32 != 0 {
                self.erom_get_ent(e);
            }
        }
        Some(addrl)
    }

    /// `bcmn_get_next_core` (PCI host: no windows, no wrapperless cores).
    fn get_next_core(&mut self, e: &mut Erom, core_num: usize, core: &mut Core) -> Result<(), i32> {
        let cia = match self.erom_get_ci(e) {
            Ok(v) => v,
            Err(_) => {
                e.pos -= 1;
                if self.erom_is_end(e) {
                    return Err(-ESPIPE);
                }
                return Err(-EILSEQ);
            }
        };
        let cib = self.erom_get_ci(e).map_err(|_| -EILSEQ)?;
        core.id.class = field_get(SCAN_CIA_CLASS, cia) as u8;
        core.id.id = field_get(SCAN_CIA_ID, cia) as u16;
        core.id.manuf = field_get(SCAN_CIA_MANUF, cia) as u16;
        let ports = [field_get(SCAN_CIB_NMP, cib), field_get(SCAN_CIB_NSP, cib)];
        let wrappers = [field_get(SCAN_CIB_NMW, cib), field_get(SCAN_CIB_NSW, cib)];
        core.id.rev = field_get(SCAN_CIB_REV, cib) as u8;

        if (core.id.manuf as u32 == BCMN_MANUF_ARM && core.id.id == 0xFFF) || ports[1] == 0 {
            self.erom_skip_component(e);
            return Err(-ENXIO);
        }
        if wrappers[0] + wrappers[1] == 0 {
            let id = core.id.id as u32;
            let keep = id == BCMN_CORE_4706_MAC_GBIT_COMMON
                || id == BCMN_CORE_NS_CHIPCOMMON_B
                || id == BCMN_CORE_PMU
                || id == BCMN_CORE_GCI;
            if !keep {
                self.erom_skip_component(e);
                return Err(-ENXIO);
            }
        }
        if self.erom_is_bridge(e) {
            self.erom_skip_component(e);
            return Err(-ENXIO);
        }
        if self.find_core_by_index(core_num).is_some() {
            self.erom_skip_component(e);
            return Err(-ENODEV);
        }
        for _ in 0..ports[0] {
            self.erom_get_mst_port(e).map_err(|_| -EILSEQ)?;
        }
        let tmp = self.erom_get_addr_desc(e, SCAN_ADDR_TYPE_SLAVE, 0);
        match tmp {
            Some(v) if v != 0 => core.addr = v,
            _ => {
                let br = self.erom_get_addr_desc(e, SCAN_ADDR_TYPE_BRIDGE, 0);
                return match br {
                    None | Some(0) => Err(-EILSEQ),
                    Some(_) => {
                        hw_info!("bcma: Bridge found\n");
                        Err(-ENXIO)
                    }
                };
            }
        }
        let mut k = 0usize;
        for i in 0..ports[1] {
            loop {
                match self.erom_get_addr_desc(e, SCAN_ADDR_TYPE_SLAVE, i) {
                    None => break,
                    Some(v) => {
                        if k < core.addr_s.len() {
                            core.addr_s[k] = v;
                            k += 1;
                        }
                    }
                }
            }
        }
        for i in 0..wrappers[0] {
            let mut j = 0;
            loop {
                match self.erom_get_addr_desc(e, SCAN_ADDR_TYPE_MWRAP, i) {
                    None => break,
                    Some(v) => {
                        if i == 0 && j == 0 {
                            core.wrap = v;
                        } else if i == 1 && j == 0 {
                            core.wrap2 = v;
                        }
                    }
                }
                j += 1;
            }
        }
        for i in 0..wrappers[1] {
            let hack = if ports[1] == 1 { 0 } else { 1 };
            let mut j = 0;
            loop {
                match self.erom_get_addr_desc(e, SCAN_ADDR_TYPE_SWRAP, i + hack) {
                    None => break,
                    Some(v) => {
                        if wrappers[0] == 0 && i == 0 && j == 0 {
                            core.wrap = v;
                        }
                    }
                }
                j += 1;
            }
        }
        Ok(())
    }

    // ---- main.c / host_pci.c ----

    /// The device-independent part of `bcmn_host_pci_probe`: chip detection,
    /// the scan and `bcmn_bus_register` up to (not including) the core
    /// drivers' probes.
    pub fn host_pci_probe(&mut self) -> Result<(), i32> {
        self.nr_cores = 0;
        self.detect_chip();
        self.bus_scan()?;
        if self.find_core(BCMN_CORE_PCIE2).is_some() {
            self.host_is_pcie2 = true;
        }
        self.io.set_pcie2(self.host_is_pcie2);
        self.bus_register()
    }

    /// `bcmn_bus_register` without device registration.
    pub fn bus_register(&mut self) -> Result<(), i32> {
        self.bus_scan()?;
        if let Some(cc) = self.find_core(BCMN_CORE_CHIPCOMMON) {
            self.drv_cc.core = cc;
            self.core_chipcommon_early_init();
        } else {
            return Err(-ENODEV);
        }
        match self.sprom_get() {
            Err(e) if e == -ENOENT => hw_err!("bcma: No SPROM available\n"),
            Err(e) => hw_err!("bcma: Failed to get SPROM: {}\n", e),
            Ok(()) => {}
        }
        self.core_chipcommon_init();
        if let Some(p) = self.find_core_unit(BCMN_CORE_PCIE2, 0) {
            self.drv_pcie2.core = Some(p);
            self.core_pcie2_init();
        }
        hw_info!("bcma: Bus registered\n");
        Ok(())
    }

    /// C: main.c:547 (`bcmn_bus_resume()`): the ChipCommon core set up
    /// again after a sleep that may have cut the card's power (suspend to
    /// RAM, hibernation); the cores' own resume is mac80211 starting b43,
    /// which has none. The PCIe Gen2 core's set-up (`core_pcie2_init()`) is
    /// redone too, as bus_register() does it: a power cut clears it as well,
    /// and bcmn_bus_resume() leaves it out.
    pub fn bus_resume(&mut self) {
        self.drv_cc.setup_done = false;
        self.core_chipcommon_init();
        if self.drv_pcie2.core.is_some() {
            self.core_pcie2_init();
        }
    }

    /// `bcmn_host_pci_irq_ctl`
    pub fn host_pci_irq_ctl(&mut self, core: usize, enable: bool) {
        let mut tmp = self.io.cfg_read32(BCMN_PCI_IRQMASK as u16);
        let coremask = (1u32 << self.cores[core].core_index) << 8;
        if enable {
            tmp |= coremask;
        } else {
            tmp &= !coremask;
        }
        self.io.cfg_write32(BCMN_PCI_IRQMASK as u16, tmp);
    }

    /// `bcmn_host_pci_up`
    pub fn host_pci_up(&mut self) {
        if self.host_is_pcie2 {
            self.core_pcie2_up();
        }
    }

    /// `bcmn_host_pci_down`: nothing to do on a PCIe Gen2 host.
    pub fn host_pci_down(&mut self) {}

    // ---- core.c ----

    fn core_wait_value(&mut self, core: usize, reg: u32, mask: u32, value: u32, timeout_jiffies: u32) -> bool {
        let timeout_us = self.io.jiffies_to_usecs(timeout_jiffies);
        if self.read_poll_atomic(true, core, reg, mask, value, 10, timeout_us) {
            return true;
        }
        hw_warn!("bcma: Timeout waiting for register 0x{:04X}!\n", reg);
        false
    }

    /// `read_poll_timeout_atomic(op, val, (val & mask) == value, delay_us,
    /// timeout_us, false, core, reg)`; `wrapper` selects `bcmn_aread32`.
    pub fn read_poll_atomic(
        &mut self,
        wrapper: bool,
        core: usize,
        reg: u32,
        mask: u32,
        value: u32,
        delay_us: u32,
        timeout_us: u64,
    ) -> bool {
        // poll_timeout_us_atomic(): the delays use up the timeout, not the reads.
        let mut left_ns: i64 = (timeout_us * 1000) as i64;
        let delay_ns = delay_us as i64 * 1000;
        loop {
            let expired = timeout_us != 0 && left_ns < 0;
            let v = if wrapper { self.aread32(core, reg) } else { self.read32(core, reg) };
            if v & mask == value {
                return true;
            }
            if expired {
                return false;
            }
            if delay_us != 0 {
                self.io.udelay(delay_us);
                if timeout_us != 0 {
                    left_ns -= delay_ns;
                }
            }
            if timeout_us != 0 {
                left_ns -= 1;
            }
        }
    }

    /// `bcmn_core_is_enabled`
    pub fn core_is_enabled(&mut self, core: usize) -> bool {
        if (self.aread32(core, BCMN_IOCTL) & (BCMN_IOCTL_CLK | BCMN_IOCTL_FGC)) != BCMN_IOCTL_CLK {
            return false;
        }
        if self.aread32(core, BCMN_RESET_CTL) & BCMN_RESET_CTL_RESET != 0 {
            return false;
        }
        true
    }

    /// `bcmn_core_disable`
    pub fn core_disable(&mut self, core: usize, flags: u32) {
        if self.wedged || self.aread32(core, BCMN_RESET_CTL) & BCMN_RESET_CTL_RESET != 0 {
            return;
        }
        if !self.core_wait_value(core, BCMN_RESET_ST, !0, 0, 300) {
            // Not in bcma-next, which resets the core all the same: with a
            // transaction pending (a DMA engine that does not stop), the
            // reset wedges the backplane, and with it the PCIe link: the
            // host's next access to the chip never completes, which can
            // stall the host itself. Only a reset of the whole chip clears
            // it.
            let st = self.aread32(core, BCMN_RESET_ST);
            hw_err!(
                "bcma: core 0x{:03X} keeps backplane transactions pending (0x{:x}): not reset; the chip must be reset\n",
                self.cores[core].id.id,
                st
            );
            self.wedged = true;
            return;
        }
        self.awrite32(core, BCMN_RESET_CTL, BCMN_RESET_CTL_RESET);
        self.aread32(core, BCMN_RESET_CTL);
        self.io.udelay(1);
        self.awrite32(core, BCMN_IOCTL, flags);
        self.aread32(core, BCMN_IOCTL);
        self.io.udelay(10);
    }

    /// `bcmn_core_enable`
    pub fn core_enable(&mut self, core: usize, flags: u32) {
        self.core_disable(core, flags);
        if self.wedged {
            return;
        }
        self.awrite32(core, BCMN_IOCTL, BCMN_IOCTL_CLK | BCMN_IOCTL_FGC | flags);
        self.aread32(core, BCMN_IOCTL);
        self.awrite32(core, BCMN_RESET_CTL, 0);
        self.aread32(core, BCMN_RESET_CTL);
        self.io.udelay(1);
        self.awrite32(core, BCMN_IOCTL, BCMN_IOCTL_CLK | flags);
        self.aread32(core, BCMN_IOCTL);
        self.io.udelay(1);
    }

    /// `bcmn_core_set_clockmode`
    pub fn core_set_clockmode(&mut self, core: usize, mode: ClkMode) {
        match mode {
            ClkMode::Fast => {
                self.set32(core, BCMN_CLKCTLST, BCMN_CLKCTLST_FORCEHT);
                self.io.fsleep(64);
                if !self.read_poll_atomic(false, core, BCMN_CLKCTLST, BCMN_CLKCTLST_HAVEHT, BCMN_CLKCTLST_HAVEHT, 10, 15000) {
                    hw_err!("bcma: HT force timeout\n");
                }
            }
            ClkMode::Dynamic => self.mask32(core, BCMN_CLKCTLST, !BCMN_CLKCTLST_FORCEHT),
        }
    }

    /// `bcmn_core_pll_ctl`
    pub fn core_pll_ctl(&mut self, core: usize, req: u32, status: u32, on: bool) {
        warn_on(req & !BCMN_CLKCTLST_EXTRESREQ != 0);
        warn_on(status & !BCMN_CLKCTLST_EXTRESST != 0);
        if on {
            self.set32(core, BCMN_CLKCTLST, req);
            if !self.read_poll_atomic(false, core, BCMN_CLKCTLST, status, status, 10, 100000) {
                hw_err!("bcma: PLL enable timeout\n");
            }
        } else {
            self.mask32(core, BCMN_CLKCTLST, !req);
            self.read32(core, BCMN_CLKCTLST);
        }
    }

    /// `bcmn_core_dma_translation` on a PCI host.
    pub fn core_dma_translation(&mut self, core: usize) -> u32 {
        if self.aread32(core, BCMN_IOST) & BCMN_IOST_DMA64 != 0 {
            BCMN_DMA_TRANSLATION_DMA64_CMT
        } else {
            BCMN_DMA_TRANSLATION_DMA32_CMT
        }
    }

    // ---- driver_chipcommon.c ----

    pub fn cc_read32(&mut self, off: u32) -> u32 {
        self.read32(self.drv_cc.core, off)
    }
    pub fn cc_write32(&mut self, off: u32, v: u32) {
        self.write32(self.drv_cc.core, off, v)
    }
    pub fn cc_maskset32(&mut self, off: u32, mask: u32, set: u32) {
        self.maskset32(self.drv_cc.core, off, mask, set)
    }
    pub fn cc_set32(&mut self, off: u32, set: u32) {
        self.cc_maskset32(off, !0, set)
    }
    pub fn cc_mask32(&mut self, off: u32, mask: u32) {
        self.cc_maskset32(off, mask, 0)
    }
    /// `bcmn_cc_write32_masked`
    pub fn cc_write32_masked(&mut self, off: u32, mask: u32, value: u32) -> u32 {
        let mut value = value & mask;
        value |= self.cc_read32(off) & !mask;
        self.cc_write32(off, value);
        value
    }
    pub fn pmu_read32(&mut self, off: u32) -> u32 {
        self.read32(self.drv_cc.pmu.core, off)
    }
    pub fn pmu_write32(&mut self, off: u32, v: u32) {
        self.write32(self.drv_cc.pmu.core, off, v)
    }
    pub fn pmu_maskset32(&mut self, off: u32, mask: u32, set: u32) {
        self.maskset32(self.drv_cc.pmu.core, off, mask, set)
    }
    pub fn pmu_set32(&mut self, off: u32, set: u32) {
        self.pmu_maskset32(off, !0, set)
    }
    pub fn pmu_mask32(&mut self, off: u32, mask: u32) {
        self.pmu_maskset32(off, mask, 0)
    }

    /// `bcmn_core_chipcommon_early_init`
    pub fn core_chipcommon_early_init(&mut self) {
        if self.drv_cc.early_setup_done {
            return;
        }
        let rev = self.cores[self.drv_cc.core].id.rev;
        if rev >= 11 {
            self.drv_cc.status = self.cc_read32(BCMN_CC_CHIPSTAT);
        }
        self.drv_cc.capabilities = self.cc_read32(BCMN_CC_CAP);
        if rev >= 35 {
            self.drv_cc.capabilities_ext = self.cc_read32(BCMN_CC_CAP_EXT);
        }
        if self.drv_cc.capabilities & BCMN_CC_CAP_PMU != 0 {
            self.pmu_early_init();
        }
        self.drv_cc.early_setup_done = true;
    }

    /// `bcmn_core_chipcommon_init`
    pub fn core_chipcommon_init(&mut self) {
        let mut leddc_on = 10u32;
        let mut leddc_off = 90u32;
        if self.drv_cc.setup_done {
            return;
        }
        self.core_chipcommon_early_init();
        let rev = self.cores[self.drv_cc.core].id.rev;
        if rev >= 20 {
            let (pullup, pulldown) =
                if self.chipinfo.id as u32 == BCMN_CHIP_ID_BCM43142 { (0x402e0, 0x20500) } else { (0, 0) };
            self.cc_write32(BCMN_CC_GPIOPULLUP, pullup);
            self.cc_write32(BCMN_CC_GPIOPULLDOWN, pulldown);
        }
        if self.drv_cc.capabilities & BCMN_CC_CAP_PMU != 0 {
            self.pmu_init();
        }
        if self.drv_cc.capabilities & BCMN_CC_CAP_PCTL != 0 {
            hw_err!("bcma: Power control not implemented!\n");
        }
        if rev >= 16 {
            if self.sprom.leddc_on_time != 0 && self.sprom.leddc_off_time != 0 {
                leddc_on = self.sprom.leddc_on_time as u32;
                leddc_off = self.sprom.leddc_off_time as u32;
            }
            self.cc_write32(
                BCMN_CC_GPIOTIMER,
                field_prep(BCMN_CC_GPIOTIMER_ONTIME, leddc_on) | field_prep(BCMN_CC_GPIOTIMER_OFFTIME, leddc_off),
            );
        }
        let id = self.chipinfo.id as u32;
        if id == BCMN_CHIP_ID_BCM4352 || id == BCMN_CHIP_ID_BCM4360 {
            self.cc_set32(BCMN_CC_CORECTL, 0x3c);
        } else if id == BCMN_CHIP_ID_BCM43142 {
            self.cc_set32(BCMN_CC_CORECTL, 0x4);
        }
        self.drv_cc.ticks_per_ms = self.chipco_watchdog_ticks_per_ms();
        self.drv_cc.setup_done = true;
    }

    fn chipco_watchdog_ticks_per_ms(&mut self) -> u32 {
        if self.drv_cc.capabilities & BCMN_CC_CAP_PMU != 0 {
            if self.chipinfo.id as u32 == BCMN_CHIP_ID_BCM4706 {
                self.chipco_get_alp_clock() / 4000
            } else {
                32
            }
        } else {
            self.chipco_get_alp_clock() / 1000
        }
    }

    /// `bcmn_chipco_get_alp_clock`
    pub fn chipco_get_alp_clock(&mut self) -> u32 {
        if self.drv_cc.capabilities & BCMN_CC_CAP_PMU != 0 {
            return self.pmu_get_alp_clock();
        }
        20000000
    }

    /// `bcmn_chipco_gpio_control`
    pub fn chipco_gpio_control(&mut self, mask: u32, value: u32) -> u32 {
        self.cc_write32_masked(BCMN_CC_GPIOCTL, mask, value)
    }
    /// `bcmn_chipco_gpio_out`
    pub fn chipco_gpio_out(&mut self, mask: u32, value: u32) -> u32 {
        self.cc_write32_masked(BCMN_CC_GPIOOUT, mask, value)
    }
    /// `bcmn_chipco_gpio_outen`
    pub fn chipco_gpio_outen(&mut self, mask: u32, value: u32) -> u32 {
        self.cc_write32_masked(BCMN_CC_GPIOOUTEN, mask, value)
    }

    // ---- driver_chipcommon_pmu.c ----

    /// `bcmn_chipco_pll_read`
    pub fn chipco_pll_read(&mut self, offset: u32) -> u32 {
        self.pmu_write32(BCMN_CC_PMU_PLLCTL_ADDR, offset);
        self.pmu_read32(BCMN_CC_PMU_PLLCTL_ADDR);
        self.pmu_read32(BCMN_CC_PMU_PLLCTL_DATA)
    }
    /// `bcmn_chipco_pll_write`
    pub fn chipco_pll_write(&mut self, offset: u32, value: u32) {
        self.pmu_write32(BCMN_CC_PMU_PLLCTL_ADDR, offset);
        self.pmu_read32(BCMN_CC_PMU_PLLCTL_ADDR);
        self.pmu_write32(BCMN_CC_PMU_PLLCTL_DATA, value);
    }
    /// `bcmn_chipco_chipctl_maskset`
    pub fn chipco_chipctl_maskset(&mut self, offset: u32, mask: u32, set: u32) {
        self.pmu_write32(BCMN_CC_PMU_CHIPCTL_ADDR, offset);
        self.pmu_read32(BCMN_CC_PMU_CHIPCTL_ADDR);
        self.pmu_maskset32(BCMN_CC_PMU_CHIPCTL_DATA, mask, set);
    }
    /// `bcmn_chipco_regctl_maskset`
    pub fn chipco_regctl_maskset(&mut self, offset: u32, mask: u32, set: u32) {
        self.pmu_write32(BCMN_CC_PMU_REGCTL_ADDR, offset);
        self.pmu_read32(BCMN_CC_PMU_REGCTL_ADDR);
        self.pmu_maskset32(BCMN_CC_PMU_REGCTL_DATA, mask, set);
    }

    /// `bcmn_pmu_early_init`
    fn pmu_early_init(&mut self) {
        let rev = self.cores[self.drv_cc.core].id.rev;
        let mut pmu = None;
        if rev >= 35 && self.drv_cc.capabilities_ext & BCMN_CC_CAP_EXT_AOB_PRESENT != 0 {
            pmu = self.find_core(BCMN_CORE_PMU);
            if pmu.is_none() {
                hw_warn!("bcma: Couldn't find expected PMU core");
            }
        }
        self.drv_cc.pmu.core = pmu.unwrap_or(self.drv_cc.core);
        let pmucap = self.pmu_read32(BCMN_CC_PMU_CAP);
        self.drv_cc.pmu.rev = pmucap & BCMN_CC_PMU_CAP_REVISION;
        hw_info!("bcma: Found rev {} PMU (capabilities 0x{:08X})\n", self.drv_cc.pmu.rev, pmucap);
    }

    /// `bcmn_pmu_init`
    fn pmu_init(&mut self) {
        if self.drv_cc.pmu.rev == 1 {
            self.pmu_mask32(BCMN_CC_PMU_CTL, !BCMN_CC_PMU_CTL_NOILPONW);
        } else {
            self.pmu_set32(BCMN_CC_PMU_CTL, BCMN_CC_PMU_CTL_NOILPONW);
        }
        self.pmu_pll_init();
        self.pmu_resources_init();
        // bcmn_pmu_workarounds: nothing for the BCM4352/BCM4360.
    }

    fn pmu_xtalfreq(&mut self) -> u32 {
        if self.pmu_read32(BCMN_CC_PMU_STAT) & BCMN_CC_PMU_STAT_EXT_LPO_AVAIL == 0 {
            return 0;
        }
        self.pmu_write32(BCMN_CC_PMU_XTAL_FREQ, BCMN_CC_PMU_XTAL_FREQ_MEASURE_MASK);
        self.io.fsleep(1000);
        let ilp_ctl = self.pmu_read32(BCMN_CC_PMU_XTAL_FREQ) & BCMN_CC_PMU_XTAL_FREQ_ILPCTL_MASK;
        self.pmu_write32(BCMN_CC_PMU_XTAL_FREQ, 0);
        let alp_hz = ilp_ctl * 32768 / 4;
        (alp_hz + 50000) / 100000 * 100
    }

    /// `bcmn_pmu_pll_init` for the BCM4352/BCM4360.
    fn pmu_pll_init(&mut self) {
        let _xtalfreq = self.pmu_xtalfreq();
        let id = self.chipinfo.id as u32;
        if id == BCMN_CHIP_ID_BCM4352 || id == BCMN_CHIP_ID_BCM4360 {
            self.pmu_4360_pll_init();
        }
    }

    /// `bcmn_pmu_4360_pll_init`
    fn pmu_4360_pll_init(&mut self) {
        if self.chipinfo.rev != 3 {
            return;
        }
        if self.chipinfo.id as u32 == BCMN_CHIP_ID_BCM4360 && self.drv_cc.status & BCMN_CC_CHIPST_4360_MODE_USB != 0 {
            return;
        }
        let ctl2 = self.chipco_pll_read(BCMN_CC_PMU_PLL_CTL2);
        let ctl3 = self.chipco_pll_read(BCMN_CC_PMU_PLL_CTL3);
        hw_dbg!("bcma: PMU PLL pre-write: ctl2=0x{:08x} ctl3=0x{:08x}\n", ctl2, ctl3);
        self.chipco_pll_write(BCMN_CC_PMU_PLL_CTL2, 0x0c31);
        self.chipco_pll_write(BCMN_CC_PMU_PLL_CTL3, 0x100e);
        self.pmu_set32(BCMN_CC_PMU_CTL, BCMN_CC_PMU_CTL_PLL_UPD);
    }

    /// `bcmn_pmu_4360_resources_init`
    fn pmu_4360_resources_init(&mut self) -> u32 {
        if self.chipinfo.rev != 3 {
            return 0;
        }
        self.pmu_write32(BCMN_CC_PMU_RES_TABSEL, 6);
        self.pmu_write32(BCMN_CC_PMU_RES_UPDNTM, 0x00200001);
        if self.drv_cc.status & BCMN_CC_CHIPST_4360_RSRC_INIT_MODE0 != 0 {
            return 0;
        }
        self.chipco_pll_write(BCMN_CC_PMU_PLL_CTL6, 0x09048562);
        self.chipco_pll_write(BCMN_CC_PMU_PLL_CTL14, 0x09048562);
        self.pmu_set32(BCMN_CC_PMU_CTL, BCMN_CC_PMU_CTL_PLL_UPD);
        0x1ff
    }

    /// `bcmn_pmu_resources_init` for the BCM4352/BCM4360.
    fn pmu_resources_init(&mut self) {
        let min_msk = 0u32;
        let mut max_msk = 0u32;
        let id = self.chipinfo.id as u32;
        if id == BCMN_CHIP_ID_BCM4352 || id == BCMN_CHIP_ID_BCM4360 {
            max_msk = self.pmu_4360_resources_init();
        }
        // GCC evaluates the C code's printk arguments right to left.
        let b = self.pmu_read32(BCMN_CC_PMU_MAXRES_MSK);
        let a = self.pmu_read32(BCMN_CC_PMU_MINRES_MSK);
        hw_dbg!(
            "bcma: PMU res mask pre-write: min=0x{:08x} max=0x{:08x} (writing min=0x{:08x} max=0x{:08x})\n",
            a,
            b,
            min_msk,
            max_msk
        );
        if min_msk != 0 {
            self.pmu_write32(BCMN_CC_PMU_MINRES_MSK, min_msk);
        }
        if max_msk != 0 {
            self.pmu_write32(BCMN_CC_PMU_MAXRES_MSK, max_msk);
        }
        self.io.fsleep(2000);
    }

    /// `bcmn_pmu_get_alp_clock` for the BCM4352/BCM4360.
    pub fn pmu_get_alp_clock(&mut self) -> u32 {
        if self.drv_cc.status & BCMN_CC_CHIPST_4360_XTAL_40MZ != 0 {
            40000 * 1000
        } else {
            20000 * 1000
        }
    }

    // ---- driver_pcie2.c ----

    fn pcie2_read32(&mut self, off: u32) -> u32 {
        let c = self.drv_pcie2.core.unwrap();
        self.read32(c, off)
    }
    fn pcie2_write32(&mut self, off: u32, v: u32) {
        let c = self.drv_pcie2.core.unwrap();
        self.write32(c, off, v)
    }
    fn pcie2_set32(&mut self, off: u32, set: u32) {
        let c = self.drv_pcie2.core.unwrap();
        self.set32(c, off, set)
    }
    fn core_pcie2_cfg_write(&mut self, addr: u32, val: u32) {
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, addr);
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, val);
    }

    /// `bcmn_core_pcie2_init`
    fn core_pcie2_init(&mut self) {
        let tmp = self.pcie2_read32(core_pcie2_sprom(54));
        if (tmp & 0xe) >> 1 == 2 {
            self.core_pcie2_cfg_write(0x4e0, 0x17);
        }
        let id = self.chipinfo.id as u32;
        if id == BCMN_CHIP_ID_BCM4360 || id == BCMN_CHIP_ID_BCM4352 {
            self.drv_pcie2.reqsize = 1024;
            if self.chipinfo.rev == 3 {
                self.pcie2_set32(BCMN_CLKCTLST, BCMN_CLKCTLST_HAVEHTREQ);
            }
        } else {
            self.drv_pcie2.reqsize = 128;
        }
        if id == BCMN_CHIP_ID_BCM4360 && self.chipinfo.rev > 3 {
            self.core_pcie2_war_delay_perst_enab(true);
        }
        self.core_pcie2_hw_ltr_war();
        // pciedev_crwlpciegen2(): its body is compiled out in the C source.
        self.pciedev_reg_pm_clk_period();
        // pciedev_crwlpciegen2_180
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, PCIE2_PMCR_REFUP);
        self.pcie2_set32(BCMN_CORE_PCIE2_CONFIGINDDATA, 0x1f);
        // pciedev_crwlpciegen2_182
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, PCIE2_SBMBX);
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, 1);
    }

    /// Not in bcma-next: with `on`, the chip keeps running through PERST#
    /// and loads no SPROM after it (`PCIE2_CLKC_SPERST |
    /// PCIE2_CLKC_DISSPROMLD`), for wake on WLAN in suspend to RAM;
    /// without, the bits are as they were. Returns the register as it was.
    pub fn pcie2_survive_perst(&mut self, on: bool) -> u32 {
        const BITS: u32 = PCIE2_CLKC_SPERST | PCIE2_CLKC_DISSPROMLD;
        if self.drv_pcie2.core.is_none() {
            return 0;
        }
        let v = self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL);
        let new = if on {
            self.drv_pcie2.clkc_saved = v & BITS;
            v | BITS
        } else {
            (v & !BITS) | self.drv_pcie2.clkc_saved
        };
        self.pcie2_write32(BCMN_CORE_PCIE2_CLK_CONTROL, new);
        self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL);
        v
    }

    /// Not in bcma-next: the PCIe core set up again (`core_pcie2_init()`),
    /// the rest of the chip untouched. After the host's PERST# or a reset
    /// of the link, which the chip survived (`pcie2_survive_perst()`), the
    /// PCIe core is back at its defaults: on chip revision 3 it no longer
    /// asks for the HT clock, which the other cores' registers need.
    pub fn pcie2_resume(&mut self) {
        if self.drv_pcie2.core.is_some() {
            self.core_pcie2_init();
        }
    }

    /// Not in bcma-next: the chip reset from within by the PMU watchdog, as
    /// Broadcom's driver resets this chip (0x4360 revision 3 and earlier)
    /// at bring-up and after a wake when it uses its offload firmware, and
    /// as brcmfmac resets its chips, while the PCIe link stays up. What it
    /// resets is not documented: it did not leave the 802.11 core ready for
    /// a microcode by itself (`b43_wowl_disable()` resets that core first).
    /// The PCI configuration space is written back after it, then the bus
    /// set up again as after a loss of power (`bus_resume()`). False, the
    /// bus untouched since, if the chip does not answer afterwards.
    pub fn chip_reset(&mut self) -> bool {
        self.io.pci_save_state();
        // Two ILP ticks, at once (bcma_chipco_watchdog_timer_set(cc, 1)).
        self.cc_write32(BCMN_CC_PMU_WATCHDOG, 2);
        // Broadcom waits 20 ms, brcmfmac 100 ms.
        self.io.msleep(100);
        self.io.pci_restore_state();
        // The BAR0 window may be back at its default.
        self.io.unmap();
        let id = self.cc_read32(BCMN_CC_ID);
        if id & BCMN_CC_ID_ID != self.chipinfo.id as u32 {
            hw_err!("bcma: the chip does not answer after its reset (ID 0x{:08x})\n", id);
            return false;
        }
        self.wedged = false;
        self.bus_resume();
        hw_dbg!("bcma: chip reset\n");
        true
    }

    /// Not in bcma-next, which never sets `SPERST`: set at probe, it is
    /// left from a suspend to RAM with wake on WLAN that did not end (the
    /// system crashed or rebooted while armed), and the chip would survive
    /// every PERST# from then on. It is cleared with the `DISSPROMLD`
    /// `pcie2_survive_perst()` set with it, but where `core_pcie2_init()`
    /// sets that for its WAR. Returns the register as found if it did.
    pub fn pcie2_survive_perst_leftover(&mut self) -> Option<u32> {
        self.drv_pcie2.core?;
        let v = self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL);
        if v & PCIE2_CLKC_SPERST == 0 {
            return None;
        }
        let mut bits = PCIE2_CLKC_SPERST;
        if !(self.chipinfo.id as u32 == BCMN_CHIP_ID_BCM4360 && self.chipinfo.rev > 3) {
            bits |= PCIE2_CLKC_DISSPROMLD;
        }
        self.pcie2_write32(BCMN_CORE_PCIE2_CLK_CONTROL, v & !bits);
        self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL);
        Some(v)
    }

    fn core_pcie2_war_delay_perst_enab(&mut self, enable: bool) -> u32 {
        let mut val = self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL);
        val |= PCIE2_CLKC_DLYPERST;
        val &= !PCIE2_CLKC_DISSPROMLD;
        if enable {
            val &= !PCIE2_CLKC_DLYPERST;
            val |= PCIE2_CLKC_DISSPROMLD;
        }
        self.pcie2_write32(BCMN_CORE_PCIE2_CLK_CONTROL, val);
        self.pcie2_read32(BCMN_CORE_PCIE2_CLK_CONTROL)
    }

    fn core_pcie2_hw_ltr_war(&mut self) {
        let core_rev = self.cores[self.drv_pcie2.core.unwrap()].id.rev;
        if core_rev < 2 || core_rev == 10 || core_rev > 13 {
            return;
        }
        self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, PCIE2_CAP_DEVSTSCTRL2_OFFSET);
        let mut devstsctr2 = self.pcie2_read32(BCMN_CORE_PCIE2_CONFIGINDDATA);
        if devstsctr2 & PCIE2_CAP_DEVSTSCTRL2_LTRENAB != 0 {
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, 0x844);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, 0x883c883c);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, 0x848);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, 0x88648864);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, 0x84C);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, 0x90039003);
            devstsctr2 |= PCIE2_CAP_DEVSTSCTRL2_LTRENAB;
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, PCIE2_CAP_DEVSTSCTRL2_OFFSET);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, devstsctr2);
            self.pcie2_write32(BCMN_CORE_PCIE2_LTR_STATE, PCIE2_LTR_ACTIVE);
            self.io.fsleep(1000);
            self.pcie2_write32(BCMN_CORE_PCIE2_LTR_STATE, PCIE2_LTR_SLEEP);
            self.io.fsleep(1000);
        }
    }

    fn pciedev_reg_pm_clk_period(&mut self) {
        let core_rev = self.cores[self.drv_pcie2.core.unwrap()].id.rev;
        if core_rev <= 13 {
            let alp_khz = self.pmu_get_alp_clock() / 1000;
            let pm_value = (1000000 * 2) / alp_khz;
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDADDR, PCIE2_PVT_REG_PM_CLK_PERIOD);
            self.pcie2_write32(BCMN_CORE_PCIE2_CONFIGINDDATA, pm_value);
        }
    }

    /// `bcmn_core_pcie2_up`
    fn core_pcie2_up(&mut self) {
        let err = self.io.pcie_set_readrq(self.drv_pcie2.reqsize);
        if err != 0 {
            hw_err!("bcma: Error setting PCI_EXP_DEVCTL_READRQ: {}\n", err);
        }
    }

    // ---- sprom.c ----

    fn sprom_ext_available(&mut self) -> bool {
        let rev = self.cores[self.drv_cc.core].id.rev;
        if rev >= 31 {
            if self.drv_cc.capabilities & BCMN_CC_CAP_SPROM == 0 {
                return false;
            }
            let srom_control = self.cc_read32(BCMN_CC_SROM_CONTROL);
            return srom_control & BCMN_CC_SROM_CONTROL_PRESENT != 0;
        }
        let _ = self.cc_read32(BCMN_CC_CHIPSTAT);
        true
    }

    /// `bcmn_sprom_get` for an external SPROM (the BCM4360 board's case).
    pub fn sprom_get(&mut self) -> Result<(), i32> {
        const SIZES: [usize; 3] =
            [SSBN_SPROMSIZE_WORDS_R4 as usize, SSBN_SPROMSIZE_WORDS_R10 as usize, SSBN_SPROMSIZE_WORDS_R11 as usize];
        let offset = BCMN_CC_SPROM;
        if !self.sprom_ext_available() {
            hw_err!("bcma: no external SPROM; OTP and platform SPROM are not supported\n");
            return Err(-EOPNOTSUPP);
        }
        let mut buf = [0u16; SSBN_SPROMSIZE_WORDS_R11 as usize];
        let mut err = Err(-ENOENT);
        let mut words = 0;
        for &n in SIZES.iter() {
            buf.iter_mut().for_each(|w| *w = 0);
            for i in 0..n {
                buf[i] = self.read16(self.drv_cc.core, offset + (i as u32) * 2);
            }
            err = self.sprom_valid(&buf[..n]);
            if err.is_ok() {
                words = n;
                break;
            }
        }
        match err {
            Err(e) => {
                hw_warn!("bcma: Invalid SPROM read from the PCIe card\n");
                Err(e)
            }
            Ok(()) => {
                if self.sprom.revision == 11 {
                    sprom::extract_r11(&mut self.sprom, &buf[..words]);
                } else {
                    hw_err!("bcma: SPROM revision {} is not supported by this port\n", self.sprom.revision);
                    return Err(-EOPNOTSUPP);
                }
                Ok(())
            }
        }
    }

    fn sprom_valid(&mut self, sprom: &[u16]) -> Result<(), i32> {
        sprom::check_crc(sprom)?;
        let revision = (sprom[sprom.len() - 1] as u32 & SSBN_SPROM_REVISION_REV) as u8;
        if !(8..=11).contains(&revision) {
            hw_err!("bcma: Unsupported SPROM revision: {}\n", revision);
            return Err(-ENOENT);
        }
        self.sprom.revision = revision;
        hw_info!("bcma: Found SPROM revision {}\n", revision);
        Ok(())
    }
}

struct Erom {
    pos: usize,
}

pub(crate) const fn errno_proto() -> i32 {
    -EPROTO
}

pub(crate) const fn errno_inval() -> i32 {
    -EINVAL
}
