//! Paths as text: `_splitpath`, `_makepath`, `_fullpath`, `_searchenv`,
//! the current directory and drive, and names for temporary files.
//!
//! Measured on Windows:
//! * `_splitpath_s` with a buffer too small empties all of them and is
//!   ERANGE without the invalid-parameter handler, `_makepath_s` calls it.
//! * `tmpnam` names files `s<process>.<count>`: the UCRT to the base 36 in
//!   the folder for temporary files, msvcrt.dll to the base 32 in the root
//!   of the current drive, where it leaves the first count out.
//! * `_tempnam` takes the folder in TMP if there is one, else the caller's,
//!   else the root, and appends a decimal count to the prefix.

use crate::misc::invalid;
use crate::state::{self, EACCES, EINVAL, ENOENT, ERANGE, MAX_PATH};
use crate::string::{Ch, len};
use crate::text::{Text, current_directory, filled, full_path, give, put, required, trimmed};
use crate::{environment, sys};
use alloc::vec::Vec;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_rtl::path::{Parts, join, split};

const SEPARATOR: u16 = b'\\' as u16;

fn ends_in_separator(path: &[u16]) -> bool {
    matches!(path.last(), Some(0x5C | 0x2F))
}

fn attributes(name: &[u16]) -> u32 {
    // SAFETY: a NUL-terminated name.
    unsafe { sys::GetFileAttributesW(name.as_ptr()) }
}

fn exists(name: &[u16]) -> bool {
    attributes(name) != sys::INVALID_FILE_ATTRIBUTES
}

/// A program's string without its terminator; empty for a null pointer.
///
/// # Safety
/// `s` is null or a string that outlives the slice.
unsafe fn optional<'a, C: Ch>(s: *const C) -> &'a [C] {
    if s.is_null() {
        return &[];
    }
    // SAFETY: the caller's string.
    unsafe { core::slice::from_raw_parts(s, len(s)) }
}

// ----------------------------------------------- splitting and joining ----

/// A buffer of the program and its size in units.
type Out<C> = (*mut C, usize);

/// `_splitpath_s`: a part may be left out with a null pointer and size 0.
///
/// # Safety
/// `path` is null or a string, the buffers have their sizes.
unsafe fn split_to<C: Text>(path: *const C, out: [Out<C>; 4]) -> i32 {
    let reset = || {
        for (buf, size) in out {
            if !buf.is_null() && size > 0 {
                // SAFETY: the caller's buffer.
                unsafe { *buf = C::NUL };
            }
        }
    };
    if path.is_null() || out.iter().any(|&(buf, size)| buf.is_null() != (size == 0)) {
        reset();
        return invalid(EINVAL);
    }
    // SAFETY: the caller's string.
    let parts = split(unsafe { optional(path) });
    let parts = [parts.drive, parts.dir, parts.name, parts.ext];
    if parts.iter().zip(out).any(|(part, (buf, size))| !buf.is_null() && part.len() >= size) {
        reset();
        return state::fail(ERANGE);
    }
    for (part, (buf, _)) in parts.iter().zip(out) {
        if !buf.is_null() {
            // SAFETY: the part and its terminator fit.
            unsafe {
                core::ptr::copy_nonoverlapping(part.as_ptr(), buf, part.len());
                *buf.add(part.len()) = C::NUL;
            }
        }
    }
    0
}

