//! What a texel's bytes mean: sizes, [`load`], [`store`] and [`store_bits`].
//! The rounding is WARP's, bit for bit.

use crate::float::{half, shared, small, snorm, to_half, to_shared, to_small, to_snorm, to_unorm, unorm};
use crate::srgb;
use opos_gputypes::Format::{self, *};

/// What a shader sees in a format's channels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Float,
    Uint,
    Sint,
}

pub fn kind(format: Format) -> Kind {
    match format {
        Rgba32Uint | Rgb32Uint | Rgba16Uint | Rg32Uint | X32G8Uint | Rgb10a2Uint | Rgba8Uint | Rg16Uint | R32Uint
        | X24G8Uint | Rg8Uint | R16Uint | R8Uint => Kind::Uint,
        Rgba32Sint | Rgb32Sint | Rgba16Sint | Rg32Sint | Rgba8Sint | Rg16Sint | R32Sint | Rg8Sint | R16Sint
        | R8Sint => Kind::Sint,
        _ => Kind::Float,
    }
}

/// Bytes of a texel, or of a block of 4x4 texels; 0 for `Unknown`.
pub const fn bytes(format: Format) -> u32 {
    match format {
        Unknown => 0,
        R8Unorm | R8Uint | R8Snorm | R8Sint | A8Unorm => 1,
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint | R16Float | D16Unorm | R16Unorm | R16Uint | R16Snorm | R16Sint
        | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm => 2,
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint | Rg32Float | Rg32Uint | Rg32Sint
        | D32FloatS8 | R32FloatX8 | X32G8Uint | Bc1Unorm | Bc1Srgb | Bc4Unorm | Bc4Snorm => 8,
        Rgb32Float | Rgb32Uint | Rgb32Sint => 12,
        Rgba32Float | Rgba32Uint | Rgba32Sint | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc5Unorm | Bc5Snorm
        | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => 16,
        _ => 4,
    }
}

/// Texels along a block's side: 4 for BC1 to BC7, else 1.
pub const fn blocks(format: Format) -> u32 {
    match format {
        Bc1Unorm | Bc1Srgb | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc4Unorm | Bc4Snorm | Bc5Unorm | Bc5Snorm
        | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => 4,
        _ => 1,
    }
}

/// How many of red, green, blue and alpha, in this order, the format has.
fn channels(format: Format) -> usize {
    match format {
        R32FloatX8 | D32Float | R32Float | R32Uint | R32Sint | D32FloatS8 | D24UnormS8 | R24UnormX8 | R16Float
        | D16Unorm | R16Unorm | R16Uint | R16Snorm | R16Sint | R8Unorm | R8Uint | R8Snorm | R8Sint | Bc4Unorm
        | Bc4Snorm => 1,
        X32G8Uint | X24G8Uint | Rg32Float | Rg32Uint | Rg32Sint | Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm
        | Rg16Sint | Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint | Bc5Unorm | Bc5Snorm => 2,
        Rgb32Float | Rgb32Uint | Rgb32Sint | R11g11b10Float | Rgb9e5 | B5g6r5Unorm | Bgrx8Unorm | Bgrx8Srgb
        | Bc6hUf16 | Bc6hSf16 => 3,
        _ => 4,
    }
}

/// A one as the format's shaders see it.
pub(crate) fn one(format: Format) -> u32 {
    if kind(format) == Kind::Float { ONE } else { 1 }
}

/// `v` with 0 for the colours and 1 for the alpha the format lacks.
pub(crate) fn had(format: Format, v: [u32; 4]) -> [u32; 4] {
    if format == A8Unorm {
        return [0, 0, 0, v[3]];
    }
    let count = channels(format);
    core::array::from_fn(|i| if i < count { v[i] } else if i == 3 { one(format) } else { 0 })
}

