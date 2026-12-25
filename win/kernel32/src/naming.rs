//! Other names of a file: `GetLongPathName`, `GetShortPathName` and
//! `GetFinalPathNameByHandle`.
//!
//! OpOS's volumes make no short names (as NTFS with 8.3 names turned off), so
//! the short path is the path.
//!
//! Measured on Windows 11 (k32names.c):
//!
//! * The path must be there. What it is made of stays as it was written, `..`,
//!   doubled separators and the drive letter included, but the names are
//!   given as they are stored.
//! * GetLongPathName looks up only names that could be short ones, 8
//!   characters and 3 behind a dot; a longer one stays as it was written.
//! * GetFinalPathNameByHandle tells the names as stored. Only its W form
//!   counts the NUL in what a buffer that is too short must hold.

use crate::drives::target_of;
use crate::error::{ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY, GetLastError, SetLastError, from_status, refuse};
use crate::file::{GetFileAttributesExW, GetFileType, ansi_arg, std_handle, wide_z};
use crate::fileinfo::{class, u32_at};
use crate::find::stored_name;
use crate::nls::to_ansi;
use crate::nt::{IoStatus, NtQueryInformationFile};
use crate::out::length;
use crate::path::{device_name, is_sep};
use crate::volume::{home_of, is_raw};
use alloc::vec;
use alloc::vec::Vec;
use core::mem::MaybeUninit;

const ERROR_BAD_PATHNAME: u32 = 161;
const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_PIPE: u32 = 3;

const BS: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;

/// Whether a name could be a short one: 8 characters and, behind a dot, 3.
fn could_be_short(name: &[u16]) -> bool {
    let mut parts = name.split(|&c| c == DOT);
    let (base, extension) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    (1..=8).contains(&base.len()) && extension.len() <= 3 && parts.next().is_none()
}

/// `path` with the names that `looked_up` picks as they are stored.
fn as_stored(path: &[u16], looked_up: impl Fn(&[u16]) -> bool) -> Vec<u16> {
    let mut at = if is_raw(path) { 4 } else { 0 };
    if path.get(at + 1) == Some(&COLON) {
        at += 2;
    }
    let mut out = path[..at].to_vec();
    while at < path.len() {
        let end = path[at..].iter().position(|&c| is_sep(c)).map_or(path.len(), |n| at + n);
        let name = &path[at..end];
        let stored = if name.iter().any(|&c| c != DOT) && looked_up(name) { stored_name(&path[..end]) } else { None };
        out.extend_from_slice(stored.as_deref().unwrap_or(name));
        out.extend(path.get(end));
        at = end + 1;
    }
    out
}

/// Whether there is such a file; the last error says why not.
fn is_there(path: *const u16) -> bool {
    let mut data = MaybeUninit::uninit();
    // SAFETY: a NUL-terminated path, and room for the answer.
    unsafe { GetFileAttributesExW(path, 0, data.as_mut_ptr()) != 0 }
}

/// `path` if it is there, and if it is the name of a device.
fn existing(path: *const u16) -> Result<&'static [u16], u32> {
    if path.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let name = wide_z(path);
    if device_name(name).is_none() && !is_there(path) {
        return Err(GetLastError());
    }
    Ok(name)
}

fn long_path(path: *const u16) -> Result<Vec<u16>, u32> {
    let path = existing(path)?;
    Ok(if device_name(path).is_some() { path.to_vec() } else { as_stored(path, could_be_short) })
}

/// Gives the path, which may go to the very buffer it came from.
///
/// # Safety
/// `out` is null or has `size` units.
unsafe fn give<T: Copy + Default>(path: Result<Vec<T>, u32>, out: *mut T, size: u32) -> u32 {
    match path {
        // SAFETY: the caller's contract.
        Ok(path) => unsafe { length(&path, out, size) },
        Err(e) => refuse(e) as u32,
    }
}

/// # Safety
/// `path` is null or ends with a NUL; `out` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLongPathNameW(path: *const u16, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give(long_path(path), out, size) }
}

