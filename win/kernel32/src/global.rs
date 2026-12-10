//! Global and local memory: `GlobalAlloc`, `LocalAlloc` and the rest,
//! fixed and moveable (the clipboard's data, DDE, old programs).
//!
//! On Win32 the global and local functions are the same thing, and so
//! they are here: a block from one may be given to the other. A *fixed*
//! block is a pointer into the process heap. A *moveable* block is a
//! handle: the address of the second half of a 16-byte entry in a handle
//! table, so `h & 15` is 8 (fixed pointers are 16-aligned and give 0) and
//! the handle points at the data's address, as on Windows. Locking
//! returns the data and counts (up to 255); the data may move while the
//! block is unlocked. Each moveable block's data starts 16 bytes into its
//! heap block, after a header naming its handle, so that `GlobalHandle`
//! finds the handle of a locked pointer.
//!
//! Measured on Windows 11 (win/tests/c/globalmem.c):
//!
//! * GlobalAlloc: flags outside GMEM_VALID_FLAGS (0x7F72; 0x0F72 for
//!   LocalAlloc) fail with ERROR_INVALID_PARAMETER; too large,
//!   ERROR_NOT_ENOUGH_MEMORY. A fixed block of 0 bytes is 1 byte
//!   (GlobalSize 1; LocalAlloc's is 0). A moveable block of 0 bytes is
//!   born discarded.
//! * GlobalFlags: the lock count (saturating at 255), GMEM_DISCARDABLE
//!   (LocalFlags: LMEM_DISCARDABLE, 0xF00), GMEM_DDESHARE (also from
//!   GMEM_SHARE), GMEM_DISCARDED; 0 for a fixed block; GMEM_INVALID_HANDLE
//!   and ERROR_INVALID_HANDLE for a freed handle or NULL.
//! * GlobalLock: a fixed block's own pointer; NULL for NULL (no error),
//!   ERROR_DISCARDED for a discarded block, ERROR_INVALID_HANDLE for a
//!   freed one. GlobalUnlock: TRUE for a fixed block, NULL and a freed
//!   handle (that one with ERROR_INVALID_HANDLE); TRUE while the count
//!   stays above 0, FALSE and error 0 when it reaches 0, FALSE and
//!   ERROR_NOT_LOCKED when it was 0.
//! * GlobalReAlloc: GMEM_MODIFY changes GMEM_DISCARDABLE (or turns a fixed
//!   block into a new moveable handle with GMEM_MOVEABLE: Windows's
//!   GlobalFlags of it show GMEM_DDESHARE in some programs and not in
//!   others, OpOS's do not); size 0 with
//!   GMEM_MOVEABLE discards an unlocked block (a locked one, or no
//!   GMEM_MOVEABLE: NULL, the error left alone); a discarded block is
//!   given new memory (GMEM_ZEROINIT zeroes it); a locked block grows only
//!   in place unless GMEM_MOVEABLE is given (else NULL and
//!   ERROR_NOT_ENOUGH_MEMORY); a fixed block moves only with
//!   GMEM_MOVEABLE.
//! * GlobalFree: NULL on success, also for a locked block; a freed handle
//!   comes back with ERROR_INVALID_HANDLE. GlobalSize of a discarded block
//!   is 0 (no error), of NULL or a freed handle 0 and ERROR_INVALID_HANDLE.
//! * GlobalHandle of a locked pointer gives its handle, of a fixed block
//!   the block, of NULL NULL and ERROR_INVALID_HANDLE. (Windows reports
//!   heap corruption for a pointer that is no block, or for a handle: not
//!   reproduced.)

use crate::error::SetLastError;
use crate::nt;
use core::cell::UnsafeCell;

const GMEM_MOVEABLE: u32 = 0x2;
const GMEM_ZEROINIT: u32 = 0x40;
const GMEM_MODIFY: u32 = 0x80;
const GMEM_DISCARDABLE: u32 = 0x100;
const GMEM_DDESHARE: u32 = 0x2000;
const GMEM_DISCARDED: u32 = 0x4000;
const GMEM_INVALID_HANDLE: u32 = 0x8000;
const GMEM_VALID_FLAGS: u32 = 0x7F72;
const LMEM_VALID_FLAGS: u32 = 0x0F72;
const LMEM_DISCARDABLE: u32 = 0x0F00;

