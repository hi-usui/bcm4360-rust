// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next's D11 core, AC-PHY and radio 2069 code for the BCM4360.
//!
//! `Dev` merges the C driver's `struct b43_wldev`, the hardware-facing part
//! of `struct b43_wl`, `struct b43_bus_dev` and `struct b43_phy`. Every C
//! function `b43_foo(struct b43_wldev *dev, ...)` is a free function
//! `foo(dev: &mut Dev, ...)` in the module named after its C file; all of
//! them are re-exported here, so `use super::*;` brings the whole driver into
//! scope.

pub mod regs;
pub mod types;

pub mod beacon;
pub mod calibrate;
pub mod dma;
pub mod fw;
pub mod fw_layout;
pub mod mac;
pub mod main;
pub mod phy_ac_1;
pub mod phy_ac_2;
pub mod phy_ac_3;
pub mod phy_ac_4;
pub mod phy_ac_5;
pub mod phy_ac_6;
pub mod phy_common;
pub mod ppr;
pub mod radio_2069;
pub mod tables_phy_ac;
pub mod ops;
pub mod wowl;
pub mod xmit;

pub use beacon::*;
pub use calibrate::*;
pub use dma::*;
pub use fw::*;
pub use fw_layout::*;
pub use mac::*;
pub use main::*;
pub use phy_ac_1::*;
pub use phy_ac_2::*;
pub use phy_ac_3::*;
pub use phy_ac_4::*;
pub use phy_ac_5::*;
pub use phy_ac_6::*;
pub use phy_common::*;
pub use ppr::*;
pub use radio_2069::*;
pub use regs::*;
pub use tables_phy_ac::*;
pub use types::*;
pub use ops::*;
pub use wowl::*;
pub use xmit::*;

pub use crate::hw::bcma::{self, Bus, ClkMode, Sprom, SpromRxgains};
pub use crate::hw::bcma::regs::*;
pub use crate::hw::util::*;

// ---------------------------------------------------------------------------
// mac80211 / cfg80211 mirrors. The Linux glue converts the kernel structures
// into these before calling into the hardware layer.
// ---------------------------------------------------------------------------

pub type Nl80211Band = u32;
pub const NL80211_BAND_2GHZ: Nl80211Band = 0;
pub const NL80211_BAND_5GHZ: Nl80211Band = 1;

pub type Nl80211ChanWidth = u32;
pub const NL80211_CHAN_WIDTH_20_NOHT: Nl80211ChanWidth = 0;
pub const NL80211_CHAN_WIDTH_20: Nl80211ChanWidth = 1;
pub const NL80211_CHAN_WIDTH_40: Nl80211ChanWidth = 2;
pub const NL80211_CHAN_WIDTH_80: Nl80211ChanWidth = 3;
pub const NL80211_CHAN_WIDTH_80P80: Nl80211ChanWidth = 4;
pub const NL80211_CHAN_WIDTH_160: Nl80211ChanWidth = 5;

pub type Nl80211Iftype = i32;
pub const NL80211_IFTYPE_UNSPECIFIED: Nl80211Iftype = 0;
pub const NL80211_IFTYPE_ADHOC: Nl80211Iftype = 1;
pub const NL80211_IFTYPE_STATION: Nl80211Iftype = 2;
pub const NL80211_IFTYPE_AP: Nl80211Iftype = 3;
pub const NL80211_IFTYPE_MONITOR: Nl80211Iftype = 6;
pub const NL80211_IFTYPE_MESH_POINT: Nl80211Iftype = 7;

/// `enum nl80211_dfs_state`
pub const NL80211_DFS_USABLE: u32 = 0;
pub const NL80211_DFS_UNAVAILABLE: u32 = 1;
pub const NL80211_DFS_AVAILABLE: u32 = 2;

/// `enum ieee80211_channel_flags` (the bits the driver tests)
pub const IEEE80211_CHAN_DISABLED: u32 = 1 << 0;
pub const IEEE80211_CHAN_NO_IR: u32 = 1 << 1;
pub const IEEE80211_CHAN_RADAR: u32 = 1 << 3;

/// `FIF_*` of `configure_filter`
pub const FIF_ALLMULTI: u32 = 1 << 1;
pub const FIF_FCSFAIL: u32 = 1 << 2;
pub const FIF_PLCPFAIL: u32 = 1 << 3;
pub const FIF_BCN_PRBRESP_PROMISC: u32 = 1 << 4;
pub const FIF_CONTROL: u32 = 1 << 5;
pub const FIF_OTHER_BSS: u32 = 1 << 6;
pub const FIF_PSPOLL: u32 = 1 << 7;
pub const FIF_PROBE_REQ: u32 = 1 << 8;
pub const FIF_MCAST_ACTION: u32 = 1 << 9;

/// `IEEE80211_CONF_*` and `IEEE80211_CONF_CHANGE_*`
pub const IEEE80211_CONF_MONITOR: u32 = 1 << 0;
pub const IEEE80211_CONF_PS: u32 = 1 << 1;
pub const IEEE80211_CONF_IDLE: u32 = 1 << 2;
pub const IEEE80211_CONF_OFFCHANNEL: u32 = 1 << 3;
pub const IEEE80211_CONF_CHANGE_SMPS: u32 = 1 << 1;
pub const IEEE80211_CONF_CHANGE_LISTEN_INTERVAL: u32 = 1 << 2;
pub const IEEE80211_CONF_CHANGE_MONITOR: u32 = 1 << 3;
pub const IEEE80211_CONF_CHANGE_PS: u32 = 1 << 4;
pub const IEEE80211_CONF_CHANGE_POWER: u32 = 1 << 5;
pub const IEEE80211_CONF_CHANGE_CHANNEL: u32 = 1 << 6;
pub const IEEE80211_CONF_CHANGE_RETRY_LIMITS: u32 = 1 << 7;
pub const IEEE80211_CONF_CHANGE_IDLE: u32 = 1 << 8;

/// `struct ieee80211_channel` (by value; compare channels by `center_freq`).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Channel {
    pub band: Nl80211Band,
    pub center_freq: u16,
    pub freq_offset: u16,
    pub hw_value: u16,
    pub flags: u32,
    pub max_antenna_gain: i32,
    pub max_power: i32,
    pub max_reg_power: i32,
    pub orig_flags: u32,
    pub dfs_state: u32,
    pub dfs_cac_ms: u32,
}

/// `struct cfg80211_chan_def`
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct ChanDef {
    pub chan: Channel,
    pub width: Nl80211ChanWidth,
    pub center_freq1: u32,
    pub center_freq2: u32,
}

/// The parts of `struct ieee80211_conf` (`hw->conf`) the driver reads.
#[derive(Clone, Copy, Default, Debug)]
pub struct Conf {
    pub chandef: ChanDef,
    pub flags: u32,
    pub power_level: i32,
    pub listen_interval: u16,
    pub long_frame_max_tx_count: u8,
    pub short_frame_max_tx_count: u8,
    pub radar_enabled: bool,
}

/// The parts of the interface (`struct ieee80211_vif` and its
/// `bss_conf`/`cfg`) the driver reads.
#[derive(Clone, Copy, Default, Debug)]
pub struct Vif {
    pub present: bool,
    pub r#type: Nl80211Iftype,
    pub addr: [u8; 6],
    pub assoc: bool,
    pub aid: u16,
    pub bssid: [u8; 6],
    pub beacon_int: u16,
    pub dtim_period: u8,
    pub enable_beacon: bool,
    pub use_short_slot: bool,
    pub use_short_preamble: bool,
    pub use_cts_prot: bool,
    pub basic_rates: u32,
    pub txpower: i32,
    pub sync_tsf: u64,
    pub sync_dtim_count: u8,
    pub ps: bool,
    /// `bss_conf.chanreq.oper` (`chan.center_freq == 0`: no channel).
    pub chanreq_oper: ChanDef,
}

