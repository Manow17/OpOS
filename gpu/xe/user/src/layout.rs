//! Where a texture's parts lie (volume 5, "Surface Layout and Tiling").
//!
//! Mip 1 lies below mip 0, all others in a column to the right of mip 1;
//! layers follow each other `qpitch` rows apart. The slices of a volume are
//! layers too, and those of a mip lie as far apart as those of mip 0. A line
//! has its mips one after another in one row.
//!
//! Everything is counted in elements: texels, or blocks of 4x4 of them.
//!
//! * Colour with several samples: each sample is a layer of its own.
//! * Depth and stencil with several: they lie beside each other in cells of
//!   2x2 pixels ([`Plane::sample`]). Stencil is a surface of its own, in tiles
//!   of another kind.

use crate::format;
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gputypes::{Dimension, Error, Format, Layout, MipPlace, TextureDesc, usage};

/// The longest side of a flat texture, and of a volume.
pub const MOST: u32 = 16384;
pub const MOST_3D: u32 = 2048;
/// Bytes a row may have.
const MOST_ROW: u64 = 1 << 18;
/// What tiles begin on, and their size.
pub const TILE: u64 = 4096;

// The manual contradicts itself on these four: to be measured on the chip.

/// Stencil's tiles. Volume 5 says W (5:72, 5:80, 5:105, and byte by byte
/// 5:91); 3DSTATE_STENCIL_BUFFER speaks of "Standard TileY" (2d:106), and
/// surface states have no number for W (2d:787), so that nothing could read
/// such a stencil: Y.
pub const STENCIL: Tile = Tile::Y;
/// What stencil's rows are a multiple of, as a shift: a tile W is 64 bytes
/// wide (5:113), the pitch a multiple of 128 (2d:103).
const STENCIL_ROW: u32 = 7;
/// What mips of blocks begin on, in blocks: four of them, or of their texels.
const BLOCK_ALIGN: [u32; 2] = [4, 4];
/// A distance between layers as states tell it: in fours, and not one less.
pub fn qpitch(rows: u32) -> u32 {
    rows >> 2
}

/// How bytes lie in a page. The numbers are `Layout::tiling`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile {
    Linear = 0,
    /// 128 bytes wide, 32 rows high.
    Y = 1,
    /// Stencil's: 64 bytes wide, 64 rows high.
    W = 2,
}

impl Tile {
    /// Its sides in bytes and rows, as shifts.
    pub fn sides(self) -> [u32; 2] {
        match self {
            Tile::Linear => [6, 0],
            Tile::Y => [7, 5],
            Tile::W => [6, 6],
        }
    }

    /// Which bit of an address in a tile comes from where, from the lowest
    /// on: bits of `u`, the byte in the row, or 8 + bits of `v`, the row.
    pub fn bits(self) -> &'static [u8] {
        const V: u8 = 8;
        match self {
            Tile::Linear => &[],
            Tile::Y => &[0, 1, 2, 3, V, V + 1, V + 2, V + 3, V + 4, 4, 5, 6],
            Tile::W => &[0, V, 1, V + 1, 2, V + 2, V + 3, V + 4, V + 5, 3, 4, 5],
        }
    }
}

/// One plane of a texture: a surface.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plane {
    pub dimension: Dimension,
    pub tile: Tile,
    /// Bytes of an element, and its side in texels.
    pub bytes: u32,
    pub block: u32,
    /// What mips begin on, in elements.
    pub align: [u32; 2],
    /// Texels of mip 0.
    pub size: [u32; 3],
    pub mips: u32,
    pub samples: u32,
    /// The samples lie beside each other; else each has a layer.
    pub cells: bool,
    /// Bytes from row to row.
    pub row: u32,
    /// Rows from layer to layer.
    pub qpitch: u32,
    /// Layers in memory: with those of samples, or a volume's slices.
    pub layers: u32,
}

/// A mip's size on one side.
pub fn mip_size(size: u32, mip: u32) -> u32 {
    size.checked_shr(mip).unwrap_or(0).max(1)
}