/// The format with DXGI's number `n`.
pub fn from_number(n: u16) -> Format {
    const LIST: &[Format] = &[
        Rgba32Float, Rgba32Uint, Rgba32Sint, Rgb32Float, Rgb32Uint, Rgb32Sint, Rgba16Float, Rgba16Unorm, Rgba16Uint,
        Rgba16Snorm, Rgba16Sint, Rg32Float, Rg32Uint, Rg32Sint, D32FloatS8, R32FloatX8, X32G8Uint, Rgb10a2Unorm,
        Rgb10a2Uint, R11g11b10Float, Rgba8Unorm, Rgba8Srgb, Rgba8Uint, Rgba8Snorm, Rgba8Sint, Rg16Float, Rg16Unorm,
        Rg16Uint, Rg16Snorm, Rg16Sint, D32Float, R32Float, R32Uint, R32Sint, D24UnormS8, R24UnormX8, X24G8Uint,
        Rg8Unorm, Rg8Uint, Rg8Snorm, Rg8Sint, R16Float, D16Unorm, R16Unorm, R16Uint, R16Snorm, R16Sint, R8Unorm,
        R8Uint, R8Snorm, R8Sint, A8Unorm, Rgb9e5, Bc1Unorm, Bc1Srgb, Bc2Unorm, Bc2Srgb, Bc3Unorm, Bc3Srgb, Bc4Unorm,
        Bc4Snorm, Bc5Unorm, Bc5Snorm, B5g6r5Unorm, B5g5r5a1Unorm, Bgra8Unorm, Bgrx8Unorm, Bgra8Srgb, Bgrx8Srgb,
        Bc6hUf16, Bc6hSf16, Bc7Unorm, Bc7Srgb, Bgra4Unorm,
    ];
    const TABLE: [Format; 116] = {
        let mut table = [Unknown; 116];
        let mut i = 0;
        while i < LIST.len() {
            table[LIST[i] as usize] = LIST[i];
            i += 1;
        }
        table
    };
    TABLE.get(n as usize).copied().unwrap_or(Unknown)
}

const ONE: u32 = 0x3f80_0000; // 1.0

/// `N` little-endian numbers of `SIZE` bytes, 0 for the channels after them.
#[inline(always)]
fn parts<const N: usize, const SIZE: usize>(texel: &[u8]) -> [u32; 4] {
    let mut out = [0; 4];
    for (channel, part) in out.iter_mut().zip(texel[..N * SIZE].as_chunks::<SIZE>().0) {
        let mut word = [0; 4];
        word[..SIZE].copy_from_slice(part);
        *channel = u32::from_le_bytes(word);
    }
    out
}

/// The first `N` channels through `f`, zeros, and `one` where alpha is not
/// among them.
#[inline(always)]
fn fill<const N: usize>(v: [u32; 4], one: u32, f: impl Fn(u32) -> u32) -> [u32; 4] {
    core::array::from_fn(|i| if i < N { f(v[i]) } else if i == 3 { one } else { 0 })
}

