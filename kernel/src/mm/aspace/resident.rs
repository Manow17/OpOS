//! What programs say about pages being in memory: NtLockVirtualMemory, and
//! MEM_RESET and MEM_RESET_UNDO of NtAllocateVirtualMemory.
//!
//! OpOS never pages out, so a page that has been brought in stays. Locking
//! brings pages in and marks them; the mark is there for the answers Windows
//! gives (STATUS_WAS_LOCKED, STATUS_NOT_LOCKED). It is not counted, so a page
//! is unlocked by the first NtUnlockVirtualMemory, and it goes with the
//! page's memory. MEM_RESET lets go of data, but nothing takes it.

use super::{AddressSpace, GRANULARITY, Kind, LOCKED, Region, USER_BASE, USER_LIMIT, shown};
use crate::mm::PAGE_SIZE;
use crate::mm::vmm::flags::{PRESENT, WRITABLE};
use crate::ntstatus::*;
use alloc::collections::BTreeMap;

/// The whole pages that hold `size` bytes at `base`.
fn pages_around(base: u64, size: u64) -> Result<(u64, u64), NtStatus> {
    let end = base.checked_add(size).and_then(|e| e.checked_next_multiple_of(PAGE_SIZE)).ok_or(INVALID_PARAMETER)?;
    if size == 0 || end > USER_LIMIT {
        return Err(INVALID_PARAMETER);
    }
    Ok((base & !(PAGE_SIZE - 1), end))
}

/// The highest place for `len` bytes in the gap from `from` to `to`.
fn top_of_gap(from: u64, to: u64, len: u64) -> Option<u64> {
    to.checked_sub(len).map(|start| start & !(GRANULARITY - 1)).filter(|&start| start >= from)
}

impl AddressSpace {
    /// The highest free place for `len` bytes (MEM_TOP_DOWN).
    pub(super) fn find_top_gap(regions: &BTreeMap<u64, Region>, len: u64) -> Option<u64> {
        let mut to = USER_LIMIT;
        for r in regions.values().rev() {
            let found = top_of_gap(r.end.next_multiple_of(GRANULARITY), to, len);
            if found.is_some() {
                return found;
            }
            to = r.start;
        }
        top_of_gap(USER_BASE, to, len)
    }

    /// Whether `test` holds for the state of every page from `start` to
    /// `end`; false too if a page belongs to nothing. Stops at the first.
    fn every_page(regions: &mut BTreeMap<u64, Region>, start: u64, end: u64, mut test: impl FnMut(&mut u8) -> bool) -> bool {
        let mut at = start;
        while at < end {
            let Some(r) = Self::containing(regions, at) else { return false };
            let to = r.end.min(end);
            let (first, last) = (r.page(at), r.page(to - 1));
            if !r.pages[first..=last].iter_mut().all(&mut test) {
                return false;
            }
            at = to;
        }
        true
    }

    /// NtLockVirtualMemory: brings the pages of `[base, base + size)` in.
    /// Returns where they start, their size, and whether one was locked.
    pub fn lock_pages(&self, base: u64, size: u64) -> Result<(u64, u64, bool), NtStatus> {
        let (start, end) = pages_around(base, size)?;
        for page in (start..end).step_by(PAGE_SIZE as usize) {
            if crate::proc::current_killed() {
                return Err(PROCESS_IS_TERMINATING);
            }
            self.with_page(page, false, true, |_, _| ())?;
        }
        let mut before = false;
        let all = Self::every_page(&mut self.regions.lock(), start, end, |state| {
            before |= *state & LOCKED != 0;
            *state |= LOCKED;
            true
        });
        // (Freed meanwhile by another thread.)
        if all { Ok((start, end - start, before)) } else { Err(ACCESS_VIOLATION) }
    }

    /// NtUnlockVirtualMemory: all the pages must be locked.
    pub fn unlock_pages(&self, base: u64, size: u64) -> Result<(u64, u64), NtStatus> {
        let (start, end) = pages_around(base, size)?;
        let mut regions = self.regions.lock();
        if !Self::every_page(&mut regions, start, end, |state| *state & LOCKED != 0) {
            return Err(NOT_LOCKED);
        }
        Self::every_page(&mut regions, start, end, |state| {
            *state &= !LOCKED;
            true
        });
        Ok((start, end - start))
    }

    /// The PSAPI_WORKING_SET_EX_BLOCK of the page at `va`: 0 if it is not in
    /// memory (or was not touched yet).
    pub fn residence(&self, va: u64) -> u64 {
        const VALID: u64 = 1;
        const ONE_SHARE: u64 = 1 << 1;
        const SHARED: u64 = 1 << 15;
        const IS_LOCKED: u64 = 1 << 22;
        let mut regions = self.regions.lock();
        let Some(r) = Self::containing(&mut regions, va) else { return 0 };
        let state = r.pages[r.page(va)];
        // SAFETY: our own page tables, serialised by the lock.
        let entry = unsafe { self.leaf(va) }.map_or(0, |pte| unsafe { pte.read() });
        if entry & PRESENT == 0 {
            return 0;
        }
        let shared = match &r.kind {
            Kind::View(_) => !r.is_copy(r.page(va), entry),
            Kind::Image(_) => entry & WRITABLE == 0,
            _ => false,
        };
        let locked = if state & LOCKED != 0 { IS_LOCKED } else { 0 };
        VALID | u64::from(shown(state)) << 4 | locked | if shared { SHARED | ONE_SHARE } else { 0 }
    }

    /// MEM_RESET and MEM_RESET_UNDO: the pages that lie wholly in the range,
    /// which is in one reservation or view. Their data stays, so there is
    /// nothing to undo (Windows says so when nothing was reset).
    pub(super) fn reset(&self, base: u64, size: u64) -> Result<(u64, u64), NtStatus> {
        if size == 0 {
            return Err(INVALID_PARAMETER);
        }
        let start = base.checked_next_multiple_of(PAGE_SIZE).ok_or(CONFLICTING_ADDRESSES)?;
        let end = base.checked_add(size).ok_or(INVALID_PARAMETER)? & !(PAGE_SIZE - 1);
        if end <= start {
            return Err(CONFLICTING_ADDRESSES);
        }
        let mut regions = self.regions.lock();
        let region = Self::containing(&mut regions, start).filter(|r| end <= r.end && !matches!(r.kind, Kind::Image(_)));
        region.map(|_| (start, end - start)).ok_or(CONFLICTING_ADDRESSES)
    }
}
