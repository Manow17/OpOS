//! Thread-local and fiber-local storage slots (TlsAlloc, FlsAlloc).
//!
//! TLS slots live in the TEB as on Windows: 64 in `TlsSlots`, 1024 more in
//! an array `TlsExpansionSlots` points to; which are taken is recorded in
//! the PEB's bitmaps. FLS values live in a per-thread array (`FlsData` in
//! the TEB) with one callback per index, called when a thread with a
//! non-null value exits or the index is freed (the C runtimes free their
//! per-thread data this way).
//!
//! Freeing a slot clears it in every thread, as on Windows: for TLS the
//! kernel does it (NtSetInformationThread(ThreadZeroTlsCell), which also
//! reaches threads that never ran their detach code); for FLS kernel32
//! keeps a list of every thread's FLS array.

use crate::error::SetLastError;
use crate::nt::{self, peb, teb};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use opos_winabi::{peb as P, teb as T};

const TLS_OUT_OF_INDEXES: u32 = u32::MAX;
const FLS_OUT_OF_INDEXES: u32 = u32::MAX;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const MAX_FLS: usize = 4080;

type FlsCallback = unsafe extern "system" fn(usize);

struct State {
    lock: [usize; 5],
    /// The FLS arrays of the threads that have one.
    fls_arrays: Vec<usize>,
    /// FLS index -> (in use, callback).
    fls: Vec<(bool, Option<FlsCallback>)>,
}

struct Shared(UnsafeCell<State>);
// SAFETY: guarded by the critical section in `lock`.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State { lock: [usize::MAX, u32::MAX as usize, 0, 0, 0], fls_arrays: Vec::new(), fls: Vec::new() }));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    // SAFETY: the critical section serialises access; its initial words
    // are those of an initialised RTL_CRITICAL_SECTION (DebugInfo -1,
    // LockCount -1).
    unsafe {
        let s = &mut *STATE.0.get();
        let cs = s.lock.as_mut_ptr() as usize;
        nt::RtlEnterCriticalSection(cs);
        let r = f(s);
        nt::RtlLeaveCriticalSection(cs);
        r
    }
}

pub fn thread_attach() {}

pub fn thread_detach() {
    crate::uilang::thread_detach();
    run_fls_callbacks();
    crate::fiber::thread_detach();
    let exp: *mut usize = expansion(teb());
    if !exp.is_null() {
        // SAFETY: allocated by TlsSetValue.
        unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, exp as *mut u8) };
    }
}

fn expansion(t: *mut u8) -> *mut usize {
    // SAFETY: a TEB field.
    unsafe { (t.add(T::TLS_EXPANSION_SLOTS) as *const *mut usize).read() }
}

