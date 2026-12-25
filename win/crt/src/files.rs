//! Files and folders by name: `_stat64`, `_access`, `_chmod`, `_mkdir`,
//! `remove`, `rename` ... and `_fstat64` by descriptor.
//!
//! Measured on Windows:
//! * A failing `_stat` is ENOENT whatever the reason, and clears the
//!   structure in the UCRT while msvcrt.dll leaves it as it is. `c:` alone
//!   is not found. msvcrt.dll does not find a name with a wildcard or a
//!   separator at its end (but for a root).
//! * The device number is the drive's (A: is 0), or the descriptor for a
//!   pipe or a device. The execute bit follows the extension, so `_fstat`
//!   never gives it to a file.
//! * A size that does not fit the structure is EOVERFLOW in the UCRT and
//!   loses its upper half in msvcrt.dll; a time that does
//!   not fit is -1 with EINVAL in errno, and the call succeeds.
//! * Only `_stat`, `_access`, `_chmod` and `_chdir` (paths.rs) take a null
//!   name for an invalid parameter, the others for an empty name.
//!
//! A folder's size is 0 here (on NTFS it is that of its index, or 0).

use crate::misc::invalid;
use crate::state::{self, EACCES, EBADF, EINVAL, ENOENT};
use crate::text::{Text, full_path, required, trimmed};
use crate::{lowio, sys};
use alloc::vec::Vec;

const EOVERFLOW: i32 = 132;

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

const S_IFIFO: u16 = 0o010_000;
const S_IFCHR: u16 = 0o020_000;
const S_IFDIR: u16 = 0o040_000;
const S_IFREG: u16 = 0o100_000;

/// 0, or -1 with errno from the last error.
fn done(ok: i32) -> i32 {
    if ok == 0 {
        state::set_last_error();
        return -1;
    }
    0
}

// ------------------------------------------------------------- _stat ----

/// The four layouts of `struct _stat`: sizes and times of 32 or 64 bits.
#[repr(C)]
pub struct Stat<S, T> {
    pub dev: u32,
    pub ino: u16,
    pub mode: u16,
    pub nlink: i16,
    pub uid: i16,
    pub gid: i16,
    pub rdev: u32,
    pub size: S,
    pub atime: T,
    pub mtime: T,
    pub ctime: T,
}

/// A size or time field.
pub trait Field: Copy {
    /// The last time it holds: for 64 bits the runtimes' own limit, the end
    /// of the year 3000.
    const LAST: i64;
    /// None if `v` does not fit.
    fn new(v: i64) -> Option<Self>;
}

impl Field for i32 {
    const LAST: i64 = i32::MAX as i64;
    fn new(v: i64) -> Option<i32> {
        i32::try_from(v).ok().or((!state::ucrt()).then_some(v as i32))
    }
}

impl Field for i64 {
    const LAST: i64 = 32_535_215_999;
    fn new(v: i64) -> Option<i64> {
        Some(v)
    }
}

/// What is known of a file.
#[derive(Default)]
struct Found {
    dev: u32,
    mode: u16,
    size: i64,
    /// Accessed, written, created, as FILETIMEs (0: not known).
    times: [i64; 3],
}

/// FILE_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub struct BasicInformation {
    pub created: i64,
    pub accessed: i64,
    pub written: i64,
    pub changed: i64,
    pub attributes: u32,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationFile(h: usize, status: *mut [usize; 2], info: *mut BasicInformation, size: u32, class: u32) -> i32;
}

/// What an open handle tells; None if it is no file, pipe or device.
fn describe(h: usize) -> Option<Found> {
    const FILE_BASIC_INFORMATION: u32 = 4;
    // SAFETY: plain call.
    match unsafe { sys::GetFileType(h) } {
        sys::FILE_TYPE_CHAR => Some(Found { mode: S_IFCHR, ..Found::default() }),
        sys::FILE_TYPE_PIPE => {
            let mut waiting = 0u32;
            // SAFETY: our variable; no data is asked for.
            unsafe { sys::PeekNamedPipe(h, core::ptr::null_mut(), 0, core::ptr::null_mut(), &mut waiting, core::ptr::null_mut()) };
            Some(Found { mode: S_IFIFO, size: waiting.into(), ..Found::default() })
        }
        sys::FILE_TYPE_DISK => {
            let mut info = BasicInformation::default();
            // SAFETY: our structures of the sizes given.
            if unsafe { NtQueryInformationFile(h, &mut [0; 2], &mut info, size_of::<BasicInformation>() as u32, FILE_BASIC_INFORMATION) } < 0 {
                return None;
            }
            let mut mode = if info.attributes & FILE_ATTRIBUTE_READONLY != 0 { 0o444 } else { 0o666 };
            let mut size = 0;
            if info.attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                mode |= S_IFDIR | 0o111;
            } else {
                mode |= S_IFREG;
                // SAFETY: our variable.
                unsafe { sys::GetFileSizeEx(h, &mut size) };
            }
            Some(Found { dev: 0, mode, size, times: [info.accessed, info.written, info.created] })
        }
        _ => None,
    }
}

