//! 32-bit programs on 64-bit Windows. OpOS runs 64-bit programs only: there
//! is no folder of 32-bit system files, no redirection of file names, and no
//! thread with a 32-bit context. Redirection answers as Windows does a
//! 64-bit program (k32pack.c).

use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_PARAMETER, refuse};

const ERROR_INVALID_FUNCTION: u32 = 1;

/// Without 32-bit programs: what Microsoft documents for a 32-bit Windows.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemWow64DirectoryW(_out: *mut u16, _size: u32) -> u32 {
    refuse(ERROR_CALL_NOT_IMPLEMENTED) as u32
}

/// As [`GetSystemWow64DirectoryW`].
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemWow64DirectoryA(_out: *mut u8, _size: u32) -> u32 {
    refuse(ERROR_CALL_NOT_IMPLEMENTED) as u32
}

/// Only 32-bit programs have their file names redirected.
#[unsafe(no_mangle)]
pub extern "system" fn Wow64DisableWow64FsRedirection(_old: *mut usize) -> i32 {
    refuse(ERROR_INVALID_FUNCTION)
}

/// As [`Wow64DisableWow64FsRedirection`].
#[unsafe(no_mangle)]
pub extern "system" fn Wow64RevertWow64FsRedirection(_old: usize) -> i32 {
    refuse(ERROR_INVALID_FUNCTION)
}

/// As [`Wow64DisableWow64FsRedirection`].
#[unsafe(no_mangle)]
pub extern "system" fn Wow64EnableWow64FsRedirection(_enable: u8) -> u8 {
    refuse(ERROR_INVALID_FUNCTION) as u8
}

/// No thread has a 32-bit context.
#[unsafe(no_mangle)]
pub extern "system" fn Wow64GetThreadContext(_thread: usize, _context: usize) -> i32 {
    refuse(ERROR_INVALID_PARAMETER)
}

/// As [`Wow64GetThreadContext`].
#[unsafe(no_mangle)]
pub extern "system" fn Wow64SetThreadContext(_thread: usize, _context: usize) -> i32 {
    refuse(ERROR_INVALID_PARAMETER)
}
