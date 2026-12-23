//! Where a texture's parts lie: rows of 64 bytes, a mip's depths one after
//! another, then the next mip, then the next layer. The samples of a pixel
//! lie beside each other, and stencil inside its depth's texel.

use crate::format::{blocks, bytes};
use alloc::vec::Vec;
use opos_gputypes::{Dimension, Error, Format, Layout, MipPlace, TextureDesc, usage};

/// Bytes a row is a multiple of, and what a mip starts on.
pub const ROW: u32 = 64;
/// The longest side of a flat texture, and of one with depth.
pub const MOST: u32 = 16384;
pub const MOST_3D: u32 = 2048;

/// The place of `mip`, whose texture starts at 0 with the size `size`.
/// Computed anew by whoever has only a view.
pub(crate) fn place(format: Format, samples: u32, size: [u32; 3], mip: u32) -> MipPlace {
    let mut offset = 0;
    let mut level = 0;
    loop {
        let [width, height, depth] = extent(size, level);
        let side = blocks(format);
        // At most 16384 texels of 16 bytes and 8 samples, 2 MiB.
        let row = (width.div_ceil(side) * bytes(format) * samples).next_multiple_of(ROW);
        let slice = row as u64 * height.div_ceil(side) as u64;
        if level == mip {
            return MipPlace { offset, row, slice };
        }
        offset += slice * depth as u64;
        level += 1;
    }
}

/// A mip's size in texels.
#[inline]
pub(crate) fn extent(size: [u32; 3], mip: u32) -> [u32; 3] {
    size.map(|side| side.checked_shr(mip).unwrap_or(0).max(1))
}

/// Lays out a texture linearly.
pub fn layout(desc: &TextureDesc) -> Result<Layout, Error> {
    let &TextureDesc { dimension, format, width, height, depth, layers, mips, samples, .. } = desc;
    let most = if dimension == Dimension::D3 { MOST_3D } else { MOST };
    if format == Format::Unknown {
        return Err(Error::Invalid("a texture needs a format"));
    }
    if [width, height, depth].iter().any(|side| !(1..=most).contains(side)) {
        return Err(Error::Invalid("a texture's side is 0 or too long"));
    }
    if !(1..=2048).contains(&layers) {
        return Err(Error::Invalid("a texture's layers are 0 or too many"));
    }
    match dimension {
        Dimension::D1 if height != 1 || depth != 1 => return Err(Error::Invalid("a line has a height")),
        Dimension::D2 if depth != 1 => return Err(Error::Invalid("a flat texture has a depth")),
        Dimension::D3 if layers != 1 => return Err(Error::Invalid("a texture with depth has layers")),
        Dimension::Cube if width != height || depth != 1 || !layers.is_multiple_of(6) => {
            return Err(Error::Invalid("a cube has six square faces"));
        }
        _ => {}
    }
    if mips == 0 || mips > 32 - width.max(height).max(depth).leading_zeros() {
        return Err(Error::Invalid("a texture has no mips or too many"));
    }
    if !matches!(samples, 1 | 2 | 4 | 8) {
        return Err(Error::Invalid("samples are 1, 2, 4 or 8"));
    }
    let blocky = blocks(format) != 1;
    if samples != 1 && (dimension != Dimension::D2 || mips != 1 || blocky) {
        return Err(Error::Invalid("only a flat texture with one mip and no blocks has samples"));
    }
    if blocky && (dimension == Dimension::D1 || !width.is_multiple_of(4) || !height.is_multiple_of(4)) {
        return Err(Error::Invalid("a texture of blocks is whole blocks wide and high"));
    }
    let mut size = 0;
    let places: Vec<MipPlace> = (0..mips)
        .map(|mip| {
            let place = place(format, samples, [width, height, depth], mip);
            size = place.offset + place.slice * extent([width, height, depth], mip)[2] as u64;
            place
        })
        .collect();
    let align = if desc.usage & usage::SCREEN != 0 { 4096 } else { ROW as u64 };
    Ok(Layout { size: size * layers as u64, align, tiling: 0, layer: size, mips: places, stencil: None })
}
