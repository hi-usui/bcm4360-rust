// SPDX-License-Identifier: GPL-2.0
//! Wake on WLAN from suspend to RAM (not in b43-next): Broadcom's wake
//! microcode. In suspend to RAM the host stops and the card's PCIe link
//! goes down, so the driver cannot look at frames itself, as it does in
//! suspend to idle (`hw::wowlan`). Instead the D11 core runs a second
//! microcode that stays associated, decrypts and matches frames itself and
//! signals PME when a trigger matches.
//!
//! The interface (`docs/wake-microcode.md`) was taken from how Apple's and
//! Broadcom's own drivers load and set up this microcode. Unlike them, the
//! station stays awake (no power save): the AP sends at once, as it did
//! while the host ran, and no PS-Poll is needed.

use super::*;
use super::bcma::ClkMode;

/// The wake microcode and its initial values, in b43's file format
/// (`tools/wake-firmware.py`). Empty when not installed.
#[derive(Clone, Copy, Default)]
pub struct WakeFirmware {
    /// `ucode42_wowl.fw`: without an AES-CCMP pairwise key.
    pub ucode: &'static [u8],
    /// `ucode42_aeswake.fw`: with an AES-CCMP pairwise key.
    pub ucode_aes: &'static [u8],
    /// `wakeac1initvals42.fw`
    pub initvals: &'static [u8],
    /// `wakeac1bsinitvals42.fw`
    pub initvals_band: &'static [u8],
}

impl WakeFirmware {
    /// All four files are there and well formed.
    pub fn ok(&self) -> bool {
        ucode_ok(self.ucode) && ucode_ok(self.ucode_aes) && initvals_ok(self.initvals) && initvals_ok(self.initvals_band)
    }
}

fn ucode_ok(f: &[u8]) -> bool {
    let data = b43_fw_data(f);
    f.first() == Some(&b'u') && !data.is_empty() && data.len() % 4 == 0 && b43_fw_hdr_size(f) as usize == data.len()
}

/// The file's entries are as many as its header says and fill it.
fn initvals_ok(f: &[u8]) -> bool {
    if f.first() != Some(&b'i') {
        return false;
    }
    let mut d = b43_fw_data(f);
    for _ in 0..b43_fw_hdr_size(f) {
        let Some(o) = d.get(..2) else { return false };
        let offset = u16::from_be_bytes([o[0], o[1]]) as u32;
        let len = if offset & B43_IV_32BIT != 0 { 6 } else { 4 };
        if d.len() < len || offset & B43_IV_OFFSET_MASK >= 0x1000 {
            return false;
        }
        d = &d[len..];
    }
    d.is_empty()
}

/// Wake flags (SHM `0xd4`), the bits of Linux brcmfmac's `BRCMF_WOWL_*`.
pub const WOWL_MAGIC: u16 = 1 << 0;
pub const WOWL_NET: u16 = 1 << 1;
pub const WOWL_DIS: u16 = 1 << 2;
pub const WOWL_RETR: u16 = 1 << 3;
pub const WOWL_BCN: u16 = 1 << 4;
pub const WOWL_M1: u16 = 1 << 6;
pub const WOWL_EAPID: u16 = 1 << 7;
pub const WOWL_GTK_FAILURE: u16 = 1 << 10;
/// In the wake reason only: the frame was broadcast.
pub const WOWL_BCAST: u16 = 1 << 15;
/// Reasons that mean the association is gone, as Broadcom's drivers take
/// them. `RETR`, the AP's TSF going back, is not one: the AP may still
/// know the station; if not, it says so when the station next sends.
pub const WOWL_LINK_LOST: u16 = WOWL_DIS | WOWL_BCN | WOWL_GTK_FAILURE;
/// No wake reason: Broadcom's drivers take `0xffff` as none; the driver
/// clears the word before arming, so 0 is none too.
pub fn wowl_reason_none(reason: u16) -> bool {
    reason == 0 || reason == 0xffff
}

