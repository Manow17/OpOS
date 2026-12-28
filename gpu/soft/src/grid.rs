//! Memory as texels in rows and slices, and what is done with it without
//! drawing: filling, copying, resolving.

use crate::crew::rows;
use core::ptr::{copy_nonoverlapping, write_bytes};
use opos_gputypes::backend::Crew;
use opos_gputypes::{Area, Attachment, Buffer, ClearValue, Dimension, Format, Part, ResolveHow, Texture};
use opos_raster::Plane;
use opos_texture::{Kind, blocks, bytes, load, store, store_bits};

/// Texels in memory: one plane of a texture's mip, or an area in a buffer.
/// Where the format has blocks, each counts as a texel here, and so does each
/// sample.
#[derive(Clone, Copy)]
pub struct Grid {
    /// The first texel's bytes of this plane.
    base: *mut u8,
    row: usize,
    slice: usize,
    /// From one texel to the next.
    step: usize,
}

// SAFETY: plain addresses; what is behind them is the lists' to order.
unsafe impl Send for Grid {}
// SAFETY: as above.
unsafe impl Sync for Grid {}

impl Grid {
    /// # Safety
    /// The place lies inside the grid's memory.
    unsafe fn at(&self, x: usize, y: usize, z: usize) -> *mut u8 {
        // SAFETY: the caller's promise.
        unsafe { self.base.add(z * self.slice + y * self.row + x * self.step) }
    }

    fn from(self, [x, y, z]: [u32; 3]) -> Grid {
        // SAFETY: the layer checked that areas lie inside their parts.
        Grid { base: unsafe { self.at(x as usize, y as usize, z as usize) }, ..self }
    }
}

/// Where a plane's bytes lie in a texel of `format`: the first, and how many.
fn plane_bytes(format: Format, plane: u8) -> (usize, usize) {
    match (format, plane) {
        (Format::D24UnormS8 | Format::R24UnormX8 | Format::X24G8Uint, 0) => (0, 3),
        (Format::D24UnormS8 | Format::R24UnormX8 | Format::X24G8Uint, _) => (3, 1),
        (Format::D32FloatS8 | Format::R32FloatX8 | Format::X32G8Uint, 0) => (0, 4),
        (Format::D32FloatS8 | Format::R32FloatX8 | Format::X32G8Uint, _) => (4, 1),
        _ => (0, bytes(format) as usize),
    }
}

/// Bytes of a plane's texel in a buffer: Direct3D 12 keeps depth of 24 bits
/// in words.
fn buffer_bytes(format: Format, plane: u8) -> usize {
    let (_, bytes) = plane_bytes(format, plane);
    if bytes == 3 { 4 } else { bytes }
}

pub fn pointer(b: &Buffer) -> *mut u8 {
    // SAFETY: the layer checked that the buffer lies in its memory.
    unsafe { b.memory.cpu.add(b.offset as usize) }
}

/// A side of a mip.
fn side(size: u32, mip: u32) -> u32 {
    (size >> mip).max(1)
}

/// The start of a mip in a layer, or in a volume's slice, and the bytes from
/// layer (slice) to layer.
fn start(t: &Texture, mip: u32, layer: u32) -> (*mut u8, u64) {
    let place = &t.layout.mips[mip as usize];
    let step = if t.desc.dimension == Dimension::D3 { place.slice } else { t.layout.layer };
    // SAFETY: the layer checked that the texture lies in its memory and has
    // this part.
    (unsafe { t.memory.cpu.add((t.offset + place.offset + u64::from(layer) * step) as usize) }, step)
}

fn texture_grid(p: &Part) -> Grid {
    let (base, _) = start(&p.texture, p.mip, p.layer);
    let place = &p.texture.layout.mips[p.mip as usize];
    let format = p.texture.desc.format;
    // SAFETY: inside the first texel.
    let base = unsafe { base.add(plane_bytes(format, p.plane).0) };
    Grid { base, row: place.row as usize, slice: place.slice as usize, step: bytes(format) as usize }
}

fn buffer_grid(b: &Buffer, row: u32, slice: u32, format: Format, plane: u8) -> Grid {
    Grid { base: pointer(b), row: row as usize, slice: slice as usize, step: buffer_bytes(format, plane) }
}

