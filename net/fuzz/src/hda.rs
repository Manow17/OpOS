//! The answers of High Definition Audio codecs (`opos-hda`): a codec is
//! hardware, but a broken one, or a machine's owner's virtual one, may
//! answer anything. An input is the list of a codec's answers.
//!
//! An answer is five bytes: one of flags, then the response. Where the list
//! ends it starts again, so a short input still answers a whole codec.

use crate::engine::{Memory, Target};
use crate::rng::Rng;
use opos_hda::{Codec, Format, Link, Verb};

/// Bytes of one answer.
const ANSWER: usize = 5;
/// Verbs one input may take: `read` asks each of 127 nodes for its
/// parameters and connections, the rest is small beside that.
const MOST_VERBS: u32 = 200_000;

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Hda)]
}

struct Hda;

/// A codec that answers from the input.
struct Answers<'a> {
    input: &'a [u8],
    at: usize,
    asked: u32,
}

impl Link for Answers<'_> {
    fn ask(&mut self, verb: Verb) -> Option<u32> {
        self.asked += 1;
        assert!(self.asked <= MOST_VERBS, "{MOST_VERBS} verbs and no end");
        assert!(verb.bits() >> 28 == 0, "{:#x} has a codec's address already", verb.bits());
        let answers = self.input.len() / ANSWER;
        if answers == 0 {
            return None;
        }
        let a = &self.input[self.at % answers * ANSWER..][..ANSWER];
        self.at += 1;
        // One in 256 is no answer.
        (a[0] != 0xFF).then(|| u32::from_le_bytes([a[1], a[2], a[3], a[4]]))
    }

    fn pause(&mut self, us: u32) {
        assert!(us <= 1_000_000, "a pause of {us} us");
    }
}

impl Target for Hda {
    fn name(&self) -> &'static str {
        "hda"
    }

    /// Answers in the order `Codec::read` asks for them, near enough to get
    /// past the root and the group into the widgets.
    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let mut v = Vec::new();
        let mut answer = |x: u32| {
            v.push(0);
            v.extend(x.to_le_bytes());
        };
        // Vendor, revision, one function group, an audio one.
        [0x1AF4_0012, 0x10_0101, 0x1_0001, 1].into_iter().for_each(&mut answer);
        // Resets and power, then the group's defaults, then its nodes.
        [0; 4].into_iter().for_each(&mut answer);
        [0x1F_07FF, 1, 0x8003_4A4A, 0x8003_4A4A, 0xF].into_iter().for_each(&mut answer);
        let widgets = 1 + r.below(20) as u32;
        answer(2 << 16 | widgets);
        for _ in 0..widgets {
            // A converter, a mixer, a selector or a pin, with stereo, most
            // of the other capabilities at random.
            let kind = [0, 2, 3, 4][r.below(4)];
            answer(kind << 20 | (r.u32() & 0x000F_0FFE) | 1);
            for _ in 0..r.below(8) {
                answer(match r.below(4) {
                    0 => r.u32(),
                    // Connections, a pin's capabilities, its default.
                    1 => r.u32() & 0x1F1F_1F1F,
                    2 => 0x0001_003C,
                    _ => 0x0121_1010 | (r.below(16) as u32) << 20,
                });
            }
        }
        v
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let mut link = Answers { input, at: 0, asked: 0 };
        let codec = match Codec::read(&mut link) {
            Ok(codec) => codec,
            Err(e) => return vec![e as u64, 600 + u64::from(link.asked.ilog2())],
        };
        let outputs = codec.outputs();
        let mut features = vec![100 + outputs.len() as u64, 700 + u64::from(link.asked.ilog2())];
        for o in &outputs {
            features.push(200 + o.kind as u64);
            let (quietest, loudest) = (o.volume.quietest, o.volume.loudest);
            assert!(quietest <= loudest, "a volume from {quietest} to {loudest}");
            for (rate, bits) in [(48_000, 16), (44_100, 24), (192_000, 32)] {
                if !o.plays(rate, bits) {
                    continue;
                }
                let format = Format::new(rate, bits, 2).expect("a format that plays");
                features.push(match o.open(&mut link, format, 1) {
                    Ok(()) => 300 + u64::from(bits),
                    Err(e) => 400 + e as u64,
                });
                for value in [i32::MIN, -1_000, 0, i32::MAX] {
                    let got = o.set_volume(&mut link, value);
                    assert!((quietest..=loudest).contains(&got), "asked for {value}, got {got} of {quietest} to {loudest}");
                }
                o.close(&mut link);
            }
            features.push(500 + 2 * u64::from(o.watch(&mut link, 1)) + u64::from(o.plugged(&mut link).is_some()));
        }
        features
    }

    fn max_input(&self) -> usize {
        8192
    }

    fn memory(&self) -> Memory {
        // 127 widgets with 256 inputs each, and their paths.
        Memory::PerInput(1 << 20)
    }
}
