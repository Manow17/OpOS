//! What reaches the device is exactly what the mathematics says.

use super::rig::*;
use crate::{Engine, List};
use alloc::vec::Vec;
use alloc::{format as text, vec};
use opos_audio::{Matrix, Ramp, Resampler, Sample, from_f32, to_f32};
use opos_winabi::audio::*;

fn sample(kind: u32) -> Sample {
    match kind {
        SAMPLE_U8 => Sample::U8,
        SAMPLE_I16 => Sample::I16,
        SAMPLE_I24 => Sample::I24,
        SAMPLE_I32 => Sample::I32,
        _ => Sample::F32,
    }
}

/// The reference: each stream worked out whole, one after the other,
/// without rings or periods. Stereo at 48 kHz.
fn reference(p: &Program, frames: usize) -> Vec<f32> {
    let channels = p.format.channels as usize;
    let mut samples = vec![0.0; p.data.len() / bytes_of(p.format.sample)];
    to_f32(sample(p.format.sample), &p.data, &mut samples);
    let mut matrix = Matrix::standard(channels, p.format.mask, 2);
    for row in &mut matrix.gains {
        for (g, v) in row.iter_mut().zip(p.volume) {
            *g *= v * p.session.volume;
        }
    }
    let mut stereo = vec![0.0; samples.len() / channels * 2];
    matrix.mix(Ramp { from: 1.0, to: 1.0 }, &samples, &mut stereo);
    let mut out = vec![0.0; frames * 2];
    if p.format.rate == RATE {
        let n = stereo.len().min(out.len());
        out[..n].copy_from_slice(&stereo[..n]);
    } else {
        // Silence after the end, as the mixer gives.
        stereo.resize(stereo.len() + 4096 * 2 + out.len() * 5, 0.0);
        Resampler::new(2, p.format.rate, RATE).run(&stereo, &mut out);
    }
    out
}

/// Plays `programs` for `periods` periods, each written in pieces of a
/// random size, and compares every sample.
fn compare(mut programs: Vec<Program>, master: f32, bits: u32, periods: u64, seed: u64) {
    let mut random = Random(seed);
    let mut card = Card::new(bits);
    let mut engine = Engine::new();
    for p in &mut programs {
        p.write(u64::MAX);
    }
    let l = list(&programs, Level { volume: master, muted: 0 });
    card.start(&mut engine, &l);
    for _ in 0..periods {
        // Up to half a period late: never enough to be heard.
        let late = random.below(240);
        card.play(late);
        for p in &mut programs {
            p.write(480 * 5 + random.below(777));
        }
        let r = card.pass(&mut engine, &l);
        assert_eq!((r.mixed.late_host, r.mixed.late_own), (0, 0));
        card.play(480 - late);
    }
    let frames = periods as usize * 480;
    let mut sum = vec![0.0f32; frames * 2];
    for p in &programs {
        for (s, x) in sum.iter_mut().zip(reference(p, frames)) {
            *s += x;
        }
    }
    sum.iter_mut().for_each(|s| *s *= master);
    let mut want = vec![0u8; frames * card.frame()];
    if bits == BITS_24 {
        let mut packed = vec![0u8; frames * 6];
        from_f32(Sample::I24, &sum, &mut packed);
        want.chunks_exact_mut(4).zip(packed.chunks_exact(3)).for_each(|(w, p)| w[1..].copy_from_slice(p));
    } else {
        from_f32(if bits == BITS_16 { Sample::I16 } else { Sample::I32 }, &sum, &mut want);
    }
    let first = card.heard.iter().zip(&want).position(|(a, b)| a != b);
    assert_eq!(first.map(|b| b / card.frame()), None, "first wrong frame, seed {seed:#x}");
    assert_eq!(card.heard.len(), want.len());
}

