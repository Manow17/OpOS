//! `malloc` and friends, on the process heap (as the UCRT does).

use crate::state::{ENOMEM, EINVAL, set_errno};
use crate::sys;
use core::ffi::c_void;

const HEAP_ZERO_MEMORY: u32 = 0x8;
/// Larger requests fail (as in the Microsoft runtimes).
const MAX_REQUEST: usize = 0xFFFF_FFFF_FFFF_FFE0;

fn heap() -> usize {
    // SAFETY: plain call.
    unsafe { sys::GetProcessHeap() }
}

pub fn alloc(n: usize, zero: bool) -> *mut u8 {
    if n > MAX_REQUEST {
        set_errno(ENOMEM);
        return core::ptr::null_mut();
    }
    // SAFETY: plain heap call; 0 bytes still gives a unique block.
    let p = unsafe { sys::HeapAlloc(heap(), if zero { HEAP_ZERO_MEMORY } else { 0 }, n.max(1)) };
    if p.is_null() {
        set_errno(ENOMEM);
    }
    p
}

/// # Safety
/// `p` is null or a live block of this heap.
pub unsafe fn free(p: *mut u8) {
    if !p.is_null() {
        // SAFETY: the caller's contract.
        unsafe { sys::HeapFree(heap(), 0, p) };
    }
}

/// # Safety
/// `p` is null or a live block of this heap.
pub unsafe fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    if p.is_null() {
        return alloc(n, false);
    }
    if n == 0 {
        // SAFETY: the caller's contract.
        unsafe { free(p) };
        return core::ptr::null_mut();
    }
    if n > MAX_REQUEST {
        set_errno(ENOMEM);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's contract.
    let q = unsafe { sys::HeapReAlloc(heap(), 0, p, n) };
    if q.is_null() {
        set_errno(ENOMEM);
    }
    q
}

/// # Safety
/// `p` is a live block of this heap.
pub unsafe fn size(p: *const u8) -> usize {
    if p.is_null() {
        set_errno(EINVAL);
        return usize::MAX;
    }
    // SAFETY: the caller's contract.
    unsafe { sys::HeapSize(heap(), 0, p) }
}

