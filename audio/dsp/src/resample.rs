//! The resampler: a windowed-sinc low-pass filter evaluated at any place
//! between two input frames, for any pair of rates and for rates that change
//! while playing.
//!
//! An output frame is the sum of `taps` input frames around its place in
//! time, each times `c sinc(c t) w(t)`: `t` is the distance in input
//! frames, `c` the cut-off (1 is the input's Nyquist frequency, less when
//! the output's is lower) and `w` a Kaiser window. The filter falls from
//! full level to 100 dB down between 0.907 and 1.093 times the lower
//! Nyquist frequency (44.1 to 48 kHz: 20.0 to 24.1 kHz), so what is heard
//! passes unchanged and an image or alias of it is 100 dB down.
//!
//! * **At the rates it was made for** the filter comes from a table with a
//!   row for each of `phases` places between two frames. When the rates'
//!   ratio allows (44.1 to 48 kHz: 160 places), every output frame falls
//!   exactly on a row. Between rows it is interpolated, with an error below
//!   -105 dB.
//! * **When [`Resampler::set_ratio`] moves the cut-off** (a sound played
//!   more than 1 % faster), the filter is computed for each output frame.
//!   Its length stays what it was, so the latency does not jump; far above
//!   the first ratio its slope is therefore less steep than it could be.
//!
//! The table and the window are the same for all resamplers of the same
//! rates, so those of a process share them (`Shelf`): 32 streams at
//! 44.1 kHz hold 205 KB instead of 6.6 MB.
//!
//! The place in time is kept in whole frames, phases and 2^-64 of a phase:
//! it does not drift, and an output frame depends only on its number and on
//! the input, not on how the calls cut either of them.

use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_rtl::math;

/// Input frames each output frame hears, when the output's rate is not the
/// lower one.
const TAPS: usize = 80;
/// The Kaiser window's shape: 108 dB in the stop band.
const BETA: f64 = 11.0;
/// Rows of the filter's table, at least (fewer for longer filters).
const PHASES: usize = 512;
/// Rows of the window's table.
const WINDOW_ROWS: usize = 64;
/// The longest filter, in lengths of [`TAPS`].
const LONGEST: f64 = 64.0;
/// Entries a table may have to hold every place the rates can ask for.
const EXACT_TABLE: usize = 256 * 1024;
/// Frames of input held beside the filter's own.
const ROOM: usize = 1024;
const MOST_CHANNELS: usize = 64;

/// A distance in time: whole input frames, phases (`1 / phases` of a frame)
/// and 2^-64 of a phase.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Step {
    frames: usize,
    phase: usize,
    sub: u64,
}

pub struct Resampler {
    channels: usize,
    taps: usize,
    phases: usize,
    /// The ratio and the cut-off it was made for, and the step of that ratio.
    made_ratio: f64,
    made_cutoff: f64,
    made_step: Step,
    /// The filter at `made_cutoff`, and the window of any other.
    filters: Arc<Filters>,
    /// What computes a filter when the table does not serve.
    design: Design,
    computed: bool,
    step: Step,
    /// Where the next output frame is: input frames still to come before
    /// it, then its place after the newest of them.
    ahead: usize,
    phase: usize,
    sub: u64,
    /// The last input, each channel by itself in `room` frames; `end` is
    /// one past the newest.
    history: Vec<f32>,
    room: usize,
    end: usize,
    /// The filter of one output frame.
    filter: Vec<f32>,
}

impl Resampler {
    /// A resampler for `channels` interleaved channels (1 to 64) from the
    /// rate `from` to the rate `to`. It starts after silence.
    pub fn new(channels: usize, from: u32, to: u32) -> Resampler {
        Resampler::sharing(channels, from, to, &IN_USE)
    }

