//! INI files: GetPrivateProfileString and its kin ([`crate::inifile`] reads
//! and changes the text).
//!
//! Measured on Windows 11 (k32ini.c): a file name without a folder is one in
//! the Windows folder. What is found sets the last error to 0; what is not
//! gives the default (without the blanks at its end) and
//! ERROR_FILE_NOT_FOUND. What does not fit is cut, with ERROR_MORE_DATA; a
//! list (of sections or entries) ends in two NULs even then.

use crate::error::{GetLastError, SetLastError};
use crate::file::{self, ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE, ansi_arg, wide_z};
use crate::inifile::{Ini, trim};
use crate::nls::to_ansi;
use alloc::vec::Vec;

const ERROR_MORE_DATA: u32 = 234;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ_WRITE: u32 = 0x3;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
/// The file programs mean that name none.
const WIN_INI: &str = "win.ini";

struct File(usize);

impl Drop for File {
    fn drop(&mut self) {
        file::CloseHandle(self.0);
    }
}

impl File {
    /// Opens the INI file `name`; None with the last error set.
    fn open(name: &[u16], access: u32, disposition: u32) -> Option<File> {
        let mut path: Vec<u16> = Vec::new();
        if !name.iter().any(|&c| [b'\\', b'/', b':'].map(u16::from).contains(&c)) {
            path.extend(crate::dllpath::WINDOWS_DIR.encode_utf16());
            path.push(u16::from(b'\\'));
        }
        if name.is_empty() {
            path.extend(WIN_INI.encode_utf16());
        }
        path.extend_from_slice(name);
        path.push(0);
        // SAFETY: a NUL-terminated name; no security attributes.
        let h = unsafe { file::CreateFileW(path.as_ptr(), access, FILE_SHARE_READ_WRITE, core::ptr::null(), disposition, 0, 0) };
        (h != INVALID_HANDLE_VALUE).then_some(File(h))
    }

    fn read(&self) -> Option<Ini> {
        let mut size = 0i64;
        // SAFETY: a valid out pointer.
        if unsafe { file::GetFileSizeEx(self.0, &mut size) } == 0 {
            return None;
        }
        let mut bytes = alloc::vec![0u8; usize::try_from(size).ok()?];
        let mut n = 0u32;
        // SAFETY: a buffer of that length.
        if !bytes.is_empty() && unsafe { crate::io::ReadFile(self.0, bytes.as_mut_ptr(), bytes.len() as u32, &mut n, core::ptr::null_mut()) } == 0 {
            return None;
        }
        Some(Ini::from_bytes(&bytes[..n as usize]))
    }

    fn write(&self, ini: &Ini) -> bool {
        let bytes = ini.to_bytes();
        let mut n = 0u32;
        // SAFETY: plain calls with valid buffers.
        unsafe {
            file::SetFilePointerEx(self.0, 0, core::ptr::null_mut(), 0) != 0
                && crate::io::WriteFile(self.0, bytes.as_ptr(), bytes.len() as u32, &mut n, core::ptr::null_mut()) != 0
                && file::SetEndOfFile(self.0) != 0
        }
    }
}

fn read(name: &[u16]) -> Option<Ini> {
    File::open(name, GENERIC_READ, OPEN_EXISTING)?.read()
}

/// Reads the file, lets `f` change it and writes it back.
fn change(name: &[u16], f: impl FnOnce(&mut Ini)) -> i32 {
    let saved = GetLastError();
    let Some(file) = File::open(name, GENERIC_READ | GENERIC_WRITE, OPEN_ALWAYS) else { return 0 };
    let Some(mut ini) = file.read() else { return 0 };
    f(&mut ini);
    ini.end_last_line();
    if !file.write(&ini) {
        return 0;
    }
    SetLastError(saved);
    1
}

/// What a question is answered with.
enum Answer {
    Text(Vec<u16>),
    List(Vec<Vec<u16>>),
}

/// Copies the answer in `narrow`'s units; how many, without the last NUL.
/// What was found must leave a unit of the buffer free, or it is
/// ERROR_MORE_DATA, though a text may be there whole; what was not found keeps
/// its error.
///
/// # Safety
/// `buf` has `size` units.
unsafe fn give<T: Copy + Default>(answer: &Answer, narrow: impl Fn(&[u16]) -> Vec<T>, buf: *mut T, size: u32) -> u32 {
    let (units, nuls) = match answer {
        Answer::Text(s) => (narrow(s), 1),
        Answer::List(l) => (l.iter().flat_map(|s| narrow(s).into_iter().chain([T::default()])).collect(), 2),
    };
    let size = if buf.is_null() { 0 } else { size as usize };
    if size < units.len() + 2 && GetLastError() == 0 {
        SetLastError(ERROR_MORE_DATA);
    }
    if size == 0 {
        return 0;
    }
    let n = units.len().min(size.saturating_sub(nuls));
    // A list that is there whole has the NUL of its last string already.
    let end = if n == units.len() { n + 1 } else { n + nuls };
    // SAFETY: `n` and the NULs after it are within `size`.
    unsafe {
        core::ptr::copy_nonoverlapping(units.as_ptr(), buf, n);
        for i in n..size.min(end) {
            buf.add(i).write(T::default());
        }
    }
    n as u32
}

