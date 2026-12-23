//! What a pass costs on this machine; run by hand:
//! `cargo test --release -p opos-mixer cost -- --ignored --nocapture`.

use super::rig::*;
use crate::Engine;
use alloc::vec::Vec;
use opos_winabi::audio::*;
use std::time::Instant;

#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_a_pass() {
    for (rate, channels) in [(RATE, 2), (44_100, 2), (44_100, 1)] {
        for streams in [1, 8, 32] {
            let mut programs: Vec<Program> = (1..=streams)
                .map(|id| {
                    let mut p = Program::new(id, format(rate, channels, SAMPLE_I16, rate), Random(id.into()).bytes((rate * channels) as usize * 2 * 6));
                    p.volume = [0.7; MAX_CHANNELS];
                    p
                })
                .collect();
            let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
            programs.iter_mut().for_each(|p| p.write(u64::MAX));
            let l = list(&programs, Level { volume: 0.5, muted: 0 });
            card.start(&mut engine, &l);
            let mut took: Vec<u128> = (0..500)
                .map(|_| {
                    programs.iter_mut().for_each(|p| p.write(u64::MAX));
                    card.play(480);
                    let start = Instant::now();
                    card.pass(&mut engine, &l);
                    start.elapsed().as_nanos()
                })
                .collect();
            took.sort_unstable();
            std::println!("audio_mix on the host: streams={streams} rate={rate} channels={channels} us={:.1} worst_us={:.1}", took[250] as f64 / 1e3, took[499] as f64 / 1e3);
        }
    }
}
