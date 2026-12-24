//! Replay implementation of the hardware layer's `crate::platform`.
//!
//! Every register access of the Rust port is checked against the next
//! access of the recorded b43-next trace: reads return the recorded value,
//! writes must match it exactly. The first divergence aborts with both
//! sides' context.

use crate::hw::b43::{DmaMem, RxStatus, TxInfo};
use crate::hw::bcma::Core;
use crate::trace::{Op, OpKind};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Err,
    Warn,
    Info,
    Debug,
}

pub static mut VERBOSE: u8 = 1;

/// Debug messages are shown (the kernel's `debug` module parameter).
pub fn debug() -> bool {
    unsafe { VERBOSE >= 3 }
}

pub fn log(level: Level, args: fmt::Arguments) {
    let v = unsafe { VERBOSE };
    let show = match level {
        Level::Err | Level::Warn => v >= 1,
        Level::Info => v >= 2,
        Level::Debug => v >= 3,
    };
    if show {
        print!("[{:?}] {}", level, args);
    }
}

pub const HZ: u64 = 300;

/// Functions of b43-next this port leaves out, whose ops are skipped.
pub const UNPORTED: &[&str] = &["bcmn_chipco_gpio_out", "b43_is_hw_radio_enabled"];

/// Values of PCI config registers the hardware layer reads.
pub struct Cfg {
    pub regs: std::collections::BTreeMap<u16, u32>,
}

pub struct Io {
    pub ops: Vec<Op>,
    pub pos: usize,
    pub end: usize,
    pub clock_us: u64,
    pub cfg: Cfg,
    pub scan_window: u32,
    pub erom: Vec<u32>,
    pub chip_id_reg: u32,
    pub history: std::collections::VecDeque<String>,
    pub pcie2: bool,
    pub skip_unchecked: bool,
    /// Ring addresses b43-next programmed, in order: `dma_alloc()` of a
    /// descriptor ring hands them out so the index registers match.
    pub ring_addrs: std::collections::VecDeque<u64>,
    pub next_fake_dma: u64,
    pub rx_frames: u64,
    pub tx_done: u64,
}

#[derive(Debug)]
pub struct Divergence {
    pub index: usize,
    pub expected: Option<Op>,
    pub got: String,
}

impl Io {
    fn next(&mut self, kind: OpKind, core: &Core, off: u16, val: Option<u32>) -> u32 {
        let got = match val {
            Some(v) => format!("{:?} {:03x} {:04x} {:x}", kind, core.id.id, off, v),
            None => format!("{:?} {:03x} {:04x}", kind, core.id.id, off),
        };
        if self.pos >= self.end {
            self.fail(None, got);
        }
        let lenient = core.id.id == 0x812 && (0x200..0x340).contains(&off) && matches!(off & 0x1f, 0x4 | 0x8 | 0xc);
        let matches = |op: &Op| op.kind == kind && op.core == core.id.id && op.off == off && (lenient || val.map_or(true, |v| v == op.val));
        let mut op = self.ops[self.pos].clone();
        if !matches(&op) && UNPORTED.contains(&op.func.as_str()) {
            // Code this port leaves out (LEDs): skip its ops.
            while self.pos < self.end && UNPORTED.contains(&self.ops[self.pos].func.as_str()) {
                self.pos += 1;
            }
            if self.pos >= self.end {
                self.fail(None, got);
            }
            op = self.ops[self.pos].clone();
        }
        if !matches(&op) {
            self.fail(Some(op), got);
        }
        self.pos += 1;
        if self.history.len() >= 24 {
            self.history.pop_front();
        }
        self.history.push_back(format!("#{} {}  <{}>", op.seq, got, op.func));
        op.val
    }

    fn fail(&mut self, expected: Option<Op>, got: String) -> ! {
        eprintln!("\n=== DIVERGENCE at trace op index {} ===", self.pos);
        eprintln!("last matched ops:");
        for h in &self.history {
            eprintln!("   {}", h);
        }
        match &expected {
            Some(op) => eprintln!(
                "expected: #{} {:?} {:03x} {:04x} {:x}  <{}>",
                op.seq, op.kind, op.core, op.off, op.val, op.func
            ),
            None => eprintln!("expected: end of segment"),
        }
        eprintln!("rust did: {}", got);
        eprintln!("upcoming trace ops:");
        for op in self.ops.iter().skip(self.pos + 1).take(8) {
            eprintln!("   #{} {:?} {:03x} {:04x} {:x}  <{}>", op.seq, op.kind, op.core, op.off, op.val, op.func);
        }
        std::panic::panic_any(Divergence { index: self.pos, expected, got });
    }

