//! Global atoms: strings that all programs share by number. The kernel keeps
//! them (`gui/atom.rs`).
//!
//! Measured on Windows (k32atom.c): `#123` is the number itself, and so is a
//! number below 0xC000 in place of a pointer; `#0` and numbers from 0xC000
//! are refused, but `#`, `#-1` and `#12x` are names like others. A name that
//! does not fit is cut, and the answer is then 0 with ERROR_MORE_DATA.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, fail, refuse};
use crate::file::{ansi_arg, wide_z};
use crate::nls::to_ansi;
use alloc::vec::Vec;
use opos_winabi::user::{ATOM_ADD, ATOM_DELETE, ATOM_FIND, ATOM_GLOBAL, ATOM_NAME};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_MORE_DATA: u32 = 234;

/// The first number of a string's atom.
const FIRST: usize = 0xC000;
const MAX_NAME: usize = 255;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpAtom(table: u32, op: u32, name: usize, length: usize, buffer: *mut u16, out: *mut u64) -> i32;
}

/// One operation on the global table.
///
/// # Safety
/// `name` is an atom or points to `length` units, or `buffer` does.
unsafe fn call(op: u32, name: usize, length: usize, buffer: *mut u16) -> Result<u64, i32> {
    let mut out = 0;
    // SAFETY: the caller's contract.
    let s = unsafe { OpAtom(ATOM_GLOBAL, op, name, length, buffer, &mut out) };
    if s < 0 { Err(s) } else { Ok(out) }
}

/// The number that a name of the form `#123` stands for.
fn number(name: &[u16]) -> Option<usize> {
    let digits = name.strip_prefix(&[u16::from(b'#')])?;
    let value = |c: &u16| char::from_u32(u32::from(*c))?.to_digit(10);
    digits.iter().try_fold(0usize, |n, c| Some(n.saturating_mul(10).saturating_add(value(c)? as usize))).filter(|_| !digits.is_empty())
}

fn known_number(n: usize) -> u16 {
    if (1..FIRST).contains(&n) { n as u16 } else { refuse(ERROR_INVALID_PARAMETER) as u16 }
}

/// Adds or finds (`op`) the atom of a name.
fn atom_of(op: u32, name: &[u16]) -> u16 {
    if let Some(n) = number(name) {
        return known_number(n);
    }
    if name.is_empty() {
        return refuse(ERROR_INVALID_NAME) as u16;
    }
    if name.len() > MAX_NAME {
        return refuse(ERROR_INVALID_PARAMETER) as u16;
    }
    // SAFETY: the name's units.
    match unsafe { call(op, name.as_ptr() as usize, name.len(), core::ptr::null_mut()) } {
        Ok(0) => refuse(ERROR_FILE_NOT_FOUND) as u16,
        Ok(atom) => atom as u16,
        Err(s) => fail(s) as u16,
    }
}

/// [`atom_of`] for an argument that may be a number, or null for nothing.
fn atom_of_argument<T>(op: u32, name: *const T, units: impl FnOnce(*const T) -> Vec<u16>) -> u16 {
    match name as usize {
        0 => 0,
        n @ 1..0x1_0000 => known_number(n),
        _ => atom_of(op, &units(name)),
    }
}

fn from_wide(name: *const u16) -> Vec<u16> {
    wide_z(name).to_vec()
}

fn from_bytes(name: *const u8) -> Vec<u16> {
    wide_z(ansi_arg(name).as_ptr()).to_vec()
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalAddAtomW(name: *const u16) -> u16 {
    atom_of_argument(ATOM_ADD, name, from_wide)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalAddAtomA(name: *const u8) -> u16 {
    atom_of_argument(ATOM_ADD, name, from_bytes)
}

/// Nothing depends on the flags, which are for the desktops of others.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalAddAtomExW(name: *const u16, _flags: u32) -> u16 {
    GlobalAddAtomW(name)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalFindAtomW(name: *const u16) -> u16 {
    atom_of_argument(ATOM_FIND, name, from_wide)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalFindAtomA(name: *const u8) -> u16 {
    atom_of_argument(ATOM_FIND, name, from_bytes)
}

/// Returns 0, always: only the last error says that there was none.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalDeleteAtom(atom: u16) -> u16 {
    if usize::from(atom) < FIRST {
        return 0;
    }
    // SAFETY: an atom.
    if unsafe { call(ATOM_DELETE, usize::from(atom), 0, core::ptr::null_mut()) } == Ok(1) {
        return 0;
    }
    refuse(ERROR_INVALID_HANDLE) as u16
}

fn name_of(atom: u16) -> Result<Vec<u16>, u32> {
    if atom == 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut name = [0u16; MAX_NAME];
    // SAFETY: a buffer of that length.
    let n = unsafe { call(ATOM_NAME, usize::from(atom), MAX_NAME, name.as_mut_ptr()) }.map_err(|_| ERROR_INVALID_HANDLE)?;
    Ok(name[..n as usize].to_vec())
}

/// # Safety
/// `buffer` has `size` units.
unsafe fn give<T: Copy + Default>(name: Result<Vec<T>, u32>, buffer: *mut T, size: i32) -> u32 {
    let name = match name {
        Ok(name) => name,
        Err(e) => return refuse(e) as u32,
    };
    let Some(room) = usize::try_from(size).ok().and_then(|n| n.checked_sub(1)) else {
        return refuse(ERROR_MORE_DATA) as u32;
    };
    let n = name.len().min(room);
    // SAFETY: the caller's contract; `n` is below `size`.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), buffer, n);
        buffer.add(n).write(T::default());
    }
    if n < name.len() { refuse(ERROR_MORE_DATA) as u32 } else { n as u32 }
}

/// # Safety
/// `buffer` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalGetAtomNameW(atom: u16, buffer: *mut u16, size: i32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give(name_of(atom), buffer, size) }
}

/// # Safety
/// `buffer` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalGetAtomNameA(atom: u16, buffer: *mut u8, size: i32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give(name_of(atom).map(|name| to_ansi(&name)), buffer, size) }
}
