// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `main.c`: the D11 core's reset, attach, init, start,
//! stop and exit, the chip init, GPIO, TX FIFOs, band and width switching,
//! the SHM accessors, host flags, MAC suspend and the QoS upload.
//!
//! What the C code does with mac80211, interrupts, work items, LEDs and
//! skbs is the Linux glue's; each such place says so in a `// glue:` line.


use super::*;

// Module parameters, at their defaults.
const MODPARAM_HWPCTL: i32 = 0;
const MODPARAM_TXBF: i32 = 0;
const MODPARAM_BTCOEX: i32 = 1;
const MODPARAM_RX_LAZY: u32 = 300;
/// `enum b43_verbosity` (main.h)
const B43_VERBOSITY_INFO: i32 = 2;
const B43_VERBOSITY_DEBUG: i32 = 3;
/// `b43_modparam_verbose`, at `B43_VERBOSITY_DEFAULT` (no `B43_DEBUG`)
const B43_MODPARAM_VERBOSE: i32 = B43_VERBOSITY_INFO;

/// `B43_BFH_FEM_BT` (b43.h)
const B43_BFH_FEM_BT: u32 = 0x0040;

/// `b43_ofdm_hw_rates` (rates.h)
pub static B43_OFDM_HW_RATES: [u8; 8] = [
    B43_OFDM_RATE_6MB as u8,
    B43_OFDM_RATE_9MB as u8,
    B43_OFDM_RATE_12MB as u8,
    B43_OFDM_RATE_18MB as u8,
    B43_OFDM_RATE_24MB as u8,
    B43_OFDM_RATE_36MB as u8,
    B43_OFDM_RATE_48MB as u8,
    B43_OFDM_RATE_54MB as u8,
];

/// `read_poll_timeout_atomic(b43_read16, v, cond(v), delay_us, timeout_us,
/// false, dev, reg)`: whether `cond` held, and the last value read.
fn b43_poll16_atomic(dev: &mut Dev, reg: u16, cond: impl Fn(u16) -> bool, delay_us: u32, timeout_us: u64) -> (bool, u16) {
    poll_atomic(dev, delay_us, timeout_us, false, |d| b43_read16(d, reg), cond)
}

/// C: main.c:663
pub fn b43_shm_read32(dev: &mut Dev, routing: u16, offset: u16) -> u32 {
    let mut offset = offset;
    if routing == B43_SHM_SHARED {
        warn_on(offset & 0x0001 != 0);
        if offset & 0x0003 != 0 {
            // Unaligned access
            b43_shm_control_word(dev, routing, offset >> 2);
            let mut ret = b43_read16(dev, B43_MMIO_SHM_DATA_UNALIGNED) as u32;
            b43_shm_control_word(dev, routing, (offset >> 2) + 1);
            ret |= (b43_read16(dev, B43_MMIO_SHM_DATA) as u32) << 16;
            return ret;
        }
        offset >>= 2;
    }
    b43_shm_control_word(dev, routing, offset);
    b43_read32(dev, B43_MMIO_SHM_DATA)
}

/// C: main.c:686
pub fn b43_shm_read16(dev: &mut Dev, routing: u16, offset: u16) -> u16 {
    let mut offset = offset;
    if routing == B43_SHM_SHARED {
        warn_on(offset & 0x0001 != 0);
        if offset & 0x0003 != 0 {
            // Unaligned access
            b43_shm_control_word(dev, routing, offset >> 2);
            return b43_read16(dev, B43_MMIO_SHM_DATA_UNALIGNED);
        }
        offset >>= 2;
    }
    b43_shm_control_word(dev, routing, offset);
    b43_read16(dev, B43_MMIO_SHM_DATA)
}

/// C: main.c:707
pub fn b43_shm_write32(dev: &mut Dev, routing: u16, offset: u16, value: u32) {
    let mut offset = offset;
    if routing == B43_SHM_SHARED {
        warn_on(offset & 0x0001 != 0);
        if offset & 0x0003 != 0 {
            // Unaligned access
            b43_shm_control_word(dev, routing, offset >> 2);
            b43_write16(dev, B43_MMIO_SHM_DATA_UNALIGNED, (value & 0xFFFF) as u16);
            b43_shm_control_word(dev, routing, (offset >> 2) + 1);
            b43_write16(dev, B43_MMIO_SHM_DATA, ((value >> 16) & 0xFFFF) as u16);
            return;
        }
        offset >>= 2;
    }
    b43_shm_control_word(dev, routing, offset);
    b43_write32(dev, B43_MMIO_SHM_DATA, value);
}

/// C: main.c:727
pub fn b43_shm_write16(dev: &mut Dev, routing: u16, offset: u16, value: u16) {
    let mut offset = offset;
    if routing == B43_SHM_SHARED {
        warn_on(offset & 0x0001 != 0);
        if offset & 0x0003 != 0 {
            // Unaligned access
            b43_shm_control_word(dev, routing, offset >> 2);
            b43_write16(dev, B43_MMIO_SHM_DATA_UNALIGNED, value);
            return;
        }
        offset >>= 2;
    }
    b43_shm_control_word(dev, routing, offset);
    b43_write16(dev, B43_MMIO_SHM_DATA, value);
}

/// `b43_hostf_regs`: the HOSTFn cells, which are not contiguous.
pub static B43_HOSTF_REGS: [u16; 5] = [
    B43_SHM_SH_HOSTF1,
    B43_SHM_SH_HOSTF2,
    B43_SHM_SH_HOSTF3,
    B43_SHM_SH_HOSTF4,
    B43_SHM_SH_HOSTF5,
];

/// C: main.c:754. Writes one HOSTFn word as it stands.
pub fn b43_mhf_write(dev: &mut Dev, slot: u32) {
    if warn_on(slot as usize >= B43_HOSTF_REGS.len()) {
        return;
    }
    let value = dev.mhfs[slot as usize];
    b43_shm_write16(dev, B43_SHM_SHARED, B43_HOSTF_REGS[slot as usize], value);
}

/// C: main.c:767
pub fn b43_mhf_maskset(dev: &mut Dev, slot: u32, mask: u16, set: u16) {
    if warn_on(slot as usize >= B43_HOSTF_REGS.len()) {
        return;
    }
    let old = dev.mhfs[slot as usize];
    dev.mhfs[slot as usize] = (old & mask) | set;
    if !dev.mhf_hold && dev.mhfs[slot as usize] != old {
        b43_mhf_write(dev, slot);
    }
}

/// C: main.c:781
pub fn b43_hf_read(dev: &mut Dev) -> u64 {
    (dev.mhfs[2] as u64) << 32 | (dev.mhfs[1] as u64) << 16 | dev.mhfs[0] as u64
}

/// C: main.c:787
pub fn b43_hf_write(dev: &mut Dev, value: u64) {
    b43_mhf_maskset(dev, 0, 0, (value & 0xFFFF) as u16);
    b43_mhf_maskset(dev, 1, 0, ((value >> 16) & 0xFFFF) as u16);
    b43_mhf_maskset(dev, 2, 0, ((value >> 32) & 0xFFFF) as u16);
}

/// C: main.c:1035
pub fn b43_txbf_write_slot(dev: &mut Dev, slot: u32) {
    let addr = dev.txbf[slot as usize].addr;
    let width = dev.conf.chandef.width;
    let b = (dev.txbf_base as u32).wrapping_mul(2).wrapping_add(slot.wrapping_mul(0x20)) as u16;
    let mut w0c: u16 = 0x000d;

    if width == NL80211_CHAN_WIDTH_80 {
        w0c |= 0x4000;
    } else if width == NL80211_CHAN_WIDTH_40 {
        w0c |= 0x2000;
    }

    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x08), 0x0015);
    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x0a), 0x0002);
    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x0c), w0c);
    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x12), u16::from_le_bytes([addr[0], addr[1]]));
    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x14), u16::from_le_bytes([addr[2], addr[3]]));
    b43_shm_write16(dev, B43_SHM_SHARED, b.wrapping_add(0x16), u16::from_le_bytes([addr[4], addr[5]]));
}

/// C: main.c:1063
pub fn b43_txbf_set_row(dev: &mut Dev, row: u8, slot: i32) {
    let off = (B43_SHM_SH_AMT_INFO as u32).wrapping_add(row as u32 * 2) as u16;
    let mut v = b43_shm_read16(dev, B43_SHM_SHARED, off) & 0x0fff;

    if slot >= 0 {
        v |= (B43_AMT_INFO_TXBF | field_prep(B43_AMT_INFO_TXBF_SLOT, slot as u32)) as u16;
    }
    b43_shm_write16(dev, B43_SHM_SHARED, off, v);
}

/// C: main.c:1081
pub fn b43_txbf_init(dev: &mut Dev) {
    for i in 0..B43_TXBF_SLOTS as usize {
        // glue: WRITE_ONCE(bsta->txbf_slot, 0) on the station of each used
        // link (dev.txbf[i].used).
        dev.txbf[i].used = false;
    }
    dev.txbf_base = 0;
    if MODPARAM_TXBF == 0
        || dev.phy.r#type as u32 != B43_PHYTYPE_AC
        || !dev.fw_layout.txbf
        || dev.txchain.count_ones() < 2
    {
        return;
    }

    let base = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_TXBF_BLK);
    if base == 0 || base as u32 >= 0x1000 - B43_TXBF_CTL / 2 {
        return;
    }
    b43_shm_write16(
        dev,
        B43_SHM_SHARED,
        (base as u32 * 2 + B43_TXBF_SOUNDING) as u16,
        B43_TXBF_SOUNDING_DEFAULT as u16,
    );
    b43_shm_write16(dev, B43_SHM_SHARED, (base as u32 * 2 + B43_TXBF_CTL) as u16, 0);
    dev.txbf_base = base;
    hw_dbg!("TX beamforming block at 0x{:04x}\n", base);
}

/// C: main.c:1163
pub fn b43_txbf_update_slots(dev: &mut Dev) {
    for i in 0..B43_TXBF_SLOTS {
        if dev.txbf_base != 0 && dev.txbf[i as usize].used {
            b43_txbf_write_slot(dev, i);
        }
    }
}

/// C: main.c:1784
pub fn b43_power_saving_ctl_bits(dev: &mut Dev, ps_flags: u32) {
    warn_on((ps_flags & B43_PS_ENABLED) != 0 && (ps_flags & B43_PS_DISABLED) != 0);
    warn_on((ps_flags & B43_PS_AWAKE) != 0 && (ps_flags & B43_PS_ASLEEP) != 0);

    let hwps = if ps_flags & B43_PS_ENABLED != 0 {
        true
    } else if ps_flags & B43_PS_DISABLED != 0 {
        false
    } else {
        dev.hwps
    };
    let mut awake = if ps_flags & B43_PS_AWAKE != 0 {
        true
    } else if ps_flags & B43_PS_ASLEEP != 0 {
        false
    } else {
        !(dev.ps && hwps) || !dev.ps_tbtt || dev.ps_poll || dev.mac_suspended != 0
    };

    if dev.phy.r#type as u32 == B43_PHYTYPE_HT
        && ps_flags & B43_PS_AWAKE == 0
        && b43_is_mode(dev, NL80211_IFTYPE_AP)
        && !(dev.vif.present && dev.vif.enable_beacon)
    {
        awake = false;
    }

    let old = b43_read32(dev, B43_MMIO_MACCTL);
    let mut macctl = old;
    if hwps {
        macctl |= B43_MACCTL_HWPS;
    } else {
        macctl &= !B43_MACCTL_HWPS;
    }
    if awake {
        macctl |= B43_MACCTL_AWAKE;
    } else {
        macctl &= !B43_MACCTL_AWAKE;
    }
    if macctl == old {
        return;
    }
    b43_macctl_write(dev, macctl);
    // Commit write
    b43_read32(dev, B43_MMIO_MACCTL);
    // Wait for the microcode to wake up: read_poll_timeout_atomic(
    // b43_shm_read16, ucstat, ucstat != SLEEP, 10, 1000, false, ...).
    if awake && dev.core_rev >= 5 {
        poll_atomic(
            dev,
            10,
            1000,
            false,
            |d| b43_shm_read16(d, B43_SHM_SHARED, B43_SHM_SH_UCODESTAT),
            |u| u != B43_SHM_SH_UCODESTAT_SLEEP,
        );
    }
}

/// `b43_bcm43142_phy_pll_ctl` (main.c)
fn b43_bcm43142_phy_pll_ctl(dev: &mut Dev, on: bool) {
    if on {
        b43_maskset16(dev, B43_MMIO_PSM_CORECTLSTS, 0xffff, B43_PSM_CORECTLSTS_PHY_PLL_REQ as u16);
        b43_read16(dev, B43_MMIO_PSM_CORECTLSTS);
    } else {
        b43_maskset16(dev, B43_MMIO_PSM_CORECTLSTS, !(B43_PSM_CORECTLSTS_PHY_PLL_REQ as u16), 0);
    }
    b43_read16(dev, B43_MMIO_PSM_CORECTLSTS);
}

