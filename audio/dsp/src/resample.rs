//! From one sample rate to another. For now straight lines between the
//! input's frames; piece 7 puts a proper filter in their place.

use alloc::vec::Vec;

/// The ratios taken: XAudio2's widest, more than any two rates need.
const RATIOS: (f64, f64) = (1.0 / 1024.0, 1024.0);

/// Turns a stream of frames at one rate into one at another. Its state is
/// kept from call to call: the output is the same however the input, and
/// the room for the output, are cut up.
pub struct Resampler {
    channels: usize,
    /// Input frames from one output frame to the next.
    ratio: f64,
    /// The last two input frames, the older first.
    last: Vec<f32>,
    /// Where the next output frame lies, in input frames from the older of
    /// `last`; from 1 on, more input is needed.
    at: f64,
}

impl Resampler {
    /// For frames of `channels`, from the rate `from` to the rate `to`. The
    /// only call that allocates.
    pub fn new(channels: usize, from: u32, to: u32) -> Resampler {
        let channels = channels.max(1);
        let mut r = Resampler { channels, ratio: 1.0, last: alloc::vec![0.0; channels * 2], at: 0.0 };
        r.set_ratio(f64::from(from.max(1)) / f64::from(to.max(1)));
        r.reset();
        r
    }

    /// Input frames taken for each frame given, from the next one on (a
    /// voice's changing pitch). Kept within 1/1024 to 1024; what is not a
    /// number changes nothing.
    pub fn set_ratio(&mut self, input_per_output: f64) {
        if !input_per_output.is_nan() {
            self.ratio = input_per_output.clamp(RATIOS.0, RATIOS.1);
        }
    }

    /// Whole frames taken from `input` and given to `out`. It stops when
    /// `out` is full or when `input` is used up, and takes no more than it
    /// needs for what it gives.
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) -> (usize, usize) {
        let n = self.channels;
        let mut frames = input.chunks_exact(n);
        let total = frames.len();
        let mut given = 0;
        'out: for o in out.chunks_exact_mut(n) {
            while self.at >= 1.0 {
                let Some(next) = frames.next() else { break 'out };
                self.last.copy_within(n.., 0);
                self.last[n..].copy_from_slice(next);
                self.at -= 1.0; // exact
            }
            let (a, b) = self.last.split_at(n);
            for ((o, a), b) in o.iter_mut().zip(a).zip(b) {
                *o = a + (b - a) * self.at as f32;
            }
            self.at += self.ratio;
            given += 1;
        }
        (total - frames.len(), given)
    }

    /// Input frames that must have been taken beyond the one an output
    /// frame lies at.
    pub fn latency(&self) -> f64 {
        1.0
    }

    /// Forgets the input so far: the next frame given is the next one
    /// taken. The ratio stays.
    pub fn reset(&mut self) {
        self.last.fill(0.0);
        self.at = 2.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All that comes out of `input`, handed over in pieces of `cut`
    /// frames with room for `room`.
    fn run(r: &mut Resampler, input: &[f32], cut: usize, room: usize) -> Vec<f32> {
        let n = r.channels;
        let mut all = Vec::new();
        for mut piece in input.chunks(cut * n) {
            loop {
                let mut out = vec![0.0; room * n];
                let (taken, given) = r.run(piece, &mut out);
                all.extend_from_slice(&out[..given * n]);
                piece = &piece[taken * n..];
                if given < room {
                    assert!(piece.is_empty());
                    break;
                }
            }
        }
        all
    }

    fn noise(samples: usize) -> Vec<f32> {
        let mut x = 1u32;
        (0..samples)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 16) as f32 / 32_768.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn equal_rates_change_nothing() {
        let input = noise(200);
        let out = run(&mut Resampler::new(2, 48_000, 48_000), &input, 100, 480);
        assert_eq!(out, input[..198], "the last frame waits for its successor");
    }

    #[test]
    fn draws_straight_lines() {
        let out = run(&mut Resampler::new(1, 24_000, 48_000), &[0.0, 1.0, 0.0], 3, 16);
        assert_eq!(out, [0.0, 0.5, 1.0, 0.5]);
        let out = run(&mut Resampler::new(1, 48_000, 24_000), &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], 6, 16);
        assert_eq!(out, [0.0, 2.0, 4.0]);
    }

    #[test]
    fn cutting_changes_nothing() {
        let input = noise(2 * 3000);
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (8_000, 48_000), (192_000, 48_000), (11_025, 96_000)] {
            let whole = run(&mut Resampler::new(2, from, to), &input, 3000, 100_000);
            let want = 3000.0 * f64::from(to) / f64::from(from);
            assert!((whole.len() as f64 / 2.0 - want).abs() <= 1.0 + want / 3000.0, "{from} to {to}");
            for (cut, room) in [(1, 1), (1, 480), (7, 3), (441, 480), (3000, 1)] {
                assert!(run(&mut Resampler::new(2, from, to), &input, cut, room) == whole, "{from} to {to} by {cut}, {room}");
            }
        }
    }

    #[test]
    fn takes_only_what_it_needs() {
        let mut r = Resampler::new(1, 48_000, 48_000);
        assert_eq!(r.run(&[1.0; 10], &mut []), (0, 0));
        assert_eq!(r.run(&[1.0; 10], &mut [0.0; 4]), (5, 4));
        assert_eq!(r.run(&[], &mut [0.0; 4]), (0, 0));
    }

    #[test]
    fn reset_and_ratio() {
        let input = noise(500);
        let mut r = Resampler::new(1, 44_100, 48_000);
        let first = run(&mut r, &input, 500, 64);
        r.reset();
        assert_eq!(run(&mut r, &input, 500, 64), first);
        for wild in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
            r.set_ratio(wild);
            r.run(&input, &mut [0.0; 64]);
        }
        r.set_ratio(2.0);
        r.reset();
        assert_eq!(run(&mut r, &[0.0, 1.0, 2.0, 3.0], 4, 8), [0.0, 2.0]);
    }
}
