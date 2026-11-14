//! OpOS's vcruntime140.dll: the compiler support library of MSVC `/MD`
//! programs.
//!
//! Its string functions and the `__try` handler are forwarders to
//! ucrtbase.dll (see build.rs), which has the same functions. What is left
//! here is the C++ side, reduced to what makes sense while OpOS does not
//! dispatch exceptions: throwing a C++ exception ends the process the way
//! an unhandled exception does. A pure virtual call and `std::terminate`
//! go to ucrtbase's `abort` and `terminate`.

#![no_std]

use opos_dllrt as _;

/// The exception code of a C++ `throw`.
const CXX_EXCEPTION: u32 = 0xE06D_7363;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, args: *const usize);
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// `throw`: raises the C++ exception (which, unhandled, ends the process
/// with 0xE06D7363).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _CxxThrowException(object: usize, info: usize) {
    // EH_MAGIC_NUMBER1, the object, its throw information, the image base
    // (found by the handler; 0 here).
    let args = [0x1993_0520usize, object, info, 0];
    // SAFETY: plain call; EXCEPTION_NONCONTINUABLE.
    unsafe { RaiseException(CXX_EXCEPTION, 1, 4, args.as_ptr()) };
}

/// The frame handler of functions with C++ `try` or destructors. Never
/// called while exceptions are not dispatched; "keep searching".
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3(_record: usize, _frame: usize, _context: usize, _dispatch: usize) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler(_record: usize, _frame: usize, _context: usize, _dispatch: usize) -> i32 {
    1
}
