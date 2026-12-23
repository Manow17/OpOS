//! FXEQ: four peaking bands in a row. Each adds `gain - 1` times a band
//! pass whose shape does not depend on the gain; this is what Windows's
//! response is (its first samples agree to about 1e-6).

use super::{Blend, Dsp, float, settle, within};
use alloc::vec::Vec;
use core::cell::Cell;
use core::f64::consts::PI;
use opos_rtl::math;

const BANDS: usize = 4;

/// A band's `gain - 1` and its band pass: `b (1 - z^-2) / (1 + a1 z^-1 + a2 z^-2)`.
#[derive(Clone, Copy, Default)]
struct Band {
    boost: f32,
    b: f32,
    a1: f32,
    a2: f32,
}

pub struct Equalizer {
    bands: [Band; BANDS],
    /// Two samples of memory for each band of each channel.
    memory: Vec<[[f32; 2]; BANDS]>,
    rate: u32,
}

impl Equalizer {
    pub fn new(channels: usize, rate: u32) -> Equalizer {
        Equalizer { bands: Default::default(), memory: alloc::vec![[[0.0; 2]; BANDS]; channels], rate }
    }
}

impl Dsp for Equalizer {
    /// FXEQ_PARAMETERS: centre frequency, gain and bandwidth of each band.
    fn set(&mut self, bytes: &[u8]) {
        for (i, band) in self.bands.iter_mut().enumerate() {
            let at = i * 12;
            // Windows takes any frequency and becomes unstable above half the rate.
            let centre = f64::from(within(float(bytes, at), 1.0, self.rate as f32 * 0.499));
            let gain = within(float(bytes, at + 4), 0.0, 1000.0);
            let width = f64::from(within(float(bytes, at + 8), 0.001, 100.0));
            let angle = 2.0 * PI * centre / f64::from(self.rate);
            let alpha = math::sin(angle).0 * width;
            let scale = 1.0 / (1.0 + alpha);
            *band = Band { boost: gain - 1.0, b: (alpha * scale) as f32, a1: (-2.0 * math::cos(angle).0 * scale) as f32, a2: ((1.0 - alpha) * scale) as f32 };
        }
    }

    fn reset(&mut self) {
        self.memory.fill([[0.0; 2]; BANDS]);
    }

    fn run(&mut self, input: &[Cell<f32>], out: &[Cell<f32>], _sound: bool, mut blend: Blend) {
        let channels = self.memory.len();
        for (from, to) in input.chunks_exact(channels).zip(out.chunks_exact(channels)) {
            for (c, memory) in self.memory.iter_mut().enumerate() {
                let x = from[c].get();
                let mut y = x;
                for (band, m) in self.bands.iter().zip(memory) {
                    let pass = band.b * y + m[0];
                    m[0] = settle(m[1] - band.a1 * pass);
                    m[1] = settle(-band.b * y - band.a2 * pass);
                    y += band.boost * pass;
                }
                to[c].set(blend.mix(x, y));
            }
            blend.next();
        }
    }
}
