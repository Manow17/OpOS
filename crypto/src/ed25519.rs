//! Ed25519 as RFC 8032 defines it (sections 5.1.1 to 5.1.7): public keys
//! from 32-byte seeds, signatures, and their verification.
//!
//! * The field is the integers modulo p = 2^255 - 19, held in five limbs
//!   of 51 bits ([`Fe`]); products are 128-bit.
//! * Points are in extended homogeneous coordinates (X : Y : Z : T) with
//!   RFC 8032 section 5.1.4's addition and doubling formulas, which are
//!   complete for this curve (a = -1, d not a square): no input needs a
//!   special case.
//! * Scalars are reduced modulo the group order L bit by bit (a doubling
//!   and a conditional subtraction for each of 512 bits), which is slow
//!   next to the usual reductions but plainly right and branch-free.
//!
//! What touches secrets (the seed's hash, the secret scalar, the nonce
//! `r`) runs in constant time: the field's arithmetic has no branch or
//! memory index that depends on values, the scalar multiplication adds and
//! selects with masks for every bit whatever its value, and the reduction
//! subtracts L or not with a mask. Verification handles public data only
//! and uses the same code.
//!
//! Verification follows section 5.1.7: `R` and `A` must decode (a
//! y-coordinate of p or more, or an x that does not exist, refuses the
//! signature), `S` must be less than L, and the check is the cofactored
//! group equation [8][S]B = [8]R + [8][k]A.

use crate::sha512::{Sha512, sha512};

/// A secret key (the seed of RFC 8032), a public key and a signature's
/// lengths.
pub const SEED_LEN: usize = 32;
pub const PUBLIC_KEY_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;

const MASK: u64 = (1 << 51) - 1;

/// An element of the field, `l[0] + l[1] 2^51 + ... + l[4] 2^204`. Every
/// operation returns limbs below 2^52, which the next one may take.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fe([u64; 5]);

impl Fe {
    pub(crate) const ZERO: Fe = Fe([0; 5]);
    pub(crate) const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    pub(crate) fn from_u64(v: u64) -> Fe {
        carry([v & MASK, v >> 51, 0, 0, 0])
    }

    /// The 255 low bits of `b` (little-endian), not reduced.
    pub(crate) fn from_bytes(b: &[u8; 32]) -> Fe {
        let at = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        Fe([at(0) & MASK, (at(6) >> 3) & MASK, (at(12) >> 6) & MASK, (at(19) >> 1) & MASK, (at(24) >> 12) & MASK])
    }

    /// The canonical encoding: the value reduced below p, little-endian.
    pub(crate) fn to_bytes(self) -> [u8; 32] {
        let mut h = carry(self.0).0;
        // h < 2^255 + 2^20 now; q is 1 when h >= p.
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;
        h[0] += 19 * q;
        h[1] += h[0] >> 51;
        h[0] &= MASK;
        h[2] += h[1] >> 51;
        h[1] &= MASK;
        h[3] += h[2] >> 51;
        h[2] &= MASK;
        h[4] += h[3] >> 51;
        h[3] &= MASK;
        h[4] &= MASK;
        let w = [h[0] | h[1] << 51, h[1] >> 13 | h[2] << 38, h[2] >> 26 | h[3] << 25, h[3] >> 39 | h[4] << 12];
        let mut out = [0u8; 32];
        for (o, v) in out.chunks_exact_mut(8).zip(w) {
            o.copy_from_slice(&v.to_le_bytes());
        }
        out
    }

