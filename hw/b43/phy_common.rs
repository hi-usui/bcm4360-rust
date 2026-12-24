// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_common.c`.


use super::*;

/// `enum b43_antenna` (phy_common.h)
pub const B43_ANTENNA0: i32 = 0;
pub const B43_ANTENNA1: i32 = 1;
pub const B43_ANTENNA_AUTO0: i32 = 2;
pub const B43_ANTENNA_AUTO1: i32 = 3;
pub const B43_ANTENNA2: i32 = 4;
pub const B43_ANTENNA3: i32 = 8;
pub const B43_ANTENNA_AUTO: i32 = B43_ANTENNA_AUTO0;
pub const B43_ANTENNA_DEFAULT: i32 = B43_ANTENNA_AUTO;

/// `enum b43_phy_txpower_check_flags` (phy_common.h)
pub const B43_TXPWR_IGNORE_TIME: u32 = 1 << 0;
pub const B43_TXPWR_IGNORE_TSSI: u32 = 1 << 1;

/// `SSBN_BOARDVENDOR_BCM`, `SSBN_BOARD_BU4306` (ssbn.h)
const SSBN_BOARDVENDOR_BCM: u16 = 0x14E4;
const SSBN_BOARD_BU4306: u16 = 0x0416;

/// `time_before(a, b)`
fn time_before(a: u64, b: u64) -> bool {
    (a.wrapping_sub(b) as i64) < 0
}

/// `secs_to_jiffies(s)`
fn secs_to_jiffies(dev: &Dev, s: u32) -> u64 {
    msecs_to_jiffies(dev, s * 1000)
}

/// `round_jiffies(j)` (kernel/time/timer.c) on CPU 0: `j` rounded to a whole
/// second, down when within a quarter second past one, unless that is not
/// in the future.
fn round_jiffies(dev: &mut Dev, j: u64) -> u64 {
    let hz = msecs_to_jiffies(dev, 1000);
    let original = j;
    let rem = j % hz;
    let j = if rem < hz / 4 { j.wrapping_sub(rem) } else { j.wrapping_sub(rem).wrapping_add(hz) };

    if time_before(jiffies(dev), j) { j } else { original }
}

/// `ilog2()` of a non-zero u32
fn ilog2(n: u32) -> i32 {
    31 - n.leading_zeros() as i32
}

/// `ieee80211_frequency_to_channel()` (net/wireless/util.c)
fn ieee80211_frequency_to_channel(freq: i32) -> i32 {
    let freq: u32 = (freq.wrapping_mul(1000) as u32) / 1000;

    if freq == 2484 {
        14
    } else if freq < 2484 {
        (freq.wrapping_sub(2407) / 5) as i32
    } else if freq >= 4910 && freq <= 4980 {
        (freq.wrapping_sub(4000) / 5) as i32
    } else if freq < 5925 {
        (freq.wrapping_sub(5000) / 5) as i32
    } else if freq == 5935 {
        2
    } else if freq <= 45000 {
        (freq.wrapping_sub(5950) / 5) as i32
    } else if freq >= 58320 && freq <= 70200 {
        (freq.wrapping_sub(56160) / 2160) as i32
    } else {
        0
    }
}

/// C: phy_common.c:29 — only the AC-PHY has an ops table here.
pub fn b43_phy_allocate(dev: &mut Dev) -> i32 {
    dev.phy.ops = false;

    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        dev.phy.ops = true;
    }
    if warn_on(!dev.phy.ops) {
        return -ENODEV;
    }

    let err = b43_phy_ac_op_allocate(dev);
    if err != 0 {
        dev.phy.ops = false;
    }

    err
}

/// C: phy_common.c:83
pub fn b43_phy_work_cancel(dev: &mut Dev) {
    dev.phy_work_pending = false;
}

/// C: phy_common.c:89
pub fn b43_phy_free(dev: &mut Dev) {
    b43_phy_work_cancel(dev);
    b43_phy_ac_op_free(dev);
    dev.phy.ops = false;
}

/// C: phy_common.c:97
pub fn b43_phy_init(dev: &mut Dev) -> i32 {
    if !dev.phy.chandef_set {
        dev.phy.chandef_set = true;
        dev.phy.channel = dev.conf.chandef.chan.hw_value as u32;
    }

    if dev.phy.r#type as u32 == B43_PHYTYPE_HT {
        b43_software_rfkill(dev, true);
    }
    b43_phy_ac_op_switch_analog(dev, true);
    if dev.phy.r#type as u32 == B43_PHYTYPE_HT {
        b43_phy_bw_reset(dev);
    }
    b43_software_rfkill(dev, false);

    let mut err = b43_phy_ac_op_init(dev);
    if err != 0 {
        hw_err!("PHY init failed\n");
        b43_software_rfkill(dev, true);
        return err;
    }
    dev.phy.do_full_init = false;

    let ty = dev.phy.r#type as u32;
    if ty != B43_PHYTYPE_HT && ty != B43_PHYTYPE_LCN && ty != B43_PHYTYPE_LCN40 {
        let channel = dev.phy.channel;
        err = b43_switch_channel(dev, channel);
        if err != 0 {
            hw_err!("PHY init: Channel switch to default failed\n");
            dev.phy.do_full_init = true;
            // ops->exit is NULL on the AC-PHY.
            b43_software_rfkill(dev, true);
            return err;
        }
    }

    0
}

