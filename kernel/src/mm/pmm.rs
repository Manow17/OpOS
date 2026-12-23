//! Physical memory manager: one bit per 4 KiB frame (1 = in use).

use super::{PAGE_SIZE, phys_to_virt};
use crate::sync::SpinLock;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};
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

impl Pmm {
    /// Frames kept back for the kernel: allocations made on behalf of user
    /// programs fail once free memory would drop to this level, so the
    /// kernel heap, kernel stacks and clean-up paths always find memory.
    fn reserve(&self) -> usize {
        1024 + self.managed / 32 // 4 MiB plus about 3% of RAM
    }

    fn take_one(&mut self) -> Option<u64> {
        for i in 0..self.words {
            let w = (self.hint + i) % self.words;
            let word = self.word(w);
            if word != u64::MAX {
                let bit = (!word).trailing_zeros() as usize;
                let frame = w * 64 + bit;
                self.set_word(w, word | (1 << bit));
                self.free -= 1;
                self.hint = w;
                return Some(frame as u64 * PAGE_SIZE);
            }
        }
        None
    }
}

/// True if `frames` more frames can be used on behalf of user programs
/// without eating into the kernel reserve.
pub fn user_headroom(frames: usize) -> bool {
    let p = PMM.lock();
    p.free >= p.reserve().saturating_add(frames)
}

static USER_TABLES: AtomicUsize = AtomicUsize::new(0);

/// Records page tables created (positive) or freed (negative) for user
/// address spaces.
pub fn note_user_tables(delta: isize) {
    if delta >= 0 {
        USER_TABLES.fetch_add(delta as usize, Ordering::Relaxed);
    } else {
        USER_TABLES.fetch_sub(delta.unsigned_abs(), Ordering::Relaxed);
    }
}

/// Frames that user memory may be committed against in total (there is no
/// page file): every frame except the kernel reserve and what the kernel
/// itself holds right now (heap, kernel stacks, FPU areas, tables). User
/// pages and user page tables are what commitments are charged for, so
/// they count as available.
pub fn commit_limit_frames() -> usize {
    let p = PMM.lock();
    let user = USER_FRAMES.load(Ordering::Relaxed) + USER_TABLES.load(Ordering::Relaxed);
    (p.free + user).saturating_sub(p.reserve())
}

/// Allocates one frame; returns its physical address.
pub fn alloc_frame() -> Option<u64> {
    let mut p = PMM.lock();
    if p.free == 0 {
        return None;
    }
    p.take_one()
}

/// Allocates one zero-filled frame for user memory or user page tables,
/// unless free memory is down to the kernel reserve.
pub fn alloc_frame_for_user() -> Option<u64> {
    let f = {
        let mut p = PMM.lock();
        if p.free <= p.reserve() {
            return None;
        }
        p.take_one()?
    };
    // SAFETY: the frame is RAM in the direct map and now owned by the caller.
    unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE_SIZE as usize) };
    Some(f)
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
    alloc_contiguous_below(count, align, u64::MAX)
}

/// Like [`alloc_contiguous`], but the whole run lies below physical address
/// `limit` (for devices that can only address the low 4 GiB).
pub fn alloc_contiguous_below(count: usize, align: usize, limit: u64) -> Option<u64> {
    if count == 0 {
        return None;
    }
    let align = align.max(1);
    let mut p = PMM.lock();
    if p.free < count {
        return None;
    }
    let end = p.frames.min((limit / PAGE_SIZE).min(usize::MAX as u64) as usize);
    let mut start = LOW_FRAMES.next_multiple_of(align);
    while start + count <= end {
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

// ------------------------------------------------- user frame refcounts ----
// Frames mapped into user address spaces are reference counted, so pages
// can be shared (copy-on-write image pages) and freed when the last mapping
// goes away. Kernel-only frames do not use these counters.

static REFS: AtomicPtr<AtomicU32> = AtomicPtr::new(null_mut());
static REF_FRAMES: AtomicUsize = AtomicUsize::new(0);
static USER_FRAMES: AtomicUsize = AtomicUsize::new(0);

/// Allocates the reference-count table. Call once after `init`.
pub fn init_refcounts() {
    let frames = PMM.lock().frames;
    let pages = (frames * 4).div_ceil(PAGE_SIZE as usize);
    let phys = alloc_contiguous(pages, 1).expect("out of memory for frame reference counts");
    // SAFETY: freshly allocated frames in the direct map.
    unsafe { core::ptr::write_bytes(phys_to_virt(phys) as *mut u8, 0, pages * PAGE_SIZE as usize) };
    REF_FRAMES.store(frames, Ordering::Relaxed);
    REFS.store(phys_to_virt(phys) as *mut AtomicU32, Ordering::Release);
}

fn refs(phys: u64) -> &'static AtomicU32 {
    let i = (phys / PAGE_SIZE) as usize;
    assert!(i < REF_FRAMES.load(Ordering::Relaxed), "frame {phys:#x} outside the reference table");
    // SAFETY: the table has one counter per frame and lives forever.
    unsafe { &*REFS.load(Ordering::Acquire).add(i) }
}

/// A zeroed frame for user memory, with a reference count of 1. Fails once
/// free memory is down to the kernel reserve.
pub fn alloc_user_frame() -> Option<u64> {
    let f = alloc_frame_for_user()?;
    refs(f).store(1, Ordering::Release);
    USER_FRAMES.fetch_add(1, Ordering::Relaxed);
    Some(f)
}

/// Like [`alloc_user_frame`], with the frame below physical address
/// `limit` (memory that a program and a device share).
pub fn alloc_user_frame_below(limit: u64) -> Option<u64> {
    if limit == u64::MAX {
        return alloc_user_frame();
    }
    if !user_headroom(1) {
        return None;
    }
    let f = alloc_contiguous_below(1, 1, limit)?;
    // SAFETY: the frame is RAM in the direct map and now owned by the caller.
    unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE_SIZE as usize) };
    refs(f).store(1, Ordering::Release);
    USER_FRAMES.fetch_add(1, Ordering::Relaxed);
    Some(f)
}

/// Adds a reference to a user frame (one that has at least one already).
/// Returns false, changing nothing, if the counter is saturated. (Each
/// reference is a page-table entry, so that takes 32 GiB of page tables.)
#[must_use]
pub fn get_frame(phys: u64) -> bool {
    let r = refs(phys).try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
        assert!(old > 0, "new reference to free frame {phys:#x}");
        old.checked_add(1).filter(|&n| n < u32::MAX)
    });
    r.is_ok()
}

/// Drops a reference to a user frame; the last one frees it.
pub fn put_frame(phys: u64) {
    let old = refs(phys).fetch_sub(1, Ordering::AcqRel);
    assert!(old > 0, "reference count underflow on frame {phys:#x}");
    if old == 1 {
        free_frame(phys);
        USER_FRAMES.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn frame_refs(phys: u64) -> u32 {
    refs(phys).load(Ordering::Acquire)
}

/// Frames currently allocated for user memory (including image templates).
pub fn user_frames() -> usize {
    USER_FRAMES.load(Ordering::Relaxed)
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