#[unsafe(no_mangle)]
pub extern "C" fn malloc(n: usize) -> *mut c_void {
    alloc(n, false).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn calloc(count: usize, each: usize) -> *mut c_void {
    match count.checked_mul(each) {
        Some(n) => alloc(n, true).cast(),
        None => {
            set_errno(ENOMEM);
            core::ptr::null_mut()
        }
    }
}

#[unsafe(export_name = "free")]
pub unsafe extern "C" fn c_free(p: *mut c_void) {
    // SAFETY: the caller's contract.
    unsafe { self::free(p.cast()) }
}

#[unsafe(export_name = "realloc")]
pub unsafe extern "C" fn c_realloc(p: *mut c_void, n: usize) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe { self::realloc(p.cast(), n).cast() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _msize(p: *mut c_void) -> usize {
    // SAFETY: the caller's contract.
    unsafe { size(p.cast()) }
}

/// Resizes a block of `count * each` bytes, zeroing what is added.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _recalloc(p: *mut c_void, count: usize, each: usize) -> *mut c_void {
    let Some(n) = count.checked_mul(each) else {
        set_errno(ENOMEM);
        return core::ptr::null_mut();
    };
    // SAFETY: the caller's contract.
    let old = if p.is_null() { 0 } else { unsafe { size(p.cast()) } };
    // SAFETY: as above.
    let q = unsafe { self::realloc(p.cast(), n) };
    if !q.is_null() && n > old {
        // SAFETY: the new block has n bytes.
        unsafe { core::ptr::write_bytes(q.add(old), 0, n - old) };
    }
    q.cast()
}

/// Changes a block's size only in place (fails otherwise).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _expand(p: *mut c_void, n: usize) -> *mut c_void {
    const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;
    if p.is_null() {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's contract.
    let q = unsafe { sys::HeapReAlloc(heap(), HEAP_REALLOC_IN_PLACE_ONLY, p.cast(), n.max(1)) };
    if q.is_null() {
        set_errno(ENOMEM);
    }
    q.cast()
}

// Aligned blocks: [padding][original pointer][aligned data].

#[unsafe(no_mangle)]
pub extern "C" fn _aligned_offset_malloc(n: usize, align: usize, offset: usize) -> *mut c_void {
    if !align.is_power_of_two() || (offset != 0 && offset >= n) {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    let align = align.max(size_of::<usize>());
    let Some(total) = n.checked_add(align + size_of::<usize>()) else {
        set_errno(ENOMEM);
        return core::ptr::null_mut();
    };
    let raw = alloc(total, false);
    if raw.is_null() {
        return core::ptr::null_mut();
    }
    let start = raw as usize + size_of::<usize>();
    let aligned = ((start + offset + align - 1) & !(align - 1)) - offset;
    // SAFETY: the slot before the aligned block is inside the allocation.
    unsafe { ((aligned - size_of::<usize>()) as *mut usize).write_unaligned(raw as usize) };
    aligned as *mut c_void
}

#[unsafe(no_mangle)]
pub extern "C" fn _aligned_malloc(n: usize, align: usize) -> *mut c_void {
    _aligned_offset_malloc(n, align, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _aligned_free(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: a block from _aligned_offset_malloc.
        unsafe { self::free(((p as usize - size_of::<usize>()) as *const usize).read_unaligned() as *mut u8) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _aligned_realloc(p: *mut c_void, n: usize, align: usize) -> *mut c_void {
    if p.is_null() {
        return _aligned_malloc(n, align);
    }
    if n == 0 {
        // SAFETY: the caller's contract.
        unsafe { _aligned_free(p) };
        return core::ptr::null_mut();
    }
    // SAFETY: a block from _aligned_offset_malloc: its size runs to the end
    // of the underlying allocation.
    let old = unsafe {
        let raw = ((p as usize - size_of::<usize>()) as *const usize).read_unaligned();
        size(raw as *const u8) - (p as usize - raw)
    };
    let q = _aligned_malloc(n, align);
    if !q.is_null() {
        // SAFETY: both blocks are at least min(old, n) bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(p as *const u8, q as *mut u8, old.min(n));
            _aligned_free(p);
        }
    }
    q
}

static NEW_MODE: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);

/// `_set_new_mode`: whether `malloc` failures call the C++ new handler.
/// Recorded only (no new handler is ever installed). Returns the old mode.
#[unsafe(no_mangle)]
pub extern "C" fn _set_new_mode(mode: i32) -> i32 {
    if mode != 0 && mode != 1 {
        set_errno(EINVAL);
        return -1;
    }
    NEW_MODE.swap(mode, core::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn _query_new_mode() -> i32 {
    NEW_MODE.load(core::sync::atomic::Ordering::Relaxed)
}

/// The size of an aligned block: `align` and `offset` must be those it was
/// allocated with.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _aligned_msize(p: *mut c_void, align: usize, _offset: usize) -> usize {
    if p.is_null() {
        crate::misc::invalid(EINVAL);
        return usize::MAX;
    }
    // SAFETY: a block from _aligned_offset_malloc, which allocated the
    // alignment and a pointer more than the size.
    let raw = unsafe { size(((p as usize - size_of::<usize>()) as *const usize).read_unaligned() as *const u8) };
    raw.saturating_sub(align.max(size_of::<usize>()) + size_of::<usize>())
}

/// `_heapchk`: _HEAPOK, or _HEAPBADNODE when the heap is damaged.
#[unsafe(no_mangle)]
pub extern "C" fn _heapchk() -> i32 {
    const HEAPOK: i32 = -2;
    const HEAPBADNODE: i32 = -4;
    // SAFETY: a null block asks for the whole heap.
    if unsafe { sys::HeapValidate(heap(), 0, core::ptr::null()) } != 0 { HEAPOK } else { HEAPBADNODE }
}

/// `_heapmin` gives unused memory back to the system: OpOS's heap keeps it
/// for later allocations.
#[unsafe(no_mangle)]
pub extern "C" fn _heapmin() -> i32 {
    0
}

/// The heap the runtime allocates from.
#[unsafe(no_mangle)]
pub extern "C" fn _get_heap_handle() -> usize {
    heap()
}

/// Rust allocations inside the runtime use the process heap too.
pub struct ProcessHeap;

// SAFETY: HeapAlloc returns 16-byte aligned blocks; nothing in the runtime
// asks for more.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap call.
        unsafe { sys::HeapAlloc(heap(), 0, l.size().max(1)) }
    }
    unsafe fn alloc_zeroed(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap call.
        unsafe { sys::HeapAlloc(heap(), HEAP_ZERO_MEMORY, l.size().max(1)) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { sys::HeapFree(heap(), 0, p) };
    }
    unsafe fn realloc(&self, p: *mut u8, _l: core::alloc::Layout, n: usize) -> *mut u8 {
        // SAFETY: a block from `alloc`.
        unsafe { sys::HeapReAlloc(heap(), 0, p, n.max(1)) }
    }
}

// ------------------------------------------------------------ new handler ----

/// The handler `operator new` calls when an allocation fails
/// (`_set_new_handler`): `int handler(size_t)`, non-zero to try again. One
/// per process.
static NEW_HANDLER: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// `_set_new_handler`: returns the previous handler.
#[unsafe(no_mangle)]
pub extern "C" fn _set_new_handler(handler: usize) -> usize {
    NEW_HANDLER.swap(handler, core::sync::atomic::Ordering::AcqRel)
}

/// `_query_new_handler`.
#[unsafe(no_mangle)]
pub extern "C" fn _query_new_handler() -> usize {
    NEW_HANDLER.load(core::sync::atomic::Ordering::Acquire)
}

/// `_callnewh`: what the program's `operator new` calls after a failed
/// allocation; non-zero when a handler ran and the allocation is to be
/// tried again.
#[unsafe(no_mangle)]
pub extern "C" fn _callnewh(size: usize) -> i32 {
    let handler = _query_new_handler();
    if handler == 0 {
        return 0;
    }
    // SAFETY: the program's handler.
    let again = unsafe { core::mem::transmute::<usize, extern "C" fn(usize) -> i32>(handler)(size) };
    i32::from(again != 0)
}
