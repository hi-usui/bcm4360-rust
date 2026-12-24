// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `dma.c` for the 64-bit engine of the AC core.
//!
//! The rings follow the C driver's uncached layout (`ring->rx_coh`): RX
//! buffers live in coherent chunks and each frame is copied out, TX headers
//! live in one coherent block per ring (`txhdr_cache`), and the frame body
//! is copied into a coherent bounce slot, so the hardware layer never maps
//! kernel memory. A frame is identified to the platform by an opaque
//! `token` (the Linux glue passes the `sk_buff` pointer).

use super::*;
use core::sync::atomic::{fence, Ordering};

pub const B43_TXRING_SLOTS: i32 = 256;
pub const B43_RXRING_SLOTS: i32 = 256;
/// Slots per frame: the TX header, then the frame.
const TX_SLOTS_MIN: i32 = 2;
const TX_SLOTS_MAX: i32 = 1 + B43_TX_MAX_FRAGS as i32;
const B43_RX_CHUNK: usize = 16 * 1024;
const B43_DMA_CACHE_ALIGN: u32 = 64;
const B43_RX_POISON_LEN: usize = 6 + 2;
pub const B43_DMA_RX_MIN_FRAME_LEN: u16 = 6 + 2 + 2 + 6 + 4;
const B43_DMA_RESET_POLL_US: u32 = 100;
const B43_DMA_RESET_TIMEOUT_US: u64 = 10_000;
/// Bytes of a TX bounce slot: the longest MPDU mac80211 sends without
/// A-MSDU aggregation, rounded up.
pub const B43_TX_BOUNCE_LEN: usize = 2560;
const B43_TX_BOUNCE_PER_CHUNK: usize = B43_RX_CHUNK / B43_TX_BOUNCE_LEN;
pub const B43_DMA_MAX_CHUNKS: usize = 64;
/// `B43_DMA_PTR_POISON`
pub const B43_DMA_PTR_POISON: usize = usize::MAX;
const SSBN_DMA_TRANSLATION_MASK: u32 = 0xC000_0000;
const DESC_SIZE: usize = 16;

/// Ring indices in `Dma::ring`.
pub const RING_AC_BK: usize = 0;
pub const RING_AC_BE: usize = 1;
pub const RING_AC_VI: usize = 2;
pub const RING_AC_VO: usize = 3;
pub const RING_MCAST: usize = 4;
pub const RING_RX: usize = 5;

/// Coherent DMA memory from the platform (`dma_alloc_coherent()`): `cpu`
/// is its kernel address, `dma` its bus address. All-zero is "none".
#[derive(Clone, Copy, Debug)]
pub struct DmaMem {
    pub cpu: *mut u8,
    pub dma: u64,
    pub size: usize,
}

impl DmaMem {
    pub const NONE: DmaMem = DmaMem { cpu: core::ptr::null_mut(), dma: 0, size: 0 };

    pub fn is_none(&self) -> bool {
        self.cpu.is_null()
    }
    fn check(&self, off: usize, len: usize) {
        assert!(!self.cpu.is_null() && off + len <= self.size);
    }
    pub fn read16(&self, off: usize) -> u16 {
        self.check(off, 2);
        // SAFETY: in bounds of a live coherent allocation (checked above).
        let b = unsafe { core::ptr::read_volatile(self.cpu.add(off).cast::<[u8; 2]>()) };
        u16::from_le_bytes(b)
    }
    pub fn write32(&self, off: usize, v: u32) {
        self.check(off, 4);
        // SAFETY: in bounds of a live coherent allocation (checked above).
        unsafe { core::ptr::write_volatile(self.cpu.add(off).cast::<[u8; 4]>(), v.to_le_bytes()) }
    }
    pub fn read8(&self, off: usize) -> u8 {
        self.check(off, 1);
        // SAFETY: in bounds of a live coherent allocation (checked above).
        unsafe { core::ptr::read_volatile(self.cpu.add(off)) }
    }
    /// The bytes at `off`. The device may write them concurrently only
    /// where the protocol says it does not (a buffer it handed back).
    pub fn bytes(&self, off: usize, len: usize) -> &[u8] {
        self.check(off, len);
        // SAFETY: in bounds; see above for the device's side.
        unsafe { core::slice::from_raw_parts(self.cpu.add(off), len) }
    }
    pub fn bytes_mut(&mut self, off: usize, len: usize) -> &mut [u8] {
        self.check(off, len);
        // SAFETY: in bounds; the CPU owns a buffer it fills for the device.
        unsafe { core::slice::from_raw_parts_mut(self.cpu.add(off), len) }
    }
}

/// `struct b43_dmadesc_meta`
#[derive(Clone, Copy, Debug)]
pub struct DmaMeta {
    /// The frame's token on its last slot, 0 elsewhere, or
    /// `B43_DMA_PTR_POISON` once its status is in.
    pub skb: usize,
    pub dmaaddr: u64,
    pub len: u16,
    pub is_last_fragment: bool,
}

impl DmaMeta {
    const ZERO: DmaMeta = DmaMeta { skb: 0, dmaaddr: 0, len: 0, is_last_fragment: false };
}

/// `struct b43_ac_tx_epoch`
#[derive(Clone, Copy, Debug, Default)]
pub struct AcTxEpoch {
    pub value: u8,
    pub ampdu: bool,
    pub pending: bool,
    pub addr: [u8; 6],
    pub tid: u8,
    pub next_seq: u16,
    pub phy_ctl: [u16; 3],
    pub plcp: [u8; 5],
    pub cipher_bss: u8,
    pub key_idx: u8,
    pub mpdu_max: u8,
    pub mpdu_max_fb: u8,
    pub ba_win: u8,
    pub max_agg_len: u8,
    pub ampdu_dur: u16,
    pub chanspec: u16,
}

/// `struct b43_dmaring`
pub struct DmaRing {
    pub present: bool,
    pub tx: bool,
    pub index: i32,
    pub r#type: Dmatype,
    pub mmio_base: u16,
    pub nr_slots: i32,
    pub used_slots: i32,
    pub max_used_slots: i32,
    pub current_slot: i32,
    pub stopped: bool,
    pub queue_prio: u8,
    pub index_base: u32,
    pub rx_buffersize: u32,
    pub frameoffset: u32,
    pub rx_stride: u32,
    pub rx_per_chunk: u32,
    pub rx_chunks: u32,
    pub restart_queued: bool,
    /// Descriptor ring (`descbase`/`dmabase`).
    pub desc: DmaMem,
    /// `txhdr_cache`/`txhdr_dma`
    pub txhdr: DmaMem,
    /// RX: `rx_coh` chunks. TX: chunks of frame bounce slots.
    pub chunk: [DmaMem; B43_DMA_MAX_CHUNKS],
    pub nchunks: u32,
    pub meta: [DmaMeta; B43_TXRING_SLOTS as usize],
    pub ac_epoch: AcTxEpoch,
    /// The last A-MPDU status's cookie and block ack start, and the slot
    /// its MPDUs ended before (-1 until they are all in).
    pub txst_last_cookie: u16,
    pub txst_last_ba_ssn: u16,
    pub txst_last_next: i32,
    /// Not in b43-next: the slots freed by TX statuses, and the count and
    /// ticks the TX watchdog last saw (`b43_dma_tx_watchdog()`).
    pub tx_freed: u32,
    pub wd_freed: u32,
    pub wd_ticks: u8,
}

impl DmaRing {
    pub const EMPTY: DmaRing = DmaRing {
        present: false,
        tx: false,
        index: 0,
        r#type: 0,
        mmio_base: 0,
        nr_slots: 0,
        used_slots: 0,
        max_used_slots: 0,
        current_slot: 0,
        stopped: false,
        queue_prio: 0,
        index_base: 0,
        rx_buffersize: 0,
        frameoffset: 0,
        rx_stride: 0,
        rx_per_chunk: 0,
        rx_chunks: 0,
        restart_queued: false,
        desc: DmaMem::NONE,
        txhdr: DmaMem::NONE,
        chunk: [DmaMem::NONE; B43_DMA_MAX_CHUNKS],
        nchunks: 0,
        meta: [DmaMeta::ZERO; B43_TXRING_SLOTS as usize],
        ac_epoch: AcTxEpoch {
            value: 0,
            ampdu: false,
            pending: false,
            addr: [0; 6],
            tid: 0,
            next_seq: 0,
            phy_ctl: [0; 3],
            plcp: [0; 5],
            cipher_bss: 0,
            key_idx: 0,
            mpdu_max: 0,
            mpdu_max_fb: 0,
            ba_win: 0,
            max_agg_len: 0,
            ampdu_dur: 0,
            chanspec: 0,
        },
        txst_last_cookie: 0,
        txst_last_ba_ssn: 0,
        txst_last_next: 0,
        tx_freed: 0,
        wd_freed: 0,
        wd_ticks: 0,
    };
}

/// `struct b43_dma`
pub struct Dma {
    pub ring: [DmaRing; 6],
    pub translation: u32,
    pub translation_in_low: bool,
    pub parity: bool,
    pub index_is_addr: bool,
}

