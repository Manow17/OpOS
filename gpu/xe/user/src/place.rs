//! Where things lie in a device's address space, and the back end's own
//! memory.
//!
//! ```text
//! 4 GiB .. HEAPS          the program's memory
//! HEAPS .. HEAPS + 4 GiB  what commands name by 32 bits: every base address is HEAPS
//!     + 0                 border colours (samplers name them by 24 bits)
//!     + 1 MiB             views (messages name them by 20 bits of 64 bytes)
//!     + 64 MiB            samplers
//!     + 128 MiB           batches: commands and their states (those of
//!                         blending have to lie below 2 GiB)
//!     + 2 GiB             code
//!     + 3 GiB             the threads' own memory
//! ```

use crate::sync::Lock;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Range;
use opos_gputypes::{Error, Memory, System};
use opos_winabi::gpu::BIND_WRITE;
use opos_xe_compiler::HEAPS;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
const REGION: u64 = 4 * GIB;

/// A part of the address space.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Data,
    Borders,
    Views,
    Samplers,
    Batches,
    Code,
    Scratch,
}

impl Area {
    const ALL: [Area; 7] = [Area::Data, Area::Borders, Area::Views, Area::Samplers, Area::Batches, Area::Code, Area::Scratch];

    /// Bytes to keep behind each memory.
    fn behind(self) -> u64 {
        if self == Area::Data { BEHIND } else { 0 }
    }

    pub fn range(self) -> Range<u64> {
        let of = |from: u64, to: u64| HEAPS + from..HEAPS + to;
        match self {
            Area::Data => 4 * GIB..HEAPS,
            Area::Borders => of(0, MIB),
            Area::Views => of(MIB, 64 * MIB),
            Area::Samplers => of(64 * MIB, 128 * MIB),
            Area::Batches => of(128 * MIB, 2 * GIB),
            Area::Code => of(2 * GIB, 3 * GIB),
            Area::Scratch => of(3 * GIB, 4 * GIB),
        }
    }
}

/// An address inside the region at HEAPS as commands name it.
pub fn offset(address: u64) -> u32 {
    let offset = address.wrapping_sub(HEAPS);
    u32::try_from(offset).expect("an address in the region at HEAPS")
}

/// What is free of a range of numbers: starts and ends.
pub struct Free(BTreeMap<u64, u64>);

impl Free {
    pub fn new(range: Range<u64>) -> Free {
        Free(BTreeMap::from([(range.start, range.end)]))
    }

    /// The first place that takes `size` at a multiple of `align`, and in one
    /// region of 4 GiB if it can be: a message reaches only one (14H:11).
    pub fn take(&mut self, size: u64, align: u64) -> Option<u64> {
        let (start, end, at) = self.0.iter().find_map(|(&start, &end)| {
            let at = start.checked_next_multiple_of(align)?;
            let over = (at % REGION).checked_add(size)? > REGION;
            let at = if over && size <= REGION { at.checked_next_multiple_of(REGION)? } else { at };
            (at.checked_add(size)? <= end).then_some((start, end, at))
        })?;
        self.0.remove(&start);
        for (from, to) in [(start, at), (at + size, end)] {
            if from < to {
                self.0.insert(from, to);
            }
        }
        Some(at)
    }

    pub fn give(&mut self, at: u64, size: u64) {
        let (mut start, mut end) = (at, at + size);
        if let Some((&before, &its_end)) = self.0.range(..at).next_back()
            && its_end == at
        {
            start = before;
        }
        if let Some(after) = self.0.remove(&end) {
            end = after;
        }
        self.0.insert(start, end);
    }
}

/// Bytes behind a program's memory that are there too: vertices are fetched
/// past their buffer's end (14:20).
const BEHIND: u64 = 4096;

/// A device's address space.
pub struct Space {
    pub system: Arc<dyn System>,
    free: [Lock<Free>; Area::ALL.len()],
    /// The one page behind every memory of a program's.
    behind: Lock<Option<Memory>>,
}

impl Space {
    pub fn new(system: Arc<dyn System>) -> Arc<Space> {
        Arc::new(Space { system, free: Area::ALL.map(|a| Lock::new(Free::new(a.range()))), behind: Lock::default() })
    }

    /// Makes memory reachable in an area.
    pub fn bind(&self, memory: &Memory, area: Area, flags: u32) -> Result<u64, Error> {
        // Whole tables of 16 pages, where there are that many.
        let align = if memory.size < 0x10000 { 0x1000 } else { 0x10000 };
        let size = memory.size + area.behind();
        let free = &self.free[area as usize];
        let address = free.lock().take(size, align).ok_or(Error::NoMemory)?;
        let bound = self.system.bind(memory, address, flags).and_then(|()| {
            if area == Area::Data { self.bind_behind(address + memory.size).inspect_err(|_| self.system.unbind(address, memory.size)) } else { Ok(()) }
        });
        bound.inspect_err(|_| free.lock().give(address, size))?;
        Ok(address)
    }

    fn bind_behind(&self, address: u64) -> Result<(), Error> {
        let mut behind = self.behind.lock();
        let page = match &mut *behind {
            Some(page) => page,
            none => none.insert(self.system.memory(BEHIND, 0)?),
        };
        self.system.bind(page, address, 0)
    }

    pub fn unbind(&self, address: u64, size: u64) {
        let area = Area::ALL.into_iter().find(|a| a.range().contains(&address)).expect("an address given by `bind`");
        self.system.unbind(address, size);
        if area == Area::Data {
            self.system.unbind(address + size, BEHIND);
        }
        self.free[area as usize].lock().give(address, size + area.behind());
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        if let Some(page) = self.behind.lock().take() {
            self.system.free(&page);
        }
    }
}

