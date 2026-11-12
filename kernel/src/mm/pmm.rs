//! Physical memory manager: one bit per 4 KiB frame (1 = in use).

use super::{PAGE_SIZE, phys_to_virt};
use crate::sync::SpinLock;
use core::ptr::null_mut;
use opos_bootinfo::{MemoryKind, MemoryRegion};

/// Frames below 1 MiB are never handed out by the general allocator; they
/// are kept for SMP start-up trampolines and legacy firmware structures.
const LOW_FRAMES: usize = 256;

struct Pmm {
    bitmap: *mut u64,
    words: usize,
    frames: usize,
    free: usize,
    managed: usize,
    hint: usize,
}

// SAFETY: the bitmap is only touched with the lock held.
unsafe impl Send for Pmm {}

static PMM: SpinLock<Pmm> =
    SpinLock::new(Pmm { bitmap: null_mut(), words: 0, frames: 0, free: 0, managed: 0, hint: 0 });

impl Pmm {
    fn word(&self, i: usize) -> u64 {
        // SAFETY: callers keep `i < words`.
        unsafe { self.bitmap.add(i).read() }
    }

    fn set_word(&mut self, i: usize, v: u64) {
        // SAFETY: callers keep `i < words`.
        unsafe { self.bitmap.add(i).write(v) }
    }

    fn is_used(&self, frame: usize) -> bool {
        self.word(frame / 64) & (1 << (frame % 64)) != 0
    }

    fn mark_used(&mut self, frame: usize) {
        let w = self.word(frame / 64);
        self.set_word(frame / 64, w | (1 << (frame % 64)));
    }

    fn mark_free(&mut self, frame: usize) {
        let w = self.word(frame / 64);
        self.set_word(frame / 64, w & !(1 << (frame % 64)));
    }

    /// Frees every whole frame in `[base, base + len)`; returns how many
    /// frames changed from used to free.
    fn release_range(&mut self, base: u64, len: u64) -> usize {
        let first = base.div_ceil(PAGE_SIZE) as usize;
        let last = ((base + len) / PAGE_SIZE) as usize;
        let mut n = 0;
        for f in first.max(LOW_FRAMES)..last.min(self.frames) {
            if self.is_used(f) {
                self.mark_free(f);
                n += 1;
            }
        }
        self.free += n;
        self.managed += n;
        n
    }
}

pub fn init(regions: &[MemoryRegion]) {
    let top = regions
        .iter()
        .filter(|r| r.kind == MemoryKind::USABLE || r.kind == MemoryKind::BOOT_RECLAIMABLE)
        .map(|r| r.end())
        .max()
        .unwrap_or(0);
    let frames = (top / PAGE_SIZE) as usize;
    let words = frames.div_ceil(64).max(1);
    let bitmap_bytes = (words * 8) as u64;
    let bitmap_pages = bitmap_bytes.div_ceil(PAGE_SIZE);
    let home = regions
        .iter()
        .find(|r| r.kind == MemoryKind::USABLE && r.base >= 0x10_0000 && r.len >= bitmap_pages * PAGE_SIZE)
        .expect("no usable memory region can hold the frame bitmap");

    let mut p = PMM.lock();
    p.bitmap = phys_to_virt(home.base) as *mut u64;
    p.words = words;
    p.frames = frames;
    p.free = 0;
    p.managed = 0;
    p.hint = 0;
    for i in 0..words {
        p.set_word(i, u64::MAX);
    }
    for r in regions.iter().filter(|r| r.kind == MemoryKind::USABLE) {
        p.release_range(r.base, r.len);
    }
    // The bitmap occupies the start of its region.
    let first = (home.base / PAGE_SIZE) as usize;
    for f in first..first + bitmap_pages as usize {
        if !p.is_used(f) {
            p.mark_used(f);
            p.free -= 1;
            p.managed -= 1;
        }
    }
}

/// Allocates one frame; returns its physical address.
pub fn alloc_frame() -> Option<u64> {
    let mut p = PMM.lock();
    if p.free == 0 {
        return None;
    }
    for i in 0..p.words {
        let w = (p.hint + i) % p.words;
        let word = p.word(w);
        if word != u64::MAX {
            let bit = (!word).trailing_zeros() as usize;
            let frame = w * 64 + bit;
            p.set_word(w, word | (1 << bit));
            p.free -= 1;
            p.hint = w;
            return Some(frame as u64 * PAGE_SIZE);
        }
    }
    None
}

/// Allocates one zero-filled frame.
pub fn alloc_frame_zeroed() -> Option<u64> {
    let f = alloc_frame()?;
    // SAFETY: the frame is RAM in the direct map and now owned by the caller.
    unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE_SIZE as usize) };
    Some(f)
}

/// Allocates `count` physically contiguous frames whose first frame number
/// is a multiple of `align` frames.
pub fn alloc_contiguous(count: usize, align: usize) -> Option<u64> {
    if count == 0 {
        return None;
    }
    let align = align.max(1);
    let mut p = PMM.lock();
    if p.free < count {
        return None;
    }
    let mut start = LOW_FRAMES.next_multiple_of(align);
    while start + count <= p.frames {
        match (start..start + count).find(|&f| p.is_used(f)) {
            None => {
                for f in start..start + count {
                    p.mark_used(f);
                }
                p.free -= count;
                return Some(start as u64 * PAGE_SIZE);
            }
            Some(used) => start = (used + 1).next_multiple_of(align),
        }
    }
    None
}

pub fn free_frame(phys: u64) {
    free_contiguous(phys, 1);
}

pub fn free_contiguous(phys: u64, count: usize) {
    let mut p = PMM.lock();
    let first = (phys / PAGE_SIZE) as usize;
    assert!(phys % PAGE_SIZE == 0 && first >= LOW_FRAMES && first + count <= p.frames, "freeing invalid frame {phys:#x}");
    for f in first..first + count {
        assert!(p.is_used(f), "double free of frame {:#x}", f as u64 * PAGE_SIZE);
        p.mark_free(f);
    }
    p.free += count;
    p.hint = p.hint.min(first / 64);
}

/// Returns all regions of `kind` to the free pool; returns bytes reclaimed.
pub fn reclaim(regions: &[MemoryRegion], kind: MemoryKind) -> u64 {
    let mut p = PMM.lock();
    let mut frames = 0;
    for r in regions.iter().filter(|r| r.kind == kind) {
        frames += p.release_range(r.base, r.len);
    }
    frames as u64 * PAGE_SIZE
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Bytes of RAM managed by the allocator.
    pub managed: u64,
    pub free: u64,
}

pub fn stats() -> Stats {
    let p = PMM.lock();
    Stats { managed: p.managed as u64 * PAGE_SIZE, free: p.free as u64 * PAGE_SIZE }
}
