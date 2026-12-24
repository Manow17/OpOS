//! Memory management: physical frames, page tables, kernel heap.

pub mod aspace;
pub mod device;
pub mod heap;
pub mod kstack;
pub mod pmm;
pub mod section;
pub mod uaccess;
pub mod vmm;

use crate::boot;
use opos_bootinfo::MemoryKind;

pub const PAGE_SIZE: u64 = 4096;
/// Virtual address of physical address 0 in the direct map.
pub const HHDM: u64 = opos_bootinfo::HHDM_OFFSET;

#[inline]
pub fn phys_to_virt(phys: u64) -> u64 {
    HHDM + phys
}

/// Sets up the frame allocator, switches to the kernel's own page tables and
/// returns the loader's memory to the free pool. Returns bytes reclaimed.
pub fn init() -> u64 {
    let bd = boot::data();
    pmm::init(bd.regions());
    vmm::init(bd);
    let reclaimed = pmm::reclaim(bd.regions(), MemoryKind::BOOT_RECLAIMABLE);
    pmm::init_refcounts();
    reclaimed
}
