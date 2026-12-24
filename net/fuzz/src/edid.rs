//! A screen's description of itself (`opos-edid`; Phase 8 piece 23).

use crate::engine::{Memory, Target, features};
use crate::rng::Rng;

const BLOCK: usize = 128;

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Edid)]
}

struct Edid;

/// Makes each block's bytes sum to 0: a wrong sum ends the reading.
fn sum(edid: &mut [u8]) {
    for b in edid.chunks_exact_mut(BLOCK) {
        b[BLOCK - 1] = b[..BLOCK - 1].iter().fold(0u8, |s, &v| s.wrapping_sub(v));
    }
}

impl Target for Edid {
    fn name(&self) -> &'static str {
        "edid"
    }

    /// A base block and up to nine more, each of a kind that is read, with
    /// random fields.
    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let more = r.below(10);
        let mut e: Vec<u8> = (0..BLOCK * (1 + more)).map(|_| r.next() as u8).collect();
        e[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        e[126] = more as u8;
        for d in 0..4 {
            if r.one_in(2) {
                let tag = [0xFA, 0xF8, 0xF7, 0xFD][r.below(4)];
                e[54 + 18 * d..][..5].copy_from_slice(&[0, 0, 0, tag, 0]);
            }
        }
        for b in e.chunks_exact_mut(BLOCK).skip(1) {
            if r.one_in(2) {
                b[..3].copy_from_slice(&[0x02, 3, r.below(BLOCK) as u8]);
                b[4] = 0x40 | r.below(32) as u8;
            } else {
                b[..3].copy_from_slice(&[0x70, 0x20, r.below(BLOCK) as u8]);
                b[5] = if r.one_in(2) { 0x03 } else { 0x22 };
                b[7] = 20 * r.below(7) as u8;
            }
        }
        e
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let as_it_is = opos_edid::edid_modes(input).len();
        let mut whole = input.to_vec();
        sum(&mut whole);
        let modes = opos_edid::edid_modes(&whole);
        assert!(modes.iter().all(|m| m.0 > 0 && m.1 > 0 && m.2 > 0), "an empty mode: {modes:?}");
        let kinds = input.chunks_exact(BLOCK).skip(1).fold(0, |k, b| k | u64::from(b[0] == 0x02) | u64::from(b[0] == 0x70) << 1);
        features(&[(as_it_is as u64).min(8), modes.len() as u64, kinds])
    }

    fn max_input(&self) -> usize {
        BLOCK * 16
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(64 << 10)
    }
}
