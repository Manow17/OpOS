//! Adding one voice's samples to another's input through a matrix of gains.
//!
//! The order of the additions is Windows's, found by trying orders until
//! every bit was right (tests/windows/mixing.xs): a frame's products are
//! added in the order of the channels, and their sum to what is there. Three
//! pairs of channel counts have an order of their own.

use alloc::{vec, vec::Vec};

/// Adds `input` (frames of `from` channels) to `out` (frames of `into`
/// channels). `gains[from * i + j]` takes channel `j` to channel `i`.
/// `first`: `out` holds nothing yet, and is overwritten.
pub(crate) fn add(input: &[f32], from: usize, gains: &[f32], out: &mut [f32], into: usize, first: bool) {
    match (from, into) {
        (1, 1) => fixed::<1, 1>(input, gains, out, first, in_order),
        (1, 2) => fixed::<1, 2>(input, gains, out, first, in_order),
        (2, 1) => fixed::<2, 1>(input, gains, out, first, in_order),
        (2, 2) => fixed::<2, 2>(input, gains, out, first, in_order),
        (6, 2) => fixed::<6, 2>(input, gains, out, first, |p, there| {
            let left = (p[0] + p[2]) + p[1];
            match there {
                None => left + (p[3] + (p[4] + p[5])),
                Some(there) => left + ((p[3] + p[4]) + (p[5] + there)),
            }
        }),
        (4, 6) => fixed::<4, 6>(input, gains, out, first, |p, there| {
            let right = there.map_or(p[3], |there| p[3] + there);
            (p[0] + p[1]) + (p[2] + right)
        }),
        (6, 8) => fixed::<6, 8>(input, gains, out, first, |p, there| {
            let right = p[4] + p[5];
            ((p[0] + p[1]) + (p[2] + p[3])) + there.map_or(right, |there| right + there)
        }),
        _ => any(input, from, gains, out, into, first),
    }
}

fn in_order<const FROM: usize>(p: [f32; FROM], there: Option<f32>) -> f32 {
    let sum = p[1..].iter().fold(p[0], |sum, p| sum + p);
    there.map_or(sum, |there| there + sum)
}

#[inline(always)]
fn fixed<const FROM: usize, const INTO: usize>(
    input: &[f32],
    gains: &[f32],
    out: &mut [f32],
    first: bool,
    sum: impl Fn([f32; FROM], Option<f32>) -> f32,
) {
    let mut rows = [[0.0; FROM]; INTO];
    for (row, gains) in rows.iter_mut().zip(gains.as_chunks().0) {
        *row = *gains;
    }
    for (input, out) in input.as_chunks::<FROM>().0.iter().zip(out.as_chunks_mut::<INTO>().0) {
        for (out, row) in out.iter_mut().zip(&rows) {
            let products = core::array::from_fn(|j| input[j] * row[j]);
            *out = sum(products, (!first).then_some(*out));
        }
    }
}

fn any(input: &[f32], from: usize, gains: &[f32], out: &mut [f32], into: usize, first: bool) {
    for (input, out) in input.chunks_exact(from).zip(out.chunks_exact_mut(into)) {
        for (out, row) in out.iter_mut().zip(gains.chunks_exact(from)) {
            let mut products = input.iter().zip(row).map(|(x, gain)| x * gain);
            let sum = products.next().unwrap_or(0.0);
            let sum = products.fold(sum, |sum, p| sum + p);
            *out = if first { sum } else { *out + sum };
        }
    }
}

/// Frames new gains take to be reached: those of a millisecond, in whole
/// eights. Below 8,000 Hz they are there at once.
pub(crate) fn glide_frames(rate: u32) -> usize {
    (rate / 8000 * 8) as usize
}

/// How many frames Windows works on at a time, which decides how the gains of
/// a glide are rounded: those of one block come from those of the block
/// before. None: each comes from the first.
fn block(from: usize, into: usize, old: Shape, new: Shape) -> Option<usize> {
    match (from, into) {
        (1, 1 | 2 | 6) => Some(8),
        (2, 2 | 6) => Some(4),
        (1 | 2 | 6, 8) | (4, 6) | (6, 2) => Some(1),
        _ if from != into || old == Shape::Full || new == Shape::Full => None,
        (4, 4) => Some(2),
        (8, 8) if old != new => Some(1),
        _ if old == Shape::Even || new == Shape::Even => None,
        _ => Some(1),
    }
}

