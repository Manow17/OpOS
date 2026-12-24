//! Xe-LP's instructions (`opos-xe-isa`; Phase 8 piece 16): bytes are an error
//! or the instruction that encodes to them.

use crate::engine::{Memory, Target, sig};
use crate::rng::Rng;
use opos_gputypes::Error;
use opos_xe_isa::{decode, encode, forms, show};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Instructions { forms: forms().iter().filter_map(|f| encode(f).ok()).collect() })]
}

/// A program: 16 bytes for each instruction.
struct Instructions {
    forms: Vec<[u8; 16]>,
}

impl Target for Instructions {
    fn name(&self) -> &'static str {
        "xe-isa"
    }

    /// Forms, most with a few bits turned, and now and then any bytes.
    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let mut program = Vec::new();
        for _ in 0..=r.below(8) {
            let mut bytes = if r.one_in(8) { std::array::from_fn(|_| r.byte()) } else { *r.pick(&self.forms) };
            for _ in 0..r.below(6) {
                bytes[r.below(16)] ^= 1 << r.below(8);
            }
            program.extend(bytes);
        }
        program
    }

    /// Features: each opcode with how much there is to say, or the rule broken.
    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        input.as_chunks::<16>().0.iter().map(|bytes| match decode(bytes) {
            Ok(instr) => {
                assert_eq!(encode(&instr), Ok(*bytes), "{instr:?}");
                sig(&[bytes[0].into(), show(&instr).split(' ').count() as u64])
            }
            Err(Error::Invalid(rule)) => sig(&rule.bytes().map(u64::from).collect::<Vec<_>>()),
            Err(_) => 0,
        }).collect()
    }

    fn max_input(&self) -> usize {
        16 * 64
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(64 << 10)
    }
}
