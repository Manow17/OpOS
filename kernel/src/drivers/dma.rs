//! Memory that devices read and write directly.
//!
//! There is no IOMMU yet, so devices use physical addresses. [`DmaBuffer`]
//! is physically contiguous, zeroed, page-aligned memory reached through the
//! direct map; [`segments`] turns any kernel buffer into the physical pieces
//! a scatter-gather list needs.

use crate::mm::{PAGE_SIZE, phys_to_virt, pmm, vmm};

pub struct DmaBuffer {
    phys: u64,
    pages: usize,
}

impl DmaBuffer {
    /// `bytes` rounded up to whole pages. None if out of memory.
    pub fn new(bytes: usize) -> Option<Self> {
        Self::new_below(bytes, u64::MAX)
    }

    /// Like [`new`](Self::new), with the buffer entirely below physical
    /// address `limit`.
    pub fn new_below(bytes: usize, limit: u64) -> Option<Self> {
        let pages = bytes.div_ceil(PAGE_SIZE as usize).max(1);
        let phys = pmm::alloc_contiguous_below(pages, 1, limit)?;
        // SAFETY: freshly allocated RAM in the direct map.
        unsafe { core::ptr::write_bytes(phys_to_virt(phys) as *mut u8, 0, pages * PAGE_SIZE as usize) };
        Some(Self { phys, pages })
    }

    pub fn phys(&self) -> u64 {
        self.phys
    }

    pub fn len(&self) -> usize {
        self.pages * PAGE_SIZE as usize
    }

    pub fn ptr(&self) -> *mut u8 {
        phys_to_virt(self.phys) as *mut u8
    }

    /// Volatile read of a `T` at byte offset `off` (devices write here).
    pub fn read<T: Copy>(&self, off: usize) -> T {
        assert!(off + size_of::<T>() <= self.len());
        // SAFETY: in bounds; the memory is ours.
        unsafe { (self.ptr().add(off) as *const T).read_volatile() }
    }

    /// Volatile write of a `T` at byte offset `off`.
    pub fn write<T: Copy>(&self, off: usize, v: T) {
        assert!(off + size_of::<T>() <= self.len());
        // SAFETY: as above.
        unsafe { (self.ptr().add(off) as *mut T).write_volatile(v) }
    }

    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: owned, initialised memory.
        unsafe { core::slice::from_raw_parts(self.ptr(), self.len()) }
    }

}

impl Drop for DmaBuffer {
    fn drop(&mut self) {
        pmm::free_contiguous(self.phys, self.pages);
    }
}

// SAFETY: plain memory; drivers synchronise access themselves.
unsafe impl Send for DmaBuffer {}
unsafe impl Sync for DmaBuffer {}

/// One physically contiguous piece of a buffer.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub phys: u64,
    pub len: usize,
}

/// Splits the kernel buffer at `virt` (`len` bytes) into physical segments,
/// merging pieces that happen to be adjacent. Calls `f` for each and stops
/// with false if a page is not mapped.
pub fn segments(virt: u64, len: usize, mut f: impl FnMut(Segment)) -> bool {
    let mut pending: Option<Segment> = None;
    let mut v = virt;
    let end = virt + len as u64;
    while v < end {
        let Some(t) = vmm::translate(v) else { return false };
        let in_page = (PAGE_SIZE - v % PAGE_SIZE).min(end - v) as usize;
        match &mut pending {
            Some(s) if s.phys + s.len as u64 == t.phys => s.len += in_page,
            _ => {
                if let Some(s) = pending.take() {
                    f(s);
                }
                pending = Some(Segment { phys: t.phys, len: in_page });
            }
        }
        v += in_page as u64;
    }
    if let Some(s) = pending {
        f(s);
    }
    true
}
