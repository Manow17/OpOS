//! Compressed textures' blocks (`opos-texture`; Phase 8 piece 7): a format's
//! number and a block. Every block has sixteen texels a shader may see, the
//! same each time, whatever follows it.

use crate::engine::{Memory, Target, features};
use crate::rng::Rng;
use opos_gputypes::Format;
use opos_texture::{block, blocks, bytes, from_number};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Blocks)]
}

struct Blocks;

/// DXGI's numbers of BC1 to BC7.
const FORMATS: [u8; 14] = [71, 72, 74, 75, 77, 78, 80, 81, 83, 84, 95, 96, 98, 99];

impl Target for Blocks {
    fn name(&self) -> &'static str {
        "blocks"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let format = *r.pick(&FORMATS);
        let mut input = vec![format];
        input.extend(r.bytes(bytes(from_number(u16::from(format))) as usize));
        if format >= 98 {
            // Each of BC7's modes alike.
            let mode = r.below(8);
            input[1] = input[1] & !((2u16 << mode) - 1) as u8 | 1 << mode;
        }
        input
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let Some((&number, rest)) = input.split_first() else { return Vec::new() };
        let format = from_number(u16::from(number));
        let size = bytes(format) as usize;
        if blocks(format) != 4 || rest.len() < size {
            return Vec::new();
        }
        let texels = block(format, &rest[..size]);
        assert_eq!(texels, block(format, rest), "what follows the block has a part in it");
        let numbers = texels.as_flattened().iter().map(|&v| f32::from_bits(v));
        // Only BC6H goes beyond 1.
        let most = if matches!(format, Format::Bc6hUf16 | Format::Bc6hSf16) { f32::INFINITY } else { 1.0 };
        assert!(numbers.clone().all(|v| v.abs() <= most), "{format:?}");
        let mode = match number {
            95 | 96 => u64::from(rest[0] & 31),
            98 | 99 => u64::from(rest[0].trailing_zeros()),
            _ => u64::from(rest[0] > rest[size / 2]),
        };
        let mut kinds: Vec<_> = texels.to_vec();
        kinds.sort_unstable();
        kinds.dedup();
        features(&[u64::from(number), mode, kinds.len() as u64])
    }

    fn max_input(&self) -> usize {
        32
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(4096)
    }
}
