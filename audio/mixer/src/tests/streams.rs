//! Streams that come, go, stop and start again; the hand-over of lists;
//! what is heard and when.

use super::rig::*;
use crate::{Engine, List, Mailbox, PERIOD_TIME};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use opos_winabi::audio::*;

/// Streams come and go in every pass, 256 at the most; every view is
/// released once, and never by the mixing thread.
#[test]
fn streams_come_and_go_in_every_pass() {
    let mut random = Random(21);
    let gone = Arc::new(AtomicUsize::new(0));
    let mailbox = Mailbox::new();
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let mut current = List::new(0, FULL, 0, vec![]);
    card.start(&mut engine, &current);
    let mut programs: Vec<Program> = Vec::new();
    let mut made = 0u32;
    for turn in 0..300 {
        programs.retain(|_| random.below(5) != 0);
        while programs.len() < MAX_STREAMS && random.below(if turn % 50 == 9 { 1000 } else { 4 }) != 0 {
            let rate = [RATE, 44_100, 8_000][random.below(3) as usize];
            made += 1;
            let data = random.bytes(2000 * 4);
            programs.push(Program::counted(made, format(rate, 2, SAMPLE_I16, 1500), data, &gone));
        }
        programs.iter_mut().for_each(|p| p.write(random.below(900)));
        mailbox.publish(list(&programs, FULL));
        let before = (heap_uses(), gone.load(SeqCst));
        assert!(mailbox.take(&mut current) && !mailbox.take(&mut current));
        card.position += 480;
        card.time += PERIOD_TIME;
        let r = card.pass(&mut engine, &current);
        assert_eq!(r.dones.len(), programs.len());
        assert_eq!((heap_uses(), gone.load(SeqCst)), before, "the mixing thread used the heap");
        assert!(mailbox.collect());
    }
    assert!(made > 1000);
    mailbox.publish(List::new(0, FULL, 0, vec![]));
    programs.clear();
    assert!(!mailbox.collect(), "one list waits and one is in use");
    assert!(mailbox.take(&mut current) && mailbox.collect());
    assert_eq!(gone.load(SeqCst), made as usize);
}

/// Every kind of stream, the volumes changing: no pass touches the heap.
#[test]
fn a_pass_allocates_nothing() {
    let mut programs = Vec::new();
    for (i, rate) in [RATE, 44_100, 192_000, 8_000, 1_000].into_iter().enumerate() {
        for kind in SAMPLE_U8..=SAMPLE_F32 {
            for channels in [1, 2, 8] {
                let data = Random(i as u64 + 1).samples(kind, 9600 * channels as usize);
                programs.push(Program::new(1, format(rate, channels, kind, 4000), data));
            }
        }
    }
    let mut f = format(RATE, 2, SAMPLE_F32, 1000);
    f.flags = LOOPBACK;
    programs.push(Program::new(9, f, vec![]));
    let (mut card, mut engine) = (Card::new(BITS_24), Engine::new());
    card.heard.reserve(1 << 20);
    let quiet = list(&programs, Level { volume: 0.5, muted: 1 });
    let mut l = list(&programs, FULL);
    card.start(&mut engine, &l);
    l.entries.iter_mut().for_each(|e| e.volume = [0.3; 8]);
    let before = heap_uses();
    for i in 0..30 {
        programs.iter_mut().for_each(|p| p.write(1000));
        card.play(480 + 100 * (i % 7));
        card.pass(&mut engine, if i % 4 == 0 { &quiet } else { &l });
    }
    assert_eq!(heap_uses(), before);
}