const ERROR_INVALID_HANDLE: u32 = crate::error::ERROR_INVALID_HANDLE;
const ERROR_NOT_ENOUGH_MEMORY: u32 = crate::error::ERROR_NOT_ENOUGH_MEMORY;
const ERROR_INVALID_PARAMETER: u32 = crate::error::ERROR_INVALID_PARAMETER;
const ERROR_DISCARDED: u32 = 157;
const ERROR_NOT_LOCKED: u32 = 158;

const HEAP_ZERO_MEMORY: u32 = 0x8;
const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;

/// An entry's flags (its first two bytes).
const E_USED: u16 = 1;
const E_DISCARDABLE: u16 = 2;
const E_DDESHARE: u16 = 4;

/// The handle table: reserved once, committed as it fills.
const TABLE_RESERVE: usize = 16 << 20;
const TABLE_COMMIT: usize = 64 << 10;
const ENTRY: usize = 16;

/// The header before a moveable block's data: a mark and the handle.
const HEADER: usize = 16;
const MARK: u64 = 0x4D45_4D47_534F_504F; // "OPOSGMEM"

struct Table {
    base: usize,
    committed: usize,
    /// Bytes of the table handed out so far.
    used: usize,
    /// The first free entry (0: none); a free entry's data field holds
    /// the next one.
    free: usize,
}

struct State {
    lock: UnsafeCell<[usize; 5]>,
    table: UnsafeCell<Table>,
}

// SAFETY: the table is used only under the critical section.
unsafe impl Sync for State {}

static STATE: State = State { lock: UnsafeCell::new([usize::MAX, u32::MAX as usize, 0, 0, 0]), table: UnsafeCell::new(Table { base: 0, committed: 0, used: 0, free: 0 }) };

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let cs = STATE.lock.get() as usize;
    // SAFETY: an initialised critical section; the table is reached only
    // while it is held.
    unsafe {
        nt::RtlEnterCriticalSection(cs);
        let r = f(&mut *STATE.table.get());
        nt::RtlLeaveCriticalSection(cs);
        r
    }
}

fn heap() -> usize {
    nt::process_heap()
}

/// An entry's fields.
fn eflags(e: usize) -> u16 {
    // SAFETY: a committed entry of the table.
    unsafe { (e as *const u16).read() }
}

fn set_flags(e: usize, f: u16) {
    // SAFETY: as above.
    unsafe { (e as *mut u16).write(f) }
}

fn lock_count(e: usize) -> u8 {
    // SAFETY: as above.
    unsafe { ((e + 2) as *const u8).read() }
}

fn set_lock_count(e: usize, n: u8) {
    // SAFETY: as above.
    unsafe { ((e + 2) as *mut u8).write(n) }
}

fn data(e: usize) -> usize {
    // SAFETY: as above.
    unsafe { ((e + 8) as *const usize).read() }
}

fn set_data(e: usize, p: usize) {
    // SAFETY: as above.
    unsafe { ((e + 8) as *mut usize).write(p) }
}

impl Table {
    /// The entry of moveable handle `h`, if it is one in use.
    fn entry(&self, h: usize) -> Option<usize> {
        if h & 15 != 8 || self.base == 0 {
            return None;
        }
        let e = h - 8;
        if e < self.base || e >= self.base + self.used {
            return None;
        }
        (eflags(e) & E_USED != 0).then_some(e)
    }

    /// A new entry (flags E_USED, unlocked, no data).
    fn take(&mut self) -> Option<usize> {
        let e = if self.free != 0 {
            let e = self.free;
            self.free = data(e);
            e
        } else {
            if self.base == 0 {
                let b = crate::memory::VirtualAlloc(0, TABLE_RESERVE, 0x2000, 4);
                if b == 0 {
                    return None;
                }
                self.base = b;
            }
            if self.used == self.committed {
                if self.committed == TABLE_RESERVE || crate::memory::VirtualAlloc(self.base + self.committed, TABLE_COMMIT, 0x1000, 4) == 0 {
                    return None;
                }
                self.committed += TABLE_COMMIT;
            }
            let e = self.base + self.used;
            self.used += ENTRY;
            e
        };
        set_flags(e, E_USED);
        set_lock_count(e, 0);
        set_data(e, 0);
        Some(e)
    }

