//! Replays a recorded b43-next register trace (see `tools/trace_ops.py`)
//! against the Rust hardware layer and reports the first divergence.
//!
//! usage: replay <ops.txt> [last-call]   (see run.sh)
//!
//! The b43 firmware files (ucode42.fw, ac1initvals42.fw,
//! ac1bsinitvals42.fw) are read from `$B43_FW_DIR`.
//!
//! The trace's top-level calls (segments, merged when another task
//! interrupted them) are replayed in order: the bus probe, the core's
//! attach, then the mac80211 callbacks with the arguments mac80211 gave
//! b43-next. Calls that only run on interrupts are skipped.

#![allow(dead_code)]

#[path = "../../../hw/mod.rs"]
mod hw;
mod platform;
mod trace;

use hw::b43::{self, Dev};
use hw::bcma::regs::BCMN_CORE_80211;
use hw::bcma::Bus;
use platform::Io;
use trace::{Op, OpKind};

const EROM: [u32; 64] = [
    0x4BF80001, 0x2B084411, 0x00000003, 0x18000005, 0x1C000135, 0x01000000, 0x181000C5, 0x18105185,
    0x4BF81201, 0x2A004211, 0x00000103, 0x18001005, 0x181010C5, 0x4BF83E01, 0x02084411, 0x00000203,
    0x18002005, 0x18005015, 0x00000135, 0x000A0000, 0x000E0135, 0x00008000, 0x181020C5, 0x18106185,
    0x4BF83C01, 0x01084411, 0x00000303, 0x18003005, 0x08000135, 0x08000000, 0x0000013D, 0x80000000,
    0x00000008, 0x80000000, 0x181030C5, 0x18107185, 0x4BF81A01, 0x11004211, 0x00000403, 0x18004005,
    0x181040C5, 0x43B13501, 0x00080201, 0x18000075, 0x00008000, 0x18108085, 0x43B36701, 0x00000201,
    0x18109005, 0x43B36601, 0x00000201, 0x1810A005, 0x43B30101, 0x00000201, 0x18200035, 0x00100000,
    0x43BFFF01, 0x00080201, 0x000A0025, 0x000E8035, 0x07F18000, 0x10000035, 0x08000000, 0x18006035,
];

/// One logical call of the trace: its header and all its ops.
struct Call {
    header: String,
    ops: Vec<Op>,
}

fn calls(t: &trace::Trace) -> Vec<Call> {
    let mut out: Vec<Call> = Vec::new();
    for s in &t.segments {
        let ops = t.ops[s.start..s.end].to_vec();
        // free_irq() runs the (shared) handler once, which does nothing on a
        // stopped device: what follows is still b43_op_stop()'s.
        if s.name.starts_with("b43_interrupt_handler <- free_irq") {
            out.last_mut().unwrap().ops.extend(ops);
            continue;
        }
        if let Some(c) = out.iter_mut().find(|c| c.header == s.name) {
            c.ops.extend(ops);
        } else {
            out.push(Call { header: s.name.clone(), ops });
        }
    }
    out
}

/// The DMA ring addresses b43-next programmed, in order.
fn ring_addrs(ops: &[Op]) -> Vec<u64> {
    let mut out = Vec::new();
    for w in ops.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if a.kind == OpKind::W32
            && b.kind == OpKind::W32
            && a.core == 0x812
            && (0x200..0x340).contains(&a.off)
            && a.off & 0x1f == 0x8
            && b.off == a.off + 4
            && a.val != 0
            && a.val != 0xffff_ffff
        {
            out.push(((b.val as u64 & 0x3fff_ffff) << 32) | a.val as u64);
        }
    }
    out
}

fn load_fw(name: &str) -> &'static [u8] {
    let dir = std::env::var("B43_FW_DIR").expect("B43_FW_DIR: directory of the b43 firmware files");
    let d = std::fs::read(format!("{dir}/{name}")).unwrap_or_else(|e| panic!("{dir}/{name}: {e}"));
    Box::leak(d.into_boxed_slice())
}

fn chan(freq: u16, hw: u16) -> b43::Channel {
    b43::Channel {
        band: b43::NL80211_BAND_2GHZ,
        center_freq: freq,
        hw_value: hw,
        max_power: 20,
        max_reg_power: 20,
        ..Default::default()
    }
}

fn set_channel(dev: &mut Dev, n: u16) {
    let freq = if n == 14 { 2484 } else { 2407 + 5 * n };
    dev.conf.chandef = b43::ChanDef {
        chan: chan(freq, n),
        width: b43::NL80211_CHAN_WIDTH_20_NOHT,
        center_freq1: freq as u32,
        center_freq2: 0,
    };
}