/// The answer for a name that is null: the list of what there is.
fn look_up(section: Option<&[u16]>, key: Option<&[u16]>, default: &[u16], name: &[u16]) -> Answer {
    let found = read(name).and_then(|ini| {
        let answer = match (section, key) {
            (None, _) => Some(Answer::List(ini.sections())),
            (Some(s), None) => ini.keys(s).map(Answer::List),
            (Some(s), Some(k)) => ini.value(s, k).map(Answer::Text),
        };
        SetLastError(if answer.is_some() { 0 } else { ERROR_FILE_NOT_FOUND });
        answer
    });
    found.unwrap_or_else(|| {
        let end = default.iter().rposition(|&c| c != u16::from(b' ')).map_or(0, |i| i + 1);
        Answer::Text(default[..end].to_vec())
    })
}

fn wide(p: *const u16) -> Option<&'static [u16]> {
    (!p.is_null()).then(|| wide_z(p))
}

/// An ANSI argument; None if it is null.
fn narrow(p: *const u8) -> Option<Vec<u16>> {
    (!p.is_null()).then(|| {
        let mut s = ansi_arg(p);
        s.pop();
        s
    })
}

/// The number a value begins with, decimal or `0x`, wrapping at 32 bits.
fn number(s: &[u16]) -> u32 {
    let s = trim(s);
    let (negative, s) = match s {
        [0x2D, rest @ ..] => (true, rest),
        [0x2B, rest @ ..] => (false, rest),
        _ => (false, s),
    };
    let (radix, s) = match s {
        [0x30, 0x58 | 0x78, rest @ ..] => (16, rest),
        _ => (10, s),
    };
    let digits = s.iter().map_while(|&c| char::from_u32(u32::from(c))?.to_digit(radix));
    let n = digits.fold(0u32, |n, d| n.wrapping_mul(radix).wrapping_add(d));
    if negative { n.wrapping_neg() } else { n }
}

fn int(section: Option<&[u16]>, key: Option<&[u16]>, default: i32, name: &[u16]) -> u32 {
    match look_up(Some(section.unwrap_or_default()), Some(key.unwrap_or_default()), &[], name) {
        Answer::Text(v) if !v.is_empty() => number(&v),
        _ => default as u32,
    }
}

fn write_string(section: Option<&[u16]>, key: Option<&[u16]>, value: Option<&[u16]>, name: &[u16]) -> i32 {
    // All NULL only asks to write what is kept back: nothing is.
    let Some(section) = section else {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    change(name, |ini| match key {
        Some(key) => ini.set(section, key, value),
        None => ini.set_section(section, None),
    })
}

/// # Safety
/// The strings are null or NUL-terminated; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileStringW(section: *const u16, key: *const u16, default: *const u16, buf: *mut u16, size: u32, name: *const u16) -> u32 {
    let answer = look_up(wide(section), wide(key), wide_z(default), wide_z(name));
    // SAFETY: the caller's contract.
    unsafe { give(&answer, <[u16]>::to_vec, buf, size) }
}

/// # Safety
/// As [`GetPrivateProfileStringW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileStringA(section: *const u8, key: *const u8, default: *const u8, buf: *mut u8, size: u32, name: *const u8) -> u32 {
    let answer = look_up(narrow(section).as_deref(), narrow(key).as_deref(), &narrow(default).unwrap_or_default(), &narrow(name).unwrap_or_default());
    // SAFETY: the caller's contract.
    unsafe { give(&answer, to_ansi, buf, size) }
}

/// # Safety
/// The strings are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileIntW(section: *const u16, key: *const u16, default: i32, name: *const u16) -> u32 {
    int(wide(section), wide(key), default, wide_z(name))
}

