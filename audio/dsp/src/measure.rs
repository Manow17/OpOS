//! What tests measure sound with: seeded noise and tones to play, and the
//! tools that find them again in what came out.
//!
//! * [`noise`], [`Random`], [`tone`], [`tones`]: samples a test program and
//!   the harness can both work out;
//! * [`loudness`], [`spectrum`]: how loud it is, its strongest tone and how
//!   clean that is; more closely [`fit`], [`find_tone`] and [`Spectrum`];
//! * [`find`], [`locate`]: where a known sound begins, at any volume and
//!   under others;
//! * [`find_exact`], [`compare`]: the same samples again, and which of them
//!   are missing or repeated.
//!
//! Measuring takes one channel (see [`channel`]); 1.0 is full scale. A tone
//! is `level * sin(2 pi * frequency * frame / rate + phase)`. All of it is
//! `f64` and `opos-rtl`'s mathematics, so every machine gets the same bits.
//!
//! No input panics. A sample that is infinite or not a number must never
//! pass for silence: [`rms`], [`peak`], [`Fit::noise`] and every level of a
//! [`Spectrum`] are then infinite. Only [`find`] and [`locate`] take such samples as 0.

mod fit;
mod search;
mod spectrum;
#[cfg(test)]
mod tests;

use alloc::vec::Vec;
use core::f64::consts::TAU;
use opos_rtl::math;

pub use fit::{Fit, Strongest, find_tone, fit, spectrum};
pub use search::{Found, Piece, compare, find, find_exact, locate};
pub use spectrum::{Line, Spectrum};

/// One channel of interleaved samples; empty if there is no such channel.
pub fn channel(samples: &[f32], channels: usize, which: usize) -> Vec<f32> {
    if which >= channels {
        return Vec::new();
    }
    samples
        .chunks_exact(channels)
        .map(|frame| frame[which])
        .collect()
}

/// Random 16-bit samples, the same for the same seed: what the exact tests
/// play and look for ([`Random`], its [`Random::i16`]).
pub fn noise(seed: u64, out: &mut [i16]) {
    let mut random = Random::new(seed);
    out.fill_with(|| random.i16());
}

/// Seeded random numbers (Marsaglia's xorshift with Vigna's multiplier,
/// xorshift64*, its upper 32 bits). A test program in C makes the samples of
/// [`noise`] with:
///
/// ```c
/// static unsigned long long x; /* the seed, not 0 */
/// static short next_sample(void) {
///     x ^= x >> 12, x ^= x << 25, x ^= x >> 27;
///     return (short)(x * 0x2545F4914F6CDD1Dull >> 48);
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Random(u64);

impl Random {
    /// From 0 the generator would stay at 0; it is taken for 1.
    pub fn new(seed: u64) -> Random {
        Random(seed.max(1))
    }

    #[allow(clippy::should_implement_trait)] // it never ends
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    /// Any 16-bit sample, each as likely.
    pub fn i16(&mut self) -> i16 {
        (self.next() >> 16) as i16
    }

    /// Even noise in [-1, 1), in steps of 2^-23. Its rms is 0.577.
    pub fn f32(&mut self) -> f32 {
        (self.next() as i32 >> 8) as f32 / 8_388_608.0
    }

    pub fn fill_f32(&mut self, out: &mut [f32]) {
        out.fill_with(|| self.f32());
    }
}

/// A sine: its frequency in hertz, its peak level and its phase in radians
/// at frame 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub frequency: f64,
    pub level: f64,
    pub phase: f64,
}

impl Tone {
    pub fn new(frequency: f64, level: f64) -> Tone {
        Tone {
            frequency,
            level,
            phase: 0.0,
        }
    }
}

/// Writes the sum of the tones from frame `first` on, rounded to `f32` once.
/// Pieces written one after another are the same as one long run, and the
/// phase does not drift. A tone with a value that is not finite is left out;
/// at rate 0 there is silence.
pub fn tones(rate: u32, tones: &[Tone], first: u64, out: &mut [f32]) {
    let good = |t: &&Tone| rate > 0 && (t.frequency * t.level * t.phase).is_finite();
    let mut waves: Vec<(f64, Wave)> = tones
        .iter()
        .filter(good)
        .map(|t| {
            (
                t.level,
                Wave::new(t.frequency, f64::from(rate), first, t.phase),
            )
        })
        .collect();
    for sample in out {
        *sample = waves
            .iter_mut()
            .map(|(level, wave)| *level * wave.step().0)
            .sum::<f64>() as f32;
    }
}

