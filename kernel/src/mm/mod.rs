//! Memory management: physical frames, page tables, kernel heap.

pub mod aspace;
pub mod device;
pub mod heap;
pub mod kstack;
pub mod pmm;
pub mod pressure;
pub mod section;
pub mod uaccess;
pub mod vmm;

use crate::boot;
use alloc::vec::Vec;
use opos_bootinfo::MemoryKind;

pub const PAGE_SIZE: u64 = 4096;
/// Virtual address of physical address 0 in the direct map.
pub const HHDM: u64 = opos_bootinfo::HHDM_OFFSET;

#[inline]
pub fn phys_to_virt(phys: u64) -> u64 {
    HHDM + phys
}

/// Makes `list`, which programs can make grow, hold `len` entries without
/// growing again; false without the memory, of which the kernel's reserve is
/// no part.
pub fn room<T>(list: &mut Vec<T>, len: usize) -> bool {
    if len <= list.capacity() {
        return true;
    }
    let len = len.max(list.capacity() * 2).max(8);
    pmm::user_headroom((len * size_of::<T>()).div_ceil(PAGE_SIZE as usize) + 1) && list.try_reserve_exact(len - list.len()).is_ok()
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
