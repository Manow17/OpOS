//! The Path functions that look on the disk.
//!
//! Measured on Windows 11: PathIsDirectory answers the attribute itself
//! (16), and like PathFileExists takes an empty path for one that is not
//! there; a folder that is not there is not an empty one.
//! PathSearchAndQualify looks a bare name up like SearchPath and else makes
//! the path a whole one, whether it is there or not. PathFindOnPath takes
//! bare names only, looks in the given folders, the system's, Windows's and
//! PATH's, and changes nothing if it finds none.

use crate::parts::*;
use crate::shape;
use crate::sys::*;
use crate::unit::{MAX_PATH, Unit, both};
use alloc::vec::Vec;
use opos_shelltext::{utf16, wide, zero_ended};
use opos_winabi::find::FindDataW;

const SEMICOLON: u16 = b';' as u16;

both! {
    PathFileExistsA PathFileExistsW = exists(path: *const C) -> i32;
    PathIsDirectoryA PathIsDirectoryW = is_directory(path: *const C) -> i32;
    PathIsDirectoryEmptyA PathIsDirectoryEmptyW = is_directory_empty(path: *const C) -> i32;
    PathSearchAndQualifyA PathSearchAndQualifyW = search_and_qualify(path: *const C, to: *mut C, units: u32) -> i32;
    PathFindOnPathA PathFindOnPathW = find_on_path(name: *mut C, folders: *const *const C) -> i32;
}

/// A file's attributes; None if it is not there.
fn attributes(path: &[u16]) -> Option<u32> {
    let path = zero_ended(path);
    // SAFETY: a NUL-terminated string.
    Some(unsafe { GetFileAttributesW(path.as_ptr()) }).filter(|&a| a != INVALID_FILE_ATTRIBUTES)
}

/// A folder's attributes; None if it is not there or a file.
fn folder_attributes(path: &[u16]) -> Option<u32> {
    attributes(path).filter(|a| a & FILE_ATTRIBUTE_DIRECTORY != 0)
}

unsafe fn exists<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    i32::from(attributes(&unsafe { C::text(path) }).is_some())
}

unsafe fn is_directory<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    folder_attributes(&unsafe { C::text(path) }).map_or(0, |a| (a & FILE_ATTRIBUTE_DIRECTORY) as i32)
}

/// Whether nothing but `.` and `..` is in the folder.
fn holds_nothing(folder: &[u16]) -> bool {
    let pattern = zero_ended(&[&shape::with_backslash(folder)[..], &utf16("*")].concat());
    let mut data = FindDataW::ZERO;
    // SAFETY: a NUL-terminated string and a structure to fill.
    let find = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
    if find == INVALID_HANDLE_VALUE {
        return true;
    }
    let dots = |data: &FindDataW| matches!(data.name(), [POINT] | [POINT, POINT]);
    // SAFETY: the open search and its structure.
    while dots(&data) && unsafe { FindNextFileW(find, &mut data) } != 0 {}
    // SAFETY: the open search.
    unsafe { FindClose(find) };
    dots(&data)
}

unsafe fn is_directory_empty<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    let path = unsafe { C::text(path) };
    i32::from(folder_attributes(&path).is_some() && holds_nothing(&path))
}

/// PathFileExistsAndAttributesW: also gives a file's attributes, all ones
/// for none.
///
/// # Safety
/// `path` is null or NUL-terminated; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFileExistsAndAttributesW(path: *const u16, out: *mut u32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        let found = attributes(wide(path));
        if !out.is_null() {
            out.write(found.unwrap_or(INVALID_FILE_ATTRIBUTES));
        }
        i32::from(found.is_some())
    }
}

/// What a call writes into a buffer of MAX_PATH units and answers the
/// length of; None if that is 0 or did not fit.
fn filled(call: impl FnOnce(*mut u16, u32) -> u32) -> Option<Vec<u16>> {
    let mut buffer = alloc::vec![0u16; MAX_PATH];
    let n = call(buffer.as_mut_ptr(), MAX_PATH as u32) as usize;
    buffer.truncate(n);
    (n != 0 && n < MAX_PATH).then_some(buffer)
}

/// Null, an empty path and one that does not fit fail with an empty answer.
unsafe fn search_and_qualify<C: Unit>(path: *const C, to: *mut C, units: u32) -> i32 {
    use core::ptr::{null, null_mut};
    if to.is_null() || units == 0 {
        return 0;
    }
    // SAFETY: the caller's strings and buffer; NUL-terminated strings to
    // kernel32 with buffers of the given size.
    unsafe {
        let text = C::text(path);
        let name = zero_ended(&text);
        let bare = !text.is_empty() && text.iter().all(|&c| c != BACKSLASH && c != COLON);
        let found = if bare { filled(|to, units| SearchPathW(null(), name.as_ptr(), null(), units, to, null_mut())) } else { None };
        let whole = found.or_else(|| filled(|to, units| GetFullPathNameW(name.as_ptr(), units, to, null_mut())));
        let answer = whole.filter(|p| !text.is_empty() && p.len() < units as usize);
        C::put(to, answer.as_deref().unwrap_or(&[]));
        i32::from(answer.is_some())
    }
}

/// PATH as it is now, of any length.
fn search_path() -> Vec<u16> {
    let name = zero_ended(&utf16("PATH"));
    // SAFETY: a NUL-terminated name; the second call has the length the
    // first one asked for.
    unsafe {
        let size = GetEnvironmentVariableW(name.as_ptr(), core::ptr::null_mut(), 0);
        let mut value = alloc::vec![0u16; size as usize];
        let n = GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), size);
        value.truncate(n as usize);
        value
    }
}

unsafe fn find_on_path<C: Unit>(name: *mut C, folders: *const *const C) -> i32 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: the caller's name in a buffer of MAX_PATH units, and an array
    // of strings that ends with a null; the system's calls fill a buffer.
    unsafe {
        let text = C::text(name);
        if text.iter().any(|&c| c == BACKSLASH || c == COLON) {
            return 0;
        }
        let mut places = Vec::new();
        let mut next = folders;
        while !next.is_null() && !next.read().is_null() {
            places.push(C::text(next.read()));
            next = next.add(1);
        }
        places.extend(filled(|to, units| GetSystemDirectoryW(to, units)));
        places.extend(filled(|to, units| GetWindowsDirectoryW(to, units)));
        places.extend(search_path().split(|&c| c == SEMICOLON).filter(|p| !p.is_empty()).map(<[u16]>::to_vec));
        let found = places.iter().filter_map(|folder| shape::combined(folder, &text)).find(|p| attributes(p).is_some());
        let Some(found) = found else { return 0 };
        C::put(name, &found);
        1
    }
}
