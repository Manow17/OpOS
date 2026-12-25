//! Questions about programs, and the old way to start one.
//!
//! Measured on Windows (k32query.c): GetBinaryType says 0 for a 32-bit
//! program and 6 for a 64-bit one; a DLL is no program, and neither is what
//! has no PE header (ERROR_BAD_EXE_FORMAT). The current folder is searched for
//! a program unless NoDefaultCurrentDirectoryInExePath is set, or if the name
//! has a backslash. WinExec returns 33 for a program that was started.

use crate::child::{CreateProcessA, ProcessInformation};
use crate::env::GetEnvironmentVariableW;
use crate::error::{GetLastError, SetLastError, fail, refuse};
use crate::file::{self, ansi_arg, wide_z};
use crate::process::StartupInfo;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};

const ERROR_INVALID_NAME: u32 = 123;
const ERROR_BAD_EXE_FORMAT: u32 = 193;
const ERROR_INVALID_SERVICE_CONTROL_FLAGS: u32 = 641;

const SCS_32BIT_BINARY: u32 = 0;
const SCS_64BIT_BINARY: u32 = 6;

const GENERIC_READ: u32 = 0x8000_0000;
const SYNCHRONIZE: u32 = 0x10_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_DELETE: u32 = 4;
const FILE_OPEN: u32 = 1;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;

/// GetBinaryType's answer for the first bytes of a file.
fn binary_type(head: &[u8]) -> Option<u32> {
    const IMAGE_FILE_DLL: u16 = 0x2000;
    let u16_at = |at: usize| Some(u16::from_le_bytes(*head.get(at..)?.first_chunk()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(*head.get(at..)?.first_chunk()?));
    let pe = u32_at(0x3C)? as usize;
    if !head.starts_with(b"MZ") || head.get(pe..pe.checked_add(4)?)? != b"PE\0\0" || u16_at(pe + 22)? & IMAGE_FILE_DLL != 0 {
        return None;
    }
    match u16_at(pe + 24)? {
        0x10B => Some(SCS_32BIT_BINARY),
        0x20B => Some(SCS_64BIT_BINARY),
        _ => None,
    }
}

fn type_of(path: &[u16]) -> Result<u32, u32> {
    if path.is_empty() {
        return Err(ERROR_INVALID_NAME);
    }
    let opened = file::open(path, GENERIC_READ | SYNCHRONIZE, FILE_SHARE_READ | FILE_SHARE_DELETE, FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT | FILE_NON_DIRECTORY_FILE, 0, false);
    let (h, _) = opened.map_err(|s| {
        // -1: the name is wrong, and the last error says how.
        if s != -1 {
            fail(s);
        }
        GetLastError()
    })?;
    // The header is within the first page.
    let mut head = [0u8; 4096];
    let mut n = 0u32;
    // SAFETY: a buffer of that length and the handle just opened.
    unsafe {
        crate::io::ReadFile(h, head.as_mut_ptr(), head.len() as u32, &mut n, null_mut());
        file::CloseHandle(h);
    }
    binary_type(&head[..n as usize]).ok_or(ERROR_BAD_EXE_FORMAT)
}

/// # Safety
/// `path` is null or ends with a NUL; `kind` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBinaryTypeW(path: *const u16, kind: *mut u32) -> i32 {
    match type_of(wide_z(path)) {
        Ok(found) => {
            // SAFETY: the caller's contract.
            unsafe { kind.write(found) };
            1
        }
        Err(e) => refuse(e),
    }
}

/// # Safety
/// `path` is null or ends with a NUL; `kind` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBinaryTypeA(path: *const u8, kind: *mut u32) -> i32 {
    // SAFETY: a copy that ends with a NUL; the caller's out pointer.
    unsafe { GetBinaryTypeW(ansi_arg(path).as_ptr(), kind) }
}

/// # Safety
/// `name` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NeedCurrentDirectoryForExePathW(name: *const u16) -> i32 {
    if wide_z(name).contains(&u16::from(b'\\')) {
        return 1;
    }
    let variable: alloc::vec::Vec<u16> = "NoDefaultCurrentDirectoryInExePath\0".encode_utf16().collect();
    let error = GetLastError();
    let is_set = GetEnvironmentVariableW(variable.as_ptr(), null_mut(), 0) != 0;
    SetLastError(error);
    i32::from(!is_set)
}

/// # Safety
/// `name` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NeedCurrentDirectoryForExePathA(name: *const u8) -> i32 {
    // SAFETY: a copy that ends with a NUL.
    unsafe { NeedCurrentDirectoryForExePathW(ansi_arg(name).as_ptr()) }
}

// --------------------------------------------------------- shutting down ----

/// When the process is told that the system shuts down, and SHUTDOWN_NORETRY.
/// OpOS tells all at once; the order is kept to be given back.
static LEVEL: AtomicU32 = AtomicU32::new(0x280);
static FLAGS: AtomicU32 = AtomicU32::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessShutdownParameters(level: u32, flags: u32) -> i32 {
    const SHUTDOWN_NORETRY: u32 = 1;
    if flags & !SHUTDOWN_NORETRY != 0 {
        return refuse(ERROR_INVALID_SERVICE_CONTROL_FLAGS);
    }
    LEVEL.store(level, Ordering::Relaxed);
    FLAGS.store(flags, Ordering::Relaxed);
    1
}

/// # Safety
/// `level` and `flags` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessShutdownParameters(level: *mut u32, flags: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        level.write(LEVEL.load(Ordering::Relaxed));
        flags.write(FLAGS.load(Ordering::Relaxed));
    }
    1
}

// --------------------------------------------------------------- WinExec ----

/// Starts a program and gives a number above 31, or its error.
///
/// # Safety
/// `command` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinExec(command: *const u8, show: u32) -> u32 {
    const STARTF_USESHOWWINDOW: u32 = 1;
    const STARTED: u32 = 33;
    let mut startup = StartupInfo::empty();
    startup.flags = STARTF_USESHOWWINDOW;
    startup.show_window = show as u16;
    let mut child = ProcessInformation::default();
    // SAFETY: the caller's command line, which is only read; valid
    // structures; then the handles just made.
    unsafe {
        if CreateProcessA(null(), command.cast_mut(), 0, 0, 0, 0, null(), null(), &startup, &mut child) == 0 {
            return match GetLastError() {
                e if e < STARTED - 1 => e,
                ERROR_BAD_EXE_FORMAT => 11,
                _ => 0,
            };
        }
        file::CloseHandle(child.thread);
        file::CloseHandle(child.process);
    }
    STARTED
}