/// # Safety
/// As [`GetLongPathNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLongPathNameA(path: *const u8, out: *mut u8, size: u32) -> u32 {
    let wide = (!path.is_null()).then(|| ansi_arg(path));
    let path = wide.as_ref().map_or(core::ptr::null(), |w| w.as_ptr());
    // SAFETY: the caller's contract.
    unsafe { give(long_path(path).map(|p| to_ansi(&p)), out, size) }
}

/// # Safety
/// As [`GetLongPathNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetShortPathNameW(path: *const u16, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give(existing(path).map(<[u16]>::to_vec), out, size) }
}

/// # Safety
/// As [`GetLongPathNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetShortPathNameA(path: *const u8, out: *mut u8, size: u32) -> u32 {
    let wide = (!path.is_null()).then(|| ansi_arg(path));
    let path = wide.as_ref().map_or(core::ptr::null(), |w| w.as_ptr());
    // SAFETY: the caller's contract.
    unsafe { give(existing(path).map(to_ansi), out, size) }
}

// ------------------------------------------------------- by a handle ----

/// The path of an open file below its volume.
fn name_below(file: usize) -> Result<Vec<u16>, i32> {
    /// FILE_NAME_INFORMATION with the longest path there is.
    const SIZE: usize = 4 + 0xFFFE;
    let mut b = vec![0u8; SIZE];
    let mut iosb = IoStatus::default();
    // SAFETY: a buffer of the size stated.
    let s = unsafe { NtQueryInformationFile(std_handle(file), &mut iosb, b.as_mut_ptr(), SIZE as u32, class::NAME) };
    if s < 0 {
        return Err(s);
    }
    let n = u32_at(&b, 0) as usize / 2;
    Ok(b[4..].chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

fn final_path(file: usize, flags: u32) -> Result<Vec<u16>, u32> {
    const VOLUME_NAME_GUID: u32 = 1;
    const VOLUME_NAME_NT: u32 = 2;
    const VOLUME_NAME_NONE: u32 = 4;
    if !matches!(flags & 7, 0 | VOLUME_NAME_GUID | VOLUME_NAME_NT | VOLUME_NAME_NONE) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    match GetFileType(file) {
        FILE_TYPE_DISK => {}
        FILE_TYPE_PIPE => return Err(ERROR_BAD_PATHNAME),
        0 => return Err(GetLastError()),
        _ => return Err(ERROR_INVALID_PARAMETER),
    }
    let below = name_below(file).map_err(from_status)?;
    let (letter, volume) = home_of(file)?;
    let mut path = Vec::from([letter, COLON]);
    path.extend_from_slice(&below);
    // The whole path is looked up, then goes behind the name asked for.
    let below = as_stored(&path, |_| true).split_off(2);
    let mut out: Vec<u16> = match flags & 7 {
        VOLUME_NAME_GUID => volume[..volume.len() - 1].to_vec(),
        VOLUME_NAME_NT => target_of(&[letter, COLON])?,
        VOLUME_NAME_NONE => Vec::new(),
        _ => Vec::from([BS, BS, u16::from(b'?'), BS, letter, COLON]),
    };
    out.extend_from_slice(&below);
    Ok(out)
}

/// # Safety
/// `out` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFinalPathNameByHandleW(file: usize, out: *mut u16, size: u32, flags: u32) -> u32 {
    let path = final_path(file, flags);
    if path.as_ref().is_ok_and(|p| out.is_null() || p.len() >= size as usize) {
        SetLastError(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: the caller's contract.
    unsafe { give(path, out, size) }
}

/// # Safety
/// `out` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFinalPathNameByHandleA(file: usize, out: *mut u8, size: u32, flags: u32) -> u32 {
    let path = final_path(file, flags).map(|p| to_ansi(&p));
    let needed = path.as_ref().map_or(0, |p| p.len() as u32);
    // SAFETY: the caller's contract.
    unsafe { give(path, out, size) }.min(needed)
}
