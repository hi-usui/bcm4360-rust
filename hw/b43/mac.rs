// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `main.c`, the MAC-level part: template RAM, the key and
//! address match tables, the MAC modes and timing, the noise samples, the
//! interrupt handlers, the TX status FIFO, the periodic work and the channel
//! availability gate.


use super::*;
use super::xmit::{b43_kidx_to_fw, b43_plcp_get_ratecode_cck, b43_plcp_get_ratecode_ofdm, b43_response_rate, b43_sec_algo_fw};

/// `enum b43_sec_algo` (b43.h)
pub const B43_SEC_ALGO_NONE: u8 = 0;
pub const B43_SEC_ALGO_WEP40: u8 = 1;
pub const B43_SEC_ALGO_TKIP: u8 = 2;
pub const B43_SEC_ALGO_AES: u8 = 3;
pub const B43_SEC_ALGO_WEP104: u8 = 4;
pub const B43_SEC_ALGO_AES_LEGACY: u8 = 5;



/// `modparam_hwtkip`, off by default.
pub const MODPARAM_HWTKIP: bool = false;
/// `IS_ENABLED(CONFIG_B43_NEXT_DFS)`: off unless built with B43_NEXT_DFS=y.
const CONFIG_B43_NEXT_DFS: bool = false;

const B43_AMT_KEEP_FLAGS: u16 = 0xffff;
/// The station address in AC template RAM, padded to eight bytes.
const B43_TPL_AC_MACADDR: u16 = 0x0048;

const B43_TXST_AC_INTERMEDIATE: u32 = 0x00000004;
const B43_TXST_AC_PM_INDICATED: u32 = 0x00000008;
const B43_TXST_AC_SUPP: u32 = 0x000000f0;
const B43_TXST_AC_MPDUS: u32 = 0x00007f00;
const B43_TXST_AC_ACKED: u32 = 0x00008000;
/// `IEEE80211_MAX_SN`
const IEEE80211_MAX_SN: u32 = 0xfff;

/// Entries read from the power management queue before the handler gives up.
const B43_PMQ_DRAIN_MAX: u32 = 256;
/// Words of a rate block: the direct maps point ten words apart.
const B43_AC_RT_BLOCK_WORDS: usize = 10;

/// `B43_AMT_MBSS(i)`
fn b43_amt_mbss(i: u32) -> u16 {
    B43_AMT_BSSID.wrapping_sub(1).wrapping_sub(i) as u16
}

/// `b43_mbss_shm_core(rev)`
fn b43_mbss_shm_core(rev: u8) -> bool {
    rev as u32 == B43_MBSS_SHM_CORE_REV || rev as u32 == B43_MBSS_SHM_CORE_REV_N
}

/// An address argument: an empty slice is C's NULL.
fn mac6(addr: &[u8]) -> Option<[u8; 6]> {
    if addr.len() < 6 {
        return None;
    }
    Some([addr[0], addr[1], addr[2], addr[3], addr[4], addr[5]])
}

fn le16_of(b: &[u8; 6], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn le32_of(b: &[u8; 6]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// C: main.c:471 — mac80211's channel and global limit and the interface's.
pub fn b43_update_txpower(dev: &mut Dev, force: bool) {
    let mut force = force;
    let mut power = dev.conf.power_level;

    if dev.vif.present && dev.vif.txpower > 0 {
        power = if power != 0 { core::cmp::min(power, dev.vif.txpower) } else { dev.vif.txpower };
    }
    if power != 0 && power != dev.phy.desired_txpower {
        dev.phy.desired_txpower = power;
        force = true;
    }
    if force {
        b43_phy_txpower_check(dev, B43_TXPWR_IGNORE_TIME | B43_TXPWR_IGNORE_TSSI);
    }
}

/// C: main.c:605
pub fn b43_ram_write(dev: &mut Dev, offset: u16, val: u32) {
    let mut val = val;

    warn_on(offset % 4 != 0);
    let macctl = b43_read32(dev, B43_MMIO_MACCTL);
    if macctl & B43_MACCTL_BE != 0 {
        val = val.swap_bytes();
    }
    b43_write32(dev, B43_MMIO_RAM_CONTROL, offset as u32);
    b43_write32(dev, B43_MMIO_RAM_DATA, val);
}

/// C: main.c:619
pub fn b43_ram_seq_write(dev: &mut Dev, seq: &mut RamSeq, offset: u16, val: u32) {
    warn_on(offset % 4 != 0);
    if offset != seq.next {
        b43_write32(dev, B43_MMIO_RAM_CONTROL, offset as u32);
    }
    b43_write32(dev, B43_MMIO_RAM_DATA, if seq.swap { val.swap_bytes() } else { val });
    seq.next = offset.wrapping_add(4);
}

/// C: main.c:634 — whether wl writes this core's template RAM in sequence.
pub fn b43_ram_in_sequence(dev: &mut Dev) -> bool {
    dev.phy.r#type as u32 == B43_PHYTYPE_AC || dev.phy.r#type as u32 == B43_PHYTYPE_LCN
}

/// C: main.c:654 — a template word, in sequence where `seq` is given.
pub fn b43_tpl_write(dev: &mut Dev, seq: Option<&mut RamSeq>, offset: u16, val: u32) {
    match seq {
        Some(seq) => b43_ram_seq_write(dev, seq, offset, val),
        None => b43_ram_write(dev, offset, val),
    }
}

/// C: main.c:794
pub fn b43_tsf_read(dev: &mut Dev, tsf: &mut u64) {
    warn_on(dev.core_rev < 3);
    // The hardware guarantees an atomic read if the low register is first.
    let low = b43_read32(dev, B43_MMIO_REV3PLUS_TSF_LOW);
    let high = b43_read32(dev, B43_MMIO_REV3PLUS_TSF_HIGH);
    *tsf = ((high as u64) << 32) | low as u64;
}

/// C: main.c:810
pub fn b43_time_lock(dev: &mut Dev) {
    b43_macctl_maskset(dev, !0, B43_MACCTL_TBTTHOLD);
    // Commit the write
    b43_read32(dev, B43_MMIO_MACCTL);
}

/// C: main.c:817
pub fn b43_time_unlock(dev: &mut Dev) {
    b43_macctl_maskset(dev, !B43_MACCTL_TBTTHOLD, 0);
    // Commit the write
    b43_read32(dev, B43_MMIO_MACCTL);
}

/// `b43_tsf_write_locked`
fn b43_tsf_write_locked(dev: &mut Dev, tsf: u64) {
    warn_on(dev.core_rev < 3);
    // The hardware guarantees an atomic write if the low register is first.
    b43_write32(dev, B43_MMIO_REV3PLUS_TSF_LOW, tsf as u32);
    b43_write32(dev, B43_MMIO_REV3PLUS_TSF_HIGH, (tsf >> 32) as u32);
}

/// `b43_tsf_write`
pub fn b43_tsf_write(dev: &mut Dev, tsf: u64) {
    dev.rx_ht_valid = false;
    b43_time_lock(dev);
    b43_tsf_write_locked(dev, tsf);
    b43_time_unlock(dev);
}

/// C: main.c:858 — the address match table's wide layout (core rev 42 on).
pub fn b43_amt_wide(dev: &mut Dev) -> bool {
    dev.core_rev >= 42
}

/// C: main.c:882 — rows available for keys and matches.
pub fn b43_amt_entries(dev: &mut Dev) -> u16 {
    if b43_amt_wide(dev) {
        B43_AMT_WIDE_ENTRIES as u16
    } else {
        B43_NR_PAIRWISE_KEYS as u16
    }
}

/// C: main.c:887 — one entry of the address match table; `addr` empty: NULL.
pub fn b43_amt_write(dev: &mut Dev, index: u16, addr: &[u8], flags: u16) {
    let mut lo: u32 = 0;
    let mut hi: u32 = 0;

    b43_shm_read32(dev, B43_SHM_RCMTA, index.wrapping_mul(2));
    let old_hi = b43_shm_read32(dev, B43_SHM_RCMTA, index.wrapping_mul(2).wrapping_add(1));

    if let Some(a) = mac6(addr) {
        lo = le32_of(&a);
        hi = le16_of(&a, 4) as u32;
    }

    if flags == B43_AMT_KEEP_FLAGS {
        hi |= old_hi & 0xffff0000;
    } else {
        hi |= (flags as u32) << 16;
    }

    b43_shm_write32(dev, B43_SHM_RCMTA, index.wrapping_mul(2), lo);
    b43_shm_write32(dev, B43_SHM_RCMTA, index.wrapping_mul(2).wrapping_add(1), hi);
}

/// C: main.c:909 — `mac` empty: NULL, the zero address.
pub fn b43_macfilter_set(dev: &mut Dev, offset: u16, mac: &[u8]) {
    let mac = mac6(mac).unwrap_or([0; 6]);

    // On the wide layout the address match table's top rows replace the port.
    if b43_amt_wide(dev) {
        let (index, flags) = match offset as u32 {
            B43_MACFILTER_SELF => (B43_AMT_SELF, B43_AMT_F_SELF),
            B43_MACFILTER_BSSID => (B43_AMT_BSSID, B43_AMT_F_BSSID),
            _ => {
                warn_on(true);
                return;
            }
        };
        b43_amt_write(dev, index as u16, &mac, flags as u16);
        return;
    }

    let offset = offset | 0x0020;
    b43_write16(dev, B43_MMIO_MACFILTER_CONTROL, offset);

    let mut data: u16 = mac[0] as u16;
    data |= (mac[1] as u16) << 8;
    b43_write16(dev, B43_MMIO_MACFILTER_DATA, data);
    data = mac[2] as u16;
    data |= (mac[3] as u16) << 8;
    b43_write16(dev, B43_MMIO_MACFILTER_DATA, data);
    data = mac[4] as u16;
    data |= (mac[5] as u16) << 8;
    b43_write16(dev, B43_MMIO_MACFILTER_DATA, data);
}

/// C: main.c:961 — the station address in AC template RAM.
pub fn b43_write_macaddr_template_ac(dev: &mut Dev, mac: &[u8]) {
    let mac = mac6(mac).unwrap_or([0; 6]);
    let mut seq = RamSeq {
        next: u16::MAX,
        swap: b43_read32(dev, B43_MMIO_MACCTL) & B43_MACCTL_BE != 0,
    };

    b43_ram_seq_write(dev, &mut seq, B43_TPL_AC_MACADDR, le32_of(&mac));
    b43_ram_seq_write(dev, &mut seq, B43_TPL_AC_MACADDR + 4, le16_of(&mac, 4) as u32);
}

/// C: main.c:974
pub fn b43_write_mac_bssid_templates(dev: &mut Dev) {
    let bssid = dev.bssid;
    let mac = dev.mac_addr;

    b43_macfilter_set(dev, B43_MACFILTER_BSSID as u16, &bssid);

    // On the AC the station address goes to B43_TPL_AC_MACADDR.
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        return;
    }

    let mac_bssid: [u8; 12] = [
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], bssid[0], bssid[1], bssid[2], bssid[3], bssid[4], bssid[5],
    ];

    // Write our MAC address and BSSID to template ram
    let mut i = 0;
    while i < mac_bssid.len() {
        let mut tmp: u32 = mac_bssid[i] as u32;
        tmp |= (mac_bssid[i + 1] as u32) << 8;
        tmp |= (mac_bssid[i + 2] as u32) << 16;
        tmp |= (mac_bssid[i + 3] as u32) << 24;
        b43_ram_write(dev, 0x20 + i as u16, tmp);
        i += 4;
    }
    if b43_ht_enabled(dev) {
        b43_ram_write(dev, B43_RAM_BA_TA as u16, le32_of(&mac));
        b43_ram_write(dev, B43_RAM_BA_TA as u16 + 4, le16_of(&mac, 4) as u32);
    }
}

