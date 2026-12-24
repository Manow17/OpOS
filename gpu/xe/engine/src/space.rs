//! A device's own addresses: page tables of four levels, 48 bits, whose
//! entries are like the processor's (vol 6 p.26-36).

use crate::Frames;
use crate::table::ADDRESS_BITS;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;

const PAGE: u64 = 4096;
/// Bits of an address.
pub const BITS: u32 = 48;

const THERE: u64 = 1 << 0;
const WRITE: u64 = 1 << 1;
/// Kind 3 of `kinds::fill`'s four: not cached.
const UNCACHED: u64 = 1 << 3 | 1 << 4;
/// Reads as 0, and writes are lost.
const NOTHING: u64 = 1 << 9;
const ADDRESS: u64 = (1 << ADDRESS_BITS) - PAGE;

/// `gpu::abi`'s flags of a binding.
const BIND_WRITE: u32 = 1;
const BIND_UNCACHED: u32 = 2;

pub struct Space {
    frames: Arc<dyn Frames>,
    /// The first level's page, then all others'. They stay until the end.
    tables: Vec<u64>,
}

impl Space {
    pub fn new(frames: Arc<dyn Frames>) -> Result<Space, Error> {
        let mut s = Space { frames, tables: Vec::new() };
        s.table()?;
        Ok(s)
    }

    /// The first level's page.
    pub fn top(&self) -> u64 {
        self.tables[0]
    }

    /// Puts `frames` at `address`. What was there is replaced: the kernel
    /// has unbound it before. With an error nothing is there.
    pub fn bind(&mut self, address: u64, frames: &[u64], flags: u32) -> Result<(), Error> {
        let end = address.checked_add(frames.len() as u64 * PAGE);
        if address % PAGE != 0 || end.is_none_or(|e| e > 1 << BITS) || frames.iter().any(|f| f & !ADDRESS != 0) {
            return Err(Error::Invalid("an address"));
        }
        // All tables first, so that nothing has to be undone.
        for (at, _) in parts(address, frames.len() as u64) {
            self.leaf(at, true)?;
        }
        let kind = if flags & BIND_UNCACHED != 0 { UNCACHED } else { 0 };
        let more = THERE | kind | if flags & BIND_WRITE != 0 { WRITE } else { 0 };
        let mut left = frames.iter();
        for (at, pages) in parts(address, frames.len() as u64) {
            let entries = left.by_ref().take(pages as usize).map(|f| f | more);
            self.fill(at, entries)?;
        }
        Ok(())
    }

    /// Takes the pages away. The engines may know them still.
    pub fn unbind(&mut self, address: u64, pages: u64) {
        for (at, pages) in parts(address, pages) {
            if self.leaf(at, false).is_ok() {
                let _ = self.fill(at, core::iter::repeat_n(0, pages as usize));
            }
        }
    }

    /// Makes the page at `address` one of zeros if nothing is there: the
    /// engine reads ahead of the commands it runs, up to 512 bytes past their
    /// end (vol 2a "MI_BATCH_BUFFER_START"), and must find something.
    pub fn pad(&mut self, address: u64) -> Result<(), Error> {
        if address >> BITS != 0 {
            return Ok(());
        }
        let slot = self.leaf(address, true)? + index(address, 0) * 8;
        if self.frames.read(slot) & THERE == 0 {
            self.fill(address, [NOTHING | THERE].into_iter())?;
        }
        Ok(())
    }

    /// Writes entries that lie in one table, from `address`'s on.
    fn fill(&mut self, address: u64, entries: impl Iterator<Item = u64>) -> Result<(), Error> {
        let slot = self.leaf(address, false)? + index(address, 0) * 8;
        let mut bytes = 0;
        for e in entries {
            self.frames.write(slot + bytes, e);
            bytes += 8;
        }
        self.frames.flush(slot, bytes);
        Ok(())
    }