/// A wake reason in words, for the log.
pub struct WowlReason(pub u16);

impl core::fmt::Display for WowlReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        const NAMES: [(u16, &str); 8] = [
            (WOWL_MAGIC, "a magic packet"),
            (WOWL_NET, "a pattern"),
            (WOWL_DIS, "a deauthentication or disassociation"),
            (WOWL_RETR, "the AP's TSF going back"),
            (WOWL_BCN, "a beacon loss"),
            (WOWL_M1, "a 4-way handshake"),
            (WOWL_EAPID, "an EAP identity request"),
            (WOWL_GTK_FAILURE, "a group key handshake"),
        ];
        let mut n = 0;
        for (bit, name) in NAMES {
            if self.0 & bit != 0 {
                f.write_str(if n == 0 { "" } else { ", " })?;
                f.write_str(name)?;
                n += 1;
            }
        }
        if n == 0 {
            f.write_str("an unknown trigger")?;
        }
        if self.0 & WOWL_BCAST != 0 {
            f.write_str(" (broadcast)")?;
        }
        write!(f, " (reason 0x{:04x})", self.0)
    }
}

// The wake microcode's shared memory (byte offsets).
const SHM_EXTLNA: u16 = 0x64;
const SHM_TIMING: u16 = 0x5c;
const SHM_PATTERNS: u16 = 0x7e;
const SHM_CONFIG: u16 = 0x9e;
const SHM_AID: u16 = 0xc4;
const SHM_CIPHERS: u16 = 0xd2;
const SHM_FLAGS: u16 = 0xd4;
const SHM_REASON: u16 = 0xd6;
const SHM_BCN_LOSS: u16 = 0xd8;
/// Per key slot, 14 bytes: TKIP phase 1 key, then the high 32 bits of the
/// TKIP IV or CCMP PN at `+0xa`.
const SHM_TSC: u16 = 0x318;
const SHM_PATTERN_COUNT: u16 = 0x35e;
/// Per key slot, a word: slot × 16 + cipher.
const SHM_KEY_CIPHER: u16 = 0x36c;
/// Per key slot, 24 bytes: the receive PN of 4 TIDs, its low 16 bits then
/// its high 32 bits.
const SHM_RX_PN: u16 = 0x400;
/// The station address shifted by a byte, then as it is: the magic packet.
const SHM_MAGIC_SHIFTED: u16 = 0x4a8;
const SHM_MAGIC: u16 = 0x4ae;
/// The transmit context of the null-data template.
const SHM_TX_CTX: u16 = 0x70c;
const SHM_TX_SEQ: u16 = 0x7a8;
const SHM_TX_PN: u16 = 0x7aa;
/// The null-data template, in template RAM.
const TPL_NULL: u16 = 0x18;
/// In the configuration block (2 × SHM `0x9e`): the start (cleared), the
/// lengths and the periods of the two keep-alive frames (0: none).
const CFG_CLEAR: [u16; 7] = [0x0, 0x2, 0x4, 0x6, 0x8, 0x1e, 0x20];

/// Host flags word 1: the keys are set (`+0x314e`).
const MHF1_KEYS: u16 = 0x4000;
/// Host flags word 2, bit 4: cleared for the wake microcode.
const MHF2_CLEAR: u16 = 0x0010;
/// MACCTL while the microcode loads, and to start it.
const MACCTL_LOAD: u32 = B43_MACCTL_IHR_ENABLED | B43_MACCTL_PSM_JMP0 | B43_MACCTL_PSM_RUN;
const MACCTL_START: u32 = B43_MACCTL_AWAKE | B43_MACCTL_INFRA | B43_MACCTL_IHR_ENABLED | B43_MACCTL_PSM_RUN;
/// The wake microcode's code for AES-CCMP (b43's `B43_SEC_ALGO_AES` in the
/// d11 numbering).
const CIPHER_AES: u16 = 5;
/// Group keys at slots 0-3 (their index), the pairwise key at slot 4.
const SLOT_PAIRWISE: usize = 4;
const SLOTS: usize = 5;