impl Plane {
    /// How a plane lies; `place` 1 is stencil. The description was checked.
    pub fn new(d: &TextureDesc, plane: u8) -> Plane {
        let depth = format::depth(d.format).is_some();
        let bytes = format::bytes(d.format, plane);
        let tile = match () {
            () if plane == 1 => STENCIL,
            // Tiles want elements of a power of two; the screen wants rows.
            () if d.usage & usage::SCREEN != 0 || d.dimension == Dimension::D1 || !bytes.is_power_of_two() => Tile::Linear,
            () => Tile::Y,
        };
        let align = match (d.dimension, plane, depth && d.format == Format::D16Unorm) {
            (Dimension::D1, ..) => [64, 1],
            (_, 1, _) => [16, 8],
            (_, _, true) if matches!(d.samples, 2 | 8) => [16, 4],
            (_, _, true) => [8, 8],
            _ if depth => [8, 4],
            _ if opos_texture::blocks(d.format) > 1 => BLOCK_ALIGN,
            _ => [4, 4],
        };
        let volume = d.dimension == Dimension::D3;
        let cells = depth && d.samples > 1;
        let layers = if volume { d.depth } else { d.layers * if cells { 1 } else { d.samples } };
        let mut p = Plane {
            dimension: d.dimension,
            tile,
            bytes,
            block: opos_texture::blocks(d.format),
            align,
            size: [d.width, d.height, d.depth],
            mips: d.mips,
            samples: d.samples,
            cells,
            row: 0,
            qpitch: 0,
            layers,
        };
        let [wide, high] = p.room();
        let [across, down] = tile.sides();
        let across = if plane == 1 { across.max(STENCIL_ROW) } else { across };
        p.row = (wide * bytes).next_multiple_of(1 << across);
        // The slices of a tiled volume are whole tiles.
        p.qpitch = if volume { high.next_multiple_of(align[1].max(1 << down)) } else { high };
        p
    }

    /// A mip's size in elements, all samples of a cell counted, without what
    /// is only there to align the next.
    pub fn elements(&self, mip: u32) -> [u32; 2] {
        let [w, h] = [self.size[0], self.size[1]].map(|s| mip_size(s, mip));
        let [w, h] = match (self.cells, self.samples) {
            (true, 2) => [w.div_ceil(2) * 4, h],
            (true, 4) => [w.div_ceil(2) * 4, h.div_ceil(2) * 4],
            (true, 8) => [w.div_ceil(2) * 8, h.div_ceil(2) * 4],
            _ => [w, h],
        };
        [w, h].map(|s| s.div_ceil(self.block))
    }

    fn aligned(&self, mip: u32) -> [u32; 2] {
        let e = self.elements(mip);
        [0, 1].map(|i| e[i].next_multiple_of(self.align[i]))
    }

    /// Where a mip begins in its layer: element and row.
    pub fn place(&self, mip: u32) -> [u32; 2] {
        if self.dimension == Dimension::D1 {
            return [(0..mip).map(|m| self.aligned(m)[0]).sum(), 0];
        }
        match mip {
            0 => [0, 0],
            1 => [0, self.aligned(0)[1]],
            _ => [self.aligned(1)[0], self.aligned(0)[1] + (2..mip).map(|m| self.aligned(m)[1]).sum::<u32>()],
        }
    }

    /// The elements and rows a layer takes.
    fn room(&self) -> [u32; 2] {
        (0..self.mips).fold([0, 0], |most, mip| {
            let (at, size) = (self.place(mip), self.aligned(mip));
            [0, 1].map(|i| most[i].max(at[i] + size[i]))
        })
    }

    /// Bytes from its start to its end, with what the sampler reads beyond.
    pub fn bytes_all(&self) -> u64 {
        let [_, down] = self.tile.sides();
        let mut rows = u64::from(self.qpitch) * u64::from(self.layers);
        // A cube's lines may be read turned; three channels straddle lines.
        rows += if self.dimension == Dimension::Cube { 2 } else { 0 };
        rows += if self.bytes == 12 { 1 } else { 0 };
        let all = rows.next_multiple_of(1 << down) * u64::from(self.row);
        if self.tile == Tile::Linear && self.dimension != Dimension::D1 && (self.mips > 1 || self.layers > 1 || self.bytes == 12) { all + 64 } else { all }
    }

