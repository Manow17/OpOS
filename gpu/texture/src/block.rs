//! BC1 to BC7: blocks of 4x4 texels. Any 8 or 16 bytes are a block, and a
//! decoder reads nothing but them.

mod bc6h;
mod bc7;
mod shapes;

use crate::float::{snorm, unorm};
use crate::format::linear;
use opos_gputypes::Format::{self, *};

/// Takes a block's fields from its lowest bit up.
struct Bits(u128);

impl Bits {
    #[inline]
    fn take(&mut self, count: u32) -> u32 {
        let value = self.0 as u32 & ((1u64 << count) - 1) as u32;
        self.0 >>= count;
        value
    }
}

/// How far between two colours an index of 2, 3 or 4 bits lies, in 64ths.
const WEIGHTS: [&[u8; 16]; 3] = [
    &[0, 21, 43, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    &[0, 9, 18, 27, 37, 46, 55, 64, 0, 0, 0, 0, 0, 0, 0, 0],
    &[0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64],
];

#[inline]
fn weight(index: u32, bits: u32) -> i32 {
    WEIGHTS[bits as usize - 2][index as usize & 15] as i32
}

/// The sixteen texels of a block of BC1 to BC7, row by row, as
/// [`load`](crate::load) gives texels; zeros for every other format.
///
/// # Panics
/// If `block` is shorter than [`bytes`](crate::bytes).
pub fn block(format: Format, block: &[u8]) -> [[u32; 4]; 16] {
    match format {
        Bc1Unorm | Bc1Srgb => colors(half_of(block, 0), true, format == Bc1Srgb),
        Bc2Unorm | Bc2Srgb => {
            let mut out = colors(half_of(block, 8), false, format == Bc2Srgb);
            let alpha = half_of(block, 0);
            for (i, texel) in out.iter_mut().enumerate() {
                texel[3] = unorm((alpha >> (4 * i)) as u32 & 15, 15);
            }
            out
        }
        Bc3Unorm | Bc3Srgb => {
            let mut out = colors(half_of(block, 8), false, format == Bc3Srgb);
            for (texel, alpha) in out.iter_mut().zip(alpha(half_of(block, 0))) {
                texel[3] = alpha;
            }
            out
        }
        Bc4Unorm | Bc4Snorm => ramp(half_of(block, 0), format == Bc4Snorm).map(|r| [r, 0, 0, ONE]),
        Bc5Unorm | Bc5Snorm => {
            let green = ramp(half_of(block, 8), format == Bc5Snorm);
            let red = ramp(half_of(block, 0), format == Bc5Snorm);
            core::array::from_fn(|i| [red[i], green[i], 0, ONE])
        }
        Bc6hUf16 | Bc6hSf16 => bc6h::decode(whole(block), format == Bc6hSf16),
        Bc7Unorm => bc7::decode(whole(block)).map(|texel| texel.map(|v| unorm(v, 255))),
        Bc7Srgb => bc7::decode(whole(block)).map(linear),
        _ => [[0; 4]; 16],
    }
}

const ONE: u32 = 0x3f80_0000;

fn half_of(block: &[u8], at: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&block[at..at + 8]);
    u64::from_le_bytes(bytes)
}

fn whole(block: &[u8]) -> u128 {
    half_of(block, 0) as u128 | (half_of(block, 8) as u128) << 64
}

/// BC1's colours, also those of BC2 and BC3, which always have four. WARP
/// mixes them in whole steps of 1/255.
fn colors(v: u64, three: bool, srgb: bool) -> [[u32; 4]; 16] {
    let ends = [v as u32 & 0xffff, (v >> 16) as u32 & 0xffff];
    let [a, b] = ends.map(|c| {
        let (r, g, b) = (c >> 11, c >> 5 & 63, c & 31);
        [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
    });
    // 85/256 for a third.
    let third = |a: [u32; 3], b: [u32; 3]| core::array::from_fn(|i| (a[i] * 171 + b[i] * 85) >> 8);
    let palette: [([u32; 3], u32); 4] = if three && ends[0] <= ends[1] {
        [(a, 255), (b, 255), (core::array::from_fn(|i| (a[i] + b[i]) / 2), 255), ([0; 3], 0)]
    } else {
        [(a, 255), (b, 255), (third(a, b), 255), (third(b, a), 255)]
    };
    let palette = palette.map(|([r, g, b], a)| {
        let texel = [r, g, b, a];
        if srgb { linear(texel) } else { texel.map(|v| unorm(v, 255)) }
    });
    core::array::from_fn(|i| palette[(v >> (32 + 2 * i)) as usize & 3])
}

/// A ramp's palette: two ends and six steps between them, or four and the
/// least and the most number. `mix` divides a sum by its weights.
#[inline]
fn steps(a: i32, b: i32, more: bool, least: i32, most: i32, mix: impl Fn(i32, i32) -> i32) -> [i32; 8] {
    core::array::from_fn(|i| {
        let i = i as i32;
        match i {
            0 => mix(a, 1),
            1 => mix(b, 1),
            _ if more => mix(a * (8 - i) + b * (i - 1), 7),
            6 => least,
            7 => most,
            _ => mix(a * (6 - i) + b * (i - 1), 5),
        }
    })
}

#[inline]
fn pick(v: u64, palette: [u32; 8]) -> [u32; 16] {
    core::array::from_fn(|i| palette[(v >> (16 + 3 * i)) as usize & 7])
}

/// BC3's alpha, to the nearest step of 1/255.
fn alpha(v: u64) -> [u32; 16] {
    let (a, b) = (v as i32 & 255, v as i32 >> 8 & 255);
    let palette = steps(a, b, a > b, 0, 255, |sum, n| (2 * sum + n) / (2 * n));
    pick(v, palette.map(|v| unorm(v as u32, 255)))
}

/// BC4's numbers, in steps of 16 bits, rounded towards zero.
fn ramp(v: u64, signed: bool) -> [u32; 16] {
    let palette = if signed {
        let (a, b) = (v as i8 as i32, (v >> 8) as i8 as i32);
        steps(a.max(-127), b.max(-127), a > b, -32767, 32767, |sum, n| sum * 32767 / (127 * n)).map(|v| snorm(v, 32767))
    } else {
        let (a, b) = (v as i32 & 255, v as i32 >> 8 & 255);
        steps(a, b, a > b, 0, 65535, |sum, n| sum * 257 / n).map(|v| unorm(v as u32, 65535))
    };
    pick(v, palette)
}