    pub(crate) fn add(self, o: Fe) -> Fe {
        let (a, b) = (self.0, o.0);
        carry([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3], a[4] + b[4]])
    }

    /// `self - o`, as `self + 4p - o` (every limb of `o` is below 4p's).
    pub(crate) fn sub(self, o: Fe) -> Fe {
        const P4_0: u64 = 4 * ((1 << 51) - 19);
        const P4: u64 = 4 * ((1 << 51) - 1);
        let (a, b) = (self.0, o.0);
        carry([a[0] + P4_0 - b[0], a[1] + P4 - b[1], a[2] + P4 - b[2], a[3] + P4 - b[3], a[4] + P4 - b[4]])
    }

    pub(crate) fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

    pub(crate) fn mul(self, o: Fe) -> Fe {
        let (a, b) = (self.0, o.0);
        let m = |x: u64, y: u64| u128::from(x) * u128::from(y);
        let (b1, b2, b3, b4) = (b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19);
        let r0 = m(a[0], b[0]) + m(a[1], b4) + m(a[2], b3) + m(a[3], b2) + m(a[4], b1);
        let r1 = m(a[0], b[1]) + m(a[1], b[0]) + m(a[2], b4) + m(a[3], b3) + m(a[4], b2);
        let r2 = m(a[0], b[2]) + m(a[1], b[1]) + m(a[2], b[0]) + m(a[3], b4) + m(a[4], b3);
        let r3 = m(a[0], b[3]) + m(a[1], b[2]) + m(a[2], b[1]) + m(a[3], b[0]) + m(a[4], b4);
        let r4 = m(a[0], b[4]) + m(a[1], b[3]) + m(a[2], b[2]) + m(a[3], b[1]) + m(a[4], b[0]);
        let m51 = u128::from(MASK);
        let mut r = [r0, r1, r2, r3, r4];
        for i in 0..4 {
            r[i + 1] += r[i] >> 51;
            r[i] &= m51;
        }
        let c = r[4] >> 51;
        r[4] &= m51;
        r[0] += c * 19;
        r[1] += r[0] >> 51;
        r[0] &= m51;
        Fe([r[0] as u64, r[1] as u64, r[2] as u64, r[3] as u64, r[4] as u64])
    }

    pub(crate) fn square(self) -> Fe {
        self.mul(self)
    }

    /// `self` to the power `e` (little-endian bytes; a public exponent,
    /// always the same one for each use).
    fn pow(self, e: &[u8; 32]) -> Fe {
        let mut r = Fe::ONE;
        for i in (0..256).rev() {
            r = r.square();
            if (e[i / 8] >> (i % 8)) & 1 == 1 {
                r = r.mul(self);
            }
        }
        r
    }

    /// The inverse, `self^(p - 2)` (0 for 0).
    pub(crate) fn invert(self) -> Fe {
        let mut e = [0xFF; 32];
        e[0] = 0xEB;
        e[31] = 0x7F;
        self.pow(&e)
    }

    /// `self^((p - 5) / 8)`, for square roots.
    fn pow_p58(self) -> Fe {
        let mut e = [0xFF; 32];
        e[0] = 0xFD;
        e[31] = 0x0F;
        self.pow(&e)
    }

    pub(crate) fn eq(self, o: Fe) -> bool {
        ct_eq(&self.to_bytes(), &o.to_bytes())
    }

    pub(crate) fn is_negative(self) -> u8 {
        self.to_bytes()[0] & 1
    }

    /// `a` when `choose` is 0, `b` when it is 1, without a branch.
    pub(crate) fn select(a: Fe, b: Fe, choose: u64) -> Fe {
        let m = 0u64.wrapping_sub(choose);
        let mut r = [0u64; 5];
        for i in 0..5 {
            r[i] = a.0[i] ^ (m & (a.0[i] ^ b.0[i]));
        }
        Fe(r)
    }
}

/// Carries every limb into the next (the top one's into the bottom times
/// 19); limbs below 2^64 in, below 2^52 out.
fn carry(mut l: [u64; 5]) -> Fe {
    for i in 0..4 {
        l[i + 1] += l[i] >> 51;
        l[i] &= MASK;
    }
    let c = l[4] >> 51;
    l[4] &= MASK;
    l[0] += c * 19;
    l[1] += l[0] >> 51;
    l[0] &= MASK;
    Fe(l)
}

/// Equality of byte strings in time that depends only on their length.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    core::hint::black_box(d) == 0
}

/// The curve's constants, computed from their definitions (section 5.1).
struct Constants {
    /// d = -121665 / 121666 and 2d.
    d2: Fe,
    d: Fe,
    /// A square root of -1: 2^((p - 1) / 4).
    sqrt_m1: Fe,
    base: Point,
}

fn constants() -> Constants {
    let d = Fe::from_u64(121665).neg().mul(Fe::from_u64(121666).invert());
    let mut e = [0xFF; 32];
    e[0] = 0xFB;
    e[31] = 0x1F;
    let sqrt_m1 = Fe::from_u64(2).pow(&e);
    // B: y = 4/5, x the even root.
    let y = Fe::from_u64(4).mul(Fe::from_u64(5).invert());
    let base = Point::decode_with(&y.to_bytes(), d, sqrt_m1).expect("the base point");
    Constants { d2: d.add(d), d, sqrt_m1, base }
}

