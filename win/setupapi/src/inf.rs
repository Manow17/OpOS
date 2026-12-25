//! Open INF files, and their lines one after the other.

use crate::parse::{self, Inf, Line};
use crate::sys::{self, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE, Table, or, status, tell};
use alloc::vec::Vec;
use opos_shelltext::{Lock, Unit, same, utf16};

const ERROR_WRONG_INF_STYLE: u32 = 0xE000_0100;
const ERROR_SECTION_NOT_FOUND: u32 = 0xE000_0101;
const ERROR_LINE_NOT_FOUND: u32 = 0xE000_0102;
const ERROR_CLASS_MISMATCH: u32 = 0xE000_0201;

/// INFCONTEXT: a line of an open file.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    inf: usize,
    /// The file within the set of appended ones: the same here.
    current: usize,
    section: u32,
    line: u32,
}

static FILES: Lock<Table<Inf>> = Lock::new(Table::new(0x01F_0010));

/// Looks at the line a place stands for.
///
/// # Safety
/// `place` is null or readable.
pub unsafe fn at<T>(place: *const Place, f: impl FnOnce(&Line) -> Result<T, u32>) -> Result<T, u32> {
    // SAFETY: the caller's word.
    let place = unsafe { place.as_ref() }.ok_or(ERROR_INVALID_PARAMETER)?;
    let files = FILES.lock();
    let section = files.get(place.inf)?.sections.get(place.section as usize);
    f(section.and_then(|s| s.lines.get(place.line as usize)).ok_or(ERROR_LINE_NOT_FOUND)?)
}

/// The text of a file; without a directory it is one of Windows's own.
fn read(path: &[u16]) -> Result<Vec<u8>, u32> {
    if path.is_empty() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if path.iter().any(|&c| [b'\\', b'/', b':'].map(u16::from).contains(&c)) {
        return sys::file(path);
    }
    let in_directory = |name: &str| sys::file(&[sys::windows().as_slice(), &utf16(name), path].concat());
    in_directory("\\INF\\").or_else(|_| in_directory("\\System32\\"))
}

/// Whether the file is of a style and a class the caller takes.
fn check(inf: &Inf, class: &[u16], style: u32) -> Result<(), u32> {
    const OLD: u32 = 1;
    const WIN4: u32 = 2;
    const SIGNATURES: [&str; 3] = ["$Windows NT$", "$Chicago$", "$Windows 95$"];
    let signature = inf.value("Version", "Signature").unwrap_or_default();
    let own = if SIGNATURES.iter().any(|s| same(&utf16(s), signature)) { WIN4 } else { OLD };
    if style & own == 0 {
        return Err(ERROR_WRONG_INF_STYLE);
    }
    if !class.is_empty() && !inf.value("Version", "Class").is_some_and(|own| same(own, class)) {
        return Err(ERROR_CLASS_MISMATCH);
    }
    Ok(())
}

/// Opens a file; an error in its text also has a line.
///
/// # Safety
/// The strings are null or NUL-terminated; `error_line` is null or writable.
unsafe fn open<T: Unit>(path: *const T, class: *const T, style: u32, error_line: *mut u32) -> usize {
    // SAFETY: the caller's word.
    let (path, class) = unsafe { (T::read(path), T::read(class)) };
    let inf = read(&path).map_err(|e| (e, 0)).and_then(|bytes| parse::parse(&bytes));
    let inf = inf.and_then(|inf| check(&inf, &class, style).map(|()| inf).map_err(|e| (e, 0)));
    // SAFETY: the caller's word.
    unsafe { tell(error_line, inf.as_ref().map_or_else(|e| e.1, |_| 0)) };
    or(inf.map(|inf| FILES.lock().add(inf)).map_err(|e| e.0), INVALID_HANDLE_VALUE)
}

/// # Safety
/// The strings are null or NUL-terminated; `error_line` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupOpenInfFileA(path: *const u8, class: *const u8, style: u32, error_line: *mut u32) -> usize {
    // SAFETY: the caller's word.
    unsafe { open(path, class, style, error_line) }
}

/// # Safety
/// As [`SetupOpenInfFileA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupOpenInfFileW(path: *const u16, class: *const u16, style: u32, error_line: *mut u32) -> usize {
    // SAFETY: the caller's word.
    unsafe { open(path, class, style, error_line) }
}

