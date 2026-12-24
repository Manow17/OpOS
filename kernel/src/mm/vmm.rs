//! Kernel virtual memory: 4-level page tables, the direct map, the kernel
//! image mapping and MMIO mappings.
//!
//! Kernel virtual layout:
//! ```text
//! 0xFFFF_8000_0000_0000  direct map of physical RAM (HHDM)
//! 0xFFFF_C000_0000_0000  MMIO window (bump allocated, never given back)
//! 0xFFFF_C800_0000_0000  devices' memory that can be given back (device.rs)
//! 0xFFFF_E000_0000_0000  kernel stacks (kstack.rs)
//! 0xFFFF_E800_0000_0000  scan-outs in pieces, 64 places of 1 GiB
//!                        (drivers/virtio_gpu/backing.rs)
//! 0xFFFF_F000_0000_0000  scratch area used by self-tests
//! 0xFFFF_FFFF_8000_0000  kernel image
//! ```

use super::{HHDM, PAGE_SIZE, pmm};
use crate::arch::cpu;
use crate::boot::{BootData, MAX_REGIONS};
use crate::console;
use crate::sync::SpinLock;
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

pub mod flags {
    pub const PRESENT: u64 = 1 << 0;
    pub const WRITABLE: u64 = 1 << 1;
    pub const USER: u64 = 1 << 2;
    pub const PWT: u64 = 1 << 3;
    pub const PCD: u64 = 1 << 4;
    pub const HUGE: u64 = 1 << 7;
    /// PAT bit position in a 4 KiB page-table entry.
    pub const PAT_4K: u64 = 1 << 7;
    /// The same in the entry of a 2 MiB or 1 GiB page.
    pub const PAT_LARGE: u64 = 1 << 12;
    /// The bits that say how a 4 KiB page is cached.
    pub const CACHE_4K: u64 = PAT_4K | PCD | PWT;
    pub const GLOBAL: u64 = 1 << 8;
    pub const NO_EXECUTE: u64 = 1 << 63;
}
use flags::*;

pub const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const MIB2: u64 = 2 << 20;
const GIB: u64 = 1 << 30;

pub const MMIO_BASE: u64 = 0xFFFF_C000_0000_0000;
pub const MMIO_END: u64 = 0xFFFF_C800_0000_0000;
pub const SCRATCH_BASE: u64 = 0xFFFF_F000_0000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSize {
    Size4K,
    Size2M,
    Size1G,
}

