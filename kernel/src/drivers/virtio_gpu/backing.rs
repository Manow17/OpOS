//! A scan-out's memory: a list of pieces, so that a new size does not fail
//! for want of one free block.
//!
//! Large blocks are taken while there are any, then single pages. The list
//! is kept as the device reads it (`virtio_gpu_mem_entry`: address, length,
//! padding), in pages of its own: a 3840x2160 screen in single pages has
//! 8,100 entries. One piece is used through the direct map; several are
//! mapped side by side in a window of the kernel's address space.

use crate::drivers::dma::DmaBuffer;
use crate::mm::vmm::{self, PageSize};
use crate::mm::{PAGE_SIZE, phys_to_virt, pmm};
use crate::smp;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The window: [`SLOTS`] places of [`SLOT_BYTES`], above the kernel stacks'
/// region. A place's page tables stay for the next that uses it.
const WINDOW: u64 = 0xFFFF_E800_0000_0000;
const SLOT_BYTES: u64 = 1 << 30;
const SLOTS: u32 = 64;
/// A bit for each place in use.
static USED: AtomicU64 = AtomicU64::new(0);

/// Bytes of one entry of the list, and how many a page holds.
const ENTRY: usize = 16;
const ENTRIES: usize = PAGE_SIZE as usize / ENTRY;
/// The smallest block looked for before single pages are taken (each search
/// walks the whole frame bitmap).
const SMALLEST_BLOCK: usize = 256;

/// For the self-tests: every page is a piece of its own, and no two follow
/// each other in memory.
pub static IN_SINGLE_PAGES: AtomicBool = AtomicBool::new(false);

pub struct Backing {
    /// The entries, [`ENTRIES`] a page.
    list: Vec<DmaBuffer>,
    /// Entries in use.
    pieces: usize,
    pages: usize,
    base: u64,
    /// Its place in the window, if it is mapped there.
    slot: Option<u32>,
}

impl Backing {
    /// `bytes` rounded up to whole pages, all zero. None if memory is short.
    pub fn new(bytes: usize) -> Option<Backing> {
        let pages = bytes.div_ceil(PAGE_SIZE as usize).max(1);
        if pages as u64 * PAGE_SIZE > SLOT_BYTES || !pmm::user_headroom(pages + pages / ENTRIES + 1) {
            return None;
        }
        // Whatever is in the list goes back when this is dropped early.
        let mut b = Backing { list: Vec::new(), pieces: 0, pages: 0, base: 0, slot: None };
        let single = IN_SINGLE_PAGES.load(Ordering::Relaxed);
        let mut block = if single { 0 } else { pages };
        while b.pages < pages {
            let left = pages - b.pages;
            block = block.min(left);
            if block >= SMALLEST_BLOCK || (block == pages && !single) {
                match pmm::alloc_contiguous(block, 1) {
                    Some(at) => b.push(at, block)?,
                    None => block /= 2,
                }
            } else if single && left >= 2 {
                let (first, second) = (pmm::alloc_frame()?, pmm::alloc_frame());
                if let Some(second) = second {
                    b.push(second, 1).or_else(|| {
                        pmm::free_frame(first);
                        None
                    })?;
                }
                b.push(first, 1)?;
            } else {
                b.push(pmm::alloc_frame()?, 1)?;
            }
        }
        for (at, len) in b.pieces() {
            // SAFETY: frames just taken, in the direct map.
            unsafe { core::ptr::write_bytes(phys_to_virt(at) as *mut u8, 0, len as usize) };
        }
        b.map()?;
        Some(b)
    }

    /// Adds `pages` frames at `at`, to the last piece if they follow it.
    /// They are freed if there is no room for the entry.
    fn push(&mut self, at: u64, pages: usize) -> Option<()> {
        let len = pages as u64 * PAGE_SIZE;
        if self.pieces > 0 {
            let (last, n) = self.piece(self.pieces - 1);
            if last + u64::from(n) == at && !IN_SINGLE_PAGES.load(Ordering::Relaxed) {
                self.write(self.pieces - 1, last, u64::from(n) + len);
                self.pages += pages;
                return Some(());
            }
        }
        if self.pieces == self.list.len() * ENTRIES {
            let page = self.list.try_reserve(1).ok().and_then(|()| DmaBuffer::new(PAGE_SIZE as usize));
            let Some(page) = page else {
                pmm::free_contiguous(at, pages);
                return None;
            };
            self.list.push(page);
        }
        self.pieces += 1;
        self.write(self.pieces - 1, at, len);
        self.pages += pages;
        Some(())
    }

    fn write(&self, i: usize, at: u64, len: u64) {
        let (page, o) = (&self.list[i / ENTRIES], i % ENTRIES * ENTRY);
        page.write::<u64>(o, at);
        page.write::<u32>(o + 8, len as u32); // a slot's bytes fit
    }

    fn piece(&self, i: usize) -> (u64, u32) {
        let (page, o) = (&self.list[i / ENTRIES], i % ENTRIES * ENTRY);
        (page.read(o), page.read(o + 8))
    }

    /// Each piece's physical address and bytes.
    fn pieces(&self) -> impl Iterator<Item = (u64, u32)> + '_ {
        (0..self.pieces).map(|i| self.piece(i))
    }

    /// Makes the pieces one range of addresses.
    fn map(&mut self) -> Option<()> {
        if self.pieces == 1 {
            self.base = phys_to_virt(self.piece(0).0);
            return Some(());
        }
        let taken = USED.try_update(Ordering::AcqRel, Ordering::Relaxed, |u| (u != u64::MAX).then(|| u | (u + 1))).ok()?;
        let slot = taken.trailing_ones();
        debug_assert!(slot < SLOTS);
        self.slot = Some(slot);
        self.base = WINDOW + u64::from(slot) * SLOT_BYTES;
        // Not global: one flush of every other translation takes them back.
        let flags = vmm::flags::WRITABLE | vmm::nx();
        let mut to = self.base;
        for (at, len) in self.pieces() {
            for page in (0..u64::from(len)).step_by(PAGE_SIZE as usize) {
                vmm::map(to, at + page, PageSize::Size4K, flags).ok()?;
                to += PAGE_SIZE;
            }
        }
        Some(())
    }

    /// Kernel address of the first byte.
    pub fn base(&self) -> u64 {
        self.base
    }

    /// How many pieces the device is told of.
    pub fn count(&self) -> usize {
        self.pieces
    }

    /// The list as the device reads it: address and length of each part.
    pub fn list(&self) -> impl ExactSizeIterator<Item = (u64, u32)> + '_ {
        let last = self.list.len() - 1;
        self.list.iter().enumerate().map(move |(i, page)| (page.phys(), (if i < last { ENTRIES } else { self.pieces - last * ENTRIES } * ENTRY) as u32))
    }
}

impl Drop for Backing {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            let end = self.base + self.pages as u64 * PAGE_SIZE;
            for v in (self.base..end).step_by(PAGE_SIZE as usize) {
                // SAFETY: an entry of this backing's own place in the
                // window (missing after a mapping that failed half way);
                // nothing uses the memory any more.
                unsafe {
                    match vmm::pte_ptr(vmm::kernel_pml4(), v, false) {
                        Ok(e) => e.write_volatile(0),
                        Err(_) => break,
                    }
                }
            }
            smp::tlb_shootdown(smp::FLUSH_ALL);
            USED.fetch_and(!(1 << slot), Ordering::AcqRel);
        }
        for (at, len) in self.pieces() {
            pmm::free_contiguous(at, (u64::from(len) / PAGE_SIZE) as usize);
        }
    }
}
