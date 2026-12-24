//! RENDER_SURFACE_STATE, and where an element of a surface lies.

use super::format::format;
use opos_gputypes::{Error, Format};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    D1,
    D2,
    D3,
    Cube,
    Buffer,
    Null,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile {
    Linear,
    X,
    Y,
    W,
}

/// How the stencil buffer lies. The manual says both: W in volume 5 (pages 80,
/// 91 and 105), Y in the buffer's own packet (volume 2d, page 106). Y, because
/// a surface state has no number for W (2d:787), so that nothing could read
/// such a stencil. Not measured; [`Tile::W`] here is all it takes to change it.
pub const STENCIL: Tile = Tile::Y;

/// How the samples of a pixel lie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Samples {
    Slices,      // each a slice of its own
    Interleaved, // beside each other, as depth and stencil have them
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Surface {
    pub kind: Kind,
    pub array: bool,
    pub format: Format,
    pub tile: Tile,
    pub base: u64,
    /// Of the first mip, in texels; a buffer's number of entries in the width.
    pub size: [u32; 3],
    /// Bytes from row to row; from element to element in a buffer.
    pub pitch: u32,
    /// Rows of elements from slice to slice, or elements of a line.
    pub slice: u32,
    /// What mips begin on, in elements.
    pub align: [u32; 2],
    /// Texels from the base to the surface's corner.
    pub corner: [u32; 2],
    pub samples: u32,
    pub storage: Samples,
    pub first_layer: u32,
    pub layers: u32,
    /// Layers or depths a target or a data port reaches.
    pub extent: u32,
    pub first_mip: u32,
    /// How many mips a sampler sees less one, or the target's mip.
    pub mip: u32,
    /// Where each channel comes from: 0 to 3 a channel, 4 zero, 5 one.
    pub swizzle: [u8; 4],
}

const NULL: Surface = Surface {
    kind: Kind::Null,
    array: false,
    format: Format::Unknown,
    tile: Tile::Linear,
    base: 0,
    size: [1; 3],
    pitch: 0,
    slice: 0,
    align: [1; 2],
    corner: [0; 2],
    samples: 1,
    storage: Samples::Slices,
    first_layer: 0,
    layers: 1,
    extent: 1,
    first_mip: 0,
    mip: 0,
    swizzle: [0, 1, 2, 3],
};

/// Bits `low` to `high` of a word.
pub fn bits(word: u32, high: u32, low: u32) -> u32 {
    word >> low & (u32::MAX >> (31 - (high - low)))
}

/// 4, 8 or 16 elements.
fn alignment(code: u32) -> Result<u32, Error> {
    if code == 0 { Err(Error::Invalid("a surface's alignment is reserved")) } else { Ok(2 << code) }
}

/// Rows from slice to slice: the field has bits 16 to 2 of them. That it is
/// one less, as RENDER_SURFACE_STATE says beside the same format, contradicts
/// the depth buffer's, whose texture a sampler reads too.
fn slice(word: u32) -> u32 {
    bits(word, 14, 0) * 4
}

/// A mip's side.
pub fn extent(side: u32, mip: u32) -> u32 {
    side.checked_shr(mip).unwrap_or(0).max(1)
}

impl Surface {
    /// Rows of pixels without layers, mips or an end: what a copy sees.
    pub fn plain(base: u64, pitch: u32, tile: Tile, format: Format) -> Surface {
        Surface { kind: Kind::D2, format, tile, base, pitch, ..NULL }
    }