/// Lists handed over between two real threads.
#[test]
fn the_mailbox_between_threads() {
    let gone = Arc::new(AtomicUsize::new(0));
    let mailbox = Mailbox::new();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut current = List::new(0, FULL, 0, vec![]);
            let mut serial = 0;
            while !stop.load(Acquire) {
                let before = heap_uses();
                mailbox.take(&mut current);
                assert_eq!(heap_uses(), before);
                assert!(current.serial >= serial, "an older list came after a newer");
                serial = current.serial;
                // Its voices are alive.
                assert!(current.entries.iter().all(|e| e.voice.loopback() == (e.id % 2 == 0)));
            }
            mailbox.take(&mut current);
            assert_eq!(current.serial, 3000);
        });
        for serial in 1..=3000 {
            let mut f = format(RATE, 2, SAMPLE_F32, 16);
            f.flags = if serial % 2 == 0 { LOOPBACK } else { 0 };
            let p = Program::counted(serial, f, vec![], &gone);
            mailbox.publish(List::new(serial, FULL, 0, vec![p.entry()]));
            mailbox.collect();
        }
        stop.store(true, Release);
    });
    drop(mailbox);
    assert_eq!(gone.load(SeqCst), 3000);
}

/// A new epoch starts both counters again, and nothing of before is heard.
#[test]
fn reset_starts_the_counters_again() {
    for rate in [RATE, 24_000] {
        let mut programs = vec![Program::new(1, format(rate, 2, SAMPLE_I16, 4800), vec![0x22; 4800 * 4])];
        programs[0].write(4800);
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        card.start(&mut engine, &list(&programs, FULL));
        card.play(480);
        programs[0].running = false;
        let r = card.pass(&mut engine, &list(&programs, FULL)).dones[0];
        assert!(r.played > 0 && r.epoch == 1);
        programs[0].epoch = 2;
        programs[0].ring().read.store(0, Release);
        programs[0].ring().written.store(0, Release);
        programs[0].written = 0;
        programs[0].data = vec![0x33; 480 * 4];
        card.play(480);
        let r = card.pass(&mut engine, &list(&programs, FULL)).dones[0];
        assert_eq!((r.played, r.starved, r.epoch), (0, 0, 2));
        assert_eq!(programs[0].ring().read.load(Acquire), 0, "a stopped stream's ring was touched");
        programs[0].running = true;
        programs[0].write(480);
        for _ in 0..8 {
            card.play(480);
            card.pass(&mut engine, &list(&programs, FULL));
        }
        assert_eq!(card.pass(&mut engine, &list(&programs, FULL)).dones[0].played, 480);
        let after = &card.heard[960 * 4..];
        assert!(!after.windows(4).any(|f| f == [0x22; 4]) && after.windows(4).any(|f| f == [0x33; 4]));
    }
}

/// A stopped stream is not read, and goes on where it stopped.
#[test]
fn stopping_loses_nothing() {
    let data = Random(8).bytes(480 * 20 * 4);
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 9600), data.clone())];
    programs[0].write(9600);
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    card.start(&mut engine, &list(&programs, FULL));
    for i in 0..54 {
        programs[0].running = i % 3 == 0;
        card.play(480);
        let l = list(&programs, FULL);
        let r = card.pass(&mut engine, &l);
        assert_eq!(r.busy, i % 3 == 0);
    }
    let sound: Vec<u8> = card.heard.chunks(1920).filter(|p| p.iter().any(|b| *b != 0)).flatten().copied().collect();
    assert!(sound == data);
}

/// `played` and `time`: the last frame that was mixed, and when the device
/// has played it.
#[test]
fn positions_say_what_will_be_heard() {
    let data: Vec<u8> = (1..=9_600i16).flat_map(|i| [i.to_le_bytes(), i.to_le_bytes()]).flatten().collect();
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 12_000), data)];
    let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
    let l = list(&programs, FULL);
    card.start(&mut engine, &l);
    let origin = card.time;
    let mut random = Random(2);
    let mut told = vec![];
    for i in 0..60 {
        if i == 3 {
            programs[0].write(9_600);
        }
        card.play(480 - card.position % 480 + random.below(300));
        let r = card.pass(&mut engine, &l);
        let (played, time) = (r.dones[0].played, r.mixed.time);
        assert!(time > card.time && time <= card.time + 2 * PERIOD_TIME);
        assert!(r.busy);
        // Only while it grows does `time` say when.
        if played > told.last().map_or(0, |t: &(u64, u64)| t.0) {
            told.push((played, time));
        }
    }
    assert_eq!(told.last().unwrap().0, 9_600);
    for (played, time) in told {
        let frame = ((time - origin) * 480 + PERIOD_TIME / 2) / PERIOD_TIME;
        let at = (frame as usize - 1) * 4;
        assert_eq!(i64::from(i16::from_le_bytes([card.heard[at], card.heard[at + 1]])), played as i64);
    }
    programs[0].running = false;
    assert!(!card.pass(&mut engine, &list(&programs, FULL)).busy, "nothing plays: the device may stop");
}

