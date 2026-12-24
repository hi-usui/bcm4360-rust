// SPDX-License-Identifier: GPL-2.0
//! BCM4360 (BCM94360NG, 14e4:43a0) 802.11 driver in Rust, a port of
//! b43-next and bcma-next.
//!
//! `hw/` is the hardware layer, independent of the kernel: the BCMA bus,
//! the D11 core, the AC-PHY and radio 2069, DMA and the frame paths. It is
//! verified register by register against b43-next with
//! `tools/replay`. `linux/` binds it to the kernel: the PCI driver, the
//! hardware access of `crate::platform` and mac80211.

// The hardware layer is also built in userspace (tools/replay), where its
// items must be `pub`; in the module they are crate-internal.
#[allow(unreachable_pub)]
#[path = "hw/mod.rs"]
mod hw;
#[allow(unreachable_pub)]
#[path = "linux/glue.rs"]
mod glue;
#[allow(unreachable_pub)]
#[path = "linux/platform.rs"]
mod platform;
#[path = "linux/sys.rs"]
mod sys;

use kernel::prelude::*;

module! {
    type: Bcm4360,
    name: "bcm4360",
    authors: ["BCM4360 project contributors"],
    description: "Broadcom BCM4360 802.11ac (b43-next port in Rust)",
    license: "GPL",
    alias: ["pci:v000014E4d000043A0sv*sd*bc*sc*i*"],
    firmware: [
        "b43/ucode42.fw",
        "b43/ac1initvals42.fw",
        "b43/ac1bsinitvals42.fw",
        "b43/ucode42_wowl.fw",
        "b43/ucode42_aeswake.fw",
        "b43/wakeac1initvals42.fw",
        "b43/wakeac1bsinitvals42.fw",
    ],
    params: {
        debug: bool {
            default: false,
            description: "Print the hardware layer's debug messages",
        },
    },
}

struct Bcm4360;

impl kernel::Module for Bcm4360 {
    fn init(module: &'static ThisModule) -> Result<Self> {
        // SAFETY: set once, before the driver can run.
        unsafe { platform::DEBUG = module_parameters::debug.value() };
        // SAFETY: module init; unregistered in drop().
        unsafe { glue::register(module.as_ptr().cast())? };
        Ok(Bcm4360)
    }
}

impl Drop for Bcm4360 {
    fn drop(&mut self) {
        // SAFETY: registered in init().
        unsafe { glue::unregister() };
    }
}
