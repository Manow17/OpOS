//! Galois/Counter Mode (NIST SP 800-38D) with AES: encryption with a tag
//! that proves the data and what goes with it.

use crate::aes::{Aes, BLOCK_LEN, Block, xor_blocks};

/// The length a nonce should have; others are hashed.
const NONCE_LEN: usize = 12;
/// The longest tag, and the shortest that is allowed.
pub const TAG_LEN: usize = BLOCK_LEN;
pub const MIN_TAG_LEN: usize = 12;

/// The product of two blocks in GF(2^128), whose bits go from the highest
/// of the first byte on. No step depends on the values.
fn multiply(a: u128, b: u128) -> u128 {
    const REDUCTION: u128 = 0xE1 << 120;
    let (mut product, mut power) = (0, b);
    for i in (0..128).rev() {
        product ^= power & (a >> i & 1).wrapping_neg();
        power = power >> 1 ^ REDUCTION & (power & 1).wrapping_neg();
    }
    product
}

/// GHASH in progress.
struct Hash {
    key: u128,
    sum: u128,
}

impl Hash {
    fn new(aes: &Aes) -> Hash {
        let mut key = [[0; BLOCK_LEN]];
        aes.encrypt(&mut key);
        Hash { key: u128::from_be_bytes(key[0]), sum: 0 }
    }

    /// Takes data in, filled up with zeros to whole blocks.
    fn update(&mut self, data: &[u8]) {
        for part in data.chunks(BLOCK_LEN) {
            let mut block = [0; BLOCK_LEN];
            block[..part.len()].copy_from_slice(part);
            self.sum = multiply(self.sum ^ u128::from_be_bytes(block), self.key);
        }
    }
}

/// The hash of two texts and their lengths in bits.
fn hash(aes: &Aes, first: &[u8], second: &[u8]) -> Block {
    let mut hash = Hash::new(aes);
    hash.update(first);
    hash.update(second);
    let bits = |data: &[u8]| 8 * data.len() as u128;
    hash.update(&(bits(first) << 64 | bits(second)).to_be_bytes());
    hash.sum.to_be_bytes()
}

/// What a nonce gives: the mask of the tag, and the counter that the data
/// starts with.
fn start(aes: &Aes, nonce: &[u8]) -> (Block, Block) {
    let mut counter = [0; BLOCK_LEN];
    if nonce.len() == NONCE_LEN {
        counter[..NONCE_LEN].copy_from_slice(nonce);
        counter[BLOCK_LEN - 1] = 1;
    } else {
        counter = hash(aes, &[], nonce);
    }
    let mut mask = [0; BLOCK_LEN];
    aes.apply_counter(&mut counter, &mut mask);
    (mask, counter)
}

/// Encrypts `data` in place; the result is the tag, of which a user may
/// keep the first bytes only. A nonce must never be used twice with a key.
pub fn encrypt(aes: &Aes, nonce: &[u8], associated: &[u8], data: &mut [u8]) -> Block {
    let (mask, mut counter) = start(aes, nonce);
    aes.apply_counter(&mut counter, data);
    xor_blocks(&hash(aes, associated, data), &mask)
}

/// Decrypts `data` in place if the tag is right; if not, the data stays
/// encrypted and the result is false.
#[must_use]
pub fn decrypt(aes: &Aes, nonce: &[u8], associated: &[u8], data: &mut [u8], wanted: &[u8]) -> bool {
    let (mask, mut counter) = start(aes, nonce);
    let right = xor_blocks(&hash(aes, associated, data), &mask);
    if !(MIN_TAG_LEN..=TAG_LEN).contains(&wanted.len()) || !equal(&right[..wanted.len()], wanted) {
        return false;
    }
    aes.apply_counter(&mut counter, data);
    true
}

/// Compares without telling by the time where the first difference is.
fn equal(a: &[u8], b: &[u8]) -> bool {
    let difference = a.iter().zip(b).fold(0, |sum, (a, b)| sum | (a ^ b));
    a.len() == b.len() && core::hint::black_box(difference) == 0
}

#[cfg(test)]
#[path = "tests/gcm.rs"]
mod tests;