/// A texel as a shader sees it: the bits of `f32`s, or integers. Channels the
/// format lacks are 0, alpha 1. sRGB comes out linear. The two formats with
/// depth and stencil give `[depth, stencil, 0, 1.0]`. A block's texels come
/// from [`block`](crate::block); here they are 0.
///
/// # Panics
/// If `texel` is shorter than [`bytes`].
#[inline]
pub fn load(format: Format, texel: &[u8]) -> [u32; 4] {
    match format {
        Rgba32Float | Rgba32Uint | Rgba32Sint => parts::<4, 4>(texel),
        Rgb32Float => fill::<3>(parts::<3, 4>(texel), ONE, |v| v),
        Rgb32Uint | Rgb32Sint => fill::<3>(parts::<3, 4>(texel), 1, |v| v),
        Rgba16Float => parts::<4, 2>(texel).map(half),
        Rgba16Unorm => parts::<4, 2>(texel).map(|v| unorm(v, 65535)),
        Rgba16Uint => parts::<4, 2>(texel),
        Rgba16Snorm => parts::<4, 2>(texel).map(|v| snorm(v as i16 as i32, 32767)),
        Rgba16Sint => parts::<4, 2>(texel).map(|v| v as i16 as u32),
        Rg32Float => fill::<2>(parts::<2, 4>(texel), ONE, |v| v),
        Rg32Uint | Rg32Sint => fill::<2>(parts::<2, 4>(texel), 1, |v| v),
        D32FloatS8 => {
            let v = parts::<2, 4>(texel);
            [v[0], v[1] & 0xff, 0, ONE]
        }
        X32G8Uint => [0, texel[4] as u32, 0, 1],
        R32FloatX8 | D32Float | R32Float => fill::<1>(parts::<1, 4>(texel), ONE, |v| v),
        R32Uint | R32Sint => fill::<1>(parts::<1, 4>(texel), 1, |v| v),
        Rgb10a2Unorm => {
            let v = parts::<1, 4>(texel)[0];
            [unorm(v & 1023, 1023), unorm(v >> 10 & 1023, 1023), unorm(v >> 20 & 1023, 1023), unorm(v >> 30, 3)]
        }
        Rgb10a2Uint => {
            let v = parts::<1, 4>(texel)[0];
            [v & 1023, v >> 10 & 1023, v >> 20 & 1023, v >> 30]
        }
        R11g11b10Float => {
            let v = parts::<1, 4>(texel)[0];
            [small(v & 2047, 6), small(v >> 11 & 2047, 6), small(v >> 22, 5), ONE]
        }
        Rgb9e5 => {
            let [r, g, b] = shared(parts::<1, 4>(texel)[0]);
            [r, g, b, ONE]
        }
        Rgba8Unorm => parts::<4, 1>(texel).map(|v| unorm(v, 255)),
        Rgba8Srgb => linear(parts::<4, 1>(texel)),
        Rgba8Uint => parts::<4, 1>(texel),
        Rgba8Snorm => parts::<4, 1>(texel).map(|v| snorm(v as i8 as i32, 127)),
        Rgba8Sint => parts::<4, 1>(texel).map(|v| v as i8 as u32),
        Bgra8Unorm => swap(parts::<4, 1>(texel).map(|v| unorm(v, 255))),
        Bgrx8Unorm => swap(fill::<3>(parts::<4, 1>(texel), ONE, |v| unorm(v, 255))),
        Bgra8Srgb => swap(linear(parts::<4, 1>(texel))),
        Bgrx8Srgb => {
            let [b, g, r, _] = linear(parts::<4, 1>(texel));
            [r, g, b, ONE]
        }
        Rg16Float => fill::<2>(parts::<2, 2>(texel), ONE, half),
        Rg16Unorm => fill::<2>(parts::<2, 2>(texel), ONE, |v| unorm(v, 65535)),
        Rg16Uint => fill::<2>(parts::<2, 2>(texel), 1, |v| v),
        Rg16Snorm => fill::<2>(parts::<2, 2>(texel), ONE, |v| snorm(v as i16 as i32, 32767)),
        Rg16Sint => fill::<2>(parts::<2, 2>(texel), 1, |v| v as i16 as u32),
        D24UnormS8 => {
            let v = parts::<1, 4>(texel)[0];
            [unorm(v & 0xff_ffff, 0xff_ffff), v >> 24, 0, ONE]
        }
        R24UnormX8 => fill::<1>(parts::<1, 4>(texel), ONE, |v| unorm(v & 0xff_ffff, 0xff_ffff)),
        X24G8Uint => [0, texel[3] as u32, 0, 1],
        Rg8Unorm => fill::<2>(parts::<2, 1>(texel), ONE, |v| unorm(v, 255)),
        Rg8Uint => fill::<2>(parts::<2, 1>(texel), 1, |v| v),
        Rg8Snorm => fill::<2>(parts::<2, 1>(texel), ONE, |v| snorm(v as i8 as i32, 127)),
        Rg8Sint => fill::<2>(parts::<2, 1>(texel), 1, |v| v as i8 as u32),
        R16Float => fill::<1>(parts::<1, 2>(texel), ONE, half),
        D16Unorm | R16Unorm => fill::<1>(parts::<1, 2>(texel), ONE, |v| unorm(v, 65535)),
        R16Uint => fill::<1>(parts::<1, 2>(texel), 1, |v| v),
        R16Snorm => fill::<1>(parts::<1, 2>(texel), ONE, |v| snorm(v as i16 as i32, 32767)),
        R16Sint => fill::<1>(parts::<1, 2>(texel), 1, |v| v as i16 as u32),
        R8Unorm => fill::<1>(parts::<1, 1>(texel), ONE, |v| unorm(v, 255)),
        R8Uint => fill::<1>(parts::<1, 1>(texel), 1, |v| v),
        R8Snorm => fill::<1>(parts::<1, 1>(texel), ONE, |v| snorm(v as i8 as i32, 127)),
        R8Sint => fill::<1>(parts::<1, 1>(texel), 1, |v| v as i8 as u32),
        A8Unorm => [0, 0, 0, unorm(texel[0] as u32, 255)],
        B5g6r5Unorm => {
            let v = parts::<1, 2>(texel)[0];
            [unorm(v >> 11, 31), unorm(v >> 5 & 63, 63), unorm(v & 31, 31), ONE]
        }
        B5g5r5a1Unorm => {
            let v = parts::<1, 2>(texel)[0];
            [unorm(v >> 10 & 31, 31), unorm(v >> 5 & 31, 31), unorm(v & 31, 31), if v >> 15 != 0 { ONE } else { 0 }]
        }
        Bgra4Unorm => {
            let v = parts::<1, 2>(texel)[0];
            [unorm(v >> 8 & 15, 15), unorm(v >> 4 & 15, 15), unorm(v & 15, 15), unorm(v >> 12, 15)]
        }
        Unknown | Bc1Unorm | Bc1Srgb | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc4Unorm | Bc4Snorm | Bc5Unorm
        | Bc5Snorm | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => [0; 4],
    }
}

