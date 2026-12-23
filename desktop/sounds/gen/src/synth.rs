//! A small synthesizer of struck things: a note is a few sine waves
//! (partials) that start together and die away, each at its own speed.
//!
//! The files must come out the same on every host, so everything here is
//! plain arithmetic on doubles and the C library functions of `opos-rtl`,
//! never the host's own `sin`, `exp` or `powf`, which differ from system to
//! system.

use crate::RATE;
use opos_rtl::math;
use std::f64::consts::{FRAC_PI_2, TAU};

/// The window in which loudness is measured, in ms: about as long as the
/// ear takes to judge it.
const LOUDNESS_MS: u32 = 100;
/// The fade to nothing at the end of every sound, in ms.
const FADE_MS: u32 = 30;

/// One sine wave of a voice, relative to the note's fundamental.
pub struct Partial {
    /// Its frequency; a little off the whole numbers, as in a real bar.
    pub ratio: f64,
    pub level: f64,
    /// How long it rings.
    pub ring: f64,
}

/// What is struck.
pub struct Voice {
    /// How long a note takes to reach its full level. Short sounds hard,
    /// too short clicks.
    pub attack_ms: u32,
    pub partials: &'static [Partial],
}

pub struct Note {
    /// When it is struck.
    pub at_ms: u32,
    /// Its pitch as a MIDI key: 69 is A4 (440 Hz), 12 to the octave.
    pub key: i32,
    /// The time in which the fundamental falls to 1/e (-8.7 dB).
    pub ring_ms: u32,
    pub level: f64,
}

/// A whole sound.
pub struct Design {
    /// Its event in `opos_winabi::sounds::EVENTS`.
    pub alias: &'static str,
    pub voice: &'static Voice,
    pub ms: u32,
    /// Loudness against the other sounds, in dB: the ear hears low notes
    /// as quieter than high ones of the same power.
    pub trim_db: f64,
    pub notes: &'static [Note],
}

fn sin(x: f64) -> f64 {
    math::sin(x).0
}

fn exp(x: f64) -> f64 {
    math::exp(x).0
}

fn pow(x: f64, y: f64) -> f64 {
    math::pow(x, y).0
}

fn frames(ms: u32) -> usize {
    (ms * RATE / 1000) as usize
}

/// A raised cosine: 0 at 0, 1 from `len` on, level at both ends.
fn ramp(i: usize, len: usize) -> f64 {
    if i >= len {
        return 1.0;
    }
    let s = sin(FRAC_PI_2 * i as f64 / len as f64);
    s * s
}

/// Plays a design with its loudest 100 ms at `target_db` (plus its trim),
/// as samples of -1 to 1.
pub fn render(design: &Design, target_db: f64) -> Vec<f64> {
    let mut out = vec![0.0; frames(design.ms)];
    for note in design.notes {
        strike(&mut out[frames(note.at_ms)..], design.voice, note);
    }
    let last = out.len() - 1;
    for (i, x) in out.iter_mut().enumerate() {
        *x *= ramp(last - i, frames(FADE_MS));
    }
    let gain = pow(10.0, (target_db + design.trim_db) / 20.0) / loudest_rms(&out);
    out.iter_mut().for_each(|x| *x *= gain);
    out
}

/// Adds a note, struck at the start of `out`, to what rings there already.
fn strike(out: &mut [f64], voice: &Voice, note: &Note) {
    let rate = f64::from(RATE);
    let pitch = 440.0 * pow(2.0, f64::from(note.key - 69) / 12.0);
    let attack = frames(voice.attack_ms);
    for p in voice.partials {
        let freq = pitch * p.ratio;
        let decay = exp(-1000.0 / (f64::from(note.ring_ms) * p.ring * rate));
        let mut level = note.level * p.level;
        for (i, x) in out.iter_mut().enumerate() {
            *x += level * ramp(i, attack) * sin(TAU * freq * i as f64 / rate);
            level *= decay;
        }
    }
}

/// The root mean square of the loudest 100 ms (of everything, if shorter).
pub fn loudest_rms(x: &[f64]) -> f64 {
    let window = frames(LOUDNESS_MS).min(x.len());
    // sums[i]: the energy before sample i.
    let mut sums = vec![0.0];
    let mut sum = 0.0;
    for v in x {
        sum += v * v;
        sums.push(sum);
    }
    let most = (window..=x.len()).map(|end| sums[end] - sums[end - window]).fold(0.0, f64::max);
    pow(most / window as f64, 0.5)
}

/// Samples of -1 to 1 as 16-bit ones: the one place that rounds, to the
/// nearest, halves away from zero (`as` drops the fraction and saturates).
pub fn quantize(x: &[f64]) -> Vec<i16> {
    x.iter()
        .map(|v| {
            let v = v * 32768.0;
            (if v < 0.0 { v - 0.5 } else { v + 0.5 }) as i16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_is_to_the_nearest_and_halves_go_away_from_zero() {
        let steps = [0.0, 0.4, 0.5, 1.4, -0.4, -0.5, -1.5, 40000.0, -40000.0];
        assert_eq!(quantize(&steps.map(|v| v / 32768.0)), [0, 0, 1, 1, 0, -1, -2, i16::MAX, i16::MIN]);
    }

    #[test]
    fn loudness_is_that_of_the_loudest_window() {
        // 100 ms at one half in the middle of silence.
        let mut x = vec![0.0; frames(400)];
        x[frames(150)..frames(250)].fill(0.5);
        assert!((loudest_rms(&x) - 0.5).abs() < 1e-12);
    }
}
