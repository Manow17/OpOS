//! The Fourier transform and what is read off it.

use super::{Wave, db};
use alloc::vec::Vec;
use opos_rtl::math;

/// The window's factors of cos(0), cos(x), cos(2x)... with alternating
/// signs: Albrecht's seven-term minimum side lobe window. The side lobes
/// lie 180 dB down, the main one reaches [`LOBE`] periods to each side.
const WINDOW: [f64; 7] = [
    0.271_051_400_693_42,
    0.433_297_939_234_48,
    0.218_122_999_543_11,
    0.065_925_446_388_03,
    0.010_811_742_098_37,
    0.000_776_584_825_22,
    0.000_013_887_217_35,
];
const LOBE: f64 = 7.0;

/// How strong each frequency is in a recording.
#[derive(Clone, Debug)]
pub struct Spectrum {
    /// The level at 0, `step`, `2 * step`... hertz to half the rate: 1.0 for
    /// a full-scale sine (2.0 for an offset of 1). A tone between two of
    /// them reads up to 0.12 dB low here; the methods make up for that.
    pub levels: Vec<f64>,
    /// Hertz from one level to the next.
    pub step: f64,
    /// How far a tone spreads to each side, in hertz: 7 periods over the
    /// recording. Tones nearer to each other than that run together.
    pub spread: f64,
}

/// A frequency in hertz and its level in decibels (0 for a full-scale sine).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub frequency: f64,
    pub level: f64,
}

impl Spectrum {
    /// The spectrum of all the samples, for up to some seconds of sound (it
    /// takes about 100 bytes a sample). Tones 170 dB apart are told from each
    /// other. White noise of a given rms reads low, being spread over all
    /// levels: judge it by [`super::Fit::noise`].
    pub fn of(rate: u32, samples: &[f32]) -> Spectrum {
        Spectrum::new(samples.iter().map(|&x| f64::from(x)), rate)
    }

    pub(super) fn new(samples: impl ExactSizeIterator<Item = f64>, rate: u32) -> Spectrum {
        let count = samples.len();
        if count == 0 {
            return Spectrum {
                levels: Vec::new(),
                step: 0.0,
                spread: 0.0,
            };
        }
        // Zeros to twice the length put the levels closer together.
        let fft = Fft::new((2 * count).next_power_of_two());
        let mut wave = Wave::new(
            2.0,
            2.0 * count as f64,
            0,
            core::f64::consts::PI / count as f64,
        );
        let mut total = 0.0;
        let mut data: Vec<Complex> = samples
            .map(|x| {
                let weight = window(wave.step().1);
                total += weight;
                (x * weight, 0.0)
            })
            .collect();
        data.resize(fft.size(), (0.0, 0.0));
        fft.forward(&mut data);
        let level = |i: usize| {
            let (re, im) = data[fft.place(i)];
            let level = 2.0 * math::hypot(re, im).0 / total;
            if level.is_finite() {
                level
            } else {
                f64::INFINITY
            }
        };
        let rate = f64::from(rate);
        Spectrum {
            levels: (0..=fft.size() / 2).map(level).collect(),
            step: rate / fft.size() as f64,
            spread: LOBE * rate / count as f64,
        }
    }

    /// The strongest line; minus infinity at frequency 0 in silence.
    pub fn peak(&self) -> Line {
        self.outside(&[])
    }

    /// The strongest line outside the bands (from, to) in hertz: images,
    /// harmonics, noise. Each band is widened by `spread`, so a tone at f is
    /// left out by (f, f), and an offset by (0.0, 0.0).
    pub fn outside(&self, bands: &[(f64, f64)]) -> Line {
        self.strongest(0..self.levels.len(), |frequency| {
            !bands
                .iter()
                .any(|&(from, to)| frequency >= from - self.spread && frequency <= to + self.spread)
        })
    }

    /// The level in decibels at a frequency, or a little beside it (a
    /// period over the recording).
    pub fn level_near(&self, frequency: f64) -> f64 {
        let near = |f: f64| math::ceil(f / self.step).clamp(0.0, self.levels.len() as f64) as usize;
        let reach = self.spread / LOBE;
        // Not a number gives 0..0.
        self.strongest(near(frequency - reach)..near(frequency + reach), |_| true)
            .level
    }