/// C: main.c:1012 — the shared-memory copy of the station address.
pub fn b43_shm_macaddr_set(dev: &mut Dev, mac: &[u8]) {
    let mac = mac6(mac).unwrap_or([0; 6]);
    let mut i = 0;

    while i < 6 {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_AC_MACADDR + i as u16, le16_of(&mac, i));
        i += 2;
    }
}

/// C: main.c:1172 — the slot of a further AP interface, -1 if none.
// glue: C compares the interface pointers; here interfaces are told apart by
// their address.
pub fn b43_mbss_slot(wl: &mut Dev, vif: &Vif) -> i32 {
    for i in 0..wl.mbss_vif.len() {
        if vif.present && wl.mbss_vif[i].present && wl.mbss_vif[i].addr == vif.addr {
            return i as i32;
        }
    }
    -1
}

/// C: main.c:1182
// glue: dev.mbss_vif[] mirrors wl->mbss_vif[] (b43_op_add/remove_interface).
pub fn b43_mbss_amt_upload(dev: &mut Dev) {
    // Only the rows in use: the core init clears the whole table before.
    if !b43_amt_wide(dev) {
        return;
    }
    for i in 0..dev.mbss_vif.len() {
        if dev.mbss_vif[i].present {
            let addr = dev.mbss_vif[i].addr;
            b43_amt_write(dev, b43_amt_mbss(i as u32), &addr, B43_AMT_F_MBSS as u16);
        }
    }
}

/// C: main.c:1201 — whether further APs are matched by the SHM base address.
pub fn b43_mbss_shm(dev: &mut Dev) -> bool {
    !b43_amt_wide(dev) && b43_mbss_shm_core(dev.core_rev) && dev.fw.rev as u32 == B43_MBSS_SHM_FW_REV
}

/// C: main.c:1209 — the address of the first further AP.
pub fn b43_mbss_block(wl: &mut Dev) -> Option<[u8; 6]> {
    for i in 0..wl.mbss_vif.len() {
        if wl.mbss_vif[i].present {
            return Some(wl.mbss_vif[i].addr);
        }
    }
    None
}

/// C: main.c:1228 — the BCM4331's base address and mask of the further APs.
pub fn b43_mbss_shm_upload(dev: &mut Dev) {
    let mask: u16 = (B43_MBSS_MAX - 1) as u16;

    if !b43_mbss_shm(dev) {
        return;
    }
    let m = match b43_mbss_block(dev) {
        Some(m) => m,
        None => {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_BASE, 0);
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_BASE + 2, 0);
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_BASE + 4, 0);
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_MASK, 0);
            return;
        }
    };
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_BASE, le16_of(&m, 0));
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_BASE + 2, le16_of(&m, 2));
    b43_shm_write16(
        dev,
        B43_SHM_SHARED,
        B43_SHM_SH_MBSS_BASE + 4,
        (m[4] as u32 | ((m[5] as u32) & !(mask as u32)) << 8) as u16,
    );
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBSS_MASK, mask);
    hw_dbg!("Multi-AP: base {:02x?} mask 0x{:x}\n", m, mask);
}

/// C: main.c:1255 — a further AP's row, or the BCM4331's base address.
pub fn b43_mbss_match(dev: &mut Dev, i: u32, addr: &[u8]) {
    if b43_amt_wide(dev) {
        let flags = if mac6(addr).is_some() { B43_AMT_F_MBSS as u16 } else { 0 };
        b43_amt_write(dev, b43_amt_mbss(i), addr, flags);
    } else {
        b43_mbss_shm_upload(dev);
    }
}

/// C: main.c:1265
pub fn b43_upload_card_macaddress(dev: &mut Dev) {
    let mac = dev.mac_addr;

    b43_mbss_amt_upload(dev);
    b43_mbss_shm_upload(dev);
    b43_write_mac_bssid_templates(dev);
    b43_macfilter_set(dev, B43_MACFILTER_SELF as u16, &mac);
    if dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        b43_write_macaddr_template_ac(dev, &mac);
        b43_shm_macaddr_set(dev, &mac);
    }
}

