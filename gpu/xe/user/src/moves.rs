//! Copies and fills on the engines that run shaders, cut into pieces that a
//! view can hold: both sides are seen as rows of plain elements, whatever the
//! format and the tiles.

use crate::kit::Shape;
use crate::layout::{Plane, TILE, Tile};
use crate::surface::{MOST_ELEMENTS, start};
use alloc::vec::Vec;
use opos_gputypes::*;

/// Memory as one side of a move sees it.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub tile: Tile,
    /// Where row 0 of slice 0 begins.
    pub base: u64,
    /// The first element, row and slice of the piece; elements in bytes.
    pub first: [u64; 3],
    /// Bytes from row to row, and rows (in tiles) or bytes from slice to slice.
    pub row: u64,
    pub slice: u64,
    /// Samples beside each other, and the one meant.
    pub cells: u32,
    pub sample: u32,
}

/// A piece of a move: `size` elements, rows and slices of `bytes` each.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    /// None: a value.
    pub from: Option<Side>,
    pub to: Side,
    pub bytes: u32,
    pub size: [u64; 3],
    pub mask: u32,
}

/// What a shader finds of a side: the memory its view shows, and its words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seen {
    pub shape: Shape,
    pub address: u64,
    pub size: u64,
    pub words: [u32; 4],
}

impl Side {
    /// A row of bytes.
    pub fn bytes(address: u64) -> Side {
        Side::rows(address, 0, 0)
    }

    pub fn rows(base: u64, row: u64, slice: u64) -> Side {
        Side { tile: Tile::Linear, base, first: [0; 3], row, slice, cells: 1, sample: 0 }
    }

    /// Part of a texture from texel `at` on; `sample` where samples are told
    /// apart, else all that lie beside each other are elements of their own.
    pub fn texture(part: &Part, at: [u32; 3], sample: Option<u32>) -> Side {
        let t = &part.texture;
        let p = Plane::new(&t.desc, part.plane);
        let [x, y] = p.place(part.mip);
        let slice = if p.dimension == Dimension::D3 { at[2] } else { p.slice(part.layer, sample.unwrap_or(0)) };
        let (cells, sample) = if p.cells { sample.map_or((1, 0), |s| (p.samples, s)) } else { (1, 0) };
        let first = [u64::from(x + at[0] / p.block) * u64::from(p.bytes), u64::from(y + at[1] / p.block), u64::from(slice)];
        let row = u64::from(p.row);
        let slice = if p.tile == Tile::Linear { u64::from(p.qpitch) * row } else { u64::from(p.qpitch) };
        Side { tile: p.tile, base: start(t, part.plane), first, row, slice, cells, sample }
    }

    fn moved(mut self, by: [u64; 3], bytes: u32) -> Side {
        self.first[0] += by[0] * u64::from(bytes);
        self.first[1] += by[1];
        self.first[2] += by[2];
        self
    }

    /// The largest element that all of the side's steps are multiples of.
    fn step(&self) -> u64 {
        let all = if self.tile == Tile::Linear { self.base | self.first[0] | self.row | self.slice } else { self.first[0] };
        1 << (all | 16).trailing_zeros()
    }

    /// The part of its memory that `size` elements touch.
    pub fn seen(&self, bytes: u32, size: [u64; 3]) -> Seen {
        let shape = Shape::of(self.tile, self.cells);
        let (each, log) = (u64::from(bytes), bytes.ilog2());
        let [x, y, z] = self.first;
        if self.tile == Tile::Linear {
            let address = self.base + z * self.slice + y * self.row + x;
            let length = (size[2] - 1) * self.slice + (size[1] - 1) * self.row + size[0] * each;
            return Seen { shape, address, size: length, words: [0, (self.row >> log) as u32, (self.slice >> log) as u32, 0] };
        }
        let [across, down] = self.tile.sides();
        // Cells of two rows by two.
        let rows = if self.cells > 2 { size[1].next_multiple_of(2) * 2 } else { size[1] };
        let v = z * self.slice + y;
        let above = v >> down;
        let end = (v + (size[2] - 1) * self.slice + rows).div_ceil(1 << down);
        let line = self.row << down;
        // What lies in tiles begins and ends with one.
        debug_assert!(line.is_multiple_of(TILE));
        Seen { shape, address: self.base + above * line, size: (end - above) * line, words: [(x >> log) as u32, (v - (above << down)) as u32, (self.row >> across) as u32, self.slice as u32] }
    }
}

/// What was written since the engine last waited.
#[derive(Default)]
pub struct Written(Vec<(u64, u64)>);

impl Written {
    /// Ranges kept; with more it is as if they met.
    const MOST: usize = 64;