/// The drive's number in a full path (`C:\...` or `\\?\C:\...`).
fn drive_number(full: &[u16]) -> u32 {
    let at = if full.starts_with(&[0x5C, 0x5C, 0x3F, 0x5C]) { 4 } else { 0 };
    match full.get(at..at + 2) {
        Some(&[letter, 0x3A]) => (u32::from(letter) | 0x20).wrapping_sub(0x61),
        _ => u32::MAX,
    }
}

fn is_program(name: &[u16]) -> bool {
    let ext = opos_rtl::path::split(name).ext;
    [".exe", ".cmd", ".bat", ".com"].iter().any(|e| ext.len() == 4 && ext.iter().zip(e.bytes()).all(|(&c, b)| c | 0x20 == u16::from(b) | 0x20))
}

/// msvcrt.dll looks for the name as for a pattern: see the module comment.
fn hidden_from_msvcrt(name: &[u16], full: &[u16]) -> bool {
    let wildcard = name.iter().any(|&c| c == u16::from(b'*') || c == u16::from(b'?'));
    let separator = matches!(name.last(), Some(0x5C | 0x2F));
    wildcard || (separator && full.len() > 3)
}

/// A file by its name (with its terminator).
fn find(name: &[u16]) -> Option<Found> {
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let text = trimmed(name);
    let full = full_path(name)?;
    if (text.len() == 2 && text[1] == u16::from(b':')) || (!state::ucrt() && hidden_from_msvcrt(text, &full)) {
        return None;
    }
    // SAFETY: a NUL-terminated name.
    let h = unsafe { sys::CreateFileW(name.as_ptr(), FILE_READ_ATTRIBUTES, FILE_SHARE_ALL, core::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, 0) };
    if h == sys::INVALID_HANDLE_VALUE {
        return None;
    }
    let found = describe(h);
    // SAFETY: our handle.
    unsafe { sys::CloseHandle(h) };
    let mut found = found?;
    found.dev = if found.mode == S_IFCHR { u32::MAX } else { drive_number(&full) };
    if found.mode & S_IFREG != 0 && is_program(text) {
        found.mode |= 0o111;
    }
    Some(found)
}

/// A FILETIME as a time of the structure.
fn time<T: Field>(filetime: i64) -> Option<T> {
    /// FILETIMEs count 100 ns from 1601.
    const UNIX_EPOCH: i64 = 116_444_736_000_000_000;
    let seconds = (filetime - UNIX_EPOCH).div_euclid(10_000_000);
    if filetime == 0 {
        return T::new(0);
    }
    if !(0..=T::LAST).contains(&seconds) {
        state::set_errno(EINVAL);
        return T::new(-1);
    }
    T::new(seconds)
}

fn fill<S: Field, T: Field>(found: &Found) -> Result<Stat<S, T>, i32> {
    let [accessed, written, created] = found.times;
    let make = || {
        Some(Stat {
            dev: found.dev,
            ino: 0,
            mode: found.mode,
            nlink: 1,
            uid: 0,
            gid: 0,
            rdev: found.dev,
            size: S::new(found.size)?,
            atime: time(if accessed == 0 { written } else { accessed })?,
            mtime: time(written)?,
            ctime: time(created)?,
        })
    };
    make().ok_or(EOVERFLOW)
}

/// Stores the answer, or clears the structure (the UCRT) and sets errno.
///
/// # Safety
/// `out` is writable.
unsafe fn store<S: Field, T: Field>(found: Result<Found, i32>, out: *mut Stat<S, T>) -> i32 {
    match found.and_then(|f| fill(&f)) {
        Ok(stat) => {
            // SAFETY: the caller's structure.
            unsafe { *out = stat };
            0
        }
        Err(e) => {
            if state::ucrt() {
                // SAFETY: as above; every field is a number.
                unsafe { out.write_bytes(0, 1) };
            }
            state::set_errno(e);
            -1
        }
    }
}

/// `_stat`.
///
/// # Safety
/// `name` is null or a string, `out` null or writable.
unsafe fn stat<C: Text, S: Field, T: Field>(name: *const C, out: *mut Stat<S, T>) -> i32 {
    if name.is_null() || out.is_null() {
        invalid(EINVAL);
        return -1;
    }
    // SAFETY: the caller's string and structure.
    unsafe { store(find(&C::to_wide(name)).ok_or(ENOENT), out) }
}

/// `_fstat`.
///
/// # Safety
/// `out` is null or writable.
unsafe fn fstat<S: Field, T: Field>(fd: i32, out: *mut Stat<S, T>) -> i32 {
    if out.is_null() {
        invalid(EINVAL);
        return -1;
    }
    let found = lowio::handle(fd).map_err(invalid).and_then(|h| {
        let mut found = describe(h).ok_or(EBADF)?;
        if found.mode & S_IFREG == 0 {
            found.dev = fd as u32;
        }
        Ok(found)
    });
    // SAFETY: the caller's structure.
    unsafe { store(found, out) }
}