    fn sharing(channels: usize, from: u32, to: u32, shelf: &Shelf) -> Resampler {
        let channels = channels.clamp(1, MOST_CHANNELS);
        let (from, to) = if from == 0 || to == 0 { (1, 1) } else { (from, to) };
        let made_ratio = f64::from(from) / f64::from(to);
        let made_cutoff = cutoff(made_ratio);
        let stretch = made_ratio.clamp(1.0, LONGEST);
        let taps = taps(stretch);

        // Rows on every place the rates ask for, if they are few enough.
        let common = gcd(from, to);
        let places = (to / common) as usize;
        let least = ((PHASES as f64 / stretch) as usize).max(1);
        let exact = places.saturating_mul(taps) <= EXACT_TABLE;
        let phases = if exact { least.next_multiple_of(places) } else { least };
        let made_step = if exact {
            let n = u64::from(from / common) * (phases / places) as u64;
            Step { frames: (n / phases as u64) as usize, phase: (n % phases as u64) as usize, sub: 0 }
        } else {
            step(made_ratio, phases)
        };

        let room = 2 * taps + ROOM;
        Resampler {
            channels,
            taps,
            phases,
            made_ratio,
            made_cutoff,
            made_step,
            filters: shelf.get(made_ratio.max(1.0), phases),
            design: Design::new(taps),
            computed: false,
            step: made_step,
            ahead: 1,
            phase: 0,
            sub: 0,
            history: vec![0.0; channels * room],
            room,
            end: taps,
            filter: vec![0.0; taps],
        }
    }

    /// From the next output frame on, `input_per_output` input frames pass
    /// for each output frame. Values that are no ratio are ignored.
    pub fn set_ratio(&mut self, input_per_output: f64) {
        if input_per_output.is_nan() || input_per_output <= 0.0 {
            return;
        }
        if input_per_output == self.made_ratio {
            self.step = self.made_step;
            self.computed = false;
            return;
        }
        let ratio = input_per_output.clamp(1.0 / (1u64 << 32) as f64, (1u64 << 20) as f64);
        self.step = step(ratio, self.phases);
        let c = cutoff(ratio);
        self.computed = (c - self.made_cutoff).abs() > 0.01 * self.made_cutoff;
        if self.computed {
            self.design.set_cutoff(c);
        }
    }

    /// Whole frames taken from `input` and given to `out`: it stops when
    /// `out` is full or the next output frame needs more input. Input is
    /// taken only when an output frame needs it.
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) -> (usize, usize) {
        let channels = self.channels;
        let (inputs, outputs) = (input.len() / channels, out.len() / channels);
        let (mut used, mut made) = (0, 0);
        while made < outputs {
            if self.end == self.room {
                for h in self.history.chunks_exact_mut(self.room) {
                    h.copy_within(self.end - self.taps.., 0);
                }
                self.end = self.taps;
            }
            // Lay out the input these output frames can need; what they do
            // not take is laid out again by the next call.
            let most = (outputs - made).saturating_mul(self.step.frames + 1).saturating_add(self.ahead);
            let laid = (self.room - self.end).min(inputs - used).min(most);
            let fresh = &input[used * channels..(used + laid) * channels];
            for (c, h) in self.history.chunks_exact_mut(self.room).enumerate() {
                for (to, frame) in h[self.end..self.end + laid].iter_mut().zip(fresh.chunks_exact(channels)) {
                    *to = frame[c];
                }
            }
            let (start, limit) = (self.end, self.end + laid);
            while made < outputs && self.ahead <= limit - self.end {
                self.end += self.ahead;
                self.frame(&mut out[made * channels..(made + 1) * channels]);
                made += 1;
                self.advance();
            }
            if made < outputs {
                self.ahead -= limit - self.end;
                self.end = limit;
            }
            used += self.end - start;
            if made < outputs && used == inputs {
                break;
            }
        }
        (used, made)
    }

    /// Input frames by which the output is late: output frame `n` is the
    /// sound at input frame `n * ratio - latency`.
    pub fn latency(&self) -> f64 {
        (self.taps / 2) as f64
    }

    /// Forgets the input and starts again after silence. The ratio stays.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.end = self.taps;
        (self.ahead, self.phase, self.sub) = (1, 0, 0);
    }

    /// Moves the place in time on by one output frame.
    fn advance(&mut self) {
        let (sub, carry) = self.sub.overflowing_add(self.step.sub);
        self.sub = sub;
        self.phase += self.step.phase + usize::from(carry);
        self.ahead = self.step.frames;
        if self.phase >= self.phases {
            self.phase -= self.phases;
            self.ahead += 1;
        }
    }

    /// One output frame at the present place.
    fn frame(&mut self, out: &mut [f32]) {
        let part = self.sub as f64 / TWO_64;
        let row = self.phase * self.taps;
        let filter: &[f32] = if self.computed {
            self.design.filter(&self.filters.window, (self.phase as f64 + part) / self.phases as f64, &mut self.filter);
            &self.filter
        } else if self.sub == 0 {
            &self.filters.table[row..row + self.taps]
        } else {
            let (a, b) = self.filters.table[row..row + 2 * self.taps].split_at(self.taps);
            let part = part as f32;
            for ((f, a), b) in self.filter.iter_mut().zip(a).zip(b) {
                *f = a + part * (b - a);
            }
            &self.filter
        };
        for (o, h) in out.iter_mut().zip(self.history.chunks_exact(self.room)) {
            *o = dot(filter, &h[self.end - self.taps..self.end]);
        }
    }
}