/// What kind of matrix the gains between as many channels are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Every channel goes to itself, all with one gain.
    Even,
    /// Every channel goes to itself.
    Straight,
    Full,
}

impl Shape {
    fn of(gains: &[f32], from: usize) -> Shape {
        let own = |i: usize| i / from == i % from;
        if gains.iter().enumerate().any(|(i, gain)| !own(i) && *gain != 0.0) {
            Shape::Full
        } else if gains.iter().step_by(from + 1).all(|gain| *gain == gains[0]) {
            Shape::Even
        } else {
            Shape::Straight
        }
    }
}

/// Like `add`, with gains on a straight line from `old` to `new`, which the
/// frame after `input` has.
pub(crate) fn glide(input: &[f32], from: usize, old: &[f32], new: &[f32], out: &mut [f32], into: usize, first: bool) {
    let frames = input.len() / from;
    let part = 1.0 / frames as f32;
    let steps: Vec<f32> = old.iter().zip(new).map(|(old, new)| (new - old) * part).collect();
    let block = block(from, into, Shape::of(old, from), Shape::of(new, from)).unwrap_or(usize::MAX);
    // From one channel to two in whole sixteens; what is left has no blocks.
    let blocks = if (from, into) == (1, 2) { frames / 16 * 16 } else { frames };
    // The gains of a block, frame by frame.
    let size = old.len();
    let mut gains = vec![0.0; block.min(frames) * size];
    for (k, (input, out)) in input.chunks_exact(from).zip(out.chunks_exact_mut(into)).enumerate() {
        let gains = &mut gains[k % block.min(frames) * size..][..size];
        let again = k >= block && k < blocks;
        for ((gain, old), step) in gains.iter_mut().zip(old).zip(&steps) {
            *gain = if again { *gain + block as f32 * step } else { old + k as f32 * step };
        }
        add(input, from, gains, out, into, first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pair_of_channel_counts_mixes_like_the_plain_sum() {
        for from in 1..=10 {
            for into in 1..=10 {
                // Small whole numbers: every order of additions is exact.
                let input: Vec<f32> = (0..3 * from).map(|i| (i % 7) as f32 - 3.0).collect();
                let gains: Vec<f32> = (0..from * into).map(|i| (i % 5) as f32 - 2.0).collect();
                let mut out = vec![99.0; 3 * into];
                add(&input, from, &gains, &mut out, into, true);
                add(&input, from, &gains, &mut out, into, false);
                for frame in 0..3 {
                    for i in 0..into {
                        let sum: f32 = (0..from).map(|j| input[frame * from + j] * gains[i * from + j]).sum();
                        assert_eq!(out[frame * into + i], 2.0 * sum, "{from} to {into}");
                    }
                }
            }
        }
    }

    #[test]
    fn new_gains_are_reached_in_a_millisecond() {
        assert_eq!([4800, 7900, 8000, 11_000, 44_100, 48_000].map(glide_frames), [0, 0, 8, 8, 40, 48]);
        for (from, into) in [(1, 1), (1, 2), (2, 2), (3, 3), (4, 4), (8, 8), (6, 2), (3, 5)] {
            // Steps of a power of two: every way of adding them up is exact.
            let old: Vec<f32> = (0..from * into).map(|i| (i % 3) as f32).collect();
            let new: Vec<f32> = old.iter().map(|gain| gain + 32.0).collect();
            let (input, mut out) = (vec![1.0; 32 * from], vec![1.0; 32 * into]);
            glide(&input, from, &old, &new, &mut out, into, false);
            for (k, out) in out.chunks(into).enumerate() {
                for (out, row) in out.iter().zip(old.chunks(from)) {
                    let sum: f32 = row.iter().map(|gain| gain + k as f32).sum();
                    assert_eq!(*out, 1.0 + sum, "{from} to {into}, frame {k}");
                }
            }
        }
    }
}
