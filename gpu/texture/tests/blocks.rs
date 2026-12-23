//! BC1 to BC7 against WARP.

mod record;

use opos_gputypes::Format::{self, *};
use opos_texture::{block, bytes};
use record::{Random, Record, all, flat};

const BLOCKS: [Format; 14] = [
    Bc1Unorm, Bc1Srgb, Bc2Unorm, Bc2Srgb, Bc3Unorm, Bc3Srgb, Bc4Unorm, Bc4Snorm, Bc5Unorm, Bc5Snorm, Bc6hUf16, Bc6hSf16,
    Bc7Unorm, Bc7Srgb,
];

/// The blocks `windows/warp.cpp` makes: random ones, BC7's of every mode.
fn blocks(format: Format) -> Vec<u8> {
    let mut r = Random(2000 + format as u64);
    let size = bytes(format) as usize;
    let mut out = Vec::new();
    for _ in 0..16384 {
        let mut one = r.bytes(size);
        if r.below(16) == 0 {
            // Ends that are equal or at the very bottom.
            if matches!(format, Bc4Snorm | Bc5Snorm) {
                (one[0], one[1]) = (0x80 | one[0] & 3, 0x80 | one[1] & 3);
            } else if matches!(format, Bc6hUf16 | Bc6hSf16) {
                // A mode with 16 bits, red all but 0x8000.
                (one[0], one[1]) = (0x0f, one[1] & 0x80);
                (one[4], one[5]) = (one[4] & 0x7f | 0x80, one[5] & 0xe0);
            } else {
                (one[2], one[3]) = (one[0], one[1]);
            }
        }
        if matches!(format, Bc7Unorm | Bc7Srgb) {
            let mode = r.below(33) / 4;
            one[0] = if mode == 8 { 0 } else { (one[0] as u32 & !((2 << mode) - 1) | 1 << mode) as u8 };
        }
        out.append(&mut one);
    }
    out
}

#[test]
fn blocks_are_warps() {
    let record = Record::open("blocks.bin");
    all(BLOCKS.map(|format| {
        let mine = flat(blocks(format).chunks(bytes(format) as usize).flat_map(|b| block(format, b)));
        record.compare(&format!("block {}", format as u16), &mine, 16, 64 * 256).map_err(|e| format!("{format:?} {e}"))
    }));
}

/// Blocks no encoder makes: whatever the bytes, a decoder gives sixteen
/// numbers a shader may see, reads its block and no further, and does so again.
#[test]
fn mutated_blocks_decode_to_something() {
    let mut r = Random(77);
    for format in BLOCKS {
        let size = bytes(format) as usize;
        let mut one = r.bytes(size);
        for i in 0..60_000 {
            match i % 4 {
                // A flipped bit, a byte at an end, a run of one value, a new block.
                0 | 1 => one[r.below(size as u32) as usize] ^= 1 << r.below(8),
                2 => one[r.below(size as u32) as usize] = [0, 0xff, 0x7f, 0x80][r.below(4) as usize],
                _ if r.below(8) == 0 => one = r.bytes(size),
                _ => {
                    let (from, to) = (r.below(size as u32) as usize, r.below(size as u32) as usize);
                    let value = one[from];
                    one[from.min(to)..=from.max(to)].fill(value);
                }
            }
            let texels = block(format, &one);
            for texel in texels {
                let v = texel.map(f32::from_bits);
                let (least, most) = match format {
                    Bc6hUf16 => (0.0, 65504.0),
                    // -32768 becomes minus infinity, in WARP too.
                    Bc6hSf16 => (f32::NEG_INFINITY, 65504.0),
                    Bc4Snorm | Bc5Snorm => (-1.0, 1.0),
                    _ => (0.0, 1.0),
                };
                assert!(v.iter().all(|v| (least..=most).contains(v)), "{format:?} {one:02x?}: {v:?}");
            }
            // What follows the block has no part in it.
            let mut longer = one.clone();
            longer.extend(r.bytes(4));
            assert_eq!(block(format, &longer), texels);
        }
    }
}

#[test]
#[should_panic]
fn a_block_cut_short_is_refused() {
    block(Bc7Unorm, &[1; 15]);
}