#[test]
fn one_16_bit_stream_passes_unchanged() {
    let data = Random(1).bytes(48_000 * 4);
    let p = Program::new(1, format(RATE, 2, SAMPLE_I16, 4800), data.clone());
    compare(vec![p], 1.0, BITS_16, 110, 2);
    // And against the bytes themselves, with nothing of ours between.
    let mut p = Program::new(1, format(RATE, 2, SAMPLE_I16, 1056), data.clone());
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    p.write(480 * 2);
    let l = list(core::slice::from_ref(&p), FULL);
    card.start(&mut engine, &l);
    for _ in 0..99 {
        card.play(480);
        p.write(480);
        card.pass(&mut engine, &l);
    }
    card.play(480);
    assert!(card.heard == data);
}

#[test]
fn many_streams_give_the_reference_mix() {
    let kinds = [SAMPLE_U8, SAMPLE_I16, SAMPLE_I24, SAMPLE_I32, SAMPLE_F32];
    for seed in 1..=12u64 {
        let mut random = Random(seed * 0x9E37_79B9);
        let programs = (0..1 + random.below(40) as u32)
            .map(|id| {
                let f = format(RATE, 1 + random.below(2) as u32, kinds[random.below(5) as usize], 2400 + random.below(5000) as u32);
                let frames = random.below(48_000) as usize;
                let mut p = Program::new(id, f, random.samples(f.sample, frames * f.channels as usize));
                p.volume = core::array::from_fn(|_| random.below(65) as f32 / 64.0);
                p.session.volume = random.below(65) as f32 / 64.0;
                p
            })
            .collect();
        compare(programs, random.below(65) as f32 / 64.0, [BITS_16, BITS_24, BITS_32][seed as usize % 3], 70, seed);
    }
}

#[test]
fn resampled_streams_give_the_reference() {
    for (seed, rate) in [44_100, 8_000, 11_025, 22_050, 96_000, 192_000, 1_000, 200_000, 47_999].into_iter().enumerate() {
        let mut random = Random(seed as u64 + 77);
        let programs = (0..3)
            .map(|id| {
                let f = format(rate, 1 + id % 2, SAMPLE_I16, rate / 5 + 100);
                let frames = random.below(u64::from(rate) / 2) as usize;
                Program::new(id, f, random.samples(SAMPLE_I16, frames * f.channels as usize))
            })
            .collect();
        compare(programs, 0.5, BITS_32, 70, seed as u64 + 1);
    }
}

/// One channel is filtered once for both sides. A stereo stream with the
/// same sound twice is filtered twice, and nobody can tell the two apart:
/// not while the volumes move, not when the ring runs dry and fills again.
#[test]
fn one_channel_is_two_equal_ones_resampled() {
    for (seed, rate) in [44_100, 8_000, 96_000, 47_999, 200_000].into_iter().enumerate() {
        let mut random = Random(seed as u64 + 300);
        let one = random.samples(SAMPLE_I16, rate as usize / 2);
        let two: Vec<u8> = one.chunks(2).flat_map(|x| [x, x].concat()).collect();
        let mut plays = [(1, one), (2, two)].map(|(channels, data)| {
            (vec![Program::new(1, format(rate, channels, SAMPLE_I16, rate / 5), data)], Card::new(BITS_32), Engine::new())
        });
        for i in 0..60 {
            // Less than is played, on the whole.
            let frames = random.below(u64::from(rate) / 60);
            let (volume, session) = (random.below(100) as f32 / 99.0, random.below(100) as f32 / 99.0);
            let told = plays.each_mut().map(|(programs, card, engine)| {
                programs[0].write(frames);
                if i % 3 == 0 {
                    programs[0].volume = [volume; MAX_CHANNELS];
                }
                if i % 5 == 0 {
                    programs[0].session.volume = session;
                }
                let l = list(programs, FULL);
                if i == 0 {
                    card.start(engine, &l);
                }
                card.play(480);
                let d = card.pass(engine, &l).dones[0];
                (d.played, d.starved, d.peak.map(f32::to_bits))
            });
            assert_eq!(told[0], told[1], "rate {rate}, period {i}");
        }
        assert!(plays[0].1.heard == plays[1].1.heard, "rate {rate}");
        assert!(plays[0].1.heard.iter().any(|x| *x != 0));
    }
}