    fn give_back(&mut self, e: usize) {
        set_flags(e, 0);
        set_lock_count(e, 0);
        set_data(e, self.free);
        self.free = e;
    }
}

/// New data for the moveable handle `h`: `n` bytes after the header.
fn new_data(h: usize, n: usize, zero: bool) -> Option<usize> {
    let size = n.checked_add(HEADER)?;
    // SAFETY: a plain heap call.
    let b = unsafe { nt::RtlAllocateHeap(heap(), if zero { HEAP_ZERO_MEMORY } else { 0 }, size) } as usize;
    if b == 0 {
        return None;
    }
    // SAFETY: the header of the new block.
    unsafe {
        (b as *mut u64).write(MARK);
        ((b + 8) as *mut usize).write(h);
    }
    Some(b + HEADER)
}

fn free_data(p: usize) {
    // SAFETY: data made by new_data.
    unsafe { nt::RtlFreeHeap(heap(), 0, (p - HEADER) as *mut u8) };
}

fn data_size(p: usize) -> usize {
    // SAFETY: data made by new_data.
    unsafe { nt::RtlSizeHeap(heap(), 0, (p - HEADER) as *mut u8) }.saturating_sub(HEADER)
}

fn resize_data(p: usize, n: usize, zero: bool, in_place: bool) -> Option<usize> {
    let size = n.checked_add(HEADER)?;
    let f = if zero { HEAP_ZERO_MEMORY } else { 0 } | if in_place { HEAP_REALLOC_IN_PLACE_ONLY } else { 0 };
    // SAFETY: data made by new_data.
    let b = unsafe { nt::RtlReAllocateHeap(heap(), f, (p - HEADER) as *mut u8, size) } as usize;
    (b != 0).then_some(b + HEADER)
}

/// The moveable handle whose data `p` is, if it is one.
fn handle_of(t: &Table, p: usize) -> Option<usize> {
    if p & 15 != 0 || p < HEADER {
        return None;
    }
    // SAFETY: the 16 bytes before a heap block (its header) or before a
    // moveable block's data (ours) are readable.
    let (mark, h) = unsafe { (((p - HEADER) as *const u64).read(), ((p - HEADER + 8) as *const usize).read()) };
    if mark != MARK {
        return None;
    }
    let e = t.entry(h)?;
    (data(e) == p).then_some(h)
}

fn alloc(flags: u32, n: usize, local: bool) -> usize {
    if flags & !if local { LMEM_VALID_FLAGS } else { GMEM_VALID_FLAGS } != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let zero = flags & GMEM_ZEROINIT != 0;
    if flags & GMEM_MOVEABLE == 0 {
        let n = if local { n } else { n.max(1) };
        // SAFETY: a plain heap call.
        let p = unsafe { nt::RtlAllocateHeap(heap(), if zero { HEAP_ZERO_MEMORY } else { 0 }, n) } as usize;
        if p == 0 {
            SetLastError(ERROR_NOT_ENOUGH_MEMORY);
        }
        return p;
    }
    let disc = flags & if local { LMEM_DISCARDABLE } else { GMEM_DISCARDABLE } != 0;
    let r = with(|t| {
        let e = t.take()?;
        let h = e + 8;
        set_flags(e, E_USED | if disc { E_DISCARDABLE } else { 0 } | if flags & GMEM_DDESHARE != 0 { E_DDESHARE } else { 0 });
        if n != 0 {
            match new_data(h, n, zero) {
                Some(p) => set_data(e, p),
                None => {
                    t.give_back(e);
                    return None;
                }
            }
        }
        Some(h)
    });
    r.unwrap_or_else(|| {
        SetLastError(ERROR_NOT_ENOUGH_MEMORY);
        0
    })
}