/// C: main.c:1901
pub fn b43_bcma_phy_reset(dev: &mut Dev) {
    // Put PHY into reset
    let mut flags = aread32(dev, bcma::BCMN_IOCTL);
    flags |= B43_BCMA_IOCTL_PHY_RESET;
    flags |= if dev.phy.bw_clkbits != 0 { dev.phy.bw_clkbits } else { B43_BCMA_IOCTL_PHY_BW_20MHZ };
    if b43_is_ac_core(dev) {
        flags |= bcma::BCMN_IOCTL_FGC;
    }
    awrite32(dev, bcma::BCMN_IOCTL, flags);
    udelay(dev, 2);

    b43_phy_take_out_of_reset(dev);
}

/// C: main.c:1922
pub fn b43_bcma_wireless_core_reset(dev: &mut Dev, gmode: bool) {
    let req = B43_BCMA_CLKCTLST_80211_PLL_REQ | B43_BCMA_CLKCTLST_PHY_PLL_REQ;
    let status = B43_BCMA_CLKCTLST_80211_PLL_ST | B43_BCMA_CLKCTLST_PHY_PLL_ST;

    let mut flags = B43_BCMA_IOCTL_PHY_CLKEN;
    if gmode {
        flags |= B43_BCMA_IOCTL_GMODE;
    }
    b43_device_enable(dev, flags);
    // Not in b43-next: the core of a wedged chip is not touched.
    if dev.bus.wedged {
        return;
    }

    if dev.chip_id as u32 == bcma::BCMN_CHIP_ID_BCM43142 {
        let hdr = (B43_MMIO_PSM_PHY_HDR - 0x400) / 2;

        b43_shm_write16(dev, B43_SHM_HW, hdr, 0x4000 | B43_PSM_HDR_MAC_PHY_CLOCK_EN as u16);
        b43_shm_write16(dev, B43_SHM_HW, hdr, B43_PSM_HDR_MAC_PHY_CLOCK_EN as u16);
    }

    if b43_is_ac_core(dev) {
        // A u16 in the C code: the IOCTL's upper half is written back as 0.
        let mut tmp: u16;

        tmp = aread32(dev, bcma::BCMN_IOCTL) as u16;
        tmp &= !(B43_BCMA_IOCTL_DAC as u16);
        tmp |= 0x100;
        awrite32(dev, bcma::BCMN_IOCTL, tmp as u32);

        tmp = aread32(dev, bcma::BCMN_IOCTL) as u16;
        tmp &= !(B43_BCMA_IOCTL_PHY_CLKEN as u16);
        awrite32(dev, bcma::BCMN_IOCTL, tmp as u32);

        tmp = aread32(dev, bcma::BCMN_IOCTL) as u16;
        tmp |= B43_BCMA_IOCTL_PHY_CLKEN as u16;
        awrite32(dev, bcma::BCMN_IOCTL, tmp as u32);
    }

    dev.bus.core_set_clockmode(dev.core, ClkMode::Fast);
    b43_bcma_phy_reset(dev);
    if dev.chip_id as u32 == bcma::BCMN_CHIP_ID_BCM43142 {
        b43_bcm43142_phy_pll_ctl(dev, true);
    } else if !b43_is_ac_core(dev) || (dev.bus.read32(dev.core, bcma::BCMN_CLKCTLST) & status) != status {
        dev.bus.core_pll_ctl(dev.core, req, status, true);
    }
}

/// C: main.c:2001
pub fn b43_wireless_core_reset(dev: &mut Dev, gmode: bool) {
    b43_bcma_wireless_core_reset(dev, gmode);
    if dev.bus.wedged {
        return;
    }

    // Turn Analog ON, but only if we already know the PHY-type.
    if dev.phy.ops {
        b43_phy_ac_op_switch_analog(dev, true);
    }

    let mut macctl = b43_read32(dev, B43_MMIO_MACCTL);
    macctl &= !B43_MACCTL_GMODE;
    if gmode {
        macctl |= B43_MACCTL_GMODE;
    }
    macctl |= B43_MACCTL_IHR_ENABLED;
    if b43_is_ac_core(dev) {
        macctl |= B43_MACCTL_AWAKE;
    }
    b43_macctl_write(dev, macctl);
}

/// C: main.c:2615. A rate's slot in the direct and basic maps.
pub fn b43_rate_map_slot(hw_value: u16, direct: &mut u16, basic: &mut u16) -> u16 {
    if b43_is_cck_rate(hw_value as i32) {
        *direct = B43_SHM_SH_CCKDIRECT;
        *basic = B43_SHM_SH_CCKBASIC;
        return (b43_plcp_get_ratecode_cck(hw_value as u8) & 0xF) as u16;
    }
    *direct = B43_SHM_SH_OFDMDIRECT;
    *basic = B43_SHM_SH_OFDMBASIC;
    (b43_plcp_get_ratecode_ofdm(hw_value as u8) & 0xF) as u16
}

/// C: main.c:2628. The byte offset of the rate block the direct map points
/// a rate at.
pub fn b43_rate_block(dev: &mut Dev, hw_value: u16) -> u16 {
    let mut direct = 0u16;
    let mut basic = 0u16;

    let slot = b43_rate_map_slot(hw_value, &mut direct, &mut basic);
    let ptr = b43_shm_read16(dev, B43_SHM_SHARED, direct.wrapping_add(slot.wrapping_mul(2)));
    ptr.wrapping_mul(2)
}

/// C: main.c:3051
pub fn b43_gpio_init_ac(dev: &mut Dev) {
    // b43_leds_gpio_mask(dev->wl)
    let leds = dev.leds_gpio_mask;
    let mut gated = 0u32;

    if dev.bus.sprom.leddc_on_time != 0 && dev.bus.sprom.leddc_off_time != 0 {
        gated = leds;
    }

    b43_macctl_maskset(dev, !B43_MACCTL_GPOUTSMSK, 0);
    b43_write16(dev, B43_MMIO_GPIO_MASK, 0);

    dev.bus.chipco_gpio_control(leds, 0);
    dev.bus.cc_maskset32(bcma::BCMN_CC_GPIOTOUTM, !leds, gated);
    // b43_leds_gpio_activelow(dev->wl)
    let activelow = dev.leds_gpio_activelow;
    dev.bus.chipco_gpio_out(leds, activelow);
    dev.bus.chipco_gpio_outen(leds, leds);
}

/// `b43_4313_p250` (main.c)
fn b43_4313_p250(dev: &Dev) -> bool {
    (dev.bus.sprom.boardflags_hi as u32 & B43_BFH_FEM_BT) != 0 && dev.board_rev >= 0x1250
}

/// `b43_4313_epa` (main.c)
fn b43_4313_epa(dev: &Dev) -> bool {
    dev.chip_id == 0x4313 && (dev.bus.sprom.boardflags_lo as u32 & B43_BFL_FEM) != 0
}

/// `b43_4313_hostflags` (main.c)
fn b43_4313_hostflags(dev: &mut Dev) {
    if dev.chip_id != 0x4313 {
        return;
    }
    if dev.bus.sprom.boardflags2_lo & 0x4000 == 0 {
        b43_mhf_maskset(dev, 3, 0xffff, 0x0040);
    }
    b43_mhf_maskset(dev, 4, 0xffff, 0x0080);
    if b43_4313_epa(dev) && !b43_4313_p250(dev) {
        b43_mhf_maskset(dev, 3, !(B43_MHF4_EXTPA_ENABLE as u16), B43_MHF4_EXTPA_ENABLE as u16);
    } else if dev.bus.sprom.boardflags_hi as u32 & B43_BFH_FEM_BT != 0 {
        b43_mhf_maskset(dev, 4, !(B43_MHF5_4313_GPIOCTRL as u16), B43_MHF5_4313_GPIOCTRL as u16);
    }
}

/// C: main.c:3106
pub fn b43_gpio_init(dev: &mut Dev) -> i32 {
    // b43_leds_gpio_mask(dev->wl)
    let leds = dev.leds_gpio_mask;

    if b43_is_ac_core(dev) {
        b43_gpio_init_ac(dev);
        return 0;
    }

    b43_macctl_maskset(dev, !B43_MACCTL_GPOUTSMSK, 0);
    b43_maskset16(dev, B43_MMIO_GPIO_MASK, !0, (0xF | leds) as u16);

    let mut mask: u32 = 0x0000001F | leds;
    let mut set: u32 = 0x0000000F | leds;
    if dev.chip_id == 0x4301 {
        mask |= 0x0060;
        set |= 0x0060;
    } else if dev.chip_id == 0x5354 {
        // Don't allow overtaking buttons GPIOs
        set &= 0x2;
    }

    if b43_4313_epa(dev) {
        mask |= 0x0040;
        set |= 0x0040;
        if b43_4313_p250(dev) {
            mask |= 0x0020;
            set |= 0x0020;
        }
    }
    if dev.bus.sprom.boardflags_lo as u32 & B43_BFL_PACTRL != 0 {
        // PA is controlled by gpio 9, let ucode handle it
        let v = b43_read16(dev, B43_MMIO_GPIO_MASK) | 0x0200;
        b43_write16(dev, B43_MMIO_GPIO_MASK, v);
        mask |= 0x0200;
        set |= 0x0200;
    }

    dev.bus.chipco_gpio_control(mask, set);

    0
}

/// C: main.c:3187
pub fn b43_gpio_cleanup(dev: &mut Dev) {
    dev.bus.chipco_gpio_control(!0, 0);
}

/// C: main.c:3210
pub fn b43_mac_resume(dev: &mut Dev) {
    b43_macctl_maskset(dev, !0, B43_MACCTL_ENABLED);
    b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_MAC_SUSPENDED);
    // Commit writes
    b43_read32(dev, B43_MMIO_MACCTL);
    b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
    b43_power_saving_ctl_bits(dev, 0);
}

/// C: main.c:3221
pub fn b43_mac_enable(dev: &mut Dev) {
    dev.mac_suspended -= 1;
    warn_on(dev.mac_suspended < 0);
    if dev.mac_suspended == 0 {
        b43_mac_resume(dev);
    }
}

/// C: main.c:3243
pub fn b43_mac_request_suspend(dev: &mut Dev) -> bool {
    warn_on(dev.mac_suspended < 0);

    if dev.mac_suspended == 0 {
        b43_power_saving_ctl_bits(dev, B43_PS_AWAKE);
        b43_macctl_maskset(dev, !B43_MACCTL_ENABLED, 0);
        // force pci to flush the write
        b43_read32(dev, B43_MMIO_MACCTL);
        // Spin briefly first (read_poll_timeout_atomic, 10 us, 350 us), then
        // poll with a sleep (read_poll_timeout, 50 us, 100 ms).
        if !poll32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_MAC_SUSPENDED, B43_IRQ_MAC_SUSPENDED, 10, 350) {
            let start = ktime_us(dev);
            let suspended = loop {
                let tmp = b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
                if tmp & B43_IRQ_MAC_SUSPENDED != 0 {
                    break true;
                }
                if ktime_us(dev).wrapping_sub(start) > 100 * 1000 {
                    break b43_read32(dev, B43_MMIO_GEN_IRQ_REASON) & B43_IRQ_MAC_SUSPENDED != 0;
                }
                usleep_range(dev, (50 >> 2) + 1, 50);
            };
            if !suspended {
                hw_err!("MAC suspend failed\n");
                // Not in b43-next.
                dev.mac_unresponsive = true;
                return false;
            }
        }
        dev.mac_unresponsive = false;
    }
    true
}

/// C: main.c:3275
pub fn b43_mac_try_suspend(dev: &mut Dev) -> bool {
    if !b43_mac_request_suspend(dev) {
        // Cancel the request before returning to the running MAC.
        b43_mac_resume(dev);
        return false;
    }
    dev.mac_suspended += 1;
    true
}

/// C: main.c:3286
pub fn b43_mac_suspend(dev: &mut Dev) {
    b43_mac_request_suspend(dev);
    dev.mac_suspended += 1;
}

/// C: main.c:3294
pub fn b43_mac_phy_clock_set(dev: &mut Dev, on: bool) {
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    if on {
        tmp |= B43_BCMA_IOCTL_MACPHYCLKEN;
    } else {
        tmp &= !B43_BCMA_IOCTL_MACPHYCLKEN;
    }
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
}

