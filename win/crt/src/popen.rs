//! `_popen` and `_pclose`: a shell's command as a stream.
//!
//! Measured on Windows: the mode is `r` or `w` (after blanks), then `t`,
//! `b` or a blank; what follows is not looked at. The UCRT reports any other
//! second character as an invalid parameter and opens the stream all the
//! same; msvcrt.dll does not open it. `_pclose` of a stream that is not one
//! of `_popen` is EBADF.

use crate::fdops::{_pipe, copy_of};
use crate::fopen::attach;
use crate::lowio::{self, O_BINARY, O_NOINHERIT, O_TEXT};
use crate::misc::invalid;
use crate::process::{create, start_shell, wait};
use crate::state::{self, EBADF, EINVAL};
use crate::stdio::{File, fclose};
use crate::sys::{self, Lock, StartupInfo};
use crate::text::{Text, required, trimmed};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ptr::null_mut;

/// How much a pipe holds.
const PIPE_SIZE: u32 = 1024;

/// The open streams of `_popen`, each with its shell's process.
struct Shells(UnsafeCell<Vec<(usize, usize)>>);
// SAFETY: guarded by LOCK.
unsafe impl Sync for Shells {}

static SHELLS: Shells = Shells(UnsafeCell::new(Vec::new()));
static LOCK: Lock = Lock::new();

fn with<R>(op: impl FnOnce(&mut Vec<(usize, usize)>) -> R) -> R {
    // SAFETY: serialised by LOCK.
    LOCK.with(|| op(unsafe { &mut *SHELLS.0.get() }))
}

/// A mode: whether the program reads, and the pipe's text or binary flag.
fn parse(mode: &[u16]) -> Option<(bool, i32)> {
    let mut letters = mode.iter().map(|&c| u8::try_from(c).unwrap_or(u8::MAX)).skip_while(|&c| c == b' ');
    let read = match letters.next() {
        Some(b'r') => true,
        Some(b'w') => false,
        _ => {
            invalid(EINVAL);
            return None;
        }
    };
    let translation = match letters.next() {
        None | Some(b' ') => 0,
        Some(b't') => O_TEXT,
        Some(b'b') => O_BINARY,
        Some(_) => {
            invalid(EINVAL);
            if !state::ucrt() {
                return None;
            }
            0
        }
    };
    Some((read, translation))
}

/// Starts a shell whose input or output is the descriptor `end`.
fn start(command: &[u16], end: i32, reads: bool) -> Result<usize, i32> {
    let (handle, _) = copy_of(end)?;
    let mut si = StartupInfo::new();
    si.flags = sys::STARTF_USESTDHANDLES;
    // SAFETY: plain calls.
    si.std = [sys::STD_INPUT_HANDLE, sys::STD_OUTPUT_HANDLE, sys::STD_ERROR_HANDLE].map(|which| unsafe { sys::GetStdHandle(which) });
    si.std[usize::from(!reads)] = handle;
    let started = start_shell(command, |line| create(None, line, None, false, &si));
    // SAFETY: our handle.
    unsafe { sys::CloseHandle(handle) };
    started
}

/// # Safety
/// `command` and `mode` are null or strings.
unsafe fn open<C: Text>(command: *const C, mode: *const C) -> *mut File {
    // SAFETY: the caller's strings.
    let (Ok(command), Ok(mode)) = (unsafe { (required(command), required(mode)) }) else { return null_mut() };
    let Some((read, translation)) = parse(trimmed(&mode)) else { return null_mut() };
    let mut ends = [0; 2];
    // SAFETY: our array.
    if unsafe { _pipe(&mut ends, PIPE_SIZE, O_NOINHERIT | translation) } != 0 {
        return null_mut();
    }
    let [reading, writing] = ends;
    let (ours, theirs, mode) = if read { (reading, writing, c"r") } else { (writing, reading, c"w") };
    // SAFETY: a constant string.
    let stream = unsafe { attach::<u8>(ours, mode.as_ptr().cast()) };
    if stream.is_null() {
        lowio::close(ours);
        lowio::close(theirs);
        return null_mut();
    }
    let errno = state::thread().errno;
    let started = start(trimmed(&command), theirs, !read);
    lowio::close(theirs);
    match started {
        Ok(process) => {
            state::set_errno(errno);
            with(|shells| shells.push((stream as usize, process)));
            stream
        }
        Err(e) => {
            // SAFETY: our stream.
            unsafe { fclose(stream) };
            state::set_errno(e);
            null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _popen(command: *const u8, mode: *const u8) -> *mut File {
    // SAFETY: the caller's strings.
    unsafe { open(command, mode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wpopen(command: *const u16, mode: *const u16) -> *mut File {
    // SAFETY: the caller's strings.
    unsafe { open(command, mode) }
}

/// `_pclose`: closes the stream and waits for the shell, whose exit code
/// it returns; -1 after an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _pclose(stream: *mut File) -> i32 {
    if stream.is_null() {
        invalid(EINVAL);
        return -1;
    }
    let shell = with(|shells| shells.iter().position(|&(s, _)| s == stream as usize).map(|i| shells.swap_remove(i)));
    let Some((_, process)) = shell else {
        state::set_errno(EBADF);
        return -1;
    };
    // SAFETY: the stream `_popen` gave.
    unsafe { fclose(stream) };
    wait(process).unwrap_or(-1)
}