    /// Adds what a move writes; whether some of it was written already.
    pub fn meets(&mut self, to: &Seen) -> bool {
        let (start, end) = (to.address, to.address + to.size);
        let met = self.0.len() >= Written::MOST || self.0.iter().any(|&(from, until)| from < end && start < until);
        if !met {
            self.0.push((start, end));
        }
        met
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl Piece {
    /// The same so many elements, rows and slices further.
    pub fn moved(mut self, by: [u64; 3]) -> Piece {
        self.from = self.from.map(|s| s.moved(by, self.bytes));
        self.to = self.to.moved(by, self.bytes);
        self
    }

    /// Cuts it until views hold both sides.
    fn cut(self, out: &mut Vec<Piece>) {
        let fits = |s: &Side| s.seen(self.bytes, self.size).size / u64::from(self.bytes) <= MOST_ELEMENTS;
        let axis = if self.size[2] > 1 {
            2
        } else if self.size[1] > 1 {
            1
        } else {
            0
        };
        if self.size[axis] <= 32 || self.from.iter().chain([&self.to]).all(fits) {
            out.push(self);
            return;
        }
        // Whole pairs of rows, for cells; whole threads.
        let half = (self.size[axis] / 2).next_multiple_of(16);
        let mut by = [0; 3];
        by[axis] = half;
        let (mut first, mut rest) = (self, self.moved(by));
        first.size[axis] = half;
        rest.size[axis] -= half;
        first.cut(out);
        rest.cut(out);
    }
}

/// Bytes from one place to another; `None`: a value of four bytes.
pub fn bytes(from: Option<u64>, to: u64, size: u64, out: &mut Vec<Piece>) {
    let piece = |at: u64, size: u64, bytes: u32| Piece {
        from: from.map(|f| Side::bytes(f + at)),
        to: Side::bytes(to + at),
        bytes,
        size: [size / u64::from(bytes), 1, 1],
        mask: u32::MAX,
    };
    let Some(from) = from else {
        return piece(0, size, 4).cut(out);
    };
    // As wide as both lie alike, with single bytes before and behind.
    let wide = 1u64 << ((from ^ to) | 16).trailing_zeros();
    let before = (to.next_multiple_of(wide) - to).min(size);
    let middle = (size - before) / wide * wide;
    for (at, size, bytes) in [(0, before, 1), (before, middle, wide as u32), (before + middle, size - before - middle, 1)] {
        if size != 0 {
            piece(at, size, bytes).cut(out);
        }
    }
}

/// Rows and slices of a plane, `size` texels of it.
fn texels(plane: &Plane, format: Format, from: Side, to: Side, size: [u32; 3], out: &mut Vec<Piece>) {
    let step = from.step().min(to.step()).min(1 << plane.bytes.trailing_zeros()) as u32;
    // Depth of 24 bits has nothing in its highest byte.
    let mask = if format == Format::D24UnormS8 && plane.bytes == 4 { 0xff_ffff } else { u32::MAX };
    let size = [size[0].div_ceil(plane.block) * (plane.bytes / step), size[1].div_ceil(plane.block), size[2]].map(u64::from);
    Piece { from: Some(from), to, bytes: step, size, mask }.cut(out);
}

fn size(a: &Area) -> [u32; 3] {
    [a.x1 - a.x0, a.y1 - a.y0, a.z1 - a.z0]
}

pub fn upload(from: &Buffer, row: u32, slice: u32, to: &Part, area: &Area, out: &mut Vec<Piece>) {
    let plane = Plane::new(&to.texture.desc, to.plane);
    let from = Side::rows(from.memory.address + from.offset, row.into(), slice.into());
    texels(&plane, to.texture.desc.format, from, Side::texture(to, [area.x0, area.y0, area.z0], None), size(area), out);
}

pub fn download(from: &Part, area: &Area, to: &Buffer, row: u32, slice: u32, out: &mut Vec<Piece>) {
    let plane = Plane::new(&from.texture.desc, from.plane);
    let to = Side::rows(to.memory.address + to.offset, row.into(), slice.into());
    texels(&plane, from.texture.desc.format, Side::texture(from, [area.x0, area.y0, area.z0], None), to, size(area), out);
}

pub fn texture(from: &Part, area: &Area, to: &Part, at: [u32; 3], out: &mut Vec<Piece>) {
    let [a, b] = [from, to].map(|p| Plane::new(&p.texture.desc, p.plane));
    let begin = [area.x0, area.y0, area.z0];
    let format = from.texture.desc.format;
    if a.samples == 1 {
        return texels(&a, format, Side::texture(from, begin, None), Side::texture(to, at, None), size(area), out);
    }
    if a.cells && b.cells {
        // Whole, and both alike: all that lies beside each other at once.
        let [w, h] = a.elements(from.mip);
        return texels(&a, format, Side::texture(from, begin, None), Side::texture(to, at, None), [w, h, 1], out);
    }
    for sample in 0..a.samples {
        texels(&a, format, Side::texture(from, begin, Some(sample)), Side::texture(to, at, Some(sample)), size(area), out);
    }
}
