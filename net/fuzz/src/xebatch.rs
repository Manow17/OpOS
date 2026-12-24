//! Xe-LP's batches, as the model of the engine reads them (`opos-xe-model`):
//! a program's batch may hold anything. An input is a byte that picks the
//! engine, then the batch's words. (Phase 8 piece 19;
//! `opos-xe-eu`'s own test `batches_with_turned_bits` damages what is drawn.)

use crate::engine::{Memory, Target};
use crate::rng::Rng;
use opos_xe_model::Breach;
use opos_xe_model::decode::{self, COMPUTE, COPY, RENDER, state};
use std::sync::OnceLock;

const ENGINES: [u8; 3] = [RENDER, COMPUTE, COPY];
/// The structures commands point at, read from the words as well.
const STRUCTURES: [&str; 6] =
    ["RENDER_SURFACE_STATE", "SAMPLER_STATE", "BLEND_STATE", "INTERFACE_DESCRIPTOR_DATA", "VERTEX_BUFFER_STATE", "SF_CLIP_VIEWPORT"];

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Batch)]
}

struct Batch;

/// The commands of the model's file of examples.
fn examples() -> &'static Vec<Vec<u32>> {
    static EXAMPLES: OnceLock<Vec<Vec<u32>>> = OnceLock::new();
    EXAMPLES.get_or_init(|| {
        let mut out: Vec<Vec<u32>> = Vec::new();
        for line in include_str!("../../../gpu/xe/model/packets.txt").lines() {
            if line.starts_with("packet ") || line.starts_with("state ") {
                out.push(Vec::new());
            } else if let (Some(words), Some(last)) = (line.strip_prefix("words "), out.last_mut()) {
                last.extend(words.split(' ').filter_map(|w| u32::from_str_radix(w, 16).ok()));
            }
        }
        out
    })
}

/// A text as a feature.
fn feature(kind: u64, text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325 ^ kind, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3))
}
fn broken(b: &Breach) -> u64 {
    feature(2, b.name) ^ feature(3, b.rule)
}

impl Target for Batch {
    fn name(&self) -> &'static str {
        "xe-batch"
    }

    /// Commands of the examples, some with a bit or a word changed.
    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let mut words = Vec::new();
        for _ in 0..1 + r.below(12) {
            let mut one = r.pick(examples()).clone();
            if r.one_in(3) {
                let at = r.below(one.len());
                one[at] = if r.one_in(3) { r.edgy(32) as u32 } else { one[at] ^ 1 << r.below(32) };
            }
            words.extend(one);
        }
        words.push(0x0500_0000);
        let engine = r.byte();
        std::iter::once(engine).chain(words.into_iter().flat_map(u32::to_le_bytes)).collect()
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let Some((engine, rest)) = input.split_first() else { return Vec::new() };
        let engine = ENGINES[*engine as usize % 3];
        let words: Vec<u32> = rest.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let mut out = Vec::new();
        match decode::batch(engine, 0x1000, &words) {
            Ok(packets) => {
                let read: usize = packets.iter().map(|p| p.words.len()).sum();
                assert!(read <= words.len(), "{read} words read of {}", words.len());
                out.extend(packets.iter().map(|p| feature(1, p.name)));
            }
            Err(b) => out.push(broken(&b)),
        }
        for name in STRUCTURES {
            if let Err(b) = state::find(name).expect("the structure is known").read(0, &words) {
                out.push(broken(&b));
            }
        }
        out
    }

    fn max_input(&self) -> usize {
        8192
    }

    fn memory(&self) -> Memory {
        // Each word becomes a few named fields.
        Memory::PerInput(4 << 20)
    }
}
