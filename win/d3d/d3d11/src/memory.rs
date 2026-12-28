//! Where buffers and textures lie, and when that memory is free again.
//!
//! A program may drop or rename what the GPU still reads. So whatever is
//! named by a list says up to which point it is in use ([`Hold::used`]), and
//! its memory comes back once the immediate context has seen that point
//! ([`Memory::reached`]).
//!
//! The pool gives nothing smaller than 64 KiB, and programs make thousands of
//! small buffers: up to 32 KiB they are cells of a power of two, cut out of
//! slabs. A slab goes back to the pool when its last cell is free, but for one
//! of each size, or a single buffer made and dropped would fetch it each time.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_d3d_common::Lock;
use opos_gpu::Pool;
use opos_gputypes::{Buffer, Error, Texture, TextureDesc};

const SLAB: u64 = 64 << 10;
const SMALLEST: u64 = 64;
const LARGEST: u64 = 32 << 10;
const SIZES: usize = (LARGEST / SMALLEST).ilog2() as usize + 1;

pub struct Memory {
    pool: Pool,
    home: Arc<Home>,
}

/// Points are values of the immediate context's fence.
#[derive(Default)]
struct Home {
    reached: AtomicU64,
    cells: Lock<Cells>,
}

#[derive(Default)]
struct Cells {
    sizes: [Slabs; SIZES],
    /// In use until a point.
    waits: Vec<(u64, Piece)>,
}

/// The slabs with cells of one size, by their addresses.
#[derive(Default)]
struct Slabs {
    all: BTreeMap<u64, Slab>,
    /// Those with a free cell: the lowest is filled first, so that others empty.
    open: BTreeSet<u64>,
}

struct Slab {
    memory: Buffer,
    /// Given back; what lies in them is old.
    free: Vec<u16>,
    /// The cells from here on were never used: all zeros.
    fresh: u16,
}

#[derive(Clone)]
struct Piece {
    memory: Buffer,
    /// All of a cell; else what the pool gave.
    cell: bool,
}

/// Keeps a piece of memory from being used for something else.
pub struct Hold {
    home: Arc<Home>,
    used: AtomicU64,
    piece: Piece,
}

/// Where a buffer is.
#[derive(Clone)]
pub struct Place {
    pub buffer: Buffer,
    pub hold: Arc<Hold>,
}

/// What a texture is.
#[derive(Clone)]
pub struct Picture {
    pub texture: Texture,
    pub hold: Arc<Hold>,
}

fn size_of_cell(size: u64) -> Option<u64> {
    (size <= LARGEST).then(|| size.max(SMALLEST).next_power_of_two())
}

fn index(cell: u64) -> usize {
    (cell / SMALLEST).ilog2() as usize
}

impl Memory {
    pub fn new(pool: &Pool) -> Memory {
        Memory { pool: pool.clone(), home: Arc::default() }
    }

    /// `clean`: all zeros. Else it may hold what another buffer left there.
    pub fn buffer(&self, size: u64, clean: bool) -> Result<Place, Error> {
        let Some(cell) = size_of_cell(size) else {
            let buffer = self.pool.buffer(size)?;
            let hold = self.hold(buffer.clone(), false);
            return Ok(Place { buffer, hold });
        };
        let (memory, old) = self.home.cells.lock().sizes[index(cell)].take(cell, &self.pool)?;
        if clean && old {
            // SAFETY: `cell` bytes of memory that nobody else has.
            unsafe { memory.memory.cpu.add(memory.offset as usize).write_bytes(0, cell as usize) };
        }
        let buffer = Buffer { size, ..memory.clone() };
        Ok(Place { buffer, hold: self.hold(memory, true) })
    }

    pub fn texture(&self, desc: &TextureDesc) -> Result<Picture, Error> {
        self.pool.texture(desc).map(|texture| self.shown(&texture))
    }

    /// Of a texture from elsewhere: a swap chain's.
    pub fn shown(&self, texture: &Texture) -> Picture {
        let hold = self.hold(Buffer { memory: texture.memory.clone(), offset: texture.offset, size: texture.layout.size }, false);
        Picture { texture: texture.clone(), hold }
    }

    fn hold(&self, memory: Buffer, cell: bool) -> Arc<Hold> {
        Arc::new(Hold { home: self.home.clone(), used: AtomicU64::new(0), piece: Piece { memory, cell } })
    }

    /// The GPU has passed this point of the immediate context.
    pub fn reached(&self, point: u64) {
        self.home.reached.fetch_max(point, Ordering::Release);
        let mut cells = self.home.cells.lock();
        let over: Vec<_> = cells.waits.extract_if(.., |(until, _)| *until <= point).collect();
        let whole: Vec<_> = over.into_iter().filter_map(|(_, piece)| cells.back(piece)).collect();
        // Large ones go back to the pool without our lock.
        drop(cells);
        drop(whole);
    }
}

impl Cells {
    /// Takes a piece out of use; gives back what the pool gets.
    fn back(&mut self, piece: Piece) -> Option<Buffer> {
        if !piece.cell {
            return Some(piece.memory);
        }
        self.sizes[index(piece.memory.size)].back(&piece.memory)
    }
}

impl Slabs {
    /// A cell, and whether it is an old one.
    fn take(&mut self, cell: u64, pool: &Pool) -> Result<(Buffer, bool), Error> {
        let at = match self.open.first() {
            Some(at) => *at,
            None => {
                let memory = pool.buffer(SLAB)?;
                let at = address(&memory);
                self.all.insert(at, Slab { memory, free: Vec::new(), fresh: 0 });
                self.open.insert(at);
                at
            }
        };
        let slab = self.all.get_mut(&at).expect("an open slab is there");
        let old = slab.free.pop();
        let number = old.unwrap_or(slab.fresh);
        slab.fresh += u16::from(old.is_none());
        if slab.free.is_empty() && u64::from(slab.fresh) == SLAB / cell {
            self.open.remove(&at);
        }
        let offset = slab.memory.offset + u64::from(number) * cell;
        Ok((Buffer { memory: slab.memory.memory.clone(), offset, size: cell }, old.is_some()))
    }

    /// Gives back the slab if nothing else is in it, and another one has room.
    fn back(&mut self, cell: &Buffer) -> Option<Buffer> {
        let at = *self.all.range(..=address(cell)).next_back().expect("a cell is in a slab").0;
        let slab = self.all.get_mut(&at)?;
        slab.free.push(((address(cell) - at) / cell.size) as u16);
        self.open.insert(at);
        let empty = slab.free.len() == usize::from(slab.fresh);
        (empty && self.open.len() > 1).then(|| {
            self.open.remove(&at);
            self.all.remove(&at)
        })?.map(|slab| slab.memory)
    }
}

/// The GPU's.
fn address(buffer: &Buffer) -> u64 {
    buffer.memory.address + buffer.offset
}

impl Hold {
    /// A list that ends at this point of the immediate context names it.
    pub fn uses(&self, point: u64) {
        self.used.fetch_max(point, Ordering::Relaxed);
    }

    /// The last such point; 0: no list has named it.
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let until = *self.used.get_mut();
        let piece = self.piece.clone();
        let mut cells = self.home.cells.lock();
        // With the lock, or `reached` could have looked just before.
        if until > self.home.reached.load(Ordering::Acquire) {
            cells.waits.push((until, piece));
            return;
        }
        let whole = cells.back(piece);
        drop(cells);
        drop(whole);
    }
}

#[cfg(test)]
mod tests;
