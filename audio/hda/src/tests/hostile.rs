//! Codecs that answer anything at all. No call may panic, and each must end
//! after a bounded number of verbs, whatever the answers are.

use super::random::Rng;
use crate::{Codec, Error, Format, Link, Verb};

// The most verbs a call may send, by adding up what is in the code.

/// The root's 3; each of 127 nodes is a group (10: its type, two resets, D0,
/// five defaults, the count of its widgets) or a widget (at most 73: its
/// capabilities, two amplifiers, two parameters of its type, the length of
/// its list, 64 answers for that, 3 to turn it off); it settles twice, with
/// up to 200 waits of two verbs and a last look at every node.
const READ: u64 = 3 + 127 * 73 + 2 * 2 * 200 + 2 * 127;
/// For each of 10 widgets D0, its last look, a choice, 16 inputs and an
/// output (20); the group; 200 waits; at the end 11 more, or a `close`.
const OPEN: u64 = 10 * 20 + 2 + 2 * 200 + 11 + CLOSE;
/// The pin's amplifier, EAPD twice, the pin, the stream, the digital part,
/// and D3 for each widget.
const CLOSE: u64 = 6 + 10;

/// Waits are 1 ms, 200 for a call (`read` waits twice).
const READ_US: u64 = 400_000;
const OPEN_US: u64 = 200_000;

struct Liar {
    rng: Rng,
    /// How much of what it says looks like a codec: 0 nothing, 1 most.
    sense: u32,
    /// Once in this many verbs it says nothing.
    deaf: u32,
    verbs: u64,
    time: u64,
}

impl Link for Liar {
    fn ask(&mut self, verb: Verb) -> Option<u32> {
        self.verbs += 1;
        let any = self.rng.next();
        if self.rng.once_in(self.deaf) {
            return None;
        }
        if self.sense == 0 || self.rng.once_in(64) {
            // Often one of the numbers that break things.
            return Some(match any & 7 {
                0 => 0,
                1 => u32::MAX,
                2 => 1 << (any >> 8 & 31),
                _ => any,
            });
        }
        let node = verb.bits() >> 20;
        Some(match verb.bits() & 0xF_FFFF {
            // Few or very many nodes, that start anywhere low.
            0xF_0004 if node == 0 => ((1 + any % 4) << 16) | (1 + (any >> 8) % 3),
            0xF_0004 => (any % 8) << 16 | [0, 5, 20, 40, 126, 255][(any >> 8) as usize % 6],
            0xF_0005 => u32::from(!any.is_multiple_of(4)),
            // Converters, mixers, selectors and pins with random features.
            0xF_0009 => [0, 2, 3, 4, 4, 5][any as usize % 6] << 20 | (any >> 8 & 0x7FF) | 0x101,
            0xF_000A => any | 0x0002_0040,
            0xF_000B => any | 1,
            0xF_000C => (any & 0x0001_003F) | 0x10,
            0xF_000E => [1, 2, 5, 16, 40, 127][any as usize % 6] | any >> 24 & 0x80,
            0xF_0500 if !any.is_multiple_of(8) => 0,
            0xF_0500 => any,
            0xF_1C00 => (any & 0x8000_FFFF) | [0, 1, 2, 4, 5][any as usize % 5] << 20,
            // Lists of low nodes, now and then with a range.
            payload if payload >> 8 == 0xF02 => (any & 0x0F1F_1F1F) | (any >> 5 & 0x80 & any << 7) << 8,
            _ => any,
        })
    }

    fn pause(&mut self, us: u32) {
        self.time += u64::from(us);
    }
}

impl Liar {
    /// Runs one call and checks what it cost.
    #[track_caller]
    fn within<T>(&mut self, verbs: u64, us: u64, call: impl FnOnce(&mut Liar) -> T) -> T {
        let before = (self.verbs, self.time);
        let result = call(self);
        let (sent, waited) = (self.verbs - before.0, self.time - before.1);
        assert!(sent <= verbs && waited <= us, "{sent} verbs of {verbs}, {waited} us of {us}");
        result
    }
}

#[test]
fn random_answers() {
    let mut calls = 0u64;
    let mut opened = 0;
    let formats = [(48_000, 16, 2), (44_100, 24, 2), (192_000, 32, 2), (48_000, 16, 1)];
    for seed in 1..=6_000u64 {
        let mut liar = Liar {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            sense: u32::from(!seed.is_multiple_of(4)),
            deaf: [50, 5_000, u32::MAX][(seed % 3) as usize],
            verbs: 0,
            time: 0,
        };
        calls += 1;
        let Ok(codec) = liar.within(READ, READ_US, |l| Codec::read(l)) else {
            continue;
        };
        calls += 1;
        for output in codec.outputs() {
            assert!((1..128).contains(&output.pin) && (1..128).contains(&output.converter));
            let volume = output.volume;
            assert!(volume.quietest <= volume.loudest && volume.step >= 0);
            for (round, (rate, bits, channels)) in formats.into_iter().enumerate() {
                let format = Format::new(rate, bits, channels).unwrap();
                let result = liar.within(OPEN, OPEN_US, |l| output.open(l, format, round as u8 + 1));
                assert_eq!(result == Err(Error::Format), channels != 2 || !output.plays(rate, bits));
                opened += u32::from(result.is_ok());
                for value in [i32::MIN, -1, 0, i32::MAX, liar.rng.next() as i32] {
                    let set = liar.within(1, 0, |l| output.set_volume(l, value));
                    assert!((volume.quietest..=volume.loudest).contains(&set));
                }
                liar.within(1, 0, |l| output.plugged(l));
                liar.within(1, 0, |l| output.watch(l, round as u8 * 21));
                liar.within(CLOSE, 0, |l| output.close(l));
                calls += 9;
            }
        }
    }
    println!("{calls} calls, {opened} outputs opened");
    assert!(calls > 300_000 && opened > 10_000, "{calls} calls, {opened} outputs opened");
}

/// A codec that says the same to everything, for every bit pattern of a kind.
#[test]
fn constant_answers() {
    struct Same(u32, u64);
    impl Link for Same {
        fn ask(&mut self, _: Verb) -> Option<u32> {
            self.1 += 1;
            Some(self.0)
        }
        fn pause(&mut self, _: u32) {}
    }
    let bits = (0..32).flat_map(|a| (0..32).map(move |b| 1u32 << a | 1 << b));
    for answer in bits.flat_map(|b| [b, !b]).chain([0, u32::MAX, 0x0001_FF01, 0x0002_FF01]) {
        let mut same = Same(answer, 0);
        if let Ok(codec) = Codec::read(&mut same) {
            for output in codec.outputs() {
                let _ = output.open(&mut same, Format::new(48_000, 16, 2).unwrap(), 1);
                output.close(&mut same);
            }
        }
        assert!(same.1 <= READ + 127 * (OPEN + CLOSE), "{answer:08x}: {} verbs", same.1);
    }
}