/// What is no open file is left alone.
#[unsafe(no_mangle)]
pub extern "system" fn SetupCloseInfFile(inf: usize) {
    _ = FILES.lock().remove(inf);
}

/// Where a section's line is: the first with a key, or line `from`.
fn place(inf: usize, section: &[u16], key: Option<&[u16]>, from: usize) -> Result<Place, u32> {
    let files = FILES.lock();
    let file = files.get(inf)?;
    let section = file.section(section).ok_or(ERROR_LINE_NOT_FOUND)?;
    let line = file.line(section, key, from).ok_or(ERROR_LINE_NOT_FOUND)?;
    Ok(Place { inf, current: inf, section: section as u32, line: line as u32 })
}

/// Finds a line by its section's name.
///
/// # Safety
/// The strings are null or NUL-terminated.
pub unsafe fn find<T: Unit>(inf: usize, section: *const T, key: *const T, from: usize) -> Result<Place, u32> {
    if section.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's word.
    let (section, name) = unsafe { (T::read(section), T::read(key)) };
    place(inf, &section, (!key.is_null()).then_some(&name), from)
}

/// Writes a place out.
///
/// # Safety
/// `to` is null or writable.
unsafe fn give(place: Result<Place, u32>, to: *mut Place) -> i32 {
    status(place.and_then(|place| {
        if to.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe { to.write(place) };
        Ok(())
    }))
}

/// The section's first line, or its first with a key.
///
/// # Safety
/// The strings are null or NUL-terminated; `to` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupFindFirstLineA(inf: usize, section: *const u8, key: *const u8, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(find(inf, section, key, 0), to) }
}

/// # Safety
/// As [`SetupFindFirstLineA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupFindFirstLineW(inf: usize, section: *const u16, key: *const u16, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(find(inf, section, key, 0), to) }
}

/// # Safety
/// `section` is null or NUL-terminated; `to` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineByIndexA(inf: usize, section: *const u8, index: u32, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(find(inf, section, core::ptr::null(), index as usize), to) }
}

/// # Safety
/// As [`SetupGetLineByIndexA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineByIndexW(inf: usize, section: *const u16, index: u32, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(find(inf, section, core::ptr::null(), index as usize), to) }
}

/// The next line of the section, with a key if one is given.
///
/// # Safety
/// `from` is null or readable; `key` is null or NUL-terminated.
unsafe fn next<T: Unit>(from: *const Place, key: *const T) -> Result<Place, u32> {
    // SAFETY: the caller's word.
    let (from, name) = unsafe { (from.as_ref().ok_or(ERROR_INVALID_PARAMETER)?, T::read(key)) };
    let files = FILES.lock();
    let key = (!key.is_null()).then_some(name.as_slice());
    let line = files.get(from.inf)?.line(from.section as usize, key, from.line as usize + 1);
    Ok(Place { line: line.ok_or(ERROR_LINE_NOT_FOUND)? as u32, ..*from })
}

/// # Safety
/// `from` is null or readable; `to` is null or writable, and may be `from`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupFindNextLine(from: *const Place, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(next::<u16>(from, core::ptr::null()), to) }
}

/// # Safety
/// As [`SetupFindNextLine`]; `key` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupFindNextMatchLineA(from: *const Place, key: *const u8, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(next(from, key), to) }
}

/// # Safety
/// As [`SetupFindNextLine`]; `key` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupFindNextMatchLineW(from: *const Place, key: *const u16, to: *mut Place) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(next(from, key), to) }
}

/// How many lines a section has, -1 if it is not there.
fn count(inf: usize, section: &[u16]) -> i32 {
    let files = FILES.lock();
    let lines = files.get(inf).and_then(|file| {
        let section = file.section(section).ok_or(ERROR_SECTION_NOT_FOUND)?;
        i32::try_from(file.sections[section].lines.len()).map_err(|_| ERROR_INVALID_DATA)
    });
    or(lines, -1)
}

/// # Safety
/// `section` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineCountA(inf: usize, section: *const u8) -> i32 {
    // SAFETY: the caller's word.
    count(inf, &unsafe { Unit::read(section) })
}

/// # Safety
/// `section` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineCountW(inf: usize, section: *const u16) -> i32 {
    // SAFETY: the caller's word.
    count(inf, &unsafe { Unit::read(section) })
}