/// Runs `f` against `ops`; true when it consumed them exactly.
fn step(dev: &mut Dev, header: &str, ops: &[Op], f: impl FnOnce(&mut Dev)) -> bool {
    dev.bus.io.ops = ops.to_vec();
    dev.bus.io.pos = 0;
    dev.bus.io.end = ops.len();
    dev.bus.io.history.clear();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(dev)));
    let mut pos = dev.bus.io.pos;
    while pos < ops.len() && platform::UNPORTED.contains(&ops[pos].func.as_str()) {
        pos += 1;
    }
    match r {
        Ok(()) if pos == ops.len() => {
            println!("ok   {:6} ops  {}", ops.len(), header);
            true
        }
        Ok(()) => {
            println!("SHORT {}/{} ops  {}", pos, ops.len(), header);
            println!("next trace ops:");
            for op in ops.iter().skip(pos).take(12) {
                println!("   #{} {:?} {:03x} {:04x} {:x}  <{}>", op.seq, op.kind, op.core, op.off, op.val, op.func);
            }
            false
        }
        Err(_) => {
            println!("FAIL at {}/{} ops  {}", pos, ops.len(), header);
            false
        }
    }
}

/// SHM words a call wrote (offset -> value), from its control-word writes.
fn shm_writes(ops: &[Op]) -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    let mut ctl = None;
    for op in ops {
        match (op.kind, op.off) {
            (OpKind::W32, 0x160) => ctl = Some(op.val),
            (OpKind::W16, 0x164) | (OpKind::W16, 0x166) => {
                if let Some(c) = ctl {
                    if c >> 16 == 1 {
                        let off = ((c & 0xffff) << 2) as u16 + (op.off - 0x164);
                        out.push((off, op.val as u16));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The queue and parameters of a `conf_tx` call, from its SHM writes.
fn conf_tx_args(ops: &[Op]) -> (u32, b43::TxQueueParams) {
    let w = shm_writes(ops);
    let base = w.iter().map(|x| x.0).min().unwrap();
    let get = |i: u16| w.iter().find(|x| x.0 == base + 2 * i).map(|x| x.1).unwrap_or(0);
    let qidx = (base - b43::B43_SHM_SH_EDCFQ) / 32;
    let p = b43::TxQueueParams { txop: get(0) / 32, cw_min: get(1), cw_max: get(2), aifs: get(4) as u8, acm: false, uapsd: false };
    (3 - qidx as u32, p)
}

/// The interface address an `add_interface` call wrote to the address
/// match table (its second entry), or `None`.
fn amt_addr(ops: &[Op]) -> Option<[u8; 6]> {
    let (mut ctl, mut lo, mut hi) = (0, None, None);
    for op in ops {
        match (op.kind, op.off) {
            (OpKind::W32, 0x160) => ctl = op.val,
            (OpKind::W32, 0x164) if ctl == 0x4007e => lo = Some(op.val),
            (OpKind::W32, 0x164) if ctl == 0x4007f => hi = Some(op.val),
            _ => {}
        }
    }
    let (lo, hi) = (lo?.to_le_bytes(), (hi? as u16).to_le_bytes());
    Some([lo[0], lo[1], lo[2], lo[3], hi[0], hi[1]])
}

/// The channel an `op_config` call tuned to (`B43_SHM_SH_CHAN`), if any.
fn config_channel(ops: &[Op]) -> Option<u16> {
    shm_writes(ops).iter().find(|x| x.0 == 0xA0).map(|x| x.1 & 0xff)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).map(String::as_str).unwrap_or("ops.txt");
    let last: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    if let Ok(v) = std::env::var("REPLAY_VERBOSE") {
        unsafe { platform::VERBOSE = v.parse().unwrap_or(1) };
    }
    let t = trace::load(path);
    let calls = calls(&t);
    println!("loaded {} ops in {} segments, {} calls", t.ops.len(), t.segments.len(), calls.len());

    let mut erom = EROM.to_vec();
    erom.push(0x0000000F);
    let mut cfg = platform::Cfg { regs: Default::default() };
    cfg.regs.insert(0x94, 0x0000_0200);
    let io = Io {
        ops: calls[1].ops.clone(),
        pos: 0,
        end: calls[1].ops.len(),
        clock_us: 0,
        cfg,
        scan_window: 0,
        erom,
        chip_id_reg: 0x1503_4360,
        history: Default::default(),
        pcie2: false,
        skip_unchecked: false,
        ring_addrs: Default::default(),
        next_fake_dma: 0x2_0000_0000,
        rx_frames: 0,
        tx_done: 0,
    };
    let mut bus = Bus::new(io, 0x106b, 0x0117);
    bus.host_pci_probe().expect("bus probe");
    assert_eq!(bus.io.pos, calls[1].ops.len(), "bus probe consumed");
    println!("ok   {:6} ops  {}", calls[1].ops.len(), calls[1].header);
    let core = bus.find_core(BCMN_CORE_80211).expect("D11 core");
    let mut dev = Box::new(Dev::new(bus, core));
    dev.host_pci_device = 0x43a0;
    dev.fw.ucode = load_fw("ucode42.fw");
    dev.fw.initvals = load_fw("ac1initvals42.fw");
    dev.fw.initvals_band = load_fw("ac1bsinitvals42.fw");
    for (i, c) in dev.wiphy_channels.iter_mut().take(14).enumerate() {
        let n = i as u16 + 1;
        *c = chan(if n == 14 { 2484 } else { 2407 + 5 * n }, n);
    }
    dev.conf.long_frame_max_tx_count = 4;
    dev.conf.short_frame_max_tx_count = 7;
    dev.conf.power_level = 20;
    dev.conf.listen_interval = 5;
    dev.conf.flags = b43::IEEE80211_CONF_IDLE;
    set_channel(&mut dev, 1);
    let mac = dev.bus.sprom.il0mac;

    for (i, c) in calls.iter().enumerate().skip(2) {
        if i > last {
            println!("stopped after call {} as asked", last);
            break;
        }
        print!("{:3} ", i);
        let name = c.header.split_whitespace().next().unwrap_or("");
        let ok = match name {
            "bcmn_device_probe" => step(&mut dev, &c.header, &c.ops, |d| {
                assert_eq!(b43::b43_probe(d), 0);
            }),
            "b43_op_start" => {
                dev.bus.io.ring_addrs = ring_addrs(&c.ops).into();
                step(&mut dev, &c.header, &c.ops, |d| {
                    assert_eq!(b43::b43_op_start(d), 0);
                    b43::b43_op_config(d, !0);
                })
            }
            "b43_phy_txpower_adjust_work" => step(&mut dev, &c.header, &c.ops, b43::b43_txpower_adjust_work),
            "b43_op_add_interface" => step(&mut dev, &c.header, &c.ops, |d| {
                let addr = amt_addr(&c.ops).unwrap_or(mac);
                d.vif = b43::Vif { present: true, r#type: b43::NL80211_IFTYPE_STATION, addr, ..Default::default() };
                assert_eq!(b43::b43_op_add_interface(d), 0);
                b43::b43_op_bss_info_changed(d, !0);
            }),
            "b43_op_stop" => step(&mut dev, &c.header, &c.ops, b43::b43_op_stop),
            "b43_op_conf_tx" => {
                let (q, p) = conf_tx_args(&c.ops);
                step(&mut dev, &c.header, &c.ops, |d| {
                    assert_eq!(b43::b43_op_conf_tx(d, q, &p), 0);
                })
            }
            "b43_op_bss_info_changed" => {
                // Without a template write the BSSID is unchanged; the slot
                // time is the one change seen here.
                let slot = c.ops.iter().any(|o| o.func == "b43_set_slot_time");
                step(&mut dev, &c.header, &c.ops, |d| {
                    b43::b43_op_bss_info_changed(d, if slot { b43::BSS_CHANGED_ERP_SLOT } else { 0 });
                })
            }
            "b43_op_config" => {
                let ch = config_channel(&c.ops);
                let li = shm_writes(&c.ops).iter().any(|x| x.0 == b43::B43_SHM_SH_BCN_LI);
                // b43_set_retry_limits(): scratch words 6 and 7.
                let retry = c.ops.iter().any(|o| o.kind == OpKind::W32 && o.off == 0x160 && o.val == 0x20006);
                step(&mut dev, &c.header, &c.ops, |d| {
                    let mut changed = match ch {
                        Some(n) => {
                            set_channel(d, n);
                            b43::IEEE80211_CONF_CHANGE_CHANNEL
                        }
                        None => b43::IEEE80211_CONF_CHANGE_IDLE,
                    };
                    if li {
                        changed |= b43::IEEE80211_CONF_CHANGE_LISTEN_INTERVAL;
                    }
                    if retry {
                        changed |= b43::IEEE80211_CONF_CHANGE_RETRY_LIMITS;
                    }
                    b43::b43_op_config(d, changed);
                })
            }
            "b43_op_sw_scan_start_notifier" => step(&mut dev, &c.header, &c.ops, b43::b43_op_sw_scan_start),
            "b43_op_sw_scan_complete_notifier" => step(&mut dev, &c.header, &c.ops, b43::b43_op_sw_scan_complete),
            "b43_op_remove_interface" => step(&mut dev, &c.header, &c.ops, b43::b43_op_remove_interface),
            _ => {
                println!("skip {:6} ops  {}", c.ops.len(), c.header);
                continue;
            }
        };
        if !ok {
            std::process::exit(1);
        }
    }
}
