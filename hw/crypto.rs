// SPDX-License-Identifier: GPL-2.0
//! The cryptography of the EAPOL group key handshake, for rekeying while
//! the system sleeps (`wowlan`): SHA-1 and HMAC-SHA-1, AES-128, AES-CMAC
//! and the AES key wrap. Not in b43-next.
//!
//! Nothing here branches on or indexes memory with secret data: the AES
//! S-box is computed (an inversion in GF(2^8)), not looked up.

/// SHA-1 (FIPS 180-4) over the concatenation of `parts`.
pub fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut block = [0u8; 64];
    let mut fill = 0;
    let mut total: u64 = 0;
    for p in parts {
        for &b in *p {
            block[fill] = b;
            fill += 1;
            if fill == 64 {
                sha1_block(&mut h, &block);
                fill = 0;
            }
        }
        total += p.len() as u64;
    }
    block[fill] = 0x80;
    fill += 1;
    if fill > 56 {
        block[fill..].fill(0);
        sha1_block(&mut h, &block);
        fill = 0;
    }
    block[fill..56].fill(0);
    block[56..].copy_from_slice(&(total * 8).to_be_bytes());
    sha1_block(&mut h, &block);
    let mut out = [0u8; 20];
    for (o, w) in out.chunks_exact_mut(4).zip(h) {
        o.copy_from_slice(&w.to_be_bytes());
    }
    out
}

fn sha1_block(h: &mut [u32; 5], block: &[u8; 64]) {
    let mut w = [0u32; 80];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *h;
    for (i, wi) in w.iter().enumerate() {
        let (f, k) = match i / 20 {
            0 => ((b & c) | (!b & d), 0x5A82_7999),
            1 => (b ^ c ^ d, 0x6ED9_EBA1),
            2 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6),
        };
        let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = t;
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
        *x = x.wrapping_add(y);
    }
}

/// HMAC-SHA-1 (RFC 2104) with a key of at most 64 bytes.
pub fn hmac_sha1(key: &[u8], data: &[&[u8]]) -> [u8; 20] {
    let mut k = [0u8; 64];
    k[..key.len()].copy_from_slice(key);
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut parts: [&[u8]; 8] = [&[]; 8];
    parts[0] = &ipad;
    parts[1..=data.len()].copy_from_slice(data);
    let inner = sha1(&parts[..=data.len()]);
    sha1(&[&opad, &inner])
}

/// Multiplication in GF(2^8) with the AES polynomial, in constant time.
fn gf_mul(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut p) = (a, b, 0u8);
    for _ in 0..8 {
        p ^= a & 0u8.wrapping_sub(b & 1);
        a = (a << 1) ^ (0x1B & 0u8.wrapping_sub(a >> 7));
        b >>= 1;
    }
    p
}

/// The multiplicative inverse in GF(2^8), x^254 (0 for 0).
fn gf_inv(x: u8) -> u8 {
    let sq = |a: u8| gf_mul(a, a);
    let x2 = sq(x);
    let x3 = gf_mul(x2, x);
    let x12 = sq(sq(x3));
    let x15 = gf_mul(x12, x3);
    let x240 = sq(sq(sq(sq(x15))));
    gf_mul(gf_mul(x240, x12), x2)
}

fn sbox(x: u8) -> u8 {
    let b = gf_inv(x);
    b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63
}

fn inv_sbox(y: u8) -> u8 {
    gf_inv(y.rotate_left(1) ^ y.rotate_left(3) ^ y.rotate_left(6) ^ 0x05)
}

/// AES-128 (FIPS 197): the expanded key.
pub struct Aes128 {
    rk: [[u8; 16]; 11],
}

impl Aes128 {
    pub fn new(key: &[u8; 16]) -> Self {
        let mut rk = [[0u8; 16]; 11];
        rk[0] = *key;
        let mut rcon = 1u8;
        for r in 1..11 {
            let p = rk[r - 1];
            let mut t = [sbox(p[13]), sbox(p[14]), sbox(p[15]), sbox(p[12])];
            t[0] ^= rcon;
            rcon = gf_mul(rcon, 2);
            for i in 0..4 {
                for j in 0..4 {
                    let prev = if i == 0 { t[j] } else { rk[r][4 * (i - 1) + j] };
                    rk[r][4 * i + j] = p[4 * i + j] ^ prev;
                }
            }
        }
        Aes128 { rk }
    }