/// `struct ieee80211_tx_queue_params` as `b43_qos_params` keeps it.
#[derive(Clone, Copy, Default, Debug)]
pub struct TxQueueParams {
    pub txop: u16,
    pub cw_min: u16,
    pub cw_max: u16,
    pub aifs: u8,
    pub acm: bool,
    pub uapsd: bool,
}

/// `struct b43_qos_params`
#[derive(Clone, Copy, Default, Debug)]
pub struct QosParams {
    pub p: TxQueueParams,
}

/// `struct b43_key` (`present`: `keyconf != NULL`)
#[derive(Clone, Copy, Default, Debug)]
pub struct Key {
    pub present: bool,
    pub algorithm: u8,
    pub addr: [u8; 6],
}

/// `struct b43_noise_calculation`
#[derive(Clone, Copy, Default, Debug)]
pub struct NoiseCalculation {
    pub channel_at_start: u8,
    pub calculation_running: bool,
    pub nr_samples: u8,
    pub samples: [[i8; 4]; 8],
}

/// `struct b43_stats`
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub link_noise: i32,
}

/// `struct ieee80211_low_level_stats` (`wl->ieee_stats`)
#[allow(non_snake_case)]
#[derive(Clone, Copy, Default, Debug)]
pub struct LowLevelStats {
    pub dot11ACKFailureCount: u32,
    pub dot11RTSFailureCount: u32,
    pub dot11FCSErrorCount: u32,
    pub dot11RTSSuccessCount: u32,
}

/// `struct ratelimit_state`, the part `__ratelimit()` uses: `burst` events
/// in each window of `interval_ms` from `begin` (jiffies).
#[derive(Clone, Copy, Default, Debug)]
pub struct RatelimitState {
    pub interval_ms: u32,
    pub burst: u32,
    pub begin: u64,
    pub printed: u32,
}

/// Bytes of `wl->current_beacon` kept: what a beacon template can hold.
pub const B43_BEACON_MAX: usize = 512;

/// `wl->current_beacon`, as `b43_beacon_update()` takes it from mac80211:
/// the frame's first `len` bytes (at most `B43_BEACON_MAX`) and the
/// `hw_value` of its TX rate.
#[derive(Clone, Copy)]
pub struct CurrentBeacon {
    pub present: bool,
    pub len: u16,
    pub rate: u8,
    pub data: [u8; B43_BEACON_MAX],
}

impl CurrentBeacon {
    pub const NONE: CurrentBeacon = CurrentBeacon { present: false, len: 0, rate: 0, data: [0; B43_BEACON_MAX] };
}

/// `struct b43_txbf_link`
#[derive(Clone, Copy, Default, Debug)]
pub struct TxbfLink {
    pub addr: [u8; 6],
    pub used: bool,
    pub slot: u8,
}

/// `struct b43_ppr`: per-rate TX power, the union's three views kept as one
/// byte array (`all`) with index helpers for the `cck`, `ofdm` and `mcs`
/// views.
#[derive(Clone, Copy)]
pub struct Ppr {
    pub all: [u8; B43_PPR_ENTRIES as usize],
    pub loaded: u32,
    pub mcs_num: u8,
}

impl Ppr {
    pub const fn zeroed() -> Self {
        Ppr { all: [0; B43_PPR_ENTRIES as usize], loaded: 0, mcs_num: 0 }
    }
    /// Index of `cck[rate]` in `all`.
    pub const fn cck_idx(rate: usize) -> usize {
        rate
    }
    /// Index of `ofdm[bw][mode][rate]` in `all`.
    pub const fn ofdm_idx(bw: usize, mode: usize, rate: usize) -> usize {
        B43_PPR_CCK_RATES as usize
            + (bw * B43_PPR_OFDM_MODES as usize + mode) * B43_PPR_OFDM_RATES as usize
            + rate
    }
    /// Index of `mcs[bw][mode][mcs]` in `all`.
    pub const fn mcs_idx(bw: usize, mode: usize, mcs: usize) -> usize {
        B43_PPR_CCK_RATES as usize
            + B43_PPR_BW_NUM as usize * B43_PPR_OFDM_MODES as usize * B43_PPR_OFDM_RATES as usize
            + (bw * B43_PPR_MODE_NUM as usize + mode) * B43_PPR_MCS_RATES as usize
            + mcs
    }
    pub fn cck(&self, rate: usize) -> u8 {
        self.all[Self::cck_idx(rate)]
    }
    pub fn cck_mut(&mut self, rate: usize) -> &mut u8 {
        &mut self.all[Self::cck_idx(rate)]
    }
    pub fn ofdm(&self, bw: usize, mode: usize, rate: usize) -> u8 {
        self.all[Self::ofdm_idx(bw, mode, rate)]
    }
    pub fn ofdm_mut(&mut self, bw: usize, mode: usize, rate: usize) -> &mut u8 {
        &mut self.all[Self::ofdm_idx(bw, mode, rate)]
    }
    pub fn mcs(&self, bw: usize, mode: usize, mcs: usize) -> u8 {
        self.all[Self::mcs_idx(bw, mode, mcs)]
    }
    pub fn mcs_mut(&mut self, bw: usize, mode: usize, mcs: usize) -> &mut u8 {
        &mut self.all[Self::mcs_idx(bw, mode, mcs)]
    }
}