/// C: main.c:1277 — `slot_time` in us.
pub fn b43_set_slot_time(dev: &mut Dev, slot_time: u16) {
    if dev.core_rev >= 42 || dev.phy.nphy_ht || dev.phy.r#type as u32 == B43_PHYTYPE_LCN {
        b43_write16(dev, B43_MMIO_IFSSLOT, 510u16.wrapping_add(slot_time));
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SLOTT, slot_time);
        return;
    }

    if b43_current_band(dev) == NL80211_BAND_5GHZ {
        return;
    }
    b43_write16(dev, B43_MMIO_IFSSLOT, 510u16.wrapping_add(slot_time));
}

/// C: main.c:1304
pub fn b43_short_slot_timing_enable(dev: &mut Dev) {
    b43_set_slot_time(dev, 9);
}

/// C: main.c:1309
pub fn b43_short_slot_timing_disable(dev: &mut Dev) {
    b43_set_slot_time(dev, 20);
}

/// C: main.c:1408 — the key index/algorithm cell and the key, `key` being
/// `B43_SEC_KEYSIZE` bytes.
pub fn key_write(dev: &mut Dev, index: u8, algorithm: u8, key: &[u8]) {
    // Key index/algo block.
    let kidx = b43_kidx_to_fw(dev, index) as u16;
    let value: u16 = if dev.fw_layout.kidx_empty_zero && algorithm == B43_SEC_ALGO_NONE {
        0
    } else {
        (kidx << 4) | b43_sec_algo_fw(dev, algorithm) as u16
    };
    let keyidxblock = dev.fw_layout.keyidxblock;
    b43_shm_write16(dev, B43_SHM_SHARED, keyidxblock.wrapping_add(kidx.wrapping_mul(2)), value);

    // Write the key to the Key Table Pointer offset
    let offset: u32 = (dev.ktp as u32).wrapping_add(index as u32 * B43_SEC_KEYSIZE);
    let mut i: u32 = 0;
    while i < B43_SEC_KEYSIZE {
        let mut value: u16 = key.get(i as usize).copied().unwrap_or(0) as u16;
        value |= (key.get(i as usize + 1).copied().unwrap_or(0) as u16) << 8;
        b43_shm_write16(dev, B43_SHM_SHARED, offset.wrapping_add(i) as u16, value);
        i += 2;
    }
}

/// C: main.c:1434 — the address match row of a pairwise key; `addr` empty:
/// NULL.
pub fn keymac_write(dev: &mut Dev, index: u8, addr: &[u8]) {
    let mut pairwise_keys_start: u8 = (B43_NR_GROUP_KEYS * 2) as u8;

    if dev.fw_layout.new_kidx_api {
        pairwise_keys_start = B43_NR_GROUP_KEYS as u8;
    }

    warn_on(index < pairwise_keys_start);
    // Physical mac 0 is mapped to physical key 4 or 8.
    let index = index.wrapping_sub(pairwise_keys_start);
    warn_on(index as u16 >= b43_amt_entries(dev));

    // A key row on the wide layout says it is live in its flags.
    if b43_amt_wide(dev) {
        let flags = if mac6(addr).is_some() { B43_AMT_F_KEY as u16 } else { 0 };
        b43_amt_write(dev, index as u16, addr, flags);
    } else {
        b43_amt_write(dev, index as u16, addr, B43_AMT_KEEP_FLAGS);
    }
}

/// C: main.c:1481 — the RX TKIP phase 1 key and IV32; `phase1key` empty:
/// NULL.
pub fn rx_tkip_phase1_write(dev: &mut Dev, index: u8, iv32: u32, phase1key: &mut [u16]) {
    let mut pairwise_keys_start: u8 = (B43_NR_GROUP_KEYS * 2) as u8;

    if !MODPARAM_HWTKIP || !dev.fw_layout.hw_tkip {
        return;
    }

    if dev.fw_layout.new_kidx_api {
        pairwise_keys_start = B43_NR_GROUP_KEYS as u8;
    }

    warn_on(index < pairwise_keys_start);
    let index = index.wrapping_sub(pairwise_keys_start);
    warn_on(index as u32 >= B43_NR_PAIRWISE_KEYS);

    // Write the key to the RX tkip shared mem
    let offset: u32 = (B43_SHM_SH_TKIPTSCTTAK as u32).wrapping_add(index as u32 * (10 + 4));
    let mut i: u32 = 0;
    while i < 10 {
        let v = phase1key.get((i / 2) as usize).copied().unwrap_or(0);
        b43_shm_write16(dev, B43_SHM_SHARED, offset.wrapping_add(i) as u16, v);
        i += 2;
    }
    b43_shm_write16(dev, B43_SHM_SHARED, offset.wrapping_add(i) as u16, iv32 as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, offset.wrapping_add(i + 2) as u16, (iv32 >> 16) as u16);
}

/// C: main.c:1545 — `key` and `mac_addr` empty: NULL.
pub fn do_key_write(dev: &mut Dev, index: u8, algorithm: u8, key: &[u8], key_len: usize, mac_addr: &[u8]) {
    let mut buf = [0u8; B43_SEC_KEYSIZE as usize];
    let mut pairwise_keys_start: u8 = (B43_NR_GROUP_KEYS * 2) as u8;

    if dev.fw_layout.new_kidx_api {
        pairwise_keys_start = B43_NR_GROUP_KEYS as u8;
    }

    warn_on(index as usize >= dev.key.len());
    warn_on(key_len > B43_SEC_KEYSIZE as usize);

    // First zero out mac, so that the old address does not match the new key.
    if index >= pairwise_keys_start && mac6(mac_addr).is_some() {
        keymac_write(dev, index, &[]);
    }
    if algorithm == B43_SEC_ALGO_TKIP {
        // An initial iv32 and phase1key pair: (u16 *)buf, all zero here.
        let mut phase1key = [0u16; 5];
        for (i, p) in phase1key.iter_mut().enumerate() {
            *p = u16::from_ne_bytes([buf[2 * i], buf[2 * i + 1]]);
        }
        rx_tkip_phase1_write(dev, index, 0xffffffff, &mut phase1key);
    } else if index >= pairwise_keys_start {
        // clear it
        rx_tkip_phase1_write(dev, index, 0, &mut []);
    }
    if !key.is_empty() {
        for (d, s) in buf.iter_mut().zip(key.iter()).take(key_len) {
            *d = *s;
        }
    }
    key_write(dev, index, algorithm, &buf);
    if index >= pairwise_keys_start {
        keymac_write(dev, index, mac_addr);
    }

    if let Some(k) = dev.key.get_mut(index as usize) {
        k.algorithm = algorithm;
    }
    // A reused slot is a new aggregation context even at the same index.
    b43_dma_ac_epoch_invalidate(dev);
}

/// C: main.c:1589 — install a key: `index` < 0 for a pairwise key, which
/// takes a free slot. `mac_addr` empty: NULL.
// glue: `keyconf` is mac80211's: `*hw_key_idx` is `keyconf->hw_key_idx`, and
// `dev->key[i].keyconf` is `dev.key[i].present`; the check that the keyconf
// is not installed twice (B43_WARN_ON(dev->key[i].keyconf == keyconf)) is
// the glue's.
pub fn b43_key_write(dev: &mut Dev, index: i32, algorithm: u8, key: &[u8], key_len: usize, mac_addr: &[u8], hw_key_idx: &mut u8) -> i32 {
    let mut index = index;
    let mut key_len = key_len;

    // TKIP's 32 bytes: the hardware only stores the TEK.
    if algorithm == B43_SEC_ALGO_TKIP && key_len == 32 {
        key_len = 16;
    }
    if key_len > B43_SEC_KEYSIZE as usize {
        return -EINVAL;
    }
    if index < 0 {
        // Pairwise key. Get an empty slot for the key.
        let pairwise_keys_start: i32 = if dev.fw_layout.new_kidx_api {
            B43_NR_GROUP_KEYS as i32
        } else {
            (B43_NR_GROUP_KEYS * 2) as i32
        };
        let mut i = pairwise_keys_start;
        while i < pairwise_keys_start + B43_NR_PAIRWISE_KEYS as i32 {
            warn_on(i as usize >= dev.key.len());
            if let Some(k) = dev.key.get(i as usize) {
                if !k.present {
                    // found empty
                    index = i;
                    break;
                }
            }
            i += 1;
        }
        if index < 0 {
            hw_warn!("Out of hardware key memory\n");
            return -ENOSPC;
        }
    } else {
        warn_on(index > 3);
    }

    do_key_write(dev, index as u8, algorithm, key, key_len, mac_addr);
    if index <= 3 && !dev.fw_layout.new_kidx_api {
        // Default RX key
        warn_on(mac6(mac_addr).is_some());
        do_key_write(dev, (index + 4) as u8, algorithm, key, key_len, &[]);
    }
    *hw_key_idx = index as u8;
    if let Some(k) = dev.key.get_mut(index as usize) {
        k.present = true;
        k.addr = mac6(mac_addr).unwrap_or([0; 6]);
    }

    0
}