    /// The layer in memory of a layer (or slice) and a sample.
    pub fn slice(&self, layer: u32, sample: u32) -> u32 {
        if self.samples == 1 || self.cells { layer } else { layer * self.samples + sample }
    }

    /// Where in its layer an element of a mip lies, for depth and stencil with
    /// several samples too.
    pub fn sample(&self, x: u32, y: u32, sample: u32) -> [u32; 2] {
        if !self.cells {
            return [x, y];
        }
        let wide = (x & !1) << 1 | (sample & 1) << 1 | x & 1;
        let high = (y & !1) << 1 | sample & 2 | y & 1;
        match self.samples {
            2 => [wide, y],
            4 => [wide, high],
            _ => [(x & !1) << 2 | sample & 4 | (sample & 1) << 1 | x & 1, high],
        }
    }

    /// Bytes from the surface's start to byte `u` of row `v`.
    pub fn address(&self, u: u64, v: u64) -> u64 {
        let [across, down] = self.tile.sides();
        if self.tile == Tile::Linear {
            return v * u64::from(self.row) + u;
        }
        let tile = (v >> down) * u64::from(self.row >> across) + (u >> across);
        let inside = self.tile.bits().iter().enumerate().fold(0, |at, (to, &from)| {
            let bit = if from < 8 { u >> from } else { v >> (from - 8) };
            at | (bit & 1) << to
        });
        tile * TILE + inside
    }

    /// Bytes from the surface's start to an element of a mip.
    pub fn element(&self, mip: u32, layer: u32, sample: u32, x: u32, y: u32) -> u64 {
        let [x0, y0] = self.place(mip);
        let [x, y] = self.sample(x, y, sample);
        let row = u64::from(self.slice(layer, sample)) * u64::from(self.qpitch) + u64::from(y0 + y);
        self.address(u64::from(x0 + x) * u64::from(self.bytes), row)
    }

    /// The layout as the layer sees it, from `start` on. The place of a mip in
    /// tiles is where it would lie in rows.
    fn told(&self, start: u64) -> Layout {
        let row = self.row;
        let layer = u64::from(self.qpitch) * u64::from(row);
        let mips = (0..self.mips).map(|mip| {
            let [x, y] = self.place(mip);
            MipPlace { offset: start + u64::from(y) * u64::from(row) + u64::from(x * self.bytes), row, slice: layer }
        });
        let layer = if self.dimension == Dimension::D3 { layer * u64::from(self.layers) } else { layer * u64::from(self.slice(1, 0)) };
        Layout { size: self.bytes_all(), align: if self.tile == Tile::Linear { 64 } else { TILE }, tiling: self.tile as u32, layer, mips: mips.collect::<Vec<_>>(), stencil: None }
    }
}

/// Where stencil begins: behind the depth, on a tile.
pub fn stencil_start(d: &TextureDesc) -> u64 {
    Plane::new(d, 0).bytes_all().next_multiple_of(TILE)
}

/// Lays out a texture; the layer checked the description but for our limits.
pub fn layout(d: &TextureDesc) -> Result<Layout, Error> {
    let volume = d.dimension == Dimension::D3;
    let most = if volume { MOST_3D } else { MOST };
    if d.format == Format::Unknown {
        return Err(Error::Invalid("a texture needs a format"));
    }
    // Depth is always in tiles, a line never.
    let odd = d.dimension == Dimension::D1 && format::depth(d.format).is_some();
    if d.width.max(d.height) > most || d.depth.max(d.layers) > 2048 || odd {
        return Err(Error::Unsupported);
    }
    let color = Plane::new(d, 0);
    if u64::from(color.row) > MOST_ROW {
        return Err(Error::Unsupported);
    }
    let mut told = color.told(0);
    if d.usage & usage::SCREEN != 0 {
        told.align = 4096;
    }
    if format::has_stencil(d.format) {
        let start = stencil_start(d);
        let stencil = Plane::new(d, 1).told(start);
        told.size = start + stencil.size;
        told.stencil = Some(Box::new(stencil));
    }
    Ok(told)
}