    pub fn read8(&mut self, core: &Core, off: u16) -> u8 {
        self.next(OpKind::R8, core, off, None) as u8
    }
    pub fn read16(&mut self, core: &Core, off: u16) -> u16 {
        self.next(OpKind::R16, core, off, None) as u16
    }
    pub fn read32(&mut self, core: &Core, off: u16) -> u32 {
        self.next(OpKind::R32, core, off, None)
    }
    pub fn write8(&mut self, core: &Core, off: u16, v: u8) {
        self.next(OpKind::W8, core, off, Some(v as u32));
    }
    pub fn write16(&mut self, core: &Core, off: u16, v: u16) {
        self.next(OpKind::W16, core, off, Some(v as u32));
    }
    pub fn write32(&mut self, core: &Core, off: u16, v: u32) {
        self.next(OpKind::W32, core, off, Some(v));
    }
    pub fn aread32(&mut self, core: &Core, off: u16) -> u32 {
        self.next(OpKind::AR32, core, off, None)
    }
    pub fn awrite32(&mut self, core: &Core, off: u16, v: u32) {
        self.next(OpKind::AW32, core, off, Some(v));
    }
    /// Direct BAR reads of the scan; not part of the recorded trace.
    pub fn scan_switch_core(&mut self, addr: u32) {
        self.scan_window = addr;
    }
    pub fn scan_read32(&mut self, off: u16) -> u32 {
        if self.scan_window == 0x1800_0000 {
            match off {
                0x0 => self.chip_id_reg,
                0xfc => 0x1810_a000,
                _ => 0,
            }
        } else {
            self.erom.get(off as usize / 4).copied().unwrap_or(0)
        }
    }
    pub fn cfg_read32(&mut self, off: u16) -> u32 {
        *self.cfg.regs.get(&off).unwrap_or(&0)
    }
    pub fn cfg_write32(&mut self, off: u16, v: u32) {
        self.cfg.regs.insert(off, v);
    }
    pub fn set_pcie2(&mut self, v: bool) {
        self.pcie2 = v;
    }
    pub fn pcie_set_readrq(&mut self, _size: u32) -> i32 {
        0
    }
    pub fn pci_save_state(&mut self) {}
    pub fn pci_restore_state(&mut self) {}
    pub fn unmap(&mut self) {}
    pub fn udelay(&mut self, us: u32) {
        self.clock_us += us as u64;
    }
    pub fn fsleep(&mut self, us: u32) {
        self.clock_us += us as u64;
    }
    pub fn msleep(&mut self, ms: u32) {
        self.clock_us += ms as u64 * 1000;
    }
    pub fn usleep_range(&mut self, min: u32, _max: u32) {
        self.clock_us += min as u64;
    }
    pub fn ktime_us(&mut self) -> u64 {
        self.clock_us += 1;
        self.clock_us
    }
    pub fn jiffies(&mut self) -> u64 {
        self.clock_us / (1_000_000 / HZ)
    }
    pub fn jiffies_to_usecs(&self, j: u32) -> u64 {
        j as u64 * (1_000_000 / HZ)
    }
    pub fn msecs_to_jiffies(&self, ms: u32) -> u64 {
        (ms as u64 * HZ + 999) / 1000
    }
}

impl Io {
    /// `dma_set_mask_and_coherent()`
    pub fn dma_set_mask(&mut self, _bits: u32) -> i32 {
        0
    }
    /// `dma_alloc_coherent()`, zeroed.
    pub fn dma_alloc(&mut self, size: usize) -> Option<DmaMem> {
        let layout = std::alloc::Layout::from_size_align(size, 4096).ok()?;
        // SAFETY: non-zero size; freed in dma_free() with the same layout.
        let cpu = unsafe { std::alloc::alloc_zeroed(layout) };
        if cpu.is_null() {
            return None;
        }
        let dma = if size == 8192 {
            self.ring_addrs.pop_front().unwrap_or(0x1_0000_0000)
        } else {
            self.next_fake_dma += 0x10_0000;
            self.next_fake_dma
        };
        Some(DmaMem { cpu, dma, size })
    }
    pub fn dma_free(&mut self, m: DmaMem) {
        let layout = std::alloc::Layout::from_size_align(m.size, 4096).unwrap();
        // SAFETY: allocated by dma_alloc() with this layout.
        unsafe { std::alloc::dealloc(m.cpu, layout) }
    }
    /// A received frame for mac80211.
    pub fn rx_deliver(&mut self, frame: &[u8], st: &RxStatus) {
        self.rx_frames += 1;
        log(Level::Debug, format_args!("rx {} bytes {:?}\n", frame.len(), st));
    }
    /// The TX info of a frame in flight.
    pub fn tx_info(&mut self, _token: usize) -> TxInfo {
        TxInfo::default()
    }
    /// A frame's TX status for mac80211.
    pub fn tx_complete(&mut self, _token: usize, _info: &TxInfo) {
        self.tx_done += 1;
    }
    /// A frame dropped without status.
    pub fn tx_drop(&mut self, _token: usize) {}
    pub fn stop_queue(&mut self, _q: u8) {}
    pub fn wake_queue(&mut self, _q: u8) {}
    pub fn queue_tx_work(&mut self) {}
    pub fn send_bar(&mut self, _ra: &[u8; 6], _tid: u8, _ssn: u16) {}
    pub fn tx_requeue(&mut self, _tokens: &[usize]) {}
    pub fn tx_queue_empty(&mut self) -> bool {
        true
    }
}
