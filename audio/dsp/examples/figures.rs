//! How many streams one processor mixes in a millisecond: each stream is
//! 10 ms of 16-bit sound, converted, resampled where the rates differ and
//! added to a 48 kHz stereo mix with a moving volume.
//!
//! `cargo run --release --package opos-audio --example figures`

use opos_audio::{Matrix, Ramp, Resampler, Sample, from_f32, to_f32};
use std::hint::black_box;
use std::time::{Duration, Instant};

const FRAMES: usize = 480;

/// The quickest of many rounds, in microseconds for one call: the PC may
/// be busy with other things.
fn time(mut f: impl FnMut()) -> f64 {
    let mut best = Duration::MAX;
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        let start = Instant::now();
        for _ in 0..64 {
            f();
        }
        best = best.min(start.elapsed());
    }
    best.as_secs_f64() * 1e6 / 64.0
}

fn stream(name: &str, channels: usize, rate: u32, ratio: Option<f64>) {
    let bytes: Vec<u8> = (0..4 * FRAMES * channels * 2).map(|i| ((i * 7919) >> 3) as u8).collect();
    let mut input = vec![0.0f32; 4 * FRAMES * channels];
    let mut even = vec![0.0f32; FRAMES * channels];
    let mut mix = vec![0.0f32; FRAMES * 2];
    let matrix = Matrix::standard(channels, 0, 2);
    let mut resampler = (rate != 48_000 || ratio.is_some()).then(|| Resampler::new(channels, rate, 48_000));
    if let (Some(r), Some(x)) = (&mut resampler, ratio) {
        r.set_ratio(x);
    }
    let taken = (FRAMES as f64 * ratio.unwrap_or(f64::from(rate) / 48_000.0)) as usize + 1;
    let us = time(|| {
        let gain = Ramp { from: 0.5, to: 0.6 };
        match &mut resampler {
            None => {
                to_f32(Sample::I16, &bytes[..FRAMES * channels * 2], &mut even);
                matrix.mix(gain, &even, &mut mix);
            }
            Some(r) => {
                to_f32(Sample::I16, &bytes[..taken * channels * 2], &mut input[..taken * channels]);
                r.run(&input[..taken * channels], &mut even);
                matrix.mix(gain, &even, &mut mix);
            }
        }
        black_box(&mut mix);
    });
    println!("{name:<34} {us:>7.2} us a period, {:>6.0} streams a millisecond", 1000.0 / us);
}

fn main() {
    stream("48 kHz stereo", 2, 48_000, None);
    stream("48 kHz mono", 1, 48_000, None);
    stream("48 kHz 5.1", 6, 48_000, None);
    stream("44.1 kHz stereo, resampled", 2, 44_100, None);
    stream("44.1 kHz mono, resampled", 1, 44_100, None);
    stream("96 kHz stereo, resampled", 2, 96_000, None);
    stream("44.1 kHz stereo, played slower", 2, 44_100, Some(0.8));
    stream("48 kHz stereo, played faster", 2, 48_000, Some(1.3));
    let mix = vec![0.3f32; FRAMES * 2];
    let mut out = vec![0u8; FRAMES * 2 * 4];
    for (name, kind) in [("mix to 16 bits", Sample::I16), ("mix to 24 bits", Sample::I24), ("mix to 32 bits", Sample::I32)] {
        let us = time(|| from_f32(kind, black_box(&mix), black_box(&mut out)));
        println!("{name:<34} {us:>7.2} us a period");
    }
    let us = time(|| drop(black_box(Resampler::new(2, 44_100, 48_000))));
    println!("{:<34} {us:>7.2} us", "a resampler made");
}
