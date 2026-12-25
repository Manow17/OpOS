//! What wtsapi32 calls in other DLLs, and memory for its callers.

use alloc::vec::Vec;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn LocalFree(p: *mut u8) -> *mut u8;
    fn GetComputerNameW(to: *mut u16, size: *mut u32) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameW(to: *mut u16, size: *mut u32) -> i32;
}

/// Room for a computer's or a user's name.
const NAME: usize = 257;

/// FALSE with this last error.
pub fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
}

/// A block of `size` zero bytes, which WTSFreeMemory frees; null without
/// memory.
pub fn block(size: usize) -> *mut u8 {
    const LPTR: u32 = 0x40;
    // SAFETY: a plain call.
    unsafe { LocalAlloc(LPTR, size) }
}

/// # Safety
/// `p` is null or a block that a function of this DLL gave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSFreeMemory(p: *mut u8) {
    // SAFETY: the caller's word.
    unsafe { LocalFree(p) };
}

/// What a function that fills a buffer with a name fills in.
fn name(ask: unsafe extern "system" fn(*mut u16, *mut u32) -> i32) -> Vec<u16> {
    let mut name = [0; NAME];
    let mut size = NAME as u32;
    // SAFETY: a buffer of the size told.
    unsafe { ask(name.as_mut_ptr(), &mut size) };
    name.iter().copied().take_while(|&c| c != 0).collect()
}

pub fn computer() -> Vec<u16> {
    name(GetComputerNameW)
}

pub fn user() -> Vec<u16> {
    name(GetUserNameW)
}
