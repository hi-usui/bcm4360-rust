# Porting rules (hw/)

The goal is a **mechanical, register-exact** translation of b43-next C code
into Rust. The Rust code must issue exactly the same register reads and writes,
with the same values and in the same order, as the C code does on the
BCM4360 (chip 0x4360 rev 3, D11 core rev 42, AC-PHY rev 1, radio 2069 rev 4,
femctrl 2 sub 1, 3 cores, PCIe host, 2.4 GHz and 5 GHz). A replay harness
(`tools/replay`) checks this against a recorded b43-next trace of the real
card, so behaviour must be identical, not merely similar.

Reference source: b43-next at commit `0e8094582aef` (this repository's
history), checked out next to this tree, `b43-next/*.c` and its headers:
`git worktree add ../b43-next 0e8094582aef`. Print any C function with
`python3 tools/c_fn.py <c_name> [...]` (from the top of this tree).

These rules apply to every change of the ported code: fixes, and porting
further b43-next functions (power save, TX A-MSDUs, AP mode).

## Translating a function

* Every ported function carries a `/// C: file.c:LINE` marker naming its C
  original, and keeps the C name and parameter order. Change a mapped type
  only where it is wrong for how the C uses it, and update every caller
  (`grep -rn name hw/`).
* Translate the `static const` tables, local `#define`s, `struct` types and
  `enum`s a function needs into its file (a `static` table becomes
  `static NAME: [T; N] = [...]`; keep values bit-exact; convert large tables
  with a script, not by hand).
* Do not add new behaviour, checks, logging, retries, or "safety" logic.
  Do not remove any register access, even "useless" reads (`b43_phy_read_log`
  and discarded reads matter: the trace includes them).
* `B43_WARN_ON(x)` → `warn_on(x)` (returns the condition). `b43err/b43warn/
  b43info/b43dbg(dev->wl, ...)` → `hw_err!/hw_warn!/hw_info!/hw_dbg!(...)`.
  Debug-only code (`B43_DEBUG`, `CONFIG_B43_NEXT_DEBUG`, calstat
  `b43_cal_*` reporting, `B43_AC_FN()`, `B43_AC_BLOCK()`, capture-ref
  comments) is dropped. Do not translate C comments wholesale; keep a short
  doc line per function at most.
* Code paths for other chips/PHYs/buses (SSB, N/HT/LCN/G/LP PHY, SDIO,
  BCM43142, BCM4331, AP-only beaconing details, ...) may be reduced to what
  the BCM4360 takes, but every branch the BCM4360 can take must stay —
  including 5 GHz and 40/80 MHz branches. If unsure, translate it.

## Mapping

* `struct b43_wldev *dev`, `struct b43_wl *wl` → `dev: &mut Dev` (see
  `hw/b43/mod.rs`). `dev->wl->X` and `wl->X` → `dev.X` (e.g.
  `dev->wl->mac_addr` → `dev.mac_addr`, `wl->hw->conf` → `dev.conf`).
  `dev->dev->X` (bus dev) → `dev.X` (`chip_id`, `core_rev`, ...);
  `dev->dev->bus_sprom->X` → `dev.bus.sprom.X`.
  `dev->phy.X` → `dev.phy.X`; `dev->phy.ac->X` → `dev.phy.ac.X`.
  `dev->phy.chandef->chan` → `dev.conf.chandef.chan` (a `Channel` by value);
  `phy->chandef->width` → `dev.conf.chandef.width`.
* Field missing in `Dev`/`Phy`/`PhyAc`? Add it to the struct in
  `hw/b43/mod.rs` with the C name (and its initializer in `Dev::new`).
  Prefer adding over working around.
* `struct ieee80211_channel *` → `&Channel` (or `Channel` by value);
  `cfg80211_chan_def` → `ChanDef`; `struct b43_ppr` → `Ppr`
  (`ppr->ofdm[bw][mode][r]` → `ppr.ofdm(bw, mode, r)` / `*ppr.ofdm_mut(..)`,
  `ppr->__all[i]` → `ppr.all[i]`); `struct ssbn_sprom` → `Sprom`.
* `dev->phy.ops->X(dev, ...)` → call the AC implementation directly:
  init→`b43_phy_ac_op_init`, switch_analog→`b43_phy_ac_op_switch_analog`,
  software_rfkill→`b43_phy_ac_op_software_rfkill`,
  switch_channel→`b43_phy_ac_op_switch_channel`,
  get_default_chan→`b43_phy_ac_op_get_default_chan`,
  recalc_txpower→`b43_phy_ac_op_recalc_txpower`,
  adjust_txpower→`b43_phy_ac_op_adjust_txpower`,
  pwork_1sec/60sec→`b43_phy_ac_op_pwork_1sec/_60sec`,
  channel_calibrate→`b43_phy_ac_op_channel_calibrate`,
  noise_sample_done→`b43_phy_ac_noise_sample_done`,
  prepare_structs→`b43_phy_ac_op_prepare_structs`,
  allocate→`b43_phy_ac_op_allocate`, free→`b43_phy_ac_op_free`,
  beacon_rate_set→`b43_phy_ac_op_beacon_rate_set`. A NULL op in that table
  means the C `if (ops->X)` is false.