/// Bytes in sRGB: colours to linear, alpha as it is.
#[inline]
pub(crate) fn linear(v: [u32; 4]) -> [u32; 4] {
    let c = |i: usize| srgb::TO_LINEAR[v[i] as usize & 255];
    [c(0), c(1), c(2), unorm(v[3], 255)]
}

#[inline]
fn swap([b, g, r, a]: [u32; 4]) -> [u32; 4] {
    [r, g, b, a]
}

/// A linear value's code in sRGB.
#[inline]
fn to_srgb(bits: u32) -> u32 {
    let x = f32::from_bits(bits);
    // Positive floats are in the order of their bits.
    if x > 0.0 { srgb::STEPS.partition_point(|&least| least <= bits) as u32 } else { 0 }
}

#[inline(always)]
fn put<const N: usize, const SIZE: usize>(texel: &mut [u8], v: [u32; 4], f: impl Fn(u32) -> u32) {
    for (part, v) in texel[..N * SIZE].as_chunks_mut::<SIZE>().0.iter_mut().zip(v) {
        part.copy_from_slice(&f(v).to_le_bytes()[..SIZE]);
    }
}

/// Signed integers that do not fit become the nearest that does.
#[inline]
fn clamp_signed(v: u32, most: i32) -> u32 {
    (v as i32).clamp(-most - 1, most) as u32
}

