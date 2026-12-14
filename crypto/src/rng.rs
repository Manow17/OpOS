//! The generator behind the kernel's random numbers.
//!
//! * [`Pool`] gathers entropy: each 32-byte piece of input is XORed into a
//!   256-bit key, which is then replaced by the first half of a ChaCha20
//!   block under it (the counter numbers the pieces, the nonce marks the
//!   pool's use). The block function with its final addition is one-way, so
//!   neither earlier keys nor the input can be worked back from a later key,
//!   and every bit of every piece reaches the whole key.
//! * [`Generator`] is a fast-key-erasure generator over ChaCha20: it makes
//!   [`REFILL_BLOCKS`] blocks at a time with its key and a zero nonce, takes
//!   the first 32 bytes as its next key at once, and hands out the rest,
//!   wiping each byte from its buffer as it goes. Whoever later reads the
//!   generator's state learns nothing about bytes already handed out.
//!   Reseeding mixes new input into the key through a [`Pool`] and drops
//!   whatever was buffered.

use crate::chacha20::{BLOCK_LEN, KEY_LEN, block};

/// The nonce of the pool's compression ("opos pool v1").
const POOL_NONCE: [u8; 12] = *b"opos pool v1";

/// Blocks made per refill: 32 bytes of the first become the next key.
pub const REFILL_BLOCKS: usize = 8;
const BUFFER: usize = REFILL_BLOCKS * BLOCK_LEN;

/// An entropy pool: a 256-bit key that absorbs input.
#[derive(Clone)]
pub struct Pool {
    key: [u8; KEY_LEN],
    /// Pieces absorbed so far (the compression's block counter).
    pieces: u32,
    /// Input bytes absorbed (for the caller's accounting).
    bytes: u64,
}

impl Pool {
    pub const fn new() -> Pool {
        Pool { key: [0; KEY_LEN], pieces: 0, bytes: 0 }
    }

    /// Absorbs `input`, 32 bytes at a time (the last piece padded with
    /// zeros; its length is absorbed with it, so "ab" and "ab\0" differ).
    pub fn absorb(&mut self, input: &[u8]) {
        let mut pieces = input.chunks(KEY_LEN).peekable();
        if pieces.peek().is_none() {
            return;
        }
        for piece in pieces {
            let mut k = self.key;
            for (k, b) in k.iter_mut().zip(piece) {
                *k ^= b;
            }
            // A short piece leaves its length in the last byte.
            if piece.len() < KEY_LEN {
                k[KEY_LEN - 1] ^= 0x80 | piece.len() as u8;
            }
            let out = block(&k, self.pieces, &POOL_NONCE);
            self.key.copy_from_slice(&out[..KEY_LEN]);
            self.pieces = self.pieces.wrapping_add(1);
        }
        self.bytes = self.bytes.saturating_add(input.len() as u64);
    }

    /// Input bytes absorbed so far.
    pub fn absorbed(&self) -> u64 {
        self.bytes
    }

    /// The pool's key (for seeding a generator), and the pool moves on so
    /// that the same key is never given twice.
    pub fn extract(&mut self) -> [u8; KEY_LEN] {
        let out = block(&self.key, self.pieces, &POOL_NONCE);
        self.pieces = self.pieces.wrapping_add(1);
        self.key.copy_from_slice(&out[..KEY_LEN]);
        let mut seed = [0u8; KEY_LEN];
        seed.copy_from_slice(&out[KEY_LEN..]);
        seed
    }
}

impl Default for Pool {
    fn default() -> Pool {
        Pool::new()
    }
}

/// A fast-key-erasure ChaCha20 generator.
pub struct Generator {
    key: [u8; KEY_LEN],
    buf: [u8; BUFFER],
    /// The next byte of `buf` to hand out; `BUFFER` when it is empty.
    pos: usize,
    /// Bytes handed out since the last (re)seed.
    since_seed: u64,
}

