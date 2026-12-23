//! Formats as the rasterizer needs them. The ones that every picture uses
//! are written out here; the others go to `opos-texture`.

use crate::math::{Four, round32};
use opos_gputypes::Format;

/// How a shader sees a target's channels, which decides how they are clamped
/// before blending.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Float,
    Unorm,
    Snorm,
    /// Whole numbers: never blended.
    Integer,
}

pub fn kind(f: Format) -> Kind {
    use Format::*;
    match f {
        Rgba32Uint | Rgba32Sint | Rgb32Uint | Rgb32Sint | Rgba16Uint | Rgba16Sint | Rg32Uint | Rg32Sint | Rgb10a2Uint | Rgba8Uint | Rgba8Sint | Rg16Uint | Rg16Sint
        | R32Uint | R32Sint | Rg8Uint | Rg8Sint | R16Uint | R16Sint | R8Uint | R8Sint | X32G8Uint | X24G8Uint => Kind::Integer,
        Rgba32Float | Rgb32Float | Rgba16Float | Rg32Float | R11g11b10Float | Rg16Float | D32Float | R32Float | R16Float | R32FloatX8 | D32FloatS8 | Rgb9e5 | Bc6hUf16 | Bc6hSf16 => {
            Kind::Float
        }
        Rgba16Snorm | Rgba8Snorm | Rg16Snorm | Rg8Snorm | R16Snorm | R8Snorm | Bc4Snorm | Bc5Snorm => Kind::Snorm,
        _ => Kind::Unorm,
    }
}

/// Bytes of a texel; 0 for the block formats, which are neither targets nor
/// vertices.
pub fn bytes(f: Format) -> usize {
    use Format::*;
    match f {
        Rgba32Float | Rgba32Uint | Rgba32Sint => 16,
        Rgb32Float | Rgb32Uint | Rgb32Sint => 12,
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint | Rg32Float | Rg32Uint | Rg32Sint | D32FloatS8 | R32FloatX8 | X32G8Uint => 8,
        Rgb10a2Unorm | Rgb10a2Uint | R11g11b10Float | Rgba8Unorm | Rgba8Srgb | Rgba8Uint | Rgba8Snorm | Rgba8Sint | Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint
        | D32Float | R32Float | R32Uint | R32Sint | D24UnormS8 | R24UnormX8 | X24G8Uint | Rgb9e5 | Bgra8Unorm | Bgrx8Unorm | Bgra8Srgb | Bgrx8Srgb => 4,
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint | R16Float | D16Unorm | R16Unorm | R16Uint | R16Snorm | R16Sint | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm => 2,
        R8Unorm | R8Uint | R8Snorm | R8Sint | A8Unorm => 1,
        Unknown | Bc1Unorm | Bc1Srgb | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc4Unorm | Bc4Snorm | Bc5Unorm | Bc5Snorm | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => 0,
    }
}

/// The bits of each channel in a texel of at most 16 bytes: red, green, blue,
/// alpha. What logic operations and channel masks work on.
pub fn channels(f: Format) -> [u128; 4] {
    use Format::*;
    let at = |shift: u32, width: u32| -> u128 { ((1u128 << width) - 1) << shift };
    let even = |count: u32, width: u32| -> [u128; 4] { core::array::from_fn(|i| if (i as u32) < count { at(i as u32 * width, width) } else { 0 }) };
    match f {
        Rgba32Float | Rgba32Uint | Rgba32Sint => even(4, 32),
        Rgb32Float | Rgb32Uint | Rgb32Sint => even(3, 32),
        Rg32Float | Rg32Uint | Rg32Sint => even(2, 32),
        R32Float | R32Uint | R32Sint => even(1, 32),
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint => even(4, 16),
        Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint => even(2, 16),
        R16Float | R16Unorm | R16Uint | R16Snorm | R16Sint => even(1, 16),
        Rgba8Unorm | Rgba8Srgb | Rgba8Uint | Rgba8Snorm | Rgba8Sint => even(4, 8),
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint => even(2, 8),
        R8Unorm | R8Uint | R8Snorm | R8Sint => even(1, 8),
        A8Unorm => [0, 0, 0, 0xff],
        Rgb10a2Unorm | Rgb10a2Uint => [at(0, 10), at(10, 10), at(20, 10), at(30, 2)],
        R11g11b10Float => [at(0, 11), at(11, 11), at(22, 10), 0],
        Bgra8Unorm | Bgra8Srgb => [at(16, 8), at(8, 8), at(0, 8), at(24, 8)],
        Bgrx8Unorm | Bgrx8Srgb => [at(16, 8), at(8, 8), at(0, 8), 0],
        B5g6r5Unorm => [at(11, 5), at(5, 6), at(0, 5), 0],
        B5g5r5a1Unorm => [at(10, 5), at(5, 5), at(0, 5), at(15, 1)],
        Bgra4Unorm => [at(8, 4), at(4, 4), at(0, 4), at(12, 4)],
        _ => [0; 4],
    }
}