/// C: phy_common.c:153
pub fn b43_phy_exit(dev: &mut Dev) {
    b43_software_rfkill(dev, true);
    dev.phy.do_full_init = true;
    // ops->exit is NULL on the AC-PHY.
}

/// Not in b43-next: what `b43_phy_exit()` leaves, without touching the
/// PHY, whose core is then reset as it is (`dev.mac_unresponsive`) or the
/// chip with it: `b43_phy_ac_down()`'s PMU request too, which the next
/// init clears (`b43_phy_ac_op_software_rfkill()`).
pub fn b43_phy_exit_untouched(dev: &mut Dev) {
    dev.phy.radio_on = false;
    dev.phy.do_full_init = true;
    dev.phy.ac.status_mask |= B43_PHY_AC_STATE_PMU_REQ;
}

/// C: phy_common.c:163 — the AC-PHY has no supports_hwpctl op.
pub fn b43_has_hardware_pctl(dev: &mut Dev) -> bool {
    if !dev.phy.hardware_power_control {
        return false;
    }
    false
}

/// C: phy_common.c:172
pub fn b43_radio_lock(dev: &mut Dev) {
    let mut macctl = b43_read32(dev, B43_MMIO_MACCTL);
    macctl |= B43_MACCTL_RADIOLOCK;
    b43_macctl_write(dev, macctl);
    // Commit the write and wait for the firmware to finish any radio access.
    b43_read32(dev, B43_MMIO_MACCTL);
    udelay(dev, 10);
}

/// C: phy_common.c:190
pub fn b43_radio_unlock(dev: &mut Dev) {
    // Commit any write
    b43_read16(dev, B43_MMIO_PHY_VER);
    let mut macctl = b43_read32(dev, B43_MMIO_MACCTL);
    macctl &= !B43_MACCTL_RADIOLOCK;
    b43_macctl_write(dev, macctl);
}

/// C: phy_common.c:207
pub fn b43_phy_lock(dev: &mut Dev) {
    warn_on(dev.core_rev < 3);

    if !b43_is_mode(dev, NL80211_IFTYPE_AP) {
        b43_power_saving_ctl_bits(dev, B43_PS_AWAKE);
    }
}

/// C: phy_common.c:219
pub fn b43_phy_unlock(dev: &mut Dev) {
    warn_on(dev.core_rev < 3);

    if !b43_is_mode(dev, NL80211_IFTYPE_AP) {
        b43_power_saving_ctl_bits(dev, 0);
    }
}

/// C: phy_common.c:231 — a B43_DEBUG check only, and none on the AC-PHY.
pub fn assert_mac_suspended(_dev: &mut Dev) {}

/// C: phy_common.c:287
pub fn b43_radio_wait_value(dev: &mut Dev, offset: u16, mask: u16, value: u16, delay: i32, timeout: i32) -> bool {
    let mut i: i32 = 0;

    while i < timeout {
        let val = b43_radio_read(dev, offset);
        if (val & mask) == value {
            return true;
        }
        udelay(dev, delay as u32);
        i = i.wrapping_add(delay);
    }
    false
}

/// C: phy_common.c:330
pub fn b43_phy_copy(dev: &mut Dev, destreg: u16, srcreg: u16) {
    let v = b43_phy_read(dev, srcreg);
    b43_phy_write(dev, destreg, v);
}

/// C: phy_common.c:357 (BCMA)
pub fn b43_phy_put_into_reset(dev: &mut Dev) {
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !B43_BCMA_IOCTL_GMODE;
    tmp |= B43_BCMA_IOCTL_PHY_RESET;
    tmp |= bcma::BCMN_IOCTL_FGC;
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    udelay(dev, 1);

    tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !bcma::BCMN_IOCTL_FGC;
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    udelay(dev, 1);
}

