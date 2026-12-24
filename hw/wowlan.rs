// SPDX-License-Identifier: GPL-2.0
//! Wake on WLAN: what a frame received while the system sleeps asks of the
//! driver. Not in b43-next.
//!
//! While the system sleeps, the microcode keeps the station associated and
//! passes frames up as usual; mac80211 is suspended, so the driver looks at
//! each frame (`platform::Io::rx_deliver()`) and drops it. It wakes the
//! system when one matches a trigger armed at suspend, and answers the AP's
//! group key handshake itself (GTK rekeying), which the AP would otherwise
//! end with a disconnection.

use super::crypto::{aes_cmac, aes_unwrap, ct_eq, hmac_sha1};

/// What woke the system.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wake {
    /// A magic packet for the station: 6 bytes of 0xFF, then its address
    /// 16 times, anywhere in a data frame's body.
    MagicPacket,
    /// A deauthentication or disassociation from the AP.
    Disconnect,
    /// A data frame for the station (`any`).
    Packet,
    /// The frame matched this pattern.
    Pattern(u8),
    /// An EAP Request/Identity from the AP.
    EapIdentityRequest,
    /// A message of a 4-way handshake from the AP.
    FourWayHandshake,
    /// A group key handshake that could not be answered.
    GtkRekeyFailure,
}

/// `wiphy_wowlan_support`'s pattern limits.
pub const N_PATTERNS: usize = 8;
pub const PATTERN_MAX: usize = 128;
pub const MAX_PKT_OFFSET: usize = 1400;

/// A packet pattern (`struct cfg80211_pkt_pattern`): the bytes whose mask
/// bit is set must match, from `offset` in the frame seen as an Ethernet
/// frame (destination, source, EtherType, payload).
#[derive(Clone, Copy, Debug)]
pub struct Pattern {
    pub len: usize,
    pub offset: usize,
    pub bytes: [u8; PATTERN_MAX],
    /// Bit i of byte i / 8 for byte i.
    pub mask: [u8; PATTERN_MAX / 8],
}

impl Pattern {
    pub const ZERO: Pattern = Pattern { len: 0, offset: 0, bytes: [0; PATTERN_MAX], mask: [0; PATTERN_MAX / 8] };
}

/// The triggers armed at suspend (`struct cfg80211_wowlan`), with what the
/// association gives them.
#[derive(Clone, Copy, Debug)]
pub struct Triggers {
    /// A data frame for the station's address.
    pub any: bool,
    pub magic_pkt: bool,
    pub disconnect: bool,
    pub eap_identity_req: bool,
    pub four_way_handshake: bool,
    pub gtk_rekey_failure: bool,
    pub patterns: [Pattern; N_PATTERNS],
    pub n_patterns: usize,
    /// The association uses keys: a data frame counts only if the hardware
    /// decrypted it, as mac80211 takes no other. Anyone in radio range can
    /// send an unprotected one.
    pub protected: bool,
    /// Management frames are protected: so must a deauthentication be.
    pub mfp: bool,
    pub addr: [u8; 6],
    pub bssid: [u8; 6],
}

impl Triggers {
    pub const NONE: Triggers = Triggers {
        any: false,
        magic_pkt: false,
        disconnect: false,
        eap_identity_req: false,
        four_way_handshake: false,
        gtk_rekey_failure: false,
        patterns: [Pattern::ZERO; N_PATTERNS],
        n_patterns: 0,
        protected: false,
        mfp: false,
        addr: [0; 6],
        bssid: [0; 6],
    };
}

/// The keys of the group key handshake (`struct cfg80211_gtk_rekey_data`):
/// the KEK and KCK of the PTK, the last replay counter, the AKM suite.
#[derive(Clone, Copy, Debug)]
pub struct Rekey {
    pub kek: [u8; 16],
    pub kck: [u8; 16],
    pub replay_ctr: [u8; 8],
    pub akm: u32,
}

impl Rekey {
    pub const ZERO: Rekey = Rekey { kek: [0; 16], kck: [0; 16], replay_ctr: [0; 8], akm: 0 };
}

/// A group key a handshake gave: GTK (index 1-3), IGTK (4, 5) or BIGTK
/// (6, 7), with its receive counter (PN, least significant byte first).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GroupKey {
    pub idx: u8,
    pub key: [u8; 16],
    pub rsc: [u8; 6],
}

/// An EAPOL-Key frame with no key data and a 16-byte MIC.
pub const EAPOL_REPLY_LEN: usize = 99;

/// A group key handshake answered: its keys, and message 2 for the AP.
#[derive(Clone, Copy, Debug)]
pub struct GroupRekey {
    pub gtk: GroupKey,
    pub igtk: Option<GroupKey>,
    pub bigtk: Option<GroupKey>,
    pub reply: [u8; EAPOL_REPLY_LEN],
}