/// C: main.c:3323 (brcms_b_switch_macfreq)
pub fn b43_mac_switch_freq(dev: &mut Dev, spurmode: u8) {
    let chip_id = dev.chip_id as u32;
    let ty = dev.phy.r#type as u32;

    if chip_id == bcma::BCMN_CHIP_ID_BCM4352 || chip_id == bcma::BCMN_CHIP_ID_BCM4360 {
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_LOW, 0x6662);
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_HIGH, 0x6);
    } else if chip_id == bcma::BCMN_CHIP_ID_BCM4331 {
        let low = match spurmode {
            2 => 0x1862, // 168 Mhz: 2^26/168 = 0x61862
            1 => 0x3e70, // 164 Mhz: 2^26/164 = 0x63e70
            _ => 0x6666, // 160 Mhz: 2^26/160 = 0x66666
        };
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_LOW, low);
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_HIGH, 0x6);
    } else if chip_id == bcma::BCMN_CHIP_ID_BCM43131
        || chip_id == bcma::BCMN_CHIP_ID_BCM43217
        || chip_id == bcma::BCMN_CHIP_ID_BCM43222
        || chip_id == bcma::BCMN_CHIP_ID_BCM43224
        || chip_id == bcma::BCMN_CHIP_ID_BCM43225
        || chip_id == bcma::BCMN_CHIP_ID_BCM43227
        || chip_id == bcma::BCMN_CHIP_ID_BCM43228
    {
        let low = match spurmode {
            2 => 0x2082, // 126 Mhz
            1 => 0x5341, // 123 Mhz
            _ => 0x8889, // 120 Mhz
        };
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_LOW, low);
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_HIGH, 0x8);
    } else if ty == B43_PHYTYPE_LCN40 {
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_LOW, 0x8E83);
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_HIGH, 0xA);
    } else if ty == B43_PHYTYPE_LCN {
        let low = match spurmode {
            1 => 0x7CE0, // 82 Mhz
            _ => 0xCCCD, // 80 Mhz
        };
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_LOW, low);
        b43_write16(dev, B43_MMIO_TSF_CLK_FRAC_HIGH, 0xC);
    }
}

/// C: main.c:3491
pub fn b43_rate_memory_write(dev: &mut Dev, rate: u16, is_ofdm: i32) {
    let offset: u16 = if is_ofdm != 0 {
        0x480 + (b43_plcp_get_ratecode_ofdm(rate as u8) & 0x000F) as u16 * 2
    } else {
        0x4C0 + (b43_plcp_get_ratecode_cck(rate as u8) & 0x000F) as u16 * 2
    };
    let v = b43_shm_read16(dev, B43_SHM_SHARED, offset);
    b43_shm_write16(dev, B43_SHM_SHARED, offset + 0x20, v);
}

/// C: main.c:3506
pub fn b43_rate_memory_init(dev: &mut Dev) {
    let ty = dev.phy.r#type as u32;

    match ty {
        B43_PHYTYPE_G | B43_PHYTYPE_N | B43_PHYTYPE_LP | B43_PHYTYPE_HT | B43_PHYTYPE_B => {
            if ty != B43_PHYTYPE_B {
                b43_rate_memory_write(dev, B43_OFDM_RATE_6MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_9MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_12MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_18MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_24MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_36MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_48MB as u16, 1);
                b43_rate_memory_write(dev, B43_OFDM_RATE_54MB as u16, 1);
            }
            b43_rate_memory_write(dev, B43_CCK_RATE_1MB as u16, 0);
            b43_rate_memory_write(dev, B43_CCK_RATE_2MB as u16, 0);
            b43_rate_memory_write(dev, B43_CCK_RATE_5MB as u16, 0);
            b43_rate_memory_write(dev, B43_CCK_RATE_11MB as u16, 0);
        }
        // The AC and LCN microcodes reach their rate blocks through the
        // direct and basic maps.
        B43_PHYTYPE_AC | B43_PHYTYPE_LCN | B43_PHYTYPE_LCN40 => {}
        _ => {
            warn_on(true);
        }
    }
}

/// C: main.c:3546
pub fn b43_set_phytxctl_defaults(dev: &mut Dev) {
    let mut ctl: u16 = 0;
    let ty = dev.phy.r#type as u32;

    if !dev.fw_layout.phytxctl_shm || ty == B43_PHYTYPE_LCN {
        return;
    }

    ctl |= B43_TXH_PHY_ENC_CCK as u16;
    ctl |= b43_antenna_to_phyctl(dev, B43_ANTENNA_DEFAULT);
    let mut beacon = ctl;
    if ty != B43_PHYTYPE_LCN40 && ty != B43_PHYTYPE_LP {
        beacon |= B43_TXH_PHY_TXPWR as u16;
    }

    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL, beacon);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_ACKCTSPHYCTL, ctl);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRPHYCTL, ctl);
}

/// C: main.c:3592
pub fn b43_ofdm_pctl1_update(dev: &mut Dev) {
    for i in 0..B43_OFDM_HW_RATES.len() {
        let cell = b43_rate_block(dev, B43_OFDM_HW_RATES[i] as u16).wrapping_add(B43_RT_OFDM_PCTL1 as u16);
        let mut val = b43_shm_read16(dev, B43_SHM_SHARED, cell);

        if dev.phy.r#type as u32 != B43_PHYTYPE_AC {
            val = (val & !(B43_TXH_PHY1_MODE as u16)) | B43_TXH_PHY1_MODE_SISO as u16;
        }
        b43_shm_write16(dev, B43_SHM_SHARED, cell, val);
    }
}

const B43_TXFIFO_CHAIN_RETRIES: u32 = 21;
const B43_TXFIFO_BLOCKS_REV42: u32 = 42;
const B43_TXFIFO_CHAIN_GO: u16 = 0x8000;
const B43_TXFIFO_CHAIN_CMD: u16 = 0x0007;

/// C: main.c:3704
pub fn b43_txfifo_alloc(dev: &mut Dev, rqpri: u16, txptr: u16, def: u16, aux: u16, sel: u16) {
    b43_write16(dev, B43_MMIO_XMTFIFORQPRI, rqpri);
    b43_write16(dev, B43_MMIO_XMTTPLATETXPTR, txptr);
    b43_write16(dev, B43_MMIO_XMTFIFODEF, def);
    b43_write16(dev, B43_MMIO_XMTFIFO_54E, aux);
    b43_write16(dev, B43_MMIO_XMTTPLATEPTR, 0x740c);
    b43_write16(dev, B43_MMIO_XMTFIFOPRIRDY, sel);
}

/// C: main.c:3715
pub fn b43_txfifo_init_rev42(dev: &mut Dev) -> i32 {
    let n = B43_TXFIFO_BLOCKS_REV42;

    b43_write16(dev, B43_MMIO_XMTFIFOFLUSH, 0x0600);
    b43_write16(dev, B43_MMIO_XMTFIFOCMD, 0x0005);
    b43_poll16_atomic(dev, B43_MMIO_XMTFIFOCMD, |v| (v & 0x0001) == 0, 10, 1000);
    if b43_read16(dev, B43_MMIO_XMTFIFOCMD) & 0x0001 != 0 {
        return -ETIMEDOUT;
    }

    b43_txfifo_alloc(dev, 0x002a, 0x002a, 0x002a, 0x262a, 0x17);
    for fifo in 0..6u16 {
        b43_txfifo_alloc(dev, 0x05d6, 0x0020, 0x000b, 0x1216, 0x10 | fifo);
    }

    for i in 0..n {
        b43_write16(dev, B43_MMIO_AGGFIFODATA2, i as u16);
        b43_write16(dev, B43_MMIO_AGGFIFODATA3, core::cmp::min(i + 2, n - 1) as u16);
        b43_write16(dev, B43_MMIO_AGGFIFODATA1, core::cmp::min(3u32, n - i) as u16);
        b43_write16(dev, B43_MMIO_AGGFIFODATA0, B43_TXFIFO_CHAIN_GO | ((i as u16) << 4) | B43_TXFIFO_CHAIN_CMD);
        let (ok, v) = b43_poll16_atomic(
            dev,
            B43_MMIO_AGGFIFODATA0,
            |v| (v & B43_TXFIFO_CHAIN_CMD) == 0,
            10,
            10 * B43_TXFIFO_CHAIN_RETRIES as u64,
        );
        if !ok && (v & B43_TXFIFO_CHAIN_GO) != 0 {
            return -ETIMEDOUT;
        }
    }
    0
}

/// C: main.c:3760
pub fn b43_aqm_init_rev42(dev: &mut Dev) {
    for i in 0..4u16 {
        b43_write16(dev, B43_MMIO_AQMCONFIG, (i << 4) | 0x0002);
    }
    b43_write16(dev, B43_MMIO_AQMAGGPARAMS, 0x103f);
    b43_write16(dev, B43_MMIO_AQMMAXIDX, 0x0040);
    b43_write16(dev, B43_MMIO_AQMMAXAGGLEN_LO, 0xffff);
    b43_write16(dev, B43_MMIO_AQMMAXAGGLEN_HI, 0x0000);
    b43_write16(dev, B43_MMIO_AQMMINMPDULEN, 0x0000);
}

const B43_RT_ACK_TIME: u16 = 6;
const B43_RT_BA_TIME: u16 = 16;
const B43_RT_RTS_TIME: u16 = 18;
const B43_SIFS_5GHZ: u16 = 16;

/// C: main.c:3791
pub fn b43_bsinit_ac(dev: &mut Dev) {
    static RATES: [u8; 8] = [
        B43_OFDM_RATE_6MB as u8,
        B43_OFDM_RATE_9MB as u8,
        B43_OFDM_RATE_12MB as u8,
        B43_OFDM_RATE_18MB as u8,
        B43_OFDM_RATE_24MB as u8,
        B43_OFDM_RATE_36MB as u8,
        B43_OFDM_RATE_48MB as u8,
        B43_OFDM_RATE_54MB as u8,
    ];

    b43_shm_write16(dev, B43_SHM_SHARED, 0x000c, 0x00c0);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_EDCFSTAT, 0x000a);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x17d2, 0x042b);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x17d4, 0x0100);

    for i in 0..RATES.len() {
        let rate = RATES[i];
        let signal = b43_plcp_get_ratecode_ofdm(rate);
        let block = b43_rate_block(dev, rate as u16);

        if rate as u32 == B43_OFDM_RATE_9MB {
            b43_shm_write16(dev, B43_SHM_SHARED, block, 0x0014);
            b43_shm_write16(dev, B43_SHM_SHARED, block.wrapping_add(2), 0x01c0 | signal as u16);
            b43_shm_write16(dev, B43_SHM_SHARED, block.wrapping_add(4), 0x0002);
        }
        b43_shm_write16(
            dev,
            B43_SHM_SHARED,
            block.wrapping_add(B43_RT_ACK_TIME),
            B43_SIFS_5GHZ.wrapping_add(b43_ofdm_airtime(rate, 14)),
        );
        b43_shm_write16(
            dev,
            B43_SHM_SHARED,
            block.wrapping_add(B43_RT_BA_TIME),
            B43_SIFS_5GHZ.wrapping_add(b43_ofdm_airtime(rate, 32)),
        );
        b43_shm_write16(
            dev,
            B43_SHM_SHARED,
            block.wrapping_add(B43_RT_RTS_TIME),
            B43_SIFS_5GHZ.wrapping_add(b43_ofdm_airtime(rate, 20)),
        );
    }
}

/// C: main.c:3826
pub fn b43_bsinit(dev: &mut Dev) -> i32 {
    // The five words, then the band's initvals (brcms_c_ucode_bsinit()).
    if !dev.mhf_hold {
        for slot in 0..B43_HOSTF_REGS.len() as u32 {
            b43_mhf_write(dev, slot);
        }
    }
    let err = b43_upload_initvals_band(dev);
    if err != 0 {
        return err;
    }
    // The band's initvals have their own SPUWKUP.
    let idle = !dev.operating;
    b43_set_synth_pu_delay(dev, idle);

    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        b43_bsinit_ac(dev);
    }
    0
}

/// C: main.c:3854. The opposite of `b43_chip_init`.
pub fn b43_chip_exit(dev: &mut Dev) {
    b43_phy_exit(dev);
    b43_gpio_cleanup(dev);
}

/// C: main.c:3867
pub fn b43_edcrs_set(dev: &mut Dev) {
    let width: u16 = B43_MMIO_IFSCTL1_EDCRS_20L | B43_MMIO_IFSCTL1_EDCRS_40;
    let mut set: u16 = B43_MMIO_IFSCTL1_EDCRS;

    if !dev.fw_layout.edcrs {
        return;
    }
    if b43_is_40mhz(dev) {
        set |= width;
    }
    let ifsctl1 = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_IFSCTL1);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_IFSCTL1, (ifsctl1 & !width) | set);
    b43_maskset16(dev, B43_MMIO_IFSCTL1, !width, set);
}