const ONE: u32 = 1.0f32.to_bits();

#[inline(always)]
fn unorm8(v: u8) -> u32 {
    (v as f32 / 255.0).to_bits()
}

/// A number between 0 and 1 as 8 bits; not-a-number gives 0.
#[inline(always)]
pub fn to_unorm8(v: u32) -> u8 {
    round32(f32::from_bits(v).max(0.0).min(1.0) * 255.0) as u8
}

/// A texel's channels: bits of `f32`, or whole numbers. Missing ones are 0,
/// a missing alpha is 1.
#[inline]
pub fn load(f: Format, t: &[u8]) -> [u32; 4] {
    let word = |i: usize| u32::from_le_bytes([t[i * 4], t[i * 4 + 1], t[i * 4 + 2], t[i * 4 + 3]]);
    match f {
        Format::Rgba8Unorm => [unorm8(t[0]), unorm8(t[1]), unorm8(t[2]), unorm8(t[3])],
        Format::Bgra8Unorm => [unorm8(t[2]), unorm8(t[1]), unorm8(t[0]), unorm8(t[3])],
        Format::Bgrx8Unorm => [unorm8(t[2]), unorm8(t[1]), unorm8(t[0]), ONE],
        Format::Rgba32Float | Format::Rgba32Uint | Format::Rgba32Sint => [word(0), word(1), word(2), word(3)],
        Format::Rgb32Float => [word(0), word(1), word(2), ONE],
        Format::Rg32Float => [word(0), word(1), 0, ONE],
        Format::R32Float => [word(0), 0, 0, ONE],
        Format::R32Uint | Format::R32Sint => [word(0), 0, 0, 1],
        Format::Rgba8Uint => [t[0] as u32, t[1] as u32, t[2] as u32, t[3] as u32],
        _ => opos_texture::load(f, t),
    }
}

/// The other way round; numbers outside the format's range are clamped.
#[inline]
pub fn store(f: Format, v: [u32; 4], t: &mut [u8]) {
    let mut words = |n: usize| {
        for i in 0..n {
            t[i * 4..i * 4 + 4].copy_from_slice(&v[i].to_le_bytes());
        }
    };
    match f {
        Format::Rgba8Unorm => t[..4].copy_from_slice(&[to_unorm8(v[0]), to_unorm8(v[1]), to_unorm8(v[2]), to_unorm8(v[3])]),
        Format::Bgra8Unorm => t[..4].copy_from_slice(&[to_unorm8(v[2]), to_unorm8(v[1]), to_unorm8(v[0]), to_unorm8(v[3])]),
        Format::Rgba32Float | Format::Rgba32Uint | Format::Rgba32Sint => words(4),
        Format::Rg32Float | Format::Rg32Uint | Format::Rg32Sint => words(2),
        Format::R32Float | Format::R32Uint | Format::R32Sint => words(1),
        Format::Rgba8Uint => t[..4].copy_from_slice(&v.map(|c| c.min(255) as u8)),
        _ => opos_texture::store(f, v, t),
    }
}

/// The formats every screen uses, four texels at a time. The numbers are
/// those of [`load`] and [`store`].
#[derive(Clone, Copy)]
pub struct Packed {
    /// Where red, green, blue and alpha lie in the 32 bits.
    shifts: [i32; 4],
}

impl Packed {
    pub fn of(f: Format) -> Option<Packed> {
        let shifts = match f {
            Format::Rgba8Unorm => [0, 8, 16, 24],
            Format::Bgra8Unorm => [16, 8, 0, 24],
            _ => return None,
        };
        Some(Packed { shifts })
    }

    /// Channel by channel, as bits of `f32`.
    #[inline(always)]
    pub fn load(self, texels: [u32; 4]) -> [[u32; 4]; 4] {
        self.shifts.map(|s| (Four::whole(texels.map(|t| (t >> s & 0xff) as i32)) / Four::all(255.0)).to_bits())
    }

    #[inline(always)]
    pub fn store(self, colours: &[[u32; 4]; 4]) -> [u32; 4] {
        let bytes = colours.each_ref().map(|c| (Four::from_bits(c).clamp(0.0, 1.0) * Four::all(255.0)).round());
        let [r, g, b, a] = self.shifts;
        core::array::from_fn(|l| (bytes[0][l] << r | bytes[1][l] << g | bytes[2][l] << b | bytes[3][l] << a) as u32)
    }
}