impl Default for Ppr {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// `struct b43_phy_ac` (layout generated by tools/gen_structs.py).
#[derive(Clone, Copy)]
pub struct PhyAc {
    pub num_cores: u8,
    pub coremask: u64,
    pub chipctl_set: u32,
    pub lpf_cap0: u8,
    pub lpf_cap1: u8,
    pub dacbuf_cap: u8,
    pub status_mask: u16,
    pub probe_mode: u16,
    pub last_cal_channel: u16,
    pub cac_pending: bool,
    pub wd_turns: u16,
    pub wd_switch_turns: u16,
    pub crs_update_pending: bool,
    pub noise_pending: bool,
    pub radar_armed: bool,
    pub radar: Radar,
    pub peek_skip_one: bool,
    pub wd_entry_turn: bool,
    pub cal_cycles: u8,
    pub crs_low: u16,
    pub iq_acc: [PhyAcIqAcc; B43_PHY_AC_MAX_CORES as usize],
    pub tempsense_radio_saved: [[u16; 7]; B43_PHY_AC_MAX_CORES as usize],
    pub bbmult_cal: [u16; B43_PHY_AC_MAX_CORES as usize],
    pub gaincurve_coeff: [[u16; 3]; B43_PHY_AC_MAX_CORES as usize],
    pub bbmult_meas: u16,
    pub bbmult_saved: [u16; B43_PHY_AC_MAX_CORES as usize],
    pub rxgain_saved: [[u16; 14]; B43_PHY_AC_MAX_CORES as usize],
    pub lo_dac: [[u16; 4]; B43_PHY_AC_MAX_CORES as usize],
    pub txiqlo_coef: [[u16; 3]; B43_PHY_AC_MAX_CORES as usize],
    pub iqlo_saved: bool,
    pub rxgain_cfg_saved: [[u16; 26]; B43_PHY_AC_MAX_CORES as usize],
    pub rfseq_gain_saved: [[u16; 3]; B43_PHY_AC_MAX_CORES as usize],
    pub chain_range_saved: [[u16; 7]; B43_PHY_AC_MAX_CORES as usize],
    pub iqcal_radio_saved: [[u16; 6]; B43_PHY_AC_MAX_CORES as usize],
    pub cal_gate_saved: u16,
    pub cal_040f_saved: u16,
    pub rfctrl_saved: [[u16; 0x1f]; B43_PHY_AC_MAX_CORES as usize],
    pub rfseq_mode_saved: u16,
    pub gate_prep_saved: u16,
    pub txiqlo_res: [PhyAcTxiqloRes; 6],
    pub txiqlo_res_cal: [PhyAcTxiqloRes; 6],
    pub pa5g_grp: u8,
    pub cal_channel: u16,
    pub cal_freq: u16,
    pub crs_ring: [[u8; 4]; B43_PHY_AC_MAX_CORES as usize],
    pub crs_ring_head: u8,
    pub crs_ring_len: u8,
    pub crs_prog: [u8; B43_PHY_AC_MAX_CORES as usize],
    pub chanspec: u16,
    pub txcore: [u16; B43_PHY_AC_TXCORE_NUM as usize],
    pub rate_po_ofdm: [u16; 8],
    pub rate_po_cck: u16,
    pub r0678_txcal: [u16; 3],
    pub r0678_rxgain: [u16; 3],
    pub beacon_cck: bool,
    pub rate_po_vht: [[u16; B43_PPR_MCS_RATES as usize]; B43_PPR_BW_NUM as usize],
    pub crs_subband: u8,
    pub cal_width: Nl80211ChanWidth,
    pub txpwr_ppr: Ppr,
    pub txpwr_spacing: Ppr,
    pub txpwr_dist: Ppr,
    pub txpwr_spacing_dist: Ppr,
    pub txpwr_max: [u8; B43_PHY_AC_MAX_CORES as usize],
    pub txpwr_maxp: u8,
    pub txpwr_calc_chan: u16,
    pub txpwr_calc_width: Nl80211ChanWidth,
    pub txpwr_calc_ceiling: u16,
    pub txpwr_pass2: bool,
    pub txpwr_adjust_due: bool,
    pub tuned: bool,
    pub tempsense_samples: [[[u16; 8]; 4]; B43_PHY_AC_MAX_CORES as usize],
    pub thermal_throttled: bool,
    pub temp: i32,
    pub temp_cal: i32,
    pub temp_valid: bool,
    pub temp_cal_valid: bool,
    pub attach_preamble_done: bool,
}

impl PhyAc {
    pub const fn zeroed() -> Self {
        // SAFETY: every field is an integer, a bool or an array/struct of
        // them, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// `struct b43_phy`, the PHY-independent part.
#[derive(Clone, Copy)]
pub struct Phy {
    /// `phy->ops != NULL`: set by `b43_phy_allocate`, cleared by
    /// `b43_phy_free` (the ops table itself is always the AC one).
    pub ops: bool,
    pub bw_clkbits: u32,
    pub supports_2ghz: bool,
    pub supports_5ghz: bool,
    pub nphy_ht: bool,
    pub gmode: bool,
    pub do_full_init: bool,
    pub analog: u8,
    pub r#type: u8,
    pub rev: u8,
    pub writes_counter: u8,
    pub radio_manuf: u16,
    pub radio_ver: u16,
    pub radio_rev: u8,
    pub radio_on: bool,
    pub desired_txpower: i32,
    pub hardware_power_control: bool,
    pub next_txpwr_check_time: u64,
    /// `phy->chandef != NULL`: the C pointer always points at `hw->conf`'s
    /// chandef once set, so here it is `Dev::conf.chandef`.
    pub chandef_set: bool,
    pub channel: u32,
    pub txerr_cnt: i32,
    pub ac: PhyAc,
}

/// `struct b43_firmware`. The file contents are `'static`: the platform
/// keeps them for the device's lifetime. Each holds the whole file, header
/// included, as `fw->data->data` does in C.
#[derive(Clone, Copy, Default)]
pub struct Firmware {
    pub ucode: &'static [u8],
    pub initvals: &'static [u8],
    pub initvals_band: &'static [u8],
    pub rev: u16,
    pub patch: u16,
    pub opensource: bool,
    pub pcm_request_failed: bool,
}

pub const B43_QOS_QUEUE_NUM: usize = 4;

/// The device. See the module documentation.
pub struct Dev {
    pub bus: Bus,
    /// Index of the D11 core in `bus.cores`.
    pub core: usize,

    // struct b43_bus_dev
    pub chip_id: u16,
    pub chip_rev: u8,
    pub chip_pkg: u8,
    pub board_vendor: u16,
    pub board_type: u16,
    pub board_rev: u16,
    pub core_id: u16,
    pub core_rev: u8,
    pub flush_writes: bool,

    // struct b43_wldev
    pub init_status: u32,
    pub bad_frames_preempt: bool,
    pub dfq_valid: bool,
    pub txbf_base: u16,
    pub txbf: [TxbfLink; B43_TXBF_SLOTS as usize],
    pub radio_hw_enable: bool,
    pub qos_enabled: bool,
    pub hwcrypto_enabled: bool,
    pub use_pio: bool,
    pub txfifo_blocks: &'static [u8],
    pub txchain: u8,
    pub rxchain: u8,
    pub noise_channel: u32,
    pub rx_ht_valid: bool,
    pub macstat_txrts: u16,
    pub macstat_rxcts: u16,
    pub macstat_badfcs: u16,
    pub macstat_txstatus: u16,
    pub ps: bool,
    pub hwps: bool,
    pub ps_tbtt: bool,
    pub ps_poll: bool,
    pub phy: Phy,
    pub stats: Stats,
    pub irq_reason: u32,
    pub dma_reason: [u32; 6],
    pub irq_mask: u32,
    pub noisecalc: NoiseCalculation,
    pub mac_suspended: i32,
    /// Not in b43-next: the microcode did not answer the last suspend
    /// request (`b43_mac_request_suspend()`), or is the wake microcode,
    /// which answers none. `b43_wireless_core_exit()` then leaves the PHY
    /// alone: the microcode may be in the middle of a PHY or radio access,
    /// or have the PHY powered down, and an access the PHY never answers
    /// wedges the backplane and, with it, the host's PCIe link.
    pub mac_unresponsive: bool,
    pub periodic_state: u32,
    pub cac_pending: bool,
    pub tuned_chandef: ChanDef,
    pub scan_detuned: bool,
    pub radar_arm: bool,
    pub ktp: u16,
    pub key: [Key; (B43_NR_GROUP_KEYS * 2 + B43_NR_PAIRWISE_KEYS) as usize],
    pub fw: Firmware,
    /// The wake microcode (`wowl.rs`; not in b43-next).
    pub wowl_fw: WakeFirmware,
    /// `dev->fw.layout`
    pub fw_layout: &'static FwLayout,
    pub mhfs: [u16; 5],
    pub mhf_hold: bool,
    pub dirmap_ofdm: [u16; 16],
    pub dirmap_cck: [u16; 16],
    pub dirmap_read: bool,

    // struct b43_wl (hardware-facing part)
    pub conf: Conf,
    pub vif: Vif,
    pub mac_addr: [u8; 6],
    pub bssid: [u8; 6],
    pub if_type: Nl80211Iftype,
    pub operating: bool,
    pub filter_flags: u32,
    pub radiotap_enabled: bool,
    pub cck_scanning: bool,
    pub radio_enabled: bool,
    pub ps_enabled: bool,
    pub ps_scanning: bool,
    pub qos_params: [QosParams; B43_QOS_QUEUE_NUM],
    pub radar_region: u8,
    pub beacon0_uploaded: bool,
    pub beacon1_uploaded: bool,
    pub beacon_templates_virgin: bool,
    pub tx_queue_stopped: [bool; B43_QOS_QUEUE_NUM],
    /// `txpower_adjust_work` asked for (the Linux glue queues the work).
    pub txpower_adjust_pending: bool,
    /// `dev->phy.work` (the radar poll) asked for.
    pub phy_work_pending: bool,
    /// `ieee80211_radar_detected()` asked for (the Linux glue reports it).
    pub radar_detected_pending: bool,
    /// `b43_controller_restart()` asked for.
    pub restart_pending: bool,
    /// The channels of `hw->wiphy->bands[]`, 2.4 GHz then 5 GHz, as
    /// cfg80211's regulatory code leaves them (`max_power` included), for
    /// `ieee80211_get_channel()`. The Linux glue keeps it current; an unused
    /// slot has `center_freq == 0`.
    pub wiphy_channels: [Channel; B43_WIPHY_CHANNELS_MAX],
    /// `dev->dma`
    pub dma: Dma,
    /// `b43_leds_gpio_mask(wl)`: the GPIO pins of the registered LEDs. The
    /// Linux glue sets it when it registers them; 0 without LEDs.
    pub leds_gpio_mask: u32,
    /// `b43_leds_gpio_activelow(wl)`: of those, the pins that are high with
    /// their LED off.
    pub leds_gpio_activelow: u32,
    /// `dev->dev->bdev->bus->host_pci->device`: the host PCI device ID, set
    /// by the Linux glue (0 if unknown).
    pub host_pci_device: u16,
    /// `wl->mbss_vif[]`, the further AP interfaces (`present`: non-NULL).
    pub mbss_vif: [Vif; (B43_MBSS_MAX - 1) as usize],
    /// `wl->ieee_stats`
    pub ieee_stats: LowLevelStats,
    /// `wl->hw->queues`, as `b43_request_firmware()` sets it.
    pub queues: u16,
    /// `dev->txerr_dump_rs`
    pub txerr_dump_rs: RatelimitState,
    /// `wl->current_beacon`
    pub current_beacon: CurrentBeacon,
    /// `wl->beacon_update_trigger` asked for (the Linux glue queues the work,
    /// which runs `b43_do_beacon_update_trigger_work()`).
    pub beacon_update_pending: bool,
    /// `hw->wiphy->bands[]`'s capabilities, by `Nl80211Band`.
    pub band_cap: [BandCap; 2],
    /// The stations' `struct b43_sta`.
    pub sta_info: [StaInfo; B43_STA_INFO_MAX],
    pub rx_amsdu: RxAmsdu,
}

/// Room for the wiphy's channels: `b43_2ghz_chantable` (14) plus
/// `b43_5ghz_acphy_chantable` (25).
pub const B43_WIPHY_CHANNELS_MAX: usize = 14 + 25;

/// `B43_STAT_*`
pub const B43_STAT_UNINIT: u32 = 0;
pub const B43_STAT_INITIALIZED: u32 = 1;
pub const B43_STAT_STARTED: u32 = 2;

impl Dev {
    /// A device on a probed bus; `core` is the D11 core's index. Built
    /// through `init_zeroed()`: in the kernel the device lives in a heap
    /// allocation and is far too large for the stack.
    pub fn new(bus: Bus, core: usize) -> Self {
        let mut d = core::mem::MaybeUninit::<Dev>::uninit();
        // SAFETY: d is writable memory for a Dev; init_zeroed() leaves every
        // field valid.
        let mut d = unsafe {
            Self::init_zeroed(d.as_mut_ptr(), bus);
            d.assume_init()
        };
        d.set_core(core);
        d
    }

    /// Initialises the device at `p` (`b43_one_core_attach()`'s kzalloc and
    /// defaults) around `bus`; `set_core()` names the D11 core once the bus
    /// is probed.
    ///
    /// # Safety
    /// `p` must be valid for writes of a `Dev`. Every field of `Dev` is valid
    /// as all-zero bytes but the references written here.
    pub unsafe fn init_zeroed(p: *mut Dev, bus: Bus) {
        use core::ptr::addr_of_mut;
        // SAFETY: by the caller.
        unsafe {
            core::ptr::write_bytes(p, 0, 1);
            addr_of_mut!((*p).bus).write(bus);
            addr_of_mut!((*p).txfifo_blocks).write(&[]);
            addr_of_mut!((*p).fw).write(Firmware::default());
            addr_of_mut!((*p).wowl_fw).write(WakeFirmware::default());
            addr_of_mut!((*p).fw_layout).write(&B43_FW_LAYOUT_AC_784);
        }
        // SAFETY: every field is now valid.
        let d = unsafe { &mut *p };
        d.init_status = B43_STAT_UNINIT;
        d.if_type = NL80211_IFTYPE_UNSPECIFIED;
        d.radio_enabled = true;
        d.beacon_templates_virgin = true;
        d.queues = B43_QOS_QUEUE_NUM as u16;
        // b43_one_core_attach(): B43_AC_TXERR_DUMP_INTERVAL (60 s), burst 1
        d.txerr_dump_rs = RatelimitState { interval_ms: 60_000, burst: 1, begin: 0, printed: 0 };
    }

    /// The bus's D11 core (`b43_bus_dev_bcma_init()`).
    pub fn set_core(&mut self, core: usize) {
        let c = self.bus.cores[core];
        self.core = core;
        self.chip_id = self.bus.chipinfo.id;
        self.chip_rev = self.bus.chipinfo.rev;
        self.chip_pkg = self.bus.chipinfo.pkg;
        self.board_vendor = self.bus.boardinfo.vendor;
        self.board_type = self.bus.boardinfo.r#type;
        self.board_rev = self.bus.sprom.board_rev;
        self.core_id = c.id.id;
        self.core_rev = c.id.rev;
    }

    /// `dev->dev->bus_sprom`
    pub fn sprom(&self) -> &Sprom {
        &self.bus.sprom
    }
}

// ---------------------------------------------------------------------------
// Register access: b43.h inlines, b43_bus_bcma_*, the PHY/radio accessors.
// ---------------------------------------------------------------------------

/// `b43_status(dev)`
pub fn b43_status(dev: &Dev) -> u32 {
    dev.init_status
}

/// `b43_set_status(dev, stat)`
pub fn b43_set_status(dev: &mut Dev, stat: u32) {
    dev.init_status = stat;
}

pub fn b43_read16(dev: &mut Dev, offset: u16) -> u16 {
    dev.bus.read16(dev.core, offset)
}
pub fn b43_write16(dev: &mut Dev, offset: u16, value: u16) {
    dev.bus.write16(dev.core, offset, value)
}
/// `b43_write16f`
pub fn b43_write16f(dev: &mut Dev, offset: u16, value: u16) {
    b43_write16(dev, offset, value);
    if dev.flush_writes {
        b43_read16(dev, offset);
    }
}
pub fn b43_maskset16(dev: &mut Dev, offset: u16, mask: u16, set: u16) {
    let v = (b43_read16(dev, offset) & mask) | set;
    b43_write16(dev, offset, v)
}
pub fn b43_read32(dev: &mut Dev, offset: u16) -> u32 {
    dev.bus.read32(dev.core, offset)
}
pub fn b43_write32(dev: &mut Dev, offset: u16, value: u32) {
    dev.bus.write32(dev.core, offset, value)
}
pub fn b43_maskset32(dev: &mut Dev, offset: u16, mask: u32, set: u32) {
    let v = (b43_read32(dev, offset) & mask) | set;
    b43_write32(dev, offset, v)
}
/// `bcmn_aread32(dev->dev->bdev, offset)`
pub fn aread32(dev: &mut Dev, offset: u32) -> u32 {
    dev.bus.aread32(dev.core, offset)
}
/// `bcmn_awrite32(dev->dev->bdev, offset, value)`
pub fn awrite32(dev: &mut Dev, offset: u32, value: u32) {
    dev.bus.awrite32(dev.core, offset, value)
}

pub fn udelay(dev: &mut Dev, us: u32) {
    dev.bus.io.udelay(us)
}
pub fn mdelay(dev: &mut Dev, ms: u32) {
    dev.bus.io.udelay(ms * 1000)
}
pub fn msleep(dev: &mut Dev, ms: u32) {
    dev.bus.io.msleep(ms)
}
pub fn usleep_range(dev: &mut Dev, min: u32, max: u32) {
    dev.bus.io.usleep_range(min, max)
}
pub fn fsleep(dev: &mut Dev, us: u32) {
    dev.bus.io.fsleep(us)
}
pub fn jiffies(dev: &mut Dev) -> u64 {
    dev.bus.io.jiffies()
}
pub fn msecs_to_jiffies(dev: &Dev, ms: u32) -> u64 {
    dev.bus.io.msecs_to_jiffies(ms)
}
pub fn ktime_us(dev: &mut Dev) -> u64 {
    dev.bus.io.ktime_us()
}

/// `poll_timeout_us_atomic()` (`read_poll_timeout_atomic()`): runs `op`
/// until `cond` holds of what it returns. The timeout is a budget the
/// delays use up, one nanosecond more each turn, not the time the reads
/// take. Returns whether `cond` held, and the last value.
pub fn poll_atomic<T: Copy>(
    dev: &mut Dev,
    delay_us: u32,
    timeout_us: u64,
    delay_before: bool,
    mut op: impl FnMut(&mut Dev) -> T,
    cond: impl Fn(T) -> bool,
) -> (bool, T) {
    let mut left_ns: i64 = (timeout_us * 1000) as i64;
    let delay_ns = delay_us as i64 * 1000;
    if delay_before && delay_us != 0 {
        udelay(dev, delay_us);
        if timeout_us != 0 {
            left_ns -= delay_ns;
        }
    }
    loop {
        let expired = timeout_us != 0 && left_ns < 0;
        let v = op(dev);
        if cond(v) {
            return (true, v);
        }
        if expired {
            return (false, v);
        }
        if delay_us != 0 {
            udelay(dev, delay_us);
            if timeout_us != 0 {
                left_ns -= delay_ns;
            }
        }
        if timeout_us != 0 {
            left_ns -= 1;
        }
    }
}

/// `read_poll_timeout_atomic(b43_read32, v, (v & mask) == value, delay_us,
/// timeout_us, false, dev, reg)`; true when the condition held.
pub fn poll32(dev: &mut Dev, reg: u16, mask: u32, value: u32, delay_us: u32, timeout_us: u64) -> bool {
    poll_atomic(dev, delay_us, timeout_us, false, |d| b43_read32(d, reg), |v| v & mask == value).0
}

/// `b43_phy_read`
pub fn b43_phy_read(dev: &mut Dev, reg: u16) -> u16 {
    dev.phy.writes_counter = 1;
    b43_phy_ac_op_read(dev, reg)
}
/// `b43_phy_read_log`: a read the stock driver makes and discards.
pub fn b43_phy_read_log(dev: &mut Dev, reg: u16) -> u16 {
    b43_phy_read(dev, reg)
}
/// `b43_radio_read_log`
pub fn b43_radio_read_log(dev: &mut Dev, reg: u16) -> u16 {
    b43_radio_read(dev, reg)
}
/// `b43_shm_read16_log`
pub fn b43_shm_read16_log(dev: &mut Dev, routing: u16, offset: u16) -> u16 {
    b43_shm_read16(dev, routing, offset)
}
/// `b43_phy_write`: on a PCI host every `B43_MAX_WRITES_IN_ROW`th write in a
/// row is preceded by a read of the PHY version, as in b43.
pub fn b43_phy_write(dev: &mut Dev, reg: u16, value: u16) {
    if !dev.flush_writes {
        dev.phy.writes_counter = dev.phy.writes_counter.wrapping_add(1);
        if dev.phy.writes_counter > B43_MAX_WRITES_IN_ROW as u8 {
            b43_read16(dev, B43_MMIO_PHY_VER);
            dev.phy.writes_counter = 1;
        }
    }
    b43_phy_ac_op_write(dev, reg, value)
}
/// `b43_phy_maskset`
pub fn b43_phy_maskset(dev: &mut Dev, reg: u16, mask: u16, set: u16) {
    b43_phy_ac_op_maskset(dev, reg, mask, set);
    dev.phy.writes_counter = 1;
}
/// `b43_phy_set`
pub fn b43_phy_set(dev: &mut Dev, reg: u16, set: u16) {
    b43_phy_maskset(dev, reg, 0xFFFF, set)
}
/// `b43_phy_mask`
pub fn b43_phy_mask(dev: &mut Dev, reg: u16, mask: u16) {
    b43_phy_maskset(dev, reg, mask, 0)
}
/// `b43_radio_read`
pub fn b43_radio_read(dev: &mut Dev, reg: u16) -> u16 {
    dev.phy.writes_counter = 1;
    b43_phy_ac_op_radio_read(dev, reg)
}
/// `b43_radio_write`: as `phy_write`, with a MACCTL read.
pub fn b43_radio_write(dev: &mut Dev, reg: u16, value: u16) {
    if !dev.flush_writes {
        dev.phy.writes_counter = dev.phy.writes_counter.wrapping_add(1);
        if dev.phy.writes_counter > B43_MAX_WRITES_IN_ROW as u8 {
            b43_read32(dev, B43_MMIO_MACCTL);
            dev.phy.writes_counter = 1;
        }
    }
    b43_phy_ac_op_radio_write(dev, reg, value)
}
/// `b43_radio_maskset`
pub fn b43_radio_maskset(dev: &mut Dev, reg: u16, mask: u16, set: u16) {
    let v = (b43_radio_read(dev, reg) & mask) | set;
    b43_radio_write(dev, reg, v)
}
/// `b43_radio_set`
pub fn b43_radio_set(dev: &mut Dev, reg: u16, set: u16) {
    let v = b43_radio_read(dev, reg) | set;
    b43_radio_write(dev, reg, v)
}
/// `b43_radio_mask`
pub fn b43_radio_mask(dev: &mut Dev, reg: u16, mask: u16) {
    let v = b43_radio_read(dev, reg) & mask;
    b43_radio_write(dev, reg, v)
}

/// `b43_phy_ac_op_read`
pub fn b43_phy_ac_op_read(dev: &mut Dev, reg: u16) -> u16 {
    if warn_on(reg == 0xFFFF) {
        return 0;
    }
    b43_write16f(dev, B43_MMIO_PHY_CONTROL, reg);
    b43_read16(dev, B43_MMIO_PHY_DATA)
}
/// `b43_phy_ac_op_write`
pub fn b43_phy_ac_op_write(dev: &mut Dev, reg: u16, value: u16) {
    if warn_on(reg == 0xFFFF) {
        return;
    }
    b43_write16f(dev, B43_MMIO_PHY_CONTROL, reg);
    b43_write16(dev, B43_MMIO_PHY_DATA, value);
}
/// `b43_phy_ac_op_maskset`
pub fn b43_phy_ac_op_maskset(dev: &mut Dev, reg: u16, mask: u16, set: u16) {
    b43_write16f(dev, B43_MMIO_PHY_CONTROL, reg);
    let v = (b43_read16(dev, B43_MMIO_PHY_DATA) & mask) | set;
    b43_write16(dev, B43_MMIO_PHY_DATA, v);
}
/// `b43_phy_ac_op_radio_read`
pub fn b43_phy_ac_op_radio_read(dev: &mut Dev, reg: u16) -> u16 {
    b43_write16f(dev, B43_MMIO_RADIO24_CONTROL, reg);
    b43_read16(dev, B43_MMIO_RADIO24_DATA)
}
/// `b43_phy_ac_op_radio_write`
pub fn b43_phy_ac_op_radio_write(dev: &mut Dev, reg: u16, value: u16) {
    b43_write16f(dev, B43_MMIO_RADIO24_CONTROL, reg);
    b43_write16(dev, B43_MMIO_RADIO24_DATA, value);
}

/// `b43_is_mode(wl, type)`
pub fn b43_is_mode(dev: &Dev, ty: Nl80211Iftype) -> bool {
    dev.operating && dev.if_type == ty
}

/// `b43_current_band(wl)`
pub fn b43_current_band(dev: &Dev) -> Nl80211Band {
    dev.conf.chandef.chan.band
}

/// `b43_debug(dev, feature)`: no debug features in this port.
pub fn b43_debug(_dev: &Dev, _feature: u32) -> bool {
    false
}

/// `b43_using_pio_transfers`
pub fn b43_using_pio_transfers(_dev: &Dev) -> bool {
    false
}

// ---------------------------------------------------------------------------
// b43.h / main.h / bus.c inlines
// ---------------------------------------------------------------------------

/// `b43_bus_may_powerdown`: the BCMA bus never powers down here.
pub fn b43_bus_may_powerdown(_dev: &mut Dev) -> i32 {
    0
}
/// `b43_bus_powerup`
pub fn b43_bus_powerup(_dev: &mut Dev, _dynamic_pctl: bool) -> i32 {
    0
}
/// `b43_device_is_enabled` (`bcmn_core_is_enabled`)
pub fn b43_device_is_enabled(dev: &mut Dev) -> bool {
    dev.bus.core_is_enabled(dev.core)
}
/// `b43_device_enable` (`bcmn_core_enable`)
pub fn b43_device_enable(dev: &mut Dev, core_specific_flags: u32) {
    dev.bus.core_enable(dev.core, core_specific_flags)
}
/// `b43_device_disable` (`bcmn_core_disable`)
pub fn b43_device_disable(dev: &mut Dev, core_specific_flags: u32) {
    dev.bus.core_disable(dev.core, core_specific_flags)
}
/// `b43_ht_core`: false on the AC-PHY.
pub fn b43_ht_core(dev: &Dev) -> bool {
    dev.phy.nphy_ht
        || dev.phy.r#type as u32 == B43_PHYTYPE_HT
        || dev.phy.r#type as u32 == B43_PHYTYPE_LCN
        || dev.phy.r#type as u32 == B43_PHYTYPE_LCN40
}
/// `b43_ht_enabled`
pub fn b43_ht_enabled(dev: &Dev) -> bool {
    b43_ht_core(dev)
}
/// `b43_nphy_ht_enabled`
pub fn b43_nphy_ht_enabled(dev: &Dev) -> bool {
    dev.phy.nphy_ht && b43_ht_enabled(dev)
}
/// `b43_is_ac_core`
pub fn b43_is_ac_core(dev: &Dev) -> bool {
    dev.core_rev == 40 || dev.core_rev == 42
}
/// `b43_phyctl_coremask`
pub fn b43_phyctl_coremask(dev: &Dev) -> bool {
    b43_ht_core(dev) && dev.phy.r#type as u32 != B43_PHYTYPE_LCN
}
/// `b43_ps_core`
pub fn b43_ps_core(dev: &Dev) -> bool {
    dev.phy.nphy_ht || dev.phy.r#type as u32 == B43_PHYTYPE_HT
}
/// `b43_macctl_write`
pub fn b43_macctl_write(dev: &mut Dev, value: u32) {
    let mut value = value;
    if dev.phy.r#type as u32 == B43_PHYTYPE_HT {
        value &= !B43_MACCTL_GMODE;
    }
    b43_write32(dev, B43_MMIO_MACCTL, value);
}
/// `b43_macctl_maskset`
pub fn b43_macctl_maskset(dev: &mut Dev, mask: u32, set: u32) {
    let v = (b43_read32(dev, B43_MMIO_MACCTL) & mask) | set;
    b43_macctl_write(dev, v);
}
/// `b43_is_cck_rate`
pub fn b43_is_cck_rate(rate: i32) -> bool {
    rate == B43_CCK_RATE_1MB as i32
        || rate == B43_CCK_RATE_2MB as i32
        || rate == B43_CCK_RATE_5MB as i32
        || rate == B43_CCK_RATE_11MB as i32
}
/// `b43_is_ofdm_rate`
pub fn b43_is_ofdm_rate(rate: i32) -> bool {
    !b43_is_cck_rate(rate)
}
/// `b43_shm_control_word`
pub fn b43_shm_control_word(dev: &mut Dev, routing: u16, offset: u16) {
    let control = ((routing as u32) << 16) | offset as u32;
    b43_write32(dev, B43_MMIO_SHM_CONTROL, control);
    b43_read32(dev, B43_MMIO_SHM_CONTROL);
}
/// `b43_phy_ac_chanspec_sb`
pub fn b43_phy_ac_chanspec_sb(chanspec: u16) -> u16 {
    field_get16(B43_PHY_AC_CHANSPEC_SB_MASK, chanspec)
}
/// `b43_cal_on`: calibration statistics are not built in.
pub fn b43_cal_on(_dev: &Dev) -> bool {
    false
}

// ---------------------------------------------------------------------------
// Shared types the C code defines with macros, unions or pointers.
// ---------------------------------------------------------------------------

/// `B43_PPR_OFDM_MODES` (`B43_PPR_CDD + 1`)
pub const B43_PPR_OFDM_MODES: u32 = B43_PPR_CDD + 1;
/// `B43_PPR_ENTRIES`
pub const B43_PPR_ENTRIES: u32 = B43_PPR_CCK_RATES
    + B43_PPR_BW_NUM * B43_PPR_OFDM_MODES * B43_PPR_OFDM_RATES
    + B43_PPR_BW_NUM * B43_PPR_MODE_NUM * B43_PPR_MCS_RATES;
/// `B43_PHY_AC_TXCORE_NUM`
pub const B43_PHY_AC_TXCORE_NUM: u32 = B43_PHY_AC_TXCORE_NSTS1 + B43_PHY_AC_MAX_CORES as u32;

/// `struct b43_phy_ac_fem` (phy_ac.c): the FEM control tables of one
/// femctrl/sub pair and its hooks.
#[derive(Clone, Copy)]
pub struct PhyAcFem {
    pub femctrl: u8,
    pub sub: u8,
    pub tbl: [Option<&'static [u8; 32]>; 3],
    pub pre: Option<fn(&mut Dev)>,
    pub setup: Option<fn(&mut Dev)>,
}

/// `struct b43_phy_ac_agc_band` (phy_ac.c)
#[derive(Clone, Copy)]
pub struct PhyAcAgcBand {
    pub lna1: &'static [i8],
    pub lna2: &'static [i8],
    pub lna2_min: u8,
    pub cap: [i8; 2],
    pub total: [i8; 2],
    pub md: i8,
    pub lo: i8,
    pub r#move: bool,
}

/// `struct b43_phy_ac_gain` (phy_ac.c)
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PhyAcGain {
    pub lna1: u8,
    pub lna2: u8,
    pub biq0: u8,
    pub biq1: u8,
}

/// `struct b43_phy_ac_locales` (phy_ac.c); `n` is `rows.len()`.
#[derive(Clone, Copy)]
pub struct PhyAcLocales {
    pub rows: &'static [PprLocale],
}

/// `struct b43_phy_ac_meas_ctl` (phy_ac.c)
#[derive(Clone, Copy, Default, Debug)]
pub struct PhyAcMeasCtl {
    pub r040f: u16,
    pub r0394: u16,
    pub r0393: u16,
}

/// `struct b43_phy_ac_rxgain_bw` (phy_ac.c)
#[derive(Clone, Copy, Default, Debug)]
pub struct PhyAcRxgainBw {
    pub f73a_07: u16,
    pub f739_7e: u16,
    pub f73a_08: u16,
    pub f73a_60: u16,
}

/// `struct b43_phy_ac_gaincurve` (phy_ac.c)
#[derive(Clone, Copy, Default, Debug)]
pub struct PhyAcGaincurve {
    pub bbmult: u8,
    pub coeff: [u16; 3],
}

/// `struct b43_rxcal_gain` (calibrate.h)
#[derive(Clone, Copy, Default, Debug)]
pub struct RxcalGain {
    pub idx: i32,
    pub prev: i32,
    pub optim: i32,
    pub max: i32,
    pub dirn: i32,
    pub prev_pwr: u32,
    pub optim_pwr: u32,
}

/// `enum b43_rx_iq_comp` (calibrate.h)
pub type RxIqComp = u32;

/// `struct b43_ram_seq` (main.h)
#[derive(Clone, Copy, Default, Debug)]
pub struct RamSeq {
    pub next: u16,
    pub swap: bool,
}

/// `struct b43_plcp_hdr4` / `b43_plcp_hdr6` (xmit.h): the PLCP header bytes.
#[derive(Clone, Copy, Default, Debug)]
pub struct PlcpHdr4 {
    pub raw: [u8; 4],
}
#[derive(Clone, Copy, Default, Debug)]
pub struct PlcpHdr6 {
    pub raw: [u8; 6],
}

/// `struct b43_txhdr_ac_rate` (xmit.h), fields in CPU order.
#[derive(Clone, Copy, Default, Debug)]
pub struct TxhdrAcRate {
    pub phy_ctl: [u16; 3],
    pub plcp: PlcpHdr6,
    pub fbw_info: u16,
    pub tx_rate: u16,
    pub rts_cts_ctl: u16,
    pub bfm0: u16,
}

/// `struct b43_txstatus` (xmit.h)
#[derive(Clone, Copy, Default, Debug)]
pub struct Txstatus {
    pub cookie: u16,
    pub seq: u16,
    pub phy_stat: u16,
    pub frame_count: u8,
    pub rts_count: u8,
    pub supp_reason: u8,
    pub pm_indicated: u8,
    pub intermediate: u8,
    pub for_ampdu: u8,
    pub acked: u8,
    pub rate_tries: [u8; B43_TXH_AC_RATES as usize],
    pub mpdus: u8,
    pub mpdu_index: u8,
    pub mpdus_lost: u8,
    pub ba_ssn: u16,
    pub ba_bitmap: u64,
    pub raw: [u32; 8],
}

/// `struct b43_ofdm_rate` (xmit.c)
#[derive(Clone, Copy, Default, Debug)]
pub struct OfdmRate {
    pub bpscs: u8,
    pub num: u8,
    pub den: u8,
    pub legacy: u8,
    pub phy_ctl1: u16,
}

/// `enum b43_tx_enc` (xmit.h)
pub type TxEnc = u32;

/// `struct b43_tx_rate` (xmit.c)
#[derive(Clone, Copy, Default, Debug)]
pub struct TxRate {
    pub enc: TxEnc,
    pub rate: u8,
    pub nss: u8,
    pub bw: u8,
    pub sgi: bool,
    pub stbc: bool,
    pub ldpc: bool,
    pub short_preamble: bool,
    pub ofdm: Option<&'static OfdmRate>,
}

/// `enum b43_dmatype` (dma.h)
pub type Dmatype = u32;
pub const B43_DMA_30BIT: Dmatype = 30;
pub const B43_DMA_32BIT: Dmatype = 32;
pub const B43_DMA_64BIT: Dmatype = 64;

/// The parts of `struct ieee80211_sta` the driver reads.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sta {
    pub addr: [u8; 6],
    pub supp_rates: [u32; 2],
}

/// `struct ieee80211_rate`
#[derive(Clone, Copy, Default, Debug)]
pub struct Rate {
    pub bitrate: u16,
    pub hw_value: u16,
    pub flags: u32,
}

/// The parts of `struct ieee80211_supported_band` the driver reads.
#[derive(Clone, Copy, Debug)]
pub struct SupportedBand {
    pub band: Nl80211Band,
    pub bitrates: &'static [Rate],
}

/// `struct ieee80211_tx_rate`
#[derive(Clone, Copy, Default, Debug)]
pub struct Ieee80211TxRate {
    pub idx: i8,
    pub count: u8,
    pub flags: u16,
}

/// SHM routing (anonymous enum in b43.h)
pub const B43_SHM_UCODE: u16 = 0;
pub const B43_SHM_SHARED: u16 = 1;
pub const B43_SHM_SCRATCH: u16 = 2;
pub const B43_SHM_HW: u16 = 3;
pub const B43_SHM_RCMTA: u16 = 4;

/// `B43_DMA0_RX_AC_BUFSIZE`: ALIGN(0x28 + 6 + 2 + 3895, 128)
pub const B43_DMA0_RX_AC_BUFSIZE: u32 = 3968;

// ---------------------------------------------------------------------------
// The frame path's mac80211 mirrors (struct ieee80211_tx_info,
// struct ieee80211_rx_status); the glue converts to and from the kernel's.
// ---------------------------------------------------------------------------

/// `enum mac80211_tx_info_flags`
pub const IEEE80211_TX_CTL_REQ_TX_STATUS: u32 = 1 << 0;
pub const IEEE80211_TX_CTL_ASSIGN_SEQ: u32 = 1 << 1;
pub const IEEE80211_TX_CTL_NO_ACK: u32 = 1 << 2;
pub const IEEE80211_TX_CTL_CLEAR_PS_FILT: u32 = 1 << 3;
pub const IEEE80211_TX_CTL_FIRST_FRAGMENT: u32 = 1 << 4;
pub const IEEE80211_TX_CTL_SEND_AFTER_DTIM: u32 = 1 << 5;
pub const IEEE80211_TX_CTL_AMPDU: u32 = 1 << 6;
pub const IEEE80211_TX_CTL_INJECTED: u32 = 1 << 7;
pub const IEEE80211_TX_STAT_TX_FILTERED: u32 = 1 << 8;
pub const IEEE80211_TX_STAT_ACK: u32 = 1 << 9;
pub const IEEE80211_TX_STAT_AMPDU: u32 = 1 << 10;
pub const IEEE80211_TX_CTL_RATE_CTRL_PROBE: u32 = 1 << 12;
pub const IEEE80211_TX_CTL_LDPC: u32 = 1 << 22;
pub const IEEE80211_TX_CTL_STBC: u32 = (1 << 23) | (1 << 24);
pub const IEEE80211_TX_CTL_NO_CCK_RATE: u32 = 1 << 27;

/// `enum mac80211_rate_control_flags`
pub const IEEE80211_TX_RC_USE_RTS_CTS: u16 = 1 << 0;
pub const IEEE80211_TX_RC_USE_CTS_PROTECT: u16 = 1 << 1;
pub const IEEE80211_TX_RC_USE_SHORT_PREAMBLE: u16 = 1 << 2;
pub const IEEE80211_TX_RC_MCS: u16 = 1 << 3;
pub const IEEE80211_TX_RC_GREEN_FIELD: u16 = 1 << 4;
pub const IEEE80211_TX_RC_40_MHZ_WIDTH: u16 = 1 << 5;
pub const IEEE80211_TX_RC_DUP_DATA: u16 = 1 << 6;
pub const IEEE80211_TX_RC_SHORT_GI: u16 = 1 << 7;
pub const IEEE80211_TX_RC_VHT_MCS: u16 = 1 << 8;
pub const IEEE80211_TX_RC_80_MHZ_WIDTH: u16 = 1 << 9;
pub const IEEE80211_TX_RC_160_MHZ_WIDTH: u16 = 1 << 10;
pub const IEEE80211_TX_MAX_RATES: usize = 4;

/// `enum mac80211_rx_flags`
pub const RX_FLAG_DECRYPTED: u32 = 1 << 1;
pub const RX_FLAG_FAILED_FCS_CRC: u32 = 1 << 5;
pub const RX_FLAG_FAILED_PLCP_CRC: u32 = 1 << 6;
pub const RX_FLAG_NO_SIGNAL_VAL: u32 = 1 << 8;
pub const RX_FLAG_MACTIME_START: u32 = 2 << 16;
/// `enum mac80211_rx_encoding_flags`
pub const RX_ENC_FLAG_SHORTPRE: u8 = 1 << 0;
pub const RX_ENC_FLAG_SHORT_GI: u8 = 1 << 2;
pub const RX_ENC_FLAG_STBC_MASK: u8 = (1 << 4) | (1 << 5);
pub const RX_ENC_FLAG_LDPC: u8 = 1 << 6;
/// `enum mac80211_rx_encoding`
pub const RX_ENC_LEGACY: u8 = 0;
pub const RX_ENC_HT: u8 = 1;
pub const RX_ENC_VHT: u8 = 2;
/// `enum rate_info_bw`
pub const RATE_INFO_BW_20: u8 = 0;
pub const RATE_INFO_BW_5: u8 = 1;
pub const RATE_INFO_BW_10: u8 = 2;
pub const RATE_INFO_BW_40: u8 = 3;
pub const RATE_INFO_BW_80: u8 = 4;
pub const RATE_INFO_BW_160: u8 = 5;
/// `FCS_LEN`
pub const FCS_LEN: u32 = 4;
/// `IEEE80211_NUM_TIDS`
pub const IEEE80211_NUM_TIDS: usize = 16;
/// `IEEE80211_FCTL_*`
pub const IEEE80211_FCTL_MOREFRAGS: u16 = 0x0400;
pub const IEEE80211_FCTL_RETRY: u16 = 0x0800;
/// `IEEE80211_RATE_ERP_G`, which cfg80211 sets on the 2.4 GHz OFDM rates.
pub const IEEE80211_RATE_ERP_G: u32 = 1 << 4;

/// `IEEE80211_HT_CAP_*`, `IEEE80211_HT_MCS_TX_*`, `IEEE80211_HT_*`
pub const IEEE80211_HT_CAP_LDPC_CODING: u16 = 0x0001;
pub const IEEE80211_HT_CAP_SUP_WIDTH_20_40: u16 = 0x0002;
pub const IEEE80211_HT_CAP_SM_PS: u16 = 0x000C;
pub const IEEE80211_HT_CAP_SGI_20: u16 = 0x0020;
pub const IEEE80211_HT_CAP_SGI_40: u16 = 0x0040;
pub const WLAN_HT_CAP_SM_PS_DISABLED: u16 = 3;
pub const IEEE80211_HT_MCS_TX_DEFINED: u8 = 0x01;
pub const IEEE80211_HT_MCS_TX_RX_DIFF: u8 = 0x02;
pub const IEEE80211_HT_MCS_TX_MAX_STREAMS_MASK: u8 = 0x0C;
pub const IEEE80211_HT_MAX_AMPDU_64K: u8 = 3;
pub const IEEE80211_HT_MPDU_DENSITY_8: u8 = 6;
pub const IEEE80211_HT_MAX_AMPDU_FACTOR: u8 = 13;
pub const IEEE80211_MAX_AMPDU_BUF_HT: u16 = 0x40;
/// `IEEE80211_VHT_CAP_*`, `IEEE80211_VHT_MCS_*`
pub const IEEE80211_VHT_CAP_MAX_MPDU_LENGTH_3895: u32 = 0;
pub const IEEE80211_VHT_CAP_RXLDPC: u32 = 0x0000_0010;
pub const IEEE80211_VHT_CAP_SHORT_GI_80: u32 = 0x0000_0020;
pub const IEEE80211_VHT_CAP_SU_BEAMFORMER_CAPABLE: u32 = 0x0000_0800;
pub const IEEE80211_VHT_CAP_SOUNDING_DIMENSIONS_MASK: u32 = 7 << 16;
pub const IEEE80211_VHT_CAP_MAX_A_MPDU_LENGTH_EXPONENT_MASK: u32 = 7 << 23;
pub const IEEE80211_VHT_MCS_SUPPORT_0_9: u16 = 2;
pub const IEEE80211_VHT_MCS_NOT_SUPPORTED: u16 = 3;

/// `struct ieee80211_sta_ht_cap`
#[derive(Clone, Copy, Default, Debug)]
pub struct StaHtCap {
    pub cap: u16,
    pub ht_supported: bool,
    pub ampdu_factor: u8,
    pub ampdu_density: u8,
    /// `mcs.rx_mask`, `mcs.rx_highest`, `mcs.tx_params`
    pub rx_mask: [u8; 10],
    pub rx_highest: u16,
    pub tx_params: u8,
}

/// `struct ieee80211_sta_vht_cap`
#[derive(Clone, Copy, Default, Debug)]
pub struct StaVhtCap {
    pub vht_supported: bool,
    pub cap: u32,
    /// `vht_mcs.rx_mcs_map`, `vht_mcs.tx_mcs_map`
    pub rx_mcs_map: u16,
    pub tx_mcs_map: u16,
}

/// The HT and VHT capabilities of `hw->wiphy->bands[band]`, which
/// b43_setup_bands() sets and the Linux glue registers; `present`: the band
/// is registered.
#[derive(Clone, Copy, Default, Debug)]
pub struct BandCap {
    pub present: bool,
    pub ht_cap: StaHtCap,
    pub vht_cap: StaVhtCap,
}

/// `B43_AMPDU_RESEND_MAX`
pub const B43_AMPDU_RESEND_MAX: usize = 32;

/// `struct b43_ampdu_bar`
#[derive(Clone, Copy, Debug)]
pub struct AmpduBar {
    pub pend: [u16; B43_AMPDU_RESEND_MAX],
    pub npend: u8,
    pub owed: bool,
    pub hole: u16,
    pub target: u16,
}

impl AmpduBar {
    pub const ZERO: AmpduBar = AmpduBar { pend: [0; B43_AMPDU_RESEND_MAX], npend: 0, owed: false, hole: 0, target: 0 };
}

/// The parts of `struct b43_sta` (a station's `drv_priv`) the AC path uses,
/// for the station of `addr`. mac80211 adds and removes it
/// (`b43_op_sta_state()`); `ampdu_exp` and `ampdu_density` are what
/// b43_txhdr_ac_ampdu() reads from the station, taken when a session
/// becomes operational.
#[derive(Clone, Copy, Debug)]
pub struct StaInfo {
    pub present: bool,
    pub addr: [u8; 6],
    pub ampdu_win: [u8; IEEE80211_NUM_TIDS],
    pub ampdu_bar: [AmpduBar; IEEE80211_NUM_TIDS],
    pub ampdu_exp: u8,
    pub ampdu_density: u8,
}

impl StaInfo {
    pub const ZERO: StaInfo = StaInfo {
        present: false,
        addr: [0; 6],
        ampdu_win: [0; IEEE80211_NUM_TIDS],
        ampdu_bar: [AmpduBar::ZERO; IEEE80211_NUM_TIDS],
        ampdu_exp: 0,
        ampdu_density: 0,
    };
}

/// Room for the stations: a station interface has its AP.
pub const B43_STA_INFO_MAX: usize = 4;

/// The A-MSDU being put together (`dev->rx_amsdu`, `dev->rx_amsdu_hdr`,
/// `dev->rx_amsdu_err`): its pieces in `buf`, allocated at the first one.
pub struct RxAmsdu {
    pub buf: dma::DmaMem,
    pub len: usize,
    pub active: bool,
    pub hdr: [u8; B43_DMA0_RX_AC_FO as usize],
    pub err: u32,
}

/// The longest A-MSDU put together: the MPDU this driver announces (3895
/// bytes) and the PLCP header and padding before it.
pub const B43_RX_AMSDU_MAX: usize = 4096;

/// The parts of `struct ieee80211_tx_info` the driver uses. `rates` are
/// `control.rates` on the way out and `status.rates` (the same memory) on
/// the way back.
#[derive(Clone, Copy, Default, Debug)]
pub struct TxInfo {
    pub flags: u32,
    pub band: Nl80211Band,
    pub rates: [Ieee80211TxRate; IEEE80211_TX_MAX_RATES],
    /// `control.hw_key` (none: mac80211 encrypts in software)
    pub hw_key: bool,
    pub hw_key_idx: u8,
    pub icv_len: u8,
    /// `status.ampdu_len`/`status.ampdu_ack_len`
    pub ampdu_len: u8,
    pub ampdu_ack_len: u8,
    /// The RTS/CTS rate (`ieee80211_get_rts_cts_rate()`'s `hw_value`).
    pub rts_cts_rate: Option<u16>,
    /// `control.vif` is set
    pub vif: bool,
    /// From the frame: its frame control, sequence control, receiver and
    /// TID (`ieee80211_get_tid()`, 0 if it is not a QoS data frame).
    pub fc: u16,
    pub seq_ctrl: u16,
    pub addr1: [u8; 6],
    pub tid: u8,
    /// `skb_get_queue_mapping()`
    pub queue: u16,
}

/// The parts of `struct ieee80211_rx_status` the driver fills.
#[derive(Clone, Copy, Default, Debug)]
pub struct RxStatus {
    pub mactime: u64,
    pub flag: u32,
    pub freq: u16,
    pub enc_flags: u8,
    pub encoding: u8,
    pub bw: u8,
    pub rate_idx: u8,
    pub nss: u8,
    pub antenna: u8,
    pub band: Nl80211Band,
    pub signal: i8,
}