/// Whoever waits for the end of a sound sees it come: at every rate what was
/// written is played within three periods, however short, and only the
/// silence after it is counted as such. (Far below any rate a program uses
/// the filter alone looks 40 ms ahead.)
#[test]
fn a_short_ring_is_drained() {
    for rate in [1_000, 8_000, 11_025, 22_050, 44_100, 47_999, 48_000, 96_000, 192_000, 200_000] {
        let mut programs = vec![Program::new(1, format(rate, 2, SAMPLE_I16, rate), vec![0x20; rate as usize * 4])];
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        let l = list(&programs, FULL);
        card.start(&mut engine, &l);
        let limit = if rate < 4_000 { 6 } else { 3 };
        let mut random = Random(u64::from(rate));
        let (mut last, mut starved) = (0, 0);
        for _ in 0..60 {
            // From one frame to a period of them.
            programs[0].write(1 + random.below(u64::from(rate) / 100));
            let written = programs[0].written;
            for period in 1..=limit + random.below(30) {
                card.play(480);
                let d = card.pass(&mut engine, &l).dones[0];
                assert!(d.played >= last && d.starved >= starved, "a count went back");
                assert!(d.played == written || d.played < written && period < limit, "rate {rate}: {} of {written} after {period} periods", d.played);
                (last, starved) = (d.played, d.starved);
            }
        }
        let sound = (last * 48_000).div_ceil(u64::from(rate));
        assert_eq!(starved + sound, card.position + 960, "rate {rate}: every frame is one or the other");
    }
}

/// A stream that is always fed counts no silence, resampled or not.
#[test]
fn a_fed_stream_never_starves() {
    for rate in [1_000, 11_025, 44_100, 47_999, 48_000, 96_000, 200_000] {
        let mut programs = vec![Program::new(1, format(rate, 2, SAMPLE_I16, rate), vec![0x20; rate as usize * 4])];
        programs[0].write(u64::MAX);
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        let l = list(&programs, FULL);
        card.start(&mut engine, &l);
        for _ in 0..90 {
            card.play(480);
            let d = card.pass(&mut engine, &l).dones[0];
            assert_eq!(d.starved, 0, "rate {rate}");
            let due = (card.position + 960) * u64::from(rate) / 48_000;
            // Less by no more than the filter's delay.
            assert!(d.played <= due + 1 && due <= d.played + 45 + u64::from(rate) / 1000, "rate {rate}: {} played, {due} due", d.played);
        }
    }
}

/// A resampled stream's last samples come out and are counted.
#[test]
fn a_resampled_stream_ends_whole() {
    for rate in [8_000, 44_100, 96_000] {
        let mut programs = vec![Program::new(1, format(rate, 2, SAMPLE_I16, 5000), vec![0x20; 4321 * 4])];
        programs[0].write(5000);
        let (mut card, mut engine) = (Card::new(BITS_16), Engine::new());
        let l = list(&programs, FULL);
        card.start(&mut engine, &l);
        let mut starved = 0;
        for _ in 0..100 {
            card.play(480);
            let d = card.pass(&mut engine, &l).dones[0];
            starved = d.starved;
            if card.position >= 480 * 90 {
                assert_eq!(d.played, 4321);
            }
        }
        let frames = 4321 * 48_000 / u64::from(rate);
        assert!(starved.abs_diff(card.position + 960 - frames) < 64, "{starved}");
        let last = card.heard.chunks(4).rposition(|f| f != [0; 4]).unwrap();
        assert!((last as u64).abs_diff(frames) < 480, "{last} for {frames}");
    }
}