/// An attachment as the rasterizer wants it.
pub fn plane(a: &Attachment) -> Plane {
    let t = &a.part.texture;
    let (base, layer) = start(t, a.part.mip, a.part.layer);
    Plane {
        base,
        row: t.layout.mips[a.part.mip as usize].row,
        layer,
        layers: a.layers,
        width: side(t.desc.width, a.part.mip),
        height: side(t.desc.height, a.part.mip),
        samples: t.desc.samples,
        format: a.format,
    }
}

/// A copy between two grids.
#[derive(Clone, Copy)]
pub struct Copy {
    from: Grid,
    to: Grid,
    /// Texels (blocks, samples), rows and slices.
    count: [usize; 3],
    /// Bytes of each texel that are copied.
    bytes: usize,
    /// Bytes after them that become 0.
    pad: usize,
}

impl Copy {
    /// `format` and `samples` of the textures; `area` in texels of the picture.
    fn new(from: Grid, to: Grid, area: &Area, format: Format, plane: u8, samples: u32) -> Copy {
        let block = blocks(format);
        let count = [(area.x1 - area.x0).div_ceil(block) * samples, (area.y1 - area.y0).div_ceil(block), area.z1 - area.z0];
        Copy { from, to, count: count.map(|n| n as usize), bytes: plane_bytes(format, plane).1, pad: 0 }
    }

    pub fn texture(from: &Part, area: &Area, to: &Part, at: [u32; 3]) -> Copy {
        let (format, samples) = (from.texture.desc.format, from.texture.desc.samples);
        let block = blocks(format);
        let first = [area.x0 / block * samples, area.y0 / block, area.z0];
        let to = texture_grid(to).from([at[0] / block * samples, at[1] / block, at[2]]);
        Copy::new(texture_grid(from).from(first), to, area, format, from.plane, samples)
    }

    pub fn upload(from: &Buffer, row: u32, slice: u32, to: &Part, area: &Area) -> Copy {
        let format = to.texture.desc.format;
        let block = blocks(format);
        let to_grid = texture_grid(to).from([area.x0 / block, area.y0 / block, area.z0]);
        Copy::new(buffer_grid(from, row, slice, format, to.plane), to_grid, area, format, to.plane, 1)
    }

    pub fn download(from: &Part, area: &Area, to: &Buffer, row: u32, slice: u32) -> Copy {
        let format = from.texture.desc.format;
        let block = blocks(format);
        let from_grid = texture_grid(from).from([area.x0 / block, area.y0 / block, area.z0]);
        let copy = Copy::new(from_grid, buffer_grid(to, row, slice, format, from.plane), area, format, from.plane, 1);
        Copy { pad: buffer_bytes(format, from.plane) - copy.bytes, ..copy }
    }

    /// # Safety
    /// The memory is there, and nobody else writes what is read or touches
    /// what is written.
    pub unsafe fn run(&self, crew: &dyn Crew) {
        let [columns, high, deep] = self.count;
        let whole = self.from.step == self.bytes && self.to.step == self.bytes;
        rows(crew, high * deep, columns * self.to.step, &|i| {
            // SAFETY: row `i` of the area, which lies inside both.
            unsafe {
                let (from, to) = (self.from.at(0, i % high, i / high), self.to.at(0, i % high, i / high));
                if whole {
                    return copy_nonoverlapping(from, to, columns * self.bytes);
                }
                for x in 0..columns {
                    let to = to.add(x * self.to.step);
                    copy_nonoverlapping(from.add(x * self.from.step), to, self.bytes);
                    write_bytes(to.add(self.bytes), 0, self.pad);
                }
            }
        });
    }
}

/// What a clear writes into each texel.
#[derive(Clone, Copy)]
pub struct Texel {
    bytes: [u8; 16],
    /// The first and how many are written; the rest of the texel stays.
    first: usize,
    count: usize,
}

impl Texel {
    /// A colour in `format`; whole numbers are what the floats are, cut off
    /// and held to 32 bits.
    pub fn color(format: Format, color: [f32; 4]) -> Texel {
        let value = color.map(|c| match opos_texture::kind(format) {
            Kind::Float => c.to_bits(),
            Kind::Uint => c as u32,
            Kind::Sint => c as i32 as u32,
        });
        let mut texel = [0; 16];
        let count = bytes(format) as usize;
        store(format, value, &mut texel[..count]);
        Texel { bytes: texel, first: 0, count }
    }