/// C: main.c:3890. The MAC half of the chip init.
pub fn b43_chip_init_mac(dev: &mut Dev) {
    b43_write32(dev, 0x0100, 0x01000000);
    if dev.core_rev < 5 {
        b43_write32(dev, 0x010C, 0x01000000);
    }

    b43_macctl_maskset(dev, !B43_MACCTL_INFRA, 0);
    b43_macctl_maskset(dev, !0, B43_MACCTL_INFRA);

    // Probe Response Timeout value
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRMAXTIME, 0);
    if b43_ht_enabled(dev) {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MIMO_MAXSYM, 0xFFFF);
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_WATCHDOG_8TU, 10);
    }
    b43_edcrs_set(dev);

    // Initially set the wireless operation mode.
    b43_adjust_opmode(dev);

    if dev.core_rev < 3 {
        b43_write16(dev, 0x060E, 0x0000);
        b43_write16(dev, 0x0610, 0x8000);
        b43_write16(dev, 0x0604, 0x0000);
        b43_write16(dev, 0x0606, 0x0200);
    } else {
        b43_write32(dev, 0x0188, 0x80000000);
        b43_write32(dev, 0x018C, 0x02000000);
    }
    b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, 0x00004000);
    b43_write32(dev, B43_MMIO_DMA0_IRQ_MASK, 0x0001FC00);
    b43_write32(dev, B43_MMIO_DMA1_IRQ_MASK, 0x0000DC00);
    b43_write32(dev, B43_MMIO_DMA2_IRQ_MASK, 0x0000DC00);
    b43_write32(dev, B43_MMIO_DMA3_IRQ_MASK, 0x0001DC00);
    b43_write32(dev, B43_MMIO_DMA4_IRQ_MASK, 0x0000DC00);
    b43_write32(dev, B43_MMIO_DMA5_IRQ_MASK, 0x0000DC00);

    b43_mac_phy_clock_set(dev, true);

    let delay = if dev.phy.r#type as u32 == B43_PHYTYPE_AC { 1500 } else { 0xE74 };
    b43_write16(dev, B43_MMIO_POWERUP_DELAY, delay);
}

/// C: main.c:3957
pub fn b43_phy_init_tunes(dev: &mut Dev) -> bool {
    dev.phy.r#type as u32 == B43_PHYTYPE_LCN40
}

/// C: main.c:3963. The analog on, the PHY init, then the antenna defaults.
pub fn b43_phy_bringup(dev: &mut Dev) -> i32 {
    b43_phy_ac_op_switch_analog(dev, true);
    let err = b43_phy_init(dev);
    if err != 0 {
        return err;
    }
    if b43_phy_init_tunes(dev) {
        dev.tuned_chandef = dev.conf.chandef;
    }

    // ops->interf_mitigation and ops->set_rx_antenna: NULL on the AC-PHY.
    b43_mgmtframe_txantenna(dev, B43_ANTENNA_DEFAULT);

    0
}

/// C: main.c:3987
pub fn b43_chip_init(dev: &mut Dev) -> i32 {
    let ty = dev.phy.r#type as u32;

    let mut macctl = B43_MACCTL_IHR_ENABLED;
    if ty == B43_PHYTYPE_AC || ty == B43_PHYTYPE_HT || ty == B43_PHYTYPE_LCN {
        macctl |= B43_MACCTL_AWAKE;
    } else {
        macctl |= B43_MACCTL_SHM_ENABLED;
    }
    if dev.phy.gmode {
        macctl |= B43_MACCTL_GMODE;
    }
    macctl |= B43_MACCTL_INFRA;
    b43_macctl_write(dev, macctl);

    let mut err = b43_upload_microcode(dev);
    if err != 0 {
        return err;
    }

    hw_dbg!("init: GPIO\n");
    err = b43_gpio_init(dev);
    if err != 0 {
        return err;
    }

    hw_dbg!("init: initvals\n");
    err = b43_upload_initvals(dev);
    if err != 0 {
        b43_gpio_cleanup(dev);
        return err;
    }

    hw_dbg!("init: band initvals\n");
    if dev.qos_enabled && ty != B43_PHYTYPE_AC {
        let hf = b43_hf_read(dev);
        b43_hf_write(dev, hf | B43_HF_EDCF);
    }
    err = b43_bsinit(dev);
    if err != 0 {
        b43_gpio_cleanup(dev);
        return err;
    }

    if dev.core_rev == 42 {
        hw_dbg!("init: TX FIFOs\n");
        err = b43_txfifo_init_rev42(dev);
        if err != 0 {
            b43_gpio_cleanup(dev);
            return err;
        }
        b43_aqm_init_rev42(dev);
        b43_mac_switch_freq(dev, 0);
    }

    // The AC-PHY comes up at the end of b43_wireless_core_init().
    if ty == B43_PHYTYPE_AC {
        hw_dbg!("init: MAC\n");
        b43_chip_init_mac(dev);
    } else {
        if ty == B43_PHYTYPE_HT {
            b43_chip_init_mac(dev);
        }
        err = b43_phy_bringup(dev);
        if err != 0 {
            b43_gpio_cleanup(dev);
            return err;
        }
    }

    if ty == B43_PHYTYPE_B {
        let value16 = b43_read16(dev, 0x005E) | 0x0004;
        b43_write16(dev, 0x005E, value16);
    }
    if ty != B43_PHYTYPE_AC && ty != B43_PHYTYPE_HT {
        b43_chip_init_mac(dev);
    }

    hw_dbg!("Chip initialized\n");
    0
}

/// C: main.c:4274
pub fn b43_validate_chipaccess(dev: &mut Dev) -> i32 {
    'error: {
        let backup = b43_shm_read32(dev, B43_SHM_SHARED, 0);
        b43_shm_write32(dev, B43_SHM_SHARED, 0, 0xAA5555AA);
        if b43_shm_read32(dev, B43_SHM_SHARED, 0) != 0xAA5555AA {
            break 'error;
        }
        b43_shm_write32(dev, B43_SHM_SHARED, 0, 0x55AAAA55);
        if b43_shm_read32(dev, B43_SHM_SHARED, 0) != 0x55AAAA55 {
            break 'error;
        }
        b43_shm_write32(dev, B43_SHM_SHARED, 0, backup);

        if dev.core_rev >= 3 && dev.core_rev <= 10 {
            // The 32bit register shadows the two 16bit registers with
            // update sideeffects.
            b43_write16(dev, B43_MMIO_TSF_CFP_START, 0xAAAA);
            b43_write32(dev, B43_MMIO_TSF_CFP_START, 0xCCCCBBBB);
            if b43_read16(dev, B43_MMIO_TSF_CFP_START_LOW) != 0xBBBB {
                break 'error;
            }
            if b43_read16(dev, B43_MMIO_TSF_CFP_START_HIGH) != 0xCCCC {
                break 'error;
            }
        }
        b43_write32(dev, B43_MMIO_TSF_CFP_START, 0);

        let mut v = b43_read32(dev, B43_MMIO_MACCTL);
        v |= B43_MACCTL_GMODE;
        let mut expected = B43_MACCTL_GMODE | B43_MACCTL_IHR_ENABLED;
        if b43_is_ac_core(dev) {
            expected |= B43_MACCTL_AWAKE;
        }
        if v != expected {
            break 'error;
        }

        return 0;
    }
    hw_err!("Failed to validate the chipaccess\n");
    -ENODEV
}

/// `B43_QOS_PARAMS(queue)` (b43.h)
const fn b43_qos_params(queue: u16) -> u16 {
    B43_SHM_SH_EDCFQ + B43_NR_QOSPARAMS as u16 * 2 * queue
}
const B43_QOS_BACKGROUND: u16 = b43_qos_params(0);
const B43_QOS_BESTEFFORT: u16 = b43_qos_params(1);
const B43_QOS_VIDEO: u16 = b43_qos_params(2);
const B43_QOS_VOICE: u16 = b43_qos_params(3);

// QOS parameter hardware data structure offsets (b43.h).
const B43_QOSPARAM_TXOP: usize = 0;
const B43_QOSPARAM_CWMIN: usize = 1;
const B43_QOSPARAM_CWMAX: usize = 2;
const B43_QOSPARAM_CWCUR: usize = 3;
const B43_QOSPARAM_AIFS: usize = 4;
const B43_QOSPARAM_BSLOTS: usize = 5;
const B43_QOSPARAM_REGGAP: usize = 6;
const B43_QOSPARAM_STATUS: usize = 7;

/// `b43_qos_shm_offsets`: mac80211 queue number to QoS SHM offset.
pub static B43_QOS_SHM_OFFSETS: [u16; B43_QOS_QUEUE_NUM] = [B43_QOS_VOICE, B43_QOS_VIDEO, B43_QOS_BESTEFFORT, B43_QOS_BACKGROUND];

/// C: main.c:5076
pub fn b43_qos_params_upload(dev: &mut Dev, p: &TxQueueParams, shm_offset: u16) {
    let mut params = [0u16; B43_NR_QOSPARAMS as usize];

    if !dev.qos_enabled {
        return;
    }

    let bslots = (b43_read16(dev, B43_MMIO_RNG) & p.cw_min) as i32;

    params[B43_QOSPARAM_TXOP] = (p.txop as i32 * 32) as u16;
    params[B43_QOSPARAM_CWMIN] = p.cw_min;
    params[B43_QOSPARAM_CWMAX] = p.cw_max;
    params[B43_QOSPARAM_CWCUR] = p.cw_min;
    params[B43_QOSPARAM_AIFS] = p.aifs as u16;
    params[B43_QOSPARAM_BSLOTS] = bslots as u16;
    params[B43_QOSPARAM_REGGAP] = (bslots + p.aifs as i32) as u16;

    for i in 0..params.len() {
        let off = shm_offset.wrapping_add((i * 2) as u16);
        if i == B43_QOSPARAM_STATUS {
            let mut tmp = b43_shm_read16(dev, B43_SHM_SHARED, off) as i32;
            // Mark the parameters as updated.
            tmp |= 0x100;
            b43_shm_write16(dev, B43_SHM_SHARED, off, tmp as u16);
        } else {
            b43_shm_write16(dev, B43_SHM_SHARED, off, params[i]);
        }
    }
}

/// C: main.c:5124
pub fn b43_qos_upload_all(dev: &mut Dev) {
    if !dev.qos_enabled {
        return;
    }

    b43_mac_suspend(dev);
    for i in 0..dev.qos_params.len() {
        let p = dev.qos_params[i].p;
        b43_qos_params_upload(dev, &p, B43_QOS_SHM_OFFSETS[i]);
    }
    b43_mac_enable(dev);
}

/// C: main.c:5145
pub fn b43_qos_clear(wl: &mut Dev) {
    // Initialize QoS parameters to sane defaults.
    for i in 0..wl.qos_params.len() {
        let params = &mut wl.qos_params[i];

        match B43_QOS_SHM_OFFSETS[i] {
            B43_QOS_VOICE => {
                params.p.txop = 0;
                params.p.aifs = 2;
                params.p.cw_min = 0x0001;
                params.p.cw_max = 0x0001;
            }
            B43_QOS_VIDEO => {
                params.p.txop = 0;
                params.p.aifs = 2;
                params.p.cw_min = 0x0001;
                params.p.cw_max = 0x0001;
            }
            B43_QOS_BESTEFFORT => {
                params.p.txop = 0;
                params.p.aifs = 3;
                params.p.cw_min = 0x0001;
                params.p.cw_max = 0x03FF;
            }
            B43_QOS_BACKGROUND => {
                params.p.txop = 0;
                params.p.aifs = 7;
                params.p.cw_min = 0x0001;
                params.p.cw_max = 0x03FF;
            }
            _ => {
                warn_on(true);
            }
        }
    }
}

/// C: main.c:5190
pub fn b43_qos_init(dev: &mut Dev) {
    if !dev.qos_enabled {
        // Disable QOS support.
        let hf = b43_hf_read(dev);
        b43_hf_write(dev, hf & !B43_HF_EDCF);
        let v = b43_read16(dev, B43_MMIO_IFSCTL) & !B43_MMIO_IFSCTL_USE_EDCF;
        b43_write16(dev, B43_MMIO_IFSCTL, v);
        hw_dbg!("QoS disabled\n");
        return;
    }

    // Upload the current QOS parameters.
    b43_qos_upload_all(dev);

    // Enable QOS support.
    let hf = b43_hf_read(dev);
    b43_hf_write(dev, hf | B43_HF_EDCF);
    let v = b43_read16(dev, B43_MMIO_IFSCTL) | B43_MMIO_IFSCTL_USE_EDCF;
    b43_write16(dev, B43_MMIO_IFSCTL, v);
    hw_dbg!("QoS enabled\n");
}

/// C: main.c:5315. A band change on the AC-PHY: a full PHY init.
pub fn b43_ac_switch_band(dev: &mut Dev, gmode: bool) -> i32 {
    b43_macctl_maskset(dev, !B43_MACCTL_GMODE, if gmode { B43_MACCTL_GMODE } else { 0 });
    b43_phy_ac_op_prepare_structs(dev);
    dev.phy.do_full_init = true;
    let err = b43_phy_init(dev);
    if err != 0 {
        return err;
    }
    dev.tuned_chandef = ChanDef::default();
    dev.scan_detuned = false;

    if gmode {
        b43_short_slot_timing_disable(dev);
    } else {
        b43_short_slot_timing_enable(dev);
    }
    0
}

/// `band_to_string` (main.c)
fn band_to_string(band: Nl80211Band) -> &'static str {
    match band {
        NL80211_BAND_5GHZ => return "5",
        NL80211_BAND_2GHZ => return "2.4",
        _ => {}
    }
    warn_on(true);
    ""
}

