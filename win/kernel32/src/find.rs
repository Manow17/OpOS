//! Directory searches: `FindFirstFile` and its kin.
//!
//! Measured on Windows 11 (findfiles.c, k32find.c): a specification that
//! ends in a separator finds nothing, whatever is there, and which error
//! says so depends on how it is written (see [`split`]); a missing folder is
//! ERROR_PATH_NOT_FOUND, a file in its place ERROR_DIRECTORY. Only in a folder
//! that is there is a pattern that no name can have ERROR_INVALID_NAME; the
//! file system says so.

use crate::error::{ERROR_INVALID_HANDLE, GetLastError, SetLastError, fail};
use crate::file::{CloseHandle, ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE, SYNCHRONIZE, ansi_arg, open, path_error, trailing_error, wide_z};
use crate::nt::{IoStatus, NtQueryDirectoryFile, UnicodeString};
use crate::path::upper;
use alloc::boxed::Box;
use alloc::vec::Vec;

// FILETIME (two 32-bit halves, so 4-byte aligned: a u64 field would move
// everything after it) and WIN32_FIND_DATAW are opos_winabi's, which
// comdlg32 and the programs read.
use opos_winabi::find::{FileTime, FindDataW};

const _: () = assert!(size_of::<FindDataW>() == 592 && size_of::<FindDataA>() == 320);

/// WIN32_FIND_DATAA (320 bytes).
#[repr(C)]
pub struct FindDataA {
    attributes: u32,
    creation: FileTime,
    access: FileTime,
    write: FileTime,
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u8; 260],
    alternate: [u8; 14],
}

/// An open search: the directory, the pattern and a batch of entries.
struct Search {
    dir: usize,
    pattern: Vec<u16>,
    buf: Vec<u8>,
    /// Offset of the next entry in `buf`, or None when the batch is used up.
    next: Option<usize>,
    first: bool,
}

const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_SUPPORTED: u32 = 50;

/// Fills `buf` with the next batch of entries; false at the end.
fn refill(s: &mut Search) -> Result<bool, i32> {
    let mut iosb = IoStatus::default();
    let pat = UnicodeString { length: (s.pattern.len() * 2) as u16, maximum: (s.pattern.len() * 2) as u16, buffer: s.pattern.as_ptr() };
    // SAFETY: valid buffers. FileDirectoryInformation = 1.
    let st = unsafe { NtQueryDirectoryFile(s.dir, 0, 0, 0, &mut iosb, s.buf.as_mut_ptr(), s.buf.len() as u32, 1, 0, if s.first { &pat } else { core::ptr::null() }, u8::from(s.first)) };
    s.first = false;
    if st as u32 == 0x8000_0006 || st as u32 == 0xC000_000F {
        return Ok(false);
    }
    if st < 0 {
        return Err(st);
    }
    s.next = Some(0);
    Ok(true)
}