/// Bit `i` of the TLS bitmaps (64 main + 1024 expansion bits).
fn tls_bit(i: usize) -> (*mut u32, u32) {
    let (base, bit) = if i < 64 { (P::TLS_BITMAP_BITS, i) } else { (P::TLS_EXPANSION_BITMAP_BITS, i - 64) };
    // SAFETY: PEB bitmap words.
    (unsafe { peb().add(base + 4 * (bit / 32)) } as *mut u32, 1 << (bit % 32))
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsAlloc() -> u32 {
    let r = with(|_| {
        for i in 0..T::TLS_SLOT_COUNT + T::TLS_EXPANSION_SLOT_COUNT {
            let (w, b) = tls_bit(i);
            // SAFETY: a PEB bitmap word, under the lock.
            unsafe {
                if w.read() & b == 0 {
                    w.write(w.read() | b);
                    return Some(i as u32);
                }
            }
        }
        None
    });
    r.unwrap_or_else(|| {
        SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
        TLS_OUT_OF_INDEXES
    })
}

fn slot(t: *mut u8, i: usize, create: bool) -> Option<*mut usize> {
    if i < T::TLS_SLOT_COUNT {
        // SAFETY: TEB slots.
        return Some(unsafe { t.add(T::TLS_SLOTS + 8 * i) } as *mut usize);
    }
    let mut exp = expansion(t);
    if exp.is_null() {
        if !create {
            return None;
        }
        // SAFETY: a zeroed array for this thread.
        exp = unsafe { nt::RtlAllocateHeap(nt::process_heap(), 8, 8 * T::TLS_EXPANSION_SLOT_COUNT) } as *mut usize;
        if exp.is_null() {
            return None;
        }
        // SAFETY: the TEB field of the current thread.
        unsafe { (t.add(T::TLS_EXPANSION_SLOTS) as *mut *mut usize).write(exp) };
    }
    // SAFETY: inside the expansion array.
    Some(unsafe { exp.add(i - T::TLS_SLOT_COUNT) })
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsFree(index: u32) -> i32 {
    let i = index as usize;
    if i >= T::TLS_SLOT_COUNT + T::TLS_EXPANSION_SLOT_COUNT {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ok = with(|_| {
        let (w, b) = tls_bit(i);
        // SAFETY: a PEB bitmap word, under the lock.
        if unsafe { w.read() } & b == 0 {
            return false;
        }
        // The kernel clears the slot in every thread of the process
        // (ThreadZeroTlsCell = 10), before the index can be taken again.
        let mut index = index;
        // SAFETY: valid arguments; the current-thread pseudo-handle.
        unsafe { nt::NtSetInformationThread(usize::MAX - 1, 10, &raw mut index as *mut u8, 4) };
        // SAFETY: as above.
        unsafe { w.write(w.read() & !b) };
        true
    });
    if !ok {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    i32::from(ok)
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsGetValue(index: u32) -> usize {
    let i = index as usize;
    if i >= T::TLS_SLOT_COUNT + T::TLS_EXPANSION_SLOT_COUNT {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // TlsGetValue reports success through the last error.
    SetLastError(0);
    // SAFETY: a slot of our own TEB.
    slot(teb(), i, false).map_or(0, |p| unsafe { p.read() })
}

/// TlsGetValue without touching the last error (Windows 11).
#[unsafe(no_mangle)]
pub extern "system" fn TlsGetValue2(index: u32) -> usize {
    let i = index as usize;
    if i >= T::TLS_SLOT_COUNT + T::TLS_EXPANSION_SLOT_COUNT {
        return 0;
    }
    // SAFETY: a slot of our own TEB.
    slot(teb(), i, false).map_or(0, |p| unsafe { p.read() })
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsSetValue(index: u32, value: usize) -> i32 {
    let i = index as usize;
    if i >= T::TLS_SLOT_COUNT + T::TLS_EXPANSION_SLOT_COUNT {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    match slot(teb(), i, true) {
        Some(p) => {
            // SAFETY: a slot of our own TEB.
            unsafe { p.write(value) };
            1
        }
        None => {
            SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
            0
        }
    }
}

// ------------------------------------------------------------------ FLS ----

/// This thread's FLS array (index -> value), created on first use.
fn fls_data(create: bool) -> *mut usize {
    // SAFETY: the TEB field.
    let mut d = unsafe { (teb().add(T::FLS_DATA) as *const *mut usize).read() };
    if d.is_null() && create {
        // SAFETY: a zeroed array for this thread.
        d = unsafe { nt::RtlAllocateHeap(nt::process_heap(), 8, 8 * MAX_FLS) } as *mut usize;
        if !d.is_null() {
            with(|s| s.fls_arrays.push(d as usize));
            // SAFETY: the TEB field.
            unsafe { (teb().add(T::FLS_DATA) as *mut *mut usize).write(d) };
        }
    }
    d
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsAlloc(callback: Option<FlsCallback>) -> u32 {
    let r = with(|s| {
        let i = match s.fls.iter().position(|&(used, _)| !used) {
            Some(i) => i,
            None if s.fls.len() < MAX_FLS => {
                s.fls.push((false, None));
                s.fls.len() - 1
            }
            None => return None,
        };
        s.fls[i] = (true, callback);
        // A reused index starts out empty in this thread.
        let d = fls_data(false);
        if !d.is_null() {
            // SAFETY: inside the array.
            unsafe { d.add(i).write(0) };
        }
        Some(i as u32)
    });
    r.unwrap_or_else(|| {
        SetLastError(ERROR_NO_MORE_ITEMS);
        FLS_OUT_OF_INDEXES
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsFree(index: u32) -> i32 {
    let i = index as usize;
    // Every thread's value is cleared and handed to the callback, on this
    // thread, as on Windows.
    let freed = with(|s| match s.fls.get_mut(i) {
        Some(e) if e.0 => {
            let cb = e.1;
            *e = (false, None);
            let mut values = Vec::new();
            for &a in &s.fls_arrays {
                // SAFETY: a live thread's array (removed from the list
                // before it is freed), under the lock.
                let at = unsafe { (a as *mut usize).add(i) };
                // SAFETY: as above.
                let v = unsafe { at.read() };
                if v != 0 {
                    // SAFETY: as above.
                    unsafe { at.write(0) };
                    values.push(v);
                }
            }
            Some((cb, values))
        }
        _ => None,
    });
    let Some((cb, values)) = freed else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if let Some(f) = cb {
        for v in values {
            // SAFETY: the program's callback.
            unsafe { f(v) };
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsGetValue(index: u32) -> usize {
    let i = index as usize;
    if i >= MAX_FLS {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    SetLastError(0);
    let d = fls_data(false);
    // SAFETY: inside the array.
    if d.is_null() { 0 } else { unsafe { d.add(i).read() } }
}

/// FlsGetValue without touching the last error (Windows 11).
#[unsafe(no_mangle)]
pub extern "system" fn FlsGetValue2(index: u32) -> usize {
    let i = index as usize;
    let d = fls_data(false);
    // SAFETY: inside the array.
    if i >= MAX_FLS || d.is_null() { 0 } else { unsafe { d.add(i).read() } }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsSetValue(index: u32, value: usize) -> i32 {
    let i = index as usize;
    if i >= MAX_FLS {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let d = fls_data(true);
    if d.is_null() {
        SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
        return 0;
    }
    // SAFETY: inside the array.
    unsafe { d.add(i).write(value) };
    1
}

/// Calls the FLS callbacks for this thread's non-null values and frees its
/// FLS array (thread exit).
pub fn run_fls_callbacks() {
    let d = fls_data(false);
    // SAFETY: this thread's array, which it has no more use for.
    unsafe {
        end_fls(d);
        (teb().add(T::FLS_DATA) as *mut usize).write(0);
    }
}

/// Calls the FLS callbacks for the non-null values in an FLS array, and frees
/// it: a thread's or a fiber's that ends.
///
/// # Safety
/// `d` is null or an array of [`fls_data`]'s, which nobody uses after this.
pub unsafe fn end_fls(d: *mut usize) {
    if d.is_null() {
        return;
    }
    with(|s| s.fls_arrays.retain(|&a| a != d as usize));
    let callbacks: Vec<(usize, Option<FlsCallback>)> = with(|s| s.fls.iter().enumerate().filter(|(_, e)| e.0).map(|(i, e)| (i, e.1)).collect());
    for (i, cb) in callbacks {
        // SAFETY: inside the array.
        let v = unsafe { d.add(i).read() };
        if v != 0 {
            // SAFETY: as above.
            unsafe { d.add(i).write(0) };
            if let Some(f) = cb {
                // SAFETY: the program's callback.
                unsafe { f(v) };
            }
        }
    }
    // SAFETY: the caller's contract.
    unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, d as *mut u8) };
}