impl GroupRekey {
    pub const ZERO: GroupRekey =
        GroupRekey { gtk: GroupKey { idx: 0, key: [0; 16], rsc: [0; 6] }, igtk: None, bigtk: None, reply: [0; EAPOL_REPLY_LEN] };
}

/// What a received frame asks of the driver.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    None,
    Wake(Wake),
    Rekeyed(GroupRekey),
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

/// What `frame`, an 802.11 frame as received (with its FCS), asks while
/// the system sleeps; `decrypted`: the hardware decrypted it. `rekey`, the
/// group key handshake's keys, gets the new replay counter.
pub fn on_frame(t: &Triggers, rekey: Option<&mut Rekey>, frame: &[u8], decrypted: bool) -> Action {
    if frame.len() < 24 + 4 {
        return Action::None;
    }
    let fc = le16(frame, 0);
    let (ftype, stype) = ((fc >> 2) & 3, (fc >> 4) & 0xF);
    let protected = fc & 0x4000 != 0;
    match ftype {
        // Management: disassociation (10) and deauthentication (12).
        0 if t.disconnect && (stype == 10 || stype == 12) => {
            let (a1, a2) = (&frame[4..10], &frame[10..16]);
            if a2 == t.bssid && (a1 == t.addr || a1 == [0xFF; 6]) && (!t.mfp || decrypted) {
                return Action::Wake(Wake::Disconnect);
            }
            Action::None
        }
        2 => {
            if !(decrypted || !t.protected && !protected) {
                return Action::None;
            }
            let Some(d) = parse_data(frame) else { return Action::None };
            // EAPOL from the authenticator: the AP itself.
            if d.a2 == t.bssid && d.sa == t.bssid && !d.amsdu {
                if let Some(a) = eapol(t, rekey, &msdu(d.da, d.sa, d.body)) {
                    return a;
                }
            }
            if t.magic_pkt && has_magic_packet(d.body, &t.addr) {
                return Action::Wake(Wake::MagicPacket);
            }
            let mut hit = None;
            for_each_msdu(&d, |m| {
                hit = t.patterns[..t.n_patterns].iter().position(|p| pattern_matches(p, m));
                hit.is_some()
            });
            if let Some(i) = hit {
                return Action::Wake(Wake::Pattern(i as u8));
            }
            if t.any && d.a1 == t.addr {
                return Action::Wake(Wake::Packet);
            }
            Action::None
        }
        _ => Action::None,
    }
}

const MAGIC_LEN: usize = 6 + 16 * 6;

fn has_magic_packet(body: &[u8], addr: &[u8; 6]) -> bool {
    body.windows(MAGIC_LEN).any(|w| w[..6] == [0xFF; 6] && w[6..].chunks_exact(6).all(|a| a == addr))
}

/// A data frame with a body: its header and addresses, and the body
/// between the security header and the MIC or ICV and FCS.
struct Data<'a> {
    hdr: &'a [u8],
    a1: &'a [u8],
    a2: &'a [u8],
    da: &'a [u8],
    sa: &'a [u8],
    body: &'a [u8],
    amsdu: bool,
}

fn parse_data(f: &[u8]) -> Option<Data<'_>> {
    let fc = le16(f, 0);
    let stype = (fc >> 4) & 0xF;
    // Null and the other subtypes without a body.
    if stype & 4 != 0 {
        return None;
    }
    let (to_ds, from_ds) = (fc & 0x0100 != 0, fc & 0x0200 != 0);
    let qos = stype & 8 != 0;
    let mut h = if to_ds && from_ds { 30 } else { 24 };
    let qos_off = h;
    if qos {
        h += if fc & 0x8000 != 0 { 6 } else { 2 };
    }
    if f.len() < h + 8 {
        return None;
    }
    let amsdu = qos && f[qos_off] & 0x80 != 0;
    // The security header: 8 bytes with the Extended IV bit (CCMP), else 4
    // (WEP); the hardware leaves it and the MIC (8) or ICV (4).
    let (iv, tail) = if fc & 0x4000 == 0 {
        (0, 4)
    } else if f[h + 3] & 0x20 != 0 {
        (8, 8 + 4)
    } else {
        (4, 4 + 4)
    };
    if f.len() < h + iv + tail {
        return None;
    }
    let (a1, a2, a3) = (&f[4..10], &f[10..16], &f[16..22]);
    let (da, sa) = match (to_ds, from_ds) {
        (false, false) => (a1, a2),
        (false, true) => (a1, a3),
        (true, false) => (a3, a2),
        (true, true) => (a3, &f[24..30]),
    };
    Some(Data { hdr: &f[..h], a1, a2, da, sa, body: &f[h + iv..f.len() - tail], amsdu })
}

