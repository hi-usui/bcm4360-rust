// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `fw_layout.c` for the D11 rev 42 microcode family.
//! Only microcode 784 (b43 firmware 784.2, `ucode42.fw`) is supported; its
//! header functions are the AC ones of xmit.c, called directly.

use super::*;

/// `struct b43_tpl_layout`
#[derive(Clone, Copy, Debug)]
pub struct TplLayout {
    pub bcn_base: [u16; 2],
    pub bcn_size: u16,
    pub hdr_len: u8,
    pub plcp_off: u8,
    pub plcp_off_cck: u8,
}

/// `struct b43_shm_layout`
#[derive(Clone, Copy, Debug)]
pub struct ShmLayout {
    pub mac_cfg: u16,
    pub mac_cfg_val: u16,
    pub mac_cfg_0020: bool,
    pub mac_cfg_16: bool,
    pub cts_duration: u16,
    pub cts_suspended: bool,
    pub txerr: u16,
}

/// The data part of `struct b43_fw_hdr` for `b43_ac_hdr_784`.
#[derive(Clone, Copy, Debug)]
pub struct FwHdr {
    pub txstatus_raw: bool,
    pub tx_epoch: bool,
    pub tx_len: u8,
    pub tx_rates_cut: bool,
    pub tx_ldpc: bool,
    pub rx_frame_offset: u8,
    pub rx_buffersize: u16,
    pub rx_amsdu: bool,
}

/// `struct b43_fw_layout`
#[derive(Clone, Copy, Debug)]
pub struct FwLayout {
    pub hdr: &'static FwHdr,
    pub tpl: Option<&'static TplLayout>,
    pub shm: Option<&'static ShmLayout>,
    pub keyidxblock: u16,
    pub new_kidx_api: bool,
    pub machw_bit31: bool,
    pub edcrs: bool,
    pub g_chanid_number: bool,
    pub kidx_empty_zero: bool,
    pub sec_algo_d11: bool,
    pub hw_tkip: bool,
    pub rcmta_count: bool,
    pub phytxctl_shm: bool,
    pub hf_usedefkeys: bool,
    pub dfq_valid: bool,
    pub ampdu: bool,
    pub txbf: bool,
    pub deprecated: bool,
    pub unknown: bool,
}

const B43_SHM_SH_KEYIDXBLOCK_AC: u16 = 0x05E0;
const B43_SHM_SH_BT_BASE0_AC784: u16 = 0x00D8;
const B43_SHM_SH_BT_BASE1_AC784: u16 = 0x02D8;
const B43_SHM_SH_TXERR_AC784: u16 = 0x16C8;
const B43_SHM_SH_MACCFG_AC784: u16 = 0x0894;

/// `sizeof(struct b43_txhdr_ac)`
pub const B43_TXHDR_AC_LEN: u8 = 128;

pub static B43_AC_HDR_784: FwHdr = FwHdr {
    txstatus_raw: true,
    tx_epoch: true,
    tx_len: B43_TXHDR_AC_LEN,
    tx_rates_cut: true,
    tx_ldpc: true,
    rx_frame_offset: B43_DMA0_RX_AC_FO as u8,
    rx_buffersize: B43_DMA0_RX_AC_BUFSIZE as u16,
    rx_amsdu: true,
};

static B43_TPL_LAYOUT_AC_784: TplLayout = TplLayout {
    bcn_base: [B43_SHM_SH_BT_BASE0_AC784, B43_SHM_SH_BT_BASE1_AC784],
    bcn_size: 0x0200,
    hdr_len: 12,
    plcp_off: 3,
    plcp_off_cck: 6,
};

static B43_SHM_LAYOUT_AC_784: ShmLayout = ShmLayout {
    mac_cfg: B43_SHM_SH_MACCFG_AC784,
    mac_cfg_val: 0x186a,
    mac_cfg_0020: false,
    mac_cfg_16: false,
    cts_duration: 4400,
    cts_suspended: true,
    txerr: B43_SHM_SH_TXERR_AC784,
};

pub static B43_FW_LAYOUT_AC_784: FwLayout = FwLayout {
    hdr: &B43_AC_HDR_784,
    tpl: Some(&B43_TPL_LAYOUT_AC_784),
    shm: Some(&B43_SHM_LAYOUT_AC_784),
    keyidxblock: B43_SHM_SH_KEYIDXBLOCK_AC,
    new_kidx_api: true,
    machw_bit31: false,
    edcrs: false,
    g_chanid_number: true,
    kidx_empty_zero: true,
    sec_algo_d11: true,
    hw_tkip: false,
    rcmta_count: false,
    phytxctl_shm: false,
    hf_usedefkeys: false,
    dfq_valid: true,
    ampdu: true,
    txbf: true,
    deprecated: false,
    unknown: false,
};

/// `b43_fw_layout_get(family, fw_rev)` for the rev 42 family: 784 only.
pub fn b43_fw_layout_get(fw_rev: u16) -> Option<&'static FwLayout> {
    if fw_rev == 784 {
        Some(&B43_FW_LAYOUT_AC_784)
    } else {
        None
    }
}

/// `b43_shm_mac_config_block`
pub fn b43_shm_mac_config_block(dev: &mut Dev, cores: u32, coremask: u64) {
    static WORDS_40: [u16; 16] = [
        0x3475, 0x3475, 0x3475, 0x217c, 0x237b, 0x217c, 0x217c, 0x217c, 0x3276, 0x3276, 0x3475, 0x187e,
        0x217c, 0x167e, 0x1d7d, 0x1f7c,
    ];
    static WORDS_16: [u16; 7] = [0x41c2, 0x0000, 0x0017, 0x024b, 0x0097, 0x0500, 0x0000];
    let shm = match dev.fw_layout.shm {
        Some(s) if s.mac_cfg != 0 => s,
        _ => return,
    };
    let base = shm.mac_cfg;
    if shm.mac_cfg_0020 {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MAXRXFRMLEN as u16, 0x0800);
    }
    b43_shm_write16(dev, B43_SHM_SHARED, base, shm.mac_cfg_val);
    if hweight8(coremask as u8 as u32) != cores {
        b43_shm_write16(dev, B43_SHM_SHARED, base + 0x24, 0x80c3);
        b43_shm_write16(dev, B43_SHM_SHARED, base + 0x08, 0x80c2);
    }
    b43_shm_write16(dev, B43_SHM_SHARED, base + 0x04, (hweight8(coremask as u8 as u32) as u16).wrapping_sub(1));
    let v = b43_shm_read16(dev, B43_SHM_SHARED, base + 0x600);
    b43_shm_write16(dev, B43_SHM_SHARED, base + 0x600, v);
    for (i, &w) in WORDS_40.iter().enumerate() {
        b43_shm_write16(dev, B43_SHM_SHARED, base + 0x40 + (i as u16) * 2, w);
    }
    if !shm.mac_cfg_16 {
        return;
    }
    for (i, &w) in WORDS_16.iter().enumerate() {
        b43_shm_write16(dev, B43_SHM_SHARED, base + 0x16 + (i as u16) * 2, w);
    }
}