const TWO_64: f64 = 18_446_744_073_709_551_616.0;

/// The filter's cut-off for a ratio: the lower of the two Nyquist
/// frequencies, in parts of the input's.
fn cutoff(ratio: f64) -> f64 {
    if ratio > 1.0 { 1.0 / ratio } else { 1.0 }
}

/// Input frames each output frame hears, for `stretch` input frames an
/// output frame (at least 1).
fn taps(stretch: f64) -> usize {
    ((TAPS as f64 * stretch) as usize).next_multiple_of(8)
}

fn step(ratio: f64, phases: usize) -> Step {
    let frames = ratio as usize;
    let places = (ratio - frames as f64) * phases as f64;
    let phase = (places as usize).min(phases - 1);
    Step { frames, phase, sub: ((places - phase as f64) * TWO_64) as u64 }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The sum of the products, in eight sums side by side: a fixed order that
/// the compiler can give to SSE2.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            s[i] += a[i] * b[i];
        }
    }
    let [a, b, c, d] = [s[0] + s[4], s[1] + s[5], s[2] + s[6], s[3] + s[7]];
    (a + c) + (b + d)
}

/// What takes long to compute and never changes. It depends only on how many
/// input frames pass for an output frame, where that is more than one, and
/// on the number of phases: every rate that divides 44.1 kHz shares one.
struct Filters {
    /// Input frames for an output frame, at least 1.
    ratio: f64,
    phases: usize,
    window: Window,
    /// `phases + 1` rows of the filter at that ratio's cut-off.
    table: Vec<f32>,
}

impl Filters {
    fn new(ratio: f64, phases: usize) -> Filters {
        let stretch = ratio.min(LONGEST);
        let taps = taps(stretch);
        let window = Window::new(taps, stretch);
        let mut design = Design::new(taps);
        design.set_cutoff(cutoff(ratio));
        let mut table = vec![0.0; (phases + 1) * taps];
        for (i, row) in table.chunks_exact_mut(taps).enumerate() {
            design.filter(&window, i as f64 / phases as f64, row);
        }
        Filters { ratio, phases, window, table }
    }
}

/// The filters in use in this process (a DLL has its own).
static IN_USE: Shelf = Shelf::new();

/// The filters that resamplers hold, for the next one that needs the same.
/// They go with the last resampler that holds them.
///
/// Nobody waits here: whoever finds another thread at the list computes a
/// filter of its own and does not share it. A thread can be held up or ended
/// in the middle, and one that matters more must not wait for it.
struct Shelf {
    taken: AtomicBool,
    list: UnsafeCell<Vec<Weak<Filters>>>,
}

// SAFETY: only the thread that set `taken` reaches the list, and any thread
// may use and drop what is in it.
unsafe impl Sync for Shelf {}

