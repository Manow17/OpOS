//! RSA's public half (RFC 8017): raising to the public exponent, and the
//! check of PKCS #1 v1.5 signatures. It handles no secrets, so nothing here
//! is constant-time; it makes no signatures and no keys.
//!
//! Numbers are arrays of 64-bit limbs, the lowest first. Multiplication is
//! Montgomery's: a product is reduced by adding multiples of the modulus
//! that clear its low limbs, never by a division.

use crate::hash::{Algorithm, hash};

/// The longest modulus: 16384 bits.
pub const MAX_BYTES: usize = 2048;
/// The shortest modulus that is taken: 512 bits.
const MIN_BYTES: usize = 64;
const LIMBS: usize = MAX_BYTES / 8;

type Number = [u64; LIMBS];

/// A public key: modulus and exponent, checked to be usable.
#[derive(Clone)]
pub struct PublicKey {
    modulus: Number,
    /// The modulus's length in bytes and in limbs.
    bytes: usize,
    limbs: usize,
    exponent: u64,
    /// -1 / modulus modulo 2^64.
    inverse: u64,
}

/// The big-endian number `bytes`; it fits.
fn number(bytes: &[u8]) -> Number {
    let mut n = [0; LIMBS];
    for (limb, chunk) in n.iter_mut().zip(bytes.rchunks(8)) {
        *limb = chunk.iter().fold(0, |v, &b| v << 8 | u64::from(b));
    }
    n
}

/// Takes `b` from `a`; whether it was too large (the result is then a
/// borrow of 2^64^len higher).
fn subtract(a: &mut [u64], b: &[u64]) -> bool {
    let mut borrow = false;
    for (a, &b) in a.iter_mut().zip(b) {
        let (d, b1) = a.overflowing_sub(b);
        let (d, b2) = d.overflowing_sub(u64::from(borrow));
        (*a, borrow) = (d, b1 | b2);
    }
    borrow
}

fn less(a: &[u64], b: &[u64]) -> bool {
    a.iter().rev().lt(b.iter().rev())
}

