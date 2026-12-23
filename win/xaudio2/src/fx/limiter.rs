//! FXMasteringLimiter: makes quiet sound louder and never lets a sample
//! leave [-1, 1]. The curve (a sine of 0.01, 0.1 and 0.25 comes out at 0.10,
//! 0.41 and 0.69 with the usual loudness), the latency and the speed of the
//! release are Windows's; the way there is OpOS's own.

use super::{Blend, Dsp, uint, within};
use alloc::vec::Vec;
use core::cell::Cell;
use opos_rtl::math;

/// Parts the latency is divided in; the gain is a straight line in each.
const PARTS: usize = 16;
/// The highest gain: that of a sine of 0.003.
const MOST: f32 = 16.0;

pub struct Limiter {
    channels: usize,
    rate: u32,
    /// What came in during the last `PARTS` parts, `part` frames each.
    delayed: Vec<f32>,
    part: usize,
    at: usize,
    /// The highest sample of each part in `delayed`, and where the current one is.
    peaks: [f32; PARTS],
    now: usize,
    /// The highest sample and the sum of squares of the part coming in.
    peak: f32,
    squares: f32,
    /// The running mean of the squares, and how much a part changes it.
    mean: f32,
    keep: f32,
    /// The gain, and what each frame adds to it.
    gain: f32,
    slope: f32,
    /// The gain for a mean square of 1, and how much it may grow in a part.
    drive: f32,
    release: f32,
}

impl Limiter {
    pub fn new(channels: usize, rate: u32) -> Limiter {
        // Measured: 512 frames at 22050 Hz, 1024 at 44100 and 48000, 2048 at 96000.
        let latency = (u64::from(rate) * 1024 / 48000).max(PARTS as u64).next_power_of_two() as usize;
        let part = latency / PARTS;
        let keep = math::exp(-(part as f64) / (0.05 * f64::from(rate))).0 as f32;
        Limiter {
            channels,
            rate,
            delayed: alloc::vec![0.0; latency * channels],
            part,
            at: 0,
            peaks: [0.0; PARTS],
            now: 0,
            peak: 0.0,
            squares: 0.0,
            mean: 0.0,
            keep,
            gain: 1.0,
            slope: 0.0,
            drive: 1.0,
            release: 1.0,
        }
    }

    /// The gain that keeps `peak` within 1.
    fn limit(peak: f32) -> f32 {
        if peak * MOST > 1.0 { 1.0 / peak } else { MOST }
    }

    /// A part has come in, and the oldest is about to go out: where the
    /// gain has to be at that one's end.
    fn plan(&mut self) {
        self.peaks[self.now] = self.peak;
        self.now = (self.now + 1) % PARTS;
        let mean = self.squares / (self.part * self.channels) as f32;
        self.mean = self.mean * self.keep + mean * (1.0 - self.keep);
        (self.peak, self.squares) = (0.0, 0.0);
        let loud = if self.mean > 1e-12 { self.drive * math::pow(f64::from(self.mean), -0.21).0 as f32 } else { MOST };
        // As high as the release allows, but at each part's limit when it
        // begins, and going down evenly until then.
        let mut end = (self.gain.max(1e-3) * self.release).min(loud.max(self.gain + (loud - self.gain) / PARTS as f32)).min(MOST);
        for ahead in 0..PARTS {
            let limit = Self::limit(self.peaks[(self.now + ahead) % PARTS]);
            end = end.min(if limit < self.gain && ahead > 1 { self.gain + (limit - self.gain) / ahead as f32 } else { limit });
        }
        self.slope = (end - self.gain) / self.part as f32;
    }
}

impl Dsp for Limiter {
    /// FXMASTERINGLIMITER_PARAMETERS: Release, Loudness.
    fn set(&mut self, bytes: &[u8]) {
        let (release, loudness) = (uint(bytes, 0).clamp(1, 20), uint(bytes, 4).clamp(1, 1800));
        // Measured: 25 dB a second for each step of the release.
        let part = self.part as f64 / f64::from(self.rate);
        self.release = math::exp(2.88 * f64::from(release) * part).0 as f32;
        self.drive = (1.35 * math::pow(f64::from(loudness) / 1000.0, 0.873).0) as f32;
    }

    fn reset(&mut self) {
        self.delayed.fill(0.0);
        self.peaks = [0.0; PARTS];
        (self.at, self.now, self.peak, self.squares, self.mean, self.gain, self.slope) = (0, 0, 0.0, 0.0, 0.0, 1.0, 0.0);
    }

    fn run(&mut self, input: &[Cell<f32>], out: &[Cell<f32>], _sound: bool, mut blend: Blend) {
        for (from, to) in input.chunks_exact(self.channels).zip(out.chunks_exact(self.channels)) {
            if self.at.is_multiple_of(self.part) {
                self.plan();
            }
            let place = &mut self.delayed[self.at * self.channels..][..self.channels];
            for ((from, to), old) in from.iter().zip(to).zip(place) {
                let x = from.get();
                let taken = within(x, -1e6, 1e6);
                self.peak = self.peak.max(taken.abs());
                self.squares += taken * taken;
                to.set(blend.mix(x, (*old * self.gain).clamp(-1.0, 1.0)));
                *old = taken;
            }
            self.gain += self.slope;
            self.at = (self.at + 1) % (self.part * PARTS);
            blend.next();
        }
    }
}