/// The station's side of wake on WLAN.
#[derive(Clone, Copy, Debug, Default)]
pub struct WowlConfig {
    /// `WOWL_*`
    pub flags: u16,
    pub addr: [u8; 6],
    pub bssid: [u8; 6],
    pub aid: u16,
    pub dtim_period: u8,
    /// The pairwise key's next transmit packet number.
    pub tx_pn: u64,
}

/// What the wake microcode left, read at resume.
#[derive(Clone, Copy, Debug, Default)]
pub struct WowlResult {
    /// The D11 core was still up: the card kept its power and was not
    /// reset. Without it the rest is not read.
    pub alive: bool,
    /// `WOWL_*`; none if `wowl_reason_none()`
    pub reason: u16,
    /// The pairwise key's next transmit packet number.
    pub tx_pn: u64,
    /// The chip was then reset, and its bus set up again.
    pub chip_reset: bool,
}

#[derive(Clone, Copy, Default)]
struct WowlKey {
    present: bool,
    key: [u8; 16],
    addr: [u8; 6],
}

/// The AES-CCMP keys of the association, from the running microcode's key
/// table: group keys at their index, the AP's pairwise key at slot 4.
fn wowl_keys_read(dev: &mut Dev, bssid: &[u8; 6]) -> [WowlKey; SLOTS] {
    let mut keys = [WowlKey::default(); SLOTS];
    let pairwise_start = if dev.fw_layout.new_kidx_api { B43_NR_GROUP_KEYS } else { 2 * B43_NR_GROUP_KEYS } as usize;
    for i in 0..dev.key.len() {
        let k = dev.key[i];
        if !k.present || k.algorithm != B43_SEC_ALGO_AES {
            continue;
        }
        let slot = if i < B43_NR_GROUP_KEYS as usize {
            i
        } else if i >= pairwise_start && k.addr == *bssid {
            SLOT_PAIRWISE
        } else {
            continue;
        };
        if keys[slot].present {
            continue;
        }
        let mut w = WowlKey { present: true, addr: k.addr, key: [0; 16] };
        let base = dev.ktp as u32 + i as u32 * B43_SEC_KEYSIZE;
        for j in (0..w.key.len()).step_by(2) {
            let v = b43_shm_read16(dev, B43_SHM_SHARED, (base + j as u32) as u16);
            w.key[j..j + 2].copy_from_slice(&v.to_le_bytes());
        }
        keys[slot] = w;
    }
    keys
}

/// The wake microcode's state, for the debug log.
fn wowl_state_log(dev: &mut Dev, when: &str) {
    let macctl = b43_read32(dev, B43_MMIO_MACCTL);
    let psm = b43_read32(dev, B43_MMIO_PSM_DEBUG);
    let irq = b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
    let rev = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEREV);
    let patch = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEPATCH);
    let flags = b43_shm_read16(dev, B43_SHM_SHARED, SHM_FLAGS);
    let reason = b43_shm_read16(dev, B43_SHM_SHARED, SHM_REASON);
    let mut tsf = 0;
    b43_tsf_read(dev, &mut tsf);
    hw_dbg!(
        "WoWLAN: {}: microcode {}.{}, MACCTL 0x{:08x}, PSM 0x{:08x}, IRQ 0x{:08x}, flags 0x{:04x}, reason 0x{:04x}, TSF {}\n",
        when, rev, patch, macctl, psm, irq, flags, reason, tsf
    );
}

fn shm_write_bytes(dev: &mut Dev, offset: u16, data: &[u8]) {
    for (i, c) in data.chunks(2).enumerate() {
        let v = u16::from_le_bytes([c[0], c.get(1).copied().unwrap_or(0)]);
        b43_shm_write16(dev, B43_SHM_SHARED, offset + 2 * i as u16, v);
    }
}