* Register access (all in `hw/b43/mod.rs`, same names as C):
  `b43_read16/32`, `b43_write16/32`, `b43_write16f`, `b43_maskset16/32`,
  `b43_phy_read/write/maskset/set/mask`, `b43_phy_read_log`,
  `b43_radio_read/write/maskset/set/mask`, `b43_radio_read_log`,
  `b43_shm_read16/32`, `b43_shm_write16/32`, `b43_macctl_maskset`,
  `aread32/awrite32` (= `bcmn_aread32/awrite32` on the D11 core).
  ChipCommon/PMU helpers are methods on `dev.bus`
  (`dev.bus.chipco_regctl_maskset(..)`, `dev.bus.chipco_gpio_control(..)`,
  `dev.bus.core_set_clockmode(dev.core, ClkMode::Fast)`, ...).
* Time: `udelay(dev, us)`, `mdelay(dev, ms)`, `msleep(dev, ms)`,
  `usleep_range(dev, a, b)`, `fsleep(dev, us)`. Register polls must issue
  the same reads as the C loop. `read_poll_timeout_atomic()` is
  `poll_atomic()` (or `poll32()`): its timeout is a budget the delays use
  up, not wall-clock time; with wall-clock time the TX IQ/LO calibration
  polls time out on the VM, where each register read costs microseconds.
  Only the sleeping `read_poll_timeout()` measures `ktime_us(dev)`.
* Integer semantics: replicate C exactly. Use `wrapping_*` where C relies on
  unsigned wraparound, cast with `as` exactly where C converts (u16
  truncation, sign extension of `s8`/`s16`), use `/` and `%` as C does for
  the signed types (Rust truncates toward zero like C). Shifts of negative
  values: C `>>` on signed is arithmetic here. Watch `int` promotion of u8/u16
  operands (e.g. `~x` on a u16 in C is an `int`). The crate is built with
  overflow checks ON in the kernel: any arithmetic that may overflow in C
  must use explicit `wrapping_*` ops.
* Arrays: C pointer + length → slice. `ARRAY_SIZE(x)` → `x.len()`.
  `min/max/clamp` → `core::cmp::{min,max}`, `clamp()` in `hw/util.rs`.
  `abs()` → `.abs()` (`i32`). `DIV_ROUND_CLOSEST` → `div_round_closest`,
  `DIV_ROUND_UP` → `div_round_up`, `int_sqrt` → `int_sqrt`,
  `FIELD_GET/FIELD_PREP` → `field_get/field_prep` (u32) or
  `field_get16/field_prep16`. `BIT(n)` → `1 << n`.
* No heap allocation, no `std`, no floating point, no `unsafe`, no panics
  (no `unwrap`, no indexing past bounds: C code that would index out of
  bounds must keep the same guards it has). `#![no_std]`-compatible `core`
  only. Do not copy whole `Dev`/`Phy`/`PhyAc` values onto the stack
  (`let ac = dev.phy.ac;` is forbidden — it is kilobytes); copy individual
  fields instead. Keep stack arrays as small as the C ones.
* Borrowing: `dev` is `&mut Dev` everywhere. Read the fields you need into
  locals before calling a function that takes `dev`.
* mac80211 objects the hardware layer cannot hold are mirrored, and the C
  code's use of them becomes a `// glue:` comment where the mapping is not
  obvious:
  * `hw->wiphy->bands[b]`'s HT and VHT capabilities → `dev.band_cap[b]`
    (`b43_setup_bands()` fills them, the glue registers them);
  * a station's `struct b43_sta` (its `drv_priv`) → a row of
    `dev.sta_info`, found by address (`b43_sta_find()`); `b43_op_sta_state()`
    adds and removes it, and keeps it when mac80211 adds the station again
    without removing it (`ieee80211_reconfig()`), as C keeps `drv_priv`;
  * work items the hardware layer asks for → flags the glue acts on
    (`dev.restart_pending`: the glue's restart work, which has mac80211
    restart the device; `dev.txpower_adjust_pending`);
  * `struct ieee80211_tx_info` → `TxInfo`, with the frame's frame control,
    sequence control, receiver, TID and queue, which the TX status path
    reads from the `sk_buff` in C;
  * the A-MSDU being put together (`dev->rx_amsdu`) → `dev.rx_amsdu`, a
    coherent buffer allocated at the first piece;
  * kernel calls with no register access go through `dev.bus.io`
    (`send_bar()`, `tx_requeue()`, `rx_deliver()`, `tx_complete()`).

## Checking a change

* `B43_FW_DIR=<b43 firmware> tools/replay/run.sh` must still end with
  `stopped after call 36 as asked`: every register access from insmod to
  the scan's first channel switch matches b43-next's.
* Build the module in the guest (`make`) with no warnings, then test on the
  card (see `README.md`).

## Tables

* Tables are named after their C names in UPPER_CASE and are `pub`. A
  `phy_ac.c` table lives in the `phy_ac_N.rs` whose line range contains its
  C definition (`phy_ac_1.rs`: lines 1-1864, `_2`: -3720, `_3`: -5597,
  `_4`: -7463, `_5`: -9346, `_6`: the rest).
