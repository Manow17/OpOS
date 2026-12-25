//! SHCreateStreamOnFile: a stream over a file.
//!
//! Measured on Windows 11 (win/tests/c/shstream.c): reading less than was
//! asked for is S_FALSE; a file opened to read only gives STG_E_ACCESSDENIED
//! for a write; a place before the start is ERROR_NEGATIVE_SEEK; the stream
//! has no clones; Stat has the file's name without its folder and the mode
//! it was opened with. The older SHCreateStreamOnFile takes only the modes it
//! knows and never makes a file without STGM_CREATE; SHCreateStreamOnFileEx
//! makes one with `create`, and then fails if it is there.

use crate::stream::{Origin, Source, Stat, new};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{E_INVALIDARG, S_FALSE, S_OK};
use opos_shelltext::{from_ansi, narrow, put, wide, zero_ended};

const STGM_ACCESS: u32 = 0x3;
/// The digit the access is in.
const STGM_ACCESS_BITS: u32 = 0xF;
const STGM_WRITE: u32 = 0x1;
const STGM_READWRITE: u32 = 0x2;
const STGM_SHARE: u32 = 0x70;
const STGM_SHARE_EXCLUSIVE: u32 = 0x10;
const STGM_SHARE_DENY_WRITE: u32 = 0x20;
const STGM_SHARE_DENY_READ: u32 = 0x30;
const STGM_CREATE: u32 = 0x1000;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;

const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_NEGATIVE_SEEK: u32 = 131;
/// The bits that make an error one of the storage's (STG_E_*).
const FACILITY_STORAGE: u32 = 0x8003_0000;

struct File {
    handle: usize,
    /// Its own name, without the folder.
    name: Vec<u16>,
    mode: u32,
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: opened by `open`.
        unsafe { CloseHandle(self.handle) };
    }
}

/// `Ok` for a call that succeeded, the last error for one that did not.
fn done(ok: i32) -> Result<(), i32> {
    if ok != 0 { Ok(()) } else { Err(hresult(last_error())) }
}

impl File {
    fn move_to(&self, offset: i64, from: u32) -> Result<i64, i32> {
        let mut at = 0;
        // SAFETY: an open file.
        done(unsafe { SetFilePointerEx(self.handle, offset, &mut at, from) })?;
        Ok(at)
    }
}

impl Source for File {
    fn read(&self, to: &mut [u8]) -> Result<(usize, i32), i32> {
        let mut n = 0;
        // SAFETY: an open file and a buffer of that length.
        done(unsafe { ReadFile(self.handle, to.as_mut_ptr(), to.len() as u32, &mut n, 0) })?;
        Ok((n as usize, if (n as usize) < to.len() { S_FALSE } else { S_OK }))
    }

    fn write(&self, from: &[u8]) -> Result<usize, i32> {
        let mut n = 0;
        // SAFETY: an open file and a buffer of that length.
        if unsafe { WriteFile(self.handle, from.as_ptr(), from.len() as u32, &mut n, 0) } == 0 {
            return Err((FACILITY_STORAGE | last_error()) as i32);
        }
        Ok(n as usize)
    }

    fn seek(&self, offset: i64, from: Origin) -> Result<u64, i32> {
        self.move_to(offset, from as u32).map(|at| at as u64)
    }

    fn bad_origin(&self) -> i32 {
        E_INVALIDARG
    }

    fn set_size(&self, size: u64) -> Result<(), i32> {
        let size = i64::try_from(size).map_err(|_| hresult(ERROR_NEGATIVE_SEEK))?;
        let at = self.move_to(0, Origin::Here as u32)?;
        self.move_to(size, Origin::Start as u32)?;
        // SAFETY: an open file.
        let set = done(unsafe { SetEndOfFile(self.handle) });
        self.move_to(at, Origin::Start as u32)?;
        set
    }

    fn commit(&self) -> Result<(), i32> {
        if self.mode & STGM_ACCESS != 0 {
            // SAFETY: an open file.
            done(unsafe { FlushFileBuffers(self.handle) })?;
        }
        Ok(())
    }

    fn stat(&self) -> Result<Stat, i32> {
        let mut s = Stat { mode: self.mode, ..Stat::default() };
        let [changed, made, read] = &mut s.times;
        // SAFETY: an open file and room for what is asked.
        unsafe {
            done(GetFileSizeEx(self.handle, &mut s.size))?;
            done(GetFileTime(self.handle, made, read, changed))?;
        }
        Ok(s)
    }

    fn name(&self) -> usize {
        let block = opos_com::alloc(2 * (self.name.len() + 1)).cast::<u16>();
        if !block.is_null() {
            // SAFETY: the block takes the name and its NUL.
            unsafe { put(block, &self.name) };
        }
        block.addr()
    }

    fn duplicate(&self) -> Option<Box<dyn Source>> {
        None
    }
}

/// Opens or makes the file as `mode` (STGM_*) and `create` say.
fn open(name: &[u16], mode: u32, attributes: u32, create: bool) -> Result<*mut c_void, i32> {
    if name.is_empty() {
        return Err(hresult(ERROR_PATH_NOT_FOUND));
    }
    let access = match mode & STGM_ACCESS {
        STGM_WRITE => GENERIC_WRITE,
        STGM_READWRITE => GENERIC_READ | GENERIC_WRITE,
        _ => GENERIC_READ,
    };
    let share = match mode & STGM_SHARE {
        STGM_SHARE_EXCLUSIVE => 0,
        STGM_SHARE_DENY_WRITE => FILE_SHARE_READ,
        STGM_SHARE_DENY_READ => FILE_SHARE_WRITE,
        _ => FILE_SHARE_READ | FILE_SHARE_WRITE,
    };
    let how = match (mode & STGM_CREATE != 0, create) {
        (true, _) => CREATE_ALWAYS,
        (false, true) => CREATE_NEW,
        (false, false) => OPEN_EXISTING,
    };
    let z = zero_ended(name);
    // SAFETY: a NUL-terminated name.
    let handle = unsafe { CreateFileW(z.as_ptr(), access, share, 0, how, attributes, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(hresult(last_error()));
    }
    let start = name.iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |i| i + 1);
    Ok(new(Box::new(File { handle, name: name[start..].to_vec(), mode })))
}

/// SHCreateStreamOnFileEx.
///
/// # Safety
/// `name` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileEx(name: *const u16, mode: u32, attributes: u32, create: i32, _template: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() || name.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe { answer(open(wide(name), mode, attributes, create != 0), out) }
}

/// The stream or null in `out`, and the status.
///
/// # Safety
/// `out` takes a pointer.
unsafe fn answer(stream: Result<*mut c_void, i32>, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { out.write(stream.unwrap_or(null_mut())) };
    stream.err().unwrap_or(S_OK)
}

/// SHCreateStreamOnFile's work: only modes with an access that there is.
fn open_old(name: &[u16], mode: u32) -> Result<*mut c_void, i32> {
    if mode & STGM_ACCESS_BITS > STGM_READWRITE { Err(E_INVALIDARG) } else { open(name, mode, 0, false) }
}

/// SHCreateStreamOnFileW.
///
/// # Safety
/// `name` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileW(name: *const u16, mode: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe { answer(if name.is_null() { Err(E_INVALIDARG) } else { open_old(wide(name), mode) }, out) }
}

/// SHCreateStreamOnFileA.
///
/// # Safety
/// `name` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileA(name: *const u8, mode: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe { answer(if name.is_null() { Err(E_INVALIDARG) } else { open_old(&from_ansi(narrow(name)), mode) }, out) }
}