fn tpl_write_bytes(dev: &mut Dev, offset: u16, data: &[u8]) {
    for (i, c) in data.chunks(4).enumerate() {
        let mut b = [0u8; 4];
        b[..c.len()].copy_from_slice(c);
        b43_ram_write(dev, offset + 4 * i as u16, u32::from_le_bytes(b));
    }
}

/// Loads and starts the wake microcode and writes its initial values
/// (`wlc_wowl_dnld_ucode_inits`): it suspends itself once up.
fn wowl_ucode_load(dev: &mut Dev, ucode: &[u8]) -> i32 {
    b43_write32(dev, B43_MMIO_MACCTL, MACCTL_LOAD);
    b43_shm_control_word(dev, B43_SHM_UCODE | B43_SHM_AUTOINC_W, 0x0000);
    for w in b43_fw_data(ucode).chunks_exact(4) {
        b43_write32(dev, B43_MMIO_SHM_DATA, u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
    }
    b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_ALL);
    b43_write32(dev, B43_MMIO_MACCTL, MACCTL_START);
    let start = ktime_us(dev);
    while b43_read32(dev, B43_MMIO_GEN_IRQ_REASON) & B43_IRQ_MAC_SUSPENDED == 0 {
        if ktime_us(dev).wrapping_sub(start) > 1_000_000 {
            hw_err!(
                "WoWLAN: wake microcode did not start (psmdebug 0x{:08X})\n",
                b43_read32(dev, B43_MMIO_PSM_DEBUG)
            );
            return -ENODEV;
        }
        udelay(dev, 20);
    }
    let fw = dev.wowl_fw;
    for file in [fw.initvals, fw.initvals_band] {
        let err = b43_write_initvals(dev, b43_fw_data(file), b43_fw_hdr_size(file) as usize);
        if err != 0 {
            return err;
        }
    }
    0
}

/// `wlc_bmac_wakeucode_dnlddone`: the core revision, slot time, fallback
/// limits and host flags, then dynamic clocks.
fn wowl_ucode_done(dev: &mut Dev, keyed: bool) {
    let core_rev = dev.core_rev as u16;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_WLCOREREV, core_rev);
    if dev.vif.use_short_slot || b43_current_band(dev) == NL80211_BAND_5GHZ {
        b43_short_slot_timing_enable(dev);
    } else {
        b43_short_slot_timing_disable(dev);
    }
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SFFBLIM, B43_SHORT_FALLBACK_LIMIT as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_LFFBLIM, B43_LONG_FALLBACK_LIMIT as u16);
    let mut hf = dev.mhfs;
    hf[1] &= !MHF2_CLEAR;
    if keyed {
        hf[0] |= MHF1_KEYS;
    }
    for (reg, v) in B43_HOSTF_REGS.iter().zip(hf) {
        b43_shm_write16(dev, B43_SHM_SHARED, *reg, v);
    }
    b43_macctl_maskset(dev, !0, B43_MACCTL_DISCPMQ);
    let core = dev.core;
    dev.bus.core_set_clockmode(core, ClkMode::Dynamic);
    b43_set_synth_pu_delay(dev, false);
}

/// A key in the wake microcode's table (`wlc_key_hw_wowl_init`). Its
/// receive counters are left at 0: any packet number is taken.
fn wowl_key_write(dev: &mut Dev, ktp: u16, slot: usize, k: &WowlKey) {
    let s = slot as u16;
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_KEY_CIPHER + 2 * s, s << 4 | CIPHER_AES);
    shm_write_bytes(dev, ktp + 16 * s, &k.key);
    for o in [0xa, 0xc] {
        b43_shm_write16(dev, B43_SHM_SHARED, SHM_TSC + 14 * s + o, 0);
    }
    for o in (0..24).step_by(2) {
        b43_shm_write16(dev, B43_SHM_SHARED, SHM_RX_PN + 24 * s + o, 0);
    }
    if slot >= SLOT_PAIRWISE {
        let index = s - SLOT_PAIRWISE as u16;
        let old = (b43_shm_read32(dev, B43_SHM_RCMTA, index * 2 + 1) >> 16) as u16;
        b43_amt_write(dev, index, &k.addr, old | B43_AMT_F_KEY as u16);
    }
}