/// A buffer of `_splitpath`, which has no sizes.
fn unsized_out<C>(buf: *mut C) -> Out<C> {
    (buf, if buf.is_null() { 0 } else { usize::MAX })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _splitpath(path: *const u8, drive: *mut u8, dir: *mut u8, name: *mut u8, ext: *mut u8) {
    // SAFETY: the caller's string and buffers.
    unsafe { split_to(path, [drive, dir, name, ext].map(unsized_out)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsplitpath(path: *const u16, drive: *mut u16, dir: *mut u16, name: *mut u16, ext: *mut u16) {
    // SAFETY: the caller's string and buffers.
    unsafe { split_to(path, [drive, dir, name, ext].map(unsized_out)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _splitpath_s(path: *const u8, drive: *mut u8, drive_size: usize, dir: *mut u8, dir_size: usize, name: *mut u8, name_size: usize, ext: *mut u8, ext_size: usize) -> i32 {
    // SAFETY: the caller's string and buffers.
    unsafe { split_to(path, [(drive, drive_size), (dir, dir_size), (name, name_size), (ext, ext_size)]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsplitpath_s(path: *const u16, drive: *mut u16, drive_size: usize, dir: *mut u16, dir_size: usize, name: *mut u16, name_size: usize, ext: *mut u16, ext_size: usize) -> i32 {
    // SAFETY: the caller's string and buffers.
    unsafe { split_to(path, [(drive, drive_size), (dir, dir_size), (name, name_size), (ext, ext_size)]) }
}

/// `_makepath_s`; the parts are drive, folder, name and extension.
///
/// # Safety
/// `buf` is null or has room for `size` units, the parts are null or
/// strings.
unsafe fn join_to<C: Text>(buf: *mut C, size: usize, parts: [*const C; 4]) -> i32 {
    if buf.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's strings.
    let [drive, dir, name, ext] = parts.map(|p| unsafe { optional(p) });
    let mut path = join(&Parts { drive, dir, name, ext });
    path.push(C::NUL);
    if path.len() > size {
        // SAFETY: size is at least 1.
        unsafe { *buf = C::NUL };
        return invalid(ERANGE);
    }
    // SAFETY: the path fits.
    unsafe { core::ptr::copy_nonoverlapping(path.as_ptr(), buf, path.len()) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _makepath(buf: *mut u8, drive: *const u8, dir: *const u8, name: *const u8, ext: *const u8) {
    // SAFETY: the caller's strings and a buffer that is large enough.
    unsafe { join_to(buf, usize::MAX, [drive, dir, name, ext]) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wmakepath(buf: *mut u16, drive: *const u16, dir: *const u16, name: *const u16, ext: *const u16) {
    // SAFETY: the caller's strings and a buffer that is large enough.
    unsafe { join_to(buf, usize::MAX, [drive, dir, name, ext]) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _makepath_s(buf: *mut u8, size: usize, drive: *const u8, dir: *const u8, name: *const u8, ext: *const u8) -> i32 {
    // SAFETY: the caller's strings and buffer.
    unsafe { join_to(buf, size, [drive, dir, name, ext]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wmakepath_s(buf: *mut u16, size: usize, drive: *const u16, dir: *const u16, name: *const u16, ext: *const u16) -> i32 {
    // SAFETY: the caller's strings and buffer.
    unsafe { join_to(buf, size, [drive, dir, name, ext]) }
}

// ------------------------------------- full paths, current directories ----

/// The path in the program's buffer, or in a new block for a null pointer.
///
/// # Safety
/// `buf` is null or has room for `size` units.
unsafe fn answer<C: Text>(path: Option<Vec<u16>>, buf: *mut C, size: usize) -> *mut C {
    let Some(path) = path else {
        state::set_last_error();
        return null_mut();
    };
    let text = C::from_wide(&path);
    if buf.is_null() {
        return give(&text, size);
    }
    // SAFETY: the caller's buffer.
    unsafe { put(&text, buf, size) }.map_or(null_mut(), |()| buf)
}

/// `_fullpath`; without a name, the current directory.
///
/// # Safety
/// `buf` is null or has room for `size` units, `name` is null or a string.
unsafe fn fullpath<C: Text>(buf: *mut C, name: *const C, size: usize) -> *mut C {
    // SAFETY: the caller's string and buffer.
    unsafe {
        let name = C::to_wide(name);
        let path = if name[0] == 0 { current_directory() } else { full_path(&name) };
        answer(path, buf, if buf.is_null() { 0 } else { size })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fullpath(buf: *mut u8, name: *const u8, size: usize) -> *mut u8 {
    // SAFETY: the caller's string and buffer.
    unsafe { fullpath(buf, name, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wfullpath(buf: *mut u16, name: *const u16, size: usize) -> *mut u16 {
    // SAFETY: the caller's string and buffer.
    unsafe { fullpath(buf, name, size) }
}

/// The root folder of a drive (1: A), with its terminator.
fn root(drive: i32) -> Option<[u16; 4]> {
    let letter = u16::try_from(drive).ok().filter(|d| (1..=26).contains(d))? + 0x40;
    Some([letter, u16::from(b':'), SEPARATOR, 0])
}

/// The current directory of a drive (0: the current one).
fn directory_of(drive: i32) -> Option<Vec<u16>> {
    /// The drive is not there.
    const DRIVE_NO_ROOT_DIR: u32 = 1;
    if drive == 0 {
        return current_directory();
    }
    let root = root(drive)?;
    // SAFETY: a NUL-terminated path.
    if unsafe { sys::GetDriveTypeW(root.as_ptr()) } == DRIVE_NO_ROOT_DIR {
        return None;
    }
    full_path(&[root[0], root[1], u16::from(b'.'), 0])
}

/// `_getdcwd`.
///
/// # Safety
/// `buf` is null or has room for `size` units.
unsafe fn getdcwd<C: Text>(drive: i32, buf: *mut C, size: i32) -> *mut C {
    if !buf.is_null() && size <= 0 {
        if state::ucrt() {
            invalid(EINVAL);
        } else {
            state::set_errno(ERANGE);
        }
        return null_mut();
    }
    let Some(directory) = directory_of(drive) else {
        invalid(EACCES);
        return null_mut();
    };
    // SAFETY: the caller's buffer.
    unsafe { answer(Some(directory), buf, size.max(0) as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _getdcwd(drive: i32, buf: *mut u8, size: i32) -> *mut u8 {
    // SAFETY: the caller's buffer.
    unsafe { getdcwd(drive, buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wgetdcwd(drive: i32, buf: *mut u16, size: i32) -> *mut u16 {
    // SAFETY: the caller's buffer.
    unsafe { getdcwd(drive, buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _getcwd(buf: *mut u8, size: i32) -> *mut u8 {
    // SAFETY: the caller's buffer.
    unsafe { getdcwd(0, buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wgetcwd(buf: *mut u16, size: i32) -> *mut u16 {
    // SAFETY: the caller's buffer.
    unsafe { getdcwd(0, buf, size) }
}

/// Goes to a folder (a name with its terminator).
fn enter(name: &[u16]) -> i32 {
    // SAFETY: a NUL-terminated name.
    if unsafe { sys::SetCurrentDirectoryW(name.as_ptr()) } == 0 {
        state::set_last_error();
        return -1;
    }
    0
}

/// `_chdir`.
///
/// # Safety
/// `name` is null or a string.
unsafe fn chdir<C: Text>(name: *const C) -> i32 {
    // SAFETY: the caller's string.
    match unsafe { required(name) } {
        Ok(name) if name[0] != 0 => enter(&name),
        Ok(_) => {
            state::set_errno(EINVAL);
            -1
        }
        Err(_) => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _chdir(name: *const u8) -> i32 {
    // SAFETY: the caller's string.
    unsafe { chdir(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wchdir(name: *const u16) -> i32 {
    // SAFETY: the caller's string.
    unsafe { chdir(name) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _chdrive(drive: i32) -> i32 {
    match root(drive) {
        Some(root) => enter(&[root[0], root[1], 0]),
        None => {
            invalid(EACCES);
            -1
        }
    }
}

/// `_getdrive`: 1 for A, 0 if the current directory is on no drive.
#[unsafe(no_mangle)]
pub extern "C" fn _getdrive() -> i32 {
    match current_directory().as_deref() {
        Some([letter, 0x3A, ..]) => i32::from(*letter & 0x1F),
        _ => 0,
    }
}

/// `_getdrives`: a bit for each drive.
#[unsafe(no_mangle)]
pub extern "C" fn _getdrives() -> u32 {
    // SAFETY: plain call.
    unsafe { sys::GetLogicalDrives() }
}

// --------------------------------------------------------- _searchenv ----

/// Looks for `name` as it is, then in the folders of the variable: the full
/// path of the first file found.
///
/// # Safety
/// `variable` is null or a string.
unsafe fn search(name: &[u16], variable: *const u16) -> Option<Vec<u16>> {
    if name[0] == 0 {
        return None;
    }
    if exists(name) {
        return full_path(name);
    }
    if variable.is_null() {
        return None;
    }
    // SAFETY: the caller's string; the value stays valid.
    let folders = unsafe { optional(environment::_wgetenv(variable).cast_const()) };
    folders.split(|&c| c == u16::from(b';')).filter(|folder| !folder.is_empty()).find_map(|folder| {
        let mut path = folder.to_vec();
        if !ends_in_separator(&path) {
            path.push(SEPARATOR);
        }
        path.extend(name);
        exists(&path).then(|| trimmed(&path).to_vec())
    })
}

/// `_searchenv_s`: the buffer is empty after an error.
///
/// # Safety
/// `buf` is null or has room for `size` units, the strings are null or
/// strings.
unsafe fn searchenv<C: Text>(name: *const C, variable: *const C, buf: *mut C, size: usize) -> i32 {
    if buf.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's strings and buffer.
    unsafe {
        *buf = C::NUL;
        let name = match required(name) {
            Ok(name) => name,
            Err(e) => return e,
        };
        match search(&name, C::to_wide(variable).as_ptr()) {
            Some(path) => put(&C::from_wide(&path), buf, size).err().unwrap_or(0),
            None => state::fail(ENOENT),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _searchenv(name: *const u8, variable: *const u8, buf: *mut u8) {
    // SAFETY: the caller's strings and a buffer of _MAX_PATH.
    unsafe { searchenv(name, variable, buf, MAX_PATH) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsearchenv(name: *const u16, variable: *const u16, buf: *mut u16) {
    // SAFETY: the caller's strings and a buffer of _MAX_PATH.
    unsafe { searchenv(name, variable, buf, MAX_PATH) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _searchenv_s(name: *const u8, variable: *const u8, buf: *mut u8, size: usize) -> i32 {
    // SAFETY: the caller's strings and buffer.
    unsafe { searchenv(name, variable, buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsearchenv_s(name: *const u16, variable: *const u16, buf: *mut u16, size: usize) -> i32 {
    // SAFETY: the caller's strings and buffer.
    unsafe { searchenv(name, variable, buf, size) }
}

// ---------------------------------------------- names for new files ----

/// `n` to `base` in small letters.
fn number(mut n: u32, base: u32) -> Vec<u16> {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit(n % base, base).unwrap_or('0') as u16);
        n /= base;
        if n == 0 {
            digits.reverse();
            return digits;
        }
    }
}

/// The folder for temporary files, with its separator.
pub(crate) fn temporary_folder() -> Vec<u16> {
    // SAFETY: a buffer of n units.
    filled(|n, buf| unsafe { sys::GetTempPathW(n, buf) }).unwrap_or_else(|| alloc::vec![SEPARATOR])
}

/// A name in `folder` that no file has, with its terminator: the names of
/// `tmpnam`.
pub(crate) fn unused_name(folder: &[u16]) -> Vec<u16> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let base = if state::ucrt() { 36 } else { 32 };
    // SAFETY: plain call.
    let process = number(unsafe { sys::GetCurrentProcessId() }, base);
    loop {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let mut name = folder.to_vec();
        name.push(u16::from(b's'));
        name.extend(&process);
        name.push(u16::from(b'.'));
        if count != 0 || state::ucrt() {
            name.extend(number(count, base));
        }
        name.push(0);
        if !exists(&name) {
            return name;
        }
    }
}

fn new_name<C: Text>() -> Vec<C> {
    let folder = if state::ucrt() { temporary_folder() } else { alloc::vec![SEPARATOR] };
    C::from_wide(trimmed(&unused_name(&folder)))
}

/// `tmpnam`: in the program's buffer (of L_tmpnam units), or the thread's.
///
/// # Safety
/// `buf` is null or has room for MAX_PATH units, `own` has it.
unsafe fn name_to<C: Text>(buf: *mut C, own: *mut C) -> *mut C {
    let buf = if buf.is_null() { own } else { buf };
    // SAFETY: the caller's or the thread's buffer.
    unsafe { put(&new_name(), buf, MAX_PATH) }.map_or(null_mut(), |()| buf)
}

/// `tmpnam_s`.
///
/// # Safety
/// `buf` is null or has room for `size` units.
unsafe fn name_to_checked<C: Text>(buf: *mut C, size: usize) -> i32 {
    if buf.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's buffer.
    let r = unsafe { put(&new_name(), buf, size) };
    if r.is_err() && size > 0 {
        // SAFETY: as above.
        unsafe { *buf = C::NUL };
    }
    r.err().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tmpnam(buf: *mut u8) -> *mut u8 {
    // SAFETY: the caller's or the thread's buffer.
    unsafe { name_to(buf, state::thread().name_text.as_mut_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtmpnam(buf: *mut u16) -> *mut u16 {
    // SAFETY: the caller's or the thread's buffer.
    unsafe { name_to(buf, state::thread().name_wtext.as_mut_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tmpnam_s(buf: *mut u8, size: usize) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { name_to_checked(buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtmpnam_s(buf: *mut u16, size: usize) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { name_to_checked(buf, size) }
}

/// `_tempnam`: a name in a new block for the program.
///
/// # Safety
/// The strings are null or strings.
unsafe fn tempnam<C: Text>(folder: *const C, prefix: *const C) -> *mut C {
    /// The first count the runtimes use.
    static COUNT: AtomicU32 = AtomicU32::new(2);
    const DIRECTORY: u32 = 0x10;
    let is_folder = |name: &Vec<u16>| name[0] != 0 && exists(name) && attributes(name) & DIRECTORY != 0;
    let variable = [b'T', b'M', b'P', 0].map(u16::from);
    // SAFETY: the caller's strings, and one of ours.
    let (tmp, folder, prefix) = unsafe { (u16::to_wide(environment::_wgetenv(variable.as_ptr())), C::to_wide(folder), C::to_wide(prefix)) };
    let mut start = [tmp, folder].iter().find(|f| is_folder(f)).map_or_else(Vec::new, |f| trimmed(f).to_vec());
    if !ends_in_separator(&start) {
        start.push(SEPARATOR);
    }
    start.extend(trimmed(&prefix));
    loop {
        let mut name = start.clone();
        name.extend(number(COUNT.fetch_add(1, Ordering::Relaxed), 10));
        name.push(0);
        if !exists(&name) {
            return give(&C::from_wide(trimmed(&name)), 0);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _tempnam(folder: *const u8, prefix: *const u8) -> *mut u8 {
    // SAFETY: the caller's strings.
    unsafe { tempnam(folder, prefix) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtempnam(folder: *const u16, prefix: *const u16) -> *mut u16 {
    // SAFETY: the caller's strings.
    unsafe { tempnam(folder, prefix) }
}