impl Generator {
    /// A generator that has to be seeded before its output means anything
    /// (until then it runs from the all-zero key).
    pub const fn unseeded() -> Generator {
        Generator { key: [0; KEY_LEN], buf: [0; BUFFER], pos: BUFFER, since_seed: 0 }
    }

    pub fn new(seed: &[u8; KEY_LEN]) -> Generator {
        let mut g = Generator::unseeded();
        g.key = *seed;
        g
    }

    /// Mixes `input` into the key and drops the buffered output.
    pub fn reseed(&mut self, input: &[u8]) {
        let mut pool = Pool { key: self.key, pieces: 0, bytes: 0 };
        pool.absorb(input);
        self.key = pool.extract();
        self.buf.fill(0);
        self.pos = BUFFER;
        self.since_seed = 0;
    }

    /// Bytes handed out since the generator was last seeded.
    pub fn since_seed(&self) -> u64 {
        self.since_seed
    }

    fn refill(&mut self) {
        let nonce = [0u8; 12];
        for (i, chunk) in self.buf.chunks_exact_mut(BLOCK_LEN).enumerate() {
            chunk.copy_from_slice(&block(&self.key, i as u32, &nonce));
        }
        self.key.copy_from_slice(&self.buf[..KEY_LEN]);
        self.buf[..KEY_LEN].fill(0);
        self.pos = KEY_LEN;
    }

    /// Fills `out` with random bytes.
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut done = 0;
        while done < out.len() {
            if self.pos == BUFFER {
                self.refill();
            }
            let n = (out.len() - done).min(BUFFER - self.pos);
            out[done..done + n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.buf[self.pos..self.pos + n].fill(0);
            self.pos += n;
            done += n;
        }
        self.since_seed = self.since_seed.saturating_add(out.len() as u64);
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut b = [0u8; 4];
        self.fill(&mut b);
        u32::from_le_bytes(b)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut b = [0u8; 8];
        self.fill(&mut b);
        u64::from_le_bytes(b)
    }