/// The null-data template: a 12-byte PLCP area (the PLCP at 6 on 2.4 GHz,
/// at 3 on 5 GHz) and the frame; and its 42-byte transmit context, from
/// the frame's AC TX header.
fn null_template(txh: &TxhdrAc, band: Nl80211Band, frame: &[u8; 24]) -> ([u8; 36], [u8; 42]) {
    let r0 = txh.rate[0];
    let mut tpl = [0u8; 36];
    let at = if band == NL80211_BAND_2GHZ { 6 } else { 3 };
    tpl[at..at + 6].copy_from_slice(&r0.plcp.raw);
    tpl[12..].copy_from_slice(frame);

    let mut ctx = [0u8; 42];
    ctx[0..2].copy_from_slice(&txh.mac_ctl_lo.to_le_bytes());
    ctx[2..4].copy_from_slice(&txh.mac_ctl_hi.to_le_bytes());
    ctx[4..6].copy_from_slice(&r0.phy_ctl[0].to_le_bytes());
    ctx[6..8].copy_from_slice(&r0.phy_ctl[1].to_le_bytes());
    ctx[0xa..0x10].copy_from_slice(&r0.plcp.raw);
    // Flags: 8, without QoS (0x80).
    ctx[0x10] = 8;
    // (802.11 header + IV + the PLCP area) / 2
    ctx[0x14] = ((24 + 12) / 2) as u8;
    (tpl, ctx)
}

/// The null-data frame to the AP, at the lowest basic rate, and its
/// transmit context (`wlc_wowl_write_ucode_templates`,
/// `wlc_wowl_write_offload_ctxt`). It carries no data, so no key.
fn wowl_null_template(dev: &mut Dev, cfg: &WowlConfig) {
    let mut frame = [0u8; 24];
    // Data, null function, To DS.
    frame[0] = 0x48;
    frame[1] = 0x01;
    frame[4..10].copy_from_slice(&cfg.bssid);
    frame[10..16].copy_from_slice(&cfg.addr);
    frame[16..22].copy_from_slice(&cfg.bssid);
    let band = b43_current_band(dev);
    let rates = b43_band_rates(band);
    let basic = dev.vif.basic_rates;
    let rate = (0..rates.len()).find(|&i| basic & (1 << i) != 0).unwrap_or(0);
    let mut info = TxInfo {
        flags: IEEE80211_TX_CTL_FIRST_FRAGMENT,
        band,
        vif: true,
        fc: u16::from_le_bytes([frame[0], frame[1]]),
        addr1: cfg.bssid,
        ..Default::default()
    };
    info.rates[0] = Ieee80211TxRate { idx: rate as i8, count: 1, flags: 0 };
    for r in &mut info.rates[1..] {
        r.idx = -1;
    }
    let mut txh = TxhdrAc::default();
    if b43_generate_txhdr_ac(dev, &mut txh, &mut frame, &mut info, 0) != 0 {
        hw_warn!("WoWLAN: no null-data template\n");
        return;
    }
    let (tpl, ctx) = null_template(&txh, band, &frame);
    tpl_write_bytes(dev, TPL_NULL, &tpl);
    shm_write_bytes(dev, SHM_TX_CTX, &ctx);
}

