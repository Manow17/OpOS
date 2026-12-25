//! Finding a file along a list of folders: `SearchPath`, and the lookup
//! CreateProcess's command line uses.
//!
//! Measured on Windows 11 (k32proc.c): a full path is taken as
//! it is, and only then with the extension; a relative one gets the
//! extension if its last part has no dot, and is looked for in each folder;
//! `.\x` and `..\x` mean the current folder alone. Folders are found like
//! files, devices are not. What is found leaves the last error alone, as
//! does a buffer that is too short.

use crate::dllpath::{SYSTEM_DIR, WINDOWS_DIR};
use crate::error::{ERROR_INVALID_PARAMETER, GetLastError, SetLastError};
use crate::file::{ERROR_FILE_NOT_FOUND, ansi_arg, wide_z};
use crate::path;
use alloc::vec::Vec;

const BS: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;

fn is_sep(c: u16) -> bool {
    c == BS || c == u16::from(b'/')
}

fn exists(path: &[u16]) -> bool {
    let z: Vec<u16> = path.iter().copied().chain([0]).collect();
    crate::file::GetFileAttributesW(z.as_ptr()) != INVALID_FILE_ATTRIBUTES
}

/// The system's folders, in the order they are searched.
pub fn system_dirs() -> [Vec<u16>; 2] {
    [SYSTEM_DIR, WINDOWS_DIR].map(|d| d.encode_utf16().collect())
}

/// `name` with `extension` added when its last part has no dot.
pub fn with_extension(name: &[u16], extension: &[u16]) -> Vec<u16> {
    let last = name.rsplit(|&c| is_sep(c)).next().unwrap_or_default();
    let mut n = name.to_vec();
    if !last.contains(&DOT) {
        n.extend_from_slice(extension);
    }
    n
}

/// Whether `name` says where it is by itself: `\x`, `C:x`, `.\x`, `..\x`.
fn is_placed(name: &[u16]) -> bool {
    let dots = name.iter().take_while(|&&c| c == DOT).count();
    is_sep(name[0]) || name.get(1) == Some(&u16::from(b':')) || (matches!(dots, 1 | 2) && name.get(dots).is_some_and(|&c| is_sep(c)))
}

/// The full path of the first file or folder `name` finds in `dirs`. The
/// last error is left as it was.
pub fn find(dirs: &[Vec<u16>], name: &[u16], extension: &[u16]) -> Option<Vec<u16>> {
    if path::is_blank(name) {
        return None;
    }
    let extended = with_extension(name, extension);
    let candidates: Vec<Vec<u16>> = if is_placed(name) {
        Vec::from([name.to_vec(), extended])
    } else {
        let join = |d: &Vec<u16>| {
            let separator = d.last().is_some_and(|&c| !is_sep(c)).then_some(BS);
            d.iter().copied().chain(separator).chain(extended.iter().copied()).collect()
        };
        dirs.iter().filter(|d| !d.is_empty()).map(join).collect()
    };
    let saved = GetLastError();
    let device: Vec<u16> = "\\\\.\\".encode_utf16().collect();
    let found = candidates.iter().filter_map(|c| path::full_path(c).ok()).find(|p| !p.starts_with(&device) && exists(p));
    SetLastError(saved);
    found
}

/// The folders SearchPath looks in: those given, or the program's, the
/// system's, the current one and those on PATH.
fn search_dirs(given: Option<&[u16]>) -> Vec<Vec<u16>> {
    if let Some(list) = given {
        return list.split(|&c| c == u16::from(b';')).map(<[u16]>::to_vec).collect();
    }
    let mut dirs = Vec::from([crate::dllpath::program_dir()]);
    dirs.extend(system_dirs());
    dirs.push(path::current_dir());
    dirs.extend(crate::dllpath::path_dirs());
    dirs
}

/// The found path, or the last error set.
fn search(dirs: Option<&[u16]>, name: &[u16], extension: &[u16]) -> Option<Vec<u16>> {
    if path::is_blank(name) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return None;
    }
    let found = find(&search_dirs(dirs), name, extension);
    if found.is_none() {
        SetLastError(ERROR_FILE_NOT_FOUND);
    }
    found
}

/// Copies `s` and a NUL to a buffer of `size` units and points `part` at
/// the last part of the path, `name_at` units in. The length, or what the
/// buffer must hold if it is too short.
///
/// # Safety
/// `buf` has `size` units; `part` is null or writable.
unsafe fn give<T: Copy + Default>(s: &[T], name_at: usize, buf: *mut T, size: u32, part: *mut *mut T) -> u32 {
    // SAFETY: the caller's contract.
    let n = unsafe { crate::out::length(s, buf, size) };
    if n as usize == s.len() && !part.is_null() {
        // SAFETY: the caller's contract; the path is in the buffer.
        unsafe { part.write(buf.add(name_at)) };
    }
    n
}

/// Where the last part of a full path starts.
fn last_part(path: &[u16]) -> usize {
    path.iter().rposition(|&c| c == BS).map_or(0, |i| i + 1)
}

/// # Safety
/// The strings are null or NUL-terminated; `buf` has `size` units; `part`
/// is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SearchPathW(dirs: *const u16, name: *const u16, extension: *const u16, size: u32, buf: *mut u16, part: *mut *mut u16) -> u32 {
    let Some(p) = search((!dirs.is_null()).then(|| wide_z(dirs)), wide_z(name), wide_z(extension)) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { give(&p, last_part(&p), buf, size, part) }
}

/// # Safety
/// As [`SearchPathW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SearchPathA(dirs: *const u8, name: *const u8, extension: *const u8, size: u32, buf: *mut u8, part: *mut *mut u8) -> u32 {
    let given = (!dirs.is_null()).then(|| ansi_arg(dirs));
    let given = given.as_ref().map(|d| wide_z(d.as_ptr()));
    let (name, extension) = (ansi_arg(name), ansi_arg(extension));
    let Some(p) = search(given, wide_z(name.as_ptr()), wide_z(extension.as_ptr())) else { return 0 };
    let name_at = crate::nls::to_ansi(&p[..last_part(&p)]).len();
    // SAFETY: the caller's contract.
    unsafe { give(&crate::nls::to_ansi(&p), name_at, buf, size, part) }
}