    /// What a clear of a view that shaders write gives it.
    pub fn stored(format: Format, value: ClearValue) -> Texel {
        match value {
            ClearValue::Float(color) => Texel::color(format, color),
            ClearValue::Bits(bits) => {
                let mut texel = [0; 16];
                let count = bytes(format) as usize;
                store_bits(format, bits, &mut texel[..count]);
                Texel { bytes: texel, first: 0, count }
            }
        }
    }

    pub fn word(value: u32) -> Texel {
        Texel::stored(Format::R32Uint, ClearValue::Bits([value; 4]))
    }

    /// Depth, stencil or both, in a format that has them.
    pub fn depth(format: Format, depth: Option<f32>, stencil: Option<u8>) -> Texel {
        let mut texel = [0; 16];
        let whole = bytes(format) as usize;
        store(format, [depth.unwrap_or(0.0).clamp(0.0, 1.0).to_bits(), stencil.unwrap_or(0).into(), 0, 0], &mut texel[..whole]);
        let has_stencil = matches!(format, Format::D24UnormS8 | Format::D32FloatS8);
        let (first, count) = match (depth, stencil) {
            (Some(_), None) => plane_bytes(format, 0),
            (None, Some(_)) if has_stencil => plane_bytes(format, 1),
            (None, _) => (0, 0),
            (Some(_), Some(_)) => (0, whole),
        };
        Texel { bytes: texel, first, count }
    }

    /// Writes `count` texels, `step` bytes apart, from `to` on.
    ///
    /// # Safety
    /// They can be written, and nobody else touches them.
    unsafe fn fill(&self, to: *mut u8, step: usize, count: usize) {
        // SAFETY: inside the `count` texels.
        unsafe {
            if self.count != step {
                for x in 0..count {
                    copy_nonoverlapping(self.bytes.as_ptr().add(self.first), to.add(x * step + self.first), self.count);
                }
            } else if self.bytes[..step].iter().all(|b| *b == self.bytes[0]) {
                write_bytes(to, self.bytes[0], count * step);
            } else if count > 0 {
                copy_nonoverlapping(self.bytes.as_ptr(), to, step);
                double(to, step, count * step);
            }
        }
    }
}

/// Repeats the first `done` bytes until there are `all`.
///
/// # Safety
/// `all` bytes can be written, nobody else touches them, and the first `done`
/// have been written.
unsafe fn double(to: *mut u8, mut done: usize, all: usize) {
    while done < all {
        let more = done.min(all - done);
        // SAFETY: both parts lie in the `all` bytes, one after the other.
        unsafe { copy_nonoverlapping(to, to.add(done), more) };
        done += more;
    }
}

/// Clears `areas` of every layer, all of it without any.
///
/// # Safety
/// As for [`Copy::run`].
pub unsafe fn clear(crew: &dyn Crew, p: &Plane, texel: &Texel, areas: &[[i32; 4]]) {
    let all = [[0, 0, p.width as i32, p.height as i32]];
    let step = bytes(p.format) as usize;
    let samples = p.samples as usize;
    let grid = Grid { base: p.base, row: p.row as usize, slice: p.layer as usize, step };
    for &[x0, y0, x1, y1] in if areas.is_empty() { &all } else { areas } {
        let [x0, y0, wide, high] = [x0, y0, x1 - x0, y1 - y0].map(|n| n as usize);
        rows(crew, high * p.layers as usize, wide * samples * step, &|i| {
            // SAFETY: a row of the area, which the layer checked.
            unsafe { texel.fill(grid.at(x0 * samples, y0 + i % high, i / high), step, wide * samples) };
        });
    }
}

/// Bytes a piece of a long fill or copy has: whole texels of every size.
const PIECE: usize = 1 << 16;

/// Repeats a texel over ranges of bytes, each of whole ones.
///
/// # Safety
/// As for [`Copy::run`].
pub unsafe fn fill(crew: &dyn Crew, to: Grid, texel: &Texel, ranges: &[[usize; 2]]) {
    for &[start, end] in ranges {
        rows(crew, (end - start).div_ceil(PIECE), PIECE, &|i| {
            let at = start + i * PIECE;
            // SAFETY: a piece of the range.
            unsafe { texel.fill(to.at(at, 0, 0), texel.count, (end - at).min(PIECE) / texel.count) };
        });
    }
}

