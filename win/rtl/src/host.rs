//! Test helper: functions of the host's Windows DLLs, looked up by name.
//!
//! Import libraries bind a name once per program, so two DLLs exporting the
//! same function (`strtod` in both `msvcrt.dll` and `ucrtbase.dll`) cannot
//! both be imported statically. Tests load them explicitly instead.

use std::ffi::c_void;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

/// The base address of `dll`, loading it if needed.
pub fn module(dll: &str) -> usize {
    let d = format!("{dll}\0");
    // SAFETY: a NUL-terminated name of a system DLL.
    let m = unsafe { LoadLibraryA(d.as_ptr()) };
    assert!(!m.is_null(), "{dll} not found");
    m as usize
}

/// The address of `name` in `dll` (panics if missing).
pub fn proc(dll: &str, name: &str) -> *const c_void {
    let d = format!("{dll}\0");
    let n = format!("{name}\0");
    // SAFETY: NUL-terminated names; the DLLs are system DLLs.
    let m = unsafe { LoadLibraryA(d.as_ptr()) };
    assert!(!m.is_null(), "{dll} not found");
    // SAFETY: as above.
    let p = unsafe { GetProcAddress(m, n.as_ptr()) };
    assert!(!p.is_null(), "{dll}!{name} not found");
    p
}

/// Looks up `name` in `dll` as a function pointer of type `F`.
///
/// # Safety
/// `F` must be the function's real signature.
pub unsafe fn func<F: Copy>(dll: &str, name: &str) -> F {
    assert_eq!(size_of::<F>(), size_of::<*const c_void>());
    let p = proc(dll, name);
    // SAFETY: the caller's contract.
    unsafe { std::mem::transmute_copy(&p) }
}

/// The runtime's `errno` location.
pub fn errno(dll: &str) -> *mut i32 {
    // SAFETY: `_errno` takes no arguments and returns `int*`.
    let f: unsafe extern "C" fn() -> *mut i32 = unsafe { func(dll, "_errno") };
    // SAFETY: as above.
    unsafe { f() }
}