/// Writes what a shader gave: the bits of `f32`s, or integers. Values that do
/// not fit become the nearest that does; halves and smaller floats are
/// rounded towards zero. sRGB takes linear values. The two formats with depth
/// and stencil take `[depth, stencil, ..]`; those that name one of the two
/// leave the other alone. Blocks are not written.
///
/// # Panics
/// If `texel` is shorter than [`bytes`].
#[inline]
pub fn store(format: Format, value: [u32; 4], texel: &mut [u8]) {
    let [r, g, b, a] = value;
    match format {
        Rgba32Float | Rgba32Uint | Rgba32Sint => put::<4, 4>(texel, value, |v| v),
        Rgb32Float | Rgb32Uint | Rgb32Sint => put::<3, 4>(texel, value, |v| v),
        Rg32Float | Rg32Uint | Rg32Sint => put::<2, 4>(texel, value, |v| v),
        R32Float | R32Uint | R32Sint => put::<1, 4>(texel, value, |v| v),
        Rgba16Float => put::<4, 2>(texel, value, to_half),
        Rg16Float => put::<2, 2>(texel, value, to_half),
        R16Float => put::<1, 2>(texel, value, to_half),
        Rgba16Unorm => put::<4, 2>(texel, value, |v| to_unorm(v, 65535)),
        Rg16Unorm => put::<2, 2>(texel, value, |v| to_unorm(v, 65535)),
        R16Unorm | D16Unorm => put::<1, 2>(texel, value, |v| to_unorm(v, 65535)),
        Rgba16Snorm => put::<4, 2>(texel, value, |v| to_snorm(v, 32767) as u32),
        Rg16Snorm => put::<2, 2>(texel, value, |v| to_snorm(v, 32767) as u32),
        R16Snorm => put::<1, 2>(texel, value, |v| to_snorm(v, 32767) as u32),
        Rgba16Uint => put::<4, 2>(texel, value, |v| v.min(65535)),
        Rg16Uint => put::<2, 2>(texel, value, |v| v.min(65535)),
        R16Uint => put::<1, 2>(texel, value, |v| v.min(65535)),
        Rgba16Sint => put::<4, 2>(texel, value, |v| clamp_signed(v, 32767)),
        Rg16Sint => put::<2, 2>(texel, value, |v| clamp_signed(v, 32767)),
        R16Sint => put::<1, 2>(texel, value, |v| clamp_signed(v, 32767)),
        Rgba8Unorm => put::<4, 1>(texel, value, |v| to_unorm(v, 255)),
        Rg8Unorm => put::<2, 1>(texel, value, |v| to_unorm(v, 255)),
        R8Unorm => put::<1, 1>(texel, value, |v| to_unorm(v, 255)),
        A8Unorm => texel[0] = to_unorm(a, 255) as u8,
        Bgra8Unorm => put::<4, 1>(texel, [b, g, r, a], |v| to_unorm(v, 255)),
        Bgrx8Unorm => put::<4, 1>(texel, [b, g, r, 0], |v| to_unorm(v, 255)),
        Rgba8Srgb => put::<4, 1>(texel, [to_srgb(r), to_srgb(g), to_srgb(b), to_unorm(a, 255)], |v| v),
        Bgra8Srgb => put::<4, 1>(texel, [to_srgb(b), to_srgb(g), to_srgb(r), to_unorm(a, 255)], |v| v),
        Bgrx8Srgb => put::<4, 1>(texel, [to_srgb(b), to_srgb(g), to_srgb(r), 0], |v| v),
        Rgba8Snorm => put::<4, 1>(texel, value, |v| to_snorm(v, 127) as u32),
        Rg8Snorm => put::<2, 1>(texel, value, |v| to_snorm(v, 127) as u32),
        R8Snorm => put::<1, 1>(texel, value, |v| to_snorm(v, 127) as u32),
        Rgba8Uint => put::<4, 1>(texel, value, |v| v.min(255)),
        Rg8Uint => put::<2, 1>(texel, value, |v| v.min(255)),
        R8Uint => put::<1, 1>(texel, value, |v| v.min(255)),
        Rgba8Sint => put::<4, 1>(texel, value, |v| clamp_signed(v, 127)),
        Rg8Sint => put::<2, 1>(texel, value, |v| clamp_signed(v, 127)),
        R8Sint => put::<1, 1>(texel, value, |v| clamp_signed(v, 127)),
        Rgb10a2Unorm => {
            let v = to_unorm(r, 1023) | to_unorm(g, 1023) << 10 | to_unorm(b, 1023) << 20 | to_unorm(a, 3) << 30;
            texel[..4].copy_from_slice(&v.to_le_bytes());
        }
        Rgb10a2Uint => {
            let v = r.min(1023) | g.min(1023) << 10 | b.min(1023) << 20 | a.min(3) << 30;
            texel[..4].copy_from_slice(&v.to_le_bytes());
        }
        R11g11b10Float => {
            let v = to_small(r, 6) | to_small(g, 6) << 11 | to_small(b, 5) << 22;
            texel[..4].copy_from_slice(&v.to_le_bytes());
        }
        Rgb9e5 => texel[..4].copy_from_slice(&to_shared([r, g, b]).to_le_bytes()),
        D32Float | R32FloatX8 => put::<1, 4>(texel, value, depth),
        D32FloatS8 => {
            put::<1, 4>(texel, value, depth);
            texel[4..8].copy_from_slice(&[g as u8, 0, 0, 0]);
        }
        X32G8Uint => texel[4] = g as u8,
        D24UnormS8 => {
            let v = to_unorm(r, 0xff_ffff) | g << 24;
            texel[..4].copy_from_slice(&v.to_le_bytes());
        }
        R24UnormX8 => texel[..3].copy_from_slice(&to_unorm(r, 0xff_ffff).to_le_bytes()[..3]),
        X24G8Uint => texel[3] = g as u8,
        B5g6r5Unorm => {
            let v = to_unorm(r, 31) << 11 | to_unorm(g, 63) << 5 | to_unorm(b, 31);
            texel[..2].copy_from_slice(&(v as u16).to_le_bytes());
        }
        B5g5r5a1Unorm => {
            let v = to_unorm(a, 1) << 15 | to_unorm(r, 31) << 10 | to_unorm(g, 31) << 5 | to_unorm(b, 31);
            texel[..2].copy_from_slice(&(v as u16).to_le_bytes());
        }
        Bgra4Unorm => {
            let v = to_unorm(a, 15) << 12 | to_unorm(r, 15) << 8 | to_unorm(g, 15) << 4 | to_unorm(b, 15);
            texel[..2].copy_from_slice(&(v as u16).to_le_bytes());
        }
        Unknown | Bc1Unorm | Bc1Srgb | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc4Unorm | Bc4Snorm | Bc5Unorm
        | Bc5Snorm | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => {}
    }
}

