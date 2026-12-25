//! Who is at the ends of a pipe: the processes, their sessions, the client's
//! computer.
//!
//! Measured on Windows: the client's process stays known after it has closed
//! its end, until the server disconnects it; without a client the error is
//! ERROR_NOT_FOUND, for anything but a pipe ERROR_INVALID_HANDLE.

use crate::error::{ERROR_INVALID_HANDLE, refuse};
use crate::nt::{self, IoStatus};
use crate::session::SESSION;
use opos_winabi::sys::FSCTL_PIPE_PROCESSES;

const ERROR_PIPE_LOCAL: u32 = 229;
const ERROR_NOT_FOUND: u32 = 1168;

/// The ids of the processes at the client's end (0: none) and the server's.
fn processes(pipe: usize) -> Option<[u64; 2]> {
    let mut ids = [0u64; 2];
    let mut iosb = IoStatus::default();
    // SAFETY: a buffer of 16 bytes; the kernel checks the handle.
    let s = unsafe { nt::NtFsControlFile(pipe, 0, 0, 0, &mut iosb, FSCTL_PIPE_PROCESSES, core::ptr::null(), 0, ids.as_mut_ptr().cast(), 16) };
    (s >= 0).then_some(ids)
}

/// Writes what `of` says about the process at end `end` of `pipe`.
fn answer(pipe: usize, end: usize, out: *mut u32, of: impl Fn(u64) -> u32) -> i32 {
    let Some(ids) = processes(pipe) else { return refuse(ERROR_INVALID_HANDLE) };
    if ids[end] == 0 {
        return refuse(ERROR_NOT_FOUND);
    }
    if out.is_null() {
        return refuse(crate::error::ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's out pointer.
    unsafe { out.write(of(ids[end])) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeClientProcessId(pipe: usize, id: *mut u32) -> i32 {
    answer(pipe, 0, id, |pid| pid as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeServerProcessId(pipe: usize, id: *mut u32) -> i32 {
    answer(pipe, 1, id, |pid| pid as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeClientSessionId(pipe: usize, id: *mut u32) -> i32 {
    answer(pipe, 0, id, |_| SESSION)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeServerSessionId(pipe: usize, id: *mut u32) -> i32 {
    answer(pipe, 1, id, |_| SESSION)
}

/// Every client is on this computer, which Windows reports as an error.
#[unsafe(no_mangle)]
pub extern "system" fn GetNamedPipeClientComputerNameW(pipe: usize, _name: *mut u16, _size: u32) -> i32 {
    refuse(if processes(pipe).is_some() { ERROR_PIPE_LOCAL } else { ERROR_INVALID_HANDLE })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNamedPipeClientComputerNameA(pipe: usize, _name: *mut u8, _size: u32) -> i32 {
    GetNamedPipeClientComputerNameW(pipe, core::ptr::null_mut(), 0)
}
