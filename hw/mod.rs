// SPDX-License-Identifier: GPL-2.0
//! Hardware layer: a Rust port of b43-next's BCMA backplane (`bcma-next`) and
//! the b43 D11 core / AC-PHY / radio 2069 code for the BCM4360.
//!
//! Nothing in here depends on the kernel. Register and timing primitives come
//! from `crate::platform`, which the kernel module implements on the PCI BAR
//! and the replay harness (`tools/replay`) implements on a recorded b43-next
//! register trace.
//!
//! Naming: a C function `b43_foo()` / `bcmn_foo()` is `foo()` here, in the
//! module named after its C file, so the C source stays the reference.
//! `wowlan`, `crypto` and `b43/wowl.rs` are not ports: b43-next has no wake
//! on WLAN.

#![allow(dead_code)]
#![allow(clippy::all)]

#[macro_use]
pub mod util;
pub mod b43;
pub mod bcma;
pub mod crypto;
pub mod wowlan;
