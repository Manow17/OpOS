//! The hash functions under one roof, for callers that choose one while
//! they run, and what is built on any of them: HMAC (RFC 2104, FIPS 198-1)
//! and PBKDF2 (RFC 8018 section 5.2).

use crate::md5::Md5;
use crate::sha1::Sha1;
use crate::sha256::Sha256;
use crate::sha384::Sha384;
use crate::sha512::Sha512;
use crate::{md5, sha1, sha256, sha384, sha512};

/// The longest digest.
pub const MAX_DIGEST_LEN: usize = sha512::DIGEST_LEN;
/// The longest block.
const MAX_BLOCK_LEN: usize = sha512::BLOCK_LEN;

/// A hash function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Algorithm {
    pub const ALL: [Algorithm; 5] = [Algorithm::Md5, Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha384, Algorithm::Sha512];

    /// The digest's length in bytes.
    pub const fn digest_len(self) -> usize {
        match self {
            Algorithm::Md5 => md5::DIGEST_LEN,
            Algorithm::Sha1 => sha1::DIGEST_LEN,
            Algorithm::Sha256 => sha256::DIGEST_LEN,
            Algorithm::Sha384 => sha384::DIGEST_LEN,
            Algorithm::Sha512 => sha512::DIGEST_LEN,
        }
    }

    /// The block's length in bytes.
    pub const fn block_len(self) -> usize {
        match self {
            Algorithm::Md5 => md5::BLOCK_LEN,
            Algorithm::Sha1 => sha1::BLOCK_LEN,
            Algorithm::Sha256 => sha256::BLOCK_LEN,
            Algorithm::Sha384 => sha384::BLOCK_LEN,
            Algorithm::Sha512 => sha512::BLOCK_LEN,
        }
    }
}

/// A digest: as many bytes as its algorithm gives.
#[derive(Clone, Copy)]
pub struct Digest {
    bytes: [u8; MAX_DIGEST_LEN],
    len: usize,
}

impl Digest {
    fn new(digest: &[u8]) -> Digest {
        let mut bytes = [0; MAX_DIGEST_LEN];
        bytes[..digest.len()].copy_from_slice(digest);
        Digest { bytes, len: digest.len() }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// A hash computation in progress.
#[derive(Clone)]
pub enum Hash {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
}

impl Hash {
    pub const fn new(algorithm: Algorithm) -> Hash {
        match algorithm {
            Algorithm::Md5 => Hash::Md5(Md5::new()),
            Algorithm::Sha1 => Hash::Sha1(Sha1::new()),
            Algorithm::Sha256 => Hash::Sha256(Sha256::new()),
            Algorithm::Sha384 => Hash::Sha384(Sha384::new()),
            Algorithm::Sha512 => Hash::Sha512(Sha512::new()),
        }
    }

    /// Takes the next bytes of the message.
    pub fn update(&mut self, data: &[u8]) {
        match self {
            Hash::Md5(h) => h.update(data),
            Hash::Sha1(h) => h.update(data),
            Hash::Sha256(h) => h.update(data),
            Hash::Sha384(h) => h.update(data),
            Hash::Sha512(h) => h.update(data),
        }
    }

    /// The digest of the message.
    pub fn finish(self) -> Digest {
        match self {
            Hash::Md5(h) => Digest::new(&h.finish()),
            Hash::Sha1(h) => Digest::new(&h.finish()),
            Hash::Sha256(h) => Digest::new(&h.finish()),
            Hash::Sha384(h) => Digest::new(&h.finish()),
            Hash::Sha512(h) => Digest::new(&h.finish()),
        }
    }
}

/// The digest of `data`.
pub fn hash(algorithm: Algorithm, data: &[u8]) -> Digest {
    let mut h = Hash::new(algorithm);
    h.update(data);
    h.finish()
}

/// An HMAC computation in progress.
#[derive(Clone)]
pub struct Hmac {
    inner: Hash,
    outer: Hash,
}

impl Hmac {
    /// With a key of any length; one longer than a block is hashed first.
    pub fn new(algorithm: Algorithm, key: &[u8]) -> Hmac {
        let mut block = [0u8; MAX_BLOCK_LEN];
        let block = &mut block[..algorithm.block_len()];
        if key.len() > block.len() {
            let short = hash(algorithm, key);
            block[..short.len].copy_from_slice(short.as_bytes());
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let (mut inner, mut outer) = (Hash::new(algorithm), Hash::new(algorithm));
        block.iter_mut().for_each(|b| *b ^= 0x36);
        inner.update(block);
        block.iter_mut().for_each(|b| *b ^= 0x36 ^ 0x5c);
        outer.update(block);
        Hmac { inner, outer }
    }

    /// Takes the next bytes of the message.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// The message's authentication code.
    pub fn finish(mut self) -> Digest {
        self.outer.update(self.inner.finish().as_bytes());
        self.outer.finish()
    }
}

/// The authentication code of `data`.
pub fn hmac(algorithm: Algorithm, key: &[u8], data: &[u8]) -> Digest {
    let mut h = Hmac::new(algorithm, key);
    h.update(data);
    h.finish()
}

/// PBKDF2 with HMAC: fills `out` with a key made from the password.
/// `out` is at most 2^32 - 1 digests long, `iterations` at least 1.
pub fn pbkdf2(algorithm: Algorithm, password: &[u8], salt: &[u8], iterations: u64, out: &mut [u8]) {
    let keyed = Hmac::new(algorithm, password);
    for (i, part) in (1u32..).zip(out.chunks_mut(algorithm.digest_len())) {
        let mut first = keyed.clone();
        first.update(salt);
        first.update(&i.to_be_bytes());
        let mut u = first.finish();
        let mut sum = u;
        for _ in 1..iterations {
            let mut next = keyed.clone();
            next.update(u.as_bytes());
            u = next.finish();
            sum.bytes.iter_mut().zip(u.bytes).for_each(|(s, u)| *s ^= u);
        }
        part.copy_from_slice(&sum.as_bytes()[..part.len()]);
    }
}

#[cfg(test)]
#[path = "tests/hash.rs"]
mod tests;