/// Writes one sine that starts at 0 and goes up; `level` is its peak.
pub fn tone(rate: u32, hertz: f64, level: f32, out: &mut [f32]) {
    tones(rate, &[Tone::new(hertz, level.into())], 0, out);
}

/// An amplitude ratio in decibels; 0 gives minus infinity.
pub fn db(ratio: f64) -> f64 {
    20.0 * math::log10(math::fabs(ratio)).0
}

/// The amplitude ratio of so many decibels.
pub fn from_db(db: f64) -> f64 {
    math::pow(10.0, db / 20.0).0
}

/// How loud samples are: the largest magnitude and the root of the mean
/// square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    pub peak: f32,
    pub rms: f32,
}

/// The [`peak`] and the [`rms`] of samples, 0 for nothing.
pub fn loudness(samples: &[f32]) -> Loudness {
    Loudness {
        peak: peak(samples) as f32,
        rms: rms(samples) as f32,
    }
}

/// The root of the mean square: 0.707 for a full-scale sine, 0 for nothing.
pub fn rms(samples: &[f32]) -> f64 {
    root_mean(samples.iter().map(|&x| f64::from(x)))
}

/// The largest magnitude.
pub fn peak(samples: &[f32]) -> f64 {
    let largest = samples.iter().fold(0.0, |most: f32, x| most.max(x.abs()));
    if all_finite(samples) {
        f64::from(largest)
    } else {
        f64::INFINITY
    }
}

fn all_finite(samples: &[f32]) -> bool {
    samples.iter().all(|x| x.is_finite())
}

/// The rms of values; infinite if one is not a finite number.
fn root_mean(values: impl ExactSizeIterator<Item = f64>) -> f64 {
    let count = values.len().max(1) as f64;
    let sum: f64 = values.map(|x| x * x).sum();
    if sum.is_finite() {
        math::sqrt(sum / count).0
    } else {
        f64::INFINITY
    }
}

/// The sine and cosine of `2 pi * frequency * n / rate + phase` for one n
/// after another, good to a few units of 1e-16. Every [`Wave::SPAN`]-th is
/// computed afresh from n, the others by turning it by a table's angle.
struct Wave {
    frequency: f64,
    rate: f64,
    phase: f64,
    n: u64,
    /// The angle at the last multiple of `SPAN`.
    base: (f64, f64),
    turns: [(f64, f64); Wave::SPAN as usize],
}

impl Wave {
    const SPAN: u64 = 64;

    fn new(frequency: f64, rate: f64, first: u64, phase: f64) -> Wave {
        // Nonsense stands still.
        let good = rate > 0.0 && math::fabs(frequency) < 1e15;
        let (frequency, rate) = if good { (frequency, rate) } else { (0.0, 1.0) };
        let mut wave = Wave {
            frequency,
            rate,
            phase,
            n: first,
            base: (0.0, 1.0),
            turns: [(0.0, 1.0); 64],
        };
        for i in 0..Wave::SPAN {
            wave.turns[i as usize] = wave.angle(i, 0.0);
        }
        wave.base = wave.angle(first - first % Wave::SPAN, phase);
        wave
    }

    /// Whole turns are taken off first: exactly, for a whole number of hertz.
    fn angle(&self, n: u64, phase: f64) -> (f64, f64) {
        let part = math::fmod(self.frequency * n as f64, self.rate).0 / self.rate;
        let angle = TAU * part + phase;
        (math::sin(angle).0, math::cos(angle).0)
    }

    fn step(&mut self) -> (f64, f64) {
        let i = self.n % Wave::SPAN;
        if i == 0 {
            self.base = self.angle(self.n, self.phase);
        }
        self.n = self.n.wrapping_add(1);
        let ((s, c), (ts, tc)) = (self.base, self.turns[i as usize]);
        (s * tc + c * ts, c * tc - s * ts)
    }
}