/// C: phy_common.c:396 (BCMA)
pub fn b43_phy_take_out_of_reset(dev: &mut Dev) {
    // Unset reset bit (with forcing clock, released at once on the AC core)
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !B43_BCMA_IOCTL_PHY_RESET;
    tmp &= !B43_BCMA_IOCTL_PHY_CLKEN;
    if b43_is_ac_core(dev) {
        tmp &= !bcma::BCMN_IOCTL_FGC;
    } else {
        tmp |= bcma::BCMN_IOCTL_FGC;
    }
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    udelay(dev, 1);

    // Do not force clock anymore
    tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !bcma::BCMN_IOCTL_FGC;
    tmp |= B43_BCMA_IOCTL_PHY_CLKEN;
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    udelay(dev, 1);
}

/// C: phy_common.c:449 — the channel cookie is written by the PHY itself.
pub fn b43_switch_channel_own_cookie(dev: &mut Dev, new_channel: u32) -> i32 {
    let err = b43_phy_ac_op_switch_channel(dev, new_channel);
    if err != 0 {
        return err;
    }
    fsleep(dev, 8000);
    0
}

/// C: phy_common.c:461
pub fn b43_switch_channel(dev: &mut Dev, new_channel: u32) -> i32 {
    dev.rx_ht_valid = false;

    let ty = dev.phy.r#type as u32;
    if ty == B43_PHYTYPE_AC || ty == B43_PHYTYPE_LCN40 {
        return b43_switch_channel_own_cookie(dev, new_channel);
    }

    // Set the channel radio code first so the firmware sends no ghost packets.
    let mut channelcookie: u16 = new_channel as u16;
    if b43_is_40mhz(dev) {
        channelcookie = (b43_phy_center_channel(dev) | B43_SHM_SH_CHAN_40MHZ as u32) as u16;
    }
    if b43_current_band(dev) == NL80211_BAND_5GHZ {
        channelcookie |= B43_SHM_SH_CHAN_5GHZ;
    }
    let savedcookie = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN, channelcookie);

    let err = b43_phy_ac_op_switch_channel(dev, new_channel);
    if err != 0 {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN, savedcookie);
        return err;
    }

    // Wait for the radio to tune to the channel and stabilize.
    fsleep(dev, 8000);

    0
}

/// C: phy_common.c:506
pub fn b43_software_rfkill(dev: &mut Dev, blocked: bool) {
    b43_mac_suspend(dev);
    b43_phy_ac_op_software_rfkill(dev, blocked);
    dev.phy.radio_on = !blocked;
    b43_mac_enable(dev);
}

/// C: phy_common.c:521 — the txpower_adjust_work body, run by the glue
/// under `wl->mutex` on the current device.
pub fn b43_phy_txpower_adjust_work(dev: &mut Dev) {
    if b43_status(dev) >= B43_STAT_STARTED {
        b43_phy_ac_op_adjust_txpower(dev);
    }
}

/// C: phy_common.c:534
pub fn b43_phy_txpower_check(dev: &mut Dev, flags: u32) {
    let now = jiffies(dev);

    if flags & B43_TXPWR_IGNORE_TIME == 0 {
        // Check if it's time for a TXpower check.
        if time_before(now, dev.phy.next_txpwr_check_time) {
            return;
        }
    }
    // The next check will be needed in two seconds, or later.
    let next = now.wrapping_add(secs_to_jiffies(dev, 2));
    dev.phy.next_txpwr_check_time = round_jiffies(dev, next);

    if dev.board_vendor == SSBN_BOARDVENDOR_BCM && dev.board_type == SSBN_BOARD_BU4306 {
        return;
    }

    let result = b43_phy_ac_op_recalc_txpower(dev, flags & B43_TXPWR_IGNORE_TSSI != 0);
    if result == B43_TXPWR_RES_DONE {
        return;
    }
    warn_on(result != B43_TXPWR_RES_NEED_ADJUST);

    // ieee80211_queue_work(..., &wl->txpower_adjust_work)
    dev.txpower_adjust_pending = true;
}

/// C: phy_common.c:563
pub fn b43_phy_shm_tssi_read(dev: &mut Dev, shm_offset: u16) -> i32 {
    let is_ofdm = shm_offset != B43_SHM_SH_TSSI_CCK;

    let mut tmp = b43_shm_read32(dev, B43_SHM_SHARED, shm_offset);
    let mut a = tmp & 0xFF;
    let mut b = (tmp >> 8) & 0xFF;
    let mut c = (tmp >> 16) & 0xFF;
    let mut d = (tmp >> 24) & 0xFF;
    if a == 0 || a == B43_TSSI_MAX
        || b == 0 || b == B43_TSSI_MAX
        || c == 0 || c == B43_TSSI_MAX
        || d == 0 || d == B43_TSSI_MAX
    {
        return -ENOENT;
    }
    // The values are OK. Clear them.
    tmp = B43_TSSI_MAX | (B43_TSSI_MAX << 8) | (B43_TSSI_MAX << 16) | (B43_TSSI_MAX << 24);
    b43_shm_write32(dev, B43_SHM_SHARED, shm_offset, tmp);

    if is_ofdm {
        a = (a + 32) & 0x3F;
        b = (b + 32) & 0x3F;
        c = (c + 32) & 0x3F;
        d = (d + 32) & 0x3F;
    }

    // Get the average of the values with 0.5 added to each value.
    let mut average = (a + b + c + d + 2) / 4;
    if is_ofdm {
        // Adjust for CCK-boost
        if b43_hf_read(dev) & B43_HF_CCKBOOST != 0 {
            average = if average >= 13 { average - 13 } else { 0 };
        }
    }

    average as i32
}