    pub fn parse(w: &[u32; 16]) -> Result<Surface, Error> {
        let size = [bits(w[2], 13, 0) + 1, bits(w[2], 29, 16) + 1, bits(w[3], 31, 21) + 1];
        let kind = match w[0] >> 29 {
            0 => Kind::D1,
            1 => Kind::D2,
            2 => Kind::D3,
            3 => Kind::Cube,
            4 => Kind::Buffer,
            7 => return Ok(Surface { size, mip: bits(w[5], 3, 0), first_layer: bits(w[4], 28, 18), extent: bits(w[4], 17, 7) + 1, ..NULL }),
            _ => return Err(Error::Invalid("a surface of a reserved type")),
        };
        let select = |high| match bits(w[7], high, high - 2) {
            code @ 0..=1 => Ok(4 + code as u8),
            code @ 4..=7 => Ok(code as u8 - 4),
            _ => Err(Error::Invalid("a surface's channel is reserved")),
        };
        let base = u64::from(w[8]) | u64::from(w[9]) << 32;
        let mut surface = Surface {
            kind,
            array: bits(w[0], 28, 28) == 1,
            format: format(bits(w[0], 26, 18))?,
            base,
            size,
            pitch: bits(w[3], 17, 0) + 1,
            swizzle: [select(27)?, select(24)?, select(21)?, select(18)?],
            ..NULL
        };
        // Compression lies beside the surface or in the tables: not simulated.
        if bits(w[6], 2, 0) != 0 || bits(w[7], 30, 30) == 1 {
            return Err(Error::Unsupported);
        }
        if kind == Kind::Buffer {
            if bits(w[0], 13, 12) != 0 {
                return Err(Error::Invalid("a tiled buffer"));
            }
            let entries = bits(w[2], 6, 0) | bits(w[2], 29, 16) << 7 | bits(w[3], 31, 21) << 21;
            surface.size = [entries.wrapping_add(1), 1, 1];
            return Ok(surface);
        }
        // Lines skipped, corner texels, turned targets, standard tiles, a mip that is not there yet, YUV.
        let rare = bits(w[0], 11, 10) | bits(w[1], 18, 18) | bits(w[4], 30, 29) | bits(w[5], 19, 18) | bits(w[7], 11, 0) | bits(w[1], 23, 19);
        if rare != 0 {
            return Err(Error::Unsupported);
        }
        if bits(w[1], 31, 31) == 0 {
            return Err(Error::Invalid("a surface without its bit 31 of the second word"));
        }
        if kind == Kind::Cube && bits(w[0], 5, 0) != 63 {
            return Err(Error::Invalid("a cube without all its faces"));
        }
        surface.tile = match bits(w[0], 13, 12) {
            0 => Tile::Linear,
            2 => Tile::X,
            3 => Tile::Y,
            _ => return Err(Error::Invalid("a surface of a reserved tiling")),
        };
        if surface.tile != Tile::Linear && base % 4096 != 0 {
            return Err(Error::Invalid("a tiled surface that starts inside a page"));
        }
        if kind == Kind::D1 && surface.tile != Tile::Linear {
            return Err(Error::Invalid("a tiled line"));
        }
        surface.align = match kind {
            Kind::D1 => [64, 1], // whatever the state says
            _ => [alignment(bits(w[0], 15, 14))?, alignment(bits(w[0], 17, 16))?],
        };
        surface.slice = slice(w[1]);
        surface.corner = [bits(w[5], 31, 25) * 4, bits(w[5], 23, 21) * 4];
        surface.samples = 1 << bits(w[4], 5, 3);
        if surface.samples > 1 && (kind != Kind::D2 || surface.tile != Tile::Y || bits(w[5], 3, 0) != 0) || surface.samples > 16 {
            return Err(Error::Invalid("samples in a surface that cannot have them"));
        }
        surface.storage = if bits(w[4], 6, 6) == 1 { Samples::Interleaved } else { Samples::Slices };
        surface.first_layer = bits(w[4], 28, 18);
        surface.extent = bits(w[4], 17, 7) + 1;
        surface.first_mip = bits(w[5], 7, 4);
        surface.mip = bits(w[5], 3, 0);
        surface.layers = match kind {
            Kind::D3 => 1,
            Kind::Cube => 6 * size[2],
            _ => size[2],
        };
        if !matches!(kind, Kind::D3) {
            surface.size[2] = 1;
            if !surface.array && size[2] != 1 {
                return Err(Error::Invalid("layers of a surface that is no array"));
            }
        }
        Ok(surface)
    }

    /// 3DSTATE_DEPTH_BUFFER without its first word, or 3DSTATE_STENCIL_BUFFER;
    /// and whether it may be written. `samples` are the pipeline's.
    pub fn depth(w: &[u32; 7], stencil: bool, samples: u32) -> Result<(Surface, bool), Error> {
        let write = bits(w[0], 28, 28) == 1;
        let kind = match w[0] >> 29 {
            1 => Kind::D2,
            3 => Kind::Cube,
            7 => return Ok((NULL, false)),
            _ => return Err(Error::Invalid("a depth buffer of a reserved type")),
        };
        // Corner texels, a surface beside this one, compression, standard tiles.
        let rare = if stencil { bits(w[0], 25, 23) } else { bits(w[0], 23, 21) | bits(w[0], 19, 19) };
        if rare | bits(w[5], 31, 30) != 0 {
            return Err(Error::Unsupported);
        }
        let format = match bits(w[0], 26, 24) {
            _ if stencil => Format::R8Uint,
            1 => Format::D32Float,
            3 => Format::R24UnormX8,
            5 => Format::D16Unorm,
            _ => return Err(Error::Invalid("a depth buffer of a reserved format")),
        };
        let base = u64::from(w[1]) | u64::from(w[2]) << 32;
        let pitch = bits(w[0], if stencil { 16 } else { 17 }, 0) + 1;
        if base % 4096 != 0 || pitch % 128 != 0 {
            return Err(Error::Invalid("a depth buffer that is no row of tiles"));
        }
        let align = match format {
            Format::R8Uint => [16, 8],
            Format::D16Unorm if matches!(samples, 2 | 8) => [16, 4],
            Format::D16Unorm => [8, 8],
            _ => [8, 4],
        };
        let surface = Surface {
            kind,
            array: true,
            format,
            tile: if stencil { STENCIL } else { Tile::Y },
            base,
            size: [bits(w[3], 14, 1) + 1, bits(w[3], 30, 17) + 1, 1],
            pitch,
            slice: slice(w[6]),
            align,
            samples,
            storage: Samples::Interleaved,
            first_layer: bits(w[4], 18, 8),
            layers: if kind == Kind::Cube { 6 } else { bits(w[4], 30, 20) + 1 },
            extent: bits(w[6], 31, 21) + 1,
            mip: bits(w[6], 19, 16),
            ..NULL
        };
        Ok((surface, write))
    }