    /// A number in `0..bound` without bias (`bound` > 0): draws again while
    /// the draw falls in the incomplete last span of `bound`s.
    pub fn below(&mut self, bound: u64) -> u64 {
        assert!(bound > 0);
        let limit = u64::MAX - u64::MAX % bound;
        loop {
            let v = self.next_u64();
            if v < limit {
                return v % bound;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_the_keystream_after_the_next_key() {
        // The first refill is blocks 0..8 under the seed; the first 32
        // bytes become the key, the rest is the output, in order.
        let seed = [7u8; 32];
        let mut g = Generator::new(&seed);
        let mut out = vec![0u8; BUFFER - KEY_LEN];
        g.fill(&mut out);
        let mut stream = Vec::new();
        for i in 0..REFILL_BLOCKS {
            stream.extend_from_slice(&block(&seed, i as u32, &[0; 12]));
        }
        assert_eq!(out, stream[KEY_LEN..]);
        // The next byte comes from the new key.
        let next_key: [u8; 32] = stream[..KEY_LEN].try_into().unwrap();
        assert_eq!(g.next_u32().to_le_bytes(), block(&next_key, 0, &[0; 12])[KEY_LEN..KEY_LEN + 4]);
    }

    #[test]
    fn output_does_not_depend_on_how_it_is_asked_for() {
        let mut a = Generator::new(&[1; 32]);
        let mut b = Generator::new(&[1; 32]);
        let mut whole = vec![0u8; 5000];
        a.fill(&mut whole);
        let mut pieces = Vec::new();
        let mut n = 1;
        while pieces.len() < whole.len() {
            let mut p = vec![0u8; n.min(whole.len() - pieces.len())];
            b.fill(&mut p);
            pieces.extend_from_slice(&p);
            n = n * 3 % 997 + 1;
        }
        assert_eq!(whole, pieces);
        assert_eq!(a.since_seed(), 5000);
    }

    #[test]
    fn bytes_handed_out_are_wiped() {
        let mut g = Generator::new(&[2; 32]);
        let mut out = [0u8; 100];
        g.fill(&mut out);
        // What is left in the buffer is only bytes not yet handed out, and
        // the key that made them is gone.
        assert!(g.buf[..KEY_LEN + 100].iter().all(|&b| b == 0));
        assert!(g.buf[KEY_LEN + 100..].iter().any(|&b| b != 0));
        assert_ne!(g.key, [2; 32]);
        let first_key = g.key;
        let mut rest = vec![0u8; BUFFER];
        g.fill(&mut rest);
        assert_ne!(g.key, first_key);
    }

    #[test]
    fn reseeding_changes_the_output_and_drops_the_buffer() {
        let mut a = Generator::new(&[3; 32]);
        let mut b = Generator::new(&[3; 32]);
        a.next_u64();
        b.next_u64();
        b.reseed(b"some entropy");
        assert!(b.pos == BUFFER && b.buf.iter().all(|&x| x == 0), "buffered output kept across a reseed");
        assert_ne!(a.next_u64(), b.next_u64());
        // Different inputs give different keys; so do inputs that differ
        // only by trailing zeros.
        let mut c = Generator::new(&[3; 32]);
        let mut d = Generator::new(&[3; 32]);
        c.reseed(b"ab");
        d.reseed(b"ab\0");
        assert_ne!(c.next_u64(), d.next_u64());
    }

    #[test]
    fn the_pool_spreads_every_input_bit() {
        // Flipping any one input bit changes about half of the key's bits.
        let input = [0x5Au8; 40];
        let base = {
            let mut p = Pool::new();
            p.absorb(&input);
            p.extract()
        };
        for bit in 0..input.len() * 8 {
            let mut changed = input;
            changed[bit / 8] ^= 1 << (bit % 8);
            let mut p = Pool::new();
            p.absorb(&changed);
            let k = p.extract();
            let differing: u32 = k.iter().zip(&base).map(|(a, b)| (a ^ b).count_ones()).sum();
            assert!((64..=192).contains(&differing), "bit {bit}: {differing} of 256 key bits changed");
        }
        // Extracting twice never gives the same seed; absorbing nothing
        // changes nothing.
        let mut p = Pool::new();
        p.absorb(&input);
        let mut q = p.clone();
        q.absorb(&[]);
        assert_eq!(p.extract(), q.extract());
        assert_ne!(p.extract(), base);
        assert_eq!(p.absorbed(), 40);
    }

    #[test]
    fn output_looks_uniform() {
        // A million bytes: every value within 5% of its expected count
        // (the expected deviation is about 1.6%), and the bits of 32-bit
        // words balanced.
        let mut g = Generator::new(&[4; 32]);
        let mut data = vec![0u8; 1 << 20];
        g.fill(&mut data);
        let mut counts = [0u32; 256];
        for &b in &data {
            counts[b as usize] += 1;
        }
        let expected = (data.len() / 256) as f64;
        for (v, &c) in counts.iter().enumerate() {
            assert!(((c as f64) - expected).abs() < expected * 0.05, "byte {v:#04x} came {c} times");
        }
        let mut ones = [0u32; 32];
        for _ in 0..100_000 {
            let w = g.next_u32();
            for (i, o) in ones.iter_mut().enumerate() {
                *o += (w >> i) & 1;
            }
        }
        assert!(ones.iter().all(|&o| (48_500..=51_500).contains(&o)), "{ones:?}");
    }

    #[test]
    fn below_has_no_bias_and_stays_in_range() {
        let mut g = Generator::new(&[5; 32]);
        let mut counts = [0u32; 6];
        for _ in 0..60_000 {
            counts[g.below(6) as usize] += 1;
        }
        assert!(counts.iter().all(|&c| (9_500..=10_500).contains(&c)), "{counts:?}");
        assert_eq!(g.below(1), 0);
        // A bound just above half the range rejects about half the draws.
        let big = (1u64 << 63) + 1;
        for _ in 0..100 {
            assert!(g.below(big) < big);
        }
    }
}
