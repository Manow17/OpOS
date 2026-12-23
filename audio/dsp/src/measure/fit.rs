//! Sines fitted to samples by least squares.

use super::{Wave, all_finite, db, root_mean, spectrum::Spectrum};
use core::f64::consts::{SQRT_2, TAU};
use opos_rtl::math;

/// A sine of a known frequency in a signal, and what is left without it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The sine's peak level.
    pub level: f64,
    /// Its phase at the first sample, in radians from -pi to pi.
    pub phase: f64,
    /// The constant part of the signal.
    pub offset: f64,
    /// The rms of the rest: noise, distortion, other tones.
    pub noise: f64,
}

impl Fit {
    /// Nothing was found, and the samples are no numbers.
    const BROKEN: Fit = Fit {
        level: 0.0,
        phase: 0.0,
        offset: 0.0,
        noise: f64::INFINITY,
    };

    /// The sine's rms over the noise's, in decibels: minus infinity without
    /// a sine, infinity without noise.
    pub fn snr(&self) -> f64 {
        if self.level > 0.0 {
            db(self.level / SQRT_2 / self.noise)
        } else {
            f64::NEG_INFINITY
        }
    }
}

/// Fits a sine of this frequency and an offset. It takes about one period
/// at least to tell the two apart; what the samples cannot tell is given as
/// 0 (at frequency 0 everything is offset).
pub fn fit(rate: u32, samples: &[f32], frequency: f64) -> Fit {
    if !all_finite(samples) {
        return Fit::BROKEN;
    }
    let wave = || Wave::new(frequency, f64::from(rate), 0, 0.0);
    let mut angles = wave();
    let [offset, cos, sin] = least_squares(samples.iter().map(|&x| {
        let (s, c) = angles.step();
        ([1.0, c, s], 1.0, f64::from(x))
    }));
    let mut angles = wave();
    let noise = root_mean(samples.iter().map(|&x| {
        let (s, c) = angles.step();
        f64::from(x) - (offset + cos * c + sin * s)
    }));
    Fit {
        level: math::hypot(sin, cos).0,
        phase: math::atan2(cos, sin).0,
        offset,
        noise,
    }
}

/// The strongest tone, its frequency in hertz and its [`fit()`]. A clean tone
/// is found to about a millionth of a hertz if the samples hold two periods
/// more than of 0 Hz and two less than of half the rate; others beside it
/// disturb that little if they are some periods away.
pub fn find_tone(rate: u32, samples: &[f32]) -> (f64, Fit) {
    if !all_finite(samples) {
        return (0.0, Fit::BROKEN);
    }
    // The offset is no tone.
    let mean = samples.iter().map(|&x| f64::from(x)).sum::<f64>() / samples.len().max(1) as f64;
    let rough = Spectrum::new(samples.iter().map(|&x| f64::from(x) - mean), rate)
        .peak()
        .frequency;
    let fine = refine(samples, f64::from(rate), rough);
    let (rough, fine) = (
        (rough, fit(rate, samples, rough)),
        (fine, fit(rate, samples, fine)),
    );
    if fine.1.noise <= rough.1.noise {
        fine
    } else {
        rough
    }
}

/// The strongest tone, its level, and the level of all the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strongest {
    pub hertz: f64,
    /// Its peak: 1 for a full-scale sine.
    pub level: f32,
    /// Everything else, an offset too, as the peak of a sine of the same
    /// power, so that `level / rest` is the signal to noise ratio.
    pub rest: f32,
}

/// What the samples are but for one tone, as [`find_tone`] finds it.
/// Silence gives zeros; samples that are no numbers an infinite `rest`.
pub fn spectrum(rate: u32, samples: &[f32]) -> Strongest {
    let (hertz, fit) = find_tone(rate, samples);
    let rest = SQRT_2 * math::hypot(fit.noise, fit.offset).0;
    Strongest { hertz, level: fit.level as f32, rest: rest as f32 }
}

/// Gauss and Newton's method: fits the sine and its change with the
/// frequency together, and moves by what that says. The samples in the
/// middle count most (a Hann window), which keeps other tones out.
fn refine(samples: &[f32], rate: f64, mut frequency: f64) -> f64 {
    let middle = (samples.len() as f64 - 1.0) / 2.0;
    if middle < 2.0 {
        return frequency;
    }
    let one_period = rate / samples.len() as f64;
    for _ in 0..12 {
        let mut angles = Wave::new(frequency, rate, 0, 0.0);
        let mut window = Wave::new(1.0, samples.len() as f64, 0, 0.0);
        let [_, b, a, along_cos, along_sin] =
            least_squares(samples.iter().enumerate().map(|(i, &x)| {
                let (s, c) = angles.step();
                let t = (i as f64 - middle) / middle;
                (
                    [1.0, c, s, t * c, t * s],
                    0.5 - 0.5 * window.step().1,
                    f64::from(x),
                )
            }));
        let power = a * a + b * b;
        if power <= 0.0 {
            break;
        }
        let turn = (a * along_cos - b * along_sin) / power;
        let change = (turn / middle * rate / TAU).clamp(-one_period, one_period);
        frequency = (frequency + change).clamp(0.0, rate / 2.0);
        if math::fabs(change) < 1e-9 * one_period {
            break;
        }
    }
    frequency
}

/// The factors of K columns (each of values up to about 1) whose sum comes
/// nearest to x, from rows of columns, weight and x. A column that the ones
/// before it already explain gets 0.
#[allow(clippy::needless_range_loop)] // clearer for matrices
fn least_squares<const K: usize>(rows: impl Iterator<Item = ([f64; K], f64, f64)>) -> [f64; K] {
    let (mut square, mut right, mut total) = ([[0.0; K]; K], [0.0; K], 0.0);
    for (columns, weight, x) in rows {
        total += weight;
        for i in 0..K {
            let scaled = weight * columns[i];
            right[i] += scaled * x;
            for j in 0..=i {
                square[i][j] += scaled * columns[j];
            }
        }
    }
    // The square is L D L^T: L goes below the diagonal, 1 / D on it.
    for i in 0..K {
        for j in 0..i {
            let known: f64 = (0..j).map(|k| square[i][k] * square[j][k]).sum();
            square[i][j] -= known;
        }
        let mut rest = square[i][i];
        for j in 0..i {
            let scaled = square[i][j] * square[j][j];
            rest -= square[i][j] * scaled;
            square[i][j] = scaled;
        }
        square[i][i] = if rest > 1e-10 * total {
            1.0 / rest
        } else {
            0.0
        };
    }
    for i in 0..K {
        let known: f64 = (0..i).map(|j| square[i][j] * right[j]).sum();
        right[i] -= known;
    }
    for i in (0..K).rev() {
        let known: f64 = (i + 1..K).map(|j| square[j][i] * right[j]).sum();
        right[i] = right[i] * square[i][i] - known;
    }
    right
}
