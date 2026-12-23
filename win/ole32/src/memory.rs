//! COM's task memory: blocks one side allocates and the other frees, from
//! the process heap (`opos_com::alloc`).

use crate::nt;
use core::ffi::c_void;
use core::ptr::null_mut;

#[unsafe(no_mangle)]
pub extern "system" fn CoTaskMemAlloc(bytes: usize) -> *mut c_void {
    opos_com::alloc(bytes)
}

/// Null for `p` allocates; 0 `bytes` for a block frees it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemRealloc(p: *mut c_void, bytes: usize) -> *mut c_void {
    if p.is_null() {
        return opos_com::alloc(bytes);
    }
    // SAFETY: the caller's block of the process heap.
    unsafe {
        if bytes == 0 {
            opos_com::free(p);
            return null_mut();
        }
        nt::HeapReAlloc(nt::GetProcessHeap(), 0, p, bytes)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemFree(p: *mut c_void) {
    // SAFETY: the caller's block, or null.
    unsafe { opos_com::free(p) };
}