/// C: main.c:5338
pub fn b43_switch_band(dev: &mut Dev, chan: &Channel) -> i32 {
    let gmode = match chan.band {
        NL80211_BAND_5GHZ => false,
        NL80211_BAND_2GHZ => true,
        _ => {
            warn_on(true);
            return -EINVAL;
        }
    };

    if !((gmode && dev.phy.supports_2ghz) || (!gmode && dev.phy.supports_5ghz)) {
        hw_err!("This device doesn't support {}-GHz band\n", band_to_string(chan.band));
        return -ENODEV;
    }

    if dev.phy.gmode == gmode {
        // This device is already running.
        return 0;
    }

    hw_dbg!("Switching to {} GHz band\n", band_to_string(chan.band));

    // Some new devices don't need disabling radio for band switching
    if !(dev.phy.r#type as u32 == B43_PHYTYPE_N && dev.phy.rev >= 3) {
        phy_common::b43_software_rfkill(dev, true);
    }

    dev.phy.gmode = gmode;
    b43_phy_put_into_reset(dev);
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    if gmode {
        tmp |= B43_BCMA_IOCTL_GMODE;
    } else {
        tmp &= !B43_BCMA_IOCTL_GMODE;
    }
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    b43_phy_take_out_of_reset(dev);

    b43_bsinit(dev);

    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        return b43_ac_switch_band(dev, gmode);
    }
    // The HT-PHY's tables do not survive the PHY reset above.
    if dev.phy.r#type as u32 == B43_PHYTYPE_HT {
        dev.phy.do_full_init = true;
    }
    b43_phy_init(dev);

    0
}

/// C: main.c:5430. Whether the PHY's last init set it up for the width.
pub fn b43_phy_width_set(dev: &mut Dev) -> bool {
    let bits = if b43_is_40mhz(dev) { B43_BCMA_IOCTL_PHY_BW_40MHZ } else { B43_BCMA_IOCTL_PHY_BW_20MHZ };

    (if dev.phy.bw_clkbits != 0 { dev.phy.bw_clkbits } else { B43_BCMA_IOCTL_PHY_BW_20MHZ }) == bits
}

/// C: main.c:5445. The N-PHY or LCN40-PHY bandwidth, with a PHY reset.
pub fn b43_switch_bandwidth(dev: &mut Dev) -> i32 {
    let bits = if b43_is_40mhz(dev) { B43_BCMA_IOCTL_PHY_BW_40MHZ } else { B43_BCMA_IOCTL_PHY_BW_20MHZ };
    let ty = dev.phy.r#type as u32;

    if ty != B43_PHYTYPE_N && ty != B43_PHYTYPE_LCN40 {
        return 0;
    }
    if (if dev.phy.bw_clkbits != 0 { dev.phy.bw_clkbits } else { B43_BCMA_IOCTL_PHY_BW_20MHZ }) == bits {
        return 0;
    }

    b43_edcrs_set(dev);
    hw_dbg!("Switching to {} MHz\n", if b43_is_40mhz(dev) { 40 } else { 20 });
    // The LCN40-PHY's init resets the PHY with the width.
    if ty == B43_PHYTYPE_N {
        b43_phy_bw_clk_set(dev, bits);
        b43_bcma_phy_reset(dev);
    }
    let err = b43_phy_init(dev);
    if err == 0 && b43_phy_init_tunes(dev) {
        dev.tuned_chandef = dev.conf.chandef;
    }
    err
}

/// C: main.c:5542
pub fn b43_set_retry_limits(dev: &mut Dev, short_retry: u32, long_retry: u32) {
    // The retry limit is a 4-bit counter.
    let short_retry = core::cmp::min(short_retry, 0xF);
    let long_retry = core::cmp::min(long_retry, 0xF);

    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_SRLIMIT, short_retry as u16);
    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_LRLIMIT, long_retry as u16);
}

/// C: main.c:5656. Whether a channel change is a down and an up of the PHY.
pub fn b43_phy_recycles(dev: &mut Dev) -> bool {
    dev.phy.r#type as u32 == B43_PHYTYPE_AC || dev.phy.r#type as u32 == B43_PHYTYPE_HT
}

/// C: main.c:5676
pub fn b43_phy_recycle(dev: &mut Dev) -> i32 {
    if dev.phy.r#type as u32 != B43_PHYTYPE_HT {
        phy_common::b43_software_rfkill(dev, true);
    }
    let err = b43_phy_init(dev);
    if err != 0 {
        b43_controller_restart(dev, b"PHY cycle failed");
    }
    err
}

/// C: main.c:5926. The two direct maps.
pub fn b43_rate_dirmap_read(dev: &mut Dev) {
    for i in 0..dev.dirmap_ofdm.len() {
        let v = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_OFDMDIRECT + 2 * i as u16);
        dev.dirmap_ofdm[i] = v;
    }
    for i in 0..dev.dirmap_cck.len() {
        let v = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_CCKDIRECT + 2 * i as u16);
        dev.dirmap_cck[i] = v;
    }
    dev.dirmap_read = true;
}

/// C: main.c:6279. With one device, `wl->current_dev` stays `dev`, so the C
/// return value (the current device) is dropped.
pub fn b43_wireless_core_stop(dev: &mut Dev) {
    if b43_status(dev) < B43_STAT_STARTED {
        return;
    }

    // glue: with wl->mutex dropped, cancel_delayed_work_sync() the periodic
    // work, then (after the PHY work below) cancel_work_sync() tx_work and
    // cancel_delayed_work_sync() ampdu_kick_work and ps_work; take the mutex
    // again and return if the core is no longer STARTED. LEDs are not
    // ported (b43_leds_stop).
    b43_phy_work_cancel(dev);
    if dev.phy.nphy_ht {
        b43_macstat_update(dev, true);
    }

    // Disable interrupts on the device.
    b43_set_status(dev, B43_STAT_INITIALIZED);
    // glue: the two accesses below under wl->hardirq_lock (spin_lock_irq).
    b43_write32(dev, B43_MMIO_GEN_IRQ_MASK, 0);
    b43_read32(dev, B43_MMIO_GEN_IRQ_MASK); // Flush
    // glue: free_irq(dev->dev->irq, dev), with wl->mutex dropped.
    let mask = b43_read32(dev, B43_MMIO_GEN_IRQ_MASK);
    warn_on(mask != 0xFFFFFFFF && mask != 0);
    dev.rx_ht_valid = false;

    // Drain all TX queues.
    for queue_num in 0..B43_QOS_QUEUE_NUM {
        // glue: ieee80211_free_txskb() every skb left in wl->tx_queue[queue_num].
        dev.tx_queue_stopped[queue_num] = false;
    }
    // glue: b43_ampdu_tx_purge(wl); ieee80211_purge_tx_queue() wl->mbss_bc[]
    // and wl->txstatus_queue; skb_queue_purge(&wl->rx_queue).

    b43_mac_suspend(dev);
    // LEDs are not ported (b43_leds_exit).
    hw_dbg!("Wireless interface stopped\n");
}

/// `drain_txstatus_queue` (main.c). `dev->ampdu_txstat_pending`, which it
/// clears first, belongs to the fw4 TX status path only.
fn drain_txstatus_queue(dev: &mut Dev) {
    if dev.core_rev < 5 {
        return;
    }
    // dev->fw.layout.hdr->txstatus_drain
    b43_txstatus_drain_ac(dev);
}

/// C: main.c:6366
pub fn b43_wireless_core_start(dev: &mut Dev) -> i32 {
    warn_on(b43_status(dev) != B43_STAT_INITIALIZED);

    drain_txstatus_queue(dev);
    // glue: request_threaded_irq(dev->dev->irq, b43_interrupt_handler,
    // b43_interrupt_thread_handler, IRQF_SHARED, KBUILD_MODNAME, dev) here;
    // on failure log "Cannot request IRQ-%d" and return its error.

    hw_dbg!("start: enabling the MAC\n");

    // We are ready to run: ieee80211_wake_queues().
    dev.tx_queue_stopped = [false; B43_QOS_QUEUE_NUM];
    b43_set_status(dev, B43_STAT_STARTED);

    // Start data flow (TX/RX).
    b43_mac_enable(dev);
    let irq_mask = dev.irq_mask;
    b43_write32(dev, B43_MMIO_GEN_IRQ_MASK, irq_mask);

    // Start maintenance work: b43_periodic_tasks_setup().
    dev.periodic_state = 0;
    // glue: INIT_DELAYED_WORK() and queue the periodic work (b43_periodic_work)
    // after HZ when b43_periodic_ticks_per_15sec() > 1 (the AC-PHY's case),
    // else at once; INIT_DELAYED_WORK(&dev->ampdu_kick_work). LEDs are not
    // ported (b43_leds_init).

    hw_dbg!("Wireless interface started\n");
    0
}

/// `b43_phy_name` (main.c)
fn b43_phy_name(phy_type: u8) -> &'static str {
    match phy_type as u32 {
        B43_PHYTYPE_A => "A",
        B43_PHYTYPE_B => "B",
        B43_PHYTYPE_G => "G",
        B43_PHYTYPE_N => "N",
        B43_PHYTYPE_LP => "LP",
        B43_PHYTYPE_SSLPN => "SSLPN",
        B43_PHYTYPE_HT => "HT",
        B43_PHYTYPE_LCN => "LCN",
        B43_PHYTYPE_LCNXN => "LCNXN",
        B43_PHYTYPE_LCN40 => "LCN40",
        B43_PHYTYPE_AC => "AC",
        _ => "UNKNOWN",
    }
}

/// `b43_nphy_ht_cores` (main.c): (phy_rev, radio_rev) of the N-PHY cores
/// run with HT.
pub static B43_NPHY_HT_CORES: [(u8, u8); 3] = [
    (16, 9),  // BCM43227
    (17, 14), // BCM43217
    (5, 7),   // BCM4716/BCM4718
];

/// `b43_nphy_ht_core` (main.c)
fn b43_nphy_ht_core(phy_rev: u8, radio_rev: u8) -> bool {
    for i in 0..B43_NPHY_HT_CORES.len() {
        if B43_NPHY_HT_CORES[i].0 == phy_rev && B43_NPHY_HT_CORES[i].1 == radio_rev {
            return true;
        }
    }
    false
}

