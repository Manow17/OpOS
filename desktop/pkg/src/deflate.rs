//! A small DEFLATE compressor (RFC 1951) for the packages OpOS's tools
//! write: matches found through hash chains over the last 32 KiB
//! (lengths 3 to 258), written as one block with the fixed Huffman codes
//! (section 3.2.6). It packs less tightly than an encoder with dynamic
//! codes, but its output is plain DEFLATE that any inflater reads, and
//! the reader it is checked against is `opos-inflate`'s, written apart
//! from it.

use alloc::vec;
use alloc::vec::Vec;

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// Candidates tried for each position.
const CHAIN: usize = 64;
const HASH_BITS: u32 = 15;

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Bits written least significant first.
struct Out {
    bytes: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Out {
    fn bits(&mut self, v: u32, k: u32) {
        self.acc |= u64::from(v) << self.n;
        self.n += k;
        while self.n >= 8 {
            self.bytes.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code of `len` bits, most significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        self.bits(code.reverse_bits() >> (32 - len), len);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.bytes.push(self.acc as u8);
        }
        self.bytes
    }
}

/// The fixed literal/length code of symbol `s` (0-287).
fn lit(out: &mut Out, s: u32) {
    match s {
        0..=143 => out.code(0x30 + s, 8),
        144..=255 => out.code(0x190 + s - 144, 9),
        256..=279 => out.code(s - 256, 7),
        _ => out.code(0xC0 + s - 280, 8),
    }
}

fn length(out: &mut Out, len: usize) {
    let i = LEN_BASE.iter().rposition(|&b| usize::from(b) <= len).unwrap();
    lit(out, 257 + i as u32);
    if LEN_EXTRA[i] > 0 {
        out.bits((len - usize::from(LEN_BASE[i])) as u32, u32::from(LEN_EXTRA[i]));
    }
}

fn distance(out: &mut Out, d: usize) {
    let i = DIST_BASE.iter().rposition(|&b| usize::from(b) <= d).unwrap();
    out.code(i as u32, 5);
    if DIST_EXTRA[i] > 0 {
        out.bits((d - usize::from(DIST_BASE[i])) as u32, u32::from(DIST_EXTRA[i]));
    }
}

fn hash(d: &[u8], i: usize) -> usize {
    let v = u32::from(d[i]) | u32::from(d[i + 1]) << 8 | u32::from(d[i + 2]) << 16;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// `data` as one final fixed-Huffman DEFLATE block.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut out = Out { bytes: Vec::with_capacity(data.len() / 2 + 16), acc: 0, n: 0 };
    out.bits(1, 1); // BFINAL
    out.bits(1, 2); // fixed codes
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; WINDOW];
    let insert = |head: &mut Vec<usize>, prev: &mut Vec<usize>, i: usize| {
        if i + MIN_MATCH <= data.len() {
            let h = hash(data, i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0, 0);
        if i + MIN_MATCH <= data.len() {
            let mut cand = head[hash(data, i)];
            let max = (data.len() - i).min(MAX_MATCH);
            for _ in 0..CHAIN {
                if cand == usize::MAX || i - cand > WINDOW - 1 || cand >= i {
                    break;
                }
                let n = data[cand..].iter().zip(&data[i..i + max]).take_while(|(a, b)| a == b).count();
                if n > best_len {
                    best_len = n;
                    best_dist = i - cand;
                    if n == max {
                        break;
                    }
                }
                let p = prev[cand % WINDOW];
                if p == usize::MAX || p >= cand {
                    break;
                }
                cand = p;
            }
        }
        if best_len >= MIN_MATCH {
            length(&mut out, best_len);
            distance(&mut out, best_dist);
            for k in i..i + best_len {
                insert(&mut head, &mut prev, k);
            }
            i += best_len;
        } else {
            lit(&mut out, u32::from(data[i]));
            insert(&mut head, &mut prev, i);
            i += 1;
        }
    }
    lit(&mut out, 256);
    out.finish()
}
