//! The targets on their way: rows of samples for the rasterizer, as a render
//! cache holds them. Memory has them again once the batch flushes.

use crate::memory::Memory;
use crate::state::surface::{Kind, Surface, extent};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::{Error, Format};
use opos_raster::Plane;

/// Bytes a target may have here.
const MOST: usize = 4 << 30;

/// Which of the two caches: the colours' or that of depth and stencil.
#[derive(Clone, Copy, PartialEq)]
pub enum Cache {
    Color,
    Depth,
}

struct Held {
    cache: Cache,
    surface: Surface,
    stencil: Option<Surface>,
    texels: Vec<u64>,
    plane: Plane,
}

#[derive(Default)]
pub struct Planes {
    held: Vec<Held>,
    /// Colour targets in the order of their first draw.
    drawn: Vec<Surface>,
}

/// What a surface's memory is told apart by.
fn place(s: &Surface) -> (u64, u32, u32) {
    (s.base, s.first_layer, s.mip)
}

/// A mip's rows of samples, all its layers.
struct Rows {
    size: [u32; 2],
    layers: u32,
    /// Bytes of a pixel's samples.
    pixel: usize,
}

impl Rows {
    fn new(s: &Surface, bytes: usize) -> Rows {
        Rows { size: [extent(s.size[0], s.mip), extent(s.size[1], s.mip)], layers: s.extent, pixel: bytes * s.samples as usize }
    }

    fn row(&self) -> usize {
        self.size[0] as usize * self.pixel
    }

    fn bytes(&self) -> usize {
        self.row() * self.size[1] as usize * self.layers as usize
    }
}

/// Goes through all samples of the mip a target has: `each` gets an address
/// and the place among [`Rows`], for `bytes` a sample.
fn visit(s: &Surface, bytes: usize, mut each: impl FnMut(u64, usize)) {
    let rows = Rows::new(s, bytes);
    for layer in 0..rows.layers {
        for y in 0..rows.size[1] {
            let row = (layer as usize * rows.size[1] as usize + y as usize) * rows.row();
            for x in 0..rows.size[0] {
                for sample in 0..s.samples {
                    each(s.address([x, y], s.first_layer + layer, s.mip, sample), row + x as usize * rows.pixel + sample as usize * bytes);
                }
            }
        }
    }
}

fn bytes_of(texels: &mut [u64]) -> &mut [u8] {
    // SAFETY: the same memory as bytes, for as long as it is borrowed.
    unsafe { core::slice::from_raw_parts_mut(texels.as_mut_ptr().cast(), texels.len() * 8) }
}

/// Where depth and stencil lie in a sample of both: the depth's bytes, the
/// stencil's place, and all together.
fn both(depth: Format) -> Result<(Format, usize, usize, usize), Error> {
    match depth {
        Format::D32Float => Ok((Format::D32FloatS8, 4, 4, 8)),
        Format::R24UnormX8 => Ok((Format::D24UnormS8, 3, 3, 4)),
        _ => Err(Error::Unsupported),
    }
}

impl Planes {
    /// A target as rows, with what was drawn into it since the last flush.
    pub fn get(&mut self, surface: &Surface, stencil: Option<&Surface>, memory: &Memory) -> Result<Plane, Error> {
        if !matches!(surface.kind, Kind::D1 | Kind::D2 | Kind::D3 | Kind::Cube) || opos_texture::blocks(surface.format) != 1 {
            return Err(Error::Invalid("a target that is no picture"));
        }
        if let Some(held) = self.held.iter().find(|h| h.surface == *surface && h.stencil.as_ref() == stencil) {
            return Ok(held.plane);
        }
        // The same memory as something else: that goes first.
        let shared = |h: &Held| [Some(surface), stencil].into_iter().flatten().any(|s| h.surface.base == s.base || h.stencil.is_some_and(|h| h.base == s.base));
        if self.held.iter().any(shared) {
            self.flush(memory);
        }
        let cache = if stencil.is_some() || matches!(surface.format, Format::D16Unorm | Format::D32Float | Format::R24UnormX8) { Cache::Depth } else { Cache::Color };

        let (format, depth, at, bytes) = match (stencil, surface.format) {
            (Some(_), format) => both(format)?,
            (None, Format::R24UnormX8) => (Format::D24UnormS8, 4, 0, 4),
            (None, format) => (format, surface.bytes() as usize, 0, surface.bytes() as usize),
        };
        let rows = Rows::new(surface, bytes);
        if rows.bytes() > MOST {
            return Err(Error::Unsupported);
        }
        let mut texels = vec![0u64; rows.bytes().div_ceil(8)];
        let to = bytes_of(&mut texels);
        visit(surface, bytes, |from, place| memory.read(from, &mut to[place..place + depth]));
        if let Some(stencil) = stencil {
            if Rows::new(stencil, 1).size != rows.size || stencil.extent != surface.extent {
                return Err(Error::Invalid("a depth buffer and a stencil buffer of two sizes"));
            }
            visit(stencil, bytes, |from, place| memory.read(from, &mut to[place + at..place + at + 1]));
        }
        let plane = Plane {
            base: texels.as_mut_ptr().cast(),
            row: rows.row() as u32,
            layer: rows.row() as u64 * u64::from(rows.size[1]),
            layers: rows.layers,
            width: rows.size[0],
            height: rows.size[1],
            samples: surface.samples,
            format,
        };
        self.held.push(Held { cache, surface: *surface, stencil: stencil.copied(), texels, plane });
        Ok(plane)
    }

    /// Remembers a colour target for [`pictures`](Self::pictures).
    pub fn draws(&mut self, surface: &Surface) {
        if !self.drawn.iter().any(|s| place(s) == place(surface)) {
            self.drawn.push(*surface);
        }
    }

    /// Puts everything back into memory.
    pub fn flush(&mut self, memory: &Memory) {
        self.flush_of(Cache::Color, memory);
        self.flush_of(Cache::Depth, memory);
    }

    /// Puts what one cache holds back into memory.
    pub fn flush_of(&mut self, cache: Cache, memory: &Memory) {
        for mut held in self.held.extract_if(.., |held| held.cache == cache) {
            let bytes = opos_texture::bytes(held.plane.format) as usize;
            let from = bytes_of(&mut held.texels);
            let Some(stencil) = held.stencil else {
                visit(&held.surface, bytes, |to, place| memory.write(to, &from[place..place + bytes]));
                continue;
            };
            let Ok((_, depth, at, _)) = both(held.surface.format) else { continue };
            visit(&held.surface, bytes, |to, place| memory.write(to, &from[place..place + depth]));
            visit(&stencil, bytes, |to, place| memory.write(to, &from[place + at..place + at + 1]));
        }
    }

    /// The colour targets' pixels: layer by layer, row by row, the samples of
    /// a pixel beside each other, nothing in between.
    pub fn pictures(&self, memory: &Memory) -> Vec<Vec<u8>> {
        let picture = |s: &Surface| {
            let bytes = s.bytes() as usize;
            let mut out = vec![0; Rows::new(s, bytes).bytes()];
            visit(s, bytes, |from, place| memory.read(from, &mut out[place..place + bytes]));
            out
        };
        self.drawn.iter().map(picture).collect()
    }
}
