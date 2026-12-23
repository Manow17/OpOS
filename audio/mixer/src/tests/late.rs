//! Late wakings: silence instead of old samples, counted and blamed.

use super::rig::*;
use crate::{By, Engine, Fault, PERIOD_TIME};
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::audio::*;

/// A mixer that wakes late at random. What is heard is the stream with
/// exactly the counted periods of silence in it.
#[test]
fn a_late_mixer_is_heard_as_silence() {
    for seed in 1..=20u64 {
        let mut random = Random(seed);
        // No zero frames, so silence stands out.
        let data: Vec<u8> = (0..48_000u32 * 2).flat_map(|i| (1 + (i % 32_000) as i16).to_le_bytes()).collect();
        let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 4800), data.clone())];
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        programs[0].write(4800);
        let l = list(&programs, FULL);
        card.start(&mut engine, &l);
        let mut missed = 0;
        while card.position < 40_000 {
            // At most three periods: past that the buffer itself repeats.
            card.play(480 + if random.below(4) == 0 { random.below(960) } else { random.below(200) });
            programs[0].write(u64::MAX);
            let r = card.pass(&mut engine, &l);
            missed += r.mixed.late_own + r.mixed.late_host;
        }
        let silent = |p: &&[u8]| p.iter().all(|b| *b == 0);
        let whole = card.heard.len() / 1920 * 1920;
        let gaps = card.heard[..whole].chunks(1920).filter(silent).count();
        let sound: Vec<u8> = card.heard[..whole].chunks(1920).filter(|p| !silent(p)).flatten().copied().collect();
        assert!(sound == data[..sound.len()], "seed {seed}: samples lost or repeated");
        assert!(missed > 0 && (missed as usize).abs_diff(gaps) <= 1, "seed {seed}: {missed} counted, {gaps} heard");
        // Each silent period was noted as that one.
        let (faults, more) = engine.faults().all();
        assert_eq!((faults.iter().map(|f| f.count).sum::<u64>(), more), (missed.into(), 0));
        for (n, _) in card.heard[..whole].chunks(1920).enumerate().filter(|(_, p)| silent(p)) {
            assert!(faults.iter().any(|f| f.by == By::Own && (f.first..=f.last).contains(&(n as u64))), "seed {seed}: the silence in period {n} was not noted");
        }
    }
}

/// A program that writes nothing for a while: its stream's silence is noted
/// with the periods it is in, the other stream has none.
#[test]
fn a_starved_stream_is_noted() {
    let data = Random(5).bytes(48_000 * 4);
    let mut programs: Vec<Program> = (1..=2).map(|id| Program::new(id, format(RATE, 2, SAMPLE_I16, 4800), data.clone())).collect();
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    programs.iter_mut().for_each(|p| p.write(960 + 100 * u64::from(p.id - 1)));
    let l = list(&programs, FULL);
    card.start(&mut engine, &l);
    programs[0].write(u64::MAX);
    // Stream 2 has 1,060 frames: periods 0 and 1, and 100 frames of 2.
    for turn in 0..20 {
        if turn >= 5 {
            programs[1].write(u64::MAX);
        }
        programs[0].write(u64::MAX);
        card.play(480);
        card.pass(&mut engine, &l);
    }
    let (faults, _) = engine.faults().all();
    assert_eq!(faults, [Fault { by: By::Stream(2), first: 2, last: 6, count: 5 * 480 - 100 }]);
}

/// More faults than there is room for are counted; opening a device
/// forgets them.
#[test]
fn faults_have_an_end() {
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&[], FULL);
    card.start(&mut engine, &l);
    for _ in 0..300 {
        card.play(480 * 2);
        card.pass(&mut engine, &l);
        card.play(480);
        card.pass(&mut engine, &l);
    }
    let (kept, more) = engine.faults().all();
    assert_eq!((kept.len(), more), (256, 44));
    engine.open(card.device());
    assert_eq!(engine.faults().all(), (&[][..], 0));
}