/// The data frame that woke the system as cfg80211 reports it: its header,
/// Protected cleared, and its body without security header, MIC and FCS.
/// `out` gets what fits; returns that and the frame's length.
pub fn wake_packet(frame: &[u8], out: &mut [u8]) -> (usize, usize) {
    let Some(d) = (frame.len() >= 24 + 4).then(|| parse_data(frame)).flatten() else { return (0, 0) };
    let total = d.hdr.len() + d.body.len();
    let mut n = 0;
    for &b in d.hdr.iter().chain(d.body).take(out.len()) {
        out[n] = b;
        n += 1;
    }
    if n >= 2 {
        out[1] &= !0x40;
    }
    (n, total)
}

/// An MSDU as an Ethernet frame, the 802.2 SNAP header unpacked as nl80211
/// does for patterns.
struct Msdu<'a> {
    da: &'a [u8],
    sa: &'a [u8],
    ethertype: [u8; 2],
    payload: &'a [u8],
}

impl Msdu<'_> {
    fn byte(&self, i: usize) -> Option<u8> {
        match i {
            0..=5 => Some(self.da[i]),
            6..=11 => Some(self.sa[i - 6]),
            12 | 13 => Some(self.ethertype[i - 12]),
            _ => self.payload.get(i - 14).copied(),
        }
    }
}

fn msdu<'a>(da: &'a [u8], sa: &'a [u8], b: &'a [u8]) -> Msdu<'a> {
    const RFC1042: [u8; 6] = [0xAA, 0xAA, 0x03, 0, 0, 0];
    const BRIDGE_TUNNEL: [u8; 6] = [0xAA, 0xAA, 0x03, 0, 0, 0xF8];
    if b.len() >= 8 && (b[..6] == RFC1042 || b[..6] == BRIDGE_TUNNEL) {
        Msdu { da, sa, ethertype: [b[6], b[7]], payload: &b[8..] }
    } else {
        Msdu { da, sa, ethertype: (b.len() as u16).to_be_bytes(), payload: b }
    }
}

/// Calls `f` on each MSDU (an A-MSDU's subframes each) until it returns
/// true.
fn for_each_msdu<'a>(d: &Data<'a>, mut f: impl FnMut(&Msdu<'a>) -> bool) {
    if !d.amsdu {
        f(&msdu(d.da, d.sa, d.body));
        return;
    }
    let b = d.body;
    let mut o = 0;
    while o + 14 <= b.len() {
        let end = o + 14 + be16(b, o + 12) as usize;
        if end > b.len() || f(&msdu(&b[o..o + 6], &b[o + 6..o + 12], &b[o + 14..end])) {
            return;
        }
        o = (end + 3) & !3;
    }
}

fn pattern_matches(p: &Pattern, m: &Msdu<'_>) -> bool {
    (0..p.len).all(|i| p.mask[i / 8] >> (i % 8) & 1 == 0 || m.byte(p.offset + i) == Some(p.bytes[i]))
}

const ETH_P_PAE: [u8; 2] = [0x88, 0x8E];
const KEY_INFO_TYPE_MASK: u16 = 0x0007;
const KEY_INFO_PAIRWISE: u16 = 0x0008;
const KEY_INFO_INSTALL: u16 = 0x0040;
const KEY_INFO_ACK: u16 = 0x0080;
const KEY_INFO_MIC: u16 = 0x0100;
const KEY_INFO_SECURE: u16 = 0x0200;
const KEY_INFO_ERROR: u16 = 0x0400;
const KEY_INFO_REQUEST: u16 = 0x0800;
const KEY_INFO_ENCR_KEY_DATA: u16 = 0x1000;
/// EAPOL-Key offsets: descriptor type, key info, replay counter, key RSC,
/// MIC (16 bytes for every AKM handled here), key data length and data.
const K_DESC: usize = 4;
const K_INFO: usize = 5;
const K_REPLAY: usize = 9;
const K_RSC: usize = 65;
const K_MIC: usize = 81;
const K_DATA_LEN: usize = 97;
const K_DATA: usize = 99;
const KEY_DATA_MAX: usize = 256;

