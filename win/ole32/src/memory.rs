//! Task memory: the process heap, as on Windows, and IMalloc over it.
//!
//! Measured on Windows 11 (win/tests/c/commem.c): CoGetMalloc knows only
//! context 1 (MEMCTX_TASK) and always gives the same object, whose
//! reference count is always 1; GetSize and DidAlloc answer -1 for null,
//! DidAlloc 1 for any block of the process heap and 0 for other pointers.
//!
//! Spies (CoRegisterMallocSpy) are refused with E_NOTIMPL: OpOS's DLLs use
//! the heap directly, so a spy would see only some of the blocks.

use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{Guid, IID_IUNKNOWN, Unknown, guid, process_heap};

const IID_IMALLOC: Guid = guid("00000002-0000-0000-C000-000000000046");
const MEMCTX_TASK: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn CoTaskMemAlloc(bytes: usize) -> *mut c_void {
    opos_com::alloc(bytes)
}

/// CoTaskMemFree.
///
/// # Safety
/// `p` is null or a block of task memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemFree(p: *mut c_void) {
    // SAFETY: the caller's contract.
    unsafe { opos_com::free(p) };
}

/// CoTaskMemRealloc: with 0 bytes it frees the block and gives null.
///
/// # Safety
/// `p` is null or a block of task memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemRealloc(p: *mut c_void, bytes: usize) -> *mut c_void {
    if p.is_null() {
        return CoTaskMemAlloc(bytes);
    }
    // SAFETY: the caller's contract.
    unsafe {
        if bytes == 0 {
            opos_com::free(p);
            return null_mut();
        }
        RtlReAllocateHeap(process_heap(), 0, p.cast(), bytes).cast()
    }
}

// ------------------------------------------------------------ IMalloc ----

#[repr(C)]
struct MallocTable {
    unknown: Unknown,
    alloc: unsafe extern "system" fn(*mut c_void, usize) -> *mut c_void,
    realloc: unsafe extern "system" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
    free: unsafe extern "system" fn(*mut c_void, *mut c_void),
    get_size: unsafe extern "system" fn(*mut c_void, *mut c_void) -> usize,
    did_alloc: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    heap_minimize: unsafe extern "system" fn(*mut c_void),
}

/// The one IMalloc: nothing but its table, so an interface pointer to it is
/// the address of `MALLOC`.
struct Malloc {
    _table: &'static MallocTable,
}

static MALLOC: Malloc = Malloc { _table: &TABLE };
static TABLE: MallocTable = MallocTable { unknown: Unknown { query, add_ref: count, release: count }, alloc, realloc, free, get_size, did_alloc, heap_minimize };

unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let known = [IID_IUNKNOWN, IID_IMALLOC].contains(&*iid);
        out.write(if known { this } else { null_mut() });
        if known { S_OK } else { E_NOINTERFACE }
    }
}

/// AddRef and Release: the object lives as long as the DLL.
unsafe extern "system" fn count(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn alloc(_this: *mut c_void, bytes: usize) -> *mut c_void {
    CoTaskMemAlloc(bytes)
}

unsafe extern "system" fn realloc(_this: *mut c_void, p: *mut c_void, bytes: usize) -> *mut c_void {
    // SAFETY: the caller's contract is the same.
    unsafe { CoTaskMemRealloc(p, bytes) }
}

unsafe extern "system" fn free(_this: *mut c_void, p: *mut c_void) {
    // SAFETY: the caller's contract is the same.
    unsafe { CoTaskMemFree(p) };
}

unsafe extern "system" fn get_size(_this: *mut c_void, p: *mut c_void) -> usize {
    // SAFETY: the caller's block.
    if p.is_null() { usize::MAX } else { unsafe { RtlSizeHeap(process_heap(), 0, p.cast()) } }
}

unsafe extern "system" fn did_alloc(_this: *mut c_void, p: *mut c_void) -> i32 {
    // SAFETY: the heap checks any address.
    if p.is_null() { -1 } else { i32::from(unsafe { RtlValidateHeap(process_heap(), 0, p.cast()) } != 0) }
}

/// HeapMinimize: the heap gives memory back by itself.
unsafe extern "system" fn heap_minimize(_this: *mut c_void) {}

/// CoGetMalloc.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetMalloc(context: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let known = context == MEMCTX_TASK;
    // SAFETY: the caller's pointer.
    unsafe { out.write(if known { (&raw const MALLOC).cast_mut().cast() } else { null_mut() }) };
    if known { S_OK } else { E_INVALIDARG }
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRegisterMallocSpy(spy: *mut c_void) -> i32 {
    if spy.is_null() { E_INVALIDARG } else { E_NOTIMPL }
}

/// CoRevokeMallocSpy: there never is one.
#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeMallocSpy() -> i32 {
    CO_E_OBJNOTREG
}
