//! `OpOSBeep(frequency, duration)`, OpOS's own export: what kernel32's Beep
//! plays. kernel32 loads winmm for it on the first beep, so that programs
//! that never beep do not carry the audio client.
//!
//! The tone is a sine wave, faded in and out over a few milliseconds so
//! that it neither starts nor ends with a click.

use crate::wave::{Event, Playing};
use alloc::vec::Vec;
use core::f64::consts::TAU;
use opos_winabi::audio::{SAMPLE_I16, StreamFormat};

const RATE: u32 = 48_000;
/// The wave's height, a quarter of full scale.
const LEVEL: f64 = 8192.0;
/// Frames of the fade at each end (3 ms).
const FADE: u64 = 144;
/// Frames made at a time (a tone may last for days).
const PART: u64 = 4800;

/// Plays a tone of `frequency` hertz for `duration` milliseconds and waits
/// for its end; 0 if it cannot be played.
#[unsafe(no_mangle)]
pub extern "system" fn OpOSBeep(frequency: u32, duration: u32) -> i32 {
    let format = StreamFormat { rate: RATE, channels: 1, mask: 0, sample: SAMPLE_I16, ring: 0, flags: 0, session: [0; 16] };
    // Nobody stops a beep: the event is never set.
    let (Some(never), Some(mut playing)) = (Event::new(true), Playing::open(&format)) else { return 0 };
    let frames = u64::from(duration) * u64::from(RATE) / 1000;
    let mut samples = Vec::new();
    for start in (0..frames).step_by(PART as usize) {
        samples.clear();
        samples.extend((start..frames.min(start + PART)).flat_map(|frame| tone(frequency, frame, frames).to_le_bytes()));
        playing.play(&samples, never.handle());
    }
    i32::from(playing.finish(never.handle()))
}

/// Sample `frame` of a tone `frames` long.
fn tone(frequency: u32, frame: u64, frames: u64) -> i16 {
    // Pitches the rate cannot carry would come out as lower ones.
    if frequency >= RATE / 2 {
        return 0;
    }
    // The part of a turn is exact in integers, however long the tone is.
    let turn = (frame * u64::from(frequency) % u64::from(RATE)) as f64 / f64::from(RATE);
    let edge = (frame + 1).min(frames - frame).min(FADE) as f64 / FADE as f64;
    (opos_rtl::math::sin(TAU * turn).0 * edge * LEVEL) as i16
}
