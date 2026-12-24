//! The global page table, which the screen and the rings use.

use crate::Mmio;
use crate::lock::Lock;
use crate::regs::{GLOBAL_FLUSH, GLOBAL_PAGES, GLOBAL_TABLE};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Range;
use opos_gputypes::Error;

const PAGE: u64 = 4096;
/// Addresses of pages have this many bits (vol 6 p.25).
pub const ADDRESS_BITS: u32 = 39;
/// The pages this driver uses. The firmware's picture lies at the aperture's
/// start, far below both: its entries are never written.
const PLACES: Range<u32> = GLOBAL_PAGES / 2..GLOBAL_PAGES;
/// Those for rings, whose addresses are below 512 MB (vol 2c-2 p.1128).
const RINGS: Range<u32> = 1 << 16..1 << 17;
/// Pages a picture's address is a multiple of, and entries more than it has
/// that the display reads past its end (Rocket Lake vol 2 p.53 asks for 64 KB
/// and two; the planes' pages name nothing, 256 KB keep every tiling open).
const SCREEN_ALIGN: u32 = 64;
const SCREEN_MORE: u32 = 2;
/// A page nobody has after each mapping: what runs out of one is noticed.
const GAP: u32 = 1;

/// An address in use, in pages, with all its entries.
struct Taken {
    at: u32,
    entries: u32,
}

/// The global table (20). Works without `Xe::start`, for the screen.
pub struct GlobalTable {
    mmio: Arc<dyn Mmio>,
    /// In the order of addresses.
    taken: Lock<Vec<Taken>>,
}

impl GlobalTable {
    pub fn over(mmio: Arc<dyn Mmio>) -> Arc<GlobalTable> {
        Arc::new(GlobalTable { mmio, taken: Lock::new(Vec::new()) })
    }

    /// The address.
    pub fn map(&self, frames: &[u64], screen: bool) -> Result<u32, Error> {
        if screen { self.enter(frames, PLACES, SCREEN_ALIGN, SCREEN_MORE) } else { self.enter(frames, PLACES, 1, 0) }
    }

    /// The address of a ring.
    pub(crate) fn map_ring(&self, frames: &[u64]) -> Result<u32, Error> {
        self.enter(frames, RINGS, 1, 0)
    }

    fn enter(&self, frames: &[u64], places: Range<u32>, align: u32, more: u32) -> Result<u32, Error> {
        let last = *frames.last().ok_or(Error::Invalid("no pages"))?;
        if frames.iter().any(|f| f % PAGE != 0 || f >> ADDRESS_BITS != 0) {
            return Err(Error::Invalid("a page the engine cannot reach"));
        }
        let entries = u32::try_from(frames.len()).ok().and_then(|n| n.checked_add(more)).filter(|n| *n < GLOBAL_PAGES).ok_or(Error::NoMemory)?;
        let mut taken = self.taken.lock();
        taken.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let at = place(&taken, places, entries, align).ok_or(Error::NoMemory)?;
        for (i, frame) in frames.iter().chain(core::iter::repeat_n(&last, more as usize)).enumerate() {
            self.set(at + i as u32, frame | 1);
        }
        self.flush();
        let i = taken.partition_point(|t| t.at < at);
        taken.insert(i, Taken { at, entries });
        Ok(at << 12)
    }

    pub fn unmap(&self, address: u32, pages: u32) {
        let mut taken = self.taken.lock();
        let Some(i) = taken.iter().position(|t| t.at == address >> 12 && t.entries >= pages) else { return };
        let gone = taken.remove(i);
        for at in gone.at..gone.at + gone.entries {
            self.set(at, 0);
        }
        self.flush();
    }

    /// Writes an entry (vol 6 p.24) in halves; it is there only while both
    /// are right.
    fn set(&self, at: u32, entry: u64) {
        let reg = GLOBAL_TABLE + at * 8;
        self.mmio.write(reg, 0);
        self.mmio.write(reg + 4, (entry >> 32) as u32);
        if entry != 0 {
            self.mmio.write(reg, entry as u32);
        }
    }