macro_rules! stats {
    ($($name:ident, $wname:ident, $fname:ident: $size:ty, $time:ty;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(name: *const u8, out: *mut Stat<$size, $time>) -> i32 {
            // SAFETY: the caller's string and structure.
            unsafe { stat(name, out) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $wname(name: *const u16, out: *mut Stat<$size, $time>) -> i32 {
            // SAFETY: the caller's string and structure.
            unsafe { stat(name, out) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fname(fd: i32, out: *mut Stat<$size, $time>) -> i32 {
            // SAFETY: the caller's structure.
            unsafe { fstat(fd, out) }
        }
    )*};
}

stats! {
    _stat32, _wstat32, _fstat32: i32, i32;
    _stat32i64, _wstat32i64, _fstat32i64: i64, i32;
    _stat64, _wstat64, _fstat64: i64, i64;
    _stat64i32, _wstat64i32, _fstat64i32: i32, i64;
}

// ------------------------------------------------ attributes, folders ----

/// `_access_s`: 0 if the file is there (mode 0 or 4) or may be written too
/// (2 or 6: it is not read-only), else the error. msvcrt.dll looks at the
/// write bit only, the UCRT wants no other bits.
fn access(name: Result<Vec<u16>, i32>, mode: i32) -> Result<(), i32> {
    const WRITE: i32 = 2;
    let name = name?;
    if state::ucrt() && mode & !6 != 0 {
        return Err(invalid(EINVAL));
    }
    // SAFETY: a NUL-terminated name.
    let attributes = unsafe { sys::GetFileAttributesW(name.as_ptr()) };
    if attributes == sys::INVALID_FILE_ATTRIBUTES {
        state::set_last_error();
        return Err(state::thread().errno);
    }
    if mode & WRITE != 0 && attributes & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_DIRECTORY) == FILE_ATTRIBUTE_READONLY {
        return Err(state::fail(EACCES));
    }
    Ok(())
}

/// `_chmod`: without the write bit the file becomes read-only.
fn chmod(name: Result<Vec<u16>, i32>, mode: i32) -> i32 {
    let Ok(name) = name else { return -1 };
    // SAFETY: a NUL-terminated name.
    let old = unsafe { sys::GetFileAttributesW(name.as_ptr()) };
    if old == sys::INVALID_FILE_ATTRIBUTES {
        return done(0);
    }
    let new = if mode & lowio::S_IWRITE != 0 { old & !FILE_ATTRIBUTE_READONLY } else { old | FILE_ATTRIBUTE_READONLY };
    // SAFETY: as above.
    done(unsafe { sys::SetFileAttributesW(name.as_ptr(), new) })
}

/// `rename`: an existing target is an error.
///
/// # Safety
/// The names are null or strings.
unsafe fn renamed<C: Text>(from: *const C, to: *const C) -> i32 {
    const MOVEFILE_COPY_ALLOWED: u32 = 2;
    // SAFETY: the caller's strings, then NUL-terminated names.
    unsafe {
        let (from, to) = (C::to_wide(from), C::to_wide(to));
        done(sys::MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_COPY_ALLOWED))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rename(from: *const u8, to: *const u8) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { renamed(from, to) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wrename(from: *const u16, to: *const u16) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { renamed(from, to) }
}

/// The functions of a name, for both widths: `$name` (narrow) and `$wname`
/// (wide) call the same expression with the name as UTF-16.
macro_rules! named {
    ($($name:ident, $wname:ident($s:ident $(, $a:ident: $t:ty)?) = $call:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($s: *const u8 $(, $a: $t)?) -> i32 {
            // SAFETY: the caller's string.
            unsafe { $call }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $wname($s: *const u16 $(, $a: $t)?) -> i32 {
            // SAFETY: the caller's string.
            unsafe { $call }
        }
    )*};
}

named! {
    _access, _waccess(name, mode: i32) = access(required(name), mode).map_or(-1, |()| 0);
    _access_s, _waccess_s(name, mode: i32) = access(required(name), mode).err().unwrap_or(0);
    _chmod, _wchmod(name, mode: i32) = chmod(required(name), mode);
    _mkdir, _wmkdir(name) = done(sys::CreateDirectoryW(Text::to_wide(name).as_ptr(), 0));
    _rmdir, _wrmdir(name) = done(sys::RemoveDirectoryW(Text::to_wide(name).as_ptr()));
    remove, _wremove(name) = done(sys::DeleteFileW(Text::to_wide(name).as_ptr()));
    _unlink, _wunlink(name) = done(sys::DeleteFileW(Text::to_wide(name).as_ptr()));
}