fn lock(h: usize) -> usize {
    if h == 0 {
        return 0;
    }
    if h & 15 != 8 {
        return h;
    }
    let r = with(|t| {
        let e = t.entry(h).ok_or(ERROR_INVALID_HANDLE)?;
        let p = data(e);
        if p == 0 {
            return Err(ERROR_DISCARDED);
        }
        set_lock_count(e, lock_count(e).saturating_add(1));
        Ok(p)
    });
    r.unwrap_or_else(|e| {
        SetLastError(e);
        0
    })
}

fn unlock(h: usize) -> i32 {
    if h == 0 || h & 15 != 8 {
        return 1;
    }
    let r = with(|t| {
        let Some(e) = t.entry(h) else { return Err(ERROR_INVALID_HANDLE) };
        let n = lock_count(e);
        if n == 0 {
            return Err(ERROR_NOT_LOCKED);
        }
        set_lock_count(e, n - 1);
        Ok(n > 1)
    });
    match r {
        Ok(true) => 1,
        Ok(false) => {
            SetLastError(0);
            0
        }
        Err(ERROR_INVALID_HANDLE) => {
            SetLastError(ERROR_INVALID_HANDLE);
            1
        }
        Err(e) => {
            SetLastError(e);
            0
        }
    }
}

fn size(h: usize) -> usize {
    if h == 0 {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    if h & 15 != 8 {
        // SAFETY: a plain heap call (the heap checks the block).
        let s = unsafe { nt::RtlSizeHeap(heap(), 0, h as *mut u8) };
        if s == usize::MAX {
            SetLastError(ERROR_INVALID_HANDLE);
            return 0;
        }
        return s;
    }
    let r = with(|t| t.entry(h).map(|e| if data(e) == 0 { 0 } else { data_size(data(e)) }));
    r.unwrap_or_else(|| {
        SetLastError(ERROR_INVALID_HANDLE);
        0
    })
}

fn flags_of(h: usize, local: bool) -> u32 {
    if h == 0 {
        SetLastError(ERROR_INVALID_HANDLE);
        return GMEM_INVALID_HANDLE;
    }
    if h & 15 != 8 {
        return 0;
    }
    let r = with(|t| {
        t.entry(h).map(|e| {
            let f = eflags(e);
            u32::from(lock_count(e))
                | if f & E_DISCARDABLE != 0 { if local { LMEM_DISCARDABLE } else { GMEM_DISCARDABLE } } else { 0 }
                | if f & E_DDESHARE != 0 { GMEM_DDESHARE } else { 0 }
                | if data(e) == 0 { GMEM_DISCARDED } else { 0 }
        })
    });
    r.unwrap_or_else(|| {
        SetLastError(ERROR_INVALID_HANDLE);
        GMEM_INVALID_HANDLE
    })
}

fn free(h: usize) -> usize {
    if h == 0 {
        return 0;
    }
    if h & 15 != 8 {
        // SAFETY: a plain heap call.
        if unsafe { nt::RtlFreeHeap(heap(), 0, h as *mut u8) } == 0 {
            SetLastError(ERROR_INVALID_HANDLE);
            return h;
        }
        return 0;
    }
    let ok = with(|t| {
        let Some(e) = t.entry(h) else { return false };
        if data(e) != 0 {
            free_data(data(e));
        }
        t.give_back(e);
        true
    });
    if ok {
        0
    } else {
        SetLastError(ERROR_INVALID_HANDLE);
        h
    }
}

fn handle(p: usize) -> usize {
    if p == 0 {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    with(|t| {
        if t.entry(p).is_some() {
            return p;
        }
        handle_of(t, p).unwrap_or(p)
    })
}

fn realloc(h: usize, n: usize, flags: u32, local: bool) -> usize {
    let zero = flags & GMEM_ZEROINIT != 0;
    let moveable = flags & GMEM_MOVEABLE != 0;
    if h == 0 {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    if h & 15 != 8 {
        // A fixed block.
        if flags & GMEM_MODIFY != 0 {
            if !moveable {
                return h;
            }
            // Made moveable: a new handle with the same contents.
            // SAFETY: a plain heap call.
            let s = unsafe { nt::RtlSizeHeap(heap(), 0, h as *mut u8) };
            if s == usize::MAX {
                SetLastError(ERROR_INVALID_HANDLE);
                return 0;
            }
            let m = alloc(GMEM_MOVEABLE, s, local);
            if m == 0 {
                return 0;
            }
            let p = lock(m);
            if p != 0 {
                // SAFETY: both blocks hold `s` bytes.
                unsafe { core::ptr::copy_nonoverlapping(h as *const u8, p as *mut u8, s) };
                unlock(m);
            }
            free(h);
            return m;
        }
        let f = if zero { HEAP_ZERO_MEMORY } else { 0 } | if moveable { 0 } else { HEAP_REALLOC_IN_PLACE_ONLY };
        // SAFETY: a plain heap call.
        let q = unsafe { nt::RtlReAllocateHeap(heap(), f, h as *mut u8, n) } as usize;
        if q == 0 {
            SetLastError(ERROR_NOT_ENOUGH_MEMORY);
        }
        return q;
    }
    let r = with(|t| {
        let e = t.entry(h).ok_or(Some(ERROR_INVALID_HANDLE))?;
        if flags & GMEM_MODIFY != 0 {
            let disc = flags & if local { LMEM_DISCARDABLE } else { GMEM_DISCARDABLE } != 0;
            set_flags(e, (eflags(e) & !E_DISCARDABLE) | if disc { E_DISCARDABLE } else { 0 });
            return Ok(h);
        }
        let p = data(e);
        if n == 0 {
            if !moveable || lock_count(e) != 0 {
                return Err(None);
            }
            if p != 0 {
                free_data(p);
                set_data(e, 0);
            }
            return Ok(h);
        }
        let q = if p == 0 { new_data(h, n, zero) } else { resize_data(p, n, zero, lock_count(e) != 0 && !moveable) };
        let q = q.ok_or(Some(ERROR_NOT_ENOUGH_MEMORY))?;
        set_data(e, q);
        Ok(h)
    });
    r.unwrap_or_else(|e| {
        if let Some(e) = e {
            SetLastError(e);
        }
        0
    })
}

// ---------------------------------------------------------------- exports ----

#[unsafe(no_mangle)]
pub extern "system" fn GlobalAlloc(flags: u32, bytes: usize) -> usize {
    alloc(flags, bytes, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalReAlloc(h: usize, bytes: usize, flags: u32) -> usize {
    realloc(h, bytes, flags, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalLock(h: usize) -> usize {
    lock(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalUnlock(h: usize) -> i32 {
    unlock(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalSize(h: usize) -> usize {
    size(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalFlags(h: usize) -> u32 {
    flags_of(h, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalFree(h: usize) -> usize {
    free(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalHandle(p: usize) -> usize {
    handle(p)
}

/// GlobalWire and GlobalUnWire, from 16-bit Windows: lock and unlock.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalWire(h: usize) -> usize {
    lock(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalUnWire(h: usize) -> i32 {
    unlock(h)
}

/// LocalAlloc: as GlobalAlloc (a fixed block of 0 bytes stays 0 bytes).
#[unsafe(no_mangle)]
pub extern "system" fn LocalAlloc(flags: u32, bytes: usize) -> *mut u8 {
    alloc(flags, bytes, true) as *mut u8
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalReAlloc(h: *mut u8, bytes: usize, flags: u32) -> *mut u8 {
    realloc(h as usize, bytes, flags, true) as *mut u8
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalLock(h: usize) -> usize {
    lock(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalUnlock(h: usize) -> i32 {
    unlock(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalSize(h: *mut u8) -> usize {
    size(h as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalFlags(h: usize) -> u32 {
    flags_of(h, true)
}

/// Returns null when the block was freed (or `h` was null), else `h`.
#[unsafe(no_mangle)]
pub extern "system" fn LocalFree(h: *mut u8) -> *mut u8 {
    free(h as usize) as *mut u8
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalHandle(p: usize) -> usize {
    handle(p)
}