impl Shelf {
    const fn new() -> Shelf {
        Shelf { taken: AtomicBool::new(false), list: UnsafeCell::new(Vec::new()) }
    }

    /// Runs `f` with the list, unless somebody is at it.
    fn with<R>(&self, f: impl FnOnce(&mut Vec<Weak<Filters>>) -> R) -> Option<R> {
        if self.taken.swap(true, Ordering::Acquire) {
            return None;
        }
        // SAFETY: `taken` is ours, and a call from within `f` ends above.
        let r = f(unsafe { &mut *self.list.get() });
        self.taken.store(false, Ordering::Release);
        Some(r)
    }

    fn get(&self, ratio: f64, phases: usize) -> Arc<Filters> {
        let find = |list: &mut Vec<Weak<Filters>>| list.iter().filter_map(Weak::upgrade).find(|f| f.ratio == ratio && f.phases == phases);
        if let Some(found) = self.with(find).flatten() {
            return found;
        }
        // Nobody is kept from the list by this.
        let new = Arc::new(Filters::new(ratio, phases));
        let quicker = self.with(|list| {
            let found = find(list);
            if found.is_none() {
                list.retain(|f| f.strong_count() > 0);
                list.push(Arc::downgrade(&new));
            }
            found
        });
        quicker.flatten().unwrap_or(new)
    }
}

/// The Kaiser window at every place between two frames.
struct Window {
    /// `rows + 1` rows of `taps`, interpolated between.
    gains: Vec<f32>,
    rows: usize,
}

impl Window {
    fn new(taps: usize, stretch: f64) -> Window {
        let rows = (WINDOW_ROWS as f64 / stretch) as usize + 1;
        let half = (taps / 2) as f64;
        let scale = 1.0 / bessel(BETA * BETA / 4.0);
        let mut gains = vec![0.0; (rows + 1) * taps];
        for (i, row) in gains.chunks_exact_mut(taps).enumerate() {
            for (j, w) in row.iter_mut().enumerate() {
                let t = (j as f64 + 1.0 - half - i as f64 / rows as f64) / half;
                *w = (scale * bessel(BETA * BETA / 4.0 * (1.0 - t * t).max(0.0))) as f32;
            }
        }
        Window { gains, rows }
    }
}

/// Computes the filter for a cut-off and a place between two frames.
///
/// Its core, sin(pi c (k - f)) for every whole k, is taken apart into
/// sin(pi c k) and cos(pi c k), which change only with the cut-off, and one
/// sine and cosine of `f` for each place.
struct Design {
    taps: usize,
    /// 0 before the first `set_cutoff`.
    cutoff: f64,
    /// sin(pi c k) and cos(pi c k) for k from `-taps / 2` to `taps / 2`.
    sin: Vec<f32>,
    cos: Vec<f32>,
    /// One filter before it is scaled.
    raw: Vec<f32>,
}

impl Design {
    fn new(taps: usize) -> Design {
        Design { taps, cutoff: 0.0, sin: vec![0.0; taps + 1], cos: vec![0.0; taps + 1], raw: vec![0.0; taps] }
    }

    fn set_cutoff(&mut self, cutoff: f64) {
        if cutoff == self.cutoff {
            return;
        }
        self.cutoff = cutoff;
        let half = self.taps / 2;
        for k in 0..=half {
            let (s, c) = sin_cos_pi(cutoff * k as f64);
            (self.sin[half + k], self.sin[half - k]) = (s as f32, -s as f32);
            (self.cos[half + k], self.cos[half - k]) = (c as f32, c as f32);
        }
    }

