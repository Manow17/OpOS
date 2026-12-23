//! What can only be measured in a recording: a tone's frequency, level and
//! distortion, and where a known sound is. (`record.rs` compares exactly.)

use super::Recording;
use std::f64::consts::TAU;
use std::fmt;
use std::ops::Range;

impl Recording {
    /// One channel (0 is left) of a range of frames that must lie in the
    /// file, with full scale at 1.0.
    pub fn channel(&self, channel: usize, range: Range<usize>) -> Vec<f64> {
        assert!(channel < self.channels, "channel {channel} of {}", self.channels);
        let samples = &self.samples[range.start * self.channels..range.end * self.channels];
        samples.iter().skip(channel).step_by(self.channels).map(|&s| f64::from(s) / 32768.0).collect()
    }

    /// Measures the sine in a range of one channel; see `measure_tone`.
    pub fn tone(&self, channel: usize, range: Range<usize>) -> Option<Tone> {
        measure_tone(&self.channel(channel, range), self.rate)
    }

    /// Where in a range of one channel a known sound (`i16`, `f32` or `f64`
    /// samples at the file's rate) fits best; see `find_sound`. The position
    /// counts from the start of the file.
    pub fn find_sound<S: Copy + Into<f64>>(&self, channel: usize, range: Range<usize>, sound: &[S]) -> Option<Found> {
        let start = range.start;
        find_sound(&self.channel(channel, range), sound).map(|f| Found { frame: f.frame + start, ..f })
    }
}

// ---------------------------------------------------- Fourier transform ----

/// A fast Fourier transform of a power of two of complex numbers.
struct Fft {
    /// cos and -sin of the first half turn.
    turns: Vec<(f64, f64)>,
}

impl Fft {
    fn new(size: usize) -> Fft {
        assert!(size.is_power_of_two());
        let turn = |i: usize| {
            let (s, c) = (TAU * i as f64 / size as f64).sin_cos();
            (c, -s)
        };
        Fft { turns: (0..size / 2).map(turn).collect() }
    }

    /// Transforms in place. With the real and imaginary parts swapped, in and
    /// out, this is the inverse times the size.
    fn run(&self, re: &mut [f64], im: &mut [f64]) {
        let size = re.len();
        assert!(im.len() == size && size == (2 * self.turns.len()).max(1));
        let mut j = 0;
        for i in 1..size {
            // Counts j up from its highest bit.
            let mut bit = size >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < size {
            let stride = size / 2 / half;
            for (re, im) in re.chunks_exact_mut(2 * half).zip(im.chunks_exact_mut(2 * half)) {
                let ((re0, re1), (im0, im1)) = (re.split_at_mut(half), im.split_at_mut(half));
                for k in 0..half {
                    let (c, s) = self.turns[k * stride];
                    let (r, i) = (re1[k] * c - im1[k] * s, re1[k] * s + im1[k] * c);
                    (re1[k], im1[k]) = (re0[k] - r, im0[k] - i);
                    re0[k] += r;
                    im0[k] += i;
                }
            }
            half *= 2;
        }
    }
}

// ---------------------------------------------------------------- tones ----

/// The strongest sine in a stretch of sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// In Hz.
    pub frequency: f64,
    /// In dBFS: 0 is a sine whose peaks reach full scale.
    pub level: f64,
    /// Everything else but a constant offset (harmonics and noise over the
    /// whole band), in dB relative to the sine. Rounding to 16 bits alone
    /// gives -98.1 for a sine at 0 dBFS, and more for quieter ones.
    pub thd_n: f64,
}

impl fmt::Display for Tone {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:.3} Hz at {:.3} dBFS, THD+N {:.1} dB", self.frequency, self.level, self.thd_n)
    }
}

/// a cos(wt) + b sin(wt) + c, with t in samples from the middle.
#[derive(Clone, Copy)]
struct Sine {
    w: f64,
    a: f64,
    b: f64,
    c: f64,
    /// The sum of the squares of what it leaves over.
    rest: f64,
}