/// C: main.c:1652
pub fn b43_key_clear(dev: &mut Dev, index: i32) -> i32 {
    if warn_on(index < 0 || index as usize >= dev.key.len()) {
        return -EINVAL;
    }
    do_key_write(dev, index as u8, B43_SEC_ALGO_NONE, &[], B43_SEC_KEYSIZE as usize, &[]);
    if index <= 3 && !dev.fw_layout.new_kidx_api {
        do_key_write(dev, (index + 4) as u8, B43_SEC_ALGO_NONE, &[], B43_SEC_KEYSIZE as usize, &[]);
    }
    dev.key[index as usize].present = false;

    0
}

/// C: main.c:1667
pub fn b43_clear_keys(dev: &mut Dev) {
    let count: i32 = if dev.fw_layout.new_kidx_api {
        (B43_NR_GROUP_KEYS + B43_NR_PAIRWISE_KEYS) as i32
    } else {
        (B43_NR_GROUP_KEYS * 2 + B43_NR_PAIRWISE_KEYS) as i32
    };

    for i in 0..count {
        b43_key_clear(dev, i);
    }
}

/// C: main.c:2070 — one TX status of the AC microcode, two passes over
/// XMITSTAT_0..3; false when the queue is empty.
pub fn b43_txstatus_read_ac(dev: &mut Dev, stat: &mut Txstatus) -> bool {
    static REG: [u16; 4] = [B43_MMIO_XMITSTAT_0, B43_MMIO_XMITSTAT_1, B43_MMIO_XMITSTAT_2, B43_MMIO_XMITSTAT_3];
    let mut w = [0u32; 4];

    w[0] = b43_read32(dev, REG[0]);
    if w[0] & 0x00000001 == 0 {
        return false;
    }
    for i in 1..REG.len() {
        w[i] = b43_read32(dev, REG[i]);
    }

    *stat = Txstatus::default();
    for i in 0..REG.len() {
        stat.raw[i] = w[i];
        stat.raw[i + 4] = b43_read32(dev, REG[i]);
    }
    stat.cookie = (w[0] >> 16) as u16;
    stat.acked = (w[0] & B43_TXST_AC_ACKED != 0) as u8;
    stat.intermediate = (w[0] & B43_TXST_AC_INTERMEDIATE != 0) as u8;
    stat.pm_indicated = (w[0] & B43_TXST_AC_PM_INDICATED != 0) as u8;
    stat.supp_reason = field_get(B43_TXST_AC_SUPP, w[0]) as u8;
    stat.frame_count = (w[2] & 0xff) as u8;
    stat.rate_tries[0] = (w[2] & 0xff) as u8;
    stat.rate_tries[1] = ((w[2] >> 16) & 0xff) as u8;
    stat.rate_tries[2] = (w[3] & 0xff) as u8;
    stat.rate_tries[3] = ((w[3] >> 16) & 0xff) as u8;
    stat.mpdus = field_get(B43_TXST_AC_MPDUS, w[0]) as u8;
    stat.ba_ssn = (w[1] & IEEE80211_MAX_SN) as u16;
    stat.ba_bitmap = stat.raw[5] as u64 | ((stat.raw[6] as u64) << 32);
    true
}

/// C: main.c:2127
pub fn b43_txstatus_poll_ac(dev: &mut Dev) {
    let mut stat = Txstatus::default();

    while b43_txstatus_read_ac(dev, &mut stat) {
        b43_handle_txstatus(dev, &stat);
    }
}

/// C: main.c:2186
pub fn b43_txstatus_drain_ac(dev: &mut Dev) {
    let mut stat = Txstatus::default();

    while b43_txstatus_read_ac(dev, &mut stat) {}
}

/// C: main.c:2217
pub fn b43_jssi_read(dev: &mut Dev) -> u32 {
    let mut val: u32 = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_JSSI1) as u32;
    val <<= 16;
    val |= b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_JSSI0) as u32;

    val
}

/// C: main.c:2228
pub fn b43_jssi_write(dev: &mut Dev, jssi: u32) {
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_JSSI0, (jssi & 0x0000FFFF) as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_JSSI1, ((jssi & 0xFFFF0000) >> 16) as u16);
}

/// C: main.c:2236
pub fn b43_generate_noise_sample(dev: &mut Dev) {
    if dev.phy.r#type as u32 == B43_PHYTYPE_N {
        for i in 0..2u16 {
            b43_shm_write32(dev, B43_SHM_SHARED, B43_SHM_SH_NOISEPWR + 4 * i, 0);
        }
    } else {
        b43_jssi_write(dev, 0x7F7F7F7F);
    }
    let v = b43_read32(dev, B43_MMIO_MACCMD) | B43_MACCMD_BGNOISE;
    b43_write32(dev, B43_MMIO_MACCMD, v);
}

/// C: main.c:2251 — top half of the link quality calculation (G and N).
pub fn b43_calculate_link_quality(dev: &mut Dev) {
    if dev.phy.r#type as u32 != B43_PHYTYPE_G && dev.phy.r#type as u32 != B43_PHYTYPE_N {
        return;
    }
    if dev.noisecalc.calculation_running {
        return;
    }
    dev.noisecalc.calculation_running = true;
    dev.noisecalc.nr_samples = 0;

    b43_generate_noise_sample(dev);
}

/// C: main.c:2270 — the noise sample of a PHY that reads its own.
pub fn b43_noise_pwr_report(dev: &mut Dev, pwr: &[u32], cores: u32) {
    if dev.conf.flags & IEEE80211_CONF_OFFCHANNEL != 0 {
        return;
    }
    let noise = b43_noise_pwr_dbm(pwr, cores, -103);
    if noise != 0 {
        dev.stats.link_noise = noise;
    }
}

/// C: main.c:2282 — the AC-PHY has `noise_sample_done`; the G-PHY bottom
/// half after it is not ported.
pub fn handle_irq_noise(dev: &mut Dev) {
    b43_phy_ac_noise_sample_done(dev);
}

/// C: main.c:2357
pub fn handle_irq_tbtt_indication(dev: &mut Dev) {
    if b43_beacon_tbtt(dev) {
        // An AP: the further APs' beacons are queued.
    } else if b43_ps_core(dev) && b43_is_mode(dev, NL80211_IFTYPE_STATION) {
        // Stations only start the TBTT timer for power save.
        dev.irq_mask &= !B43_IRQ_TBTT_INDI;
    } else {
        // FIXME: the last PSpoll frame was sent successfully
        b43_power_saving_ctl_bits(dev, 0);
    }
    if b43_is_mode(dev, NL80211_IFTYPE_ADHOC) {
        dev.dfq_valid = true;
    }
}

/// C: main.c:2373
pub fn handle_irq_atim_end(dev: &mut Dev) {
    if dev.dfq_valid {
        let v = b43_read32(dev, B43_MMIO_MACCMD) | B43_MACCMD_DFQ_VALID;
        b43_write32(dev, B43_MMIO_MACCMD, v);
        dev.dfq_valid = false;
    }
}

