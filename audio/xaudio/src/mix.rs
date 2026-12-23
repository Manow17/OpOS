//! Adding one voice's samples to another's input through a matrix of gains.
//!
//! The order of the additions is Windows's, found by trying orders until
//! every bit was right (tests/windows/mixing.xs): a frame's products are
//! added in the order of the channels, and their sum to what is there. Three
//! pairs of channel counts have an order of their own.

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

#[cfg(test)]
mod tests {
    use super::add;
    use alloc::vec;

    #[test]
    fn every_pair_of_channel_counts_mixes_like_the_plain_sum() {
        for from in 1..=10 {
            for into in 1..=10 {
                // Small whole numbers: every order of additions is exact.
                let input: vec::Vec<f32> = (0..3 * from).map(|i| (i % 7) as f32 - 3.0).collect();
                let gains: vec::Vec<f32> = (0..from * into).map(|i| (i % 5) as f32 - 2.0).collect();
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
}
