//! Whatever is written and whatever is run: errors, never a panic, and
//! after a reset the engine works.

mod bench;
use bench::*;
use opos_xe::{Frames, Mmio};
use opos_xe_model::Model;
use std::sync::atomic::Ordering;

/// Registers with a meaning in the model.
const KNOWN: [u32; 44] = [
    0xA188, 0xA278, 0x941C, 0x10_1008, 0xCED8, 0xCEE4, 0xCF04, 0x19_0010, 0x19_0018, 0x19_0030, 0x19_0048, 0x19_0060, 0x19_0070, 0x19_0090,
    0x19_00A0, 0x19_0100, 0x4_4200, 0x4_4404, 0x4_4408, 0x4_440C, 0x4_4448, 0x4_5440, 0x4_5444, 0x6_000C, 0x6_001C, 0x6_0400, 0x6_4010, 0x6_4014,
    0x6_4110, 0x7_0008, 0x7_0080, 0x7_0084, 0x7_0088, 0x7_017C, 0x7_0180, 0x7_0188, 0x7_018C, 0x7_0190, 0x7_019C, 0x7_01A4, 0x7_027C, 0x7_1008,
    0x7_1180, 0x7_119C,
];
/// Of an engine.
const OWN: [u32; 26] = [
    0x30, 0x34, 0x38, 0x3C, 0x80, 0x98, 0x9C, 0xB0, 0xB4, 0xC0, 0xD0, 0x110, 0x140, 0x168, 0x218, 0x230, 0x234, 0x244, 0x270, 0x274, 0x29C, 0x358, 0x3A0,
    0x510, 0x514, 0x550,
];

fn examples() -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = Vec::new();
    for line in include_str!("../packets.txt").lines() {
        if line.starts_with("packet ") {
            out.push(Vec::new());
        } else if line.starts_with("state ") {
            break;
        } else if let Some(words) = line.strip_prefix("words ") {
            out.last_mut().unwrap().extend(words.split(' ').map(|w| u32::from_str_radix(w, 16).unwrap()));
        }
    }
    out
}

#[test]
fn random_registers_give_no_panic() {
    for seed in 1..=40u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut b = Bench::lit(64, 64);
        let space = b.space();
        let page = b.page();
        b.bind(&space, 0x1_0000, page);
        let mut contexts: Vec<_> = [RENDER, COPY, COMPUTE].into_iter().map(|base| b.context(base, &space, 1)).collect();
        for _ in 0..3000 {
            let reg = match dice.roll() % 8 {
                0 => dice.roll() & 0x1F_FFFF,
                1 => 0x80_0000 | dice.roll() & 0x7F_FFFF,
                2 | 3 => KNOWN[dice.roll() as usize % KNOWN.len()],
                4 => dice.roll(),
                _ => [RENDER, COPY, COMPUTE][dice.roll() as usize % 3] + OWN[dice.roll() as usize % OWN.len()],
            };
            let value = match dice.roll() % 5 {
                0 => dice.roll(),
                1 => 1 << (dice.roll() % 32),
                2 => dice.roll() & 0x0011_FFFF,
                3 => 0x0001_0001,
                _ => !0,
            };
            match dice.roll() % 8 {
                0 => _ = b.read(reg),
                1 => {
                    let c = &mut contexts[dice.roll() as usize % 3];
                    b.emit(c, &store(0x1_0000, value));
                    b.submit(&[c]);
                }
                2 => _ = b.run_for(dice.roll() as u64 % 5000),
                3 => _ = b.chip.irq(),
                _ => b.write(reg, value),
            }
        }
        b.chip.breaches();
    }
}

#[test]
fn random_batches_give_errors_and_no_panic() {
    let examples = examples();
    assert!(examples.len() > 240);
    let (mut refused, mut whole) = (0, 0);
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0xD134_2543_DE82_EF95));
        let mut b = Bench::new();
        for round in 0..20 {
            let base = [RENDER, COPY, COMPUTE][dice.roll() as usize % 3];
            let space = b.space();
            let mut c = b.context(base, &space, round + 1);
            let batch: Vec<u64> = (0..2).map(|_| b.page()).collect();
            batch.iter().enumerate().for_each(|(i, p)| b.bind(&space, 0x2_0000 + i as u64 * 4096, *p));
            let mut words = Vec::new();
            while words.len() < 1000 {
                let mut one = examples[dice.roll() as usize % examples.len()].clone();
                if dice.roll() % 4 == 0 {
                    let at = dice.roll() as usize % one.len();
                    one[at] ^= 1 << (dice.roll() % 32);
                }
                // Addresses that lead somewhere, now and then.
                if dice.roll() % 3 == 0 && one.len() > 2 {
                    one[1] = 0x2_0000 | dice.roll() & 0x1FF8;
                    one[2] = 0;
                }
                words.extend(one);
            }
            words.push(BATCH_END);
            for (i, part) in words.chunks(1024).enumerate().take(2) {
                b.ram.fill(batch[i], part);
            }
            if dice.roll() % 4 == 0 {
                // In the ring itself.
                b.emit(&mut c, &words[..200]);
            } else {
                b.emit(&mut c, &start(0x2_0000));
            }
            b.submit(&[&c]);
            b.run_for(50);
            whole += b.run_for(500).len();
            refused += b.chip.breaches().len();
            if dice.roll() % 2 == 0 {
                b.chip.hang(dice.roll() % 2 == 0);
            }
            b.chip.hang(false);
            b.reset(base);
            b.chip.breaches();
        }
        // It still works.
        let space = b.space();
        let page = b.page();
        b.bind(&space, 0x1_0000, page);
        for base in [RENDER, COPY, COMPUTE] {
            b.reset(base);
            let mut c = b.context(base, &space, 77);
            b.emit(&mut c, &store(0x1_0000, base));
            b.submit(&[&c]);
            b.run();
            assert_eq!(b.ram.word(page), base, "seed {seed}");
        }
    }
    assert!(refused > 1000, "only {refused} errors in 1200 batches, {whole} whole");
}

