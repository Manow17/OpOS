//! What the C++ runtime keeps per thread (the compilers' `__vcrt_ptd`): the
//! exception being handled, how many exceptions are being unwound, the
//! chain of active `catch` blocks, and a few values the frame handlers hand
//! to each other while one exception is dispatched.

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::exception::Record;

/// A thread's C++ exception state. The first two fields are what
/// `__current_exception()` and `__current_exception_context()` point at.
#[repr(C)]
pub struct Ptd {
    /// The exception a `catch` block is handling (`std::current_exception`
    /// reads it); null outside one.
    pub cur_exception: *mut Record,
    /// The context it was thrown from.
    pub cur_context: *mut c_void,
    /// How many unwinds are running: `std::uncaught_exceptions()`.
    pub processing_throw: i32,
    /// Set while an exception that a `catch` block rethrew is dispatched.
    pub rethrow: i32,
    /// The newest FRAMEINFO of the active `catch` blocks (a list through
    /// the stack, newest first).
    pub frame_info: *mut FrameInfo,
    /// The base of the image whose frame handler runs, and that of the one
    /// that threw.
    pub image_base: usize,
    pub throw_image_base: usize,
    /// The exception record of a SEH exception a translator turned into a C++
    /// one (unused: OpOS has no translators).
    pub translated: *mut Record,
    /// The state `__CxxFrameHandler4` continues unwinding a frame from: set
    /// as a `catch` block ends, -2 when not.
    pub unwind_state: i32,
    /// The translator `_set_se_translator` installed, which is never called.
    pub se_translator: usize,
    /// `set_unexpected`'s handler (never called: exception specifications
    /// are not enforced).
    pub unexpected: usize,
}

/// One active `catch` block (FRAMEINFO): its exception object and the
/// block that is active just outside it.
#[repr(C)]
pub struct FrameInfo {
    pub exception_object: usize,
    pub next: *mut FrameInfo,
}

/// The value of `unwind_state` when it is not in use.
pub const NO_STATE: i32 = -2;

const fn fresh() -> Ptd {
    Ptd {
        cur_exception: core::ptr::null_mut(),
        cur_context: core::ptr::null_mut(),
        processing_throw: 0,
        rethrow: 0,
        frame_info: core::ptr::null_mut(),
        image_base: 0,
        throw_image_base: 0,
        translated: core::ptr::null_mut(),
        unwind_state: NO_STATE,
        se_translator: 0,
        unexpected: 0,
    }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn TlsAlloc() -> u32;
    fn TlsGetValue(index: u32) -> *mut c_void;
    fn TlsSetValue(index: u32, value: *mut c_void) -> i32;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, n: usize) -> *mut c_void;
    fn HeapFree(heap: usize, flags: u32, p: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
}

static TLS: AtomicU32 = AtomicU32::new(u32::MAX);

/// Used before the DLL is initialised and when a block cannot be had.
static mut FALLBACK: Ptd = fresh();

/// Process attach: gets the thread-local slot.
pub fn init() {
    // SAFETY: plain call.
    TLS.store(unsafe { TlsAlloc() }, Ordering::Release);
}

/// Thread detach: frees the thread's block.
pub fn thread_detach() {
    let index = TLS.load(Ordering::Acquire);
    if index == u32::MAX {
        return;
    }
    // SAFETY: our slot; the block came from HeapAlloc.
    unsafe {
        let p = TlsGetValue(index);
        if !p.is_null() {
            TlsSetValue(index, core::ptr::null_mut());
            HeapFree(GetProcessHeap(), 0, p);
        }
    }
}

/// This thread's state, allocated on first use. The pointer stays valid
/// until the thread ends.
pub fn ptd() -> *mut Ptd {
    let index = TLS.load(Ordering::Acquire);
    if index == u32::MAX {
        return &raw mut FALLBACK;
    }
    // TlsGetValue and TlsSetValue change the last error; a program's
    // exception handling must not.
    // SAFETY: plain calls; our slot; a block HeapAlloc gave.
    unsafe {
        let saved = GetLastError();
        let mut p = TlsGetValue(index) as *mut Ptd;
        if p.is_null() {
            p = HeapAlloc(GetProcessHeap(), 0, size_of::<Ptd>()) as *mut Ptd;
            if p.is_null() {
                SetLastError(saved);
                return &raw mut FALLBACK;
            }
            p.write(fresh());
            TlsSetValue(index, p.cast());
        }
        SetLastError(saved);
        p
    }
}