/// # Safety
/// The strings are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileIntA(section: *const u8, key: *const u8, default: i32, name: *const u8) -> u32 {
    int(narrow(section).as_deref(), narrow(key).as_deref(), default, &narrow(name).unwrap_or_default())
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileStringW(section: *const u16, key: *const u16, value: *const u16, name: *const u16) -> i32 {
    write_string(wide(section), wide(key), wide(value), wide_z(name))
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileStringA(section: *const u8, key: *const u8, value: *const u8, name: *const u8) -> i32 {
    write_string(narrow(section).as_deref(), narrow(key).as_deref(), narrow(value).as_deref(), &narrow(name).unwrap_or_default())
}

/// The section's lines (`name=value`), as a list.
fn section(section: &[u16], name: &[u16]) -> Answer {
    let lines = read(name).and_then(|ini| {
        let lines = ini.section_lines(section);
        SetLastError(if lines.is_some() { 0 } else { ERROR_FILE_NOT_FOUND });
        lines
    });
    Answer::List(lines.unwrap_or_default())
}

/// # Safety
/// The strings are NUL-terminated; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionW(name: *const u16, buf: *mut u16, size: u32, file: *const u16) -> u32 {
    let answer = section(wide_z(name), wide_z(file));
    // SAFETY: the caller's contract.
    unsafe { give(&answer, <[u16]>::to_vec, buf, size) }
}

/// # Safety
/// The strings are NUL-terminated; `buf` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionA(name: *const u8, buf: *mut u8, size: u32, file: *const u8) -> u32 {
    let answer = section(&narrow(name).unwrap_or_default(), &narrow(file).unwrap_or_default());
    // SAFETY: the caller's contract.
    unsafe { give(&answer, to_ansi, buf, size) }
}

/// # Safety
/// `file` is null or NUL-terminated; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionNamesW(buf: *mut u16, size: u32, file: *const u16) -> u32 {
    let answer = look_up(None, None, &[], wide_z(file));
    // SAFETY: the caller's contract.
    unsafe { give(&answer, <[u16]>::to_vec, buf, size) }
}

/// # Safety
/// `file` is null or NUL-terminated; `buf` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionNamesA(buf: *mut u8, size: u32, file: *const u8) -> u32 {
    let answer = look_up(None, None, &[], &narrow(file).unwrap_or_default());
    // SAFETY: the caller's contract.
    unsafe { give(&answer, to_ansi, buf, size) }
}

/// The strings of a list that ends in an empty one: `next` gives the string
/// at a place, and the place after its NUL.
fn list<P: Copy>(start: P, next: impl Fn(P) -> (Vec<u16>, P)) -> Vec<Vec<u16>> {
    let mut lines = Vec::new();
    let mut at = start;
    loop {
        let (s, after) = next(at);
        if s.is_empty() {
            return lines;
        }
        lines.push(s);
        at = after;
    }
}

/// # Safety
/// The strings are NUL-terminated; `lines` is null or ends in two NULs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileSectionW(name: *const u16, lines: *const u16, file: *const u16) -> i32 {
    let new = (!lines.is_null()).then(|| {
        list(lines, |p| {
            let s = wide_z(p).to_vec();
            let n = s.len() + 1;
            (s, p.wrapping_add(n))
        })
    });
    change(wide_z(file), |ini| ini.set_section(wide_z(name), new.as_deref()))
}

/// # Safety
/// The strings are NUL-terminated; `lines` is null or ends in two NULs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileSectionA(name: *const u8, lines: *const u8, file: *const u8) -> i32 {
    let new = (!lines.is_null()).then(|| {
        list(lines, |p| {
            // SAFETY: the caller's NUL-terminated string.
            let n = unsafe { crate::nls::lstrlenA(p) } as usize + 1;
            (narrow(p).unwrap_or_default(), p.wrapping_add(n))
        })
    });
    change(&narrow(file).unwrap_or_default(), |ini| ini.set_section(&narrow(name).unwrap_or_default(), new.as_deref()))
}

// ----------------------------------------------------------- win.ini ----

/// No name: [`File::open`] takes [`WIN_INI`].
const NONE_W: *const u16 = &0;
const NONE_A: *const u8 = &0;

/// # Safety
/// As [`GetPrivateProfileStringW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileStringW(section: *const u16, key: *const u16, default: *const u16, buf: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileStringW(section, key, default, buf, size, NONE_W) }
}

/// # Safety
/// As [`GetPrivateProfileStringW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileStringA(section: *const u8, key: *const u8, default: *const u8, buf: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileStringA(section, key, default, buf, size, NONE_A) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileIntW(section: *const u16, key: *const u16, default: i32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileIntW(section, key, default, NONE_W) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileIntA(section: *const u8, key: *const u8, default: i32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileIntA(section, key, default, NONE_A) }
}

/// # Safety
/// `name` ends with a NUL; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileSectionW(name: *const u16, buf: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileSectionW(name, buf, size, NONE_W) }
}

/// # Safety
/// `name` ends with a NUL; `buf` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileSectionA(name: *const u8, buf: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetPrivateProfileSectionA(name, buf, size, NONE_A) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteProfileStringW(section: *const u16, key: *const u16, value: *const u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { WritePrivateProfileStringW(section, key, value, NONE_W) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteProfileStringA(section: *const u8, key: *const u8, value: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { WritePrivateProfileStringA(section, key, value, NONE_A) }
}