#[test]
fn volumes_move_in_a_straight_line() {
    // A constant level, whose volume changes each period.
    let one = 0.5f32.to_le_bytes();
    let data: Vec<u8> = one.iter().copied().cycle().take(48_000 * 8).collect();
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_F32, 4800), data)];
    let (mut card, mut engine) = (Card::new(BITS_32), Engine::new());
    programs[0].write(4800);
    let mut l = list(&programs, FULL);
    card.start(&mut engine, &l);
    let mut random = Random(5);
    for i in 0..60 {
        card.play(480);
        programs[0].write(480);
        match i % 3 {
            0 => programs[0].volume = [random.below(100) as f32 / 99.0; 8],
            1 => programs[0].session = Level { volume: random.below(100) as f32 / 99.0, muted: (i / 3 % 4 == 0).into() },
            _ => {}
        }
        l = list(&programs, Level { volume: 1.0, muted: (i == 40).into() });
        card.pass(&mut engine, &l);
    }
    let heard: Vec<f64> = card.heard.chunks_exact(8).map(|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / 2147483648.0).collect();
    let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    assert!(step <= 0.5 / 480.0 * 1.01, "a step of {step}");
    assert!(heard.iter().any(|x| *x == 0.0) && heard[0] == 0.5);
}

#[test]
fn loopback_hears_the_mix_before_the_master_volume() {
    let mut random = Random(9);
    let data = random.samples(SAMPLE_F32, 48_000);
    let mut f = format(RATE, 2, SAMPLE_F32, 960);
    let player = Program::new(1, f, data.clone());
    f.flags = LOOPBACK;
    f.ring = 1000;
    let recorder = Program::new(2, f, vec![]);
    let mut programs = vec![player, recorder];
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    programs[0].write(960);
    let l = list(&programs, Level { volume: 0.25, muted: 0 });
    card.start(&mut engine, &l);
    let mut got = Vec::new();
    let mut read = 0;
    let mut drain = |p: &Program| {
        let c = p.ring();
        for n in read..c.written.load(core::sync::atomic::Ordering::Acquire) {
            // SAFETY: inside the ring.
            got.extend_from_slice(unsafe { core::slice::from_raw_parts(p.samples().add((n % 1000) as usize * 8), 8) });
            read = n + 1;
        }
        c.read.store(read, core::sync::atomic::Ordering::Release);
        got.len()
    };
    for _ in 0..40 {
        drain(&programs[1]);
        card.play(480);
        programs[0].write(480);
        card.pass(&mut engine, &l);
    }
    drain(&programs[1]);
    assert!(got[..] == data[..got.len()] && got.len() == 42 * 480 * 8, "{} bytes", got.len());
    // Nobody reads: the ring stays as it is, and what is lost counts as
    // played too.
    for (period, lost) in [(43, 0), (44, 0), (45, 440), (46, 920)] {
        card.play(480);
        let d = card.pass(&mut engine, &l).dones[1];
        assert_eq!((d.played, d.starved), (period * 480, lost));
    }
}

#[test]
fn peaks_and_the_serial_are_reported() {
    let mut data = vec![0u8; 960 * 4];
    data[100 * 4..][..2].copy_from_slice(&(-16384i16).to_le_bytes());
    data[701 * 4 + 2..][..2].copy_from_slice(&8192i16.to_le_bytes());
    let mut p = Program::new(3, format(RATE, 2, SAMPLE_I16, 960), data);
    p.write(960);
    p.session.volume = 0.5;
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l: alloc::boxed::Box<List> = list(&[p], Level { volume: 0.5, muted: 0 });
    engine.open(card.device());
    let r = card.pass(&mut engine, &l);
    assert_eq!((r.mixed.peak, r.dones[0].peak, r.mixed.serial, r.busy), ([0.125, 0.0625], [0.25, 0.125], 7, true));
    assert_eq!((r.dones[0].id, r.dones[0].epoch, r.mixed.count), (3, 1, 1), "{}", text!("ids"));
}
