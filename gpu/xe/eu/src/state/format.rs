//! SURFACE_FORMAT's numbers, and what they are to the software GPU.

use opos_gputypes::{Error, Format};

/// Bytes without a format of their own.
pub const RAW: u32 = 0x1ff;

const FORMATS: &[(u16, Format)] = {
    use Format::*;
    &[
        (0x000, Rgba32Float),
        (0x001, Rgba32Sint),
        (0x002, Rgba32Uint),
        (0x040, Rgb32Float),
        (0x041, Rgb32Sint),
        (0x042, Rgb32Uint),
        (0x080, Rgba16Unorm),
        (0x081, Rgba16Snorm),
        (0x082, Rgba16Sint),
        (0x083, Rgba16Uint),
        (0x084, Rgba16Float),
        (0x085, Rg32Float),
        (0x086, Rg32Sint),
        (0x087, Rg32Uint),
        (0x0c0, Bgra8Unorm),
        (0x0c1, Bgra8Srgb),
        (0x0c2, Rgb10a2Unorm),
        (0x0c4, Rgb10a2Uint),
        (0x0c7, Rgba8Unorm),
        (0x0c8, Rgba8Srgb),
        (0x0c9, Rgba8Snorm),
        (0x0ca, Rgba8Sint),
        (0x0cb, Rgba8Uint),
        (0x0cc, Rg16Unorm),
        (0x0cd, Rg16Snorm),
        (0x0ce, Rg16Sint),
        (0x0cf, Rg16Uint),
        (0x0d0, Rg16Float),
        (0x0d3, R11g11b10Float),
        (0x0d6, R32Sint),
        (0x0d7, R32Uint),
        (0x0d8, R32Float),
        (0x0d9, R24UnormX8),
        (0x0e9, Bgrx8Unorm),
        (0x0ea, Bgrx8Srgb),
        (0x0ed, Rgb9e5),
        (0x100, B5g6r5Unorm),
        (0x102, B5g5r5a1Unorm),
        (0x104, Bgra4Unorm),
        (0x106, Rg8Unorm),
        (0x107, Rg8Snorm),
        (0x108, Rg8Sint),
        (0x109, Rg8Uint),
        (0x10a, R16Unorm),
        (0x10b, R16Snorm),
        (0x10c, R16Sint),
        (0x10d, R16Uint),
        (0x10e, R16Float),
        (0x140, R8Unorm),
        (0x141, R8Snorm),
        (0x142, R8Sint),
        (0x143, R8Uint),
        (0x144, A8Unorm),
        (0x186, Bc1Unorm),
        (0x187, Bc2Unorm),
        (0x188, Bc3Unorm),
        (0x189, Bc4Unorm),
        (0x18a, Bc5Unorm),
        (0x18b, Bc1Srgb),
        (0x18c, Bc2Srgb),
        (0x18d, Bc3Srgb),
        (0x199, Bc4Snorm),
        (0x19a, Bc5Snorm),
        (0x1a1, Bc6hSf16),
        (0x1a2, Bc7Unorm),
        (0x1a3, Bc7Srgb),
        (0x1a4, Bc6hUf16),
    ]
};

/// The format with this number; `Unknown` for bytes without one. What the
/// layer has no name for, nothing of OpOS draws with.
pub fn format(number: u32) -> Result<Format, Error> {
    if number == RAW {
        return Ok(Format::Unknown);
    }
    FORMATS.iter().find(|(n, _)| u32::from(*n) == number).map(|(_, format)| *format).ok_or(Error::Unsupported)
}

/// What a data port gives instead of a format's numbers: a texel's own bits in
/// red, zeros and a one.
pub fn read_raw(format: Format) -> bool {
    use Format::*;
    matches!(format, Bgra8Unorm | Rgb10a2Unorm | R11g11b10Float | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm)
}

/// Whether a data port reads and writes it.
pub fn typed(format: Format) -> (bool, bool) {
    use Format::*;
    match format {
        Rgb10a2Uint | Rgba8Srgb => (false, true),
        Unknown | Rgb32Float | Rgb32Sint | Rgb32Uint | Bgra8Srgb | Bgrx8Srgb | Bgrx8Unorm | R24UnormX8 | Rgb9e5 => (false, false),
        _ if opos_texture::blocks(format) != 1 => (false, false),
        _ => (true, true),
    }
}