/// C: main.c:6463. Get PHY and RADIO versioning numbers.
pub fn b43_phy_versioning(dev: &mut Dev) -> i32 {
    let core_rev = dev.core_rev;
    let mut unsupported = 0;

    // Get PHY versioning
    let mut tmp = b43_read16(dev, B43_MMIO_PHY_VER) as u32;
    let analog_type = field_get(B43_PHYVER_ANALOG, tmp) as u8;
    let mut phy_type = field_get(B43_PHYVER_TYPE, tmp) as u8;
    let mut phy_rev = (tmp & B43_PHYVER_VERSION) as u8;

    // LCNXN is continuation of N which run out of revisions
    if phy_type as u32 == B43_PHYTYPE_LCNXN {
        phy_type = B43_PHYTYPE_N as u8;
        phy_rev = phy_rev.wrapping_add(16);
    }

    // Only the AC-PHY is built in (CONFIG_B43_NEXT_PHY_AC).
    match phy_type as u32 {
        B43_PHYTYPE_AC => {
            if phy_rev > 1 {
                unsupported = 1;
            }
        }
        _ => unsupported = 1,
    }
    if unsupported != 0 {
        hw_err!(
            "FOUND UNSUPPORTED PHY (Analog {}, Type {} ({}), Revision {})\n",
            analog_type,
            phy_type,
            b43_phy_name(phy_type),
            phy_rev
        );
        return -EOPNOTSUPP;
    }
    hw_info!(
        "Found PHY: Analog {}, Type {} ({}), Revision {}\n",
        analog_type,
        phy_type,
        b43_phy_name(phy_type),
        phy_rev
    );

    // Get RADIO versioning
    let radio_manuf: u16;
    let radio_id: u16;
    let radio_rev: u16;
    let radio_ver: u8;
    if b43_is_ac_core(dev) || phy_type as u32 == B43_PHYTYPE_LCN40 {
        radio_manuf = 0x17F;

        b43_write16f(dev, B43_MMIO_RADIO24_CONTROL, 0);
        radio_rev = b43_read16(dev, B43_MMIO_RADIO24_DATA);

        b43_write16f(dev, B43_MMIO_RADIO24_CONTROL, 1);
        radio_id = b43_read16(dev, B43_MMIO_RADIO24_DATA);

        radio_ver = 0;
    } else if core_rev >= 24 || core_rev == 22 {
        let mut radio24 = [0u16; 3];

        for i in 0..3usize {
            b43_write16f(dev, B43_MMIO_RADIO24_CONTROL, i as u16);
            radio24[i] = b43_read16(dev, B43_MMIO_RADIO24_DATA);
        }

        radio_manuf = 0x17F;
        radio_id = ((radio24[2] as u32) << 8 | radio24[1] as u32) as u16;
        radio_rev = radio24[0] & 0xF;
        radio_ver = ((radio24[0] & 0xF0) >> 4) as u8;
    } else {
        if dev.chip_id == 0x4317 {
            tmp = if dev.chip_rev == 0 {
                0x3205017F
            } else if dev.chip_rev == 1 {
                0x4205017F
            } else {
                0x5205017F
            };
        } else {
            b43_write16f(dev, B43_MMIO_RADIO_CONTROL, B43_RADIOCTL_ID as u16);
            tmp = b43_read16(dev, B43_MMIO_RADIO_DATA_LOW) as u32;
            b43_write16f(dev, B43_MMIO_RADIO_CONTROL, B43_RADIOCTL_ID as u16);
            tmp |= (b43_read16(dev, B43_MMIO_RADIO_DATA_HIGH) as u32) << 16;
        }
        radio_manuf = (tmp & 0x00000FFF) as u16;
        radio_id = ((tmp & 0x0FFFF000) >> 12) as u16;
        radio_rev = ((tmp & 0xF0000000) >> 28) as u16;
        radio_ver = 0;
    }

    if radio_manuf != 0x17F {
        unsupported = 1;
    }
    match phy_type as u32 {
        B43_PHYTYPE_B => {
            if (radio_id & 0xFFF0) != 0x2050 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_G => {
            if radio_id != 0x2050 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_N => {
            if radio_id != 0x2055 && radio_id != 0x2056 && radio_id != 0x2057 {
                unsupported = 1;
            }
            if radio_id == 0x2057 && !(radio_rev == 8 || radio_rev == 9 || radio_rev == 14) {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_LP => {
            if radio_id != 0x2062 && radio_id != 0x2063 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_HT => {
            if radio_id != 0x2059 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_LCN => {
            if radio_id != 0x2064 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_LCN40 => {
            if radio_id != 0x2065 || radio_rev != 0 {
                unsupported = 1;
            }
        }
        B43_PHYTYPE_AC => {
            if radio_id != 0x2069 {
                unsupported = 1;
            }
        }
        _ => {
            warn_on(true);
        }
    }
    if unsupported != 0 {
        hw_err!(
            "FOUND UNSUPPORTED RADIO (Manuf 0x{:X}, ID 0x{:X}, Revision {}, Version {})\n",
            radio_manuf,
            radio_id,
            radio_rev,
            radio_ver
        );
        return -EOPNOTSUPP;
    }
    hw_info!(
        "Found Radio: Manuf 0x{:X}, ID 0x{:X}, Revision {}, Version {}\n",
        radio_manuf,
        radio_id,
        radio_rev,
        radio_ver
    );

    // b43 treats "id" as "ver" and ignores the real "ver"
    dev.phy.radio_manuf = radio_manuf;
    dev.phy.radio_ver = radio_id;
    dev.phy.radio_rev = radio_rev as u8;

    dev.phy.analog = analog_type;
    dev.phy.r#type = phy_type;
    dev.phy.rev = phy_rev;
    dev.phy.nphy_ht = (core_rev == 30 || core_rev == 17)
        && phy_type as u32 == B43_PHYTYPE_N
        && b43_nphy_ht_core(phy_rev, radio_rev as u8);

    0
}

/// C: main.c:6661. Takes `dev` alone: the C `phy` is `&dev->phy`, which
/// cannot be borrowed next to `dev` (`jiffies` needs the bus).
pub fn setup_struct_phy_for_init(dev: &mut Dev) {
    dev.phy.hardware_power_control = MODPARAM_HWPCTL != 0;
    dev.phy.next_txpwr_check_time = jiffies(dev);
    // PHY TX errors counter.
    dev.phy.txerr_cnt = B43_PHY_TX_BADNESS_LIMIT as i32;
}

/// C: main.c:6675
pub fn setup_struct_wldev_for_init(dev: &mut Dev) {
    dev.dfq_valid = false;
    dev.rx_ht_valid = false;
    dev.ps = false;
    dev.hwps = false;
    dev.ps_tbtt = false;
    dev.ps_poll = false;

    // Assume the radio is enabled.
    dev.radio_hw_enable = true;

    // Stats
    dev.stats = Stats::default();

    setup_struct_phy_for_init(dev);

    // IRQ related flags
    dev.irq_reason = 0;
    dev.dma_reason = [0; 6];
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        dev.irq_mask = B43_IRQ_MASKTEMPLATE_AC;
    } else {
        dev.irq_mask = B43_IRQ_MASKTEMPLATE;
        if B43_MODPARAM_VERBOSE < B43_VERBOSITY_DEBUG {
            dev.irq_mask &= !B43_IRQ_PHY_TXERR;
        }
        // The PSM microcode watchdog, as on the AC cores.
        if dev.phy.nphy_ht {
            dev.irq_mask |= B43_IRQ_TIMER0;
        }
    }

    dev.mac_suspended = 1;
    dev.mac_unresponsive = false;

    // Noise calculation context
    dev.noisecalc = NoiseCalculation::default();

    // The PHY init retunes, and its calibrations are owed again.
    dev.tuned_chandef = ChanDef::default();
    dev.scan_detuned = false;
}

/// C: main.c:6717
pub fn b43_bluetooth_coext_enable(dev: &mut Dev) {
    let boardflags_lo = dev.bus.sprom.boardflags_lo as u32;
    let boardflags2_lo = dev.bus.sprom.boardflags2_lo as u32;
    let boardflags2_hi = dev.bus.sprom.boardflags2_hi as u32;
    let ty = dev.phy.r#type as u32;

    if MODPARAM_BTCOEX == 0 {
        return;
    }
    if boardflags_lo & B43_BFL_BTCOEXIST == 0 {
        return;
    }
    if ty != B43_PHYTYPE_B && !dev.phy.gmode {
        return;
    }
    // The AC, LCN40 and LP cores' stock drivers leave HOSTF1 bit 4 off.
    if ty == B43_PHYTYPE_AC || ty == B43_PHYTYPE_LCN40 || ty == B43_PHYTYPE_LP {
        return;
    }
    if ty == B43_PHYTYPE_LCN && boardflags2_lo & B43_BFL2_BTC3WIRE == 0 && boardflags2_hi & B43_BFH2_BTC3WIREONLY == 0 {
        return;
    }

    let mut hf = b43_hf_read(dev);
    if boardflags_lo & B43_BFL_BTCMOD != 0 {
        hf |= B43_HF_BTCOEXALT;
    } else {
        hf |= B43_HF_BTCOEX;
    }
    if ty == B43_PHYTYPE_LCN {
        hf |= B43_HF_4313_BTC;
        if boardflags2_hi & B43_BFH2_BTC3WIREONLY != 0 {
            hf |= B43_HF_4313_BTC3WIREONLY;
        } else {
            hf |= B43_HF_4313_BTC3WIRE;
        }
    }
    b43_hf_write(dev, hf);
}

/// C: main.c:6766
pub fn b43_bluetooth_coext_disable(_dev: &mut Dev) {
    if MODPARAM_BTCOEX == 0 {
        return;
    }
    // TODO in the C code.
}

/// C: main.c:6773. SSB hosts only: nothing on BCMA.
pub fn b43_imcfglo_timeouts_workaround(_dev: &mut Dev) {}

/// C: main.c:6798
pub fn b43_set_synth_pu_delay(dev: &mut Dev, idle: bool) {
    let ty = dev.phy.r#type as u32;

    // The time value is in microseconds.
    let mut pu_delay: u16 = if ty == B43_PHYTYPE_AC {
        512
    } else if ty == B43_PHYTYPE_LCN {
        200
    } else {
        1050
    };
    if (b43_is_mode(dev, NL80211_IFTYPE_ADHOC) || idle) && ty != B43_PHYTYPE_LCN {
        pu_delay = 500;
    }
    if dev.phy.radio_ver == 0x2050 && dev.phy.radio_rev == 8 {
        pu_delay = core::cmp::max(pu_delay, 2400);
    }
    if b43_ps_core(dev) {
        pu_delay = 2048;
    }

    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SPUWKUP, pu_delay);
}

/// C: main.c:6847. Shutdown a wireless core.
pub fn b43_wireless_core_exit(dev: &mut Dev) {
    warn_on(b43_status(dev) > B43_STAT_INITIALIZED);
    if b43_status(dev) != B43_STAT_INITIALIZED {
        return;
    }

    b43_set_status(dev, B43_STAT_UNINIT);
    // Not in b43-next: past a microcode that does not answer, the core is
    // reset without the PHY's shutdown (`dev.mac_unresponsive`).
    let phy_down = !dev.mac_unresponsive;

    // The AC-PHY goes down before the PSM stops.
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        if phy_down {
            b43_chip_exit(dev);
        } else {
            b43_phy_exit_untouched(dev);
            b43_gpio_cleanup(dev);
        }
    }

    // Stop the microcode PSM.
    b43_macctl_maskset(dev, !B43_MACCTL_PSM_RUN, B43_MACCTL_PSM_JMP0);

    dev.bus.host_pci_down();

    b43_rx_amsdu_free(dev);
    b43_dma_free(dev);
    // PIO is not ported (b43_pio_free).
    if dev.phy.r#type as u32 != B43_PHYTYPE_AC {
        b43_chip_exit(dev);
    }
    if phy_down {
        b43_phy_ac_op_switch_analog(dev, false);
    }
    b43_beacon_release(dev);

    if dev.chip_id as u32 == bcma::BCMN_CHIP_ID_BCM43142 {
        b43_bcm43142_phy_pll_ctl(dev, false);
    }
    b43_device_disable(dev, 0);
    b43_bus_may_powerdown(dev);
}

/// C: main.c:6894
pub fn b43_txfifo_set(dev: &mut Dev, definition: &[[u16; 2]; 6], sizes: &[u16; 4], selector: u16, shm_control: u32) -> bool {
    let mut valid = true;

    for i in 0..6usize {
        let command: u16 = 0x8000 | ((i as u16) << 8);

        b43_write16(dev, B43_MMIO_XMTFIFOCMD, command);
        b43_write16(dev, B43_MMIO_XMTFIFODEF, definition[i][0]);
        if dev.core_rev >= 16 {
            b43_write16(dev, B43_MMIO_XMTFIFODEF1, definition[i][1]);
        }
        b43_write16(dev, B43_MMIO_XMTFIFOCMD, command);
    }
    for i in 0..4usize {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SIZE01 + 2 * i as u16, sizes[i]);
    }
    for i in 0..6usize {
        b43_write16(dev, B43_MMIO_XMTFIFOCMD, (i as u16) << 8);
        valid &= b43_read16(dev, B43_MMIO_XMTFIFOCMD) == (i as u16) << 8;
        valid &= b43_read16(dev, B43_MMIO_XMTFIFODEF) == definition[i][0];
        if dev.core_rev >= 16 {
            valid &= b43_read16(dev, B43_MMIO_XMTFIFODEF1) == definition[i][1];
        }
    }
    for i in 0..4usize {
        valid &= b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_SIZE01 + 2 * i as u16) == sizes[i];
    }
    b43_write16(dev, B43_MMIO_XMTFIFOCMD, selector);
    b43_write32(dev, B43_MMIO_SHM_CONTROL, shm_control);
    valid &= b43_read16(dev, B43_MMIO_XMTFIFOCMD) == selector;
    valid &= b43_read32(dev, B43_MMIO_SHM_CONTROL) == shm_control;
    valid &= b43_read32(dev, B43_MMIO_MACCTL) & B43_MACCTL_ENABLED == 0;

    valid
}

/// TX FIFO sizes of the pre-AC cores with HT, in 256-byte blocks from block
/// 6, BK/BE/VI/VO/BCMC/ATIM.
pub static B43_TXFIFO_BLOCKS_NPHY: [u8; 6] = [9, 98, 22, 14, 14, 5];
/// Core rev 17, as brcmsmac sizes them
pub static B43_TXFIFO_BLOCKS_REV17: [u8; 6] = [20, 192, 192, 21, 17, 5];
pub static B43_TXFIFO_BLOCKS_HTPHY: [u8; 6] = [150, 223, 223, 21, 17, 5];
pub static B43_TXFIFO_BLOCKS_LCN: [u8; 6] = [9, 58, 22, 14, 14, 5];
pub static B43_TXFIFO_BLOCKS_LP: [u8; 6] = [10, 14, 11, 9, 14, 2];

/// C: main.c:6950
pub fn b43_txfifo_init_ht(dev: &mut Dev) -> i32 {
    let blocks: &'static [u8; 6];
    let mut definition = [[0u16; 2]; 6];
    let mut sizes = [0u16; 4];
    let mut old_definition = [[0u16; 2]; 6];
    let mut old_sizes = [0u16; 4];
    let mut start: u16 = 6;
    let mut valid = true;
    let ty = dev.phy.r#type as u32;

    dev.txfifo_blocks = &[];
    if dev.use_pio {
        return 0;
    }
    // b43_bus_is_bcma(): always, so the LP-PHY test and the SSB DMA64 check
    // do not apply.
    if ty == B43_PHYTYPE_LP {
        blocks = &B43_TXFIFO_BLOCKS_LP;
    } else if b43_nphy_ht_enabled(dev) && dev.core_rev == 17 {
        blocks = &B43_TXFIFO_BLOCKS_REV17;
    } else if b43_nphy_ht_enabled(dev) {
        blocks = &B43_TXFIFO_BLOCKS_NPHY;
    } else if ty == B43_PHYTYPE_HT {
        blocks = &B43_TXFIFO_BLOCKS_HTPHY;
    } else if ty == B43_PHYTYPE_LCN || ty == B43_PHYTYPE_LCN40 {
        blocks = &B43_TXFIFO_BLOCKS_LCN;
    } else {
        return 0;
    }
    for i in 0..6usize {
        let end = start.wrapping_add(blocks[i] as u16).wrapping_sub(1);
        definition[i][0] = (end & 0xff) << 8 | (start & 0xff);
        definition[i][1] = (end >> 8) << 8 | start >> 8;
        start = end.wrapping_add(1);
    }
    // BE, VI, (VO << 8) | BK, (ATIM << 8) | BCMC
    sizes[0] = blocks[1] as u16;
    sizes[1] = blocks[2] as u16;
    sizes[2] = (blocks[3] as u16) << 8 | blocks[0] as u16;
    sizes[3] = (blocks[5] as u16) << 8 | blocks[4] as u16;

    // Run only during core initialization, before allocating DMA rings.
    if b43_status(dev) != B43_STAT_UNINIT
        || dev.mac_suspended == 0
        || (b43_read32(dev, B43_MMIO_MACCTL) & B43_MACCTL_ENABLED) != 0
    {
        return -EBUSY;
    }
    for i in 0..6u16 {
        let base = B43_MMIO_DMA64_BASE0 + 0x40 * i;
        let control = b43_read32(dev, base + B43_DMA64_TXCTL as u16);
        let status = b43_read32(dev, base + B43_DMA64_TXSTATUS as u16);
        let error = b43_read32(dev, base + B43_DMA64_TXERROR as u16);

        if (control & B43_DMA64_TXENABLE) != 0 || (status & B43_DMA64_TXSTAT) != B43_DMA64_TXSTAT_DISABLED {
            return -EBUSY;
        }
        if error & B43_DMA64_TXERR != 0 {
            return -EIO;
        }
    }
    let selector = b43_read16(dev, B43_MMIO_XMTFIFOCMD);
    if (selector & !0x0700) != 0 || selector > 0x0500 {
        return -EIO;
    }
    let shm_control = b43_read32(dev, B43_MMIO_SHM_CONTROL);
    for i in 0..6usize {
        b43_write16(dev, B43_MMIO_XMTFIFOCMD, (i as u16) << 8);
        valid &= b43_read16(dev, B43_MMIO_XMTFIFOCMD) == (i as u16) << 8;
        old_definition[i][0] = b43_read16(dev, B43_MMIO_XMTFIFODEF);
        old_definition[i][1] = if dev.core_rev >= 16 { b43_read16(dev, B43_MMIO_XMTFIFODEF1) } else { 0 };
    }
    for i in 0..4usize {
        old_sizes[i] = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_SIZE01 + 2 * i as u16);
    }
    b43_write16(dev, B43_MMIO_XMTFIFOCMD, selector);
    b43_write32(dev, B43_MMIO_SHM_CONTROL, shm_control);
    if !valid {
        return -EIO;
    }

    if b43_txfifo_set(dev, &definition, &sizes, selector, shm_control) {
        dev.txfifo_blocks = blocks;
        return 0;
    }
    if b43_read32(dev, B43_MMIO_MACCTL) & B43_MACCTL_ENABLED != 0 {
        hw_err!("Cannot restore TX FIFOs with MAC enabled\n");
        return -EIO;
    }
    if !b43_txfifo_set(dev, &old_definition, &old_sizes, selector, shm_control) {
        hw_err!("TX FIFO restoration failed\n");
    }
    -EIO
}

