// SPDX-License-Identifier: GPL-2.0
//! The kernel's C interfaces: the bindgen output for this kernel
//! (`linux/gen_bindings.sh`, built in `kbindings.rs`) plus the few static
//! inlines and Rust helpers the glue needs.

#![allow(
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case,
    dead_code,
    unreachable_pub,
    missing_docs,
    improper_ctypes,
    clippy::all,
    unnecessary_transmutes,
    rust_2018_idioms
)]

include!("kbindings.rs");

use core::ffi::{c_char, c_int, c_void};

extern "C" {
    #[link_name = "rust_helper_init_work_with_key"]
    pub fn init_work_with_key(
        work: *mut work_struct,
        func: Option<unsafe extern "C" fn(*mut work_struct)>,
        onstack: bool,
        name: *const c_char,
        key: *mut c_void,
    );
    pub fn cancel_work_sync(work: *mut work_struct) -> bool;
    pub fn vzalloc_noprof(size: usize) -> *mut c_void;
    pub fn vfree(addr: *const c_void);
    pub fn __msecs_to_jiffies(m: core::ffi::c_uint) -> core::ffi::c_ulong;
}

/// `IRQF_ONESHOT`, `IRQF_NO_SUSPEND`
pub const IRQF_ONESHOT: core::ffi::c_ulong = 0x0000_2000;
pub const IRQF_NO_SUSPEND: core::ffi::c_ulong = 0x0000_4000;
/// `PM_SUSPEND_TO_IDLE`, `PM_SUSPEND_MEM`
pub const PM_SUSPEND_TO_IDLE: suspend_state_t = 1;
pub const PM_SUSPEND_MEM: suspend_state_t = 3;
/// `enum wiphy_wowlan_support_flags`
pub const WIPHY_WOWLAN_ANY: u32 = 1 << 0;
pub const WIPHY_WOWLAN_MAGIC_PKT: u32 = 1 << 1;
pub const WIPHY_WOWLAN_DISCONNECT: u32 = 1 << 2;
pub const WIPHY_WOWLAN_SUPPORTS_GTK_REKEY: u32 = 1 << 3;
pub const WIPHY_WOWLAN_GTK_REKEY_FAILURE: u32 = 1 << 4;
pub const WIPHY_WOWLAN_EAP_IDENTITY_REQ: u32 = 1 << 5;
pub const WIPHY_WOWLAN_4WAY_HANDSHAKE: u32 = 1 << 6;

/// `IS_ERR()`
pub fn is_err<T>(p: *const T) -> bool {
    p as usize >= (-4095isize) as usize
}
/// `PCI_IRQ_INTX`, `PCI_IRQ_MSI`
pub const PCI_IRQ_INTX: core::ffi::c_uint = 1 << 0;
pub const PCI_IRQ_MSI: core::ffi::c_uint = 1 << 1;
/// `TASK_UNINTERRUPTIBLE`
pub const TASK_UNINTERRUPTIBLE: core::ffi::c_uint = 2;
/// `enum irqreturn`
pub const IRQ_NONE_RET: c_int = 0;
pub const IRQ_HANDLED_RET: c_int = 1;

/// `IEEE80211_HW_*` bits of `hw->flags` (`enum ieee80211_hw_flags`).
pub const IEEE80211_HW_RX_INCLUDES_FCS_BIT: u32 = 1;
pub const IEEE80211_HW_SIGNAL_DBM_BIT: u32 = 4;
pub const IEEE80211_HW_AMPDU_AGGREGATION_BIT: u32 = 7;
pub const IEEE80211_HW_MFP_CAPABLE_BIT: u32 = 11;

/// `ieee80211_hw_set(hw, flag)`
///
/// # Safety
/// `hw` must be a valid `ieee80211_hw`.
pub unsafe fn ieee80211_hw_set(hw: *mut ieee80211_hw, bit: u32) {
    // SAFETY: by the caller; the flags fit one word.
    unsafe { (*hw).flags[0] |= 1 << bit };
}

/// `IEEE80211_SKB_CB(skb)`
///
/// # Safety
/// `skb` must be a valid `sk_buff`.
pub unsafe fn skb_tx_info(skb: *mut sk_buff) -> *mut ieee80211_tx_info {
    // SAFETY: by the caller; mac80211 keeps its TX info in cb.
    unsafe { core::ptr::addr_of_mut!((*skb).cb).cast() }
}

/// `IEEE80211_SKB_RXCB(skb)`
///
/// # Safety
/// `skb` must be a valid `sk_buff`.
pub unsafe fn skb_rx_status(skb: *mut sk_buff) -> *mut ieee80211_rx_status {
    // SAFETY: by the caller; mac80211 reads its RX status from cb.
    unsafe { core::ptr::addr_of_mut!((*skb).cb).cast() }
}

/// `dev_kfree_skb_any(skb)`
///
/// # Safety
/// `skb` must be a valid `sk_buff` the caller owns.
pub unsafe fn dev_kfree_skb_any(skb: *mut sk_buff) {
    // SAFETY: by the caller.
    unsafe { dev_kfree_skb_any_reason(skb, SKB_DROP_REASON_NOT_SPECIFIED) }
}