impl Dma {
    pub const EMPTY: Dma = Dma {
        ring: [DmaRing::EMPTY, DmaRing::EMPTY, DmaRing::EMPTY, DmaRing::EMPTY, DmaRing::EMPTY, DmaRing::EMPTY],
        translation: 0,
        translation_in_low: false,
        parity: false,
        index_is_addr: false,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddrType {
    Low,
    High,
    Ext,
}

/// C: dma.c:54
fn b43_dma_address(dma: &Dma, dmaaddr: u64, addrtype: AddrType) -> u32 {
    let lo = dmaaddr as u32;
    let hi = (dmaaddr >> 32) as u32;
    match addrtype {
        AddrType::Low => {
            let mut addr = lo;
            if dma.translation_in_low {
                addr &= !SSBN_DMA_TRANSLATION_MASK;
                addr |= dma.translation;
            }
            addr
        }
        AddrType::High => {
            let mut addr = hi;
            if !dma.translation_in_low {
                addr &= !SSBN_DMA_TRANSLATION_MASK;
                addr |= dma.translation;
            }
            addr
        }
        AddrType::Ext => {
            let addr = if dma.translation_in_low { lo } else { hi };
            field_get(SSBN_DMA_TRANSLATION_MASK, addr)
        }
    }
}

fn b43_dma_read(dev: &mut Dev, r: usize, off: u32) -> u32 {
    let base = dev.dma.ring[r].mmio_base;
    b43_read32(dev, base + off as u16)
}

fn b43_dma_write(dev: &mut Dev, r: usize, off: u32, v: u32) {
    let base = dev.dma.ring[r].mmio_base;
    b43_write32(dev, base + off as u16, v)
}

/// C: dma.c:192
fn op64_fill_descriptor(dev: &mut Dev, r: usize, slot: i32, dmaaddr: u64, bufsize: u16, start: bool, end: bool, irq: bool) {
    let ring = &dev.dma.ring[r];
    warn_on(!(slot >= 0 && slot < ring.nr_slots));
    let addrlo = b43_dma_address(&dev.dma, dmaaddr, AddrType::Low);
    let addrhi = b43_dma_address(&dev.dma, dmaaddr, AddrType::High);
    let addrext = b43_dma_address(&dev.dma, dmaaddr, AddrType::Ext);
    let mut ctl0 = 0u32;
    let mut ctl1 = 0u32;
    if slot == ring.nr_slots - 1 {
        ctl0 |= B43_DMA64_DCTL0_DTABLEEND;
    }
    if start {
        ctl0 |= B43_DMA64_DCTL0_FRAMESTART;
    }
    if end {
        ctl0 |= B43_DMA64_DCTL0_FRAMEEND;
    }
    if irq {
        ctl0 |= B43_DMA64_DCTL0_IRQ;
    }
    ctl1 |= bufsize as u32 & B43_DMA64_DCTL1_BYTECNT;
    ctl1 |= field_prep(B43_DMA64_DCTL1_ADDREXT_MASK, addrext);
    let d = &ring.desc;
    let o = slot as usize * DESC_SIZE;
    d.write32(o, ctl0);
    d.write32(o + 4, ctl1);
    d.write32(o + 8, addrlo);
    d.write32(o + 12, addrhi);
}

/// C: dma.c:232
fn op64_slot_index(ring: &DmaRing, slot: i32) -> u32 {
    ring.index_base.wrapping_add((slot as usize * DESC_SIZE) as u32)
}

/// C: dma.c:237
fn op64_poke_tx(dev: &mut Dev, r: usize, slot: i32) {
    let v = op64_slot_index(&dev.dma.ring[r], slot);
    b43_dma_write(dev, r, B43_DMA64_TXINDEX, v)
}

/// C: dma.c:254
fn op64_get_current_rxslot(dev: &mut Dev, r: usize) -> i32 {
    let mut val = b43_dma_read(dev, r, B43_DMA64_RXSTATUS);
    val = val.wrapping_sub(dev.dma.ring[r].index_base) & B43_DMA64_RXSTATDPTR;
    (val as usize / DESC_SIZE) as i32
}

/// C: dma.c:264
fn op64_set_current_rxslot(dev: &mut Dev, r: usize, slot: i32) {
    let v = op64_slot_index(&dev.dma.ring[r], slot);
    b43_dma_write(dev, r, B43_DMA64_RXINDEX, v)
}

/// C: dma.c:279
fn free_slots(ring: &DmaRing) -> i32 {
    ring.nr_slots - ring.used_slots
}

/// C: dma.c:284
fn next_slot(ring: &DmaRing, slot: i32) -> i32 {
    warn_on(!(slot >= -1 && slot <= ring.nr_slots - 1));
    if slot == ring.nr_slots - 1 {
        0
    } else {
        slot + 1
    }
}

/// C: dma.c:292
fn prev_slot(ring: &DmaRing, slot: i32) -> i32 {
    warn_on(!(slot >= 0 && slot <= ring.nr_slots - 1));
    if slot == 0 {
        ring.nr_slots - 1
    } else {
        slot - 1
    }
}

/// C: dma.c:306
fn b43_dma_rx_give(dev: &mut Dev, r: usize, slot: i32) {
    let p = prev_slot(&dev.dma.ring[r], slot);
    op64_set_current_rxslot(dev, r, p)
}

/// C: dma.c:312
fn update_max_used_slots(ring: &mut DmaRing, current_used_slots: i32) {
    if current_used_slots > ring.max_used_slots {
        ring.max_used_slots = current_used_slots;
    }
}

/// C: dma.c:333
fn request_slot(ring: &mut DmaRing) -> i32 {
    warn_on(!ring.tx);
    warn_on(ring.stopped);
    warn_on(free_slots(ring) == 0);
    let slot = next_slot(ring, ring.current_slot);
    ring.current_slot = slot;
    ring.used_slots += 1;
    let u = ring.used_slots;
    update_max_used_slots(ring, u);
    slot
}

/// C: dma.c:350
pub fn b43_dmacontroller_base(type_: Dmatype, controller_idx: i32) -> u16 {
    const MAP64: [u16; 6] = [
        B43_MMIO_DMA64_BASE0,
        B43_MMIO_DMA64_BASE1,
        B43_MMIO_DMA64_BASE2,
        B43_MMIO_DMA64_BASE3,
        B43_MMIO_DMA64_BASE4,
        B43_MMIO_DMA64_BASE5,
    ];
    const MAP32: [u16; 6] = [
        B43_MMIO_DMA32_BASE0,
        B43_MMIO_DMA32_BASE1,
        B43_MMIO_DMA32_BASE2,
        B43_MMIO_DMA32_BASE3,
        B43_MMIO_DMA32_BASE4,
        B43_MMIO_DMA32_BASE5,
    ];
    if type_ == B43_DMA_64BIT {
        return MAP64[controller_idx as usize];
    }
    MAP32[controller_idx as usize]
}

/// C: dma.c:472
fn b43_rx_slot(ring: &DmaRing, slot: i32) -> (usize, usize) {
    let s = slot as u32;
    ((s / ring.rx_per_chunk) as usize, (s % ring.rx_per_chunk * ring.rx_stride) as usize)
}

/// C: dma.c:478
fn b43_rx_slot_dma(ring: &DmaRing, slot: i32) -> u64 {
    let (c, o) = b43_rx_slot(ring, slot);
    ring.chunk[c].dma + o as u64
}

/// C: dma.c:546
pub fn b43_dma_rx_disabled(value: u32, type_: Dmatype) -> bool {
    if type_ == B43_DMA_64BIT {
        return (value & B43_DMA64_RXSTAT) == B43_DMA64_RXSTAT_DISABLED;
    }
    (value & B43_DMA32_RXSTATE) == B43_DMA32_RXSTAT_DISABLED
}

/// C: dma.c:553
pub fn b43_dma_tx_disabled(value: u32, type_: Dmatype) -> bool {
    if type_ == B43_DMA_64BIT {
        return (value & B43_DMA64_TXSTAT) == B43_DMA64_TXSTAT_DISABLED;
    }
    (value & B43_DMA32_TXSTATE) == B43_DMA32_TXSTAT_DISABLED
}

/// C: dma.c:560
pub fn b43_dma_tx_quiesced(value: u32, type_: Dmatype) -> bool {
    if type_ == B43_DMA_64BIT {
        let v = value & B43_DMA64_TXSTAT;
        return v == B43_DMA64_TXSTAT_DISABLED || v == B43_DMA64_TXSTAT_IDLEWAIT || v == B43_DMA64_TXSTAT_STOPPED;
    }
    let v = value & B43_DMA32_TXSTATE;
    v == B43_DMA32_TXSTAT_DISABLED || v == B43_DMA32_TXSTAT_IDLEWAIT || v == B43_DMA32_TXSTAT_STOPPED
}

/// `read_poll_timeout(b43_read32, value, cond(value), B43_DMA_RESET_POLL_US,
/// B43_DMA_RESET_TIMEOUT_US, false, dev, reg)`: true when `cond` held.
fn dma_poll(dev: &mut Dev, reg: u16, type_: Dmatype, cond: fn(u32, Dmatype) -> bool) -> bool {
    let timeout = ktime_us(dev) + B43_DMA_RESET_TIMEOUT_US;
    loop {
        let v = b43_read32(dev, reg);
        if cond(v, type_) {
            return true;
        }
        if ktime_us(dev) > timeout {
            let v = b43_read32(dev, reg);
            return cond(v, type_);
        }
        usleep_range(dev, (B43_DMA_RESET_POLL_US >> 2) + 1, B43_DMA_RESET_POLL_US);
    }
}

/// C: dma.c:575
pub fn b43_dmacontroller_rx_reset(dev: &mut Dev, mmio_base: u16, type_: Dmatype) -> i32 {
    let ctl = if type_ == B43_DMA_64BIT { B43_DMA64_RXCTL } else { B43_DMA32_RXCTL } as u16;
    let stat = if type_ == B43_DMA_64BIT { B43_DMA64_RXSTATUS } else { B43_DMA32_RXSTATUS } as u16;
    b43_write32(dev, mmio_base + ctl, 0);
    if !dma_poll(dev, mmio_base + stat, type_, b43_dma_rx_disabled) {
        // Not in b43-next: the engine's state, for what holds it.
        let (s0, s1) = (b43_read32(dev, mmio_base + stat), b43_read32(dev, mmio_base + stat + 4));
        hw_err!("DMA RX reset timed out (status 0x{:08x} 0x{:08x})\n", s0, s1);
        return -ENODEV;
    }
    0
}

/// C: dma.c:598
pub fn b43_dmacontroller_tx_reset(dev: &mut Dev, mmio_base: u16, type_: Dmatype) -> i32 {
    let ctl = if type_ == B43_DMA_64BIT { B43_DMA64_TXCTL } else { B43_DMA32_TXCTL } as u16;
    let stat = if type_ == B43_DMA_64BIT { B43_DMA64_TXSTATUS } else { B43_DMA32_TXSTATUS } as u16;
    dma_poll(dev, mmio_base + stat, type_, b43_dma_tx_quiesced);
    b43_write32(dev, mmio_base + ctl, 0);
    if !dma_poll(dev, mmio_base + stat, type_, b43_dma_tx_disabled) {
        // Not in b43-next: the engine's state, for what holds it.
        let (s0, s1) = (b43_read32(dev, mmio_base + stat), b43_read32(dev, mmio_base + stat + 4));
        hw_err!("DMA TX reset timed out (status 0x{:08x} 0x{:08x})\n", s0, s1);
        return -ENODEV;
    }
    fsleep(dev, 1000);
    0
}

/// C: dma.c:663
fn b43_rx_buf_is_poisoned(ring: &DmaRing, c: usize, o: usize) -> bool {
    let f = o + ring.frameoffset as usize;
    ring.chunk[c].bytes(f, B43_RX_POISON_LEN).iter().all(|&b| b == 0xFF)
}

/// C: dma.c:674
fn b43_poison_rx_buf(ring: &mut DmaRing, c: usize, o: usize) {
    warn_on(ring.rx_buffersize < ring.frameoffset + B43_RX_POISON_LEN as u32);
    let fo = ring.frameoffset as usize;
    let b = ring.chunk[c].bytes_mut(o, fo + B43_RX_POISON_LEN);
    // rxhdr->frame_len = 0
    b[0] = 0;
    b[1] = 0;
    for x in &mut b[fo..] {
        *x = 0xFF;
    }
}

/// C: dma.c:793 (the `rx_coh` branch)
fn setup_rx_descbuffer(dev: &mut Dev, r: usize, slot: i32) {
    let ring = &mut dev.dma.ring[r];
    warn_on(ring.tx);
    let (c, o) = b43_rx_slot(ring, slot);
    b43_poison_rx_buf(ring, c, o);
    let dmaaddr = b43_rx_slot_dma(ring, slot);
    ring.meta[slot as usize].skb = 0;
    ring.meta[slot as usize].dmaaddr = dmaaddr;
    let size = ring.rx_buffersize as u16;
    op64_fill_descriptor(dev, r, slot, dmaaddr, size, false, false, false);
}

/// C: dma.c:855
fn alloc_initial_descbuffers(dev: &mut Dev, r: usize) -> i32 {
    let n = dev.dma.ring[r].nr_slots;
    for i in 0..n {
        setup_rx_descbuffer(dev, r, i);
    }
    fence(Ordering::SeqCst);
    dev.dma.ring[r].used_slots = n;
    0
}

/// C: dma.c:893
fn dmacontroller_setup(dev: &mut Dev, r: usize) -> i32 {
    let parity = dev.dma.parity;
    let ringbase = dev.dma.ring[r].desc.dma;
    let addrext = b43_dma_address(&dev.dma, ringbase, AddrType::Ext);
    let addrlo = b43_dma_address(&dev.dma, ringbase, AddrType::Low);
    let addrhi = b43_dma_address(&dev.dma, ringbase, AddrType::High);
    let index_is_addr = dev.dma.index_is_addr;
    warn_on(dev.dma.ring[r].r#type != B43_DMA_64BIT);
    if dev.dma.ring[r].tx {
        dev.dma.ring[r].index_base = if index_is_addr { addrlo } else { 0 };
        let mut value = field_prep(B43_DMA64_TXADDREXT_MASK, addrext);
        let mut enable = B43_DMA64_TXENABLE;
        if !parity {
            enable |= B43_DMA64_TXPARITYDISABLE;
        }
        if dev.core_rev >= 40 {
            enable |= B43_DMA64_TXMR_2 | B43_DMA64_TXBURST_128 | B43_DMA64_TXPREFETCH_16 | B43_DMA64_TXPREFETCH_THRESH_8;
        }
        if index_is_addr {
            value |= b43_dma_read(dev, r, B43_DMA64_TXCTL) & B43_DMA64_TXCTL_KEEP;
            b43_dma_write(dev, r, B43_DMA64_TXCTL, value);
            b43_dma_write(dev, r, B43_DMA64_TXRINGLO, addrlo);
            b43_dma_write(dev, r, B43_DMA64_TXRINGHI, addrhi);
            b43_dma_write(dev, r, B43_DMA64_TXCTL, value | enable);
        } else {
            b43_dma_write(dev, r, B43_DMA64_TXCTL, value | enable);
            b43_dma_write(dev, r, B43_DMA64_TXRINGLO, addrlo);
            b43_dma_write(dev, r, B43_DMA64_TXRINGHI, addrhi);
        }
    } else {
        let err = alloc_initial_descbuffers(dev, r);
        if err != 0 {
            return err;
        }
        dev.dma.ring[r].index_base = if index_is_addr { addrlo } else { 0 };
        let mut value = field_prep(B43_DMA64_RXFROFF_MASK, dev.dma.ring[r].frameoffset);
        value |= B43_DMA64_RXENABLE;
        value |= field_prep(B43_DMA64_RXADDREXT_MASK, addrext);
        if !parity {
            value |= B43_DMA64_RXPARITYDISABLE;
        }
        if dev.core_rev >= 40 {
            value |= B43_DMA64_RXBURST_128 | B43_DMA64_RXPREFETCH_8;
        }
        if index_is_addr {
            value |= b43_dma_read(dev, r, B43_DMA64_RXCTL) & B43_DMA64_RXCTL_KEEP;
            b43_dma_write(dev, r, B43_DMA64_RXRINGLO, addrlo);
            b43_dma_write(dev, r, B43_DMA64_RXRINGHI, addrhi);
            b43_dma_write(dev, r, B43_DMA64_RXCTL, value);
        } else {
            b43_dma_write(dev, r, B43_DMA64_RXCTL, value);
            b43_dma_write(dev, r, B43_DMA64_RXRINGLO, addrlo);
            b43_dma_write(dev, r, B43_DMA64_RXRINGHI, addrhi);
        }
        let cur = dev.dma.ring[r].current_slot;
        b43_dma_rx_give(dev, r, cur);
    }
    0
}

/// C: dma.c:1026
fn dmacontroller_cleanup(dev: &mut Dev, r: usize) {
    let (base, ty) = (dev.dma.ring[r].mmio_base, dev.dma.ring[r].r#type);
    if dev.dma.ring[r].tx {
        b43_dmacontroller_tx_reset(dev, base, ty);
        b43_dma_write(dev, r, B43_DMA64_TXRINGLO, 0);
        b43_dma_write(dev, r, B43_DMA64_TXRINGHI, 0);
    } else {
        b43_dmacontroller_rx_reset(dev, base, ty);
        b43_dma_write(dev, r, B43_DMA64_RXRINGLO, 0);
        b43_dma_write(dev, r, B43_DMA64_RXRINGHI, 0);
    }
}

/// C: dma.c:1047. Frames still on a TX ring are dropped.
fn free_all_descbuffers(dev: &mut Dev, r: usize) {
    if dev.dma.ring[r].used_slots == 0 || !dev.dma.ring[r].tx {
        return;
    }
    for i in 0..dev.dma.ring[r].nr_slots as usize {
        let skb = dev.dma.ring[r].meta[i].skb;
        dev.dma.ring[r].meta[i] = DmaMeta::ZERO;
        if skb != 0 && skb != B43_DMA_PTR_POISON {
            dev.bus.io.tx_drop(skb);
        }
    }
}

/// C: dma.c:1073
pub fn b43_engine_type(dev: &mut Dev) -> Dmatype {
    let tmp = aread32(dev, BCMN_IOST);
    if tmp & BCMN_IOST_DMA64 != 0 {
        return B43_DMA_64BIT;
    }
    let mmio_base = b43_dmacontroller_base(0, 0);
    b43_write32(dev, mmio_base + B43_DMA32_TXCTL as u16, B43_DMA32_TXADDREXT_MASK);
    let tmp = b43_read32(dev, mmio_base + B43_DMA32_TXCTL as u16);
    if tmp & B43_DMA32_TXADDREXT_MASK != 0 {
        return B43_DMA_32BIT;
    }
    B43_DMA_30BIT
}

fn dma_free_mem(dev: &mut Dev, m: DmaMem) {
    if !m.is_none() {
        dev.bus.io.dma_free(m);
    }
}

/// Frees a ring's memory (`free_ringmemory()`, `b43_dma_free_uncached()`).
fn free_ring_memory(dev: &mut Dev, r: usize) {
    let desc = core::mem::replace(&mut dev.dma.ring[r].desc, DmaMem::NONE);
    dma_free_mem(dev, desc);
    let txhdr = core::mem::replace(&mut dev.dma.ring[r].txhdr, DmaMem::NONE);
    dma_free_mem(dev, txhdr);
    for i in 0..B43_DMA_MAX_CHUNKS {
        let c = core::mem::replace(&mut dev.dma.ring[r].chunk[i], DmaMem::NONE);
        dma_free_mem(dev, c);
    }
    dev.dma.ring[r].nchunks = 0;
}

fn alloc_chunks(dev: &mut Dev, r: usize, n: usize) -> bool {
    for i in 0..n {
        match dev.bus.io.dma_alloc(B43_RX_CHUNK) {
            Some(m) => dev.dma.ring[r].chunk[i] = m,
            None => return false,
        }
    }
    dev.dma.ring[r].nchunks = n as u32;
    true
}

/// C: dma.c:1170
fn b43_setup_dmaring(dev: &mut Dev, r: usize, controller_index: i32, for_tx: bool, type_: Dmatype) -> bool {
    let nr_slots = if for_tx { B43_TXRING_SLOTS } else { B43_RXRING_SLOTS };
    {
        let ring = &mut dev.dma.ring[r];
        *ring = DmaRing::EMPTY;
        ring.nr_slots = nr_slots;
        for m in ring.meta.iter_mut() {
            m.skb = B43_DMA_PTR_POISON;
        }
        ring.r#type = type_;
        ring.mmio_base = b43_dmacontroller_base(type_, controller_index);
        ring.index = controller_index;
        if for_tx {
            ring.tx = true;
            ring.current_slot = -1;
        } else if controller_index == 0 {
            ring.rx_buffersize = dev.fw_layout.hdr.rx_buffersize as u32;
            ring.frameoffset = dev.fw_layout.hdr.rx_frame_offset as u32;
        } else {
            warn_on(true);
        }
    }
    let ok = if for_tx {
        let hdrs = (nr_slots / TX_SLOTS_MIN) as usize * b43_txhdr_size(dev);
        match dev.bus.io.dma_alloc(hdrs) {
            Some(m) => dev.dma.ring[r].txhdr = m,
            None => return false,
        }
        let frames = (nr_slots / TX_SLOTS_MIN) as usize;
        alloc_chunks(dev, r, div_round_up(frames as u32, B43_TX_BOUNCE_PER_CHUNK as u32) as usize)
    } else {
        // b43_rx_alloc_uncached()
        let ring = &mut dev.dma.ring[r];
        ring.rx_stride = (ring.rx_buffersize + B43_DMA_CACHE_ALIGN - 1) & !(B43_DMA_CACHE_ALIGN - 1);
        ring.rx_per_chunk = B43_RX_CHUNK as u32 / ring.rx_stride;
        ring.rx_chunks = div_round_up(nr_slots as u32, ring.rx_per_chunk);
        let n = ring.rx_chunks as usize;
        n <= B43_DMA_MAX_CHUNKS && alloc_chunks(dev, r, n)
    };
    if !ok {
        free_ring_memory(dev, r);
        return false;
    }
    // alloc_ringmemory()
    match dev.bus.io.dma_alloc(B43_DMA64_RINGMEMSIZE as usize) {
        Some(m) => dev.dma.ring[r].desc = m,
        None => {
            free_ring_memory(dev, r);
            return false;
        }
    }
    if dmacontroller_setup(dev, r) != 0 {
        free_ring_memory(dev, r);
        return false;
    }
    dev.dma.ring[r].present = true;
    true
}

/// C: dma.c:1308
fn b43_destroy_dmaring(dev: &mut Dev, r: usize) {
    if !dev.dma.ring[r].present {
        return;
    }
    dmacontroller_cleanup(dev, r);
    free_all_descbuffers(dev, r);
    free_ring_memory(dev, r);
    dev.dma.ring[r].present = false;
}

/// C: dma.c:1359
pub fn b43_dma_free(dev: &mut Dev) {
    b43_destroy_dmaring(dev, RING_RX);
    b43_destroy_dmaring(dev, RING_AC_BK);
    b43_destroy_dmaring(dev, RING_AC_BE);
    b43_destroy_dmaring(dev, RING_AC_VI);
    b43_destroy_dmaring(dev, RING_AC_VO);
    b43_destroy_dmaring(dev, RING_MCAST);
}

/// C: dma.c:1378
fn b43_dma_translation_in_low_word(_dev: &mut Dev, type_: Dmatype) -> bool {
    type_ != B43_DMA_64BIT
}

/// C: dma.c:1402
pub fn b43_dma64_index_is_addr(dev: &mut Dev) -> bool {
    let ringlo = b43_dmacontroller_base(B43_DMA_64BIT, 0) + B43_DMA64_TXRINGLO as u16;
    b43_write32(dev, ringlo, 0xffff_ffff);
    let mask = b43_read32(dev, ringlo);
    b43_write32(dev, ringlo, 0);
    hw_dbg!("DMA64 ring address mask 0x{:08x}\n", mask);
    mask & 0xff0 != 0
}

/// C: dma.c:1416
pub fn b43_dma_init(dev: &mut Dev) -> i32 {
    let type_ = b43_engine_type(dev);
    let err = dev.bus.io.dma_set_mask(type_);
    if err != 0 {
        hw_err!("The machine/kernel does not support the required {}-bit DMA mask\n", type_);
        return err;
    }
    let core = dev.core;
    dev.dma.translation = dev.bus.core_dma_translation(core);
    dev.dma.translation_in_low = b43_dma_translation_in_low_word(dev, type_);
    dev.dma.parity = false;
    dev.dma.index_is_addr = type_ == B43_DMA_64BIT && b43_dma64_index_is_addr(dev);

    let setup: [(usize, i32, bool); 6] = [
        (RING_AC_BK, 0, true),
        (RING_AC_BE, 1, true),
        (RING_AC_VI, 2, true),
        (RING_AC_VO, 3, true),
        (RING_MCAST, 4, true),
        (RING_RX, 0, false),
    ];
    for (i, &(r, idx, tx)) in setup.iter().enumerate() {
        if !b43_setup_dmaring(dev, r, idx, tx, type_) {
            for &(r2, _, _) in setup[..i].iter().rev() {
                b43_destroy_dmaring(dev, r2);
            }
            return -ENOMEM;
        }
    }
    hw_dbg!("{}-bit DMA initialized\n", type_);
    0
}

/// C: dma.c:1504
fn generate_cookie(ring: &DmaRing, slot: i32) -> u16 {
    warn_on(slot & !0x0FFF != 0);
    (((ring.index as u16) + 1) << 12) | slot as u16
}

/// C: dma.c:1525
fn parse_cookie(dev: &mut Dev, cookie: u16) -> Option<(usize, i32)> {
    let r = match cookie & 0xF000 {
        0x1000 => RING_AC_BK,
        0x2000 => RING_AC_BE,
        0x3000 => RING_AC_VI,
        0x4000 => RING_AC_VO,
        0x5000 => RING_MCAST,
        _ => {
            hw_warn!("TX-status contains invalid cookie: 0x{:04X}\n", cookie);
            return None;
        }
    };
    let slot = (cookie & 0x0FFF) as i32;
    if !dev.dma.ring[r].present || slot >= dev.dma.ring[r].nr_slots {
        hw_warn!("TX-status contains invalid cookie: 0x{:04X}\n", cookie);
        return None;
    }
    Some((r, slot))
}

/// C: dma.c:1696
pub fn b43_dma_ac_epoch_invalidate(dev: &mut Dev) {
    if !dev.fw_layout.hdr.tx_epoch {
        return;
    }
    for r in [RING_AC_BK, RING_AC_BE, RING_AC_VI, RING_AC_VO] {
        if dev.dma.ring[r].present {
            dev.dma.ring[r].ac_epoch.pending = true;
        }
    }
}

/// C: dma.c:1720
pub fn b43_dma_ac_epoch_prepare(prev: &AcTxEpoch, frame: &[u8], info: &TxInfo, txh: &mut TxhdrAc) -> AcTxEpoch {
    let r = txh.rate[0];
    let mut next = *prev;
    let fc = le16(frame, 0);
    let ft = (r.phy_ctl[0] as u32 & B43_TXH_PHY_ENC) as u8;
    let tid = if ieee80211_is_data_qos(fc) { ieee80211_get_tid(frame) } else { 0 };
    next.ampdu = txh.mac_ctl_lo & B43_TXH_AC_MAC_AMPDU as u16 != 0;
    let change;
    if !next.ampdu {
        change = prev.pending || prev.ampdu;
    } else {
        let seq = le16(frame, 22) >> 4;
        let addr1 = &frame[4..10];
        change = prev.pending
            || !prev.ampdu
            || txh.mac_ctl_lo & B43_TXH_AC_MAC_ASEQ as u16 != 0
            || info.flags & IEEE80211_TX_CTL_RATE_CTRL_PROBE != 0
            || addr1 != prev.addr
            || tid != prev.tid
            || seq != prev.next_seq
            || r.phy_ctl != prev.phy_ctl
            || r.plcp.raw[0] != prev.plcp[0]
            || r.plcp.raw[3] != prev.plcp[3]
            || (ft as u32 == B43_TXH_PHY_ENC_VHT
                && (r.plcp.raw[1] != prev.plcp[1] || r.plcp.raw[2] != prev.plcp[2] || r.plcp.raw[4] != prev.plcp[4]))
            || txh.cipher_bss != prev.cipher_bss
            || txh.key_idx != prev.key_idx
            || txh.chanspec != prev.chanspec
            || txh.ampdu_dur != prev.ampdu_dur
            || txh.mpdu_max != prev.mpdu_max
            || txh.mpdu_max_fb != prev.mpdu_max_fb
            || txh.ba_win != prev.ba_win
            || txh.max_agg_len != prev.max_agg_len;
        next.addr.copy_from_slice(addr1);
        next.tid = tid;
        next.next_seq = (seq + 1) & (0xfff0 >> 4);
        next.phy_ctl = r.phy_ctl;
        next.plcp.copy_from_slice(&r.plcp.raw[..5]);
        next.cipher_bss = txh.cipher_bss;
        next.key_idx = txh.key_idx;
        next.chanspec = txh.chanspec;
        next.ampdu_dur = txh.ampdu_dur;
        next.mpdu_max = txh.mpdu_max;
        next.mpdu_max_fb = txh.mpdu_max_fb;
        next.ba_win = txh.ba_win;
        next.max_agg_len = txh.max_agg_len;
    }
    next.pending = false;
    if change {
        next.value ^= 1;
    }
    txh.toe[2] = (txh.toe[2] & !(B43_TXH_AC_TOE_EPOCH as u8)) | if next.value != 0 { B43_TXH_AC_TOE_EPOCH as u8 } else { 0 };
    next
}

/// C: dma.c:1942, with `dma_tx_map_payload()`/`dma_tx_map_linear()` for a
/// linear frame copied into the ring's bounce slot.
fn dma_tx_fragment(dev: &mut Dev, r: usize, frame: &mut [u8], info: &mut TxInfo, token: usize) -> i32 {
    let hdrsize = b43_txhdr_size(dev);
    let tx_epoch = dev.fw_layout.hdr.tx_epoch && r != RING_MCAST;
    if frame.len() > B43_TX_BOUNCE_LEN {
        return -EINVAL;
    }
    let old_top_slot = dev.dma.ring[r].current_slot;
    let old_used_slots = dev.dma.ring[r].used_slots;

    let slot = request_slot(&mut dev.dma.ring[r]);
    dev.dma.ring[r].meta[slot as usize] = DmaMeta::ZERO;
    let hdr_off = (slot / TX_SLOTS_MIN) as usize * hdrsize;
    let cookie = generate_cookie(&dev.dma.ring[r], slot);

    let mut header = TxhdrAc::default();
    let err = b43_generate_txhdr_ac(dev, &mut header, frame, info, cookie);
    if err != 0 {
        dev.dma.ring[r].current_slot = old_top_slot;
        dev.dma.ring[r].used_slots = old_used_slots;
        return err;
    }
    let ac_epoch = if tx_epoch {
        Some(b43_dma_ac_epoch_prepare(&dev.dma.ring[r].ac_epoch, frame, info, &mut header))
    } else {
        None
    };
    let mut txhdr = dev.dma.ring[r].txhdr;
    header.write_to(txhdr.bytes_mut(hdr_off, hdrsize));
    let hdr_dma = txhdr.dma + hdr_off as u64;
    {
        let m = &mut dev.dma.ring[r].meta[slot as usize];
        m.dmaaddr = hdr_dma;
        m.len = hdrsize as u16;
    }
    op64_fill_descriptor(dev, r, slot, hdr_dma, hdrsize as u16, true, false, false);

    // dma_tx_map_linear(): the frame, in the bounce slot of its frame index.
    let slot = request_slot(&mut dev.dma.ring[r]);
    let fidx = (slot / TX_SLOTS_MIN) as usize;
    let (c, o) = (fidx / B43_TX_BOUNCE_PER_CHUNK, fidx % B43_TX_BOUNCE_PER_CHUNK * B43_TX_BOUNCE_LEN);
    let mut chunk = dev.dma.ring[r].chunk[c];
    chunk.bytes_mut(o, frame.len()).copy_from_slice(frame);
    if info.flags & IEEE80211_TX_CTL_SEND_AFTER_DTIM != 0 {
        // hdr->frame_control |= IEEE80211_FCTL_MOREDATA
        let b = chunk.bytes_mut(o + 1, 1);
        b[0] |= 0x20;
    }
    let addr = chunk.dma + o as u64;
    dev.dma.ring[r].meta[slot as usize] =
        DmaMeta { skb: token, dmaaddr: addr, len: frame.len() as u16, is_last_fragment: true };
    op64_fill_descriptor(dev, r, slot, addr, frame.len() as u16, false, true, true);

    if info.flags & IEEE80211_TX_CTL_SEND_AFTER_DTIM != 0 {
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MCASTCOOKIE as u16, cookie);
    }
    if let Some(e) = ac_epoch {
        dev.dma.ring[r].ac_epoch = e;
    }
    fence(Ordering::SeqCst);
    let next = next_slot(&dev.dma.ring[r], dev.dma.ring[r].current_slot);
    op64_poke_tx(dev, r, next);
    0
}

/// C: dma.c:2052
fn select_ring_by_priority(dev: &Dev, queue_prio: u8) -> usize {
    if dev.qos_enabled {
        match queue_prio {
            0 => RING_AC_VO,
            1 => RING_AC_VI,
            2 => RING_AC_BE,
            3 => RING_AC_BK,
            _ => {
                warn_on(true);
                RING_AC_VO
            }
        }
    } else {
        RING_AC_BE
    }
}

/// C: dma.c:2083
pub fn b43_dma_tx_room(dev: &mut Dev, queue_prio: u8) -> bool {
    let r = select_ring_by_priority(dev, queue_prio);
    let ring = &dev.dma.ring[r];
    ring.present && !ring.stopped && free_slots(ring) >= TX_SLOTS_MAX
}

/// C: dma.c:2092. `token` names the frame to the platform until its status
/// (or drop); `queue` is `skb_get_queue_mapping()`. On error the frame
/// stays the caller's.
pub fn b43_dma_tx(dev: &mut Dev, frame: &mut [u8], info: &mut TxInfo, queue: u8, token: usize) -> i32 {
    let r = if info.flags & IEEE80211_TX_CTL_SEND_AFTER_DTIM != 0 {
        RING_MCAST
    } else {
        select_ring_by_priority(dev, queue)
    };
    if !dev.dma.ring[r].present {
        return -ENODEV;
    }
    warn_on(!dev.dma.ring[r].tx);
    if dev.dma.ring[r].stopped {
        return -ENOSPC;
    }
    if free_slots(&dev.dma.ring[r]) < TX_SLOTS_MIN {
        hw_err!("DMA queue overflow\n");
        return -ENOSPC;
    }
    dev.dma.ring[r].queue_prio = queue;
    if !dev.fw_layout.ampdu {
        info.flags &= !IEEE80211_TX_CTL_AMPDU;
    }
    let err = dma_tx_fragment(dev, r, frame, info, token);
    if err != 0 {
        hw_err!("DMA tx mapping failure\n");
        return err;
    }
    if free_slots(&dev.dma.ring[r]) < TX_SLOTS_MAX {
        let q = queue as usize;
        dev.bus.io.stop_queue(queue);
        if q < B43_QOS_QUEUE_NUM {
            dev.tx_queue_stopped[q] = true;
        }
        dev.dma.ring[r].stopped = true;
    }
    0
}

/// C: dma.c:2169
fn first_used_slot(ring: &DmaRing) -> i32 {
    let firstused = ring.current_slot - ring.used_slots + 1;
    if firstused < 0 {
        ring.nr_slots + firstused
    } else {
        firstused
    }
}

/// C: dma.c:2191
fn dma_tx_wake(dev: &mut Dev, r: usize) {
    if dev.dma.ring[r].stopped {
        warn_on(free_slots(&dev.dma.ring[r]) < TX_SLOTS_MIN);
        dev.dma.ring[r].stopped = false;
    }
    let q = dev.dma.ring[r].queue_prio;
    if (q as usize) < B43_QOS_QUEUE_NUM && dev.tx_queue_stopped[q as usize] {
        dev.tx_queue_stopped[q as usize] = false;
    } else {
        dev.bus.io.wake_queue(q);
    }
    dev.bus.io.queue_tx_work();
}

/// Periodic ticks (seconds on the AC-PHY) a TX ring may hold frames
/// without a status before `b43_dma_tx_watchdog()` takes it as stalled.
const TX_STALL_TICKS: u8 = 3;

/// A periodic tick of the TX watchdog on `ring`: true once it has held
/// frames through `TX_STALL_TICKS` ticks with no status freeing any.
fn tx_stall_tick(ring: &mut DmaRing) -> bool {
    if !ring.present || !ring.tx || ring.used_slots == 0 || ring.tx_freed != ring.wd_freed {
        ring.wd_freed = ring.tx_freed;
        ring.wd_ticks = 0;
        return false;
    }
    ring.wd_ticks = ring.wd_ticks.saturating_add(1);
    ring.wd_ticks >= TX_STALL_TICKS && !ring.restart_queued
}

/// Not in b43-next: a TX ring that has held frames through
/// `TX_STALL_TICKS` periodic ticks without a TX status freeing any has
/// stalled, and its queue with it. Its state and the DMA engine's go to
/// the log and the controller is restarted, as for an out-of-order status.
/// Without a stall it touches no register.
pub fn b43_dma_tx_watchdog(dev: &mut Dev) {
    for r in [RING_AC_BK, RING_AC_BE, RING_AC_VI, RING_AC_VO, RING_MCAST] {
        let ring = &mut dev.dma.ring[r];
        if !tx_stall_tick(ring) {
            continue;
        }
        ring.restart_queued = true;
        let first = first_used_slot(ring);
        let n = tx_frame_slots(ring, first);
        let token = if n > 0 { ring.meta[((first + n - 1) % ring.nr_slots) as usize].skb } else { 0 };
        let (index, used, current, stopped, q) = (ring.index, ring.used_slots, ring.current_slot, ring.stopped, ring.queue_prio);
        let (ctl, txindex) = (b43_dma_read(dev, r, B43_DMA64_TXCTL), b43_dma_read(dev, r, B43_DMA64_TXINDEX));
        let (status, error) = (b43_dma_read(dev, r, B43_DMA64_TXSTATUS), b43_dma_read(dev, r, B43_DMA64_TXERROR));
        let macctl = b43_read32(dev, B43_MMIO_MACCTL);
        let psm = b43_read32(dev, B43_MMIO_PSM_DEBUG);
        let irq = b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
        let mask = b43_read32(dev, B43_MMIO_GEN_IRQ_MASK);
        let (ampdu, seq) = if token != 0 && token != B43_DMA_PTR_POISON {
            let info = dev.bus.io.tx_info(token);
            (info.flags & IEEE80211_TX_CTL_AMPDU != 0, (info.seq_ctrl & 0xfff0) >> 4)
        } else {
            (false, 0)
        };
        let queue_stopped = (q as usize) < B43_QOS_QUEUE_NUM && dev.tx_queue_stopped[q as usize];
        hw_err!(
            "TX stalled on DMA ring {}: {} slots in use from {} to {}, ring {}, queue {} {}; first frame: A-MPDU {}, SN 0x{:03x}; \
             TXCTL 0x{:08x} TXINDEX 0x{:08x} TXSTATUS 0x{:08x} TXERROR 0x{:08x}; MACCTL 0x{:08x} PSM 0x{:08x} IRQ 0x{:08x} mask 0x{:08x}\n",
            index,
            used,
            first,
            current,
            if stopped { "stopped" } else { "running" },
            q,
            if queue_stopped { "stopped" } else { "running" },
            ampdu,
            seq,
            ctl,
            txindex,
            status,
            error,
            macctl,
            psm,
            irq,
            mask
        );
        b43_controller_restart(dev, b"TX stall");
    }
}

/// C: dma.c:2177 — the slots of the frame that starts at `slot`, 0 if it
/// does not end within the used ones.
fn tx_frame_slots(ring: &DmaRing, slot: i32) -> i32 {
    let mut slot = slot;
    let mut n = 1;

    while n <= TX_SLOTS_MAX && n <= ring.used_slots {
        if ring.meta[slot as usize].is_last_fragment {
            return n;
        }
        slot = next_slot(ring, slot);
        n += 1;
    }
    0
}

/// The station and TID of the MPDUs of one AC A-MPDU, for the BAR
/// bookkeeping (C: `struct b43_dma_ampdu_sta`), and its MPDUs to be sent
/// again, in ring order.
struct DmaAmpduSta {
    /// Index in `dev.sta_info`
    sta: Option<usize>,
    ra: [u8; 6],
    tid: u8,
    queue: u16,
    looked_up: bool,
    resend: [usize; B43_TXRING_SLOTS as usize / TX_SLOTS_MIN as usize],
    nresend: usize,
}

/// C: dma.c:1803 — looked up once per TX status, at its first A-MPDU MPDU,
/// as all of them share the station and the TID.
fn b43_dma_ampdu_sta(dev: &Dev, a: &mut DmaAmpduSta, info: &TxInfo, tid: u8) {
    if a.looked_up {
        return;
    }
    a.looked_up = true;
    if !info.vif {
        return;
    }
    let Some(i) = b43_sta_find_idx(dev, &info.addr1) else {
        return;
    };
    a.tid = tid;
    a.queue = info.queue;
    a.ra = info.addr1;
    a.sta = Some(i);
}

/// `ieee80211_sn_less()`, `ieee80211_sn_inc()`
fn ieee80211_sn_less(sn1: u16, sn2: u16) -> bool {
    (sn1.wrapping_sub(sn2) & 0xFFF) > (0xFFF + 1) / 2
}
fn ieee80211_sn_inc(sn: u16) -> u16 {
    sn.wrapping_add(1) & 0xFFF
}

/// C: dma.c:1840 — an MPDU queued again: remembered until its second
/// status.
fn b43_ampdu_bar_pend_add(b: &mut AmpduBar, seq: u16) -> bool {
    if b.npend as usize >= B43_AMPDU_RESEND_MAX {
        return false;
    }
    b.pend[b.npend as usize] = seq;
    b.npend += 1;
    true
}

/// C: dma.c:1848
fn b43_ampdu_bar_pend_del(b: &mut AmpduBar, seq: u16) {
    for i in 0..b.npend as usize {
        if b.pend[i] == seq {
            b.npend -= 1;
            b.pend[i] = b.pend[b.npend as usize];
            return;
        }
    }
}

/// C: dma.c:1860 — an MPDU lost for good: the recipient's reorder buffer
/// waits for it.
fn b43_ampdu_bar_lost(b: &mut AmpduBar, seq: u16) {
    let next = ieee80211_sn_inc(seq);

    if !b.owed {
        b.owed = true;
        b.hole = seq;
        b.target = next;
        return;
    }
    if ieee80211_sn_less(seq, b.hole) {
        b.hole = seq;
    }
    if ieee80211_sn_less(b.target, next) {
        b.target = next;
    }
}

/// C: dma.c:1884 — the BAR that releases the lost MPDUs, at once: its start
/// sequence is the target, or the lowest MPDU still queued again below it,
/// so that the recipient never drops a resend as old. It goes out only when
/// that start is past the hole.
fn b43_ampdu_bar_try(dev: &mut Dev, a: &DmaAmpduSta) {
    let Some(si) = a.sta else {
        return;
    };
    let b = &mut dev.sta_info[si].ampdu_bar[a.tid as usize];

    if !b.owed {
        return;
    }
    let mut ssn = b.target;
    for i in 0..b.npend as usize {
        if ieee80211_sn_less(b.pend[i], ssn) {
            ssn = b.pend[i];
        }
    }
    if !ieee80211_sn_less(b.hole, ssn) {
        return;
    }
    if ssn == b.target {
        b.owed = false;
    } else {
        b.hole = ssn;
    }
    // The BAR carries a Starting Sequence Control field: SN << 4
    dev.bus.io.send_bar(&a.ra, a.tid, ssn << 4);
}

/// C: dma.c:1906 — an MPDU of an A-MPDU that its block ack did not cover:
/// sent once more, its Retry bit set, from the head of its queue, so that
/// it goes out in the next A-MPDU. Only a second miss is reported as lost.
fn b43_dma_ampdu_resend(a: &mut DmaAmpduSta, info: &TxInfo, token: usize) -> bool {
    if info.fc & IEEE80211_FCTL_RETRY != 0 || info.queue as usize >= B43_QOS_QUEUE_NUM || !info.vif || a.nresend == a.resend.len() {
        return false;
    }
    a.resend[a.nresend] = token;
    a.nresend += 1;
    true
}

/// C: dma.c:2449 — a status with the cookie of the last A-MPDU status, as
/// 784.2 reports an A-MPDU whose MPDUs follow ones it already reported:
/// taken for the first used slot when its MPDUs are all in flight from
/// there.
fn dma_txstatus_stale_cookie(dev: &mut Dev, r: usize, status: &mut Txstatus, slot: i32, firstused: i32) -> bool {
    let frames = core::cmp::max(status.mpdus as i32, 1);
    let mut s = firstused;
    let mut used = 0;
    let mut ssn = 0u16;
    let why;

    'not_taken: {
        let ring = &dev.dma.ring[r];
        if ring.txst_last_next != firstused {
            why = "the last status did not cover all its MPDUs";
            break 'not_taken;
        }
        if status.cookie != ring.txst_last_cookie || status.ba_ssn != ring.txst_last_ba_ssn {
            why = "not the cookie and block ack start of the last status";
            break 'not_taken;
        }
        // Its MPDUs must all be in flight from the first used slot on.
        for i in 0..frames {
            let ring = &dev.dma.ring[r];
            let n = tx_frame_slots(ring, s);
            if n == 0 || used + n > ring.used_slots {
                why = "fewer frames in flight than its MPDUs";
                break 'not_taken;
            }
            let token = ring.meta[((s + n - 1) % ring.nr_slots) as usize].skb;
            if token == 0 || token == B43_DMA_PTR_POISON {
                why = "a frame in flight that is not an A-MPDU MPDU";
                break 'not_taken;
            }
            let info = dev.bus.io.tx_info(token);
            if info.flags & IEEE80211_TX_CTL_AMPDU == 0 {
                why = "a frame in flight that is not an A-MPDU MPDU";
                break 'not_taken;
            }
            if i == 0 {
                ssn = (info.seq_ctrl & 0xFFF0) >> 4;
            }
            used += n;
            s = (s + n) % dev.dma.ring[r].nr_slots;
        }

        hw_warn!(
            "TX status on DMA ring {} with the cookie of the last one (0x{:04X}): taken for slot {}, {} MPDUs from SN 0x{:03X} (reported 0x{:03X}), next status at slot {}\n",
            dev.dma.ring[r].index,
            status.cookie,
            firstused,
            frames,
            ssn,
            status.ba_ssn,
            s
        );
        status.ba_bitmap = 0;
        return true;
    }

    let ring = &dev.dma.ring[r];
    hw_dbg!(
        "TX status on DMA ring {} for slot {}, first used {}, not taken: {} (cookie 0x{:04X} SN 0x{:03X}, last 0x{:04X} SN 0x{:03X}, ended at {})\n",
        ring.index,
        slot,
        firstused,
        why,
        status.cookie,
        status.ba_ssn,
        ring.txst_last_cookie,
        ring.txst_last_ba_ssn,
        ring.txst_last_next
    );
    false
}

/// C: dma.c:2506 — one frame's status: the slots from the first used one
/// to the cookie's frame are freed, the frame's status reported. Returns
/// its ring, None when it could not be matched.
fn dma_handle_txstatus_one(dev: &mut Dev, status: &mut Txstatus, a: &mut DmaAmpduSta) -> Option<usize> {
    let Some((r, mut slot)) = parse_cookie(dev, status.cookie) else {
        b43_txstatus_dump(dev, status);
        return None;
    };
    warn_on(!dev.dma.ring[r].tx);
    // TX packets are processed in order on one ring: the cookie's slot
    // must be the first used one.
    let firstused = first_used_slot(&dev.dma.ring[r]);
    if slot != firstused && dma_txstatus_stale_cookie(dev, r, status, slot, firstused) {
        slot = firstused;
    }
    let mut skip = 0;
    if slot != firstused {
        // A single missed frame is skipped over; anything else is an
        // out-of-order status.
        let n = tx_frame_slots(&dev.dma.ring[r], firstused);
        if n != 0 && slot == (firstused + n) % dev.dma.ring[r].nr_slots {
            slot = firstused;
            skip = n;
            hw_warn!("Skip on DMA ring {} slot {}.\n", dev.dma.ring[r].index, slot);
        } else {
            hw_warn!(
                "Out of order TX status report on DMA ring {}. Expected {}, but got {}\n",
                dev.dma.ring[r].index,
                firstused,
                slot
            );
            if !dev.dma.ring[r].restart_queued {
                dev.dma.ring[r].restart_queued = true;
                b43_controller_restart(dev, b"Out of order TX");
            }
            return None;
        }
    }

    if status.mpdu_index == 0 {
        let ring = &mut dev.dma.ring[r];
        ring.txst_last_cookie = status.cookie;
        ring.txst_last_ba_ssn = status.ba_ssn;
        ring.txst_last_next = -1;
    }

    loop {
        let m = dev.dma.ring[r].meta[slot as usize];
        if m.skb == B43_DMA_PTR_POISON {
            hw_warn!("Poisoned TX slot {} (first={}) on ring {}\n", slot, firstused, dev.dma.ring[r].index);
            break;
        }
        dev.dma.ring[r].meta[slot as usize].len = 0;
        'slot_done: {
            if m.is_last_fragment {
                if m.skb == 0 {
                    hw_warn!("TX status unexpected NULL skb at slot {} on ring {}\n", slot, dev.dma.ring[r].index);
                    return finish(dev, r);
                }
                let mut info = dev.bus.io.tx_info(m.skb);
                // An MPDU of an A-MPDU is acknowledged by its block ack bit.
                let ampdu = info.flags & IEEE80211_TX_CTL_AMPDU != 0;
                let mut seq = 0u16;
                if ampdu {
                    b43_dma_ampdu_sta(dev, a, &info, info.tid);
                    seq = (info.seq_ctrl & 0xFFF0) >> 4;
                }
                let bar = if ampdu { a.sta } else { None };
                // A frame queued again has its second status now.
                if let Some(si) = bar {
                    if info.fc & IEEE80211_FCTL_RETRY != 0 {
                        b43_ampdu_bar_pend_del(&mut dev.sta_info[si].ampdu_bar[a.tid as usize], seq);
                    }
                }
                let txstat = if skip != 0 {
                    Txstatus::default()
                } else if ampdu {
                    let mut mpdu = *status;
                    mpdu.acked = b43_txstatus_mpdu_acked(status, info.seq_ctrl) as u8;
                    let room = bar.map_or(true, |si| (dev.sta_info[si].ampdu_bar[a.tid as usize].npend as usize) < B43_AMPDU_RESEND_MAX);
                    if mpdu.acked == 0 && room && b43_dma_ampdu_resend(a, &info, m.skb) {
                        if let Some(si) = bar {
                            b43_ampdu_bar_pend_add(&mut dev.sta_info[si].ampdu_bar[a.tid as usize], seq);
                        }
                        dev.dma.ring[r].meta[slot as usize].skb = B43_DMA_PTR_POISON;
                        break 'slot_done;
                    }
                    if mpdu.acked == 0 {
                        status.mpdus_lost = status.mpdus_lost.wrapping_add(1);
                        mpdu.mpdus_lost = status.mpdus_lost;
                        if let Some(si) = bar {
                            b43_ampdu_bar_lost(&mut dev.sta_info[si].ampdu_bar[a.tid as usize], seq);
                        }
                    }
                    mpdu
                } else {
                    *status
                };
                if bar.is_some() {
                    b43_ampdu_bar_try(dev, a);
                }
                b43_fill_txstatus_report(dev, &mut info, &txstat);
                dev.bus.io.tx_complete(m.skb, &info);
                dev.dma.ring[r].meta[slot as usize].skb = B43_DMA_PTR_POISON;
            } else if m.skb != 0 {
                // The TX header: the frame is on its last slot.
                hw_warn!("TX status unexpected non-NULL skb at slot {} on ring {}\n", slot, dev.dma.ring[r].index);
                return finish(dev, r);
            }
        }
        dev.dma.ring[r].used_slots -= 1;
        dev.dma.ring[r].tx_freed = dev.dma.ring[r].tx_freed.wrapping_add(1);
        if m.is_last_fragment && skip == 0 {
            break;
        }
        slot = next_slot(&dev.dma.ring[r], slot);
        if skip > 0 {
            skip -= 1;
        }
    }
    return finish(dev, r);

    fn finish(dev: &mut Dev, r: usize) -> Option<usize> {
        dma_tx_wake(dev, r);
        Some(r)
    }
}

/// C: dma.c:2713 — a status of the AC microcode can cover an A-MPDU:
/// `status.mpdus` frames posted in a row on the ring, the first named by
/// the cookie, all reported from the one status.
pub fn b43_dma_handle_txstatus(dev: &mut Dev, status: &Txstatus) {
    let mut mpdu = *status;
    let mut a = DmaAmpduSta {
        sta: None,
        ra: [0; 6],
        tid: 0,
        queue: 0,
        looked_up: false,
        resend: [0; B43_TXRING_SLOTS as usize / TX_SLOTS_MIN as usize],
        nresend: 0,
    };
    let mut ring;

    mpdu.mpdus_lost = 0;
    mpdu.mpdu_index = 0;
    loop {
        ring = dma_handle_txstatus_one(dev, &mut mpdu, &mut a);
        let Some(r) = ring else { break };
        if mpdu.mpdu_index as u32 + 1 >= status.mpdus as u32 || dev.dma.ring[r].used_slots == 0 {
            break;
        }
        mpdu.cookie = generate_cookie(&dev.dma.ring[r], first_used_slot(&dev.dma.ring[r]));
        mpdu.mpdu_index += 1;
    }
    // first_used_slot() gives nr_slots for an empty ring ending there.
    if let Some(r) = ring {
        if mpdu.mpdu_index as u32 + 1 >= status.mpdus as u32 {
            let next = first_used_slot(&dev.dma.ring[r]);
            let ring = &mut dev.dma.ring[r];
            ring.txst_last_next = if next < ring.nr_slots { next } else { 0 };
        }
    }
    if a.nresend != 0 {
        dev.bus.io.tx_requeue(&a.resend[..a.nresend]);
    }
    // A frame queued again can be freed without its second status: with the
    // ring and the queue both empty nothing can be pending.
    if let (Some(si), Some(r)) = (a.sta, ring) {
        if dev.sta_info[si].ampdu_bar[a.tid as usize].npend != 0
            && dev.dma.ring[r].used_slots == 0
            && (a.queue as usize) < B43_QOS_QUEUE_NUM
            && dev.bus.io.tx_queue_empty()
        {
            dev.sta_info[si].ampdu_bar[a.tid as usize].npend = 0;
            b43_ampdu_bar_try(dev, &a);
        }
    }
}

/// C: dma.c:2754
fn dma_rx_frame_slots(ring: &DmaRing, len: u16) -> i32 {
    div_round_up(ring.frameoffset + len as u32, ring.rx_buffersize) as i32
}

/// C: dma.c:2765
fn dma_rx_frame_complete(ring: &DmaRing, slot: i32, current_slot: i32, len: u16) -> bool {
    let need = dma_rx_frame_slots(ring, len);
    let done = (current_slot - slot + ring.nr_slots) % ring.nr_slots;
    need <= done
}

/// C: dma.c:2789 for a frame that is not delivered: its slots are
/// recycled. (Frames longer than one buffer only come with VHT A-MSDUs,
/// which this driver does not announce.) *slot is left at the last one.
fn dma_rx_uncached_multi(dev: &mut Dev, r: usize, slot: &mut i32, len: u16) {
    let mut left = dev.dma.ring[r].frameoffset as usize + len as usize;
    loop {
        let ring = &mut dev.dma.ring[r];
        let (c, o) = b43_rx_slot(ring, *slot);
        let n = core::cmp::min(left, ring.rx_buffersize as usize);
        b43_poison_rx_buf(ring, c, o);
        left -= n;
        if left == 0 {
            break;
        }
        *slot = next_slot(ring, *slot);
    }
    dev.rx_ht_valid = false;
}

/// C: dma.c:2823
fn dma_rx_uncached(dev: &mut Dev, r: usize, slot: &mut i32, current_slot: i32) -> bool {
    let (c, o) = b43_rx_slot(&dev.dma.ring[r], *slot);
    fence(Ordering::SeqCst);
    let mut len = dev.dma.ring[r].chunk[c].read16(o);
    let mut i = 0;
    while len == 0 && i < 5 {
        i += 1;
        udelay(dev, 2);
        fence(Ordering::SeqCst);
        len = dev.dma.ring[r].chunk[c].read16(o);
    }
    fence(Ordering::SeqCst);
    let fo = dev.dma.ring[r].frameoffset;
    if len == 0 {
        dev.rx_ht_valid = false;
        b43_poison_rx_buf(&mut dev.dma.ring[r], c, o);
        return true;
    }
    if len < B43_DMA_RX_MIN_FRAME_LEN {
        hw_dbg!("DMA RX: Dropping {}-byte frame\n", len);
        b43_poison_rx_buf(&mut dev.dma.ring[r], c, o);
        return true;
    }
    if b43_rx_buf_is_poisoned(&dev.dma.ring[r], c, o) {
        hw_warn!("DMA RX: Dropping poisoned buffer.\n");
        dev.rx_ht_valid = false;
        b43_poison_rx_buf(&mut dev.dma.ring[r], c, o);
        return true;
    }
    if len as u32 + fo > dev.dma.ring[r].rx_buffersize {
        if dma_rx_frame_slots(&dev.dma.ring[r], len) >= dev.dma.ring[r].nr_slots {
            hw_dbg!("DMA RX: Dropping {}-byte frame longer than the ring\n", len);
            dev.rx_ht_valid = false;
            b43_poison_rx_buf(&mut dev.dma.ring[r], c, o);
            return true;
        }
        if !dma_rx_frame_complete(&dev.dma.ring[r], *slot, current_slot, len) {
            return false;
        }
        hw_dbg!("DMA RX: Dropping {}-byte giant\n", len);
        dma_rx_uncached_multi(dev, r, slot, len);
        return true;
    }
    // The device does not write the slot again before RXINDEX gives it
    // back, after this frame is delivered (copied) and the slot poisoned.
    let chunk = dev.dma.ring[r].chunk[c];
    b43_rx(dev, chunk.bytes(o, len as usize + fo as usize));
    b43_poison_rx_buf(&mut dev.dma.ring[r], c, o);
    true
}

/// C: dma.c:3047 (the RX ring)
pub fn b43_dma_rx(dev: &mut Dev) {
    let r = RING_RX;
    if !dev.dma.ring[r].present {
        return;
    }
    warn_on(dev.dma.ring[r].tx);
    let current_slot = op64_get_current_rxslot(dev, r);
    warn_on(!(current_slot >= 0 && current_slot < dev.dma.ring[r].nr_slots));
    let mut slot = dev.dma.ring[r].current_slot;
    let mut used_slots = 0;
    while slot != current_slot {
        if !dma_rx_uncached(dev, r, &mut slot, current_slot) {
            break;
        }
        used_slots += 1;
        update_max_used_slots(&mut dev.dma.ring[r], used_slots);
        slot = next_slot(&dev.dma.ring[r], slot);
    }
    fence(Ordering::SeqCst);
    b43_dma_rx_give(dev, r, slot);
    dev.dma.ring[r].current_slot = slot;
}

/// C: dma.c:3113
pub fn b43_dma_tx_empty(dev: &mut Dev) -> bool {
    [RING_AC_BK, RING_AC_BE, RING_AC_VI, RING_AC_VO, RING_MCAST]
        .iter()
        .all(|&r| dev.dma.ring[r].used_slots == 0)
}

/// C: dma.c:3122
fn direct_fifo_rx(dev: &mut Dev, type_: Dmatype, mmio_base: u16, enable: bool) {
    warn_on(type_ != B43_DMA_64BIT);
    let reg = mmio_base + B43_DMA64_RXCTL as u16;
    let mut ctl = b43_read32(dev, reg);
    ctl &= !B43_DMA64_RXDIRECTFIFO;
    if enable {
        ctl |= B43_DMA64_RXDIRECTFIFO;
    }
    b43_write32(dev, reg, ctl);
}

/// C: dma.c:3144
pub fn b43_dma_direct_fifo_rx(dev: &mut Dev, engine_index: u32, enable: bool) {
    let type_ = b43_engine_type(dev);
    let mmio_base = b43_dmacontroller_base(type_, engine_index as i32);
    direct_fifo_rx(dev, type_, mmio_base, enable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_watchdog_ticks() {
        let mut ring = Box::new(DmaRing::EMPTY);
        ring.present = true;
        ring.tx = true;
        ring.used_slots = 4;
        ring.tx_freed = 10;
        // The first tick takes the count; stalled on the TX_STALL_TICKS-th
        // tick after it without a status.
        let ticks: Vec<bool> = (0..=TX_STALL_TICKS).map(|_| tx_stall_tick(&mut ring)).collect();
        assert_eq!(ticks.last(), Some(&true));
        assert!(ticks[..ticks.len() - 1].iter().all(|&s| !s));
        // A status freeing a slot starts the count again.
        ring.tx_freed += 1;
        assert!(!tx_stall_tick(&mut ring));
        assert!(!tx_stall_tick(&mut ring));
        // Once a restart is queued, no more.
        ring.restart_queued = true;
        assert!((0..2 * TX_STALL_TICKS).all(|_| !tx_stall_tick(&mut ring)));
        // An empty ring never stalls.
        ring.restart_queued = false;
        ring.used_slots = 0;
        assert!((0..2 * TX_STALL_TICKS).all(|_| !tx_stall_tick(&mut ring)));
    }
}
