//! Device memory mapped for a while: a part of a BAR, with a cache kind,
//! until the [`Mapping`] is dropped. (`vmm::map_mmio` maps for good.)
//!
//! The addresses come from a window of the kernel's own and are used again.
//! An unmapped page follows every mapping. A large mapping is placed so that
//! large pages can map it.

use super::PAGE_SIZE;
use super::vmm::{self, Cache, PageSize};
use crate::arch::cpu;
use crate::sync::SpinLock;
use alloc::vec::Vec;

pub const WINDOW_BASE: u64 = vmm::MMIO_END;
pub const WINDOW_END: u64 = 0xFFFF_D000_0000_0000;

/// The window's free addresses.
struct Window {
    /// Start and end of each free range, in order; no two touch. There is at
    /// most one more than there are mappings, and room for them is made when
    /// a mapping is, so that giving one back needs no memory.
    free: Vec<(u64, u64)>,
    mappings: usize,
}

static WINDOW: SpinLock<Window> = SpinLock::new(Window { free: Vec::new(), mappings: 0 });

impl Window {
    /// Takes `len` bytes whose address is `phys` modulo `align`.
    fn take(&mut self, phys: u64, len: u64, align: u64) -> Option<u64> {
        // This mapping, and the range that may be left on either side.
        let room = (self.mappings + 2).saturating_sub(self.free.len());
        self.free.try_reserve(room).ok()?;
        if self.mappings == 0 && self.free.is_empty() {
            self.free.push((WINDOW_BASE, WINDOW_END));
        }
        let (i, at) = self.free.iter().enumerate().find_map(|(i, &(start, end))| {
            let at = start + (phys.wrapping_sub(start) & (align - 1));
            (at < end && end - at >= len).then_some((i, at))
        })?;
        let (start, end) = self.free[i];
        let after = (at + len, end);
        match (at > start, after.0 < end) {
            (true, true) => {
                self.free[i].1 = at;
                self.free.insert(i + 1, after);
            }
            (true, false) => self.free[i].1 = at,
            (false, true) => self.free[i] = after,
            (false, false) => drop(self.free.remove(i)),
        }
        self.mappings += 1;
        Some(at)
    }

    fn give_back(&mut self, start: u64, end: u64) {
        let i = self.free.partition_point(|r| r.0 < start);
        let before = i > 0 && self.free[i - 1].1 == start;
        let after = i < self.free.len() && self.free[i].0 == end;
        match (before, after) {
            (true, true) => self.free[i - 1].1 = self.free.remove(i).1,
            (true, false) => self.free[i - 1].1 = end,
            (false, true) => self.free[i].0 = start,
            (false, false) => self.free.insert(i, (start, end)),
        }
        self.mappings -= 1;
    }
}

/// Mappings there are, and the free ranges between them (for the self-tests).
pub fn window_stats() -> (usize, usize) {
    let w = WINDOW.lock();
    (w.mappings, w.free.len())
}

/// Device memory mapped into the kernel until this is dropped. It must not be
/// made or dropped with a spinlock held: giving it back waits for the other
/// processors.
pub struct Mapping {
    address: u64,
    len: u64,
}

impl Mapping {
    /// Maps `len` bytes of physical memory from `phys` on. None for no bytes,
    /// for addresses beyond what a page table holds, or when memory for the
    /// page tables is short.
    pub fn new(phys: u64, len: u64, cache: Cache) -> Option<Mapping> {
        let end = phys.checked_add(len)?.checked_next_multiple_of(PAGE_SIZE)?;
        if len == 0 || end > vmm::ADDR_MASK + PAGE_SIZE {
            return None;
        }
        let first = phys & !(PAGE_SIZE - 1);
        let bytes = end - first;
        let align = [PageSize::Size1G, PageSize::Size2M]
            .into_iter()
            .find(|&s| bytes >= s.bytes() && (s != PageSize::Size1G || cpu::features().pages_1g))
            .map_or(PAGE_SIZE, PageSize::bytes);
        let start = WINDOW.lock().take(first, bytes + PAGE_SIZE, align)?;
        // From here on dropping it gives everything back.
        let mapping = Mapping { address: start + phys % PAGE_SIZE, len };
        if vmm::map_device(start, first, bytes, cache).is_err() {
            return None;
        }
        Some(mapping)
    }

    /// Kernel address of the first byte.
    pub fn address(&self) -> u64 {
        self.address
    }

    /// Bytes mapped.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Leaves it mapped for good; its address.
    pub fn keep(self) -> u64 {
        core::mem::ManuallyDrop::new(self).address
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        let start = self.address & !(PAGE_SIZE - 1);
        let end = (self.address + self.len).next_multiple_of(PAGE_SIZE);
        vmm::unmap_device(start, end - start);
        // Only now may another mapping have the addresses.
        WINDOW.lock().give_back(start, end + PAGE_SIZE);
    }
}
