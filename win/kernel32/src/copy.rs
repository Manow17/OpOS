//! Copying files and their times: `CopyFile(Ex)`, the copy behind
//! `MoveFileWithProgress` with MOVEFILE_COPY_ALLOWED, `SetFileTime`,
//! `GetFileTime` and `CompareFileTime`.
//!
//! What Windows does, as measured (win/tests/c/copyfile.c, filetime.c):
//!
//! * The source is opened for reading, sharing reading only (so a copy of
//!   a file onto itself is a sharing violation, or ERROR_FILE_EXISTS with
//!   COPY_FILE_FAIL_IF_EXISTS); a destination that is a folder is
//!   ERROR_ACCESS_DENIED whatever the flags. The destination is made
//!   (CREATE_NEW, or CREATE_ALWAYS: a read-only file, or a hidden or
//!   system one the source's attributes do not match, is refused) with the
//!   source's attributes and FILE_ATTRIBUTE_ARCHIVE, and given the
//!   source's size before any data is copied.
//! * The progress routine is called once as the stream starts
//!   (CALLBACK_STREAM_SWITCH, nothing copied yet), then after each MiB
//!   (CALLBACK_CHUNK_FINISHED); an empty file has only the first call.
//!   PROGRESS_CANCEL deletes the destination; PROGRESS_STOP deletes it
//!   too, except at the first call, where the file stays as made (its
//!   size set, no data); PROGRESS_QUIET stops the calls, any other answer
//!   goes on. `*cancel` is looked at after each call (and at the same
//!   points without a routine): set, the destination is deleted. Each of
//!   these fails with ERROR_REQUEST_ABORTED.
//! * The destination gets the source's last write time; its creation and
//!   access times are those of a new file (an overwritten file keeps its
//!   creation time). Success leaves the last error 0.
//! * SetFileTime needs FILE_WRITE_ATTRIBUTES: a NULL time or a zero one
//!   leaves the time; -1 leaves it and keeps writes through this handle
//!   from changing it, -2 lets them change it again; a time given is kept
//!   the same way; other negative times are ERROR_INVALID_PARAMETER.
//!   Success leaves the last error as it was. A pipe takes any times and
//!   gives zeros.

use crate::error::{SetLastError, fail};
use crate::file::{CloseHandle, CreateFileW, GetFileAttributesW, std_handle, wide_z};
use crate::nt::{IoStatus, NtQueryInformationFile, NtSetInformationFile};
use alloc::vec::Vec;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const DELETE: u32 = 0x0001_0000;
const FILE_SHARE_READ: u32 = 1;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

pub const COPY_FILE_FAIL_IF_EXISTS: u32 = 1;
/// The flags CopyFileEx takes (the others are ERROR_INVALID_PARAMETER),
/// as measured on Windows 11.
const COPY_FLAGS: u32 = 0x16E4_B88F;

const PROGRESS_CANCEL: u32 = 1;
const PROGRESS_STOP: u32 = 2;
const PROGRESS_QUIET: u32 = 3;
const CALLBACK_CHUNK_FINISHED: u32 = 0;
const CALLBACK_STREAM_SWITCH: u32 = 1;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_REQUEST_ABORTED: u32 = 1235;

/// Data is copied (and progress told) a MiB at a time, as on Windows.
const CHUNK: u64 = 1 << 20;

/// LPPROGRESS_ROUTINE: total size, total copied, the stream's size and
/// bytes copied, stream number, reason, source and destination handles,
/// the caller's data.
pub type ProgressRoutine = Option<unsafe extern "system" fn(i64, i64, i64, i64, u32, u32, usize, usize, usize) -> u32>;

fn query(h: usize, class: u32, b: &mut [u8]) -> Result<(), i32> {
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), b.len() as u32, class) };
    if s < 0 { Err(s) } else { Ok(()) }
}

fn set(h: usize, class: u32, b: &[u8]) -> Result<(), i32> {
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer.
    let s = unsafe { NtSetInformationFile(h, &mut iosb, b.as_ptr(), b.len() as u32, class) };
    if s < 0 { Err(s) } else { Ok(()) }
}

/// Marks `h`'s file for deletion, read-only or not
/// (FileDispositionInformationEx: DELETE | IGNORE_READONLY_ATTRIBUTE).
pub fn delete_through(h: usize) {
    let _ = set(h, 64, &0x11u32.to_le_bytes());
}

/// Why a copy stopped.
enum Stop {
    /// An NTSTATUS.
    Status(i32),
    /// A Win32 error (from ReadFile or WriteFile).
    Error(u32),
    /// Cancelled: the destination goes (or stays, `keep`).
    Aborted { keep: bool },
}

