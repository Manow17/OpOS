//! User address spaces with NT-style virtual memory.
//!
//! * The lower half (below `USER_LIMIT`) belongs to the process; PML4
//!   entries 256-511 are copied from the kernel, so the kernel half is shared.
//! * Memory is first *reserved* (64 KiB granularity), then *committed*
//!   page by page. Committed pages get a frame only when first touched
//!   (demand paging), so committing costs nothing until used.
//! * Committed pages are charged against a system-wide commit limit: all RAM
//!   except a kernel reserve, since there is no page file. As on Windows, a
//!   program learns that memory is short when it commits
//!   (STATUS_COMMITMENT_LIMIT), not when it touches a page. Frames for user
//!   pages and user page tables never come out of the kernel reserve.
//! * Executable images are mapped from a shared, read-only template; a
//!   write to a writable image page copies it first (copy-on-write).
//! * Every page has a cache kind, as on Windows: a program's own memory the
//!   one it was reserved with (PAGE_NOCACHE, PAGE_WRITECOMBINE), a view's
//!   shared pages their section's, also once they are copied. A kind that
//!   only the view asked for is shown until a page is touched, and becomes
//!   true for a copy of a page that nobody had touched before.
//! * Stack regions grow on demand; their lowest page is a guard whose
//!   touch means stack overflow.
//!
//! Frames are reference counted (`pmm::get_frame` / `put_frame`). TLB
//! entries are flushed on every CPU that may hold them (`active_cpus`)
//! before a frame is released. That work is collected under the regions
//! lock in fixed-size batches and done after it, so freeing memory never
//! needs to allocate any.

mod resident;

use super::vmm::{self, ADDR_MASK, Cache, flags::*};
use super::{HHDM, PAGE_SIZE, pmm};
use crate::ntstatus::*;
use super::section::{Lookup, Segment, View};
use crate::proc::image::Image;
use crate::smp;
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// Lowest user address (the first 64 KiB stay unmapped, like on Windows).
pub const USER_BASE: u64 = 0x1_0000;
/// One past the highest user address.
pub const USER_LIMIT: u64 = 0x7FFF_FFFF_0000;
/// Reservation granularity.
pub const GRANULARITY: u64 = 0x1_0000;
/// Largest single reservation (per-page state is one byte per page).
pub const MAX_REGION: u64 = 4 << 30;
/// Most address space one process can have reserved at a time. The
/// per-page state of 64 GiB is 16 MiB of kernel heap.
pub const MAX_RESERVED: u64 = 64 << 30;
/// Most reservations one process can have at a time.
pub const MAX_REGIONS: usize = 1 << 16;

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_DECOMMIT: u32 = 0x4000;
pub const MEM_RELEASE: u32 = 0x8000;
const MEM_RESET: u32 = 0x8_0000;
const MEM_TOP_DOWN: u32 = 0x10_0000;
const MEM_RESET_UNDO: u32 = 0x100_0000;
const MEM_LARGE_PAGES: u32 = 0x2000_0000;
const LARGE_PAGE: u64 = 0x20_0000;

pub mod prot {
    pub const NOACCESS: u32 = 0x01;
    pub const READONLY: u32 = 0x02;
    pub const READWRITE: u32 = 0x04;
    pub const WRITECOPY: u32 = 0x08;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READWRITE: u32 = 0x40;
    pub const EXECUTE_WRITECOPY: u32 = 0x80;
    /// One of the above.
    pub const ACCESS: u32 = 0xFF;
    /// With one of the above: the cache kind.
    pub const NOCACHE: u32 = 0x200;
    pub const WRITECOMBINE: u32 = 0x400;
}

const PROTS: [u32; 8] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80];
const COMMITTED: u8 = 0x80;
/// In a page's state: the index of its protection, and its cache kind.
const PROT_INDEX: u8 = 0x0F;
const UNCACHED: u8 = 0x10;
const COMBINED: u8 = 0x20;
/// The page is locked in memory ([`AddressSpace::lock_pages`]).
const LOCKED: u8 = 0x40;
/// Software bit in a non-present entry: the frame is still owned by this
/// page, which is PAGE_NOACCESS right now, or about to change its cache kind
/// (contents are kept). The entry's cache bits say how it was mapped.
const PROT_NONE: u64 = 1 << 9;

/// True if the entry owns a frame (mapped, or kept while PAGE_NOACCESS).
fn owns_frame(v: u64) -> bool {
    v & (PRESENT | PROT_NONE) != 0
}

fn prot_index(p: u32) -> Option<u8> {
    PROTS.iter().position(|&x| x == p).map(|i| i as u8)
}

/// Splits a protection into the access and the cache kind it asks for. None
/// for what Windows refuses: an unknown access or bit, both kinds, a kind
/// for PAGE_NOACCESS, and write-combining for code.
pub fn split(p: u32) -> Option<(u32, Cache)> {
    let access = p & prot::ACCESS;
    prot_index(access)?;
    let cache = match p & !prot::ACCESS {
        0 => Cache::WriteBack,
        prot::NOCACHE if access != prot::NOACCESS => Cache::Uncached,
        prot::WRITECOMBINE if access != prot::NOACCESS && !executable(access) => Cache::WriteCombining,
        _ => return None,
    };
    Some((access, cache))
}

/// The bit a protection has for `cache`.
fn modifier(cache: Cache) -> u32 {
    match cache {
        Cache::WriteBack => 0,
        Cache::Uncached => prot::NOCACHE,
        Cache::WriteCombining => prot::WRITECOMBINE,
    }
}

/// A page's state with protection `pidx` and `cache`, not committed.
/// PAGE_NOACCESS has no cache kind.
fn state(pidx: u8, cache: Cache) -> u8 {
    pidx | match cache {
        _ if PROTS[usize::from(pidx)] == prot::NOACCESS => 0,
        Cache::WriteBack => 0,
        Cache::Uncached => UNCACHED,
        Cache::WriteCombining => COMBINED,
    }
}

/// The cache kind in a page's state.
fn cache_of(state: u8) -> Cache {
    match state & (UNCACHED | COMBINED) {
        0 => Cache::WriteBack,
        UNCACHED => Cache::Uncached,
        _ => Cache::WriteCombining,
    }
}

/// The protection of a page's state, as VirtualQuery shows it.
fn shown(state: u8) -> u32 {
    PROTS[usize::from(state & PROT_INDEX)] | modifier(cache_of(state))
}

fn writable(p: u32) -> bool {
    matches!(p, prot::READWRITE | prot::WRITECOPY | prot::EXECUTE_READWRITE | prot::EXECUTE_WRITECOPY)
}

fn executable(p: u32) -> bool {
    p >= prot::EXECUTE
}

/// Page-table flags for protection `p`; `allow_write` is false for pages
/// that must stay read-only until copied (shared image pages).
fn pte_flags(p: u32, allow_write: bool) -> u64 {
    let mut f = PRESENT | USER;
    if writable(p) && allow_write {
        f |= WRITABLE;
    }
    if !executable(p) {
        f |= vmm::nx();
    }
    f
}

// ------------------------------------------------------- commit charge ----

static CHARGED: AtomicU64 = AtomicU64::new(0);
/// The most pages ever committed at once, and page faults taken by all
/// address spaces.
static PEAK_CHARGED: AtomicU64 = AtomicU64::new(0);
static FAULTS: AtomicU64 = AtomicU64::new(0);

/// (pages committed system-wide, the most that may be).
pub fn commit_stats() -> (u64, u64) {
    (CHARGED.load(Ordering::Relaxed), pmm::commit_limit_frames() as u64)
}

/// The most pages committed at once since boot.
pub fn peak_commit() -> u64 {
    PEAK_CHARGED.load(Ordering::Relaxed)
}

