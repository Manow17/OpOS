//! Mixing: a stream's channels through a matrix, times a gain, added to
//! what is there.

/// `gains[to][from]`: how much of each channel that comes in goes to each
/// that goes out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix {
    /// 1 to 8.
    pub from: usize,
    /// 1 or 2.
    pub to: usize,
    pub gains: [[f32; 8]; 2],
}

/// A gain that moves in a straight line over the frames of one call: the
/// first frame has `from`, and `to` is where the next call goes on, so that
/// calls joined end to end make no step.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ramp {
    pub from: f32,
    pub to: f32,
}

impl Matrix {
    /// The usual matrix from `channels` (1 to 8) to `to` (1 or 2); counts
    /// outside that are brought into it. One channel goes to both sides
    /// whole, two to one by halves. Of more than two only the first two,
    /// which are the front pair in every usual layout, are heard for now:
    /// piece 7 folds the others in by `mask`, as Windows does.
    pub fn standard(channels: usize, mask: u32, to: usize) -> Matrix {
        let _ = mask;
        let (from, to) = (channels.clamp(1, 8), to.clamp(1, 2));
        let mut gains = [[0.0; 8]; 2];
        match (from, to) {
            (1, _) => {
                gains[0][0] = 1.0;
                gains[1][0] = if to == 2 { 1.0 } else { 0.0 };
            }
            (_, 1) => gains[0][..2].fill(0.5),
            _ => {
                gains[0][0] = 1.0;
                gains[1][1] = 1.0;
            }
        }
        Matrix { from, to, gains }
    }

    /// `out` += `input` through the matrix, times the gain (interleaved),
    /// for as many whole frames as both hold.
    pub fn mix(&self, gain: Ramp, input: &[f32], out: &mut [f32]) {
        let (from, to) = (self.from.clamp(1, 8), self.to.clamp(1, 2));
        let frames = (input.len() / from).min(out.len() / to);
        let step = (gain.to - gain.from) / frames.max(1) as f32;
        for (n, (i, o)) in input.chunks_exact(from).zip(out.chunks_exact_mut(to)).enumerate() {
            let g = gain.from + step * n as f32;
            for (o, row) in o.iter_mut().zip(&self.gains) {
                *o += g * i.iter().zip(row).map(|(x, m)| x * m).sum::<f32>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Ramp = Ramp { from: 1.0, to: 1.0 };

    fn mixed(channels: usize, to: usize, gain: Ramp, input: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; input.len() / channels * to];
        Matrix::standard(channels, 0, to).mix(gain, input, &mut out);
        out
    }

    #[test]
    fn one_and_two_channels() {
        assert_eq!(mixed(1, 1, WHOLE, &[0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(mixed(1, 2, WHOLE, &[0.25, -0.5]), [0.25, 0.25, -0.5, -0.5]);
        assert_eq!(mixed(2, 2, WHOLE, &[0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(mixed(2, 1, WHOLE, &[0.25, -0.5]), [-0.125]);
    }

    #[test]
    fn more_channels_give_their_first_two() {
        assert_eq!(mixed(6, 2, WHOLE, &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6]), [0.1, 0.2]);
        let m = Matrix::standard(0, 0, 9);
        assert_eq!((m.from, m.to), (1, 2));
    }

    #[test]
    fn adds_to_what_is_there() {
        let mut out = [0.5, 0.5, 9.0];
        Matrix::standard(2, 0, 2).mix(Ramp { from: 0.5, to: 0.5 }, &[0.5, -1.0, 1.0], &mut out);
        assert_eq!(out, [0.75, 0.0, 9.0], "whole frames only");
    }

    #[test]
    fn ramps_join_without_a_step() {
        let ones = [1.0; 4];
        assert_eq!(mixed(1, 1, Ramp { from: 0.0, to: 1.0 }, &ones), [0.0, 0.25, 0.5, 0.75]);
        assert_eq!(mixed(1, 1, Ramp { from: 1.0, to: 0.0 }, &ones), [1.0, 0.75, 0.5, 0.25]);
        assert!(mixed(1, 1, WHOLE, &[]).is_empty());
    }
}