/// Solves a symmetric system. An unknown on which nothing depends (as the
/// sine's part at half the sample rate) becomes 0.
fn solve<const N: usize>(mut m: [[f64; N]; N], mut v: [f64; N]) -> [f64; N] {
    let scale: [f64; N] = std::array::from_fn(|i| m[i][i]);
    let mut used = [true; N];
    for i in 0..N {
        // The matrix is positive, so the diagonal serves as pivots.
        if m[i][i] <= 1e-13 * scale[i] {
            used[i] = false;
            continue;
        }
        for r in i + 1..N {
            let q = m[r][i] / m[i][i];
            for c in i..N {
                m[r][c] -= q * m[i][c];
            }
            v[r] -= q * v[i];
        }
    }
    let mut x = [0.0; N];
    for i in (0..N).rev() {
        if used[i] {
            x[i] = (v[i] - (i + 1..N).map(|c| m[i][c] * x[c]).sum::<f64>()) / m[i][i];
        }
    }
    x
}

/// The best sum of `N` functions of time for the samples: their factors.
fn least_squares<const N: usize>(samples: &[f64], functions: impl Fn(f64) -> [f64; N]) -> [f64; N] {
    let middle = (samples.len() / 2) as f64;
    let (mut m, mut v) = ([[0.0; N]; N], [0.0; N]);
    for (i, &x) in samples.iter().enumerate() {
        let g = functions(i as f64 - middle);
        for r in 0..N {
            for c in r..N {
                m[r][c] += g[r] * g[c];
            }
            v[r] += g[r] * x;
        }
    }
    for r in 1..N {
        for c in 0..r {
            m[r][c] = m[c][r];
        }
    }
    solve(m, v)
}

impl Sine {
    /// The best sine of the frequency `w` (radians a sample).
    fn at(samples: &[f64], w: f64) -> Sine {
        let [a, b, c] = least_squares(samples, |t| {
            let (s, c) = (w * t).sin_cos();
            [c, s, 1.0]
        });
        let middle = (samples.len() / 2) as f64;
        let left = |(i, x): (usize, &f64)| {
            let (sin, cos) = (w * (i as f64 - middle)).sin_cos();
            (x - (a * cos + b * sin + c)).powi(2)
        };
        Sine { w, a, b, c, rest: samples.iter().enumerate().map(left).sum() }
    }

    /// The best sine of any frequency near this one's (Gauss-Newton: the
    /// frequency's change is a fourth unknown).
    fn refine(self, samples: &[f64]) -> Sine {
        let half = samples.len() as f64 / 2.0;
        let Sine { mut w, mut a, mut b, .. } = self;
        for _ in 0..12 {
            let [na, nb, _, d] = least_squares(samples, |t| {
                let (s, c) = (w * t).sin_cos();
                [c, s, 1.0, t / half * (b * c - a * s)]
            });
            (a, b) = (na, nb);
            w += d / half;
            if !(w > 0.0 && w < TAU / 2.0) {
                return self;
            }
            if d.abs() < 1e-10 {
                break;
            }
        }
        let better = Sine::at(samples, w);
        if better.rest <= self.rest { better } else { self }
    }
}

/// Measures the strongest sine in `samples` (full scale 1.0): the highest
/// peak of a windowed Fourier transform, then a least-squares fit of a sine
/// and a constant. `None` for silence, a constant and fewer than 16 samples.
///
/// The sine should last for the whole stretch and two periods or more. Noise
/// alone gives some sine too, with a `thd_n` near or above 0.
pub fn measure_tone(samples: &[f64], rate: u32) -> Option<Tone> {
    // The transform of 65,536 samples from the middle is enough to start
    // from; the fit then takes in more and more.
    const FIRST: usize = 1 << 16;
    let middle = |len: usize| &samples[(samples.len() - len) / 2..][..len];
    let mut len = samples.len().min(FIRST);
    let part = middle(len);
    if len < 16 || part.iter().all(|&x| x == part[0]) {
        return None;
    }
    let mean = part.iter().sum::<f64>() / len as f64;
    let size = (2 * len).next_power_of_two();
    let hann = |i: usize| 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / len as f64).cos();
    let mut re: Vec<f64> = part.iter().enumerate().map(|(i, x)| (x - mean) * hann(i)).collect();
    re.resize(size, 0.0);
    let mut im = vec![0.0; size];
    Fft::new(size).run(&mut re, &mut im);
    let power = |i: &usize| re[*i].powi(2) + im[*i].powi(2);
    let peak = (1..=size / 2).max_by(|a, b| power(a).total_cmp(&power(b)))?;
    // The best frequency around the peak, near enough for the fit.
    let near = (-6..=6).map(|d| peak as f64 + f64::from(d) / 2.0).filter(|&bin| bin > 0.0 && bin <= size as f64 / 2.0);
    let fits = near.map(|bin| Sine::at(part, TAU * bin / size as f64));
    let mut sine = fits.min_by(|a, b| a.rest.total_cmp(&b.rest))?.refine(part);
    while len < samples.len() {
        len = samples.len().min(2 * len);
        let part = middle(len);
        sine = Sine::at(part, sine.w).refine(part);
    }
    let power = (sine.a.powi(2) + sine.b.powi(2)) / 2.0;
    Some(Tone {
        frequency: sine.w / TAU * f64::from(rate),
        level: 10.0 * (2.0 * power).log10(),
        thd_n: 10.0 * (sine.rest / len as f64 / power).log10(),
    })
}

