//! OpOS's avicap32.dll: cameras, by the oldest way to them. OpOS has no
//! driver for any, so none has a description, and no window shows one.
//!
//! Measured on Windows 11 for a number without a camera
//! (`win/tests/c/absent.c`).

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const ERROR_NOT_SUPPORTED: u32 = 50;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

opos_shelltext::refused! {
    0 => i32;
    capGetDriverDescriptionA(u16, *mut u8, i32, *mut u8, i32);
    capGetDriverDescriptionW(u16, *mut u16, i32, *mut u16, i32);
}

/// No window, for lack of anything to show in it.
fn no_window() -> usize {
    // SAFETY: a plain call.
    unsafe { SetLastError(ERROR_NOT_SUPPORTED) };
    0
}

opos_shelltext::refused! {
    no_window() => usize;
    capCreateCaptureWindowA(*const u8, u32, i32, i32, i32, i32, usize, i32);
    capCreateCaptureWindowW(*const u16, u32, i32, i32, i32, i32, usize, i32);
}
