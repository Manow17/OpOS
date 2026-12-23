//! FXEcho: one delay line for each channel, whose feedback passes a mean of
//! two neighbouring samples. Windows's own arithmetic, found by trying
//! orders of operations until noise came out the same to the last bit.

use super::{Blend, Dsp, float, settle, sqrt};
use alloc::vec::Vec;
use core::cell::Cell;

/// Samples a line has beyond the longest delay (measured: a delay of 0
/// comes back after the longest delay plus 16).
const SPARE: usize = 16;

pub struct Echo {
    line: Vec<f32>,
    /// What each channel's line last gave back to itself: the mean's older
    /// half, which new parameters do not change any more.
    last: Vec<f32>,
    channels: usize,
    rate: u32,
    /// Frames in the line, and the one written next.
    length: usize,
    at: usize,
    wet: f32,
    feedback: f32,
    /// How loud the input enters the line, so that echoes keep their sum.
    gain: f32,
    delay: usize,
}

impl Echo {
    /// `longest` is the longest delay in milliseconds.
    pub fn new(channels: usize, rate: u32, longest: f32) -> Echo {
        let length = (longest * rate as f32 / 1000.0) as usize + SPARE;
        Echo { line: alloc::vec![0.0; length * channels], last: alloc::vec![0.0; channels], channels, rate, length, at: 0, wet: 0.5, feedback: 0.5, gain: 0.0, delay: 0 }
    }
}

impl Dsp for Echo {
    /// FXECHO_PARAMETERS: WetDryMix, Feedback, Delay. A delay beyond the
    /// line's length wraps around in it, as on Windows.
    fn set(&mut self, bytes: &[u8]) {
        let (wet, feedback, delay) = (float(bytes, 0), float(bytes, 4), float(bytes, 8));
        self.wet = if wet.is_finite() { wet } else { 0.0 };
        self.feedback = if feedback.is_finite() { feedback.clamp(0.0, 1.0) } else { 0.0 };
        self.gain = sqrt(1.0 - self.feedback * self.feedback);
        self.delay = ((delay * self.rate as f32 / 1000.0) as i64).rem_euclid(self.length as i64) as usize;
    }

    fn reset(&mut self) {
        self.line.fill(0.0);
        self.last.fill(0.0);
    }

    fn run(&mut self, input: &[Cell<f32>], out: &[Cell<f32>], sound: bool, blend: Blend) {
        let half = self.feedback * 0.5;
        let (mut wet, step) = blend.ramp(self.wet, input.len() / self.channels);
        for (from, to) in input.chunks_exact(self.channels).zip(out.chunks_exact(self.channels)) {
            let delayed = if self.at >= self.delay { self.at - self.delay } else { self.at + self.length - self.delay };
            for c in 0..self.channels {
                let x = if sound { from[c].get() } else { -0.0 };
                let a = self.line[delayed * self.channels + c];
                let newer = half * a;
                let older = core::mem::replace(&mut self.last[c], newer);
                self.line[self.at * self.channels + c] = settle(self.gain * x + (newer + older));
                to[c].set(x + wet * (a - x));
            }
            self.at = if self.at + 1 == self.length { 0 } else { self.at + 1 };
            wet += step;
        }
    }
}