/// A point in extended homogeneous coordinates: x = X/Z, y = Y/Z, xy = T/Z.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Point = Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO };

    /// Section 5.1.3's decoding; None when the bytes are no point.
    fn decode_with(b: &[u8; 32], d: Fe, sqrt_m1: Fe) -> Option<Point> {
        let x0 = b[31] >> 7;
        let mut yb = *b;
        yb[31] &= 0x7F;
        let y = Fe::from_bytes(&yb);
        // y must be below p.
        if !ct_eq(&y.to_bytes(), &yb) {
            return None;
        }
        let yy = y.square();
        let u = yy.sub(Fe::ONE);
        let v = d.mul(yy).add(Fe::ONE);
        let v3 = v.square().mul(v);
        let v7 = v3.square().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v7).pow_p58());
        let vxx = v.mul(x.square());
        if vxx.eq(u) {
        } else if vxx.eq(u.neg()) {
            x = x.mul(sqrt_m1);
        } else {
            return None;
        }
        if x.eq(Fe::ZERO) && x0 == 1 {
            return None;
        }
        if x.is_negative() != x0 {
            x = x.neg();
        }
        Some(Point { x, y, z: Fe::ONE, t: x.mul(y) })
    }

    /// Section 5.1.2's encoding.
    fn encode(&self) -> [u8; 32] {
        let zi = self.z.invert();
        let (x, y) = (self.x.mul(zi), self.y.mul(zi));
        let mut out = y.to_bytes();
        out[31] |= x.is_negative() << 7;
        out
    }

    fn add(&self, o: &Point, d2: Fe) -> Point {
        let a = self.y.sub(self.x).mul(o.y.sub(o.x));
        let b = self.y.add(self.x).mul(o.y.add(o.x));
        let c = self.t.mul(d2).mul(o.t);
        let dd = self.z.add(self.z).mul(o.z);
        let (e, f, g, h) = (b.sub(a), dd.sub(c), dd.add(c), b.add(a));
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    fn double(&self) -> Point {
        let a = self.x.square();
        let b = self.y.square();
        let zz = self.z.square();
        let c = zz.add(zz);
        let h = a.add(b);
        let e = h.sub(self.x.add(self.y).square());
        let g = a.sub(b);
        let f = c.add(g);
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    fn neg(&self) -> Point {
        Point { x: self.x.neg(), y: self.y, z: self.z, t: self.t.neg() }
    }

    fn select(a: &Point, b: &Point, choose: u64) -> Point {
        Point { x: Fe::select(a.x, b.x, choose), y: Fe::select(a.y, b.y, choose), z: Fe::select(a.z, b.z, choose), t: Fe::select(a.t, b.t, choose) }
    }

    /// `[k]self` for a little-endian scalar `k` of up to 256 bits: a
    /// doubling and an addition for every bit, the sum kept or not with a
    /// mask (constant time).
    fn mul(&self, k: &[u8; 32], d2: Fe) -> Point {
        let mut q = Point::IDENTITY;
        for i in (0..256).rev() {
            q = q.double();
            let r = q.add(self, d2);
            q = Point::select(&q, &r, u64::from((k[i / 8] >> (i % 8)) & 1));
        }
        q
    }

    /// Whether two points are the same (X1 Z2 = X2 Z1 and Y1 Z2 = Y2 Z1).
    fn same(&self, o: &Point) -> bool {
        self.x.mul(o.z).eq(o.x.mul(self.z)) & self.y.mul(o.z).eq(o.y.mul(self.z))
    }
}

/// The group order L = 2^252 + 27742317777372353535851937790883648493,
/// in 64-bit limbs, least significant first.
const L: [u64; 4] = [0x5812_631A_5CF5_D3ED, 0x14DE_F9DE_A2F7_9CD6, 0, 0x1000_0000_0000_0000];

/// A 512-bit little-endian number reduced modulo L: for each bit from the
/// top, `r = 2r + bit`, minus L when that is at least L (by mask).
fn reduce(n: &[u8; 64]) -> [u8; 32] {
    let mut r = [0u64; 4];
    for i in (0..512).rev() {
        let bit = u64::from((n[i / 8] >> (i % 8)) & 1);
        // r < L < 2^253, so 2r + 1 fits.
        let mut s = [0u64; 4];
        s[0] = r[0] << 1 | bit;
        for j in 1..4 {
            s[j] = r[j] << 1 | r[j - 1] >> 63;
        }
        // t = s - L, and whether that borrowed.
        let mut t = [0u64; 4];
        let mut borrow = 0u64;
        for j in 0..4 {
            let (d1, b1) = s[j].overflowing_sub(L[j]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            t[j] = d2;
            borrow = u64::from(b1 | b2);
        }
        // Keep s when s < L (it borrowed), else t.
        let keep_s = 0u64.wrapping_sub(borrow);
        for j in 0..4 {
            r[j] = (s[j] & keep_s) | (t[j] & !keep_s);
        }
    }
    let mut out = [0u8; 32];
    for (o, v) in out.chunks_exact_mut(8).zip(r) {
        o.copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// `(a b + c) mod L` for 256-bit little-endian numbers.
fn mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let limbs = |x: &[u8; 32]| -> [u64; 4] { core::array::from_fn(|i| u64::from_le_bytes(x[i * 8..i * 8 + 8].try_into().unwrap())) };
    let (a, b, c) = (limbs(a), limbs(b), limbs(c));
    let mut p = [0u64; 9];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let v = u128::from(a[i]) * u128::from(b[j]) + u128::from(p[i + j]) + carry;
            p[i + j] = v as u64;
            carry = v >> 64;
        }
        p[i + 4] = carry as u64;
    }
    let mut carry = 0u128;
    for (i, pi) in p.iter_mut().enumerate() {
        let v = u128::from(*pi) + u128::from(if i < 4 { c[i] } else { 0 }) + carry;
        *pi = v as u64;
        carry = v >> 64;
    }
    let mut n = [0u8; 64];
    for i in 0..8 {
        n[i * 8..i * 8 + 8].copy_from_slice(&p[i].to_le_bytes());
    }
    reduce(&n)
}

/// Whether a little-endian 256-bit number is below L.
fn below_l(s: &[u8; 32]) -> bool {
    for i in (0..4).rev() {
        let v = u64::from_le_bytes(s[i * 8..i * 8 + 8].try_into().unwrap());
        if v != L[i] {
            return v < L[i];
        }
    }
    false
}

/// A key pair from a seed (section 5.1.5): the secret scalar, the prefix
/// for nonces and the public key.
pub struct Keypair {
    scalar: [u8; 32],
    prefix: [u8; 32],
    public: [u8; PUBLIC_KEY_LEN],
}

impl Drop for Keypair {
    fn drop(&mut self) {
        self.scalar = [0; 32];
        self.prefix = [0; 32];
        core::hint::black_box(&self.scalar);
        core::hint::black_box(&self.prefix);
    }
}

impl Keypair {
    /// The key pair of a 32-byte secret seed.
    pub fn from_seed(seed: &[u8; SEED_LEN]) -> Keypair {
        let mut h = sha512(seed);
        let mut scalar: [u8; 32] = h[..32].try_into().unwrap();
        scalar[0] &= 248;
        scalar[31] &= 127;
        scalar[31] |= 64;
        let prefix: [u8; 32] = h[32..].try_into().unwrap();
        h = [0; 64];
        core::hint::black_box(&h);
        let k = constants();
        let public = k.base.mul(&scalar, k.d2).encode();
        Keypair { scalar, prefix, public }
    }

    pub fn public(&self) -> [u8; PUBLIC_KEY_LEN] {
        self.public
    }

    /// The signature of `msg` (section 5.1.6).
    pub fn sign(&self, msg: &[u8]) -> [u8; SIGNATURE_LEN] {
        let k = constants();
        let mut hr = Sha512::new();
        hr.update(&self.prefix);
        hr.update(msg);
        let mut rh = hr.finish();
        let mut r = reduce(&rh);
        rh = [0; 64];
        core::hint::black_box(&rh);
        let big_r = k.base.mul(&r, k.d2).encode();
        let mut hk = Sha512::new();
        hk.update(&big_r);
        hk.update(&self.public);
        hk.update(msg);
        let kk = reduce(&hk.finish());
        let s = mul_add(&kk, &self.scalar, &r);
        r = [0; 32];
        core::hint::black_box(&r);
        let mut sig = [0u8; SIGNATURE_LEN];
        sig[..32].copy_from_slice(&big_r);
        sig[32..].copy_from_slice(&s);
        sig
    }
}

/// Whether `sig` is `public`'s signature of `msg` (section 5.1.7).
pub fn verify(public: &[u8; PUBLIC_KEY_LEN], msg: &[u8], sig: &[u8; SIGNATURE_LEN]) -> bool {
    let k = constants();
    let Some(a) = Point::decode_with(public, k.d, k.sqrt_m1) else { return false };
    let r_bytes: [u8; 32] = sig[..32].try_into().unwrap();
    let Some(r) = Point::decode_with(&r_bytes, k.d, k.sqrt_m1) else { return false };
    let s: [u8; 32] = sig[32..].try_into().unwrap();
    if !below_l(&s) {
        return false;
    }
    let mut h = Sha512::new();
    h.update(&r_bytes);
    h.update(public);
    h.update(msg);
    let kk = reduce(&h.finish());
    // [8][S]B = [8]R + [8][k]A, as [8]([S]B - [k]A - R) = identity.
    let sb = k.base.mul(&s, k.d2);
    let ka = a.mul(&kk, k.d2);
    let diff = sb.add(&ka.neg(), k.d2).add(&r.neg(), k.d2);
    let eight = diff.double().double().double();
    eight.same(&Point::IDENTITY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha512::tests::hex;

    /// A decimal number as 32 little-endian bytes.
    fn decimal(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for d in s.bytes() {
            let mut carry = u32::from(d - b'0');
            for b in out.iter_mut() {
                let v = u32::from(*b) * 10 + carry;
                *b = v as u8;
                carry = v >> 8;
            }
            assert_eq!(carry, 0);
        }
        out
    }

    fn arr<const N: usize>(s: &str) -> [u8; N] {
        hex(s).try_into().unwrap()
    }

    /// RFC 8032 section 7.1's vectors: TEST 1, 2, 3, 1024 and SHA(abc).
    #[test]
    fn rfc8032_vectors() {
        for (name, seed, public, msg, sig) in VECTORS {
            let kp = Keypair::from_seed(&arr(seed));
            assert_eq!(kp.public().to_vec(), hex(public), "{name}: public key");
            let m = hex(msg);
            let s = kp.sign(&m);
            assert_eq!(s.to_vec(), hex(sig), "{name}: signature");
            assert!(verify(&kp.public(), &m, &s), "{name}: verification");
        }
    }

    /// Any one bit changed in the message, the key or the signature
    /// refuses it.
    #[test]
    fn altered_bits_are_refused() {
        let kp = Keypair::from_seed(&arr(VECTORS[2].1));
        let msg = b"a package's digest, say".to_vec();
        let sig = kp.sign(&msg);
        let public = kp.public();
        assert!(verify(&public, &msg, &sig));
        for i in 0..msg.len() * 8 {
            let mut m = msg.clone();
            m[i / 8] ^= 1 << (i % 8);
            assert!(!verify(&public, &m, &sig), "message bit {i}");
        }
        for i in 0..SIGNATURE_LEN * 8 {
            let mut s = sig;
            s[i / 8] ^= 1 << (i % 8);
            assert!(!verify(&public, &msg, &s), "signature bit {i}");
        }
        for i in 0..PUBLIC_KEY_LEN * 8 {
            let mut p = public;
            p[i / 8] ^= 1 << (i % 8);
            assert!(!verify(&p, &msg, &sig), "key bit {i}");
        }
        assert!(!verify(&public, b"", &sig));
        let other = Keypair::from_seed(&[7; 32]);
        assert!(!verify(&other.public(), &msg, &sig), "another key");
    }

    /// S + L (the same S modulo L, but not below L) is refused, as section
    /// 5.1.7 requires; so are encodings of y at or above p.
    #[test]
    fn non_canonical_values_are_refused() {
        let kp = Keypair::from_seed(&arr(VECTORS[0].1));
        let sig = kp.sign(b"x");
        let mut s: [u8; 32] = sig[32..].try_into().unwrap();
        let mut carry = 0u16;
        let l: Vec<u8> = L.iter().flat_map(|v| v.to_le_bytes()).collect();
        for i in 0..32 {
            let v = u16::from(s[i]) + u16::from(l[i]) + carry;
            s[i] = v as u8;
            carry = v >> 8;
        }
        assert_eq!(carry, 0);
        let mut bad = sig;
        bad[32..].copy_from_slice(&s);
        assert!(!verify(&kp.public(), b"x", &bad));
        // y = p (encodes 0 non-canonically) and y = p + 1.
        let mut p = [0xFF; 32];
        p[0] = 0xED;
        p[31] = 0x7F;
        let c = constants();
        assert!(Point::decode_with(&p, c.d, c.sqrt_m1).is_none());
        p[0] = 0xEE;
        assert!(Point::decode_with(&p, c.d, c.sqrt_m1).is_none());
        // y = 1 with the sign bit: x = 0 cannot be negative.
        let mut one = [0u8; 32];
        one[0] = 1;
        assert!(Point::decode_with(&one, c.d, c.sqrt_m1).is_some());
        one[31] = 0x80;
        assert!(Point::decode_with(&one, c.d, c.sqrt_m1).is_none());
    }

    /// The base point is section 5.1's (its y and x in decimal there), and
    /// has order L.
    #[test]
    fn the_base_point() {
        let c = constants();
        let b = c.base.encode();
        assert_eq!(b.to_vec(), hex("5866666666666666666666666666666666666666666666666666666666666666"));
        let x = c.base.x.mul(c.base.z.invert()).to_bytes();
        let y = c.base.y.mul(c.base.z.invert()).to_bytes();
        assert_eq!(x, decimal("15112221349535400772501151409588531511454012693041857206046113283949847762202"));
        assert_eq!(y, decimal("46316835694926478169428394003475163141307993866256225615783033603165251855960"));
        let mut l = [0u8; 32];
        for (i, v) in L.iter().enumerate() {
            l[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        assert!(c.base.mul(&l, c.d2).same(&Point::IDENTITY));
        assert!(!c.base.same(&Point::IDENTITY));
        assert!(c.sqrt_m1.square().eq(Fe::ONE.neg()));
    }

    /// The field: reductions, inverses and the canonical encoding at p's
    /// edges.
    #[test]
    fn field_arithmetic() {
        let mut p = [0xFF; 32];
        p[0] = 0xED;
        p[31] = 0x7F;
        assert_eq!(Fe::from_bytes(&p).to_bytes(), [0; 32]);
        let mut p1 = p;
        p1[0] = 0xEE;
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(Fe::from_bytes(&p1).to_bytes(), one);
        let all = [0xFF; 32];
        // 2^255 - 1 (bit 255 dropped) = p + 18.
        let mut eighteen = [0u8; 32];
        eighteen[0] = 18;
        assert_eq!(Fe::from_bytes(&all).to_bytes(), eighteen);
        for v in [1u64, 2, 3, 19, 121666, u64::MAX] {
            let f = Fe::from_u64(v);
            assert!(f.mul(f.invert()).eq(Fe::ONE), "{v}");
            assert!(f.sub(f).eq(Fe::ZERO));
            assert!(f.add(f.neg()).eq(Fe::ZERO));
        }
        let big = Fe::from_bytes(&all).sub(Fe::ONE);
        assert!(big.add(Fe::ONE).eq(Fe::from_bytes(&all)));
        assert!(big.mul(big).eq(big.square()));
    }

    /// Scalar reduction against values worked out by hand: L reduces to 0,
    /// L + 5 to 5, 2^512 - 1's reduction is below L and consistent with
    /// `mul_add`.
    #[test]
    fn scalars() {
        let mut n = [0u8; 64];
        for (i, v) in L.iter().enumerate() {
            n[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(reduce(&n), [0; 32]);
        n[0] += 5;
        let mut five = [0u8; 32];
        five[0] = 5;
        assert_eq!(reduce(&n), five);
        let r = reduce(&[0xFF; 64]);
        assert!(below_l(&r));
        let mut two = [0u8; 32];
        two[0] = 2;
        let zero = [0u8; 32];
        // (r * 2 + 0) mod L = (r + r) mod L.
        let a = mul_add(&r, &two, &zero);
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(a, mul_add(&r, &one, &r));
    }

    type Vector = (&'static str, &'static str, &'static str, &'static str, &'static str);

    const VECTORS: &[Vector] = &[
        (
            "TEST 1",
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "TEST 2",
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
        (
            "TEST 3",
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            "af82",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        ),
        (
            "TEST 1024",
            "f5e5767cf153319517630f226876b86c8160cc583bc013744c6bf255f5cc0ee5",
            "278117fc144c72340f67d0f2316e8386ceffbf2b2428c9c51fef7c597f1d426e",
            include_str!("tests/rfc8032_test1024.txt"),
            "0aab4c900501b3e24d7cdf4663326a3a87df5e4843b2cbdb67cbf6e460fec350aa5371b1508f9f4528ecea23c436d94b5e8fcd4f681e30a6ac00a9704a188a03",
        ),
        (
            "TEST SHA(abc)",
            "833fe62409237b9d62ec77587520911e9a759cec1d19755b7da901b96dca3d42",
            "ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf",
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            "dc2a4459e7369633a52b1bf277839a00201009a3efbf3ecb69bea2186c26b58909351fc9ac90b3ecfdfbc7c66431e0303dca179c138ac17ad9bef1177331a704",
        ),
    ];
}