    pub fn encrypt(&self, s: &mut [u8; 16]) {
        xor16(s, &self.rk[0]);
        for r in 1..11 {
            for b in s.iter_mut() {
                *b = sbox(*b);
            }
            shift_rows(s);
            if r != 10 {
                mix_columns(s);
            }
            xor16(s, &self.rk[r]);
        }
    }

    pub fn decrypt(&self, s: &mut [u8; 16]) {
        xor16(s, &self.rk[10]);
        for r in (0..10).rev() {
            inv_shift_rows(s);
            for b in s.iter_mut() {
                *b = inv_sbox(*b);
            }
            xor16(s, &self.rk[r]);
            if r != 0 {
                inv_mix_columns(s);
            }
        }
    }
}

fn xor16(s: &mut [u8; 16], k: &[u8; 16]) {
    for (a, b) in s.iter_mut().zip(k) {
        *a ^= b;
    }
}

/// Byte `r + 4c` is row r of column c.
fn shift_rows(s: &mut [u8; 16]) {
    let t = *s;
    for c in 0..4 {
        for r in 0..4 {
            s[r + 4 * c] = t[r + 4 * ((c + r) % 4)];
        }
    }
}

fn inv_shift_rows(s: &mut [u8; 16]) {
    let t = *s;
    for c in 0..4 {
        for r in 0..4 {
            s[r + 4 * ((c + r) % 4)] = t[r + 4 * c];
        }
    }
}

fn mix_columns(s: &mut [u8; 16]) {
    for c in s.chunks_exact_mut(4) {
        let a = [c[0], c[1], c[2], c[3]];
        for i in 0..4 {
            c[i] = gf_mul(a[i], 2) ^ gf_mul(a[(i + 1) % 4], 3) ^ a[(i + 2) % 4] ^ a[(i + 3) % 4];
        }
    }
}

fn inv_mix_columns(s: &mut [u8; 16]) {
    for c in s.chunks_exact_mut(4) {
        let a = [c[0], c[1], c[2], c[3]];
        for i in 0..4 {
            c[i] = gf_mul(a[i], 14) ^ gf_mul(a[(i + 1) % 4], 11) ^ gf_mul(a[(i + 2) % 4], 13) ^ gf_mul(a[(i + 3) % 4], 9);
        }
    }
}

/// Doubling in GF(2^128) for the CMAC subkeys.
fn dbl(b: &[u8; 16]) -> [u8; 16] {
    let mut o = [0u8; 16];
    for i in 0..16 {
        o[i] = b[i] << 1 | if i < 15 { b[i + 1] >> 7 } else { 0 };
    }
    o[15] ^= 0x87 & 0u8.wrapping_sub(b[0] >> 7);
    o
}

/// AES-128-CMAC (RFC 4493).
pub fn aes_cmac(key: &[u8; 16], m: &[u8]) -> [u8; 16] {
    let aes = Aes128::new(key);
    let mut l = [0u8; 16];
    aes.encrypt(&mut l);
    let k1 = dbl(&l);
    let k2 = dbl(&k1);
    let n = m.len().div_ceil(16).max(1);
    let mut x = [0u8; 16];
    for i in 0..n {
        let blk = &m[16 * i..m.len().min(16 * i + 16)];
        let mut y = [0u8; 16];
        y[..blk.len()].copy_from_slice(blk);
        if i == n - 1 {
            if blk.len() == 16 {
                xor16(&mut y, &k1);
            } else {
                y[blk.len()] = 0x80;
                xor16(&mut y, &k2);
            }
        }
        xor16(&mut x, &y);
        aes.encrypt(&mut x);
    }
    x
}

const WRAP_IV: [u8; 8] = [0xA6; 8];