#[test]
fn resets_at_random_moments_lose_only_their_own_work() {
    let mut dice = Dice(0x1234_5678_9ABC_DEF1);
    let mut b = Bench::new();
    let space = b.space();
    let (page, batch) = (b.page(), b.page());
    b.bind(&space, 0x1_0000, page);
    b.bind(&space, 0x2_0000, batch);
    let mut words = Vec::new();
    for i in 0..200 {
        words.extend(store(0x1_0000, i));
    }
    words.push(BATCH_END);
    b.ram.fill(batch, &words);
    let (mut c, mut other) = (b.context(RENDER, &space, 1), b.context(COPY, &space, 2));
    let first: Vec<u32> = (0..0x34).map(|i| b.ram.word(c.image + i * 4)).collect();
    let mut done = 0;
    for round in 0..1000u32 {
        b.emit(&mut c, &start(0x2_0000));
        b.submit(&[&c]);
        b.emit(&mut other, &store(0x1_0800, round));
        b.submit(&[&other]);
        // One or two hundred commands of the 400 words, or all of them.
        done += b.run_for(1 + dice.roll() as u64 % 3).len();
        b.write(RENDER + 0xD0, 0x0001_0001);
        b.write(0x941C, 2);
        while b.read(0x941C) != 0 {}
        b.write(RENDER + 0x80, 0x10_0000);
        b.write(RENDER + 0x29C, 0x0008_0008);
        b.ram.fill(c.image, &first);
        c.tail = 0;
        b.run();
        assert_eq!(b.ram.word(page + 0x800), round, "the copy engine's work");
    }
    assert!(done > 100 && done < 1000, "{done} of 1000 were done before their reset");
    b.quiet();
}

#[test]
fn a_recording_is_a_start() {
    let text = "xe 4c8a 4\n# the clock, then the screen\n0d00 14\n70008 c0000000\n6000c 1ef01df\n6001c 27f01df\n70180 84000000\n70188 28\n70190 1df027f\n7019c 0\n";
    let ram = Ram::new();
    let chip = Model::recorded(ram.clone(), text).unwrap();
    // The display needs no well; the rest sleeps.
    assert_eq!((chip.read(0x7_0180), chip.read(0x0D00), chip.read(0x913C)), (0x8400_0000, 0, 0));
    chip.write(0xA188, 0x0001_0001);
    chip.write(0xA278, 0x0001_0001);
    assert_eq!((chip.read(0x0D00), chip.read(0x913C)), (0x14, 3));
    ram.time.fetch_add(400_000, Ordering::Relaxed);
    assert!(chip.read(0x7_0040) > 0);
    let picture = chip.picture().unwrap();
    assert_eq!((picture.width, picture.height), (640, 480));
    for bad in ["", "xe", "xe 4c8a", "xe 4c8a 4 5", "xe 4c8a 4\n1", "xe 4c8a 4\n1 2 3", "xe 4c8a 4\n0d01 2", "xe 4c8a 4\n+4 2", "xe 4c8a 4\n4 123456789", "xe 4c8a 4\nfffffffc 1"] {
        assert!(Model::recorded(ram.clone(), bad).is_err(), "{bad:?}");
    }
    let mut dice = Dice(5);
    for _ in 0..200 {
        let text: String = (0..60).map(|_| b"xe 4c8a\n0123 fz#"[dice.roll() as usize % 16] as char).collect();
        _ = Model::recorded(ram.clone(), &text);
        _ = Model::recorded(ram.clone(), &format!("xe 9a49 1\n{:x} {:x}", dice.roll() & 0x1F_FFFC, dice.roll()));
    }
    assert_eq!(ram.stray.load(Ordering::Relaxed), 0);
    _ = ram.now();
}