    /// The filter for an output frame `place` (0 to 1) after the frame at
    /// `taps / 2 - 1`. Its sum is 1, so a constant input stays as it is.
    fn filter(&mut self, window: &Window, place: f64, out: &mut [f32]) {
        let n = self.taps;
        let at = place * window.rows as f64;
        let row = (at as usize).min(window.rows - 1);
        let part = (at - row as f64) as f32;
        let (w0, w1) = window.gains[row * n..(row + 2) * n].split_at(n);

        // Count from the nearer of the two frames: `f` is then at most a
        // half, and only the frame counted from can be near the place.
        let (f, first) = if place <= 0.5 { (place, 1) } else { (place - 1.0, 0) };
        let (sin, cos) = (&self.sin[first..first + n], &self.cos[first..first + n]);
        let (s, c) = sin_cos_short(core::f64::consts::PI * self.cutoff * f);
        let (s, c, f) = (s as f32, c as f32, f as f32);
        let nearest = n / 2 - first;
        let raw = &mut self.raw[..n];
        for j in 0..n {
            let t = (j as i32 - nearest as i32) as f32 - f;
            raw[j] = (sin[j] * c - cos[j] * s) / t * (w0[j] + part * (w1[j] - w0[j]));
        }
        if f == 0.0 {
            raw[nearest] = (core::f64::consts::PI * self.cutoff) as f32 * w0[nearest];
        }
        let mut sums = [0.0f32; 4];
        for four in raw.as_chunks::<4>().0 {
            for i in 0..4 {
                sums[i] += four[i];
            }
        }
        let scale = 1.0 / (sums[0] + sums[1] + sums[2] + sums[3]);
        for (o, r) in out.iter_mut().zip(raw) {
            *o = *r * scale;
        }
    }
}