/// Copies bytes.
///
/// # Safety
/// As for [`Copy::run`].
pub unsafe fn copy(crew: &dyn Crew, from: Grid, to: Grid, size: usize) {
    rows(crew, size.div_ceil(PIECE), PIECE, &|i| {
        let at = i * PIECE;
        // SAFETY: a piece of the `size` bytes of each, which do not overlap.
        unsafe { copy_nonoverlapping(from.at(at, 0, 0), to.at(at, 0, 0), (size - at).min(PIECE)) };
    });
}

/// A buffer as bytes.
pub fn plain(b: &Buffer) -> Grid {
    Grid { base: pointer(b), row: 0, slice: 0, step: 1 }
}

/// A resolve: one texel out of the samples of each.
#[derive(Clone, Copy)]
pub struct Resolve {
    from: Grid,
    to: Grid,
    size: [usize; 2],
    samples: usize,
    /// How the plane's bytes are read and written.
    format: Format,
    /// How many of them there are.
    bytes: usize,
    how: ResolveHow,
}

impl Resolve {
    /// A whole mip, to the middle of its samples.
    pub fn new(from: &Part, to: &Part, format: Format) -> Resolve {
        let d = &from.texture.desc;
        let area = Area { x0: 0, y0: 0, z0: 0, x1: side(d.width, from.mip), y1: side(d.height, from.mip), z1: 1 };
        Resolve::area(from, &area, to, [0; 2], format, ResolveHow::Average)
    }

    pub fn area(from: &Part, area: &Area, to: &Part, at: [u32; 2], format: Format, how: ResolveHow) -> Resolve {
        let (whole, samples) = (from.texture.desc.format, from.texture.desc.samples);
        Resolve {
            from: texture_grid(from).from([area.x0 * samples, area.y0, 0]),
            to: texture_grid(to).from([at[0], at[1], 0]),
            size: [area.x1 - area.x0, area.y1 - area.y0].map(|n| n as usize),
            samples: samples as usize,
            format: match (whole, from.plane) {
                (Format::D24UnormS8 | Format::D32FloatS8, 1) => Format::R8Uint,
                (Format::D24UnormS8, _) => Format::R24UnormX8,
                (Format::D32FloatS8, _) => Format::D32Float,
                _ => format,
            },
            bytes: plane_bytes(whole, from.plane).1,
            how,
        }
    }

    /// # Safety
    /// As for [`Copy::run`].
    pub unsafe fn run(&self, crew: &dyn Crew) {
        let [wide, high] = self.size;
        let size = bytes(self.format) as usize;
        rows(crew, high, wide * self.samples * self.from.step, &|y| {
            for x in 0..wide {
                // SAFETY: a pixel of both, inside row `y`; `from` is only
                // read. A texel is as long as its format says, whichever plane.
                unsafe {
                    let sample = |s: usize| self.from.at(x * self.samples + s, y, 0).cast_const();
                    let to = self.to.at(x, y, 0);
                    if self.how == ResolveHow::First {
                        copy_nonoverlapping(sample(0), to, self.bytes);
                        continue;
                    }
                    let values = (0..self.samples).map(|s| load(self.format, core::slice::from_raw_parts(sample(s), size)));
                    store(self.format, self.one(values), core::slice::from_raw_parts_mut(to, size));
                }
            }
        });
    }

    /// One value out of the samples', each channel by itself.
    fn one(&self, values: impl Iterator<Item = [u32; 4]>) -> [u32; 4] {
        let less = |a: u32, b: u32| match opos_texture::kind(self.format) {
            Kind::Float => f32::from_bits(a) < f32::from_bits(b),
            Kind::Uint => a < b,
            Kind::Sint => (a as i32) < b as i32,
        };
        let best = |better: &dyn Fn(u32, u32) -> bool, values: &mut dyn Iterator<Item = [u32; 4]>| {
            values.reduce(|all, v| core::array::from_fn(|c| if better(v[c], all[c]) { v[c] } else { all[c] })).unwrap_or_default()
        };
        let mut values = values;
        match self.how {
            ResolveHow::Min => best(&less, &mut values),
            ResolveHow::Max => best(&|a, b| less(b, a), &mut values),
            ResolveHow::Average | ResolveHow::First => {
                let mut sum = [0.0; 4];
                values.for_each(|v| sum.iter_mut().zip(v).for_each(|(s, v)| *s += f32::from_bits(v)));
                let share = 1.0 / self.samples as f32;
                sum.map(|s| (s * share).to_bits())
            }
        }
    }
}
