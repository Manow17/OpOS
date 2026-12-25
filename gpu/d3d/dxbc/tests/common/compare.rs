//! Whether two results are the same: bit for bit, or for the operations that
//! may differ as near as Direct3D's functional specification asks.

use super::record::{Case, Chunks};

/// NaNs count as one.
fn same(a: u32, b: u32) -> bool {
    a == b || f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan()
}

/// How far two floats may lie apart, for their size and absolutely. Sine and
/// cosine may be off by 0.0008, a filter's weights have eight bits.
const RELATIVE: f32 = 1.0 / 1024.0;
const ABSOLUTE: f32 = 1.0 / 256.0;

fn near(a: u32, b: u32) -> bool {
    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
    // Small whole numbers look like denormals: they must be equal.
    let float = |v: f32| v == 0.0 || v.is_normal();
    same(a, b) || float(x) && float(y) && (x - y).abs() <= ABSOLUTE.max(RELATIVE * x.abs().max(y.abs()))
}

/// The words that differ: chunk, number, ours, WARP's.
pub fn differences(case: &Case, ours: &Chunks, start: &Chunks) -> Vec<(char, u8, usize, u32, u32)> {
    let mut all = Vec::new();
    for (&(kind, n), mine) in ours {
        // Of storage the judge wrote what changed.
        let Some(theirs) = case.chunks.get(&(kind, n)).or_else(|| start.get(&(kind, n))) else { continue };
        assert_eq!(mine.len(), theirs.len(), "{}: {kind}{n}", case.name);
        let words = |b: &[u8]| -> Vec<u32> { b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect() };
        for (k, (a, b)) in words(mine).into_iter().zip(words(theirs)).enumerate() {
            if !(if case.inexact { near(a, b) } else { same(a, b) }) {
                all.push((kind, n, k, a, b));
            }
        }
    }
    all
}