    /// The last level's page for `address`; without it, makes it or fails.
    fn leaf(&mut self, address: u64, make: bool) -> Result<u64, Error> {
        let mut table = self.tables[0];
        for level in [3, 2, 1] {
            let slot = table + index(address, level) * 8;
            let entry = self.frames.read(slot);
            table = if entry & THERE != 0 {
                entry & ADDRESS
            } else if make {
                let new = self.table()?;
                self.frames.write(slot, new | WRITE | THERE);
                self.frames.flush(slot, 8);
                new
            } else {
                return Err(Error::Invalid("nothing there"));
            };
        }
        Ok(table)
    }

    fn table(&mut self) -> Result<u64, Error> {
        self.tables.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let new = self.frames.take().ok_or(Error::NoMemory)?;
        if new & !ADDRESS != 0 {
            self.frames.give(new);
            return Err(Error::NoMemory);
        }
        self.frames.flush(new, PAGE);
        self.tables.push(new);
        Ok(new)
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        for t in self.tables.drain(..) {
            self.frames.give(t);
        }
    }
}

/// Which of a table's 512 entries; level 0 has the pages.
fn index(address: u64, level: u32) -> u64 {
    address >> (12 + 9 * level) & 511
}

/// A range by the last-level tables it lies in: address, pages.
fn parts(mut address: u64, mut pages: u64) -> impl Iterator<Item = (u64, u64)> {
    core::iter::from_fn(move || {
        let here = pages.min(512 - index(address, 0));
        let part = (here > 0).then_some((address, here));
        address += here * PAGE;
        pages -= here;
        part
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::Memory;

    /// What the engine finds at `address`, as the manual walks.
    fn walk(m: &Memory, s: &Space, address: u64) -> Option<u64> {
        let mut table = s.top();
        for level in [3, 2, 1, 0] {
            let e = m.read(table + index(address, level) * 8);
            if e & 1 == 0 {
                return None;
            }
            if level == 0 {
                return Some(e);
            }
            table = e & ADDRESS;
        }
        None
    }

    #[test]
    fn bound_read_and_taken_away() {
        let m = Memory::new();
        let mut s = Space::new(m.clone()).unwrap();
        // Over the edges of a last and of a second-level table.
        let at = (1 << 39) - 3 * PAGE;
        let frames: Vec<u64> = (1..=600).map(|i| i << 13).collect();
        s.bind(at, &frames, BIND_WRITE).unwrap();
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(walk(&m, &s, at + i as u64 * PAGE), Some(f | 3));
        }
        assert_eq!((walk(&m, &s, at - PAGE), walk(&m, &s, at + 600 * PAGE)), (None, None));
        s.unbind(at + PAGE, 598);
        assert_eq!(walk(&m, &s, at), Some(frames[0] | 3));
        assert_eq!(walk(&m, &s, at + PAGE), None);
        assert_eq!(walk(&m, &s, at + 599 * PAGE), Some(frames[599] | 3));
        s.bind(at, &frames[..1], BIND_UNCACHED).unwrap();
        assert_eq!(walk(&m, &s, at), Some(frames[0] | 1 | 3 << 3));
        assert!(m.unflushed().is_empty());
        drop(s);
        assert_eq!(m.taken(), 0);
    }

    #[test]
    fn the_page_after_commands() {
        let m = Memory::new();
        let mut s = Space::new(m.clone()).unwrap();
        s.bind(0x20_0000, &[0x5000], 0).unwrap();
        s.pad(0x20_0000).unwrap();
        s.pad(0x20_1000).unwrap();
        s.pad(1 << BITS).unwrap();
        assert_eq!((walk(&m, &s, 0x20_0000), walk(&m, &s, 0x20_1000)), (Some(0x5001), Some(NOTHING | THERE)));
        s.bind(0x20_1000, &[0x6000], 0).unwrap();
        assert_eq!(walk(&m, &s, 0x20_1000), Some(0x6001));
    }

    #[test]
    fn without_memory() {
        let m = Memory::new();
        for room in 0..5 {
            m.room(room);
            let Ok(mut s) = Space::new(m.clone()) else {
                assert_eq!(room, 0);
                continue;
            };
            let bound = s.bind(0x1000, &[0x5000], 0);
            assert_eq!(bound.is_ok(), room == 4);
            assert_eq!(walk(&m, &s, 0x1000).is_some(), room == 4);
        }
        assert_eq!(m.taken(), 0);
    }
}