/// C: phy_common.c:605 — the noisier core in dBm from the microcode's
/// per-core power sums over 512 samples, 0 if the sample is missing.
pub fn b43_noise_pwr_dbm(pwr: &[u32], cores: u32, offset: i32) -> i32 {
    let mut noise: i32 = i32::MIN;
    let mut any: u32 = 0;

    for core in 0..cores as usize {
        any |= pwr[core];
    }
    if any == 0 {
        return 0;
    }

    for core in 0..cores as usize {
        let p: u32 = pwr[core] >> 9;
        let mut db: i32 = 0;

        // 3 dB per bit, 2 for the next bit
        if p >= 2 {
            db = 3 * ilog2(p) + 2 * ((p >> (ilog2(p) - 1)) & 1) as i32;
        }
        noise = core::cmp::max(noise, db.wrapping_add(offset));
    }
    noise
}

/// C: phy_common.c:628
pub fn b43_phyop_switch_analog_generic(dev: &mut Dev, on: bool) {
    b43_write16(dev, B43_MMIO_PHY0, if on { 0 } else { 0xF4 });
}

/// C: phy_common.c:634
pub fn b43_is_40mhz(dev: &mut Dev) -> bool {
    dev.conf.chandef.width == NL80211_CHAN_WIDTH_40
}

/// C: phy_common.c:640 — the centre channel of a 40 MHz channel.
pub fn b43_phy_center_channel(dev: &mut Dev) -> u32 {
    ieee80211_frequency_to_channel(dev.conf.chandef.center_freq1 as i32) as u32
}

/// C: phy_common.c:653 (BCMA) — a PHY reset with the core's new width when
/// it differs from the one the core runs.
pub fn b43_phy_bw_reset(dev: &mut Dev) {
    let bits = if b43_is_40mhz(dev) { B43_BCMA_IOCTL_PHY_BW_40MHZ } else { B43_BCMA_IOCTL_PHY_BW_20MHZ };
    let cur = if dev.phy.bw_clkbits != 0 { dev.phy.bw_clkbits } else { B43_BCMA_IOCTL_PHY_BW_20MHZ };

    if cur == bits {
        return;
    }
    dev.phy.bw_clkbits = bits;
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !B43_BCMA_IOCTL_PHY_BW;
    tmp |= bits | B43_BCMA_IOCTL_PHY_RESET;
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    udelay(dev, 2);
    b43_phy_take_out_of_reset(dev);
    b43_phy_ac_op_switch_analog(dev, true);
}

/// C: phy_common.c:680 (BCMA) — the PHY clock/bandwidth field of the core's
/// IOCTL, kept in `dev.phy.bw_clkbits` for the next core reset.
pub fn b43_phy_bw_clk_set(dev: &mut Dev, bits: u32) {
    dev.phy.bw_clkbits = bits;
    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    tmp &= !B43_BCMA_IOCTL_PHY_BW;
    tmp |= bits;
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    aread32(dev, bcma::BCMN_IOCTL);
}

/// C: phy_common.c:696 (BCMA)
pub fn b43_phy_force_clock(dev: &mut Dev, force: bool) -> bool {
    warn_on(
        dev.phy.r#type as u32 != B43_PHYTYPE_N
            && dev.phy.r#type as u32 != B43_PHYTYPE_HT
            && dev.phy.r#type as u32 != B43_PHYTYPE_AC,
    );

    let mut tmp = aread32(dev, bcma::BCMN_IOCTL);
    let was_forced = tmp & bcma::BCMN_IOCTL_FGC != 0;
    if force {
        tmp |= bcma::BCMN_IOCTL_FGC;
    } else {
        tmp &= !bcma::BCMN_IOCTL_FGC;
    }
    awrite32(dev, bcma::BCMN_IOCTL, tmp);
    // The AC and HT cores' stock driver reads the IOCTL back.
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC || dev.phy.r#type as u32 == B43_PHYTYPE_HT {
        aread32(dev, bcma::BCMN_IOCTL);
    }

    was_forced
}
