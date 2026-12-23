//! What the layer knows of each format: its size, its family (the formats
//! one texture's memory may be seen as) and what may be done with it.

use opos_gputypes::Format;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Float,
    Unorm,
    Snorm,
    Uint,
    Sint,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Facts {
    /// Bytes of a texel, or of a block of 4x4 of them; of the depth where
    /// there is stencil too.
    pub bytes: u32,
    /// Texels on a side of a block: 1, or 4.
    pub block: u32,
    /// The same number: the same memory may be seen as either.
    pub family: u8,
    pub kind: Kind,
    /// A target of depth.
    pub depth: bool,
    pub stencil: bool,
    /// The input assembler can read it.
    pub vertex: bool,
}

impl Facts {
    /// Bytes of a texel (or block) of one plane.
    pub fn plane_bytes(&self, plane: u8) -> u32 {
        if plane == 1 { 1 } else { self.bytes }
    }

    /// What offsets and rows in a buffer are multiples of: a texel or block,
    /// but a channel where three make a texel.
    pub fn align(&self, plane: u8) -> u32 {
        let bytes = self.plane_bytes(plane);
        if bytes.is_power_of_two() { bytes } else { 4 }
    }
}

/// What a format is; none for `Unknown`.
pub fn facts(format: Format) -> Option<Facts> {
    use Format::*;
    use Kind::*;
    // Size, family (the number of DXGI's typeless format, where it has one).
    let (bytes, family) = match format {
        Unknown => return None,
        Rgba32Float | Rgba32Uint | Rgba32Sint => (16, 1),
        Rgb32Float | Rgb32Uint | Rgb32Sint => (12, 5),
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint => (8, 9),
        Rg32Float | Rg32Uint | Rg32Sint => (8, 15),
        D32FloatS8 | R32FloatX8 | X32G8Uint => (4, 19),
        Rgb10a2Unorm | Rgb10a2Uint => (4, 23),
        R11g11b10Float => (4, 26),
        Rgba8Unorm | Rgba8Srgb | Rgba8Uint | Rgba8Snorm | Rgba8Sint => (4, 27),
        Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint => (4, 33),
        D32Float | R32Float | R32Uint | R32Sint => (4, 39),
        D24UnormS8 | R24UnormX8 | X24G8Uint => (4, 44),
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint => (2, 48),
        R16Float | D16Unorm | R16Unorm | R16Uint | R16Snorm | R16Sint => (2, 53),
        R8Unorm | R8Uint | R8Snorm | R8Sint => (1, 60),
        A8Unorm => (1, 65),
        Rgb9e5 => (4, 67),
        Bc1Unorm | Bc1Srgb => (8, 70),
        Bc2Unorm | Bc2Srgb => (16, 73),
        Bc3Unorm | Bc3Srgb => (16, 76),
        Bc4Unorm | Bc4Snorm => (8, 79),
        Bc5Unorm | Bc5Snorm => (16, 82),
        B5g6r5Unorm => (2, 85),
        B5g5r5a1Unorm => (2, 86),
        Bgra8Unorm | Bgra8Srgb => (4, 90),
        Bgrx8Unorm | Bgrx8Srgb => (4, 92),
        Bc6hUf16 | Bc6hSf16 => (16, 94),
        Bc7Unorm | Bc7Srgb => (16, 97),
        Bgra4Unorm => (2, 115),
    };
    let kind = match format {
        Rgba32Uint | Rgb32Uint | Rgba16Uint | Rg32Uint | X32G8Uint | Rgb10a2Uint | Rgba8Uint | Rg16Uint | R32Uint | X24G8Uint | Rg8Uint | R16Uint | R8Uint => Uint,
        Rgba32Sint | Rgb32Sint | Rgba16Sint | Rg32Sint | Rgba8Sint | Rg16Sint | R32Sint | Rg8Sint | R16Sint | R8Sint => Sint,
        Rgba16Snorm | Rgba8Snorm | Rg16Snorm | Rg8Snorm | R16Snorm | R8Snorm | Bc4Snorm | Bc5Snorm => Snorm,
        Rgba32Float | Rgb32Float | Rgba16Float | Rg32Float | D32FloatS8 | R32FloatX8 | R11g11b10Float | Rg16Float | D32Float | R32Float | R16Float | Rgb9e5 | Bc6hUf16 | Bc6hSf16 => Float,
        _ => Unorm,
    };
    let block = if (70..=84).contains(&family) || (94..=99).contains(&family) { 4 } else { 1 };
    let depth = matches!(format, D32FloatS8 | D32Float | D24UnormS8 | D16Unorm);
    let srgb = matches!(format, Rgba8Srgb | Bgra8Srgb | Bgrx8Srgb);
    let odd = matches!(format, R32FloatX8 | X32G8Uint | R24UnormX8 | X24G8Uint | A8Unorm | Rgb9e5 | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm);
    let stencil = matches!(format, D32FloatS8 | D24UnormS8);
    Some(Facts { bytes, block, family, kind, depth, stencil, vertex: block == 1 && !depth && !srgb && !odd })
}

/// The plane a view of this format reads: 1 for the two of stencil.
pub fn plane_of(format: Format) -> u8 {
    u8::from(matches!(format, Format::X32G8Uint | Format::X24G8Uint))
}

/// Whether a view of `format` may be made of a texture of `texture`.
/// Storage of 32 bits a texel may also be seen as one number of 32 bits.
pub fn sees(texture: Format, format: Format, write: bool) -> bool {
    let (Some(t), Some(f)) = (facts(texture), facts(format)) else { return false };
    let one = matches!(format, Format::R32Float | Format::R32Uint | Format::R32Sint);
    t.family == f.family || write && one && t.block == 1 && t.bytes == 4 && !t.depth
}

/// The size of a mip on one side.
pub fn mip_size(size: u32, mip: u32) -> u32 {
    size.checked_shr(mip).unwrap_or(0).max(1)
}

/// Blocks that cover `texels` on one side.
pub fn blocks(texels: u32, block: u32) -> u32 {
    texels.div_ceil(block)
}