    /// Has the chip forget what it knows of the table, once the entries are
    /// there: reading one back waits for them.
    fn flush(&self) {
        self.mmio.read(GLOBAL_TABLE + PLACES.start * 8);
        self.mmio.write(GLOBAL_FLUSH, 1);
        self.mmio.read(GLOBAL_FLUSH);
    }
}

/// The highest free place for `entries` among `places`.
fn place(taken: &[Taken], places: Range<u32>, entries: u32, align: u32) -> Option<u32> {
    let mut end = places.end;
    for t in taken.iter().rev().filter(|t| places.contains(&t.at)).map(Some).chain([None]) {
        let start = t.map_or(places.start, |t| t.at + t.entries);
        let at = end.checked_sub(entries + GAP).map(|a| a & !(align - 1));
        if let Some(at) = at.filter(|a| *a >= start) {
            return Some(at);
        }
        end = t.map_or(end, |t| t.at);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::Recorder;
    use alloc::vec;

    #[test]
    fn an_entry_and_its_flush() {
        let r = Recorder::new();
        let t = GlobalTable::over(r.clone());
        let at = t.map(&[0x12_3456_7000], false).unwrap();
        let reg = GLOBAL_TABLE + (at >> 12) * 8;
        assert_eq!(r.writes(), [(reg, 0), (reg + 4, 0x12), (reg, 0x3456_7001), (GLOBAL_FLUSH, 1)]);
        t.unmap(at, 1);
        assert_eq!(r.writes(), [(reg, 0), (reg + 4, 0), (GLOBAL_FLUSH, 1)]);
        t.unmap(at, 1);
        assert_eq!(r.writes(), []);
    }

    /// What is mapped never overlaps, stays off the firmware's entries, and
    /// what was let go is found again.
    #[test]
    fn places() {
        let t = GlobalTable::over(Recorder::new());
        let mut all: Vec<(u32, u32)> = Vec::new();
        let mut seed = 7u32;
        for i in 0..2000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let pages = (seed >> 8) % 300 + 1;
            let (screen, ring) = (seed >> 24 & 1 == 1, seed >> 25 & 3 == 0);
            if i % 3 == 2 {
                let (at, pages) = all.swap_remove(seed as usize % all.len());
                t.unmap(at, pages);
                continue;
            }
            let frames = vec![0x1000; pages as usize];
            let at = if ring { t.map_ring(&frames) } else { t.map(&frames, screen) }.unwrap();
            assert!(if ring { RINGS } else { PLACES }.contains(&(at >> 12)) && (ring || !screen || at % (256 << 10) == 0));
            let over = |b: &(u32, u32)| (at >> 12) < (b.0 >> 12) + b.1 && b.0 >> 12 < (at >> 12) + pages;
            assert!(!all.iter().any(over));
            all.push((at, pages));
        }
        for (at, pages) in all.drain(..) {
            t.unmap(at, pages);
        }
        assert!(t.map(&vec![0x1000; (PLACES.len() as u32 - GAP) as usize], false).is_ok());
        assert_eq!(t.map(&[0x1000], false), Err(Error::NoMemory));
        assert!(t.map_ring(&vec![0x1000; (RINGS.len() as u32 - GAP) as usize]).is_ok_and(|at| at == 1 << 28));
        assert_eq!(t.map_ring(&[0x1000]), Err(Error::NoMemory));
    }

    #[test]
    fn what_it_refuses() {
        let r = Recorder::new();
        let t = GlobalTable::over(r.clone());
        assert!(t.map(&[], false).is_err());
        assert!(t.map(&[0x1234], false).is_err());
        assert!(t.map(&[1 << ADDRESS_BITS], false).is_err());
        assert_eq!(r.writes(), []);
    }
}