/// C: main.c:7051. Coalesce the RX interrupt (cores 16 to 30).
pub fn b43_rx_lazy_init(dev: &mut Dev) {
    let timeout: u32 = core::cmp::min(MODPARAM_RX_LAZY, 10000);
    let frames: u32 = if timeout != 0 { 32 } else { 1 };

    if b43_using_pio_transfers(dev) || dev.core_rev < 16 || dev.core_rev > 30 {
        return;
    }
    b43_write32(dev, B43_MMIO_RX_LAZY, field_prep(B43_RX_LAZY_FRAMES, frames) | (timeout & B43_RX_LAZY_TIMEOUT));
}

/// `b43_wireless_core_init`'s `err_busdown` exit.
fn b43_core_init_err_busdown(dev: &mut Dev, err: i32) -> i32 {
    b43_bus_may_powerdown(dev);
    warn_on(b43_status(dev) != B43_STAT_UNINIT);
    err
}

/// `b43_wireless_core_init`'s `err_chip_exit` exit.
fn b43_core_init_err_chip_exit(dev: &mut Dev, err: i32) -> i32 {
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        b43_gpio_cleanup(dev);
    } else {
        b43_chip_exit(dev);
    }
    b43_core_init_err_busdown(dev, err)
}

/// C: main.c:7065. Initialize a wireless core.
pub fn b43_wireless_core_init(dev: &mut Dev) -> i32 {
    let mut err;

    warn_on(b43_status(dev) != B43_STAT_UNINIT);

    // The AC PHY comes up on the band of the configured channel
    // (hw->conf.chandef.chan != NULL).
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC && dev.conf.chandef.chan.center_freq != 0 {
        dev.phy.gmode = dev.conf.chandef.chan.band == NL80211_BAND_2GHZ;
    }

    err = b43_bus_powerup(dev, false);
    if err != 0 {
        return err;
    }
    if !b43_device_is_enabled(dev) {
        let gmode = dev.phy.gmode;
        b43_wireless_core_reset(dev, gmode);
        if dev.bus.wedged {
            return -EIO;
        }
    }

    // Reset all data structures.
    setup_struct_wldev_for_init(dev);
    b43_phy_ac_op_prepare_structs(dev);

    // Enable IRQ routing to this device.
    dev.bus.host_pci_irq_ctl(dev.core, true);
    dev.bus.host_pci_up();

    b43_imcfglo_timeouts_workaround(dev);
    b43_bluetooth_coext_disable(dev);
    // ops->prepare_hardware: NULL on the AC-PHY.
    // In the host flags before the bsinit writes them, as wl's attach.
    b43_bluetooth_coext_enable(dev);
    b43_4313_hostflags(dev);
    err = b43_chip_init(dev);
    if err != 0 {
        return b43_core_init_err_busdown(dev, err);
    }
    let core_rev = dev.core_rev;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_WLCOREREV, core_rev as u16);
    if dev.fw_layout.dfq_valid {
        b43_write32(dev, B43_MMIO_MACCMD, B43_MACCMD_DFQ_VALID);
    }
    let boardflags_lo = dev.bus.sprom.boardflags_lo as u32;
    let ty = dev.phy.r#type as u32;
    let mut hf = b43_hf_read(dev);
    if ty == B43_PHYTYPE_G {
        hf |= B43_HF_SYMW;
        if dev.phy.rev == 1 {
            hf |= B43_HF_GDCW;
        }
        if boardflags_lo & B43_BFL_PACTRL != 0 {
            hf |= B43_HF_OFDMPABOOST;
        }
    }
    if dev.phy.radio_ver == 0x2050 {
        if dev.phy.radio_rev == 6 {
            hf |= B43_HF_4318TSSI;
        }
        if dev.phy.radio_rev < 6 {
            hf |= B43_HF_VCORECALC;
        }
    }
    if boardflags_lo & B43_BFL_XTAL_NOSLOW != 0 {
        hf |= B43_HF_DSCRQ; // Disable slowclock requests from ucode.
    }
    // B43_HF_PCISCW: SSB PCI cores only.
    hf &= !B43_HF_SKCFPUP;
    b43_hf_write(dev, hf);

    // tell the ucode MAC capabilities
    if core_rev >= 13 {
        let mut mac_hw_cap = b43_read32(dev, B43_MMIO_MAC_HW_CAP);

        if !dev.fw_layout.machw_bit31 {
            mac_hw_cap &= !0x80000000;
        }

        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MACHW_L, (mac_hw_cap & 0xffff) as u16);
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MACHW_H, ((mac_hw_cap >> 16) & 0xffff) as u16);
    }

    b43_set_retry_limits(dev, B43_DEFAULT_SHORT_RETRY_LIMIT, B43_DEFAULT_LONG_RETRY_LIMIT);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SFFBLIM, B43_SHORT_FALLBACK_LIMIT as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_LFFBLIM, B43_LONG_FALLBACK_LIMIT as u16);

    // AIFSN entry 0, set to 1, as brcmsmac's coreinit.
    if core_rev >= 24 {
        b43_maskset16(dev, B43_MMIO_IFSCTL, 0x0fff, 0);
        b43_write16(dev, B43_MMIO_IFSAIFSN, 1);
    }

    // Cells the stock driver always writes over the microcode's defaults.
    if core_rev >= 42 || ty == B43_PHYTYPE_LP || ty == B43_PHYTYPE_LCN || ty == B43_PHYTYPE_LCN40 {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MAXBFRAMES, 8);
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_ANTSWAP, 0x000a);
        if ty != B43_PHYTYPE_LP && ty != B43_PHYTYPE_LCN {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_DEFAULTIV, 0x000a);
        }
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_RFATT, 0x0480);
    }
    if ty == B43_PHYTYPE_LP {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBURST_TXOP, 0x2710);
    }
    // The AC-PHY scans them in b43_phy_ac_op_switch_channel()
    if ty == B43_PHYTYPE_LCN {
        b43_rate_dirmap_read(dev);
    }
    if core_rev >= 42 || ty == B43_PHYTYPE_LP || ty == B43_PHYTYPE_LCN40 {
        if ty == B43_PHYTYPE_LP || ty == B43_PHYTYPE_LCN40 {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_AGING_THRSH, 0x0320);
        }
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_HOSTF4, 0x0060);
        if ty != B43_PHYTYPE_LP {
            b43_shm_write16(
                dev,
                B43_SHM_SHARED,
                B43_SHM_SH_HOSTF5,
                if ty == B43_PHYTYPE_LCN40 { 0x0080 } else { 0x0088 },
            );
        }
    }

    // 5 GHz has one slot time and it is the short one.
    if b43_current_band(dev) == NL80211_BAND_5GHZ {
        b43_short_slot_timing_enable(dev);
    } else {
        // Unassociated, as brcmsmac's brcms_c_switch_shortslot()
        b43_short_slot_timing_disable(dev);
    }

    // Disable sending probe responses from firmware.
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRMAXTIME, 1);

    b43_rate_memory_init(dev);
    // b43_basic_rates_init(): LCN-PHY only.
    b43_set_phytxctl_defaults(dev);

    // Minimum Contention Window
    if ty == B43_PHYTYPE_B {
        b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_MINCONT, 0x1F);
    } else {
        b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_MINCONT, 0xF);
    }
    // Maximum Contention Window
    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_MAXCONT, 0x3FF);

    // write phytype and phyvers
    let (phy_type, phy_rev) = (dev.phy.r#type, dev.phy.rev);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PHYTYPE, phy_type as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PHYVER, phy_rev as u16);
    // the AC-PHY's code makes it where wl does
    match ty {
        B43_PHYTYPE_N | B43_PHYTYPE_HT | B43_PHYTYPE_LCN | B43_PHYTYPE_LCN40 => b43_ofdm_pctl1_update(dev),
        _ => {}
    }
    // b43_ht_txcore_write(): HT-PHY only.

    err = b43_txfifo_init_ht(dev);
    if err != 0 {
        hw_err!("Cannot initialize the TX FIFOs ({})\n", err);
        return b43_core_init_err_chip_exit(dev, err);
    }

    hw_dbg!("init: DMA\n");

    // PCMCIA and SDIO hosts, and PIO on the other PHYs (b43_pio_init()):
    // PIO is not ported.
    if dev.use_pio && ty == B43_PHYTYPE_AC {
        hw_err!("PIO is not supported on the AC-PHY, using DMA\n");
        dev.use_pio = false;
    }
    err = b43_dma_init(dev);
    if err != 0 {
        return b43_core_init_err_chip_exit(dev, err);
    }
    if ty == B43_PHYTYPE_LCN40 {
        b43_mac_switch_freq(dev, 0);
    }
    b43_rx_lazy_init(dev);
    // B43_SHM_SH_MAXRXFRMLEN: N-PHY with HT, LCN and LCN40 only.
    if dev.phy.nphy_ht {
        b43_macstat_update(dev, false);
    }
    // glue: b43_ampdu_tx_restart(dev): reset every station's A-MPDU TX
    // state (nothing is in flight on a new core).
    b43_qos_init(dev);
    // Both stock drivers captured at the bus write it once, here.
    if ty == B43_PHYTYPE_AC {
        b43_write32(dev, B43_MMIO_UNK_3DC, 10000000);
    }
    b43_set_synth_pu_delay(dev, true);

    b43_bus_powerup(dev, boardflags_lo & B43_BFL_XTAL_NOSLOW == 0);
    // Clear the whole address match table before anything is put in it.
    if b43_amt_wide(dev) {
        for i in 0..B43_AMT_WIDE_ENTRIES as u16 {
            b43_amt_write(dev, i, &[], 0);
        }
    }

    hw_dbg!("init: address match and keys\n");
    // Wake for every DTIM until mac80211 says otherwise, as brcms_c_init()
    b43_set_beacon_listen_interval(dev, 0);
    b43_upload_card_macaddress(dev);
    b43_security_init(dev);
    // The AC's comes with its PHY's init.
    if ty != B43_PHYTYPE_AC {
        b43_shm_mac_config_block(dev, 1, 1);
    }
    b43_txbf_init(dev);

    // The AC PHY comes up after the MAC is set up, see b43_chip_init().
    if ty == B43_PHYTYPE_AC {
        hw_dbg!("init: PHY\n");
        err = b43_phy_bringup(dev);
        if err != 0 {
            // err_dma_free; PIO is not ported (b43_pio_free).
            b43_dma_free(dev);
            b43_gpio_cleanup(dev);
            return b43_core_init_err_busdown(dev, err);
        }
    }

    // ieee80211_wake_queues()
    dev.tx_queue_stopped = [false; B43_QOS_QUEUE_NUM];

    b43_set_status(dev, B43_STAT_INITIALIZED);

    err
}