// --------------------------------------------------------- known sounds ----

/// Where a known sound fits best.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// Where its first sample is.
    pub frame: usize,
    /// How alike the two are there: 1 is the same but for the volume and a
    /// constant offset, 0 unrelated.
    pub correlation: f64,
}

/// Finds a known sound in `samples`: the place with the highest normalised
/// correlation (the first of several), whatever the volume. The sound must be
/// there as a whole. `None` if it is longer than the samples or either is
/// constant.
pub fn find_sound<S: Copy + Into<f64>>(samples: &[f64], sound: &[S]) -> Option<Found> {
    let n = sound.len();
    if n < 2 || n > samples.len() {
        return None;
    }
    // Without its mean, the sound's sum with a stretch does not depend on the
    // stretch's own mean.
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
    let mut sound: Vec<f64> = sound.iter().map(|&s| s.into()).collect();
    let m = mean(&sound);
    sound.iter_mut().for_each(|s| *s -= m);
    let energy = sound.iter().map(|s| s * s).sum::<f64>();
    if sound.iter().all(|&s| s.abs() <= 1e-12 * m.abs()) {
        return None;
    }
    // Blocks that overlap by the sound's length, two at a time: one in the
    // real and one in the imaginary part, which a real sound keeps apart.
    let size = (4 * n).next_power_of_two().max(4096);
    let step = size - n + 1;
    let fft = Fft::new(size);
    let (mut sre, mut sim) = (sound.clone(), vec![0.0; size]);
    sre.resize(size, 0.0);
    fft.run(&mut sre, &mut sim);
    let places = samples.len() - n + 1;
    let mut best: Option<Found> = None;
    for start in (0..places).step_by(2 * step) {
        let block = |start: usize| {
            let mut b = samples[start.min(samples.len())..samples.len().min(start + size)].to_vec();
            b.resize(size, 0.0);
            b
        };
        let (first, second) = (block(start), block(start + step));
        let (mut re, mut im) = (first.clone(), second.clone());
        fft.run(&mut re, &mut im);
        for i in 0..size {
            let (r, j) = (re[i] * sre[i] + im[i] * sim[i], im[i] * sre[i] - re[i] * sim[i]);
            (re[i], im[i]) = (r / size as f64, j / size as f64);
        }
        fft.run(&mut im, &mut re);
        for (start, block, sums) in [(start, &first, &re), (start + step, &second, &im)] {
            // The stretch's energy without its mean, from running sums. What
            // is below their rounding errors is silence.
            let (mut sum, mut squares) = (block[..n].iter().sum::<f64>(), block[..n].iter().map(|x| x * x).sum::<f64>());
            let floor = 1e-11 * block.iter().map(|x| x * x).sum::<f64>();
            for i in 0..step.min(places.saturating_sub(start)) {
                let own = squares - sum * sum / n as f64;
                if own > floor {
                    let correlation = sums[i] / (own * energy).sqrt();
                    // Equal places differ by rounding: the first one counts.
                    if best.is_none_or(|b| correlation > b.correlation + 1e-9) {
                        best = Some(Found { frame: start + i, correlation });
                    }
                }
                if let Some(new) = block.get(i + n) {
                    sum += new - block[i];
                    squares += new * new - block[i] * block[i];
                }
            }
        }
    }
    // The exact figure for the place that was found.
    best.map(|b| {
        let here = &samples[b.frame..b.frame + n];
        let m = mean(here);
        let (both, own) = here.iter().zip(&sound).fold((0.0, 0.0), |(p, q), (x, s)| (p + (x - m) * s, q + (x - m).powi(2)));
        Found { correlation: both / (own * energy).sqrt(), ..b }
    })
}