/// The copy itself, between open handles: size the destination, then
/// copy and report a MiB at a time.
///
/// # Safety
/// `progress` and `cancel` as the caller of CopyFileEx gave them.
unsafe fn transfer(src: usize, dst: usize, size: u64, progress: ProgressRoutine, data: usize, cancel: *const i32) -> Result<(), Stop> {
    set(dst, 20, &size.to_le_bytes()).map_err(Stop::Status)?;
    let mut routine = progress;
    // SAFETY: the caller's flag, read each time (another thread may set it).
    let cancelled = || !cancel.is_null() && unsafe { cancel.read_volatile() } != 0;
    // Tells the routine; Err if the copy is to end here.
    let mut tell = |reason: u32, done: u64| -> Result<(), Stop> {
        if let Some(f) = routine {
            // SAFETY: the caller's routine, with the arguments it expects.
            match unsafe { f(size as i64, done as i64, size as i64, done as i64, 1, reason, src, dst, data) } {
                PROGRESS_CANCEL => return Err(Stop::Aborted { keep: false }),
                PROGRESS_STOP => return Err(Stop::Aborted { keep: reason == CALLBACK_STREAM_SWITCH }),
                PROGRESS_QUIET => routine = None,
                _ => {}
            }
        }
        if cancelled() { Err(Stop::Aborted { keep: false }) } else { Ok(()) }
    };
    tell(CALLBACK_STREAM_SWITCH, 0)?;
    let mut buf: Vec<u8> = Vec::new();
    if buf.try_reserve_exact(size.min(CHUNK) as usize).is_err() {
        return Err(Stop::Error(crate::error::ERROR_NOT_ENOUGH_MEMORY));
    }
    buf.resize(size.min(CHUNK) as usize, 0);
    let mut done = 0u64;
    while done < size {
        let want = (size - done).min(CHUNK) as u32;
        let mut got = 0u32;
        // SAFETY: our buffer of at least `want` bytes.
        if unsafe { crate::io::ReadFile(src, buf.as_mut_ptr(), want, &mut got, core::ptr::null_mut()) } == 0 {
            return Err(Stop::Error(crate::error::GetLastError()));
        }
        if got == 0 {
            // The source got shorter meanwhile: the copy is what was
            // there, not the size it had with zeros after.
            set(dst, 20, &done.to_le_bytes()).map_err(Stop::Status)?;
            break;
        }
        let mut put = 0u32;
        // SAFETY: as above.
        if unsafe { crate::io::WriteFile(dst, buf.as_ptr(), got, &mut put, core::ptr::null_mut()) } == 0 {
            return Err(Stop::Error(crate::error::GetLastError()));
        }
        done += u64::from(got);
        tell(CALLBACK_CHUNK_FINISHED, done)?;
    }
    Ok(())
}