/// C: main.c:2391 — pop the power management queue.
pub fn handle_irq_pmq(dev: &mut Dev) {
    let mut tmp: u32 = 0;

    for _ in 0..B43_PMQ_DRAIN_MAX {
        tmp = b43_read32(dev, B43_MMIO_PS_STATUS);
        if tmp & B43_PMQ_NOT_EMPTY == 0 {
            return;
        }
        b43_read32(dev, B43_MMIO_PMQ_ADDR_LO);
        b43_read32(dev, B43_MMIO_PMQ_ADDR_HI);
        // 16bit write is odd, but correct.
        b43_write16(dev, B43_MMIO_PS_STATUS, B43_PMQ_DEL_MULT as u16);
    }
    hw_warn!("Power management queue not drained: 0x{:08x}\n", tmp);
}

/// C: main.c:2436 — a b43 antenna number as the PHY TX control value.
pub fn b43_antenna_to_phyctl(dev: &mut Dev, antenna: i32) -> u16 {
    if b43_phyctl_coremask(dev) {
        return field_prep(B43_TXH_PHY_ANT, dev.txchain as u32) as u16;
    }

    match antenna {
        B43_ANTENNA0 => return B43_TXH_PHY_ANT0 as u16,
        B43_ANTENNA1 => return B43_TXH_PHY_ANT1 as u16,
        B43_ANTENNA2 => return B43_TXH_PHY_ANT2 as u16,
        B43_ANTENNA3 => return B43_TXH_PHY_ANT3 as u16,
        B43_ANTENNA_AUTO0 | B43_ANTENNA_AUTO1 => {
            if dev.phy.r#type as u32 == B43_PHYTYPE_LCN {
                return B43_TXH_PHY_ANT_LCN_LAST as u16;
            }
            if dev.phy.r#type as u32 == B43_PHYTYPE_LP && dev.phy.rev < 2 {
                return B43_TXH_PHY_ANT0 as u16;
            }
            return B43_TXH_PHY_ANT01AUTO as u16;
        }
        _ => {}
    }
    warn_on(true);
    0
}

/// C: main.c:2471 — the TBTT after the current TSF.
pub fn b43_sta_next_tbtt(dev: &mut Dev, beacon_int: u16) -> u32 {
    // ieee80211_tu_to_usec()
    let interval: u32 = beacon_int as u32 * 1024;
    let mut tsf: u64 = 0;

    b43_tsf_read(dev, &mut tsf);
    // div_u64_rem(); C divides by zero on a zero interval.
    let rem = tsf.checked_rem(interval as u64).unwrap_or(0);
    tsf.wrapping_add(interval as u64).wrapping_sub(rem) as u32
}

/// C: main.c:2486 — start the TBTT timer at the next TBTT.
pub fn b43_set_sta_tbtt(dev: &mut Dev, beacon_int: u16) {
    b43_time_lock(dev);
    b43_write32(dev, B43_MMIO_TSF_CFP_REP, (beacon_int as u32) << 16);
    let tbtt = b43_sta_next_tbtt(dev, beacon_int);
    b43_write32(dev, B43_MMIO_TSF_CFP_START, tbtt);
    b43_time_unlock(dev);
}

/// C: main.c:2495
pub fn b43_handle_firmware_panic(dev: &mut Dev) {
    // Read the register that contains the reason code for the panic.
    let reason = b43_shm_read16(dev, B43_SHM_SCRATCH, B43_FWPANIC_REASON_REG as u16);
    hw_err!("Whoopsy, firmware panic! Reason: {}\n", reason);

    match reason as u32 {
        // The device is nonfunctional from now on: no restart.
        B43_FWPANIC_DIE => {}
        B43_FWPANIC_RESTART => b43_controller_restart(dev, b"Microcode panic"),
        _ => {
            hw_err!("The panic reason is unknown.\n");
        }
    }
}

/// `handle_irq_ucode_debug`: B43_IRQ_UCODE_DEBUG, the open-source
/// firmware's debug IRQ. The dumps are B43_DEBUG only.
pub fn handle_irq_ucode_debug(dev: &mut Dev) {
    // The proprietary firmware doesn't have this IRQ.
    if !dev.fw.opensource {
        return;
    }

    let reason = b43_shm_read16(dev, B43_SHM_SCRATCH, B43_DEBUGIRQ_REASON_REG as u16);
    match reason as u32 {
        B43_DEBUGIRQ_PANIC => b43_handle_firmware_panic(dev),
        B43_DEBUGIRQ_DUMP_SHM | B43_DEBUGIRQ_DUMP_REGS | B43_DEBUGIRQ_MARKER => {}
        _ => {
            hw_dbg!("Debug-IRQ triggered for unknown reason: {}\n", reason);
        }
    }
    // Acknowledge the debug-IRQ, so the firmware can continue.
    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_DEBUGIRQ_REASON_REG as u16, B43_DEBUGIRQ_ACK as u16);
}

/// `__ratelimit(&dev->txerr_dump_rs)`
fn b43_txerr_dump_ratelimit(dev: &mut Dev) -> bool {
    let now = jiffies(dev);
    let interval = msecs_to_jiffies(dev, dev.txerr_dump_rs.interval_ms);
    let rs = &mut dev.txerr_dump_rs;

    if interval == 0 {
        return true;
    }
    if rs.begin == 0 {
        rs.begin = now;
    }
    // time_is_before_jiffies(rs->begin + interval)
    if (rs.begin.wrapping_add(interval).wrapping_sub(now) as i64) < 0 {
        rs.begin = now;
        rs.printed = 0;
    }
    if rs.burst != 0 && rs.burst > rs.printed {
        rs.printed += 1;
        true
    } else {
        false
    }
}

/// `b43_ac_dump_tx_state`: what the AC microcode builds its own frames from.
fn b43_ac_dump_tx_state(dev: &mut Dev, why: &str) {
    let width = dev.conf.chandef.width;
    let tuned_width = dev.tuned_chandef.width;
    let macctl = b43_read32(dev, B43_MMIO_MACCTL);
    let hostf5 = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_HOSTF5);
    let prmaxtime = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_PRMAXTIME);
    let prtlen = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_PRTLEN);
    let prssidlen = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_PRSSIDLEN);
    hw_info!(
        "{}: width {}, tuned {}, MACCTL 0x{:08x}, HOSTF5 0x{:04x}, PRMAXTIME {}, PRTLEN {}, PRSSIDLEN 0x{:04x}\n",
        why, width, tuned_width, macctl, hostf5, prmaxtime, prtlen, prssidlen
    );

    let mut phyctl = [0u16; 3];
    let mut cores = [0u16; 5];
    for j in 0..phyctl.len() {
        phyctl[j] = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC + 2 * j as u16);
    }
    for j in 0..cores.len() {
        cores[j] = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_TXCORE_AC + 2 * j as u16);
    }
    hw_info!(
        "{}: beacon phyctl {:04x} {:04x} {:04x}, TX cores {:04x} {:04x} {:04x} {:04x} {:04x}\n",
        why, phyctl[0], phyctl[1], phyctl[2], cores[0], cores[1], cores[2], cores[3], cores[4]
    );

    // wl->hw->wiphy->bands[b43_current_band(wl)]->bitrates
    let rates = b43_band_rates(b43_current_band(dev));
    for rate in rates.iter() {
        let mut direct: u16 = 0;
        let mut basic: u16 = 0;
        let mut blk = [0u16; B43_AC_RT_BLOCK_WORDS];

        let slot = b43_rate_map_slot(rate.hw_value, &mut direct, &mut basic);
        let ptr = b43_shm_read16(dev, B43_SHM_SHARED, direct.wrapping_add(slot.wrapping_mul(2)));
        for j in 0..blk.len() {
            blk[j] = if ptr != 0 {
                b43_shm_read16(dev, B43_SHM_SHARED, ptr.wrapping_mul(2).wrapping_add(2 * j as u16))
            } else {
                0
            };
        }
        let basic_v = b43_shm_read16(dev, B43_SHM_SHARED, basic.wrapping_add(slot.wrapping_mul(2)));
        hw_info!(
            "{}: {}.{} Mb/s direct 0x{:04x} basic 0x{:04x}, block {:04x} {:04x} {:04x} {:04x} {:04x} {:04x} {:04x} {:04x} {:04x} {:04x}\n",
            why,
            rate.bitrate / 10,
            rate.bitrate % 10,
            ptr,
            basic_v,
            blk[0],
            blk[1],
            blk[2],
            blk[3],
            blk[4],
            blk[5],
            blk[6],
            blk[7],
            blk[8],
            blk[9]
        );
    }
}