/// Page faults taken in user address spaces since boot.
pub fn total_faults() -> u64 {
    FAULTS.load(Ordering::Relaxed)
}

fn charge(pages: u64) -> Result<(), NtStatus> {
    if pages == 0 {
        return Ok(());
    }
    let limit = pmm::commit_limit_frames() as u64;
    let old = CHARGED
        .try_update(Ordering::AcqRel, Ordering::Acquire, |c| c.checked_add(pages).filter(|&n| n <= limit))
        .map_err(|_| COMMITMENT_LIMIT)?;
    PEAK_CHARGED.fetch_max(old + pages, Ordering::Relaxed);
    Ok(())
}

fn uncharge(pages: u64) {
    if pages != 0 {
        let old = CHARGED.fetch_sub(pages, Ordering::AcqRel);
        assert!(old >= pages, "commit charge underflow");
    }
}

/// Charges `pages` against the commit limit for something no single
/// process owns (a section's pages).
pub fn charge_pages(pages: u64) -> Result<(), NtStatus> {
    charge(pages)
}

pub fn uncharge_pages(pages: u64) {
    uncharge(pages)
}

#[derive(Clone)]
pub enum Kind {
    Private,
    Stack,
    Image(Arc<Image>),
    /// A view of a data section (shared memory or a mapped file).
    View(Arc<View>),
}

fn copy_on_write(p: u32) -> bool {
    p == prot::WRITECOPY || p == prot::EXECUTE_WRITECOPY
}

/// The protection a copy-on-write page has once it has been copied.
fn copied(p: u32) -> u32 {
    match p {
        prot::WRITECOPY => prot::READWRITE,
        prot::EXECUTE_WRITECOPY => prot::EXECUTE_READWRITE,
        p => p,
    }
}

struct Region {
    start: u64,
    end: u64,
    kind: Kind,
    /// Per page: `COMMITTED` plus the index of its protection in `PROTS`,
    /// its cache kind, and `LOCKED`.
    pages: Vec<u8>,
    /// Being released: it still occupies its range, but nothing may use it.
    dying: bool,
    /// The protection the region was reserved with (VirtualQuery's
    /// AllocationProtect).
    alloc_prot: u32,
    /// The cache kind of the reservation or the view's section, which a page
    /// takes with a new protection.
    cache: Cache,
    /// Pages charged for this region's possible private copies (views; an
    /// image's charge follows from its protections).
    copies: u64,
}

impl Region {
    fn page(&self, va: u64) -> usize {
        ((va - self.start) / PAGE_SIZE) as usize
    }

    fn prot(&self, i: usize) -> Option<u32> {
        let b = self.pages[i];
        (b & COMMITTED != 0).then(|| PROTS[usize::from(b & PROT_INDEX)])
    }

    /// True if page `i` of a view, whose entry is `v`, is a copy of the
    /// section's page.
    fn is_copy(&self, i: usize, v: u64) -> bool {
        matches!(&self.kind, Kind::View(view) if owns_frame(v) && view.section.segment.frame(view.first + i as u64) != v & ADDR_MASK)
    }

    /// The protection and the cache kind that page `i`, whose entry is `v`,
    /// has when a program asks for `p`: the region's kind, but a copy keeps
    /// the one it got, and is not copied again.
    fn protected(&self, i: usize, v: u64, p: u32) -> (u32, Cache) {
        let copy = self.is_copy(i, v);
        let now = cache_of(self.pages[i]);
        (if copy { copied(p) } else { p }, if copy && now != Cache::WriteBack { now } else { self.cache })
    }

    /// Committed pages among page indices `[from, to)`.
    fn committed(&self, from: usize, to: usize) -> u64 {
        self.pages[from..to].iter().filter(|&&b| b & COMMITTED != 0).count() as u64
    }
}

/// One answer of [`AddressSpace::query`] (MEMORY_BASIC_INFORMATION).
pub struct RegionInfo {
    pub base: u64,
    pub allocation_base: u64,
    pub allocation_protect: u32,
    pub size: u64,
    /// MEM_COMMIT, MEM_RESERVE or MEM_FREE.
    pub state: u32,
    pub protect: u32,
    /// MEM_PRIVATE, MEM_MAPPED, MEM_IMAGE, or 0 for free memory.
    pub kind: u32,
}

pub const MEM_FREE: u32 = 0x1_0000;
pub const MEM_PRIVATE: u32 = 0x2_0000;
pub const MEM_MAPPED: u32 = 0x4_0000;
pub const MEM_IMAGE: u32 = 0x100_0000;

pub enum Fault {
    Handled,
    AccessViolation,
    StackOverflow,
    NoMemory,
    /// A page of a mapped file could not be read (STATUS_IN_PAGE_ERROR).
    InPageError(NtStatus),
}

pub struct AddressSpace {
    pml4: u64,
    regions: SpinLock<BTreeMap<u64, Region>>,
    /// CPUs (bit = index) that may hold TLB entries for this address space.
    pub active_cpus: AtomicU64,
    /// Bytes of address space reserved (changed under the regions lock).
    reserved: AtomicU64,
    /// Pages charged against the commit limit for this address space.
    charged: AtomicU64,
    /// The most `charged` and `reserved` have been, and the most pages
    /// seen resident by [`counters`](Self::counters).
    peak_charged: AtomicU64,
    peak_reserved: AtomicU64,
    peak_resident: AtomicU64,
    /// Page faults taken (every fault the handler saw, resolved or not).
    faults: AtomicU64,
    /// The most pages it may have charged (its job's limit).
    own_limit: AtomicU64,
    /// Torn down: kernel memory is no longer charged to it.
    torn: core::sync::atomic::AtomicBool,
}

/// What a process's memory looks like (GetProcessMemoryInfo, the process
/// list): bytes, except `faults`.
#[derive(Clone, Copy, Default)]
pub struct Counters {
    pub faults: u64,
    pub virtual_size: u64,
    pub peak_virtual_size: u64,
    /// Pages mapped (present in the page tables), and those of them that
    /// are the process's alone.
    pub working_set: u64,
    pub peak_working_set: u64,
    pub private_working_set: u64,
    /// Charged against the commit limit.
    pub commit: u64,
    pub peak_commit: u64,
}

/// Pages released per batch.
const BATCH: usize = 64;
/// Single-page flushes per batch; more become one full flush.
const FLUSH_PAGES: usize = 8;

/// TLB flushes and frame releases collected under the regions lock and done
/// after it: shootdowns must not run with a spinlock held, and a frame may
/// only be released once no TLB can still reach it. Fixed size, so it never
/// allocates.
struct Deferred {
    flush: [u64; FLUSH_PAGES],
    nflush: usize,
    flush_all: bool,
    release: [u64; BATCH],
    nrelease: usize,
}

impl Deferred {
    const fn new() -> Self {
        Self { flush: [0; FLUSH_PAGES], nflush: 0, flush_all: false, release: [0; BATCH], nrelease: 0 }
    }

    fn flush(&mut self, va: u64) {
        if self.nflush < FLUSH_PAGES {
            self.flush[self.nflush] = va;
            self.nflush += 1;
        } else {
            self.flush_all = true;
        }
    }

    /// Callers stop collecting once `full()`.
    fn release(&mut self, frame: u64) {
        self.release[self.nrelease] = frame;
        self.nrelease += 1;
    }

    fn full(&self) -> bool {
        self.nrelease == BATCH
    }
}

