//! Queries: handles that are open or not, for there is nothing in them.

use crate::{Any, PDH_FILE_NOT_FOUND, PDH_INVALID_ARGUMENT, PDH_INVALID_HANDLE, PDH_MEMORY_ALLOCATION_FAILURE, PDH_NO_DATA};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The handles of the open queries, 0 where there is none.
static OPEN: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
/// The next handle: none comes twice, so a closed one stays invalid.
static NEXT: AtomicUsize = AtomicUsize::new(0x10000);

/// The place of an open query.
pub fn find(query: usize) -> Result<&'static AtomicUsize, i32> {
    OPEN.iter().find(|h| query != 0 && h.load(Relaxed) == query).ok_or(PDH_INVALID_HANDLE)
}

opos_shelltext::both! {
    PdhOpenQueryA PdhOpenQueryW = open(source: *const C, user: usize, query: *mut usize) -> i32;
}

/// Opens a query on the machine's own counters; there is no log to read.
///
/// # Safety
/// `query` is null or takes a handle.
unsafe fn open<C>(source: *const C, _user: usize, query: *mut usize) -> i32 {
    if query.is_null() {
        return PDH_INVALID_ARGUMENT;
    }
    if !source.is_null() {
        return PDH_FILE_NOT_FOUND;
    }
    let handle = NEXT.fetch_add(0x10, Relaxed);
    if !OPEN.iter().any(|h| h.compare_exchange(0, handle, Relaxed, Relaxed).is_ok()) {
        return PDH_MEMORY_ALLOCATION_FAILURE;
    }
    // SAFETY: the caller's place.
    unsafe { query.write(handle) };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PdhCloseQuery(query: usize) -> i32 {
    match find(query) {
        Ok(h) if h.compare_exchange(query, 0, Relaxed, Relaxed).is_ok() => 0,
        _ => PDH_INVALID_HANDLE,
    }
}

/// An open query has no counters, and so no data.
fn collect(query: usize) -> i32 {
    find(query).err().unwrap_or(PDH_NO_DATA)
}

#[unsafe(no_mangle)]
pub extern "system" fn PdhCollectQueryData(query: usize) -> i32 {
    collect(query)
}

#[unsafe(no_mangle)]
pub extern "system" fn PdhCollectQueryDataEx(query: usize, _seconds: u32, _event: Any) -> i32 {
    collect(query)
}