/// C: main.c:2695 — report the TX fault the microcode saved.
pub fn b43_ac_report_phy_txerr(dev: &mut Dev) {
    let base: u16 = match dev.fw_layout.shm {
        Some(shm) => shm.txerr,
        None => 0,
    };
    let mut ctl = [0u16; 3];
    let mut plcp = [0u16; 7];

    if base == 0 {
        hw_warn!("PHY transmission error; no TX fault copy known for firmware {}\n", dev.fw.rev);
        return;
    }
    if b43_shm_read16(dev, B43_SHM_SHARED, base) == 0 {
        hw_warn!("PHY transmission error; the ucode saved no TX fault\n");
        return;
    }
    for i in 0..ctl.len() {
        ctl[i] = b43_shm_read16(dev, B43_SHM_SHARED, base.wrapping_add(B43_TXERR_PHYCTL as u16).wrapping_add(2 * i as u16));
    }
    for i in 0..plcp.len() {
        plcp[i] = b43_shm_read16(dev, B43_SHM_SHARED, base.wrapping_add(B43_TXERR_PLCP as u16).wrapping_add(2 * i as u16));
    }
    let status = b43_shm_read16(dev, B43_SHM_SHARED, base.wrapping_add(B43_TXERR_STATUS as u16));
    let frame = b43_shm_read16(dev, B43_SHM_SHARED, base.wrapping_add(B43_TXERR_FRAME as u16));
    hw_warn!(
        "PHY transmission error; first TX fault saved by the ucode: reg 0x{:04x}, frame 0x{:04x}, phyctl {:04x} {:04x} {:04x}, plcp {:04x} {:04x} {:04x} {:04x} {:04x} {:04x} {:04x}\n",
        status, frame, ctl[0], ctl[1], ctl[2], plcp[0], plcp[1], plcp[2], plcp[3], plcp[4], plcp[5], plcp[6]
    );
    if b43_txerr_dump_ratelimit(dev) {
        b43_ac_dump_tx_state(dev, "TX fault");
    }
    b43_shm_write16(dev, B43_SHM_SHARED, base, 0);
}

/// C: main.c:2910 — the hard IRQ: collect and acknowledge the reasons.
// glue: under wl->hardirq_lock.
pub fn b43_do_interrupt(dev: &mut Dev) -> /*irqreturn_t*/u32 {
    let mut dma_reason = [0u32; 6];

    let mut reason = b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
    if reason == 0xffffffff {
        // shared IRQ
        return IRQ_NONE;
    }
    reason &= dev.irq_mask;
    if reason == 0 {
        return IRQ_NONE;
    }

    dma_reason[0] = b43_read32(dev, B43_MMIO_DMA0_REASON) & 0x0001FC00;
    dma_reason[1] = b43_read32(dev, B43_MMIO_DMA1_REASON) & 0x0000DC00;
    dma_reason[2] = b43_read32(dev, B43_MMIO_DMA2_REASON) & 0x0000DC00;
    dma_reason[3] = b43_read32(dev, B43_MMIO_DMA3_REASON) & 0x0001DC00;
    dma_reason[4] = b43_read32(dev, B43_MMIO_DMA4_REASON) & 0x0000DC00;
    // Unused ring: DMA5_REASON

    // ACK the interrupt.
    b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, reason);
    b43_write32(dev, B43_MMIO_DMA0_REASON, dma_reason[0]);
    b43_write32(dev, B43_MMIO_DMA1_REASON, dma_reason[1]);
    b43_write32(dev, B43_MMIO_DMA2_REASON, dma_reason[2]);
    b43_write32(dev, B43_MMIO_DMA3_REASON, dma_reason[3]);
    b43_write32(dev, B43_MMIO_DMA4_REASON, dma_reason[4]);

    // Disable IRQs on the device. The IRQ thread handler will re-enable them.
    b43_write32(dev, B43_MMIO_GEN_IRQ_MASK, 0);
    // Add to the reasons the thread has not taken yet.
    dev.irq_reason |= reason;
    for i in 0..dma_reason.len() {
        dev.dma_reason[i] |= dma_reason[i];
    }

    IRQ_WAKE_THREAD
}

/// C: main.c:3395
pub fn b43_adjust_opmode(dev: &mut Dev) {
    let mut ctl = b43_read32(dev, B43_MMIO_MACCTL);

    // Reset status to STA infrastructure mode.
    ctl &= !B43_MACCTL_AP;
    ctl &= !B43_MACCTL_KEEP_CTL;
    ctl &= !B43_MACCTL_KEEP_BADPLCP;
    ctl &= !B43_MACCTL_KEEP_BAD;
    ctl &= !B43_MACCTL_PROMISC;
    ctl &= !B43_MACCTL_BEACPROMISC;
    ctl |= B43_MACCTL_INFRA;

    if (b43_is_mode(dev, NL80211_IFTYPE_AP) || b43_is_mode(dev, NL80211_IFTYPE_MESH_POINT)) && !dev.cac_pending {
        ctl |= B43_MACCTL_AP;
    } else if b43_is_mode(dev, NL80211_IFTYPE_ADHOC) {
        ctl &= !B43_MACCTL_INFRA;
    }

    if dev.filter_flags & FIF_CONTROL != 0 {
        ctl |= B43_MACCTL_KEEP_CTL;
    }
    // A mesh point keeps bad frames: the microcode runs it as an AP.
    if dev.filter_flags & FIF_FCSFAIL != 0 || b43_nphy_ht_enabled(dev) || b43_is_mode(dev, NL80211_IFTYPE_MESH_POINT) {
        ctl |= B43_MACCTL_KEEP_BAD;
    }
    if dev.filter_flags & FIF_PLCPFAIL != 0 {
        ctl |= B43_MACCTL_KEEP_BADPLCP;
    }
    if dev.filter_flags & FIF_BCN_PRBRESP_PROMISC != 0 {
        ctl |= B43_MACCTL_BEACPROMISC;
    }
    if dev.filter_flags & FIF_OTHER_BSS != 0 {
        ctl |= B43_MACCTL_PROMISC;
    }
    // The stock driver runs an AP with beacon promiscuity on these PHYs.
    if ctl & B43_MACCTL_AP != 0
        && (dev.phy.r#type as u32 == B43_PHYTYPE_AC
            || dev.phy.r#type as u32 == B43_PHYTYPE_HT
            || dev.phy.r#type as u32 == B43_PHYTYPE_LCN40)
    {
        ctl |= B43_MACCTL_BEACPROMISC;
    }

    // Workaround: old hardware filters badly, run promisc there.
    if dev.core_rev <= 4 {
        ctl |= B43_MACCTL_PROMISC;
    }

    b43_macctl_write(dev, ctl);

    let mut cfp_pretbtt: u16 = 2;
    if ctl & B43_MACCTL_INFRA != 0 && ctl & B43_MACCTL_AP == 0 {
        if dev.chip_id == 0x4306 && dev.chip_rev == 3 {
            cfp_pretbtt = 100;
        } else {
            cfp_pretbtt = 50;
        }
    }
    b43_write16(dev, 0x612, cfp_pretbtt);

    // Beacon TSF offset: 0x183 for a station, 0x3a when beaconing.
    if dev.core_rev >= 42 {
        let sta = ctl & B43_MACCTL_INFRA != 0 && ctl & B43_MACCTL_AP == 0;

        // A beaconing BSS restarts its DTIM count.
        if !sta {
            b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_DTIMC, 0);
        }
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BTSFOFF, if sta { 0x0183 } else { 0x003a });
    }

    // Keep the power management queue discarded, also on an AP.
    b43_macctl_maskset(dev, !0, B43_MACCTL_DISCPMQ);
}