/// Writes the lowest bits of each channel's number as they are, whatever they
/// mean in the format. Only for formats that shaders can write; the others are
/// left alone.
///
/// # Panics
/// If `texel` is shorter than [`bytes`].
pub fn store_bits(format: Format, value: [u32; 4], texel: &mut [u8]) {
    // Bits of the channels red, green, blue and alpha, and which of them comes
    // first in memory.
    const RGBA: [usize; 4] = [0, 1, 2, 3];
    const BGRA: [usize; 4] = [2, 1, 0, 3];
    let (widths, order) = match format {
        Rgba32Float | Rgba32Uint | Rgba32Sint => ([32; 4], RGBA),
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint => ([16; 4], RGBA),
        Rg32Float | Rg32Uint | Rg32Sint => ([32, 32, 0, 0], RGBA),
        Rgb10a2Unorm | Rgb10a2Uint => ([10, 10, 10, 2], RGBA),
        R11g11b10Float => ([11, 11, 10, 0], RGBA),
        Rgba8Unorm | Rgba8Uint | Rgba8Snorm | Rgba8Sint => ([8; 4], RGBA),
        Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint => ([16, 16, 0, 0], RGBA),
        R32Float | R32Uint | R32Sint => ([32, 0, 0, 0], RGBA),
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint => ([8, 8, 0, 0], RGBA),
        R16Float | R16Unorm | R16Uint | R16Snorm | R16Sint => ([16, 0, 0, 0], RGBA),
        R8Unorm | R8Uint | R8Snorm | R8Sint => ([8, 0, 0, 0], RGBA),
        A8Unorm => ([0, 0, 0, 8], RGBA),
        B5g6r5Unorm => ([5, 6, 5, 0], BGRA),
        B5g5r5a1Unorm => ([5, 5, 5, 1], BGRA),
        Bgra8Unorm | Bgrx8Unorm => ([8; 4], BGRA),
        Bgra4Unorm => ([4; 4], BGRA),
        _ => return,
    };
    let (mut all, mut at) = (0_u128, 0);
    for channel in order {
        let width: u32 = widths[channel];
        let v = if format == Bgrx8Unorm && channel == 3 { 0 } else { value[channel] };
        all |= u128::from(v & ((1_u64 << width) - 1) as u32) << at;
        at += width;
    }
    let count = bytes(format) as usize;
    texel[..count].copy_from_slice(&all.to_le_bytes()[..count]);
}

/// Depth lies between 0 and 1 and has no denormals. NaN is 0.
#[inline]
fn depth(bits: u32) -> u32 {
    let x = f32::from_bits(bits);
    if x >= f32::MIN_POSITIVE { if x < 1.0 { bits } else { ONE } } else { 0 }
}
