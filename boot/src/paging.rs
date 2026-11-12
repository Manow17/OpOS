//! Builds the initial 4-level page tables handed to the kernel.
//!
//! While boot services run, UEFI identity-maps memory, so physical addresses
//! of page-table pages can be used directly as pointers.

use crate::efi::{OUT_OF_RESOURCES, Status};

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const HUGE: u64 = 1 << 7;
const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const PAGE: u64 = 4096;

fn index(virt: u64, level: u32) -> usize {
    ((virt >> (12 + 9 * (level - 1))) & 0x1FF) as usize
}

/// Page-table builder that takes table pages from a pre-allocated pool, so
/// mapping never calls into the firmware (and never changes the memory map).
pub struct Mapper {
    pub pml4: u64,
    next: u64,
    end: u64,
}

impl Mapper {
    /// # Safety
    /// `pool` must point to `pages` free, identity-mapped 4 KiB pages.
    pub unsafe fn new(pool: u64, pages: usize) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe { core::ptr::write_bytes(pool as *mut u8, 0, pages * PAGE as usize) };
        Self { pml4: pool, next: pool + PAGE, end: pool + pages as u64 * PAGE }
    }

    pub fn tables_used(&self) -> u64 {
        (self.next - self.pml4) / PAGE
    }

    fn alloc_table(&mut self) -> Result<u64, Status> {
        if self.next >= self.end {
            return Err(OUT_OF_RESOURCES);
        }
        let t = self.next;
        self.next += PAGE;
        Ok(t)
    }

    /// Returns the table referenced by entry `idx` of `table`, creating it.
    fn descend(&mut self, table: u64, idx: usize) -> Result<u64, Status> {
        let entry = (table as *mut u64).wrapping_add(idx);
        // SAFETY: `table` is a page-table page from our pool.
        let value = unsafe { entry.read() };
        if value & PRESENT != 0 {
            if value & HUGE != 0 {
                return Err(OUT_OF_RESOURCES);
            }
            return Ok(value & ADDR_MASK);
        }
        let new = self.alloc_table()?;
        // SAFETY: as above.
        unsafe { entry.write(new | PRESENT | WRITABLE) };
        Ok(new)
    }

    /// Maps one 2 MiB page (read/write).
    pub fn map_2m(&mut self, virt: u64, phys: u64) -> Result<(), Status> {
        let pdpt = self.descend(self.pml4, index(virt, 4))?;
        let pd = self.descend(pdpt, index(virt, 3))?;
        let entry = (pd as *mut u64).wrapping_add(index(virt, 2));
        // SAFETY: `pd` is a page-table page from our pool.
        unsafe { entry.write(phys | PRESENT | WRITABLE | HUGE) };
        Ok(())
    }

    /// Maps one 4 KiB page.
    pub fn map_4k(&mut self, virt: u64, phys: u64, writable: bool) -> Result<(), Status> {
        let pdpt = self.descend(self.pml4, index(virt, 4))?;
        let pd = self.descend(pdpt, index(virt, 3))?;
        let pt = self.descend(pd, index(virt, 2))?;
        let entry = (pt as *mut u64).wrapping_add(index(virt, 1));
        let flags = PRESENT | if writable { WRITABLE } else { 0 };
        // SAFETY: `pt` is a page-table page from our pool.
        unsafe { entry.write(phys | flags) };
        Ok(())
    }

    /// Makes PML4 slots `dst..dst+count` share the lower-level tables of
    /// slots `src..src+count` (used to alias the identity map into the HHDM).
    pub fn alias_pml4(&mut self, src: usize, dst: usize, count: usize) {
        let pml4 = self.pml4 as *mut u64;
        for i in 0..count {
            // SAFETY: indices are < 512 (checked by the caller's limits).
            unsafe { pml4.add(dst + i).write(pml4.add(src + i).read()) };
        }
    }
}