/// The mixer died: the next one goes on from what DONE last said and from
/// the ring's own counters.
#[test]
fn a_new_mixer_goes_on() {
    let data = Random(12).bytes(480 * 40 * 4);
    let mut f = format(RATE, 2, SAMPLE_F32, 480 * 60);
    f.flags = LOOPBACK;
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 480 * 40), data.clone()), Program::new(2, f, vec![])];
    programs[0].write(480 * 10);
    let (mut a, mut b) = (Card::new(BITS_16), Card::new(BITS_16));
    let run = |card: &mut Card, programs: &[Program], periods| {
        let mut engine = Engine::new();
        let l = list(programs, FULL);
        card.start(&mut engine, &l);
        (0..periods).for_each(|_| {
            card.play(480);
            card.pass(&mut engine, &l);
        });
        let d = card.pass(&mut engine, &l).dones;
        [d[0], d[1]]
    };
    let last = run(&mut a, &programs, 13);
    assert_eq!([last[0].played, last[0].starved, last[1].played, last[1].starved], [480 * 10, 480 * 5, 480 * 15, 0]);
    programs.iter_mut().zip(&last).for_each(|(p, d)| p.taken_over(d));

    // A stopped stream's counters stay as they were told.
    programs.iter_mut().for_each(|p| p.running = false);
    let still = run(&mut Card::new(BITS_16), &programs, 3);
    assert_eq!(still.map(|d| (d.played, d.starved)), last.map(|d| (d.played, d.starved)));
    programs.iter_mut().for_each(|p| p.running = true);
    programs[0].write(480 * 30);
    let now = run(&mut b, &programs, 4);
    assert_eq!([now[0].played, now[0].starved, now[1].played, now[1].starved], [480 * 16, 480 * 5, 480 * 21, 0]);
    assert!(a.heard[..480 * 10 * 4] == data[..480 * 10 * 4] && b.heard == data[480 * 10 * 4..480 * 14 * 4]);
}

/// Without a device every list is still answered, and no ring is touched.
#[test]
fn a_list_is_answered_without_a_device() {
    let mut programs = vec![Program::new(5, format(RATE, 2, SAMPLE_I16, 960), vec![1; 960 * 4])];
    programs[0].write(960);
    programs[0].running = false;
    let mut engine = Engine::new();
    let l = list(&programs, FULL);
    let r = engine.idle(&l, 77);
    assert_eq!((r.mixed.serial, r.mixed.count, r.mixed.time, r.busy), (l.serial, 1, 77, false));
    assert_eq!((r.dones[0].id, r.dones[0].played, programs[0].ring().read.load(Acquire)), (5, 0, 0));
    let r = engine.idle(&List::new(9, FULL, 0, vec![]), 78);
    assert_eq!((r.mixed.serial, r.mixed.count, r.dones.len()), (9, 0, 0));
}

/// Another output in the middle of a stream: it goes on.
#[test]
fn another_device_goes_on() {
    let data = Random(6).bytes(480 * 40 * 4);
    let mut programs = vec![Program::new(1, format(RATE, 2, SAMPLE_I16, 480 * 40), data.clone())];
    programs[0].write(480 * 40);
    let l = list(&programs, FULL);
    let (mut a, mut b, mut engine) = (Card::new(BITS_16), Card::new(BITS_16), Engine::new());
    a.start(&mut engine, &l);
    for _ in 0..10 {
        a.play(480);
        a.pass(&mut engine, &l);
    }
    // Two periods were filled and are lost with the first device.
    engine.close();
    b.start(&mut engine, &l);
    b.play(480);
    assert_eq!(b.pass(&mut engine, &l).dones[0].played, 480 * 15);
    b.play(480);
    assert!(a.heard == data[..480 * 10 * 4] && b.heard == data[480 * 12 * 4..480 * 14 * 4]);
}