/// Puts the station into wake on WLAN: the running microcode makes way for
/// the wake microcode, set up for the association in `cfg` and the keys
/// the hardware has, and the core signals PME on a wake. The device must be
/// started and associated; afterwards its status is
/// `B43_STAT_INITIALIZED`, the core still up, and `b43_wowl_disable()`
/// takes it down at resume. On an error before the device stops, it runs
/// on; after, its core is reset (`B43_STAT_UNINIT`), and `b43_op_stop()`
/// has nothing left to do.
pub fn b43_wowl_enable(dev: &mut Dev, cfg: &WowlConfig) -> i32 {
    if !dev.wowl_fw.ok() || dev.phy.r#type as u32 != B43_PHYTYPE_AC || b43_status(dev) < B43_STAT_STARTED {
        return -EOPNOTSUPP;
    }
    // From the running microcode.
    let chan = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN);
    let keys = wowl_keys_read(dev, &cfg.bssid);
    let keyed = keys.iter().any(|k| k.present);
    let ucode = if keys[SLOT_PAIRWISE].present { dev.wowl_fw.ucode_aes } else { dev.wowl_fw.ucode };

    // Stopped as by b43_op_stop(), the core, PHY and radio left running.
    b43_beacon_stop(dev);
    b43_wireless_core_stop(dev);
    b43_rx_amsdu_free(dev);
    b43_dma_free(dev);
    b43_beacon_release(dev);

    let err = wowl_ucode_load(dev, ucode);
    if err != 0 {
        dev.mac_unresponsive = true;
        b43_wireless_core_exit(dev);
        return err;
    }
    wowl_ucode_done(dev, keyed);

    // The BSS: woken for each DTIM beacon.
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BCN_LI, 0);
    b43_set_pretbtt(dev);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_DTIMPER, cfg.dtim_period as u16);
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_TIMING, 10);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN, chan);
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_EXTLNA, 0x480);
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_AID, cfg.aid & 0x3fff);

    let config = 2 * b43_shm_read16(dev, B43_SHM_SHARED, SHM_CONFIG);
    for o in CFG_CLEAR {
        b43_shm_write16(dev, B43_SHM_SHARED, config + o, 0);
    }
    if cfg.flags & WOWL_MAGIC != 0 {
        let a = cfg.addr;
        shm_write_bytes(dev, SHM_MAGIC, &a);
        shm_write_bytes(dev, SHM_MAGIC_SHIFTED, &[a[1], a[2], a[3], a[4], a[5], a[0]]);
    }
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_PATTERN_COUNT, 0);
    if cfg.flags & WOWL_BCN != 0 {
        b43_shm_write16(dev, B43_SHM_SHARED, SHM_BCN_LOSS, 8);
    }

    // The keys, at the wake microcode's key table pointer. The table is
    // not in its initial values: what the normal microcode left there is
    // cleared first.
    let ktp = 2 * (b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_KTP) & 0x7fff);
    let mut ciphers = 0u16;
    for (slot, k) in keys.iter().enumerate() {
        if k.present {
            wowl_key_write(dev, ktp, slot, k);
            ciphers |= CIPHER_AES << if slot >= SLOT_PAIRWISE { 8 } else { 0 };
        } else {
            b43_shm_write16(dev, B43_SHM_SHARED, SHM_KEY_CIPHER + 2 * slot as u16, 0);
        }
    }
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_CIPHERS, ciphers);

    wowl_null_template(dev, cfg);
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_TX_SEQ, 0);
    for (i, o) in [0u16, 2, 4].into_iter().enumerate() {
        b43_shm_write16(dev, B43_SHM_SHARED, SHM_TX_PN + o, (cfg.tx_pn >> (16 * i)) as u16);
    }

    // Armed, and awake (`wlc_set_ps_ctrl` without power save).
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_REASON, 0);
    b43_shm_write16(dev, B43_SHM_SHARED, SHM_FLAGS, cfg.flags);
    b43_macctl_maskset(dev, !B43_MACCTL_HWPS, B43_MACCTL_ENABLED | B43_MACCTL_AWAKE);
    b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_MAC_SUSPENDED);
    b43_read32(dev, B43_MMIO_MACCTL);
    let ioctl = aread32(dev, bcma::BCMN_IOCTL);
    awrite32(dev, bcma::BCMN_IOCTL, ioctl | bcma::BCMN_IOCTL_PME_EN);
    // The card keeps running through PERST#, which the host asserts in
    // suspend to RAM.
    let clkc = dev.bus.pcie2_survive_perst(true);
    hw_info!(
        "WoWLAN: wake microcode armed (flags 0x{:04x}, {} microcode, ciphers 0x{:04x})\n",
        cfg.flags,
        if keys[SLOT_PAIRWISE].present { "AES" } else { "plain" },
        ciphers
    );
    hw_dbg!("WoWLAN: PCIe clock control was 0x{:08x}\n", clkc);
    wowl_state_log(dev, "armed");
    0
}