/// CopyFileExW's work, for paths given as wide strings (with their NULs).
///
/// # Safety
/// As CopyFileExW.
pub unsafe fn copy_file(from: *const u16, to: *const u16, progress: ProgressRoutine, data: usize, cancel: *const i32, flags: u32) -> i32 {
    if flags & !COPY_FLAGS != 0 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's name.
    let src = unsafe { CreateFileW(from, GENERIC_READ, FILE_SHARE_READ, core::ptr::null(), OPEN_EXISTING, FILE_FLAG_SEQUENTIAL_SCAN, 0) };
    if src == INVALID_HANDLE_VALUE {
        return 0;
    }
    let mut basic = [0u8; 40];
    let mut standard = [0u8; 24];
    if let Err(s) = query(src, 4, &mut basic).and_then(|()| query(src, 5, &mut standard)) {
        CloseHandle(src);
        return fail(s);
    }
    let written = u64::from_le_bytes(basic[16..24].try_into().unwrap());
    let attributes = u32::from_le_bytes(basic[32..36].try_into().unwrap()) & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_DIRECTORY);
    let size = u64::from_le_bytes(standard[8..16].try_into().unwrap());
    // A folder as the destination is refused before anything else.
    if !wide_z(to).is_empty() {
        let a = GetFileAttributesW(to);
        if a != u32::MAX && a & FILE_ATTRIBUTE_DIRECTORY != 0 {
            CloseHandle(src);
            SetLastError(ERROR_ACCESS_DENIED);
            return 0;
        }
    }
    let disposition = if flags & COPY_FILE_FAIL_IF_EXISTS != 0 { CREATE_NEW } else { CREATE_ALWAYS };
    // SAFETY: the caller's name.
    let dst = unsafe { CreateFileW(to, GENERIC_WRITE | DELETE, FILE_SHARE_READ, core::ptr::null(), disposition, attributes | FILE_ATTRIBUTE_ARCHIVE, 0) };
    if dst == INVALID_HANDLE_VALUE {
        CloseHandle(src);
        return 0;
    }
    // SAFETY: the caller's routine and flag.
    let mut r = unsafe { transfer(src, dst, size, progress, data, cancel) };
    if r.is_ok() {
        // The source's last write time (kept from now on through `dst`).
        let mut b = [0u8; 40];
        b[16..24].copy_from_slice(&written.to_le_bytes());
        if let Err(s) = set(dst, 4, &b) {
            r = Err(Stop::Status(s));
        }
    }
    CloseHandle(src);
    match r {
        Ok(()) => {
            CloseHandle(dst);
            SetLastError(0);
            1
        }
        Err(stop) => {
            if !matches!(stop, Stop::Aborted { keep: true }) {
                delete_through(dst);
            }
            CloseHandle(dst);
            match stop {
                Stop::Aborted { .. } => SetLastError(ERROR_REQUEST_ABORTED),
                Stop::Status(s) => {
                    fail(s);
                }
                Stop::Error(e) => SetLastError(e),
            }
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFileExW(from: *const u16, to: *const u16, progress: ProgressRoutine, data: usize, cancel: *const i32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { copy_file(from, to, progress, data, cancel, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFileExA(from: *const u8, to: *const u8, progress: ProgressRoutine, data: usize, cancel: *const i32, flags: u32) -> i32 {
    let (f, t) = (crate::file::ansi_arg(from), crate::file::ansi_arg(to));
    // SAFETY: forwarded with our strings.
    unsafe { copy_file(f.as_ptr(), t.as_ptr(), progress, data, cancel, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFileW(from: *const u16, to: *const u16, fail_if_exists: i32) -> i32 {
    let flags = if fail_if_exists != 0 { COPY_FILE_FAIL_IF_EXISTS } else { 0 };
    // SAFETY: forwarded.
    unsafe { copy_file(from, to, None, 0, core::ptr::null(), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFileA(from: *const u8, to: *const u8, fail_if_exists: i32) -> i32 {
    let (f, t) = (crate::file::ansi_arg(from), crate::file::ansi_arg(to));
    // SAFETY: forwarded with our strings.
    unsafe { CopyFileW(f.as_ptr(), t.as_ptr(), fail_if_exists) }
}

/// A FILETIME as the 64-bit value it holds (two DWORDs, low first).
fn filetime(p: *const u32) -> u64 {
    // SAFETY: the caller's FILETIME (4-byte aligned).
    unsafe { u64::from(p.read()) | u64::from(p.add(1).read()) << 32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFileTime(h: usize, created: *const u32, accessed: *const u32, written: *const u32) -> i32 {
    let mut b = [0u8; 40];
    for (i, t) in [created, accessed, written].into_iter().enumerate() {
        if !t.is_null() {
            b[8 * i..8 * i + 8].copy_from_slice(&filetime(t).to_le_bytes());
        }
    }
    match set(std_handle(h), 4, &b) {
        Ok(()) => 1,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileTime(h: usize, created: *mut u32, accessed: *mut u32, written: *mut u32) -> i32 {
    let mut b = [0u8; 40];
    if let Err(s) = query(std_handle(h), 4, &mut b) {
        return fail(s);
    }
    for (i, t) in [created, accessed, written].into_iter().enumerate() {
        if !t.is_null() {
            let v = u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap());
            // SAFETY: the caller's FILETIME.
            unsafe {
                t.write(v as u32);
                t.add(1).write((v >> 32) as u32);
            }
        }
    }
    1
}

/// CompareFileTime: -1, 0 or 1, the times compared as unsigned values.
#[unsafe(no_mangle)]
pub extern "system" fn CompareFileTime(a: *const u32, b: *const u32) -> i32 {
    match filetime(a).cmp(&filetime(b)) {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 1,
    }
}

/// The copy that moves a file to another volume (MOVEFILE_COPY_ALLOWED):
/// copied with its attributes and write time, then the source deleted
/// (read-only or not). A folder is not moved this way.
///
/// # Safety
/// As MoveFileWithProgressW.
pub unsafe fn move_by_copy(from: *const u16, to: *const u16, progress: ProgressRoutine, data: usize, replace: bool) -> i32 {
    let flags = if replace { 0 } else { COPY_FILE_FAIL_IF_EXISTS };
    // SAFETY: forwarded.
    if unsafe { copy_file(from, to, progress, data, core::ptr::null(), flags) } == 0 {
        return 0;
    }
    // SAFETY: the caller's name.
    let h = unsafe { CreateFileW(from, DELETE, 7, core::ptr::null(), OPEN_EXISTING, 0, 0) };
    if h == INVALID_HANDLE_VALUE {
        return 0;
    }
    let r = set(h, 64, &0x11u32.to_le_bytes());
    CloseHandle(h);
    match r {
        Ok(()) => 1,
        Err(s) => fail(s),
    }
}