/// Memory of the back end's own; gone when nothing holds it.
pub struct Own {
    space: Arc<Space>,
    memory: Memory,
}

impl Own {
    pub fn new(space: &Arc<Space>, area: Area, size: u64) -> Result<Own, Error> {
        let mut memory = space.system.memory(size.next_multiple_of(4096), 0)?;
        match space.bind(&memory, area, BIND_WRITE) {
            Ok(address) => memory.address = address,
            Err(e) => {
                space.system.free(&memory);
                return Err(e);
            }
        }
        Ok(Own { space: space.clone(), memory })
    }

    pub fn address(&self) -> u64 {
        self.memory.address
    }

    /// Where the program sees `bytes` at `at`, to write them.
    pub fn write(&self, at: u64, bytes: &[u8]) {
        assert!(at + bytes.len() as u64 <= self.memory.size, "a write past the memory's end");
        // SAFETY: inside the mapping, checked above; whoever hands out parts
        // of it gives each to one writer.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.memory.cpu.add(at as usize), bytes.len()) }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        self.space.unbind(self.memory.address, self.memory.size);
        self.space.system.free(&self.memory);
    }
}

/// Memory shared by many small things.
pub struct Pool {
    space: Arc<Space>,
    area: Area,
    /// Bytes a slab has at least.
    slab: u64,
    slabs: Lock<Vec<(Arc<Own>, Free)>>,
}

/// Empty slabs a pool keeps for the next one who asks.
const SPARE: usize = 2;

impl Pool {
    pub fn new(space: &Arc<Space>, area: Area, slab: u64) -> Arc<Pool> {
        Arc::new(Pool { space: space.clone(), area, slab, slabs: Lock::default() })
    }

    pub fn take(self: &Arc<Pool>, size: u64, align: u64) -> Result<Piece, Error> {
        let size = size.max(1).next_multiple_of(64);
        let piece = |own: &Arc<Own>, at| Piece { pool: self.clone(), own: own.clone(), at, size };
        let mut slabs = self.slabs.lock();
        if let Some(piece) = slabs.iter_mut().find_map(|(own, free)| Some(piece(own, free.take(size, align)?))) {
            return Ok(piece);
        }
        let own = Arc::new(Own::new(&self.space, self.area, self.slab.max(size))?);
        let mut free = Free::new(0..own.memory.size);
        let at = free.take(size, align).ok_or(Error::NoMemory)?;
        let piece = piece(&own, at);
        slabs.push((own, free));
        Ok(piece)
    }

    fn give(&self, piece: &Piece) {
        let mut gone = None;
        let mut slabs = self.slabs.lock();
        let i = slabs.iter().position(|s| Arc::ptr_eq(&s.0, &piece.own)).expect("a slab stays while pieces of it live");
        slabs[i].1.give(piece.at, piece.size);
        let empty = |(own, free): &(Arc<Own>, Free)| free.0.get(&0) == Some(&own.memory.size);
        if empty(&slabs[i]) && slabs.iter().filter(|s| empty(s)).count() > SPARE {
            gone = Some(slabs.swap_remove(i));
        }
        drop(slabs);
        drop(gone);
    }
}

/// A part of a pool's memory; back in the pool when dropped.
pub struct Piece {
    pool: Arc<Pool>,
    own: Arc<Own>,
    at: u64,
    size: u64,
}

impl Piece {
    pub fn address(&self) -> u64 {
        self.own.address() + self.at
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// A word that the GPU may have written.
    pub fn read(&self, at: u64) -> u32 {
        assert!(at.is_multiple_of(4) && at + 4 <= self.size, "a read past the piece's end");
        // SAFETY: inside the mapping, checked above and by whoever cut the
        // piece out of it; aligned, for pieces begin at multiples of 64.
        unsafe { self.own.memory.cpu.add((self.at + at) as usize).cast::<u32>().read_volatile() }
    }

    pub fn write(&self, at: u64, bytes: &[u8]) {
        assert!(at + bytes.len() as u64 <= self.size, "a write past the piece's end");
        self.own.write(self.at + at, bytes);
    }

    pub fn write_words(&self, at: u64, words: &[u32]) {
        // SAFETY: words are bytes too, in the GPU's order.
        self.write(at, unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), 4 * words.len()) });
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.pool.give(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_places_join_again() {
        let mut free = Free::new(3..1000);
        let a = free.take(100, 64).unwrap();
        let b = free.take(100, 1).unwrap();
        let c = free.take(500, 8).unwrap();
        assert_eq!([a % 64, c % 8], [0, 0]);
        assert_eq!(free.take(400, 1), None);
        for (at, size) in [(a, 100), (c, 500), (b, 100)] {
            free.give(at, size);
        }
        assert_eq!(free.0, BTreeMap::from([(3, 1000)]));
    }

    #[test]
    fn memory_lies_in_one_region() {
        let mut free = Free::new(Area::Data.range());
        let sizes = [3 * GIB, 2 * GIB, 0x3000, 4 * GIB - 4096, GIB];
        let at = sizes.map(|size| free.take(size, 0x1000).unwrap());
        for (at, size) in at.into_iter().zip(sizes) {
            assert_eq!(at / REGION, (at + size - 1) / REGION, "{at:#x}");
        }
        // What was left before a border is still given.
        assert_eq!(at[2], at[0] + 3 * GIB);
        assert!(free.take(5 * GIB, 0x1000).is_some());
    }

    #[test]
    fn areas_lie_side_by_side() {
        let ranges = Area::ALL.map(Area::range);
        assert!(ranges.windows(2).all(|w| w[0].end == w[1].start));
        assert_eq!(offset(Area::Scratch.range().end - 1), u32::MAX);
    }
}
