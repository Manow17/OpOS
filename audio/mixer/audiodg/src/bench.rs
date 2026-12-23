//! `audiodg.exe bench`: what a pass costs, on made-up streams and a
//! made-up device, so that it runs without a sound card.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_audioclient::nt;
use opos_mixer::{Device, Engine, Entry, List, PERIOD_TIME, Shared, Voice};
use opos_winabi::audio::*;

const PASSES: u64 = 200;
const RING: u32 = 48_000;

pub fn run() {
    crate::sys::set_priority(crate::sys::MIXING);
    crate::sys::flush_denormals();
    for rate in [RATE, 44_100] {
        for streams in [1, 8, 32] {
            let (middle, worst) = measure(streams, rate);
            opos_dllrt::log(format_args!("OPOS-METRIC audio_mix streams={streams} rate={rate} us={middle} worst_us={worst} of {}", PERIOD_TIME / 10));
        }
    }
}

/// The median and the longest pass, in microseconds.
fn measure(streams: u32, rate: u32) -> (u64, u64) {
    let format = StreamFormat { rate, channels: 2, mask: 0, sample: SAMPLE_I16, ring: RING, flags: 0, session: [0; 16] };
    let mut rings: Vec<Vec<u64>> = (0..streams).map(|_| noise(RING_DATA + RING as usize * 4)).collect();
    let voices: Vec<Arc<Voice>> = rings
        .iter_mut()
        // SAFETY: the rings outlive the voices, both dropped in this
        // function, and are touched only through them.
        .filter_map(|r| Voice::new(&format, unsafe { Shared::new(r.as_mut_ptr().cast(), RING as usize * 4, Box::new(())) }, 0, 0).map(Arc::new))
        .collect();
    let level = Level { volume: 0.5, muted: 0 };
    let entries = voices.iter().zip(1..).map(|(v, id)| Entry { voice: v.clone(), id, epoch: 0, running: true, volume: [0.7; MAX_CHANNELS], session: level }).collect();
    let list = List::new(0, level, 0, entries);
    let mut buffer = vec![0u64; (PERIOD * PERIODS) as usize];
    let bytes = size_of_val(&buffer[..]);
    let mut engine = Engine::new();
    // SAFETY: the buffer outlives the engine's use of it.
    if let Some(d) = unsafe { Device::new(buffer.as_mut_ptr().cast(), bytes, BITS_16) } {
        engine.open(d);
    }
    let mut took = Vec::new();
    for n in 0..PASSES {
        // Every ring is always full.
        for v in &voices {
            let c = v.counters();
            c.written.store(c.read.load(Ordering::Relaxed) + u64::from(RING), Ordering::Release);
        }
        let start = nt::now();
        let now = OutputNow { periods: n, period_time: start, position: n * u64::from(PERIOD), time: start, serial: 0, late: 0 };
        engine.pass(&list, &now, || start);
        // The first fills two periods.
        if n > 0 {
            took.push((nt::now() - start) / 10);
        }
    }
    took.sort_unstable();
    (took[took.len() / 2], took[took.len() - 1])
}

/// Quiet noise, after an empty page of counters.
fn noise(bytes: usize) -> Vec<u64> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut v = vec![0u64; bytes / 8];
    for w in &mut v[RING_DATA / 8..] {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *w = x & 0x0FFF_0FFF_0FFF_0FFF;
    }
    v
}