/// AES key unwrap (RFC 3394) of `c` (8n + 8 bytes) into `out` (8n
/// bytes); false if the integrity check fails.
pub fn aes_unwrap(kek: &[u8; 16], c: &[u8], out: &mut [u8]) -> bool {
    if c.len() < 24 || c.len() % 8 != 0 || out.len() != c.len() - 8 {
        return false;
    }
    let aes = Aes128::new(kek);
    let n = out.len() / 8;
    let mut a = [0u8; 8];
    a.copy_from_slice(&c[..8]);
    out.copy_from_slice(&c[8..]);
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let t = (n * j + i) as u64;
            let mut b = [0u8; 16];
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                b[k] = a[k] ^ x;
            }
            b[8..].copy_from_slice(&out[8 * (i - 1)..8 * i]);
            aes.decrypt(&mut b);
            a.copy_from_slice(&b[..8]);
            out[8 * (i - 1)..8 * i].copy_from_slice(&b[8..]);
        }
    }
    ct_eq(&a, &WRAP_IV)
}

/// AES key wrap (RFC 3394) of `p` (8n bytes, n >= 2) into `out` (8n + 8).
pub fn aes_wrap(kek: &[u8; 16], p: &[u8], out: &mut [u8]) {
    let aes = Aes128::new(kek);
    let n = p.len() / 8;
    let mut a = WRAP_IV;
    out[8..].copy_from_slice(p);
    for j in 0..6 {
        for i in 1..=n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&out[8 * i..8 * i + 8]);
            aes.encrypt(&mut b);
            let t = (n * j + i) as u64;
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                a[k] = b[k] ^ x;
            }
            out[8 * i..8 * i + 8].copy_from_slice(&b[8..]);
        }
    }
    out[..8].copy_from_slice(&a);
}

/// Equality without an early exit.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn sbox_values() {
        assert_eq!([sbox(0x00), sbox(0x01), sbox(0x53), sbox(0xFF)], [0x63, 0x7C, 0xED, 0x16]);
        for x in 0..=255u8 {
            assert_eq!(inv_sbox(sbox(x)), x);
        }
    }

    #[test]
    fn aes128_fips197() {
        let aes = Aes128::new(&hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap());
        let mut b: [u8; 16] = hex("00112233445566778899aabbccddeeff").try_into().unwrap();
        aes.encrypt(&mut b);
        assert_eq!(b.to_vec(), hex("69c4e0d86a7b0430d8cdb78070b4c55a"));
        aes.decrypt(&mut b);
        assert_eq!(b.to_vec(), hex("00112233445566778899aabbccddeeff"));
    }

    #[test]
    fn sha1_and_hmac() {
        assert_eq!(sha1(&[b"abc"]).to_vec(), hex("a9993e364706816aba3e25717850c26c9cd0d89d"));
        let long = [b'a'; 1000];
        assert_eq!(sha1(&[&long[..500], &long[500..]]), sha1(&[&long]));
        // RFC 2202, cases 1 and 2.
        assert_eq!(hmac_sha1(&[0x0b; 20], &[b"Hi There"]).to_vec(), hex("b617318655057264e28bc0b6fb378c8ef146be00"));
        assert_eq!(
            hmac_sha1(b"Jefe", &[b"what do ya ", b"want for nothing?"]).to_vec(),
            hex("effcdf6ae5eb2fa2d27416d5f184df9c259a7c79")
        );
    }

    #[test]
    fn cmac_rfc4493() {
        let k: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        assert_eq!(aes_cmac(&k, &[]).to_vec(), hex("bb1d6929e95937287fa37d129b756746"));
        assert_eq!(aes_cmac(&k, &hex("6bc1bee22e409f96e93d7e117393172a")).to_vec(), hex("070a16b46b4d4144f79bdd9dd04a287c"));
        let m40 = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411");
        assert_eq!(aes_cmac(&k, &m40).to_vec(), hex("dfa66747de9ae63030ca32611497c827"));
    }

    #[test]
    fn key_wrap_rfc3394() {
        let kek: [u8; 16] = hex("000102030405060708090A0B0C0D0E0F").try_into().unwrap();
        let p = hex("00112233445566778899AABBCCDDEEFF");
        let c = hex("1FA68B0A8112B447AEF34BD8FB5A7B829D3E862371D2CFE5");
        let mut w = [0u8; 24];
        aes_wrap(&kek, &p, &mut w);
        assert_eq!(w.to_vec(), c);
        let mut u = [0u8; 16];
        assert!(aes_unwrap(&kek, &c, &mut u));
        assert_eq!(u.to_vec(), p);
        let mut bad = c.clone();
        bad[20] ^= 1;
        assert!(!aes_unwrap(&kek, &bad, &mut u));
    }
}