/// C: main.c:3645 — the TX antenna of the frames the firmware sends.
pub fn b43_mgmtframe_txantenna(dev: &mut Dev, antenna: i32) {
    if !dev.fw_layout.phytxctl_shm {
        return;
    }
    let mut ant = b43_antenna_to_phyctl(dev, antenna);

    // Probe responses, then ACK/CTS, as brcms_c_ucode_txant_set()
    let mut tmp = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_PRPHYCTL);
    tmp = (tmp & !(B43_TXH_PHY_ANT as u16)) | ant;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRPHYCTL, tmp);
    tmp = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_ACKCTSPHYCTL);
    tmp = (tmp & !(B43_TXH_PHY_ANT as u16)) | ant;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_ACKCTSPHYCTL, tmp);

    // The BCM4313's wl answers on antenna 0, on antenna 1 with boardflags2
    // bit 23.
    if dev.chip_id == 0x4313 && antenna == B43_ANTENNA_DEFAULT {
        if dev.bus.sprom.boardflags2_hi as u32 & B43_BFH2_4313_RSP_ANT1 != 0 {
            ant = B43_TXH_PHY_ANT_LCN1 as u16;
        } else {
            ant = B43_TXH_PHY_ANT_LCN0 as u16;
        }
        tmp = (tmp & !(B43_TXH_PHY_ANT as u16)) | ant;
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_ACKCTSPHYCTL, tmp);
    }
}

/// C: main.c:4104
pub fn b43_periodic_every60sec(dev: &mut Dev) {
    // ops->pwork_60sec
    b43_phy_ac_op_pwork_60sec(dev);

    // Force check the TX power emission now.
    b43_phy_txpower_check(dev, B43_TXPWR_IGNORE_TIME);
}

/// C: main.c:4115
pub fn b43_periodic_every30sec(dev: &mut Dev) {
    // Update device statistics.
    b43_calculate_link_quality(dev);
}

/// C: main.c:4127 — the RTS and FCS counters since their last read.
// glue: dev.ieee_stats is wl->ieee_stats, which b43_op_get_stats() returns.
pub fn b43_macstat_update(dev: &mut Dev, count: bool) {
    let rts = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_TXRTSFRM);
    let cts = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_RXCTSUCAST);
    let badfcs = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_RXBADFCS);

    if count {
        let rts_new = rts.wrapping_sub(dev.macstat_txrts);
        let cts_new = cts.wrapping_sub(dev.macstat_rxcts);
        let stats = &mut dev.ieee_stats;
        stats.dot11RTSSuccessCount = stats.dot11RTSSuccessCount.wrapping_add(cts_new as u32);
        if rts_new > cts_new {
            stats.dot11RTSFailureCount = stats.dot11RTSFailureCount.wrapping_add((rts_new - cts_new) as u32);
        }
        stats.dot11FCSErrorCount = stats.dot11FCSErrorCount.wrapping_add(badfcs.wrapping_sub(dev.macstat_badfcs) as u32);
    }
    dev.macstat_txrts = rts;
    dev.macstat_rxcts = cts;
    dev.macstat_badfcs = badfcs;
    dev.macstat_txstatus = 0;
}

/// C: main.c:4150
pub fn b43_periodic_every15sec(dev: &mut Dev) {
    if dev.fw.opensource {
        // Check if the firmware is still alive: its idle loop clears this.
        let wdr = b43_shm_read16(dev, B43_SHM_SCRATCH, B43_WATCHDOG_REG as u16);
        if wdr != 0 {
            hw_err!("Firmware watchdog: The firmware died!\n");
            b43_controller_restart(dev, b"Firmware watchdog");
            return;
        } else {
            b43_shm_write16(dev, B43_SHM_SCRATCH, B43_WATCHDOG_REG as u16, 1);
        }
    }

    // ops->pwork_15sec: NULL on the AC-PHY
    if dev.phy.nphy_ht {
        b43_macstat_update(dev, true);
    }

    dev.phy.txerr_cnt = B43_PHY_TX_BADNESS_LIMIT as i32;
}

/// C: main.c:4204 — with 1-second PHY work the tick is a second.
pub fn b43_periodic_ticks_per_15sec(_dev: &mut Dev) -> u32 {
    // ops->pwork_1sec: the AC-PHY has it
    15
}

/// C: main.c:4209
pub fn do_periodic_work(dev: &mut Dev) {
    let ticks = b43_periodic_ticks_per_15sec(dev);

    b43_phy_ac_op_pwork_1sec(dev);

    if dev.periodic_state % ticks != 0 {
        return;
    }
    let state = dev.periodic_state / ticks;
    if state % 4 == 0 {
        b43_periodic_every60sec(dev);
    }
    if state % 2 == 0 {
        b43_periodic_every30sec(dev);
    }
    b43_periodic_every15sec(dev);
}

/// C: main.c:4313
pub fn b43_security_init(dev: &mut Dev) {
    dev.ktp = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_KTP);
    // KTP is a word address, SHM is addressed bytewise.
    dev.ktp = dev.ktp.wrapping_mul(2);
    // Number of RCMTA address slots.
    if dev.fw_layout.rcmta_count {
        b43_write16(dev, B43_MMIO_RCMTA_COUNT, B43_NR_PAIRWISE_KEYS as u16);
    }
    // Clear the key memory.
    b43_clear_keys(dev);
}

/// C: main.c:5419
pub fn b43_set_beacon_listen_interval(dev: &mut Dev, interval: u16) {
    let interval = core::cmp::min(interval, 0xFF);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BCN_LI, interval);
}

/// C: main.c:5509 — the HT-PHY's CCK reception. The station walk and
/// `b43_phy_ht_set_cck_rx()` are not ported: the BCM4360 has an AC-PHY.
pub fn b43_update_cck_rx(dev: &mut Dev, _sta: Option<&Sta>, _present: bool) {
    if dev.phy.r#type as u32 != B43_PHYTYPE_HT {
        return;
    }
}

/// C: main.c:5571 — whether the AP waits for the channel availability check.
pub fn b43_ac_cac_needed(wl: &mut Dev, conf: &Conf) -> bool {
    conf.chandef.chan.flags & IEEE80211_CHAN_RADAR != 0 && b43_is_mode(wl, NL80211_IFTYPE_AP) && !b43_beaconing(wl)
}

/// C: main.c:5593 — whether the radio is on the AP's own channel.
// glue: dev.vif.chanreq_oper is wl->vif->bss_conf.chanreq.oper; C compares
// the channel pointers, here their frequency.
pub fn b43_ac_on_ap_channel(wl: &mut Dev, conf: &Conf) -> bool {
    wl.vif.present
        && wl.vif.chanreq_oper.chan.center_freq == conf.chandef.chan.center_freq
        && wl.vif.chanreq_oper.chan.freq_offset == conf.chandef.chan.freq_offset
}

/// C: main.c:5607 — whether the AP on this channel detects radars.
pub fn b43_ac_radar_arm_wanted(wl: &mut Dev, conf: &Conf) -> bool {
    match conf.chandef.width {
        NL80211_CHAN_WIDTH_20_NOHT | NL80211_CHAN_WIDTH_20 | NL80211_CHAN_WIDTH_40 | NL80211_CHAN_WIDTH_80 => {}
        _ => return false,
    }
    CONFIG_B43_NEXT_DFS
        && conf.chandef.chan.flags & IEEE80211_CHAN_RADAR != 0
        && b43_is_mode(wl, NL80211_IFTYPE_AP)
        && b43_ac_on_ap_channel(wl, conf)
}