/// The next entry as (attributes, times, size, name).
fn next_entry(s: &mut Search) -> Result<Option<(u32, [u64; 3], u64, Vec<u16>)>, i32> {
    loop {
        let Some(at) = s.next else {
            if !refill(s)? {
                return Ok(None);
            }
            continue;
        };
        let b = &s.buf[at..];
        let r32 = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let r64 = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let next = r32(0) as usize;
        let len = r32(60) as usize;
        let name: Vec<u16> = b[64..64 + len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let entry = (r32(56), [r64(8), r64(16), r64(24)], r64(40), name);
        s.next = if next == 0 { None } else { Some(at + next) };
        return Ok(Some(entry));
    }
}

fn fill_w(d: *mut FindDataW, e: (u32, [u64; 3], u64, Vec<u16>)) {
    let mut name = [0u16; 260];
    let n = e.3.len().min(259);
    name[..n].copy_from_slice(&e.3[..n]);
    // SAFETY: the caller's WIN32_FIND_DATAW.
    unsafe {
        d.write(FindDataW {
            attributes: e.0,
            creation: FileTime::of(e.1[0]),
            access: FileTime::of(e.1[1]),
            write: FileTime::of(e.1[2]),
            size_high: (e.2 >> 32) as u32,
            size_low: e.2 as u32,
            reserved0: 0,
            reserved1: 0,
            name,
            alternate: [0; 14],
        });
    }
}

/// A DOS pattern as FindFirstFile hands it to the file system, the way
/// Windows rewrites it: "*.*" is "*"; otherwise `?` becomes DOS_QM (`>`),
/// a `.` before `?` or `*` DOS_DOT (`"`), and a `*` before a `.` DOS_STAR
/// (`<`). Trailing dots and spaces go (as in any path), and when there was
/// a dot a final `*` becomes DOS_STAR ("*." finds names without one).
fn nt_pattern(p: &[u16]) -> Vec<u16> {
    const STAR: u16 = b'*' as u16;
    const QM: u16 = b'?' as u16;
    const DOT: u16 = b'.' as u16;
    const DOS_STAR: u16 = b'<' as u16;
    const DOS_QM: u16 = b'>' as u16;
    const DOS_DOT: u16 = b'"' as u16;
    if p == [STAR, DOT, STAR] {
        return Vec::from([STAR]);
    }
    let ends_in_dot = p.last() == Some(&DOT);
    let mut v = p.to_vec();
    while v.last().is_some_and(|&c| c == DOT || c == u16::from(b' ')) {
        v.pop();
    }
    for i in 0..v.len() {
        if i > 0 && v[i] == DOT && v[i - 1] == STAR {
            v[i - 1] = DOS_STAR;
        }
        if v[i] == QM || v[i] == STAR {
            if v[i] == QM {
                v[i] = DOS_QM;
            }
            if i > 0 && v[i - 1] == DOT {
                v[i - 1] = DOS_DOT;
            }
        }
    }
    if ends_in_dot && v.last() == Some(&STAR) {
        *v.last_mut().unwrap() = DOS_STAR;
    }
    v
}

/// The folder and the pattern of a search. A last part of only dots and
/// spaces (or none) is resolved first, as the whole path is on Windows: `.`
/// and `d\.` are the folder's own name in its parent. A path that then still
/// ends in a separator names no file, so the pattern is empty; Windows
/// refuses it at once (ERROR_INVALID_PARAMETER) when it was relative and
/// leads below the current directory.
fn split(spec: &[u16]) -> Result<(Vec<u16>, Vec<u16>), ()> {
    const BS: u16 = b'\\' as u16;
    let sep = |c: u16| c == BS || c == u16::from(b'/');
    let at = spec.iter().rposition(|&c| sep(c) || c == u16::from(b':')).map_or(0, |i| i + 1);
    let last = &spec[at..];
    if last.iter().any(|&c| c != u16::from(b'.') && c != u16::from(b' ')) {
        let dir = if at == 0 { Vec::from([u16::from(b'.')]) } else { spec[..at].to_vec() };
        return Ok((dir, nt_pattern(last)));
    }
    let full = crate::path::full_path(spec).map_err(path_error)?;
    let name = full.iter().rposition(|&c| c == BS).map_or(0, |i| i + 1);
    let relative = !sep(spec[0]) && spec.get(1) != Some(&u16::from(b':'));
    let cwd = crate::path::current_dir();
    let below = full.len() > cwd.len() && full.iter().zip(&cwd).all(|(&a, &b)| upper(a) == upper(b));
    if name == full.len() && relative && below {
        SetLastError(ERROR_INVALID_PARAMETER);
        return Err(());
    }
    Ok((full[..name].to_vec(), full[name..].to_vec()))
}

/// Starts a search for `spec` (a directory and a pattern with * and ?).
fn find_first(spec: &[u16]) -> Result<(Box<Search>, (u32, [u64; 3], u64, Vec<u16>)), ()> {
    if crate::path::is_blank(spec) {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return Err(());
    }
    let (dir, pattern) = split(spec)?;
    // FILE_LIST_DIRECTORY | SYNCHRONIZE; share all; FILE_OPEN; a directory.
    let dir_handle = match open(&dir, 0x1 | SYNCHRONIZE, 0x7, 1, 0x20 | 0x1 | 0x4000, 0, false) {
        Ok((h, _)) => h,
        Err(-1) => return Err(()),
        Err(s) => {
            // A folder that is missing, or a file, is not a missing file.
            SetLastError(match crate::error::from_status(s) {
                ERROR_FILE_NOT_FOUND => ERROR_PATH_NOT_FOUND,
                ERROR_INVALID_NAME if trailing_error(&dir, 3) == Some(ERROR_DIRECTORY) => ERROR_DIRECTORY,
                e => e,
            });
            return Err(());
        }
    };
    if pattern.is_empty() {
        CloseHandle(dir_handle);
        SetLastError(ERROR_FILE_NOT_FOUND);
        return Err(());
    }
    let mut s = Box::new(Search { dir: dir_handle, pattern, buf: alloc::vec![0u8; 16 * 1024], next: None, first: true });
    match next_entry(&mut s) {
        Ok(Some(e)) => Ok((s, e)),
        Ok(None) => {
            CloseHandle(s.dir);
            SetLastError(ERROR_FILE_NOT_FOUND);
            Err(())
        }
        Err(st) => {
            CloseHandle(s.dir);
            fail(st);
            Err(())
        }
    }
}

/// The last name of `path`, a file that is there, as it is stored.
pub(crate) fn stored_name(path: &[u16]) -> Option<Vec<u16>> {
    let error = GetLastError();
    let found = find_first(path);
    SetLastError(error);
    let (search, (_, _, _, name)) = found.ok()?;
    CloseHandle(search.dir);
    Some(name)
}

/// The error for a FindFirstFileEx that asks for what does not exist: a
/// level above FindExInfoBasic, a search only for devices, an unknown flag.
/// The other flags and FindExSearchLimitToDirectories are hints.
fn refused(level: u32, op: u32, flags: u32) -> Option<u32> {
    match (level, op) {
        (0 | 1, 0 | 1) if flags & !7 == 0 => None,
        (0 | 1, 2) => Some(ERROR_NOT_SUPPORTED),
        _ => Some(ERROR_INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExW(name: *const u16, level: u32, data: *mut FindDataW, op: u32, _filter: usize, flags: u32) -> usize {
    if let Some(e) = refused(level, op, flags) {
        SetLastError(e);
        return INVALID_HANDLE_VALUE;
    }
    match find_first(wide_z(name)) {
        Ok((s, e)) => {
            fill_w(data, e);
            Box::into_raw(s) as usize
        }
        Err(()) => INVALID_HANDLE_VALUE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileW(name: *const u16, data: *mut FindDataW) -> usize {
    // SAFETY: forwarded.
    unsafe { FindFirstFileExW(name, 0, data, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileW(h: usize, data: *mut FindDataW) -> i32 {
    if h == 0 || h == INVALID_HANDLE_VALUE {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    // SAFETY: a search handle from FindFirstFile.
    let s = unsafe { &mut *(h as *mut Search) };
    match next_entry(s) {
        Ok(Some(e)) => {
            fill_w(data, e);
            1
        }
        Ok(None) => {
            SetLastError(ERROR_NO_MORE_FILES);
            0
        }
        Err(st) => fail(st),
    }
}

fn fill_a(d: *mut FindDataA, w: &FindDataW) {
    let n = w.name.iter().position(|&c| c == 0).unwrap_or(260);
    let a = crate::nls::to_ansi(&w.name[..n]);
    let mut name = [0u8; 260];
    let k = a.len().min(259);
    name[..k].copy_from_slice(&a[..k]);
    // SAFETY: the caller's WIN32_FIND_DATAA.
    unsafe {
        d.write(FindDataA {
            attributes: w.attributes,
            creation: w.creation,
            access: w.access,
            write: w.write,
            size_high: w.size_high,
            size_low: w.size_low,
            reserved0: 0,
            reserved1: 0,
            name,
            alternate: [0; 14],
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileA(name: *const u8, data: *mut FindDataA) -> usize {
    // SAFETY: forwarded.
    unsafe { FindFirstFileExA(name, 0, data, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExA(name: *const u8, level: u32, data: *mut FindDataA, op: u32, filter: usize, flags: u32) -> usize {
    let w = ansi_arg(name);
    let mut fd = core::mem::MaybeUninit::<FindDataW>::uninit();
    // SAFETY: forwarded into our own buffer.
    let h = unsafe { FindFirstFileExW(w.as_ptr(), level, fd.as_mut_ptr(), op, filter, flags) };
    if h != INVALID_HANDLE_VALUE {
        // SAFETY: filled by the call.
        fill_a(data, unsafe { fd.assume_init_ref() });
    }
    h
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileA(h: usize, data: *mut FindDataA) -> i32 {
    let mut fd = core::mem::MaybeUninit::<FindDataW>::uninit();
    // SAFETY: forwarded into our own buffer.
    let r = unsafe { FindNextFileW(h, fd.as_mut_ptr()) };
    if r != 0 {
        // SAFETY: filled by the call.
        fill_a(data, unsafe { fd.assume_init_ref() });
    }
    r
}

#[unsafe(no_mangle)]
pub extern "system" fn FindClose(h: usize) -> i32 {
    if h == 0 || h == INVALID_HANDLE_VALUE {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    // SAFETY: a search handle from FindFirstFile, given back once.
    let s = unsafe { Box::from_raw(h as *mut Search) };
    CloseHandle(s.dir);
    1
}