    /// Bytes of an element: a texel or a block of them.
    pub fn bytes(&self) -> u32 {
        opos_texture::bytes(self.format).max(1)
    }

    /// Size of a mip in elements.
    fn mip_size(&self, mip: u32) -> [u32; 2] {
        let side = opos_texture::blocks(self.format);
        let [mut w, mut h] = [extent(self.size[0], mip), extent(self.size[1], mip)];
        if self.storage == Samples::Interleaved {
            // Whole squares of 2x2 pixels, their samples beside each other.
            let [x, y] = match self.samples {
                1 => [0, 0],
                2 => [4, 0],
                4 => [4, 4],
                8 => [8, 4],
                _ => [8, 8],
            };
            w = if x == 0 { w } else { w.div_ceil(2) * x };
            h = if y == 0 { h } else { h.div_ceil(2) * y };
        }
        [w.div_ceil(side), h.div_ceil(side)]
    }

    /// Where a mip starts, in elements: the second below the first, the others
    /// below each other to its right.
    fn mip_place(&self, mip: u32) -> [u32; 2] {
        let whole = |mip| {
            let [w, h] = self.mip_size(mip);
            [w.next_multiple_of(self.align[0]), h.next_multiple_of(self.align[1])]
        };
        if self.kind == Kind::D1 {
            return [(0..mip).map(|m| whole(m)[0]).sum(), 0];
        }
        match mip {
            0 => [0, 0],
            1 => [0, whole(0)[1]],
            _ => [whole(1)[0], whole(0)[1] + (2..mip).map(|m| whole(m)[1]).sum::<u32>()],
        }
    }

    /// The address of an element: `at` in elements inside the mip, `slice` a
    /// layer of the whole surface or a depth.
    pub fn address(&self, [x, y]: [u32; 2], slice: u32, mip: u32, sample: u32) -> u64 {
        if self.kind == Kind::Buffer {
            return self.base + u64::from(x) * u64::from(self.pitch);
        }
        let (mut x, mut y, mut slice) = (x, y, slice);
        if self.samples > 1 {
            match self.storage {
                Samples::Slices => slice = slice * self.samples + sample,
                Samples::Interleaved => {
                    let s = |bit: u32| sample >> bit & 1;
                    [x, y] = match self.samples {
                        2 | 4 => [x / 2 * 4 + s(0) * 2 + x % 2, if self.samples == 2 { y } else { y / 2 * 4 + s(1) * 2 + y % 2 }],
                        8 => [x / 2 * 8 + s(2) * 4 + s(0) * 2 + x % 2, y / 2 * 4 + s(1) * 2 + y % 2],
                        _ => [x / 2 * 8 + s(2) * 4 + s(0) * 2 + x % 2, y / 2 * 8 + s(3) * 4 + s(1) * 2 + y % 2],
                    };
                }
            }
        }
        let [left, top] = self.mip_place(mip);
        let (x, y) = (u64::from(x + left + self.corner[0]), u64::from(y + top + self.corner[1]));
        let slice = u64::from(slice) * u64::from(self.slice);
        let bytes = u64::from(self.bytes());
        if self.kind == Kind::D1 {
            return self.base + (slice + x) * bytes;
        }
        self.base + self.tiled(x * bytes, y + slice)
    }

    /// From the byte in a row and the row to bytes from the base.
    fn tiled(&self, u: u64, v: u64) -> u64 {
        let pitch = u64::from(self.pitch);
        // Rows and bytes of a tile, and the tiles in a row of the surface.
        let (tile, inside) = match self.tile {
            Tile::Linear => return v * pitch + u,
            Tile::X => (v / 8 * (pitch / 512) + u / 512, v % 8 * 512 + u % 512),
            Tile::Y => (v / 32 * (pitch / 128) + u / 128, u % 128 / 16 * 512 + v % 32 * 16 + u % 16),
            Tile::W => {
                // Blocks of 8x8 bytes, below each other as in Y; in them the
                // bits of both take turns.
                let turns = (0..3).fold(0, |at, n| at | (u >> n & 1) << (2 * n) | (v >> n & 1) << (2 * n + 1));
                (v / 64 * (pitch / 64) + u / 64, u % 64 / 8 * 512 + v % 64 / 8 * 64 + turns)
            }
        };
        tile * 4096 + inside
    }

    /// How many bytes from this byte of a row lie one after another.
    pub fn run(&self, u: u32) -> u32 {
        match self.tile {
            Tile::Linear => u32::MAX,
            Tile::X => 512 - u % 512,
            Tile::Y => 16 - u % 16,
            Tile::W => 2 - u % 2,
        }
    }
}