    fn strongest(&self, range: core::ops::Range<usize>, wanted: impl Fn(f64) -> bool) -> Line {
        let mut best = None;
        for i in range {
            if self.levels[i] > best.map_or(0.0, |b: usize| self.levels[b])
                && wanted(i as f64 * self.step)
            {
                best = Some(i);
            }
        }
        best.map_or(
            Line {
                frequency: 0.0,
                level: f64::NEG_INFINITY,
            },
            |i| self.between(i),
        )
    }

    /// The top of the parabola through a level and its neighbours, if that
    /// level is a peak. In decibels the window's main lobe nearly is one; the
    /// narrow side lobes are not, so it adds no more than that lobe can need.
    fn between(&self, i: usize) -> Line {
        let level = db(self.levels[i]);
        let line = |by: f64, level| Line {
            frequency: (i as f64 + by) * self.step,
            level,
        };
        if i == 0 || i + 1 >= self.levels.len() {
            return line(0.0, level);
        }
        let (left, right) = (db(self.levels[i - 1]), db(self.levels[i + 1]));
        let bend = left - 2.0 * level + right;
        if !(left <= level && right <= level && bend < 0.0 && bend.is_finite()) {
            return line(0.0, level);
        }
        let by = 0.5 * (left - right) / bend;
        line(by, level + (0.25 * (right - left) * by).min(0.13))
    }
}

/// The window's weight from cos(x), x running from 0 to 2 pi over it.
fn window(cos: f64) -> f64 {
    let (mut before, mut now, mut sum, mut sign) = (1.0, cos, WINDOW[0], -1.0);
    for factor in &WINDOW[1..] {
        sum += sign * factor * now;
        (before, now) = (now, 2.0 * cos * now - before);
        sign = -sign;
    }
    sum
}

pub(super) type Complex = (f64, f64);

pub(super) fn times(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// The fast Fourier transform for one power of two. [`Fft::forward`] leaves
/// its results in bit-reversed order (see [`Fft::place`]) and
/// [`Fft::inverse`] takes them so, which saves sorting them twice.
pub(super) struct Fft {
    /// exp(-pi i k / half) at half + k, for every half = 1, 2, 4... and
    /// k < half.
    turns: Vec<Complex>,
}

impl Fft {
    /// `size` must be a power of two, 2 at least.
    pub(super) fn new(size: usize) -> Fft {
        let half = size / 2;
        let mut turns = alloc::vec![(1.0, 0.0); size];
        let mut wave = Wave::new(-1.0, size as f64, 0, 0.0);
        for turn in &mut turns[half..] {
            let (sin, cos) = wave.step();
            *turn = (cos, sin);
        }
        for i in (1..half).rev() {
            turns[i] = turns[2 * i];
        }
        Fft { turns }
    }

    pub(super) fn size(&self) -> usize {
        self.turns.len()
    }

    /// Where the transform has frequency `i`.
    pub(super) fn place(&self, i: usize) -> usize {
        i.reverse_bits() >> (self.size().leading_zeros() + 1)
    }

    /// For each k, the sum of `data[n] * exp(-2 pi i k n / size)`.
    pub(super) fn forward(&self, data: &mut [Complex]) {
        let mut half = self.size() / 2;
        while half > 0 {
            let turns = &self.turns[half..2 * half];
            for block in data.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), &turn) in low.iter_mut().zip(high).zip(turns) {
                    let (x, y) = (*a, *b);
                    *a = (x.0 + y.0, x.1 + y.1);
                    *b = times((x.0 - y.0, x.1 - y.1), turn);
                }
            }
            half /= 2;
        }
    }

    /// Undoes [`Fft::forward`], but for a factor of `size`.
    pub(super) fn inverse(&self, data: &mut [Complex]) {
        let mut half = 1;
        while half < self.size() {
            let turns = &self.turns[half..2 * half];
            for block in data.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), &turn) in low.iter_mut().zip(high).zip(turns) {
                    let (x, y) = (*a, times(*b, (turn.0, -turn.1)));
                    *a = (x.0 + y.0, x.1 + y.1);
                    *b = (x.0 - y.0, x.1 - y.1);
                }
            }
            half *= 2;
        }
    }
}