impl AddressSpace {
    pub fn new() -> Option<Arc<Self>> {
        let pml4 = pmm::alloc_frame_for_user()?;
        let kernel = (HHDM + vmm::kernel_pml4()) as *const u64;
        let own = (HHDM + pml4) as *mut u64;
        for i in 256..512 {
            // SAFETY: both are page-table pages in the direct map.
            unsafe { own.add(i).write(kernel.add(i).read()) };
        }
        Some(Arc::new(Self {
            pml4,
            regions: SpinLock::new(BTreeMap::new()),
            active_cpus: AtomicU64::new(0),
            reserved: AtomicU64::new(0),
            charged: AtomicU64::new(0),
            peak_charged: AtomicU64::new(0),
            peak_reserved: AtomicU64::new(0),
            peak_resident: AtomicU64::new(0),
            faults: AtomicU64::new(0),
            own_limit: AtomicU64::new(u64::MAX),
            torn: core::sync::atomic::AtomicBool::new(false),
        }))
    }

    pub fn pml4(&self) -> u64 {
        self.pml4
    }

    /// Pages currently charged against the commit limit for this process.
    pub fn committed_pages(&self) -> u64 {
        self.charged.load(Ordering::Relaxed)
    }

    /// Lets it commit no more than `pages` pages from now on; what it has
    /// already stays.
    pub fn set_own_limit(&self, pages: u64) {
        self.own_limit.store(pages, Ordering::Relaxed);
    }

    /// Page faults taken, and the most bytes ever committed.
    pub fn faults_and_peak(&self) -> (u64, u64) {
        (self.faults.load(Ordering::Relaxed), self.peak_charged.load(Ordering::Relaxed) * PAGE_SIZE)
    }

    fn charge(&self, pages: u64) -> Result<(), NtStatus> {
        if pages != 0 && self.charged.load(Ordering::Relaxed).saturating_add(pages) > self.own_limit.load(Ordering::Relaxed) {
            return Err(COMMITMENT_LIMIT);
        }
        charge(pages)?;
        let now = self.charged.fetch_add(pages, Ordering::Relaxed) + pages;
        self.peak_charged.fetch_max(now, Ordering::Relaxed);
        Ok(())
    }

    /// Charges `pages` of kernel memory that the process's objects hold
    /// (socket buffers) to its commit, as Windows charges pool quota to the
    /// process that made the object. Fails with STATUS_COMMITMENT_LIMIT,
    /// or once the address space is torn down.
    pub fn charge_kernel(&self, pages: u64) -> Result<(), NtStatus> {
        let _regions = self.regions.lock();
        if self.torn.load(Ordering::Relaxed) {
            return Err(crate::ntstatus::PROCESS_IS_TERMINATING);
        }
        self.charge(pages)
    }

    /// Gives back what [`charge_kernel`](Self::charge_kernel) took (nothing
    /// once torn down: teardown released the whole charge).
    pub fn uncharge_kernel(&self, pages: u64) {
        let _regions = self.regions.lock();
        if !self.torn.load(Ordering::Relaxed) {
            let n = pages.min(self.charged.load(Ordering::Relaxed));
            self.uncharge(n);
        }
    }

