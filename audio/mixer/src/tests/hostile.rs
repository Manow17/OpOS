//! Programs that write nonsense, everywhere they can.

use super::rig::*;
use crate::{Engine, Voice};
use alloc::vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use opos_winabi::audio::*;

/// A ring that another thread fills with nonsense while it is read, its
/// counters too: the other program's sound is untouched.
#[test]
fn nonsense_harms_no_other_stream() {
    for kind in [SAMPLE_F32, SAMPLE_I24] {
        let data = Random(4).bytes(48_000 * 4);
        let mut good = Program::new(1, format(RATE, 2, SAMPLE_I16, 4800), data.clone());
        good.write(4800);
        let mut programs = vec![good];
        for (id, rate) in [(2, RATE), (3, 44_100), (4, 200_000)] {
            let mut p = Program::new(id, format(rate, 8, kind, 700), vec![]);
            // Heard by nobody, but read, converted and mixed.
            p.session.volume = 0.0;
            programs.push(p);
        }
        let stop = AtomicBool::new(false);
        let bad: vec::Vec<(usize, usize)> = programs[1..].iter().map(|p| (core::ptr::from_ref(p.ring()) as usize, 4096 + 700 * p.frame())).collect();
        std::thread::scope(|s| {
            s.spawn(|| {
                let mut random = Random(11);
                while !stop.load(Relaxed) {
                    for (base, len) in &bad {
                        let at = match random.below(4) {
                            0 => [0, 64][random.below(2) as usize],
                            _ => 4096 + random.below((*len as u64 - 4096) / 8) as usize * 8,
                        };
                        let v = match random.below(4) {
                            0 => 0x7F80_0000_FF80_0000, // both infinities
                            1 => 0x7FC0_0001_FFC0_0001, // not numbers
                            2 => random.below(2000),
                            _ => random.next(),
                        };
                        // SAFETY: inside the ring, which outlives the scope;
                        // the mixer reads it with atomics as well.
                        unsafe { &*((base + at) as *const AtomicU64) }.store(v, Relaxed);
                    }
                }
            });
            let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
            let l = list(&programs, FULL);
            card.start(&mut engine, &l);
            for _ in 0..98 {
                card.play(480);
                programs[0].write(480);
                card.pass(&mut engine, &l);
            }
            stop.store(true, Relaxed);
            assert!(card.heard == data[..card.heard.len()]);
        });
    }
}

/// Infinities in both directions at full volume: loud, but the mix is
/// itself again once they are over.
#[test]
fn infinities_do_not_stay() {
    for rate in [RATE, 44_100] {
        let mut data = vec![];
        for i in 0..4800 {
            data.extend_from_slice(&[f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 1e38][i % 4].to_le_bytes());
        }
        let mut programs = vec![Program::new(1, format(rate, 2, SAMPLE_F32, 2400), data.clone()), Program::new(2, format(rate, 2, SAMPLE_F32, 2400), data)];
        programs.iter_mut().for_each(|p| p.write(2400));
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        let l = list(&programs, FULL);
        card.start(&mut engine, &l);
        for _ in 0..30 {
            card.play(480);
            let r = card.pass(&mut engine, &l);
            assert!(r.mixed.peak.iter().all(|p| p.is_finite()));
        }
        assert!(card.heard[card.heard.len() - 480 * 4..].iter().all(|b| *b == 0));
    }
}

/// Counters that lie make the ring empty.
#[test]
fn lying_counters_give_silence() {
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 960), vec![0x55; 9600 * 4])];
    programs[0].write(960);
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&programs, FULL);
    card.start(&mut engine, &l);
    for written in [0, 959, 960 + 961, u64::MAX, 1 << 63] {
        programs[0].ring().written.store(written, Release);
        // The program's copy of `read` counts for nothing.
        programs[0].ring().read.store(written / 2, Release);
        card.play(480);
        let r = card.pass(&mut engine, &l);
        assert!(r.dones[0].played <= 960);
        assert_eq!(programs[0].ring().read.load(Acquire), 960);
    }
    assert!(card.heard[960 * 4..].iter().all(|b| *b == 0));
}

#[test]
fn volumes_that_are_no_volumes() {
    let mut p = Program::new(1, format(RATE, 2, SAMPLE_I16, 960), vec![0x11; 960 * 4]);
    p.write(960);
    p.volume = [f32::NAN, f32::INFINITY, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    p.session.volume = 5.0;
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&[p], Level { volume: f32::INFINITY, muted: 0 });
    card.start(&mut engine, &l);
    card.play(960);
    assert!(card.heard.chunks(4).all(|f| f == [0, 0, 0x11, 0x11]));
}

#[test]
fn formats_the_kernel_would_refuse() {
    let good = format(RATE, 2, SAMPLE_I16, 100);
    let shared = || {
        let p = Program::new(1, good, vec![]);
        // SAFETY: leaked, so it stays.
        unsafe { crate::Shared::new(core::ptr::from_ref(alloc::boxed::Box::leak(alloc::boxed::Box::new(p)).ring()).cast_mut().cast(), 400, alloc::boxed::Box::new(())) }
    };
    assert!(Voice::new(&good, shared(), 0, 0).is_some());
    for bad in [
        StreamFormat { rate: 999, ..good },
        StreamFormat { rate: 200_001, ..good },
        StreamFormat { channels: 0, ..good },
        StreamFormat { channels: 9, ..good },
        StreamFormat { sample: 6, ..good },
        StreamFormat { ring: 0, ..good },
        StreamFormat { flags: LOOPBACK, ..good },
        StreamFormat { ring: 101, ..good },
    ] {
        assert!(Voice::new(&bad, shared(), 0, 0).is_none());
    }
}