impl PublicKey {
    /// A key of big-endian numbers. None for a modulus that is even, too
    /// short or too long, and for an exponent that is even, below 3 or
    /// longer than 64 bits: no key is made so.
    pub fn new(modulus: &[u8], exponent: &[u8]) -> Option<PublicKey> {
        let strip = |n: &'_ [u8]| n.iter().take_while(|&&b| b == 0).count();
        let (modulus, exponent) = (&modulus[strip(modulus)..], &exponent[strip(exponent)..]);
        if !(MIN_BYTES..=MAX_BYTES).contains(&modulus.len()) || modulus[modulus.len() - 1] & 1 == 0 || exponent.len() > 8 {
            return None;
        }
        let e = exponent.iter().fold(0, |v, &b| v << 8 | u64::from(b));
        if e < 3 || e & 1 == 0 {
            return None;
        }
        let n = number(modulus);
        // Newton's steps double the right bits: 5, 10, 20, 40, 80.
        let mut inverse = n[0].wrapping_mul(3) ^ 2;
        for _ in 0..4 {
            inverse = inverse.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(inverse)));
        }
        Some(PublicKey { modulus: n, bytes: modulus.len(), limbs: modulus.len().div_ceil(8), exponent: e, inverse: inverse.wrapping_neg() })
    }

    /// The modulus's length in bytes, which is a signature's.
    pub fn len(&self) -> usize {
        self.bytes
    }

    /// a * b / 2^(64 * limbs) modulo the modulus; both are below it.
    fn multiply(&self, a: &Number, b: &Number) -> Number {
        let (k, n) = (self.limbs, &self.modulus);
        // The sum stays below twice the modulus: one more limb is enough.
        let mut t = [0u64; LIMBS + 1];
        let mut top = 0u64;
        for &x in &a[..k] {
            let (mut carry, mut over) = (0u128, 0u128);
            let clear = t[0].wrapping_add(x.wrapping_mul(b[0])).wrapping_mul(self.inverse);
            for j in 0..k {
                let p = u128::from(t[j]) + u128::from(x) * u128::from(b[j]) + carry;
                carry = p >> 64;
                let q = u128::from(p as u64) + u128::from(clear) * u128::from(n[j]) + over;
                over = q >> 64;
                if j > 0 {
                    t[j - 1] = q as u64;
                }
            }
            let sum = u128::from(top) + carry + over;
            t[k - 1] = sum as u64;
            top = (sum >> 64) as u64;
        }
        let mut out = [0; LIMBS];
        out[..k].copy_from_slice(&t[..k]);
        if top != 0 || !less(&out[..k], &n[..k]) {
            subtract(&mut out[..k], &n[..k]);
        }
        out
    }

    /// 2^(128 * limbs) modulo the modulus, which brings a number into
    /// Montgomery's form: doubled from 1, bit by bit.
    fn square_of_form(&self) -> Number {
        let (k, n) = (self.limbs, &self.modulus);
        let mut r = [0u64; LIMBS];
        r[0] = 1;
        for _ in 0..128 * k {
            let mut carry = 0;
            for limb in &mut r[..k] {
                (*limb, carry) = (*limb << 1 | carry, *limb >> 63);
            }
            if carry != 0 || !less(&r[..k], &n[..k]) {
                subtract(&mut r[..k], &n[..k]);
            }
        }
        r
    }

    /// `input` to the power of the exponent, as many bytes as the modulus;
    /// both are big-endian. None if `input` is not below the modulus or
    /// `out` is too short.
    pub fn raise<'a>(&self, input: &[u8], out: &'a mut [u8]) -> Option<&'a [u8]> {
        let out = out.get_mut(..self.bytes)?;
        if input.len() != self.bytes {
            return None;
        }
        let x = number(input);
        if !less(&x[..self.limbs], &self.modulus[..self.limbs]) {
            return None;
        }
        let x = self.multiply(&x, &self.square_of_form());
        let mut power = x;
        for bit in (0..self.exponent.ilog2()).rev() {
            power = self.multiply(&power, &power);
            if self.exponent >> bit & 1 != 0 {
                power = self.multiply(&power, &x);
            }
        }
        let mut one = [0; LIMBS];
        one[0] = 1;
        let power = self.multiply(&power, &one);
        for (chunk, limb) in out.rchunks_mut(8).zip(power) {
            let bytes = limb.to_be_bytes();
            chunk.copy_from_slice(&bytes[8 - chunk.len()..]);
        }
        Some(out)
    }

    /// Whether `signature` is this key's PKCS #1 v1.5 signature of a
    /// message whose digest by `algorithm` is `digest`.
    pub fn verifies(&self, algorithm: Algorithm, digest: &[u8], signature: &[u8]) -> bool {
        let mut room = [0; MAX_BYTES];
        let Some(found) = self.raise(signature, &mut room) else { return false };
        let prefix = prefix(algorithm);
        let tail = prefix.len() + digest.len();
        // 0, 1, at least eight bytes FF, 0, the prefix, the digest: compared
        // whole, so nothing can hide between the parts.
        if digest.len() != algorithm.digest_len() || found.len() < tail + 11 {
            return false;
        }
        let (padding, info) = found.split_at(found.len() - tail);
        let (kind, padding) = padding.split_at(2);
        let (end, ones) = padding.split_last().unwrap_or((&1, &[]));
        kind == [0, 1] && *end == 0 && ones.iter().all(|&b| b == 0xFF) && info.starts_with(prefix) && info[prefix.len()..] == *digest
    }

    /// [`Self::verifies`] for the message itself.
    pub fn verifies_message(&self, algorithm: Algorithm, message: &[u8], signature: &[u8]) -> bool {
        self.verifies(algorithm, hash(algorithm, message).as_bytes(), signature)
    }
}

/// What stands before the digest: the DigestInfo of RFC 8017, 9.2.
fn prefix(algorithm: Algorithm) -> &'static [u8] {
    match algorithm {
        Algorithm::Md5 => &[0x30, 0x20, 0x30, 0x0c, 0x06, 0x08, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x05, 0x05, 0x00, 0x04, 0x10],
        Algorithm::Sha1 => &[0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14],
        Algorithm::Sha256 => &[0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20],
        Algorithm::Sha384 => &[0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30],
        Algorithm::Sha512 => &[0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40],
    }
}

#[cfg(test)]
#[path = "tests/rsa.rs"]
mod tests;