/// The modified Bessel function I0 of `2 sqrt(q)`, by its series.
fn bessel(q: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-17 {
        term *= q / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

/// The sine and cosine of an angle of at most a quarter turn, by their
/// series: within 1e-15, and quick, as every computed filter needs them.
fn sin_cos_short(x: f64) -> (f64, f64) {
    // 1 / (n (n + 1)), from the last term to the first.
    const SIN: [f64; 10] = [1.0 / 420.0, 1.0 / 342.0, 1.0 / 272.0, 1.0 / 210.0, 1.0 / 156.0, 1.0 / 110.0, 1.0 / 72.0, 1.0 / 42.0, 1.0 / 20.0, 1.0 / 6.0];
    const COS: [f64; 10] = [1.0 / 380.0, 1.0 / 306.0, 1.0 / 240.0, 1.0 / 182.0, 1.0 / 132.0, 1.0 / 90.0, 1.0 / 56.0, 1.0 / 30.0, 1.0 / 12.0, 1.0 / 2.0];
    let q = x * x;
    let (mut s, mut c) = (1.0, 1.0);
    for (a, b) in SIN.iter().zip(&COS) {
        s = 1.0 - q * a * s;
        c = 1.0 - q * b * c;
    }
    (x * s, c)
}

/// sin(pi x) and cos(pi x), exact where they are 0, 1 or -1.
fn sin_cos_pi(x: f64) -> (f64, f64) {
    let quarter = math::rint(2.0 * x);
    let r = core::f64::consts::PI * (x - quarter / 2.0);
    let (s, c) = (math::sin(r).0, math::cos(r).0);
    match quarter as i64 & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::SQRT_2;
    use crate::measure::{Random, Spectrum, db, fit, rms, tone};

    const LEVEL: f64 = 0.5;

    /// Half a second of a tone from `from` to `to`, without
    /// the filter's start.
    fn played(from: u32, to: u32, ratio: Option<f64>, frequency: f64) -> Vec<f32> {
        let mut r = Resampler::new(1, from, to);
        if let Some(x) = ratio {
            r.set_ratio(x);
        }
        let ratio = ratio.unwrap_or(f64::from(from) / f64::from(to));
        let mut input = vec![0.0; from as usize / 2];
        tone(from, frequency, LEVEL as f32, &mut input);
        let mut out = vec![0.0; (input.len() as f64 / ratio) as usize + 2];
        let (used, made) = r.run(&input, &mut out);
        assert_eq!(used, input.len());
        let start = (2.0 * r.latency() / ratio) as usize + 1;
        out[start..made].to_vec()
    }

    /// The level of a tone after resampling, and of all else, in dB of the
    /// tone that went in.
    fn heard(from: u32, to: u32, ratio: Option<f64>, frequency: f64) -> (f64, f64) {
        let out = played(from, to, ratio, frequency);
        // Where the tone lies when the output is taken to be at `to`.
        let place = ratio.map_or(frequency, |r| frequency * r * f64::from(to) / f64::from(from));
        let f = fit(to, &out, place);
        (db(f.level / LEVEL), db(f.noise * SQRT_2 / LEVEL))
    }

    /// The piece's exit test: 44.1 to 48 kHz.
    #[test]
    fn cd_to_48_khz_is_flat_and_clean_to_20_khz() {
        for f in (1..=100).map(|i| f64::from(i) * 200.0) {
            let (level, rest) = heard(44_100, 48_000, None, f);
            assert!(level.abs() < 0.001, "{f} Hz comes out {level} dB off");
            assert!(rest < -105.0, "{f} Hz brings {rest} dB of other sound");
        }
        // The highest single image, from a spectrum.
        for f in [997.0, 6000.0, 12_345.0, 17_000.0, 20_000.0] {
            let out = played(44_100, 48_000, None, f);
            let image = Spectrum::of(48_000, &out).outside(&[(f - 60.0, f + 60.0)]);
            assert!(image.level - db(LEVEL) < -100.0, "{f} Hz has an image: {image:?}");
        }
    }

    #[test]
    fn other_rates_keep_the_same_limits() {
        for (from, to) in [(48_000, 44_100), (22_050, 48_000), (11_025, 48_000), (8000, 48_000), (32_000, 48_000), (96_000, 48_000), (192_000, 48_000), (44_101, 48_000), (48_000, 8000)] {
            let edge = 0.907 * 0.5 * f64::from(from.min(to));
            for part in [0.05, 0.5, 0.9, 1.0] {
                let (level, rest) = heard(from, to, None, edge * part);
                assert!(level.abs() < 0.01 && rest < -100.0, "{from} to {to}, {} Hz: {level} dB, rest {rest} dB", edge * part);
            }
        }
        // What the lower rate cannot carry is gone.
        for (from, to, f) in [(96_000u32, 48_000u32, 26_500.0), (48_000, 8000, 4500.0), (48_000, 8000, 10_000.0), (192_000, 44_100, 60_000.0)] {
            let level = db(rms(&played(from, to, None, f)) * SQRT_2 / LEVEL);
            assert!(level < -100.0, "{from} to {to}: {f} Hz is still {level} dB");
        }
    }

    #[test]
    fn a_changed_ratio_is_as_clean() {
        for ratio in [0.25, 0.7123, 0.995, 1.004] {
            let (level, rest) = heard(48_000, 48_000, Some(ratio), 15_000.0);
            assert!(level.abs() < 0.01 && rest < -100.0, "ratio {ratio}: {level} dB, rest {rest} dB");
        }
        for ratio in [1.337, 2.0, 4.1] {
            let (level, rest) = heard(48_000, 48_000, Some(ratio), 3000.0);
            assert!(level.abs() < 0.01 && rest < -100.0, "ratio {ratio}: {level} dB, rest {rest} dB");
        }
    }

    #[test]
    fn equal_rates_only_delay() {
        let mut noise = Random::new(7);
        let input: Vec<f32> = (0..2000).map(|_| noise.f32()).collect();
        let mut r = Resampler::new(2, 48_000, 48_000);
        let mut out = vec![1.0; 2000];
        assert_eq!(r.run(&input, &mut out), (1000, 1000));
        let late = 2 * r.latency() as usize;
        assert!(out[..late].iter().all(|x| *x == 0.0));
        assert_eq!(out[late..], input[..2000 - late]);
    }

    #[test]
    fn a_constant_stays_and_time_does_not_drift() {
        for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (44_101, 48_000), (7, 11), (11, 7)] {
            let mut r = Resampler::new(1, from, to);
            let mut out = vec![0.0; 480];
            let (mut used, mut made) = (0u64, 0u64);
            let input = vec![0.25; 4000];
            for _ in 0..3000 {
                let (u, m) = r.run(&input, &mut out);
                assert_eq!(m, 480);
                used += u as u64;
                made += m as u64;
            }
            assert!(out.iter().all(|x| (x - 0.25).abs() < 1e-7), "{from} to {to}");
            // Output frame n is computed when input frame floor(n * ratio) is there.
            assert_eq!(used, (made - 1) * u64::from(from) / u64::from(to) + 1, "{from} to {to}");
        }
    }

    /// The other half of the exit test: every way of cutting input and
    /// output gives the same bits, also while the ratio changes.
    #[test]
    fn cuts_change_nothing() {
        let mut random = Random::new(41);
        for (from, to, channels) in [(44_100, 48_000, 2), (48_000, 44_100, 1), (44_101, 48_000, 3), (96_000, 8000, 2), (8000, 96_000, 6), (48_000, 48_000, 1)] {
            for bend in [false, true] {
                let input: Vec<f32> = (0..6000 * channels).map(|_| random.f32()).collect();
                // The ratio changes at fixed output frames.
                let ratios: Vec<f64> = (0..200).map(|i| f64::from(from) / f64::from(to) * [1.0, 1.0001, 1.6, 0.8, 0.999, 3.0, 0.1][i % 7]).collect();
                let play = |cut: &mut dyn FnMut() -> (usize, usize)| {
                    let mut r = Resampler::new(channels, from, to);
                    let mut out: Vec<f32> = Vec::new();
                    let mut used = 0;
                    let mut idle = 0;
                    while idle < 200 {
                        let (i, o) = cut();
                        let made = out.len() / channels;
                        let mut o = o;
                        if bend {
                            if made / 97 < ratios.len() {
                                r.set_ratio(ratios[made / 97]);
                            }
                            o = o.min(97 - made % 97);
                        }
                        let i = i.min(input.len() / channels - used);
                        let mut piece = vec![0.0; o * channels + channels - 1];
                        let (u, m) = r.run(&input[used * channels..(used + i) * channels], &mut piece);
                        assert!(u <= i && m <= o);
                        used += u;
                        out.extend_from_slice(&piece[..m * channels]);
                        idle = if u + m == 0 { idle + 1 } else { 0 };
                    }
                    assert_eq!(used, input.len() / channels);
                    out
                };
                let whole = play(&mut || (usize::MAX, 100_000));
                for most in [1, 3, 50, 3000] {
                    let pieces = play(&mut || (random.next() as usize % (most + 1), random.next() as usize % (most + 1)));
                    assert!(whole.iter().map(|x| x.to_bits()).eq(pieces.iter().map(|x| x.to_bits())), "{from} to {to}, cuts up to {most}, bend {bend}");
                }
            }
        }
    }

    #[test]
    fn channels_do_not_touch() {
        let mut random = Random::new(3);
        let parts: Vec<Vec<f32>> = (0..5).map(|_| (0..900).map(|_| random.f32()).collect()).collect();
        let input: Vec<f32> = (0..900).flat_map(|i| parts.iter().map(move |p| p[i])).collect();
        let mut out = vec![0.0; 5 * 1000];
        let (_, made) = Resampler::new(5, 44_100, 48_000).run(&input, &mut out);
        for (c, part) in parts.iter().enumerate() {
            let mut alone = vec![0.0; 1000];
            assert_eq!(Resampler::new(1, 44_100, 48_000).run(part, &mut alone).1, made);
            assert!((0..made).all(|i| out[i * 5 + c] == alone[i]));
        }
    }

    #[test]
    fn equal_filters_are_made_once() {
        let shelf = Shelf::new();
        let (a, b) = (shelf.get(1.0, 640), shelf.get(1.0, 640));
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &shelf.get(1.0, 512)) && !Arc::ptr_eq(&a, &shelf.get(1.5, 640)));
        // While somebody is at the list there is one all the same, unshared.
        let own = shelf.with(|_| shelf.get(1.0, 640)).unwrap();
        assert!(!Arc::ptr_eq(&a, &own) && a.table == own.table);
        // Unused ones are gone, and leave no more than an entry till the next.
        drop((a, b));
        let c = shelf.get(1.0, 640);
        assert_eq!((shelf.with(|list| list.len()), Arc::strong_count(&c)), (Some(1), 1));

        // The resamplers do it, whatever their channels. (Another test may be
        // at the list just now, and is not waited for.)
        assert!((0..100).any(|_| {
            let (a, b) = (Resampler::new(2, 44_100, 48_000), Resampler::new(1, 22_050, 48_000));
            Arc::ptr_eq(&a.filters, &b.filters)
        }));
    }

    /// Two that share a filter, one of them with a ratio that changes, give
    /// what each gives with a filter to itself.
    #[test]
    fn a_shared_filter_gives_the_same_bits() {
        let mut random = Random::new(23);
        let input: Vec<f32> = (0..8000).map(|_| random.f32()).collect();
        for (from, to) in [(44_100u32, 48_000u32), (44_101, 48_000), (96_000, 48_000)] {
            let turn = |r: &mut Resampler, used: &mut usize, bend: Option<usize>| {
                if let Some(i) = bend {
                    r.set_ratio(f64::from(from) / f64::from(to) * [1.0, 1.6, 0.8, 1.001][i % 4]);
                }
                let mut out = vec![0.0; 200];
                let (took, made) = r.run(&input[*used..], &mut out);
                assert_eq!(made, 200);
                *used += took;
                out.into_iter().map(f32::to_bits).collect::<Vec<u32>>()
            };
            let shelf = Shelf::new();
            let mut together = [0, 1].map(|_| Resampler::sharing(1, from, to, &shelf));
            assert!(Arc::ptr_eq(&together[0].filters, &together[1].filters));
            let mut alone = [0, 1].map(|_| Resampler::sharing(1, from, to, &Shelf::new()));
            let mut used = [[0; 2]; 2];
            for i in 0..12 {
                for (k, bend) in [Some(i), None].into_iter().enumerate() {
                    assert_eq!(turn(&mut together[k], &mut used[0][k], bend), turn(&mut alone[k], &mut used[1][k], bend), "{from} to {to}, turn {i}");
                }
            }
        }
    }

    #[test]
    fn a_reset_forgets() {
        let mut random = Random::new(5);
        let input: Vec<f32> = (0..3000).map(|_| random.f32()).collect();
        let mut r = Resampler::new(1, 44_100, 48_000);
        let (mut a, mut b) = (vec![0.0; 2500], vec![0.0; 2500]);
        r.run(&input, &mut a);
        r.reset();
        r.run(&input, &mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn odd_arguments_do_no_harm() {
        let input = vec![0.5; 5000];
        let mut out = vec![0.0; 300];
        for (channels, from, to) in [(0, 0, 0), (1, 0, 48_000), (1, u32::MAX, 1), (1, 1, u32::MAX), (1000, 44_100, 48_000), (2, u32::MAX, u32::MAX - 1), (3, 384_000, 8000)] {
            let mut r = Resampler::new(channels, from, to);
            for ratio in [None, Some(0.0), Some(-1.0), Some(f64::NAN), Some(f64::INFINITY), Some(1e-300), Some(1e300), Some(1024.0), Some(1.0 / 1024.0), Some(1.0)] {
                if let Some(x) = ratio {
                    r.set_ratio(x);
                }
                for (i, o) in [(5000, 300), (0, 300), (5000, 0), (7, 5), (0, 0)] {
                    let (u, m) = r.run(&input[..i], &mut out[..o]);
                    assert!(u <= i && m <= o);
                }
            }
            assert!(out.iter().all(|x| x.is_finite()));
            assert!(r.latency() > 0.0);
        }
    }

    #[test]
    fn the_short_series_is_right() {
        for i in -1000..=1000 {
            let x = core::f64::consts::FRAC_PI_2 * f64::from(i) / 1000.0;
            let (s, c) = sin_cos_short(x);
            assert!((s - x.sin()).abs() < 1e-15 && (c - x.cos()).abs() < 1e-15);
        }
    }
}
