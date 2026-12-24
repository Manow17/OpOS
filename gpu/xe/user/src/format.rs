//! What Xe-LP does with each format, and its own number for it
//! (volume 2b, "SURFACE_FORMAT"; volume 9's tables of what the sampler, render
//! targets, typed messages and vertex fetch take).

use opos_gputypes::{Format, usage};

/// Bytes seen as nothing in particular.
pub const RAW: u32 = 0x1ff;
/// Stencil is a surface of its own.
pub const STENCIL: Format = Format::R8Uint;

/// The hardware's number.
#[rustfmt::skip]
pub fn number(format: Format) -> u32 {
    use Format::*;
    match format {
        Unknown => 0x1ff, Rgba32Float => 0x000, Rgba32Uint => 0x002, Rgba32Sint => 0x001, Rgb32Float => 0x040, Rgb32Uint => 0x042, Rgb32Sint => 0x041,
        Rgba16Float => 0x084, Rgba16Unorm => 0x080, Rgba16Uint => 0x083, Rgba16Snorm => 0x081, Rgba16Sint => 0x082, Rg32Float => 0x085, Rg32Uint => 0x087,
        Rg32Sint => 0x086, D32FloatS8 => 0x0d8, R32FloatX8 => 0x0d8, X32G8Uint => 0x143, Rgb10a2Unorm => 0x0c2, Rgb10a2Uint => 0x0c4, R11g11b10Float => 0x0d3,
        Rgba8Unorm => 0x0c7, Rgba8Srgb => 0x0c8, Rgba8Uint => 0x0cb, Rgba8Snorm => 0x0c9, Rgba8Sint => 0x0ca, Rg16Float => 0x0d0, Rg16Unorm => 0x0cc, Rg16Uint
        => 0x0cf, Rg16Snorm => 0x0cd, Rg16Sint => 0x0ce, D32Float => 0x0d8, R32Float => 0x0d8, R32Uint => 0x0d7, R32Sint => 0x0d6, D24UnormS8 => 0x0d9,
        R24UnormX8 => 0x0d9, X24G8Uint => 0x143, Rg8Unorm => 0x106, Rg8Uint => 0x109, Rg8Snorm => 0x107, Rg8Sint => 0x108, R16Float => 0x10e, D16Unorm =>
        0x10a, R16Unorm => 0x10a, R16Uint => 0x10d, R16Snorm => 0x10b, R16Sint => 0x10c, R8Unorm => 0x140, R8Uint => 0x143, R8Snorm => 0x141, R8Sint => 0x142,
        A8Unorm => 0x144, Rgb9e5 => 0x0ed, Bc1Unorm => 0x186, Bc1Srgb => 0x18b, Bc2Unorm => 0x187, Bc2Srgb => 0x18c, Bc3Unorm => 0x188, Bc3Srgb => 0x18d,
        Bc4Unorm => 0x189, Bc4Snorm => 0x199, Bc5Unorm => 0x18a, Bc5Snorm => 0x19a, B5g6r5Unorm => 0x100, B5g5r5a1Unorm => 0x102, Bgra8Unorm => 0x0c0,
        Bgrx8Unorm => 0x0e9, Bgra8Srgb => 0x0c1, Bgrx8Srgb => 0x0ea, Bc6hUf16 => 0x1a4, Bc6hSf16 => 0x1a1, Bc7Unorm => 0x1a2, Bc7Srgb => 0x1a3, Bgra4Unorm =>
        0x104,
    }
}

/// Bytes of a texel, or of a block of 4x4 of them, of one plane.
pub fn bytes(format: Format, plane: u8) -> u32 {
    match (plane, format) {
        (1, _) => 1,
        (_, Format::D32FloatS8 | Format::R32FloatX8 | Format::X32G8Uint) => 4,
        _ => opos_texture::bytes(format),
    }
}

/// The number 3DSTATE_DEPTH_BUFFER has for a format of depth.
pub fn depth(format: Format) -> Option<u32> {
    match format {
        Format::D32Float | Format::D32FloatS8 => Some(1),
        Format::D24UnormS8 => Some(3),
        Format::D16Unorm => Some(5),
        _ => None,
    }
}

pub fn has_stencil(format: Format) -> bool {
    matches!(format, Format::D32FloatS8 | Format::D24UnormS8)
}

/// Formats whose numbers are integers: nothing blends or filters them.
pub fn is_integer(format: Format) -> bool {
    matches!(opos_texture::kind(format), opos_texture::Kind::Uint | opos_texture::Kind::Sint)
}

/// `usage` bits the format can have.
pub fn uses(format: Format) -> u32 {
    use Format::*;
    match format {
        Unknown => 0,
        // Sampled through the formats of their colour.
        D32FloatS8 | D32Float | D24UnormS8 | D16Unorm => usage::DEPTH | usage::SAMPLED,
        R32FloatX8 | X32G8Uint | R24UnormX8 | X24G8Uint | Rgb32Float | Rgb32Uint | Rgb32Sint | Rgb9e5 => usage::SAMPLED,
        _ if opos_texture::blocks(format) != 1 => usage::SAMPLED,
        // Not what typed messages write.
        Rgba8Srgb | Bgra8Srgb | Bgrx8Srgb => usage::SAMPLED | usage::TARGET,
        // What windows and the screen show.
        Bgra8Unorm | Bgrx8Unorm | Rgba8Unorm | Rgb10a2Unorm | Rgba16Float => usage::SAMPLED | usage::STORAGE | usage::TARGET | usage::SCREEN,
        _ => usage::SAMPLED | usage::STORAGE | usage::TARGET,
    }
}

/// As what shaders write a format: typed messages know no texels with a part
/// that is nothing (9:617), so that part gets the alpha.
pub fn written(format: Format) -> Format {
    if format == Format::Bgrx8Unorm { Format::Bgra8Unorm } else { format }
}

/// Where red, green, blue and alpha of a shader come from, by the numbers of
/// "Shader Channel Select": what the memory lacks is 0, alpha 1.
pub fn channels(format: Format) -> [u32; 4] {
    use Format::*;
    const ZERO: u32 = 0;
    const ONE: u32 = 1;
    const R: u32 = 4;
    const G: u32 = 5;
    const B: u32 = 6;
    const A: u32 = 7;
    match format {
        // Direct3D has stencil in green; here it is alone.
        X32G8Uint | X24G8Uint => [ZERO, R, ZERO, ONE],
        A8Unorm => [ZERO, ZERO, ZERO, A],
        R32FloatX8 | D32Float | R32Float | R32Uint | R32Sint | D32FloatS8 | D24UnormS8 | R24UnormX8 | R16Float | D16Unorm | R16Unorm | R16Uint | R16Snorm
        | R16Sint | R8Unorm | R8Uint | R8Snorm | R8Sint | Bc4Unorm | Bc4Snorm => [R, ZERO, ZERO, ONE],
        Rg32Float | Rg32Uint | Rg32Sint | Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint | Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint | Bc5Unorm
        | Bc5Snorm => [R, G, ZERO, ONE],
        Rgb32Float | Rgb32Uint | Rgb32Sint | R11g11b10Float | Rgb9e5 | B5g6r5Unorm | Bgrx8Unorm | Bgrx8Srgb | Bc6hUf16 | Bc6hSf16 => [R, G, B, ONE],
        _ => [R, G, B, A],
    }
}