/// `cfg80211_chandef_identical()`; channels compare by frequency, as the
/// pointers to the wiphy's channels do.
fn cfg80211_chandef_identical(c1: &ChanDef, c2: &ChanDef) -> bool {
    c1.chan.center_freq == c2.chan.center_freq
        && c1.chan.freq_offset == c2.chan.freq_offset
        && c1.width == c2.width
        && c1.center_freq1 == c2.center_freq1
        && c1.center_freq2 == c2.center_freq2
}

/// C: main.c:5637 — whether this config call needs the radio retuned.
pub fn b43_retune_needed(dev: &mut Dev, def: &ChanDef) -> bool {
    let cur = dev.tuned_chandef;

    if cur.chan.center_freq == 0 {
        return true;
    }
    if cfg80211_chandef_identical(&cur, def) {
        return false;
    }
    !(def.chan.center_freq == cur.chan.center_freq
        && def.chan.freq_offset == cur.chan.freq_offset
        && def.width == NL80211_CHAN_WIDTH_20_NOHT
        && !b43_beaconing(dev))
}

/// C: main.c:5693 — the recycle and calibrations a scan put off.
pub fn b43_scan_retune(dev: &mut Dev) {
    if !dev.scan_detuned {
        return;
    }
    dev.scan_detuned = false;
    dev.tuned_chandef = dev.conf.chandef;
    b43_mac_suspend(dev);
    // ops->channel_calibrate: the AC-PHY has it
    if b43_phy_recycle(dev) == 0 {
        b43_phy_ac_op_channel_calibrate(dev, false);
    } else {
        b43_mac_enable(dev);
    }
}

/// `ring->ops->tx_suspend(ring)` (op64/op32_tx_suspend)
fn b43_dma_ring_tx_suspend(dev: &mut Dev, r: usize) {
    let base = dev.dma.ring[r].mmio_base;

    if dev.dma.ring[r].r#type == B43_DMA_64BIT {
        let reg = base.wrapping_add(B43_DMA64_TXCTL as u16);
        let v = b43_read32(dev, reg) | B43_DMA64_TXSUSPEND;
        b43_write32(dev, reg, v);
    } else {
        let reg = base.wrapping_add(B43_DMA32_TXCTL as u16);
        let v = b43_read32(dev, reg) | B43_DMA32_TXSUSPEND;
        b43_write32(dev, reg, v);
    }
}

/// `ring->ops->tx_resume(ring)` (op64/op32_tx_resume)
fn b43_dma_ring_tx_resume(dev: &mut Dev, r: usize) {
    let base = dev.dma.ring[r].mmio_base;

    if dev.dma.ring[r].r#type == B43_DMA_64BIT {
        let reg = base.wrapping_add(B43_DMA64_TXCTL as u16);
        let v = b43_read32(dev, reg) & !B43_DMA64_TXSUSPEND;
        b43_write32(dev, reg, v);
    } else {
        let reg = base.wrapping_add(B43_DMA32_TXCTL as u16);
        let v = b43_read32(dev, reg) & !B43_DMA32_TXSUSPEND;
        b43_write32(dev, reg, v);
    }
}

/// C: main.c:5720 — the channel availability check mutes the MAC: the TX
/// FIFOs, the station row of the address match table, MACCTL's AP bit.
pub fn b43_ac_cac_match_gate(dev: &mut Dev, open: bool) {
    let fifo: [usize; 5] = [RING_AC_BE, RING_AC_VO, RING_AC_BK, RING_AC_VI, RING_MCAST];
    let ap = b43_is_mode(dev, NL80211_IFTYPE_AP);
    let mut read = false;
    let mut macctl: u32 = 0;

    for &r in fifo.iter() {
        if b43_using_pio_transfers(dev) || !dev.dma.ring[r].present {
            break;
        }
        if open {
            b43_dma_ring_tx_resume(dev, r);
            continue;
        }
        macctl = b43_read32(dev, B43_MMIO_MACCTL);
        read = true;
        b43_dma_ring_tx_suspend(dev, r);
    }
    if b43_amt_wide(dev) {
        let mac = dev.mac_addr;
        if open {
            b43_amt_write(dev, B43_AMT_SELF as u16, &mac, B43_AMT_F_SELF as u16);
        } else {
            b43_amt_write(dev, B43_AMT_SELF as u16, &[], 0);
        }
    }
    if open {
        if ap {
            b43_macctl_maskset(dev, !0, B43_MACCTL_AP);
        }
        // ops->channel_calibrate: the AC-PHY has it
        b43_mac_suspend(dev);
        b43_phy_ac_op_channel_calibrate(dev, true);
        return;
    }
    // The interface may have come up before the check started.
    if !read {
        macctl = b43_read32(dev, B43_MMIO_MACCTL);
    }
    if macctl & B43_MACCTL_AP != 0 {
        b43_macctl_maskset(dev, !B43_MACCTL_AP, 0);
    }
}

/// C: main.c:5939 — the basic rate map from the direct map, for `brates`.
// glue: wl->hw->wiphy->bands[]'s rates are b43_band_rates().
pub fn b43_update_basic_rates(dev: &mut Dev, brates: u32) {
    let band = b43_current_band(dev);
    let sband = SupportedBand { band, bitrates: b43_band_rates(band) };

    for rate in sband.bitrates.iter() {
        let direct: u16;
        let basic: u16;
        let mut offset: u16;

        if b43_is_cck_rate(rate.hw_value as i32) {
            direct = B43_SHM_SH_CCKDIRECT;
            basic = B43_SHM_SH_CCKBASIC;
            offset = b43_plcp_get_ratecode_cck(rate.hw_value as u8) as u16;
            offset &= 0xF;
        } else {
            direct = B43_SHM_SH_OFDMDIRECT;
            basic = B43_SHM_SH_OFDMBASIC;
            offset = b43_plcp_get_ratecode_ofdm(rate.hw_value as u8) as u16;
            offset &= 0xF;
        }

        let response = b43_response_rate(&sband, brates, rate.hw_value as u8);
        let mut basic_offset: u16 = if b43_is_cck_rate(response as i32) {
            b43_plcp_get_ratecode_cck(response) as u16
        } else {
            b43_plcp_get_ratecode_ofdm(response) as u16
        };
        basic_offset &= 0xF;

        // The pointer we need to point to, from the direct map
        let rateptr = if dev.dirmap_read {
            if direct == B43_SHM_SH_CCKDIRECT {
                dev.dirmap_cck[basic_offset as usize]
            } else {
                dev.dirmap_ofdm[basic_offset as usize]
            }
        } else {
            b43_shm_read16(dev, B43_SHM_SHARED, direct + 2 * basic_offset)
        };
        // and write it to the basic map
        b43_shm_write16(dev, B43_SHM_SHARED, basic + 2 * offset, rateptr);
    }
}

/// C: main.c:6827 — the TSF CFP pre-TBTT, in us.
pub fn b43_set_pretbtt(dev: &mut Dev) {
    let pretbtt: u16 = if b43_is_mode(dev, NL80211_IFTYPE_ADHOC) || dev.phy.r#type as u32 == B43_PHYTYPE_AC {
        2
    } else {
        250
    };

    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRETBTT, pretbtt);
    b43_write16(dev, B43_MMIO_TSF_CFP_PRETBTT, pretbtt);
}

/// C: main.c:8951 — ask for a hardware reset.
// glue: the restart work (C's b43_chip_reset()) is the glue's, which
// queues it when dev.restart_pending is set (b43_restart_prepare()).
pub fn b43_controller_restart(dev: &mut Dev, reason: &[u8]) {
    let reason = core::str::from_utf8(reason).unwrap_or("?");

    // Must avoid requeueing, if we are in shutdown.
    if b43_status(dev) < B43_STAT_INITIALIZED {
        hw_info!("Controller RESET ({}) ignored, device down\n", reason);
        return;
    }
    hw_err!("Controller RESET ({}) ...\n", reason);
    dev.restart_pending = true;
}