/// An EAPOL frame from the AP: `Some` with what it asks if it is handled
/// here, `None` for the other triggers to see.
fn eapol(t: &Triggers, rekey: Option<&mut Rekey>, m: &Msdu<'_>) -> Option<Action> {
    if m.ethertype != ETH_P_PAE || m.payload.len() < 4 {
        return None;
    }
    let p = &m.payload[..(4 + be16(m.payload, 2) as usize).min(m.payload.len())];
    match p[1] {
        // EAP-Packet: Request (1), Identity (1).
        0 if t.eap_identity_req && p.len() >= 9 && p[4] == 1 && p[8] == 1 => Some(Action::Wake(Wake::EapIdentityRequest)),
        3 if p.len() >= K_DATA => {
            let info = be16(p, K_INFO);
            if info & KEY_INFO_ACK == 0 || info & KEY_INFO_REQUEST != 0 {
                return None;
            }
            if info & KEY_INFO_PAIRWISE != 0 {
                return t.four_way_handshake.then_some(Action::Wake(Wake::FourWayHandshake));
            }
            match rekey.ok_or(RekeyError::Failed).and_then(|r| group_rekey(r, p)) {
                Ok(g) => Some(Action::Rekeyed(g)),
                // A frame already answered, or a copy of one.
                Err(RekeyError::Replayed) => Some(Action::None),
                Err(RekeyError::Failed) => t.gtk_rekey_failure.then_some(Action::Wake(Wake::GtkRekeyFailure)),
            }
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RekeyError {
    Replayed,
    Failed,
}

#[derive(Clone, Copy)]
enum Mic {
    HmacSha1,
    Cmac,
}

/// AKM suites whose key descriptor version 0 means AES-128-CMAC: SAE,
/// FT-SAE (0 if wpa_supplicant gave none).
const AKM_SAE: u32 = 0x000F_AC08;
const AKM_FT_SAE: u32 = 0x000F_AC09;

fn mic(alg: Mic, kck: &[u8; 16], data: &[u8]) -> [u8; 16] {
    match alg {
        Mic::HmacSha1 => {
            let h = hmac_sha1(kck, &[data]);
            let mut m = [0u8; 16];
            m.copy_from_slice(&h[..16]);
            m
        }
        Mic::Cmac => aes_cmac(kck, data),
    }
}

/// Message 1 of a group key handshake (`p`, an EAPOL-Key frame): checks
/// its replay counter and MIC, decrypts its key data and builds message 2.
pub fn group_rekey(r: &mut Rekey, p: &[u8]) -> Result<GroupRekey, RekeyError> {
    use RekeyError::Failed;
    if p.len() < K_DATA || p[1] != 3 || p[K_DESC] != 2 {
        return Err(Failed);
    }
    let info = be16(p, K_INFO);
    let need = KEY_INFO_ACK | KEY_INFO_MIC | KEY_INFO_SECURE | KEY_INFO_ENCR_KEY_DATA;
    if info & (need | KEY_INFO_PAIRWISE | KEY_INFO_INSTALL | KEY_INFO_ERROR | KEY_INFO_REQUEST) != need {
        return Err(Failed);
    }
    let ver = info & KEY_INFO_TYPE_MASK;
    let alg = match ver {
        2 => Mic::HmacSha1,
        3 => Mic::Cmac,
        0 if matches!(r.akm, 0 | AKM_SAE | AKM_FT_SAE) => Mic::Cmac,
        _ => return Err(Failed),
    };
    let replay: [u8; 8] = p[K_REPLAY..K_REPLAY + 8].try_into().unwrap();
    if u64::from_be_bytes(replay) <= u64::from_be_bytes(r.replay_ctr) {
        return Err(RekeyError::Replayed);
    }
    let kdl = be16(p, K_DATA_LEN) as usize;
    if kdl > KEY_DATA_MAX || p.len() < K_DATA + kdl || kdl < 24 || kdl % 8 != 0 {
        return Err(Failed);
    }
    let mut buf = [0u8; K_DATA + KEY_DATA_MAX];
    let frame = &mut buf[..K_DATA + kdl];
    frame.copy_from_slice(&p[..K_DATA + kdl]);
    frame[K_MIC..K_MIC + 16].fill(0);
    if !ct_eq(&mic(alg, &r.kck, frame), &p[K_MIC..K_MIC + 16]) {
        return Err(Failed);
    }
    let mut kd = [0u8; KEY_DATA_MAX];
    let kd = &mut kd[..kdl - 8];
    if !aes_unwrap(&r.kek, &p[K_DATA..K_DATA + kdl], kd) {
        return Err(Failed);
    }
    let rsc: [u8; 6] = p[K_RSC..K_RSC + 6].try_into().unwrap();
    let (mut gtk, mut igtk, mut bigtk) = (None, None, None);
    let mut i = 0;
    while i + 2 <= kd.len() {
        let (id, l) = (kd[i], kd[i + 1] as usize);
        // 0xDD with length 0: the padding.
        if id == 0xDD && l == 0 {
            break;
        }
        let Some(e) = kd.get(i + 2..i + 2 + l) else { return Err(Failed) };
        if id == 0xDD && l >= 4 && e[..3] == [0x00, 0x0F, 0xAC] {
            let e = &e[4..];
            match kd[i + 5] {
                // GTK: key ID and Tx, a reserved byte, the key.
                1 if e.len() == 2 + 16 => {
                    gtk = Some(GroupKey { idx: e[0] & 3, key: e[2..].try_into().unwrap(), rsc })
                }
                // IGTK and BIGTK: key ID (2), IPN or BIPN (6), the key.
                9 | 10 if e.len() == 8 + 16 => {
                    let k = GroupKey { idx: e[0], key: e[8..].try_into().unwrap(), rsc: e[2..8].try_into().unwrap() };
                    if kd[i + 5] == 9 {
                        igtk = Some(k);
                    } else {
                        bigtk = Some(k);
                    }
                }
                1 | 9 | 10 => return Err(Failed),
                _ => {}
            }
        }
        i += 2 + l;
    }
    let gtk = gtk.ok_or(Failed)?;
    if gtk.idx == 0 || igtk.is_some_and(|k| !(4..=5).contains(&k.idx)) || bigtk.is_some_and(|k| !(6..=7).contains(&k.idx)) {
        return Err(Failed);
    }

    // Message 2: Secure and MIC, the replay counter, no key data.
    let mut reply = [0u8; EAPOL_REPLY_LEN];
    reply[0] = p[0];
    reply[1] = 3;
    reply[2..4].copy_from_slice(&((EAPOL_REPLY_LEN - 4) as u16).to_be_bytes());
    reply[K_DESC] = 2;
    reply[K_INFO..K_INFO + 2].copy_from_slice(&(ver | KEY_INFO_MIC | KEY_INFO_SECURE).to_be_bytes());
    reply[K_REPLAY..K_REPLAY + 8].copy_from_slice(&replay);
    let m = mic(alg, &r.kck, &reply);
    reply[K_MIC..K_MIC + 16].copy_from_slice(&m);
    r.replay_ctr = replay;
    Ok(GroupRekey { gtk, igtk, bigtk, reply })
}

/// The 802.11 frame of `eapol` to the AP: a non-QoS data frame, protected
/// with the pairwise key `key_id` at packet number `pn` (the hardware
/// encrypts it and adds the MIC; it numbers the frame). Returns its length.
pub fn eapol_frame(addr: &[u8; 6], bssid: &[u8; 6], key_id: u8, pn: u64, eapol: &[u8], out: &mut [u8]) -> usize {
    let pn = pn.to_le_bytes();
    let len = 24 + 8 + 8 + eapol.len();
    // Data, To DS, Protected.
    out[..2].copy_from_slice(&0x4108u16.to_le_bytes());
    out[2..4].fill(0);
    out[4..10].copy_from_slice(bssid);
    out[10..16].copy_from_slice(addr);
    out[16..22].copy_from_slice(bssid);
    out[22..24].fill(0);
    out[24..32].copy_from_slice(&[pn[0], pn[1], 0, 0x20 | key_id << 6, pn[2], pn[3], pn[4], pn[5]]);
    out[32..40].copy_from_slice(&[0xAA, 0xAA, 0x03, 0, 0, 0, 0x88, 0x8E]);
    out[40..len].copy_from_slice(eapol);
    len
}

#[cfg(test)]
mod tests {
    use super::super::crypto::aes_wrap;
    use super::*;

    // Documentation addresses (RFC 7042).
    const STA: [u8; 6] = [0x00, 0x00, 0x5e, 0x00, 0x53, 0x01];
    const AP: [u8; 6] = [0x00, 0x00, 0x5e, 0x00, 0x53, 0x02];
    const HOST: [u8; 6] = [0x00, 0x00, 0x5e, 0x00, 0x53, 0x03];
    const ALL: Triggers = Triggers {
        any: false,
        magic_pkt: true,
        disconnect: true,
        eap_identity_req: true,
        four_way_handshake: true,
        gtk_rekey_failure: true,
        patterns: [Pattern::ZERO; N_PATTERNS],
        n_patterns: 0,
        protected: true,
        mfp: false,
        addr: STA,
        bssid: AP,
    };

    fn wake(t: &Triggers, frame: &[u8], decrypted: bool) -> Option<Wake> {
        match on_frame(t, None, frame, decrypted) {
            Action::Wake(w) => Some(w),
            _ => None,
        }
    }

    /// A frame from the AP: `fc`, the given receiver and source, a QoS
    /// control field for QoS data, and the CCMP header and MIC if
    /// protected.
    fn frame(fc: u16, a1: [u8; 6], sa: [u8; 6], body: &[u8]) -> Vec<u8> {
        let mut f = fc.to_le_bytes().to_vec();
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(&a1);
        f.extend_from_slice(&AP);
        f.extend_from_slice(&sa);
        f.extend_from_slice(&[0, 0]);
        if (fc >> 2) & 3 == 2 && fc & 0x80 != 0 {
            f.extend_from_slice(&[7, 0]);
        }
        if fc & 0x4000 != 0 {
            f.extend_from_slice(&[1, 0, 0, 0x20, 0, 0, 0, 0]);
        }
        f.extend_from_slice(body);
        if fc & 0x4000 != 0 {
            f.extend_from_slice(&[0; 8]);
        }
        f.extend_from_slice(&[0; 4]);
        f
    }

    /// A protected QoS data frame from the AP carrying `ethertype` and
    /// `payload` from `sa` to `da`.
    fn data(da: [u8; 6], sa: [u8; 6], ethertype: u16, payload: &[u8]) -> Vec<u8> {
        let mut b = vec![0xAA, 0xAA, 0x03, 0, 0, 0];
        b.extend_from_slice(&ethertype.to_be_bytes());
        b.extend_from_slice(payload);
        frame(0x4288, da, sa, &b)
    }

    fn magic(addr: [u8; 6]) -> Vec<u8> {
        let mut m = vec![0xFF; 6];
        for _ in 0..16 {
            m.extend_from_slice(&addr);
        }
        m
    }

    /// An ARP request from the host for `ip`.
    fn arp(ip: [u8; 4]) -> Vec<u8> {
        let mut p = vec![0, 1, 8, 0, 6, 4, 0, 1];
        p.extend_from_slice(&HOST);
        p.extend_from_slice(&[192, 168, 0, 9, 0, 0, 0, 0, 0, 0]);
        p.extend_from_slice(&ip);
        data([0xFF; 6], HOST, 0x0806, &p)
    }

    /// The `iw` pattern "12+08:06" and 24 wildcards then `ip`.
    fn arp_pattern(ip: [u8; 4]) -> Pattern {
        let mut p = Pattern { len: 30, offset: 12, ..Pattern::ZERO };
        p.bytes[..2].copy_from_slice(&[8, 6]);
        p.bytes[26..30].copy_from_slice(&ip);
        for i in [0, 1, 26, 27, 28, 29] {
            p.mask[i / 8] |= 1 << (i % 8);
        }
        p
    }

    #[test]
    fn magic_packet() {
        let m = data(STA, HOST, 0x0842, &magic(STA));
        assert_eq!(wake(&ALL, &m, true), Some(Wake::MagicPacket));
        // Another station's, a truncated one, or with magic packets off.
        assert_eq!(wake(&ALL, &data(STA, HOST, 0x0842, &magic([2, 0, 0, 0, 0, 1])), true), None);
        assert_eq!(wake(&ALL, &data(STA, HOST, 0x0842, &magic(STA)[..MAGIC_LEN - 1]), true), None);
        assert_eq!(wake(&Triggers { magic_pkt: false, ..ALL }, &m, true), None);
        // In a beacon, not a data frame.
        assert_eq!(wake(&ALL, &frame(0x0080, [0xFF; 6], AP, &magic(STA)), false), None);
    }

    #[test]
    fn protection() {
        let plain = |t: &Triggers| {
            let mut b = vec![0xAA, 0xAA, 0x03, 0, 0, 0, 0x08, 0x42];
            b.extend_from_slice(&magic(STA));
            wake(t, &frame(0x0288, STA, HOST, &b), false)
        };
        // With keys: not decrypted, or sent unprotected by anyone in range.
        assert_eq!(wake(&ALL, &data(STA, HOST, 0x0842, &magic(STA)), false), None);
        assert_eq!(plain(&ALL), None);
        // Without keys: unprotected frames count, undecrypted ones do not.
        let open = Triggers { protected: false, ..ALL };
        assert_eq!(plain(&open), Some(Wake::MagicPacket));
        assert_eq!(wake(&open, &data(STA, HOST, 0x0842, &magic(STA)), false), None);
    }

    #[test]
    fn disconnect() {
        for fc in [0x00C0, 0x00A0] {
            let f = frame(fc, STA, AP, &[3, 0]);
            assert_eq!(wake(&ALL, &f, false), Some(Wake::Disconnect));
            assert_eq!(wake(&ALL, &frame(fc, [0xFF; 6], AP, &[3, 0]), false), Some(Wake::Disconnect));
            // To another station; unprotected under MFP.
            assert_eq!(wake(&ALL, &frame(fc, [2, 0, 0, 0, 0, 1], AP, &[3, 0]), false), None);
            assert_eq!(wake(&Triggers { mfp: true, ..ALL }, &f, false), None);
            assert_eq!(wake(&Triggers { mfp: true, ..ALL }, &frame(fc | 0x4000, STA, AP, &[3, 0]), true), Some(Wake::Disconnect));
        }
        assert_eq!(wake(&Triggers { disconnect: false, ..ALL }, &frame(0x00C0, STA, AP, &[3, 0]), false), None);
    }

    #[test]
    fn any() {
        let t = Triggers { any: true, magic_pkt: false, ..ALL };
        let ping = data(STA, HOST, 0x86DD, &[0x60; 48]);
        assert_eq!(wake(&t, &ping, true), Some(Wake::Packet));
        // Broadcast, a QoS null frame, an unreadable frame, or `any` off.
        assert_eq!(wake(&t, &data([0xFF; 6], HOST, 0x0806, &[0; 28]), true), None);
        assert_eq!(wake(&t, &frame(0x42C8, STA, AP, &[]), true), None);
        assert_eq!(wake(&t, &ping, false), None);
        assert_eq!(wake(&ALL, &ping, true), None);
    }

    #[test]
    fn patterns() {
        let mut t = Triggers { n_patterns: 2, ..ALL };
        t.patterns[0] = arp_pattern([172, 16, 0, 1]);
        t.patterns[1] = arp_pattern([192, 168, 0, 253]);
        assert_eq!(wake(&t, &arp([192, 168, 0, 253]), true), Some(Wake::Pattern(1)));
        assert_eq!(wake(&t, &arp([192, 168, 0, 77]), true), None);
        // A pattern past the end of the frame does not match.
        let mut long = arp_pattern([192, 168, 0, 253]);
        long.offset = 1000;
        t.patterns[1] = long;
        assert_eq!(wake(&t, &arp([192, 168, 0, 253]), true), None);
        // In the second subframe of an A-MSDU.
        t.patterns[1] = arp_pattern([192, 168, 0, 253]);
        let sub = |ip| {
            let a = arp(ip);
            let llc = &a[26 + 8..a.len() - 12];
            let mut s = [0xFF; 6].to_vec();
            s.extend_from_slice(&HOST);
            s.extend_from_slice(&(llc.len() as u16).to_be_bytes());
            s.extend_from_slice(llc);
            s
        };
        let mut body = sub([10, 0, 0, 1]);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        body.extend_from_slice(&sub([192, 168, 0, 253]));
        let mut f = frame(0x4288, STA, HOST, &body);
        f[24] |= 0x80;
        assert_eq!(wake(&t, &f, true), Some(Wake::Pattern(1)));
    }

    fn eap(code: u8, kind: u8) -> Vec<u8> {
        data(STA, AP, 0x888E, &[1, 0, 0, 5, code, 1, 0, 5, kind])
    }

    #[test]
    fn eap_identity_request() {
        assert_eq!(wake(&ALL, &eap(1, 1), true), Some(Wake::EapIdentityRequest));
        assert_eq!(wake(&ALL, &eap(2, 1), true), None);
        assert_eq!(wake(&Triggers { eap_identity_req: false, ..ALL }, &eap(1, 1), true), None);
    }

    const KEYS: Rekey = Rekey { kek: [0x11; 16], kck: [0x22; 16], replay_ctr: [0, 0, 0, 0, 0, 0, 0, 5], akm: 0x000F_AC02 };

    /// An EAPOL-Key frame from the AP: `info`, `replay`, key data wrapped
    /// with the KEK, the MIC (or a wrong one).
    fn key_frame(ver: u16, info: u16, replay: u64, kde: &[u8], good_mic: bool) -> Vec<u8> {
        let mut kd = kde.to_vec();
        if kd.len() % 8 != 0 || kd.len() < 16 {
            kd.push(0xDD);
            while kd.len() % 8 != 0 || kd.len() < 16 {
                kd.push(0);
            }
        }
        let mut w = vec![0u8; kd.len() + 8];
        aes_wrap(&KEYS.kek, &kd, &mut w);
        let mut p = vec![0u8; K_DATA];
        p[0] = 2;
        p[1] = 3;
        p[2..4].copy_from_slice(&((K_DATA - 4 + w.len()) as u16).to_be_bytes());
        p[K_DESC] = 2;
        p[K_INFO..K_INFO + 2].copy_from_slice(&(ver | info).to_be_bytes());
        p[K_REPLAY..K_REPLAY + 8].copy_from_slice(&replay.to_be_bytes());
        p[K_RSC..K_RSC + 6].copy_from_slice(&[0x34, 0x12, 0, 0, 0, 0]);
        p[K_DATA_LEN..K_DATA].copy_from_slice(&(w.len() as u16).to_be_bytes());
        p.extend_from_slice(&w);
        let alg = if ver == 2 { Mic::HmacSha1 } else { Mic::Cmac };
        let mut m = mic(alg, &KEYS.kck, &p);
        if !good_mic {
            m[0] ^= 1;
        }
        p[K_MIC..K_MIC + 16].copy_from_slice(&m);
        data(STA, AP, 0x888E, &p)
    }

    const GROUP_1: u16 = KEY_INFO_ACK | KEY_INFO_MIC | KEY_INFO_SECURE | KEY_INFO_ENCR_KEY_DATA;

    fn gtk_kde(idx: u8) -> Vec<u8> {
        let mut k = vec![0xDD, 22, 0x00, 0x0F, 0xAC, 1, idx, 0];
        k.extend_from_slice(&[0x5A; 16]);
        k
    }

    #[test]
    fn four_way_handshake() {
        let m1 = key_frame(2, KEY_INFO_PAIRWISE | KEY_INFO_ACK, 9, &[], true);
        assert_eq!(wake(&ALL, &m1, true), Some(Wake::FourWayHandshake));
        assert_eq!(wake(&Triggers { four_way_handshake: false, ..ALL }, &m1, true), None);
        // Seen by `any` when not armed.
        assert_eq!(wake(&Triggers { four_way_handshake: false, any: true, ..ALL }, &m1, true), Some(Wake::Packet));
    }

    #[test]
    fn group_rekey_answered() {
        for ver in [2, 3] {
            let mut keys = KEYS;
            let f = key_frame(ver, GROUP_1, 6, &gtk_kde(2), true);
            let Action::Rekeyed(g) = on_frame(&ALL, Some(&mut keys), &f, true) else { panic!("not rekeyed") };
            assert_eq!(g.gtk, GroupKey { idx: 2, key: [0x5A; 16], rsc: [0x34, 0x12, 0, 0, 0, 0] });
            assert_eq!(keys.replay_ctr, 6u64.to_be_bytes());
            // Message 2: version, Secure and MIC, the replay counter and a
            // MIC the AP can check.
            let r = g.reply;
            assert_eq!(be16(&r, K_INFO), ver | KEY_INFO_MIC | KEY_INFO_SECURE);
            assert_eq!(r[K_REPLAY..K_REPLAY + 8], 6u64.to_be_bytes());
            let mut z = r;
            z[K_MIC..K_MIC + 16].fill(0);
            let alg = if ver == 2 { Mic::HmacSha1 } else { Mic::Cmac };
            assert_eq!(mic(alg, &KEYS.kck, &z), r[K_MIC..K_MIC + 16]);
            // The same frame again is a replay: ignored.
            assert!(matches!(on_frame(&ALL, Some(&mut keys), &f, true), Action::None));
        }
    }

    #[test]
    fn group_rekey_with_igtk() {
        let mut kde = gtk_kde(1);
        kde.extend_from_slice(&[0xDD, 28, 0x00, 0x0F, 0xAC, 9, 4, 0, 1, 2, 3, 4, 5, 6]);
        kde.extend_from_slice(&[0x77; 16]);
        let mut keys = KEYS;
        let f = key_frame(2, GROUP_1, 7, &kde, true);
        let Action::Rekeyed(g) = on_frame(&ALL, Some(&mut keys), &f, true) else { panic!("not rekeyed") };
        assert_eq!(g.igtk, Some(GroupKey { idx: 4, key: [0x77; 16], rsc: [1, 2, 3, 4, 5, 6] }));
    }

    #[test]
    fn group_rekey_failure() {
        let bad = key_frame(2, GROUP_1, 6, &gtk_kde(2), false);
        let mut keys = KEYS;
        assert_eq!(match on_frame(&ALL, Some(&mut keys), &bad, true) {
            Action::Wake(w) => Some(w),
            _ => None,
        }, Some(Wake::GtkRekeyFailure));
        assert_eq!(keys.replay_ctr, KEYS.replay_ctr);
        // No keys from the supplicant: a failure too.
        assert_eq!(wake(&ALL, &key_frame(2, GROUP_1, 6, &gtk_kde(2), true), true), Some(Wake::GtkRekeyFailure));
        // Not armed: no wakeup.
        assert_eq!(wake(&Triggers { gtk_rekey_failure: false, ..ALL }, &bad, true), None);
    }

    #[test]
    fn eapol_from_another_address() {
        // Through the AP from a host on its network: not the authenticator.
        assert_eq!(wake(&ALL, &data(STA, HOST, 0x888E, &[1, 0, 0, 5, 1, 1, 0, 5, 1]), true), None);
    }

    #[test]
    fn reported_packet() {
        let f = data(STA, HOST, 0x86DD, &[0x60; 48]);
        let mut out = [0u8; 128];
        // QoS header (26 bytes) and body, without CCMP header, MIC, FCS.
        assert_eq!(wake_packet(&f, &mut out), (26 + 8 + 48, 26 + 8 + 48));
        assert_eq!(out[..2], [0x88, 0x02]);
        assert_eq!(out[26..34], [0xAA, 0xAA, 0x03, 0, 0, 0, 0x86, 0xDD]);
        let mut short = [0u8; 30];
        assert_eq!(wake_packet(&f, &mut short), (30, 82));
    }

    #[test]
    fn reply_frame() {
        let mut out = [0u8; 160];
        let n = eapol_frame(&STA, &AP, 0, 0x0102_0304_0506, &[0xEE; EAPOL_REPLY_LEN], &mut out);
        assert_eq!(n, 24 + 8 + 8 + EAPOL_REPLY_LEN);
        assert_eq!(out[..2], [0x08, 0x41]);
        assert_eq!((&out[4..10], &out[10..16], &out[16..22]), (&AP[..], &STA[..], &AP[..]));
        assert_eq!(out[24..32], [0x06, 0x05, 0, 0x20, 0x04, 0x03, 0x02, 0x01]);
        assert_eq!(out[38..40], [0x88, 0x8E]);
    }
}