/// C: main.c:8083. The board's RX and TX chains, as masks of the PHY's
/// cores.
pub fn b43_board_chains(dev: &mut Dev, rxchain: &mut u8, txchain: &mut u8) {
    let chip = dev.chip_id;
    let board = dev.board_type;
    let sprom_rx = dev.bus.sprom.rxchain;
    let sprom_tx = dev.bus.sprom.txchain;

    let cap: u8 = match dev.phy.r#type as u32 {
        B43_PHYTYPE_AC => {
            if chip == 0x4352 || (chip == 0x4360 && (board == 0x117 || board == 0x137)) {
                0x3
            } else {
                0x7
            }
        }
        B43_PHYTYPE_HT => 0x7,
        B43_PHYTYPE_N => 0x3,
        _ => 0x1,
    };

    let rx = if sprom_rx & cap != 0 { sprom_rx & cap } else { cap };
    let mut tx = if sprom_tx & cap != 0 { sprom_tx & cap } else { rx };
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        tx = if tx & rx != 0 { tx & rx } else { rx };
    }
    *rxchain = rx;
    *txchain = tx;
}

/// C: main.c:8120
pub fn b43_setup_chains(dev: &mut Dev) {
    let mut rx = 0u8;
    let mut tx = 0u8;

    b43_board_chains(dev, &mut rx, &mut tx);
    dev.rxchain = rx;
    dev.txchain = tx;
}

/// `modparam_vht2g` (default off)
const MODPARAM_VHT2G: bool = false;

/// C: main.c:8015 — the AC-PHY's HT and VHT capabilities on `band`: HT
/// 20/40 with the short guard interval and LDPC, VHT at 80 MHz, MCS 0-9 on
/// each RX chain and TX MCS on each TX chain.
pub fn b43_ac_set_ht_vht_cap(dev: &Dev, band: &mut BandCap) {
    let nss = dev.rxchain.count_ones();
    let tx_nss = dev.txchain.count_ones();
    let ht = &mut band.ht_cap;
    let vht = &mut band.vht_cap;
    let mut map: u16 = 0;
    let mut tx_map: u16 = 0;

    *ht = StaHtCap::default();
    ht.ht_supported = true;
    ht.cap = IEEE80211_HT_CAP_SUP_WIDTH_20_40
        | IEEE80211_HT_CAP_LDPC_CODING
        | IEEE80211_HT_CAP_SGI_20
        | IEEE80211_HT_CAP_SGI_40
        | field_prep(IEEE80211_HT_CAP_SM_PS as u32, WLAN_HT_CAP_SM_PS_DISABLED as u32) as u16;
    ht.ampdu_factor = IEEE80211_HT_MAX_AMPDU_64K;
    ht.ampdu_density = IEEE80211_HT_MPDU_DENSITY_8;
    for i in 0..nss as usize {
        ht.rx_mask[i] = 0xff;
    }
    ht.tx_params = IEEE80211_HT_MCS_TX_DEFINED;
    if tx_nss != nss {
        ht.tx_params |= IEEE80211_HT_MCS_TX_RX_DIFF
            | field_prep(IEEE80211_HT_MCS_TX_MAX_STREAMS_MASK as u32, tx_nss.wrapping_sub(1)) as u8;
    }

    for i in 0..8u32 {
        map |= (if i < nss { IEEE80211_VHT_MCS_SUPPORT_0_9 } else { IEEE80211_VHT_MCS_NOT_SUPPORTED }) << (2 * i);
        tx_map |= (if i < tx_nss { IEEE80211_VHT_MCS_SUPPORT_0_9 } else { IEEE80211_VHT_MCS_NOT_SUPPORTED }) << (2 * i);
    }
    *vht = StaVhtCap::default();
    vht.vht_supported = true;
    vht.cap = IEEE80211_VHT_CAP_MAX_MPDU_LENGTH_3895
        | IEEE80211_VHT_CAP_RXLDPC
        | IEEE80211_VHT_CAP_SHORT_GI_80
        | IEEE80211_VHT_CAP_MAX_A_MPDU_LENGTH_EXPONENT_MASK;
    vht.rx_mcs_map = map;
    vht.tx_mcs_map = tx_map;
    // Beamforming to a beamformee (b43_txbf_link()).
    if MODPARAM_TXBF != 0 && tx_nss > 1 {
        vht.cap |= IEEE80211_VHT_CAP_SU_BEAMFORMER_CAPABLE
            | field_prep(IEEE80211_VHT_CAP_SOUNDING_DIMENSIONS_MASK, tx_nss - 1);
    }
}

/// `b43_setup_bands` (main.c), for the AC-PHY: the capabilities of the bands
/// in `dev.band_cap`.
// glue: the wiphy bands: hw->wiphy->bands[NL80211_BAND_2GHZ] =
// wl->band_2ghz_ht (b43_band_2GHz with dev.band_cap[NL80211_BAND_2GHZ]) and,
// with have_5ghz_phy, bands[NL80211_BAND_5GHZ] = wl->band_5ghz_ac
// (b43_band_5GHz_acphy with dev.band_cap[NL80211_BAND_5GHZ]);
// hw->max_rates = B43_TXH_AC_RATES; the hw flag AMPDU_AGGREGATION;
// max_tx/rx_aggregation_subframes = IEEE80211_MAX_AMPDU_BUF_HT. The A-MSDU
// transmission (TX_AMSDU, TX_FRAG_LIST, SUPPORT_FAST_XMIT), AQL and the
// interface combinations of the C driver are not taken over.
fn b43_setup_bands(dev: &mut Dev, have_2ghz_phy: bool, have_5ghz_phy: bool) -> i32 {
    b43_setup_chains(dev);

    dev.band_cap = [BandCap::default(); 2];
    if have_2ghz_phy {
        // HT on 2.4 GHz as on 5 GHz, at 20 and 40 MHz. VHT only with vht2g,
        // and then without what needs 80 MHz or the sounding.
        let mut band = BandCap { present: true, ..Default::default() };
        b43_ac_set_ht_vht_cap(dev, &mut band);
        if MODPARAM_VHT2G {
            band.vht_cap.cap &= !(IEEE80211_VHT_CAP_SHORT_GI_80
                | IEEE80211_VHT_CAP_SU_BEAMFORMER_CAPABLE
                | IEEE80211_VHT_CAP_SOUNDING_DIMENSIONS_MASK);
        } else {
            band.vht_cap = StaVhtCap::default();
        }
        dev.band_cap[NL80211_BAND_2GHZ as usize] = band;
    }
    if have_5ghz_phy {
        let mut band = BandCap { present: true, ..Default::default() };
        b43_ac_set_ht_vht_cap(dev, &mut band);
        dev.band_cap[NL80211_BAND_5GHZ as usize] = band;
    }

    dev.phy.supports_2ghz = have_2ghz_phy;
    dev.phy.supports_5ghz = have_5ghz_phy;

    0
}

/// C: main.c:8356
pub fn b43_supported_bands(dev: &mut Dev, have_2ghz_phy: &mut bool, have_5ghz_phy: &mut bool) {
    // The bus is BCMA on a PCI host: its PCI device ID.
    let mut dev_id: u16 = dev.host_pci_device;

    // Override with SPROM value if available
    if dev.bus.sprom.dev_id != 0 {
        dev_id = dev.bus.sprom.dev_id;
    }

    // Note: below IDs can be "virtual" (not maching e.g. real PCI ID)
    match dev_id {
        0x4324 | 0x4312 | 0x4319 | 0x4328 | 0x432b | 0x4350 | 0x4353 | 0x0576 | 0x435f | 0x4331 | 0x4359 | 0x43a0
        | 0x43b1 => {
            // Dual band devices
            *have_2ghz_phy = true;
            *have_5ghz_phy = true;
            return;
        }
        // There are 14e4:4321 PCI devs with 2.4 GHz BCM4321 (N-PHY)
        0x4321 if dev.phy.r#type as u32 != B43_PHYTYPE_G => {}
        0x4321 | 0x4313 | 0x431a | 0x432a | 0x432d | 0x4352 | 0x435a | 0x4333 | 0x43a2 | 0x43b3 => {
            // 5 GHz only devices
            *have_2ghz_phy = false;
            *have_5ghz_phy = true;
            return;
        }
        0x43a1 | 0x43b2 => {
            // 2.4 GHz only devices
            *have_2ghz_phy = true;
            *have_5ghz_phy = false;
            return;
        }
        _ => {}
    }

    // As a fallback, try to guess using PHY type
    match dev.phy.r#type as u32 {
        B43_PHYTYPE_AC => {
            *have_2ghz_phy = true;
            *have_5ghz_phy = true;
            return;
        }
        B43_PHYTYPE_G | B43_PHYTYPE_N | B43_PHYTYPE_LP | B43_PHYTYPE_HT | B43_PHYTYPE_LCN | B43_PHYTYPE_LCN40 => {
            *have_2ghz_phy = true;
            *have_5ghz_phy = false;
            return;
        }
        _ => {}
    }

    warn_on(true);
}

/// C: main.c:8442. Gathers the hardware's basic information only.
pub fn b43_wireless_core_attach(dev: &mut Dev) -> i32 {
    let mut err;
    let mut have_2ghz_phy;
    let mut have_5ghz_phy;

    err = b43_bus_powerup(dev, false);
    if err != 0 {
        hw_err!("Bus powerup failed\n");
        return err;
    }

    dev.phy.do_full_init = true;

    // Try to guess supported bands for the first init needs
    let tmp = aread32(dev, bcma::BCMN_IOST);
    have_2ghz_phy = tmp & B43_BCMA_IOST_2G_PHY != 0;
    have_5ghz_phy = tmp & B43_BCMA_IOST_5G_PHY != 0;

    dev.phy.gmode = have_2ghz_phy;
    let gmode = dev.phy.gmode;
    b43_wireless_core_reset(dev, gmode);
    if dev.bus.wedged {
        return -EIO;
    }

    // Get the PHY type.
    err = b43_phy_versioning(dev);
    if err != 0 {
        b43_bus_may_powerdown(dev);
        return err;
    }

    // Get real info about supported bands
    b43_supported_bands(dev, &mut have_2ghz_phy, &mut have_5ghz_phy);

    // We don't support 5 GHz on some PHYs yet
    if have_5ghz_phy {
        match dev.phy.r#type as u32 {
            B43_PHYTYPE_G | B43_PHYTYPE_LP => {
                hw_warn!("5 GHz band is unsupported on this PHY\n");
                have_5ghz_phy = false;
            }
            _ => {}
        }
    }

    if !have_2ghz_phy && !have_5ghz_phy {
        hw_err!("b43 can't support any band on this device\n");
        err = -EOPNOTSUPP;
        b43_bus_may_powerdown(dev);
        return err;
    }

    err = b43_phy_allocate(dev);
    if err != 0 {
        b43_bus_may_powerdown(dev);
        return err;
    }

    dev.phy.gmode = have_2ghz_phy;
    let gmode = dev.phy.gmode;
    b43_wireless_core_reset(dev, gmode);
    if dev.bus.wedged {
        return -EIO;
    }

    err = b43_validate_chipaccess(dev);
    if err == 0 {
        err = b43_setup_bands(dev, have_2ghz_phy, have_5ghz_phy);
    }
    if err != 0 {
        b43_phy_free(dev);
        b43_bus_may_powerdown(dev);
        return err;
    }

    // glue: wl->current_dev = dev if none yet; INIT_WORK(&dev->restart_work,
    // b43_chip_reset).

    b43_phy_ac_op_switch_analog(dev, false);
    if dev.chip_id as u32 == bcma::BCMN_CHIP_ID_BCM43142 {
        b43_bcm43142_phy_pll_ctl(dev, false);
    }
    b43_device_disable(dev, 0);
    b43_bus_may_powerdown(dev);

    err
}