/// One pass `frames` after the last, of whose interrupts `late` came late;
/// mixing it takes `slow`.
fn blame(frames: u64, late: u32, slow: u64) -> (u32, u32) {
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&[], FULL);
    card.start(&mut engine, &l);
    for _ in 0..5 {
        card.play(480);
        card.pass(&mut engine, &l);
    }
    card.play(frames);
    card.late += late;
    let now = card.now();
    let r = engine.pass(&l, &now, || now.time + slow);
    let first = (r.mixed.late_host, r.mixed.late_own);
    // The pass after it is in time again.
    card.play(480 - card.position % 480);
    let r = card.pass(&mut engine, &l);
    assert_eq!((r.mixed.late_host, r.mixed.late_own), (0, 0));
    first
}

#[test]
fn a_missed_period_has_its_cause() {
    assert_eq!(blame(480, 0, 0), (0, 0));
    assert_eq!(blame(480 + 479, 0, 0), (0, 0), "a period of room");
    assert_eq!(blame(480 * 2, 0, 0), (0, 1), "the interrupts came in time");
    assert_eq!(blame(480 * 3 + 5, 0, 0), (0, 2));
    assert_eq!(blame(480 * 2 + 400, 1, 0), (1, 0), "the interrupt came late");
    assert_eq!(blame(480 * 3, 1, 0), (1, 1), "and the mixer after it");
    assert_eq!(blame(480, 1, 0), (1, 0), "late, though nothing was missed");
    assert_eq!(blame(480, 0, PERIOD_TIME - 1), (0, 0), "slow, but done before its period began");
    assert_eq!(blame(480, 0, PERIOD_TIME + 1), (0, 1), "mixing took too long");
}

/// One pass at an interrupt that comes `behind` frames after it was due and
/// is counted as late from half a period on; the mixer is done `took` later.
fn blame_at_once(behind: u64, took: u64) -> (u32, u32) {
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&[], FULL);
    card.start(&mut engine, &l);
    card.play(480 + behind);
    card.late += u32::from(behind > 240);
    let now = OutputNow { period_time: card.time, ..card.now() };
    let r = engine.pass(&l, &now, || now.time + took);
    (r.mixed.late_host, r.mixed.late_own)
}

/// QEMU's screenshots hold its sound card's interrupt up for most of a
/// period: what is mixed at once after it still comes too late.
#[test]
fn a_late_interrupt_is_not_blamed_twice() {
    assert_eq!(blame_at_once(470, 6_000), (1, 0), "OpOS was quick");
    assert_eq!(blame_at_once(470, PERIOD_TIME - 1), (1, 0), "quick enough for an interrupt in time");
    assert_eq!(blame_at_once(470, PERIOD_TIME), (1, 1), "too slow for any interrupt");
    assert_eq!(blame_at_once(230, 6 * PERIOD_TIME / 10), (0, 1), "the interrupt does not count as late");
}

#[test]
fn an_interrupt_still_to_come_is_the_hosts() {
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&[], FULL);
    card.start(&mut engine, &l);
    card.play(480 * 2 + 10);
    card.missing = 2;
    let r = card.pass(&mut engine, &l);
    assert_eq!((r.mixed.late_host, r.mixed.late_own), (0, 0), "counted when it comes");
    card.missing = 0;
    card.late = 1;
    card.play(480);
    let r = card.pass(&mut engine, &l);
    assert_eq!((r.mixed.late_host, r.mixed.late_own), (1, 0));
}

/// The buffer is silent once the streams are gone, whatever was in it.
#[test]
fn the_device_repeats_nothing() {
    let mut random = Random(3);
    let data = random.bytes(480 * 4 * 3);
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 4800), data.clone())];
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    programs[0].write(4800);
    let l = list(&programs, FULL);
    card.start(&mut engine, &l);
    for _ in 0..20 {
        card.play(480);
        card.pass(&mut engine, &l);
    }
    assert!(card.heard[..data.len()] == data && card.heard[data.len()..].iter().all(|b| *b == 0));
}