/// A step of the resume, for the debug log; with it, time for the serial
/// console to print it before the next access to the chip.
fn wowl_step(dev: &mut Dev, what: &str) {
    if crate::platform::debug() {
        hw_dbg!("WoWLAN: resume: {}\n", what);
        msleep(dev, 20);
    }
}

/// After the wake microcode ran: what it left, then the chip reset.
///
/// The host's PERST# in suspend to RAM (in a VM, QEMU's reset of the link)
/// reset the PCIe core, which the chip survived: the PCIe core is set up
/// again first, and the 802.11 core's clock forced, as the wake microcode
/// left it dynamic (`wowl_ucode_done()`); without them its registers may
/// not answer. Then the wake reason is read, and the 802.11 core reset
/// without the PHY's shutdown: the wake microcode answers no suspend
/// request and may be in the middle of a radio access
/// (`dev.mac_unresponsive`). Last, the chip is reset by `chip_reset`
/// (true if done) with `SPERST | DISSPROMLD` cleared, as Broadcom's offload
/// path resets it after a wake: without it, a DMA engine later did not
/// stop in the tests. When the card lost its power, nothing is read or
/// reset. Either way the PHY is set up in full
/// at the next start. The interface is forgotten as if it were removed;
/// mac80211 adds it again after it starts the device, then its stations
/// (`ieee80211_reconfig()`), which keep their rows of `sta_info` as C's
/// keep their `drv_priv` (`b43_op_sta_state()`), with their block ack
/// sessions.
pub fn b43_wowl_disable(dev: &mut Dev, chip_reset: impl FnOnce(&mut Dev) -> bool) -> WowlResult {
    let mut r = WowlResult::default();
    let core = dev.core;
    wowl_step(dev, "PCIe core");
    dev.bus.pcie2_resume();
    wowl_step(dev, "802.11 core");
    if dev.bus.core_is_enabled(core) {
        r.alive = true;
        dev.bus.core_set_clockmode(core, ClkMode::Fast);
        wowl_step(dev, "clock forced");
        wowl_state_log(dev, "resumed");
        r.reason = b43_shm_read16(dev, B43_SHM_SHARED, SHM_REASON);
        for (i, o) in [0u16, 2, 4].into_iter().enumerate() {
            r.tx_pn |= (b43_shm_read16(dev, B43_SHM_SHARED, SHM_TX_PN + o) as u64) << (16 * i);
        }
        let ioctl = aread32(dev, bcma::BCMN_IOCTL);
        awrite32(dev, bcma::BCMN_IOCTL, ioctl & !bcma::BCMN_IOCTL_PME_EN);
        wowl_step(dev, "reason read");
        dev.mac_unresponsive = true;
        b43_wireless_core_exit(dev);
        wowl_step(dev, "802.11 core reset");
    }
    dev.bus.pcie2_survive_perst(false);
    if r.alive {
        r.chip_reset = chip_reset(dev);
        if !r.chip_reset {
            hw_warn!("WoWLAN: the chip was not reset, only its 802.11 core\n");
        }
    }
    if b43_status(dev) != B43_STAT_UNINIT {
        b43_phy_exit_untouched(dev);
        b43_set_status(dev, B43_STAT_UNINIT);
    }
    dev.radio_enabled = false;
    // A restart asked for before the suspend: the next start is anew.
    dev.restart_pending = false;
    b43_forget_interface(dev);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: u8, count: u32, data: &[u8]) -> Vec<u8> {
        let mut f = vec![kind, 1, 0, 0];
        f.extend_from_slice(&count.to_be_bytes());
        f.extend_from_slice(data);
        f
    }

    #[test]
    fn firmware_checked() {
        let ucode = file(b'u', 8, &[0; 8]);
        // A 16-bit write to 0x400, a 32-bit one to 0x160.
        let iv = file(b'i', 2, &[0x04, 0x00, 0x12, 0x34, 0x81, 0x60, 1, 2, 3, 4]);
        let leak = |v: Vec<u8>| -> &'static [u8] { Box::leak(v.into_boxed_slice()) };
        let good = WakeFirmware { ucode: leak(ucode.clone()), ucode_aes: leak(ucode.clone()), initvals: leak(iv.clone()), initvals_band: leak(iv.clone()) };
        assert!(good.ok());
        let bad = [
            // An entry short.
            WakeFirmware { initvals: leak(file(b'i', 3, &iv[8..])), ..good },
            // Bytes left over.
            WakeFirmware { initvals: leak(file(b'i', 1, &iv[8..])), ..good },
            // Outside the register space.
            WakeFirmware { initvals_band: leak(file(b'i', 1, &[0x10, 0x00, 0, 0])), ..good },
            // Its size is not the data's, or not whole words.
            WakeFirmware { ucode: leak(file(b'u', 4, &[0; 8])), ..good },
            WakeFirmware { ucode_aes: leak(file(b'u', 6, &[0; 6])), ..good },
            // Swapped, or missing.
            WakeFirmware { ucode: good.initvals, ..good },
            WakeFirmware { initvals_band: &[], ..good },
        ];
        for (i, f) in bad.iter().enumerate() {
            assert!(!f.ok(), "case {i}");
        }
    }

    #[test]
    fn reason_words() {
        let s = |r: u16| format!("{}", WowlReason(r));
        assert_eq!(s(WOWL_MAGIC), "a magic packet (reason 0x0001)");
        assert_eq!(s(WOWL_MAGIC | WOWL_BCAST), "a magic packet (broadcast) (reason 0x8001)");
        assert_eq!(s(WOWL_DIS | WOWL_BCN), "a deauthentication or disassociation, a beacon loss (reason 0x0014)");
        assert_eq!(s(1 << 12), "an unknown trigger (reason 0x1000)");
    }

    #[test]
    fn null_template_layout() {
        let mut txh = TxhdrAc::default();
        txh.mac_ctl_lo = 0x1234;
        txh.mac_ctl_hi = 0x5678;
        txh.rate[0].phy_ctl = [0x9abc, 0xdef0, 0x1111];
        txh.rate[0].plcp.raw = [1, 2, 3, 4, 5, 6];
        let frame = [0xaa; 24];
        let (tpl, ctx) = null_template(&txh, NL80211_BAND_2GHZ, &frame);
        assert_eq!(tpl[..12], [0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(tpl[12..], frame);
        let (tpl5, _) = null_template(&txh, NL80211_BAND_5GHZ, &frame);
        assert_eq!(tpl5[..12], [0, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0, 0]);
        let mut want = [0u8; 42];
        want[..8].copy_from_slice(&[0x34, 0x12, 0x78, 0x56, 0xbc, 0x9a, 0xf0, 0xde]);
        want[0xa..0x10].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        want[0x10] = 8;
        want[0x14] = 18;
        assert_eq!(ctx, want);
    }
}