    fn note_reserved(&self) {
        self.peak_reserved.fetch_max(self.reserved.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    /// The address space's counters. The working set is counted from the
    /// page tables (present user pages; private ones are frames nothing
    /// else maps), under the regions lock so no table goes meanwhile.
    pub fn counters(&self) -> Counters {
        let (resident, private) = {
            let _regions = self.regions.lock();
            let table = |e: u64| (HHDM + (e & ADDR_MASK)) as *const u64;
            let (mut resident, mut private) = (0u64, 0u64);
            // SAFETY: our own page tables, which only teardown frees (after
            // detaching them under this lock).
            unsafe {
                let pml4 = (HHDM + self.pml4) as *const u64;
                for i in 0..256 {
                    let e4 = pml4.add(i).read();
                    if e4 & PRESENT == 0 {
                        continue;
                    }
                    for j in 0..512 {
                        let e3 = table(e4).add(j).read();
                        if e3 & PRESENT == 0 {
                            continue;
                        }
                        for k in 0..512 {
                            let e2 = table(e3).add(k).read();
                            if e2 & PRESENT == 0 {
                                continue;
                            }
                            for l in 0..512 {
                                let e1 = table(e2).add(l).read();
                                if e1 & PRESENT != 0 {
                                    resident += 1;
                                    if pmm::frame_refs(e1 & ADDR_MASK) == 1 {
                                        private += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (resident, private)
        };
        let peak = self.peak_resident.fetch_max(resident, Ordering::Relaxed).max(resident);
        let page = PAGE_SIZE;
        let commit = self.charged.load(Ordering::Relaxed);
        let reserved = self.reserved.load(Ordering::Relaxed);
        Counters {
            faults: self.faults.load(Ordering::Relaxed),
            virtual_size: reserved,
            peak_virtual_size: self.peak_reserved.load(Ordering::Relaxed).max(reserved),
            working_set: resident * page,
            peak_working_set: peak * page,
            private_working_set: private * page,
            commit: commit * page,
            peak_commit: self.peak_charged.load(Ordering::Relaxed).max(commit) * page,
        }
    }

    fn uncharge(&self, pages: u64) {
        self.charged.fetch_sub(pages, Ordering::Relaxed);
        uncharge(pages);
    }

    fn finish(&self, d: &Deferred) {
        if d.nflush == 0 && !d.flush_all && d.nrelease == 0 {
            return;
        }
        let mask = self.active_cpus.load(Ordering::Acquire);
        if d.flush_all {
            smp::tlb_shootdown_mask(smp::FLUSH_ALL, mask);
        } else {
            for &va in &d.flush[..d.nflush] {
                smp::tlb_shootdown_mask(va, mask);
            }
        }
        for &f in &d.release[..d.nrelease] {
            pmm::put_frame(f);
        }
    }

    fn overlaps(regions: &BTreeMap<u64, Region>, start: u64, end: u64) -> bool {
        regions.range(..end).next_back().is_some_and(|(_, r)| r.end > start)
    }

    fn find_gap(regions: &BTreeMap<u64, Region>, len: u64) -> Option<u64> {
        let mut cursor = USER_BASE;
        for r in regions.values() {
            if r.start >= cursor && r.start - cursor >= len {
                return Some(cursor);
            }
            cursor = cursor.max(r.end.next_multiple_of(GRANULARITY));
        }
        (cursor.checked_add(len)? <= USER_LIMIT).then_some(cursor)
    }

    /// The live region containing `va`.
    fn containing(regions: &mut BTreeMap<u64, Region>, va: u64) -> Option<&mut Region> {
        regions.range_mut(..=va).next_back().map(|(_, r)| r).filter(|r| va < r.end && !r.dying)
    }

    /// The page-table entry of user page `va`, or `Err(next)` when a table
    /// on the way is missing; `next` is the first address past the range
    /// that table would cover. (User mappings never use large pages.)
    ///
    /// # Safety
    /// The regions lock must be held.
    unsafe fn leaf(&self, va: u64) -> Result<*mut u64, u64> {
        let mut table = self.pml4;
        for shift in [39u32, 30, 21] {
            // SAFETY: page-table pages are in the direct map.
            let e = unsafe { ((HHDM + table) as *const u64).add(((va >> shift) & 511) as usize).read() };
            if e & PRESENT == 0 {
                return Err(((va >> shift) + 1) << shift);
            }
            table = e & ADDR_MASK;
        }
        // SAFETY: as above.
        Ok(unsafe { ((HHDM + table) as *mut u64).add(((va >> 12) & 511) as usize) })
    }

    /// Page-table levels missing on the way to `va`'s entry (0-3).
    ///
    /// # Safety
    /// The regions lock must be held.
    unsafe fn missing_tables(&self, va: u64) -> u64 {
        let mut table = self.pml4;
        for (n, shift) in [39u32, 30, 21].into_iter().enumerate() {
            // SAFETY: page-table pages are in the direct map.
            let e = unsafe { ((HHDM + table) as *const u64).add(((va >> shift) & 511) as usize).read() };
            if e & PRESENT == 0 {
                return 3 - n as u64;
            }
            table = e & ADDR_MASK;
        }
        0
    }

    /// Creates the page tables for `va` and returns its entry. Tables are
    /// charged against the commit limit like pages (they stay until the
    /// process exits) and never come out of the kernel reserve. Called with
    /// the regions lock held.
    fn create_tables(&self, va: u64) -> Option<*mut u64> {
        // SAFETY: the caller holds the regions lock.
        let n = unsafe { self.missing_tables(va) };
        if !pmm::user_headroom(n as usize) || self.charge(n).is_err() {
            return None;
        }
        // SAFETY: our own page tables, serialised by the lock.
        let result = unsafe { vmm::pte_ptr(self.pml4, va, true) };
        // SAFETY: as above.
        let created = n - unsafe { self.missing_tables(va) };
        self.uncharge(n - created);
        pmm::note_user_tables(created as isize);
        result.ok()
    }

    /// Unmaps every page in `[start, end)` that holds a frame, in batches:
    /// each batch is cleared under the lock, then flushed and released.
    /// The caller has made sure no new pages can appear in the range.
    fn unmap_range(&self, start: u64, end: u64) {
        let mut va = start;
        while va < end {
            let mut d = Deferred::new();
            {
                let _g = self.regions.lock();
                let mut budget = 4096; // bounds the time spent with the lock held
                while va < end && !d.full() && budget > 0 {
                    budget -= 1;
                    // SAFETY: our own page tables, serialised by the lock.
                    match unsafe { self.leaf(va) } {
                        Ok(pte) => {
                            let v = unsafe { pte.read() };
                            if owns_frame(v) {
                                unsafe { pte.write(0) };
                                d.flush(va);
                                d.release(v & ADDR_MASK);
                            }
                            va += PAGE_SIZE;
                        }
                        Err(next) => va = next,
                    }
                }
            }
            self.finish(&d);
        }
    }

    /// NtAllocateVirtualMemory. Returns the (base, size) actually covered.
    pub fn allocate(&self, base: u64, size: u64, alloc_type: u32, protect: u32, kind: Kind) -> Result<(u64, u64), NtStatus> {
        let (access, cache) = split(protect).filter(|&(a, c)| c == Cache::WriteBack || !copy_on_write(a)).ok_or(INVALID_PAGE_PROTECTION)?;
        let pidx = prot_index(access).ok_or(INVALID_PAGE_PROTECTION)?;
        if matches!(alloc_type, MEM_RESET | MEM_RESET_UNDO) {
            return self.reset(base, size);
        }
        // Large pages need SeLockMemoryPrivilege, which no program has.
        if alloc_type & !MEM_TOP_DOWN == MEM_LARGE_PAGES | MEM_RESERVE | MEM_COMMIT && size != 0 && size % LARGE_PAGE == 0 {
            return Err(PRIVILEGE_NOT_HELD);
        }
        let reserve = alloc_type & MEM_RESERVE != 0;
        let commit = alloc_type & MEM_COMMIT != 0;
        if size == 0 || alloc_type & !(MEM_RESERVE | MEM_COMMIT | MEM_TOP_DOWN) != 0 || !(reserve || commit) {
            return Err(INVALID_PARAMETER);
        }
        let mut d = Deferred::new();
        let result = {
            let mut regions = self.regions.lock();
            if self.torn.load(Ordering::Relaxed) {
                return Err(PROCESS_IS_TERMINATING);
            }
            if reserve || base == 0 {
                // A new reservation.
                let (start, len) = if base == 0 {
                    // Whole pages: what is left of the 64 KiB stays free, as
                    // on Windows, though nothing else can be put there. Only
                    // stacks take all of it.
                    let unit = if matches!(kind, Kind::Stack) { GRANULARITY } else { PAGE_SIZE };
                    let len = size.checked_next_multiple_of(unit).ok_or(NO_MEMORY)?;
                    if len > MAX_REGION {
                        return Err(NO_MEMORY);
                    }
                    let find = if alloc_type & MEM_TOP_DOWN != 0 { Self::find_top_gap } else { Self::find_gap };
                    (find(&regions, len).ok_or(NO_MEMORY)?, len)
                } else {
                    let start = base & !(GRANULARITY - 1);
                    let end = base.checked_add(size).ok_or(INVALID_PARAMETER)?.checked_next_multiple_of(PAGE_SIZE).ok_or(INVALID_PARAMETER)?;
                    if start < USER_BASE || end > USER_LIMIT {
                        return Err(INVALID_PARAMETER);
                    }
                    if end - start > MAX_REGION {
                        return Err(NO_MEMORY);
                    }
                    (start, end - start)
                };
                if Self::overlaps(&regions, start, start + len) {
                    return Err(CONFLICTING_ADDRESSES);
                }
                if regions.len() >= MAX_REGIONS || self.reserved.load(Ordering::Relaxed) + len > MAX_RESERVED {
                    return Err(NO_MEMORY);
                }
                // The per-page state lives on the kernel heap: a user request
                // must not take the kernel's reserve, and failure is an error.
                let n = (len / PAGE_SIZE) as usize;
                if !pmm::user_headroom(n.div_ceil(PAGE_SIZE as usize) + 1) {
                    return Err(NO_MEMORY);
                }
                let mut pages = Vec::new();
                pages.try_reserve_exact(n).map_err(|_| NO_MEMORY)?;
                if commit {
                    self.charge(n as u64)?;
                }
                let page = state(pidx, cache);
                pages.resize(n, if commit { COMMITTED | page } else { page });
                regions.insert(start, Region { start, end: start + len, kind, pages, dying: false, alloc_prot: protect, cache, copies: 0 });
                self.reserved.fetch_add(len, Ordering::Relaxed);
                self.note_reserved();
                Ok((start, len))
            } else {
                // Commit inside an existing reservation.
                let start = base & !(PAGE_SIZE - 1);
                let end = base.checked_add(size).ok_or(INVALID_PARAMETER)?.checked_next_multiple_of(PAGE_SIZE).ok_or(INVALID_PARAMETER)?;
                let r = Self::containing(&mut regions, start).ok_or(MEMORY_NOT_ALLOCATED)?;
                if end > r.end {
                    return Err(MEMORY_NOT_ALLOCATED);
                }
                if matches!(r.kind, Kind::Image(_)) {
                    return Err(CONFLICTING_ADDRESSES);
                }
                let (from, to) = (r.page(start), r.page(end - 1) + 1);
                if let Kind::View(v) = &r.kind {
                    // Committing in a view commits the section's pages
                    // (SEC_RESERVE), for every view of it; their
                    // protections stay.
                    if !v.allows(access) || access == prot::NOACCESS || cache != Cache::WriteBack {
                        return Err(INVALID_PAGE_PROTECTION);
                    }
                    v.section.segment.commit(v.first + from as u64, v.first + to as u64)?;
                    return Ok((start, end - start));
                }
                // The kind is the reservation's, whatever is asked for now.
                let cache = r.cache;
                if cache == Cache::WriteCombining && executable(access) {
                    return Err(INVALID_PAGE_PROTECTION);
                }
                self.charge((to - from) as u64 - r.committed(from, to))?;
                for i in from..to {
                    r.pages[i] = COMMITTED | r.pages[i] & LOCKED | state(pidx, cache);
                    let va = r.start + i as u64 * PAGE_SIZE;
                    // Pages already backed take the new protection now.
                    // SAFETY: our own page tables, serialised by the lock.
                    if let Ok(pte) = unsafe { self.leaf(va) } {
                        let v = unsafe { pte.read() };
                        if owns_frame(v) {
                            unsafe { pte.write(Self::entry_for(v, access, cache)) };
                            d.flush(va);
                        }
                    }
                }
                Ok((start, end - start))
            }
        };
        self.finish(&d);
        result
    }

    /// Where a request to free `size` bytes (0: all) at `base` ends, in a
    /// region ending at `region_end`.
    fn freed_end(base: u64, size: u64, region_end: u64) -> Result<u64, NtStatus> {
        if size == 0 {
            return Ok(region_end);
        }
        let end = base.checked_add(size).and_then(|e| e.checked_next_multiple_of(PAGE_SIZE)).ok_or(INVALID_PARAMETER)?;
        if end > region_end { Err(UNABLE_TO_FREE_VM) } else { Ok(end) }
    }

    /// NtFreeVirtualMemory (MEM_RELEASE or MEM_DECOMMIT). Size 0 is the
    /// whole region and takes its base only. The errors are Windows's
    /// (k32vmerr.c); releasing a part of a region, which VirtualFree cannot
    /// ask for, is not supported.
    pub fn free(&self, base: u64, size: u64, free_type: u32) -> Result<(u64, u64), NtStatus> {
        let start = base & !(PAGE_SIZE - 1);
        if base >= USER_LIMIT {
            return Err(INVALID_PARAMETER);
        }
        match free_type {
            MEM_RELEASE => {
                let (end, committed) = {
                    let mut regions = self.regions.lock();
                    let r = Self::containing(&mut regions, start).ok_or(MEMORY_NOT_ALLOCATED)?;
                    if matches!(r.kind, Kind::Image(_) | Kind::View(_)) {
                        return Err(UNABLE_TO_DELETE_SECTION);
                    }
                    if size == 0 && start != r.start {
                        return Err(FREE_VM_NOT_AT_BASE);
                    }
                    let end = Self::freed_end(base, size, r.end)?;
                    if (start, end) != (r.start, r.end) {
                        return Err(NOT_SUPPORTED);
                    }
                    // From here on its pages fault as access violations and
                    // nothing new can be placed in its range.
                    r.dying = true;
                    (r.end, r.committed(0, r.pages.len()))
                };
                self.unmap_range(start, end);
                // Accounted under the lock, and only if the region is still
                // there: an exiting process's teardown may have taken it
                // (and its charge) in the meantime.
                let r = {
                    let mut regions = self.regions.lock();
                    let r = regions.remove(&start);
                    if r.is_some() {
                        self.reserved.fetch_sub(end - start, Ordering::Relaxed);
                        self.uncharge(committed);
                    }
                    r
                };
                drop(r);
                Ok((start, end - start))
            }
            MEM_DECOMMIT => {
                let end = {
                    let mut regions = self.regions.lock();
                    let r = Self::containing(&mut regions, start).ok_or(MEMORY_NOT_ALLOCATED)?;
                    if matches!(r.kind, Kind::Image(_) | Kind::View(_)) {
                        return Err(UNABLE_TO_DELETE_SECTION);
                    }
                    if size == 0 && start != r.start {
                        return Err(FREE_VM_NOT_AT_BASE);
                    }
                    let end = Self::freed_end(base, size, r.end)?;
                    let (from, to) = (r.page(start), r.page(end - 1) + 1);
                    let committed = r.committed(from, to);
                    for b in &mut r.pages[from..to] {
                        *b &= !(COMMITTED | LOCKED);
                    }
                    self.uncharge(committed);
                    end
                };
                // The pages fault as access violations now; drop their frames.
                self.unmap_range(start, end);
                Ok((start, end - start))
            }
            _ => Err(INVALID_PARAMETER),
        }
    }

    /// NtProtectVirtualMemory. Returns (base, size, old protection).
    pub fn protect(&self, base: u64, size: u64, protect: u32) -> Result<(u64, u64, u32), NtStatus> {
        let (protect, asked) = split(protect).ok_or(INVALID_PAGE_PROTECTION)?;
        if size == 0 {
            return Err(INVALID_PARAMETER);
        }
        let mut d = Deferred::new();
        let result = {
            let mut regions = self.regions.lock();
            let start = base & !(PAGE_SIZE - 1);
            let end = base.checked_add(size).ok_or(INVALID_PARAMETER)?.checked_next_multiple_of(PAGE_SIZE).ok_or(INVALID_PARAMETER)?;
            if end > USER_LIMIT {
                return Err(INVALID_PARAMETER);
            }
            let r = Self::containing(&mut regions, start).ok_or(CONFLICTING_ADDRESSES)?;
            if end > r.end {
                return Err(CONFLICTING_ADDRESSES);
            }
            let (from, to) = (r.page(start), r.page(end - 1) + 1);
            if (from..to).any(|i| r.pages[i] & COMMITTED == 0) {
                return Err(NOT_COMMITTED);
            }
            // A cache kind asked for here is refused for images and views,
            // and changes nothing in a program's own memory.
            if asked != Cache::WriteBack && (matches!(r.kind, Kind::Image(_) | Kind::View(_)) || copy_on_write(protect)) {
                return Err(INVALID_PARAMETER_4);
            }
            if r.cache == Cache::WriteCombining && executable(protect) {
                return Err(INVALID_PAGE_PROTECTION);
            }
            if let Kind::View(v) = &r.kind {
                if !v.allows(protect) {
                    return Err(SECTION_PROTECTION);
                }
                let seg = &v.section.segment;
                if (from..to).any(|i| !seg.committed(v.first + i as u64)) {
                    return Err(NOT_COMMITTED);
                }
            }
            let old = shown(r.pages[from]);
            for i in from..to {
                let va = r.start + i as u64 * PAGE_SIZE;
                // SAFETY: our own page tables, serialised by the lock.
                let entry = unsafe { self.leaf(va) }.map(|pte| (pte, unsafe { pte.read() }));
                let (access, cache) = r.protected(i, entry.map_or(0, |(_, v)| v), protect);
                r.pages[i] = COMMITTED | r.pages[i] & LOCKED | state(prot_index(access).ok_or(INVALID_PAGE_PROTECTION)?, cache);
                if let Ok((pte, v)) = entry && owns_frame(v) {
                    unsafe { pte.write(Self::entry_for(v, access, cache)) };
                    d.flush(va);
                }
            }
            Ok((start, end - start, old))
        };
        self.finish(&d);
        result
    }

    /// The page-table entry for the frame that `old`, an entry that owns it,
    /// maps, with protection `p`. Shared frames stay read-only so a write
    /// copies them first. A frame that is to be cached in another way than it
    /// was is left to the next fault: every processor must have dropped the
    /// old translation before its lines leave the caches.
    fn entry_for(old: u64, p: u32, cache: Cache) -> u64 {
        let (frame, was) = (old & ADDR_MASK, old & CACHE_4K);
        if p == prot::NOACCESS || was != cache.bits_4k() {
            frame | was | PROT_NONE
        } else {
            frame | was | pte_flags(p, pmm::frame_refs(frame) == 1)
        }
    }

    /// Reserves a stack: `size` bytes whose lowest page is the guard.
    /// Returns (region base, stack top). Pages are committed (and charged)
    /// as the stack grows into them.
    pub fn allocate_stack(&self, size: u64) -> Result<(u64, u64), NtStatus> {
        let size = size.clamp(GRANULARITY, 64 << 20);
        let (base, len) = self.allocate(0, size, MEM_RESERVE, prot::READWRITE, Kind::Stack)?;
        Ok((base, base + len))
    }

    /// Reserves the image's range and marks its pages committed with the
    /// image's protections; pages are mapped from the template on demand.
    /// Writable pages may each need a private copy, so they are charged now.
    pub fn map_image(&self, image: &Arc<Image>) -> Result<(), NtStatus> {
        let prots = image.prots();
        let mut pages = Vec::new();
        pages.try_reserve_exact(prots.len()).map_err(|_| NO_MEMORY)?;
        pages.extend(prots.iter().map(|&p| COMMITTED | prot_index(p).unwrap_or(0)));
        let copies = prots.iter().filter(|&&p| writable(p)).count() as u64;
        let mut regions = self.regions.lock();
        let (start, end) = (image.base, image.base + image.size);
        if start < USER_BASE || end > USER_LIMIT || Self::overlaps(&regions, start, end) {
            return Err(CONFLICTING_ADDRESSES);
        }
        self.charge(copies)?;
        regions.insert(start, Region { start, end, kind: Kind::Image(image.clone()), pages, dying: false, alloc_prot: prot::EXECUTE_WRITECOPY, cache: Cache::WriteBack, copies });
        self.reserved.fetch_add(end - start, Ordering::Relaxed);
        self.note_reserved();
        Ok(())
    }

    /// Maps `pages` pages of a data section's view at `base` (64 KiB
    /// aligned), or anywhere if None; returns where. Pages are mapped from
    /// the section's segment on demand. A copy-on-write view may need a
    /// private copy of every page, so they are charged now.
    pub fn map_view(&self, view: Arc<View>, base: Option<u64>, pages: u64) -> Result<u64, NtStatus> {
        let n = usize::try_from(pages).map_err(|_| NO_MEMORY)?;
        let len = pages.checked_mul(PAGE_SIZE).ok_or(NO_MEMORY)?;
        if n == 0 || len > MAX_RESERVED {
            return Err(NO_MEMORY);
        }
        if !pmm::user_headroom(n.div_ceil(PAGE_SIZE as usize) + 1) {
            return Err(NO_MEMORY);
        }
        // The section's cache kind goes before the one asked for. A view
        // without access has none, so such a section refuses it.
        let (access, asked) = split(view.prot).ok_or(INVALID_PAGE_PROTECTION)?;
        let cache = view.section.segment.cache;
        if cache != Cache::WriteBack && access == prot::NOACCESS {
            return Err(INVALID_PAGE_PROTECTION);
        }
        let first = if cache == Cache::WriteBack { asked } else { cache };
        let pidx = prot_index(access).ok_or(INVALID_PAGE_PROTECTION)?;
        let mut pages_state = Vec::new();
        pages_state.try_reserve_exact(n).map_err(|_| NO_MEMORY)?;
        pages_state.resize(n, COMMITTED | state(pidx, first));
        let copies = if copy_on_write(access) { pages } else { 0 };
        let mut regions = self.regions.lock();
        let start = match base {
            Some(b) => {
                if b < USER_BASE || b.checked_add(len).is_none_or(|e| e > USER_LIMIT) || Self::overlaps(&regions, b, b + len) {
                    return Err(CONFLICTING_ADDRESSES);
                }
                b
            }
            None => Self::find_gap(&regions, len).ok_or(NO_MEMORY)?,
        };
        if regions.len() >= MAX_REGIONS || self.reserved.load(Ordering::Relaxed) + len > MAX_RESERVED {
            return Err(NO_MEMORY);
        }
        self.charge(copies)?;
        let alloc_prot = access | modifier(first);
        regions.insert(start, Region { start, end: start + len, kind: Kind::View(view), pages: pages_state, dying: false, alloc_prot, cache, copies });
        self.reserved.fetch_add(len, Ordering::Relaxed);
        self.note_reserved();
        Ok(start)
    }

    /// Removes the image or view containing `addr` (NtUnmapViewOfSection).
    /// Returns a data section's view (to write back what it wrote) and its
    /// size in pages.
    pub fn unmap_view(&self, addr: u64) -> Result<Option<(Arc<View>, u64)>, NtStatus> {
        let (base, end, charge) = {
            let mut regions = self.regions.lock();
            let r = Self::containing(&mut regions, addr).ok_or(NOT_MAPPED_VIEW)?;
            // What was charged: one possible copy per writable image page,
            // and for views what map_view and copy-on-write faults charged.
            let charge = match &r.kind {
                Kind::Image(_) | Kind::View(_) => r.copies,
                _ => return Err(NOT_MAPPED_VIEW),
            };
            r.dying = true;
            (r.start, r.end, charge)
        };
        self.unmap_range(base, end);
        let r = {
            let mut regions = self.regions.lock();
            let r = regions.remove(&base);
            // An exiting process's teardown may have taken it meanwhile.
            if r.is_some() {
                self.reserved.fetch_sub(end - base, Ordering::Relaxed);
                self.uncharge(charge);
            }
            r
        };
        Ok(r.and_then(|r| match r.kind {
            Kind::View(v) => Some((v, (end - base) / PAGE_SIZE)),
            _ => None,
        }))
    }

    /// The data section view holding all of `[addr, addr + size)` (size 0:
    /// to the end of the view), and the range as segment pages, for
    /// NtFlushVirtualMemory. Images flush nothing (None).
    pub fn view_range(&self, addr: u64, size: u64) -> Result<Option<(Arc<View>, u64, u64)>, NtStatus> {
        // A range that wraps or leaves the user half is refused before
        // anything is looked at, as on Windows (STATUS_INVALID_PARAMETER).
        let asked = match size {
            0 => None,
            _ => match addr.checked_add(size).and_then(|e| e.checked_next_multiple_of(PAGE_SIZE)) {
                Some(e) if e <= USER_LIMIT => Some(e),
                _ => return Err(INVALID_PARAMETER),
            },
        };
        let mut regions = self.regions.lock();
        let r = Self::containing(&mut regions, addr).ok_or(NOT_MAPPED_VIEW)?;
        let end = asked.unwrap_or(r.end);
        if end > r.end {
            return Err(NOT_MAPPED_VIEW);
        }
        match &r.kind {
            Kind::View(v) => Ok(Some((v.clone(), v.first + r.page(addr) as u64, v.first + ((end - r.start) / PAGE_SIZE)))),
            Kind::Image(_) => Ok(None),
            _ => Err(NOT_MAPPED_VIEW),
        }
    }

    /// A free range of `len` bytes (64 KiB aligned), if there is one now.
    pub fn free_range(&self, len: u64) -> Option<u64> {
        let regions = self.regions.lock();
        Self::find_gap(&regions, len.checked_next_multiple_of(GRANULARITY)?)
    }

    /// Resolves a page fault at `addr` (error code `err`), if it is legal.
    /// A page of a mapped file that is not in memory yet is read first,
    /// which sleeps: only when `can_sleep` (no spinlock is held), else the
    /// fault fails with an in-page error.
    pub fn handle_fault(&self, addr: u64, err: u64, can_sleep: bool) -> Fault {
        self.faults.fetch_add(1, Ordering::Relaxed);
        FAULTS.fetch_add(1, Ordering::Relaxed);
        // Each read brings a page in; a racing unmap or another fault can
        // only make the next round find something else.
        for _ in 0..4 {
            match self.fault_once(addr, err) {
                Ok(f) => return f,
                Err((seg, i)) => {
                    if !can_sleep {
                        return Fault::InPageError(IN_PAGE_ERROR);
                    }
                    match seg.page_in(i) {
                        Ok(()) => {}
                        Err(COMMITMENT_LIMIT | NO_MEMORY) => return Fault::NoMemory,
                        Err(e) => return Fault::InPageError(e),
                    }
                }
            }
        }
        // Still not resolved: the access runs again and faults again.
        Fault::Handled
    }

    /// One attempt at a fault; `Err` names a file page to read in first.
    fn fault_once(&self, addr: u64, err: u64) -> Result<Fault, (Arc<Segment>, u64)> {
        let write = err & 2 != 0;
        let exec = err & 16 != 0;
        let va = addr & !(PAGE_SIZE - 1);
        let mut d = Deferred::new();
        let result = {
            let mut regions = self.regions.lock();
            let Some(r) = Self::containing(&mut regions, addr) else { return Ok(Fault::AccessViolation) };
            let i = r.page(addr);
            if matches!(r.kind, Kind::Stack) {
                if i == 0 {
                    return Ok(Fault::StackOverflow);
                }
                if r.pages[i] & COMMITTED == 0 {
                    if self.charge(1).is_err() {
                        return Ok(Fault::NoMemory);
                    }
                    r.pages[i] = COMMITTED | prot_index(prot::READWRITE).unwrap();
                }
            }
            let Some(p) = r.prot(i) else { return Ok(Fault::AccessViolation) };
            if p == prot::NOACCESS || (write && !writable(p)) || (exec && !executable(p)) {
                return Ok(Fault::AccessViolation);
            }
            let cache = cache_of(r.pages[i]);
            // A view's page of its segment.
            let view = match &r.kind {
                Kind::View(v) => Some((v.section.segment.clone(), v.first + i as u64)),
                _ => None,
            };
            // SAFETY: our own page tables, serialised by the lock.
            let pte = match unsafe { self.leaf(va) } {
                Ok(pte) => pte,
                Err(_) => match self.create_tables(va) {
                    Some(pte) => pte,
                    None => return Ok(Fault::NoMemory),
                },
            };
            let v = unsafe { pte.read() };
            if v & PROT_NONE != 0 {
                // The page is accessible again (protect changed it while it
                // was not mapped present), or cached in another way: map the
                // frame it kept.
                let frame = v & ADDR_MASK;
                if v & CACHE_4K != cache.bits_4k() {
                    vmm::flush_lines(frame);
                }
                unsafe { pte.write(Self::entry_for(frame | cache.bits_4k(), p, cache)) };
                Fault::Handled
            } else if v & PRESENT == 0 {
                // First touch. A view's page is mapped as its section's are,
                // and shows it from now on, unless this write is about to
                // copy one that nobody has touched.
                let (cache, shows) = match &view {
                    Some((seg, si)) if write && copy_on_write(p) && !seg.is_file() && seg.frame(*si) == 0 => (seg.cache, cache),
                    Some((seg, _)) => (seg.cache, seg.cache),
                    None => (cache, cache),
                };
                let (frame, own) = match (&r.kind, &view) {
                    (Kind::Image(img), _) => {
                        let f = img.frame(i);
                        if !pmm::get_frame(f) {
                            return Ok(Fault::NoMemory);
                        }
                        (f, false)
                    }
                    (_, Some((seg, si))) => match seg.lookup(*si) {
                        Lookup::Frame(f) => {
                            // A shared writable view writes the segment's
                            // page itself; a file's page only once it is
                            // written to, so the segment learns it changed.
                            let w = writable(p) && !copy_on_write(p) && (write || !seg.is_file());
                            if w && seg.is_file() {
                                seg.mark_written(*si);
                            }
                            (f, w)
                        }
                        Lookup::Read => return Err((seg.clone(), *si)),
                        Lookup::NotCommitted => return Ok(Fault::AccessViolation),
                        Lookup::NoMemory => return Ok(Fault::NoMemory),
                    },
                    _ => match pmm::alloc_user_frame() {
                        Some(f) => (f, true),
                        None => return Ok(Fault::NoMemory),
                    },
                };
                if view.is_none() && cache != Cache::WriteBack {
                    vmm::flush_lines(frame);
                }
                unsafe { pte.write(frame | pte_flags(p, own) | cache.bits_4k()) };
                r.pages[i] = COMMITTED | r.pages[i] & LOCKED | state(r.pages[i] & PROT_INDEX, shows);
                Fault::Handled
            } else if write && v & WRITABLE == 0 {
                let old = v & ADDR_MASK;
                let shared = view.as_ref().is_some_and(|(seg, si)| seg.frame(*si) == old);
                if shared && !copy_on_write(p) {
                    // A shared writable view: write the segment's page.
                    let (seg, si) = view.as_ref().unwrap();
                    if seg.is_file() {
                        seg.mark_written(*si);
                    }
                    unsafe { pte.write(v | WRITABLE) };
                } else if pmm::frame_refs(old) == 1 && !matches!(r.kind, Kind::Image(_)) && !shared {
                    // This page's own frame.
                    unsafe { pte.write(v | WRITABLE) };
                } else {
                    // Copy-on-write. A view made copy-on-write by protect
                    // was not charged for its copies when it was mapped.
                    if shared && r.alloc_prot & prot::ACCESS != p && !copy_on_write(r.alloc_prot & prot::ACCESS) {
                        if self.charge(1).is_err() {
                            return Ok(Fault::NoMemory);
                        }
                        r.copies += 1;
                    }
                    let Some(new) = pmm::alloc_user_frame() else { return Ok(Fault::NoMemory) };
                    if v & CACHE_4K != 0 {
                        vmm::flush_lines(old);
                    }
                    // SAFETY: both frames are in the direct map.
                    unsafe {
                        core::ptr::copy_nonoverlapping((HHDM + old) as *const u8, (HHDM + new) as *mut u8, PAGE_SIZE as usize);
                        if cache != Cache::WriteBack {
                            vmm::flush_lines(new);
                        }
                        pte.write(new | pte_flags(p, true) | cache.bits_4k());
                    }
                    d.release(old);
                    // A view's copied page is private now, as VirtualQuery
                    // shows (PAGE_WRITECOPY becomes PAGE_READWRITE).
                    if view.is_some() {
                        r.pages[i] = COMMITTED | r.pages[i] & LOCKED | state(prot_index(copied(p)).unwrap_or(0), cache);
                    }
                }
                d.flush(va);
                Fault::Handled
            } else {
                // Another CPU already resolved it.
                Fault::Handled
            }
        };
        self.finish(&d);
        Ok(result)
    }

    /// Calls `f` with `addr`'s place in the direct map and the bytes from it
    /// to the end of its page, once the page is there (and, to `write`, its
    /// own: copy-on-write happens first). The regions lock is held meanwhile,
    /// so another thread of the process cannot free the frame. `can_sleep` as
    /// in [`handle_fault`](Self::handle_fault).
    fn with_page(&self, addr: u64, write: bool, can_sleep: bool, f: impl FnOnce(*mut u8, usize)) -> Result<(), NtStatus> {
        let wanted = if write { PRESENT | WRITABLE } else { PRESENT };
        // A racing thread can only make us retry, never loop forever.
        for _ in 0..8 {
            {
                let _g = self.regions.lock();
                // SAFETY: our own page tables, serialised by the lock.
                let v = unsafe { self.leaf(addr) }.map_or(0, |pte| unsafe { pte.read() });
                if v & wanted == wanted {
                    let around = v & CACHE_4K != 0;
                    if around {
                        vmm::flush_lines(v & ADDR_MASK);
                    }
                    f((HHDM + (v & ADDR_MASK) + addr % PAGE_SIZE) as *mut u8, (PAGE_SIZE - addr % PAGE_SIZE) as usize);
                    if around {
                        vmm::flush_lines(v & ADDR_MASK);
                    }
                    return Ok(());
                }
            }
            if !matches!(self.handle_fault(addr, if write { 2 | 4 } else { 4 }, can_sleep), Fault::Handled) {
                break;
            }
        }
        Err(ACCESS_VIOLATION)
    }

    /// Writes `data` at `va` in this address space from kernel context
    /// (used to set up TEBs and PEBs).
    pub fn write_bytes(&self, va: u64, data: &[u8]) -> Result<(), NtStatus> {
        if self.write_from(va, data, false) == data.len() as u64 { Ok(()) } else { Err(ACCESS_VIOLATION) }
    }

    /// Writes `data` at `va` as another process may: only to committed pages
    /// that the process itself could write. Returns how many bytes it wrote.
    /// Sleeps for pages of files.
    pub fn write_open_bytes(&self, va: u64, data: &[u8]) -> u64 {
        self.write_from(va, data, true)
    }

    fn write_from(&self, va: u64, data: &[u8], as_other: bool) -> u64 {
        let mut done = 0;
        while done < data.len() {
            let Some(addr) = va.checked_add(done as u64) else { break };
            if as_other && !self.is_committed(addr) {
                break;
            }
            let copied = self.with_page(addr, true, as_other, |to, room| {
                let n = room.min(data.len() - done);
                // SAFETY: `n` bytes fit in the rest of this page.
                unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(), to, n) };
                done += n;
            });
            if copied.is_err() {
                break;
            }
        }
        done as u64
    }

    /// Fills `out` from `va` as another process may read it: committed pages
    /// that the process itself could read. Sleeps for pages of files.
    pub fn read_bytes(&self, va: u64, out: &mut [u8]) -> Result<(), NtStatus> {
        let mut done = 0;
        while done < out.len() {
            let addr = va.checked_add(done as u64).ok_or(ACCESS_VIOLATION)?;
            if !self.is_committed(addr) {
                return Err(ACCESS_VIOLATION);
            }
            self.with_page(addr, false, true, |from, room| {
                let n = room.min(out.len() - done);
                // SAFETY: `n` bytes are left in this page.
                unsafe { core::ptr::copy_nonoverlapping(from, out[done..].as_mut_ptr(), n) };
                done += n;
            })?;
        }
        Ok(())
    }

    /// Whether `va`'s page is committed: a stack does not grow for another
    /// process.
    fn is_committed(&self, va: u64) -> bool {
        let mut regions = self.regions.lock();
        Self::containing(&mut regions, va).is_some_and(|r| r.pages[r.page(va)] & COMMITTED != 0)
    }

    /// The page-table entry of a user address, if mapped (self-tests).
    pub fn mapped(&self, va: u64) -> Option<vmm::Translation> {
        let _g = self.regions.lock();
        // SAFETY: our own page tables, serialised by the lock.
        unsafe { vmm::translate_in(self.pml4, va) }
    }

    /// Physical address behind a user address, if mapped.
    pub fn translate(&self, va: u64) -> Option<u64> {
        let _g = self.regions.lock();
        // SAFETY: our own page tables, serialised by the lock.
        unsafe { vmm::translate_in(self.pml4, va) }.map(|t| t.phys)
    }

    /// What VirtualQuery reports for the page containing `va`: the run of
    /// pages from there with the same state and protection. None above the
    /// user range.
    pub fn query(&self, va: u64) -> Option<RegionInfo> {
        if va >= USER_LIMIT {
            return None;
        }
        let page = va & !(PAGE_SIZE - 1);
        let regions = self.regions.lock();
        let inside = regions.range(..=page).next_back().map(|(_, r)| r).filter(|r| page < r.end && !r.dying);
        Some(match inside {
            Some(r) => {
                let i = r.page(page);
                // A view's pages are committed as its segment's are (they
                // differ only in a SEC_RESERVE section).
                let state = |k: usize| {
                    let own = r.pages[k] & COMMITTED != 0;
                    match &r.kind {
                        Kind::View(v) => own && v.section.segment.committed(v.first + k as u64),
                        _ => own,
                    }
                };
                let b = r.pages[i];
                let committed = state(i);
                let run = (i..r.pages.len()).take_while(|&k| (r.pages[k] ^ b) & !LOCKED == 0 && state(k) == committed).count() as u64;
                RegionInfo {
                    base: page,
                    allocation_base: r.start,
                    allocation_protect: r.alloc_prot,
                    size: run * PAGE_SIZE,
                    state: if committed { MEM_COMMIT } else { MEM_RESERVE },
                    protect: if committed { shown(b) } else { 0 },
                    kind: match r.kind {
                        Kind::Image(_) => MEM_IMAGE,
                        Kind::View(_) => MEM_MAPPED,
                        _ => MEM_PRIVATE,
                    },
                }
            }
            None => {
                let next = regions.range(page..).next().map_or(USER_LIMIT, |(&start, _)| start);
                RegionInfo { base: page, allocation_base: 0, allocation_protect: 0, size: next - page, state: MEM_FREE, protect: prot::NOACCESS, kind: 0 }
            }
        })
    }

    /// The image or the view that holds `va`.
    pub fn mapping_at(&self, va: u64) -> Option<Kind> {
        let regions = self.regions.lock();
        let r = regions.range(..=va).next_back().map(|(_, r)| r).filter(|r| va < r.end && !r.dying)?;
        matches!(r.kind, Kind::Image(_) | Kind::View(_)).then(|| r.kind.clone())
    }

    pub fn region_count(&self) -> usize {
        self.regions.lock().len()
    }

    /// Unmaps every user page and frees all user page tables, without
    /// allocating (this runs when memory may be exhausted). The user half of
    /// the PML4 is detached under the lock; after one full TLB flush nothing
    /// can reach the old tables, so they are walked and freed lock-free.
    pub fn teardown(&self) {
        let mut top = [0u64; 256];
        let regions = {
            let mut regions = self.regions.lock();
            let pml4 = (HHDM + self.pml4) as *mut u64;
            for (i, e) in top.iter_mut().enumerate() {
                // SAFETY: our own PML4, serialised by the lock.
                unsafe {
                    *e = pml4.add(i).read();
                    pml4.add(i).write(0);
                }
            }
            // Under the lock, like every other change of the charge, so a
            // racing MEM_RELEASE either finished its accounting or finds
            // its region gone.
            self.reserved.store(0, Ordering::Relaxed);
            uncharge(self.charged.swap(0, Ordering::Relaxed));
            self.torn.store(true, Ordering::Relaxed);
            core::mem::take(&mut *regions)
        };
        drop(regions); // only frees memory
        if top.iter().all(|e| e & PRESENT == 0) {
            return;
        }
        smp::tlb_shootdown_mask(smp::FLUSH_ALL, self.active_cpus.load(Ordering::Acquire));
        let table = |e: u64| (HHDM + (e & ADDR_MASK)) as *const u64;
        let mut tables = 0isize;
        // SAFETY: the detached tables are reachable from nowhere else now.
        unsafe {
            for e4 in top.into_iter().filter(|e| e & PRESENT != 0) {
                for j in 0..512 {
                    let e3 = table(e4).add(j).read();
                    if e3 & PRESENT == 0 {
                        continue;
                    }
                    for k in 0..512 {
                        let e2 = table(e3).add(k).read();
                        if e2 & PRESENT == 0 {
                            continue;
                        }
                        for l in 0..512 {
                            let e1 = table(e2).add(l).read();
                            if owns_frame(e1) {
                                pmm::put_frame(e1 & ADDR_MASK);
                            }
                        }
                        pmm::free_frame(e2 & ADDR_MASK);
                        tables += 1;
                    }
                    pmm::free_frame(e3 & ADDR_MASK);
                    tables += 1;
                }
                pmm::free_frame(e4 & ADDR_MASK);
                tables += 1;
            }
        }
        pmm::note_user_tables(-tables);
    }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        self.teardown();
        pmm::free_frame(self.pml4);
    }
}