impl PageSize {
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Size4K => PAGE_SIZE,
            Self::Size2M => MIB2,
            Self::Size1G => GIB,
        }
    }

    const fn level(self) -> u32 {
        match self {
            Self::Size4K => 1,
            Self::Size2M => 2,
            Self::Size1G => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    OutOfMemory,
    AlreadyMapped,
    HugePageInTheWay,
    NotMapped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cache {
    WriteBack,
    WriteCombining,
    Uncached,
}

impl Cache {
    /// Cache-type bits for a 4 KiB entry, matching `cpu::PAT_VALUE`.
    pub const fn bits_4k(self) -> u64 {
        match self {
            Self::WriteBack => 0,
            Self::Uncached => PCD | PWT,                // PAT entry 3: UC
            Self::WriteCombining => PAT_4K | PCD | PWT, // PAT entry 7: WC
        }
    }

    /// The same for an entry of a page of `size`: the PAT bit of a large
    /// page is where a small page's address begins.
    const fn bits(self, size: PageSize) -> u64 {
        match (self, size) {
            (Self::WriteCombining, PageSize::Size2M | PageSize::Size1G) => PAT_LARGE | PCD | PWT,
            _ => self.bits_4k(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Translation {
    pub phys: u64,
    /// Flag bits of the leaf entry.
    pub flags: u64,
    pub size: PageSize,
}

impl Translation {
    /// The cache kind the page is mapped with; None for one OpOS never uses.
    pub fn cache(&self) -> Option<Cache> {
        let pat = if self.size == PageSize::Size4K { PAT_4K } else { PAT_LARGE };
        [Cache::WriteBack, Cache::WriteCombining, Cache::Uncached].into_iter().find(|c| self.flags & (pat | PCD | PWT) == c.bits(self.size))
    }
}

static KERNEL_PML4: AtomicU64 = AtomicU64::new(0);
static LOCK: SpinLock<()> = SpinLock::new(());
static MMIO_NEXT: AtomicU64 = AtomicU64::new(MMIO_BASE);
static NX: AtomicU64 = AtomicU64::new(0);

/// The no-execute bit if the CPU supports it, else 0.
pub fn nx() -> u64 {
    NX.load(Ordering::Relaxed)
}

pub fn kernel_pml4() -> u64 {
    KERNEL_PML4.load(Ordering::Relaxed)
}

fn table(phys: u64) -> *mut u64 {
    (HHDM + phys) as *mut u64
}

fn index(virt: u64, level: u32) -> usize {
    ((virt >> (12 + 9 * (level - 1))) & 0x1FF) as usize
}

/// Returns a pointer to the entry for `virt` at `target` level (1 = PT).
unsafe fn walk(pml4: u64, virt: u64, target: u32, create: bool) -> Result<*mut u64, MapError> {
    let mut t = pml4;
    let mut level = 4;
    loop {
        // SAFETY: `t` is a page-table frame, reachable through the direct map.
        let e = unsafe { table(t).add(index(virt, level)) };
        if level == target {
            return Ok(e);
        }
        let v = unsafe { e.read() };
        if v & PRESENT == 0 {
            if !create {
                return Err(MapError::NotMapped);
            }
            let new = pmm::alloc_frame_zeroed().ok_or(MapError::OutOfMemory)?;
            let user = if virt < 0x0000_8000_0000_0000 { USER } else { 0 };
            unsafe { e.write(new | PRESENT | WRITABLE | user) };
            t = new;
        } else if v & HUGE != 0 {
            return Err(MapError::HugePageInTheWay);
        } else {
            t = v & ADDR_MASK;
        }
        level -= 1;
    }
}

/// Pointer to the 4 KiB page-table entry for `virt`, creating the
/// intermediate tables if `create` is set.
///
/// # Safety
/// `pml4` must be a valid page-table root; the caller serialises access.
pub unsafe fn pte_ptr(pml4: u64, virt: u64, create: bool) -> Result<*mut u64, MapError> {
    unsafe { walk(pml4, virt, 1, create) }
}

/// # Safety
/// `pml4` must be a valid page-table root; the caller serialises access.
pub unsafe fn map_in(pml4: u64, virt: u64, phys: u64, size: PageSize, flags: u64) -> Result<(), MapError> {
    let e = unsafe { walk(pml4, virt, size.level(), true)? };
    if unsafe { e.read() } & PRESENT != 0 {
        return Err(MapError::AlreadyMapped);
    }
    let huge = if size == PageSize::Size4K { 0 } else { HUGE };
    unsafe { e.write(phys | flags | PRESENT | huge) };
    Ok(())
}

/// The largest page that can map `phys` at `virt` with `left` bytes to go.
fn largest_page(virt: u64, phys: u64, left: u64, allow_1g: bool) -> PageSize {
    let fits = |size: u64| virt % size == 0 && phys % size == 0 && left >= size;
    if allow_1g && fits(GIB) {
        PageSize::Size1G
    } else if fits(MIB2) {
        PageSize::Size2M
    } else {
        PageSize::Size4K
    }
}

/// Maps `[phys, phys + len)` at `virt` using the largest pages that fit.
unsafe fn map_range_in(pml4: u64, mut virt: u64, mut phys: u64, len: u64, flags: u64, allow_1g: bool) -> Result<(), MapError> {
    let end = phys + len;
    while phys < end {
        let size = largest_page(virt, phys, end - phys, allow_1g);
        unsafe { map_in(pml4, virt, phys, size, flags)? };
        virt += size.bytes();
        phys += size.bytes();
    }
    Ok(())
}

/// # Safety
/// As for [`map_in`].
pub unsafe fn translate_in(pml4: u64, virt: u64) -> Option<Translation> {
    let mut t = pml4;
    for level in (1..=4).rev() {
        // SAFETY: page-table frames are reachable through the direct map.
        let v = unsafe { table(t).add(index(virt, level)).read() };
        if v & PRESENT == 0 {
            return None;
        }
        if level == 1 || (level <= 3 && v & HUGE != 0) {
            let size = match level {
                1 => PageSize::Size4K,
                2 => PageSize::Size2M,
                _ => PageSize::Size1G,
            };
            let mask = size.bytes() - 1;
            return Some(Translation { phys: (v & ADDR_MASK & !mask) + (virt & mask), flags: v & !(ADDR_MASK & !mask), size });
        }
        t = v & ADDR_MASK;
    }
    None
}

pub fn map(virt: u64, phys: u64, size: PageSize, flags: u64) -> Result<(), MapError> {
    let _g = LOCK.lock();
    // SAFETY: the kernel root is valid and the lock is held.
    unsafe { map_in(kernel_pml4(), virt, phys, size, flags) }
}

/// Unmaps a 4 KiB page and returns the frame it pointed to. Every CPU's TLB
/// is flushed before this returns, so the frame can be reused immediately.
/// Must not be called with spinlocks held (it waits for other CPUs).
pub fn unmap(virt: u64) -> Result<u64, MapError> {
    let frame = {
        let _g = LOCK.lock();
        // SAFETY: as above.
        let e = unsafe { walk(kernel_pml4(), virt, 1, false)? };
        let v = unsafe { e.read() };
        if v & PRESENT == 0 {
            return Err(MapError::NotMapped);
        }
        unsafe { e.write(0) };
        cpu::invlpg(virt);
        v & ADDR_MASK
    };
    crate::smp::tlb_shootdown(virt);
    Ok(frame)
}

pub fn translate(virt: u64) -> Option<Translation> {
    let _g = LOCK.lock();
    // SAFETY: as above.
    unsafe { translate_in(kernel_pml4(), virt) }
}

/// Maps device memory into the MMIO window and returns its virtual address.
pub fn map_mmio(phys: u64, len: u64, cache: Cache) -> u64 {
    let offset = phys % PAGE_SIZE;
    let pages = (len + offset).div_ceil(PAGE_SIZE).max(1);
    // One unmapped guard page after every mapping.
    let virt = MMIO_NEXT.fetch_add((pages + 1) * PAGE_SIZE, Ordering::Relaxed);
    assert!(virt + pages * PAGE_SIZE <= MMIO_END, "MMIO window exhausted");
    let f = WRITABLE | GLOBAL | nx() | cache.bits_4k();
    let _g = LOCK.lock();
    for i in 0..pages {
        // SAFETY: the kernel root is valid and the lock is held.
        unsafe { map_in(kernel_pml4(), virt + i * PAGE_SIZE, phys - offset + i * PAGE_SIZE, PageSize::Size4K, f) }
            .expect("map_mmio: mapping failed");
    }
    virt + offset
}

/// Maps `[phys, phys + len)`, whole pages of device memory, at `virt` with
/// the largest pages that fit. After an error a part may be mapped: the
/// caller takes it back with [`unmap_device`]. Not global, so that taking it
/// back needs one flush.
pub(super) fn map_device(virt: u64, phys: u64, len: u64, cache: Cache) -> Result<(), MapError> {
    let _g = LOCK.lock();
    let large = cpu::features().pages_1g;
    let mut done = 0;
    while done < len {
        let size = largest_page(virt + done, phys + done, len - done, large);
        // SAFETY: the kernel root is valid and the lock is held.
        unsafe { map_in(kernel_pml4(), virt + done, phys + done, size, WRITABLE | nx() | cache.bits(size)) }?;
        done += size.bytes();
    }
    Ok(())
}

/// Takes back what [`map_device`] mapped at `[virt, virt + len)`, and the
/// page tables that are empty then. When it returns, no processor can reach
/// the memory through these addresses. No spinlock may be held.
pub(super) fn unmap_device(virt: u64, len: u64) {
    let mut empty = 0;
    {
        let _g = LOCK.lock();
        // SAFETY: the kernel root is valid and the lock is held; the caller
        // owns the range.
        unsafe { clear(kernel_pml4(), 4, virt, virt + len - 1, &mut empty) };
    }
    // Also the processors' caches of the tables themselves.
    crate::smp::tlb_shootdown(crate::smp::FLUSH_ALL);
    while empty != 0 {
        let frame = empty;
        // SAFETY: a detached table: nobody else reaches it any more.
        empty = unsafe { table(frame).read() };
        pmm::free_frame(frame);
    }
}

/// Clears the entries of `[first, last]` in table `t` of `level` and below.
/// A table left empty is taken out and put on the list `empty`, linked
/// through its first entry: the address of a frame is an entry that is not
/// present, so a processor that still walks the table finds nothing. The top
/// tables stay: every address space shares them.
///
/// # Safety
/// `t` must be a table of the kernel's half; the caller holds the lock, and
/// no large page reaches out of the range.
unsafe fn clear(t: u64, level: u32, first: u64, last: u64, empty: &mut u64) {
    let span = 1u64 << (12 + 9 * (level - 1));
    let mut at = first;
    loop {
        let end = (at | (span - 1)).min(last);
        // SAFETY: page-table frames are reachable through the direct map.
        unsafe {
            let e = table(t).add(index(at, level));
            let v = e.read();
            if v & PRESENT != 0 {
                if level == 1 || (level <= 3 && v & HUGE != 0) {
                    e.write(0);
                } else {
                    let below = v & ADDR_MASK;
                    clear(below, level - 1, at, end, empty);
                    if level <= 3 && (0..512).all(|i| table(below).add(i).read() == 0) {
                        e.write(0);
                        table(below).write(*empty);
                        *empty = below;
                    }
                }
            }
        }
        if end == last {
            return;
        }
        at = end + 1;
    }
}

/// Writes back what the processors' caches hold of a frame, and drops it.
///
/// The direct map reaches every frame with ordinary caching. A frame a
/// program maps in another way must not be in a cache before (what is dirty
/// there would be written over the program's own writes later), and the
/// kernel must not find old lines there when it looks at it again.
pub fn flush_lines(frame: u64) {
    /// The same on every x86-64 processor.
    const LINE: usize = 64;
    for at in (HHDM + frame..HHDM + frame + PAGE_SIZE).step_by(LINE) {
        // SAFETY: the frame is in the direct map; no content changes.
        unsafe { asm!("clflush [{}]", in(reg) at, options(nostack, preserves_flags)) };
    }
    // SAFETY: a fence.
    unsafe { asm!("mfence", options(nostack, preserves_flags)) };
}

/// Returns a kernel pointer to `len` bytes of physical memory: the direct
/// map if it covers the range, otherwise a new MMIO-window mapping.
pub fn phys_ptr(phys: u64, len: u64) -> *const u8 {
    let last = phys + len.max(1) - 1;
    if translate(HHDM + phys).is_some() && translate(HHDM + last).is_some() {
        (HHDM + phys) as *const u8
    } else {
        map_mmio(phys, len, Cache::WriteBack) as *const u8
    }
}

unsafe extern "C" {
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __data_start: u8;
    static __data_end: u8;
}

/// Kernel image sections as (start, end) virtual addresses:
/// text (R-X), rodata (R--), data+bss (RW-).
#[allow(unused_unsafe)]
pub fn kernel_sections() -> [(u64, u64); 3] {
    // SAFETY: only symbol addresses are taken.
    unsafe {
        [
            (&raw const __text_start as u64, &raw const __text_end as u64),
            (&raw const __rodata_start as u64, &raw const __rodata_end as u64),
            (&raw const __data_start as u64, &raw const __data_end as u64),
        ]
    }
}

/// Kernel address of the framebuffer's write-combining mapping (0: none).
static FRAMEBUFFER_VIRT: AtomicU64 = AtomicU64::new(0);

/// Where the framebuffer is mapped in the kernel, if there is one.
pub fn framebuffer_virt() -> Option<u64> {
    match FRAMEBUFFER_VIRT.load(Ordering::Relaxed) {
        0 => None,
        v => Some(v),
    }
}

/// Builds the kernel page tables, switches to them and moves the console to
/// a write-combining framebuffer mapping.
pub fn init(bd: &BootData) {
    let feats = cpu::features();
    if feats.nx {
        NX.store(NO_EXECUTE, Ordering::Relaxed);
    }
    let pml4 = pmm::alloc_frame_zeroed().expect("out of memory for page tables");
    // Pre-create every kernel-half PDPT so all future address spaces can
    // share the kernel half by copying PML4 entries 256..512.
    for i in 256..512 {
        let pdpt = pmm::alloc_frame_zeroed().expect("out of memory for page tables");
        // SAFETY: `pml4` is a fresh, zeroed table.
        unsafe { table(pml4).add(i).write(pdpt | PRESENT | WRITABLE) };
    }

    // Direct map: all RAM plus the first MiB, merged and mapped with the
    // largest pages possible. MMIO and reserved ranges are left out so they
    // can be mapped later with the right cache type.
    let mut ranges = [(0u64, 0u64); MAX_REGIONS + 1];
    ranges[0] = (0, 0x10_0000);
    let mut n = 1;
    for r in bd.regions().iter().filter(|r| r.kind.is_ram()) {
        ranges[n] = (r.base, r.end());
        n += 1;
    }
    let ranges = &mut ranges[..n];
    ranges.sort_unstable_by_key(|r| r.0);
    let mut merged = 0;
    for i in 0..ranges.len() {
        if merged > 0 && ranges[i].0 <= ranges[merged - 1].1 {
            ranges[merged - 1].1 = ranges[merged - 1].1.max(ranges[i].1);
        } else {
            ranges[merged] = ranges[i];
            merged += 1;
        }
    }
    for &(start, end) in &ranges[..merged] {
        // SAFETY: building a private table that is not live yet.
        unsafe { map_range_in(pml4, HHDM + start, start, end - start, WRITABLE | GLOBAL | nx(), feats.pages_1g) }
            .expect("failed to build the direct map");
    }

    // Kernel image with per-section permissions.
    let [text, rodata, data] = kernel_sections();
    let sections = [(text, GLOBAL), (rodata, GLOBAL | nx()), (data, WRITABLE | GLOBAL | nx())];
    for ((start, end), f) in sections {
        let mut v = start;
        while v < end {
            let phys = bd.kernel_phys + (v - bd.kernel_virt);
            // SAFETY: as above.
            unsafe { map_in(pml4, v, phys, PageSize::Size4K, f) }.expect("failed to map the kernel");
            v += PAGE_SIZE;
        }
    }

    KERNEL_PML4.store(pml4, Ordering::Relaxed);
    let fb_virt = bd.framebuffer.as_ref().map(|fb| map_mmio(fb.phys_base, fb.size, Cache::WriteCombining));
    FRAMEBUFFER_VIRT.store(fb_virt.unwrap_or(0), Ordering::Relaxed);
    // SAFETY: the new tables map the running code, the stack, the direct
    // map and (via `fb_virt`) the framebuffer.
    console::switch_framebuffer(fb_virt, || unsafe { cpu::write_cr3(pml4) });
}
