//! Moving files, and putting one in another's place: `MoveFile`, `MoveFileEx`,
//! `MoveFileWithProgress` and `ReplaceFile`.
//!
//! Measured on Windows 11 (k32move.c), ReplaceFile:
//!
//! * The new file takes the old one's name, attributes and time of creation;
//!   the old one becomes the backup, or goes, even while others have it open
//!   if they share its deletion.
//! * Nobody else may have the new file open. Read-only files and folders are
//!   ERROR_ACCESS_DENIED.
//! * An old backup is replaced. If it cannot be, nothing has changed
//!   (ERROR_UNABLE_TO_REMOVE_REPLACED); nor has it if the new file cannot take
//!   its place (ERROR_UNABLE_TO_MOVE_REPLACEMENT).

use crate::error::{ERROR_INVALID_PARAMETER, GetLastError, SetLastError, fail, refuse};
use crate::file::{CloseHandle, ERROR_PATH_NOT_FOUND, SYNCHRONIZE, ansi_arg, open, path_error, standard, wide_z};
use crate::fileinfo::{class, query, u32_at};
use crate::nt::{IoStatus, NtFlushBuffersFile, NtSetInformationFile};
use crate::path::nt_path;
use crate::volume::error_of;
use alloc::vec::Vec;

const DELETE: u32 = 0x0001_0000;
const FILE_WRITE_DATA: u32 = 0x2;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;

/// Gives the open file `h` the NT path `to`, in place of a file that has it if
/// `replace`.
fn rename(h: usize, to: &[u16], replace: bool) -> i32 {
    // FILE_RENAME_INFORMATION: ReplaceIfExists, RootDirectory,
    // FileNameLength, FileName.
    let mut info = alloc::vec![0u8; 20];
    info[0] = replace.into();
    info[16..20].copy_from_slice(&((to.len() * 2) as u32).to_le_bytes());
    info.extend(to.iter().flat_map(|c| c.to_le_bytes()));
    let mut iosb = IoStatus::default();
    // SAFETY: a buffer of the size stated.
    unsafe { NtSetInformationFile(h, &mut iosb, info.as_ptr(), info.len() as u32, class::RENAME) }
}

// ------------------------------------------------------------- moving ----

const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_COPY_ALLOWED: u32 = 0x2;
const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x4;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

/// Renames or moves a file or directory within a volume; with
/// MOVEFILE_COPY_ALLOWED a file goes to another volume by a copy (with
/// its attributes and write time, the progress routine called as by
/// CopyFileEx) and the source is then deleted, as on Windows. A folder
/// does not (ERROR_NOT_SAME_DEVICE). Moves at the next boot are not
/// supported (ERROR_INVALID_PARAMETER); with no destination (and no
/// MOVEFILE_DELAY_UNTIL_REBOOT) Windows answers ERROR_PATH_NOT_FOUND.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileWithProgressW(from: *const u16, to: *const u16, progress: crate::copy::ProgressRoutine, data: usize, flags: u32) -> i32 {
    if flags & !(MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) != 0 {
        let _ = MOVEFILE_DELAY_UNTIL_REBOOT;
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if to.is_null() {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return 0;
    }
    let target = match nt_path(wide_z(to)) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    // DELETE | SYNCHRONIZE; share everything; FILE_OPEN; synchronous,
    // for backup (directories too), the link itself.
    let h = match open(wide_z(from), DELETE | SYNCHRONIZE, 0x7, 1, 0x20 | 0x4000 | 0x20_0000, 0, false) {
        Ok((h, _)) => h,
        Err(-1) => return 0,
        Err(s) => return fail(s),
    };
    let s = rename(h, &target, flags & MOVEFILE_REPLACE_EXISTING != 0);
    let mut iosb = IoStatus::default();
    if s >= 0 && flags & MOVEFILE_WRITE_THROUGH != 0 {
        // SAFETY: as above.
        unsafe { NtFlushBuffersFile(h, &mut iosb) };
    }
    // STATUS_NOT_SAME_DEVICE: a file may go by a copy.
    if s as u32 == 0xC000_00D4 && flags & MOVEFILE_COPY_ALLOWED != 0 && !matches!(standard(h), Ok((_, _, true))) {
        CloseHandle(h);
        // SAFETY: the caller's names and routine.
        return unsafe { crate::copy::move_by_copy(from, to, progress, data, flags & MOVEFILE_REPLACE_EXISTING != 0) };
    }
    CloseHandle(h);
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32 {
    // SAFETY: no routine.
    unsafe { MoveFileWithProgressW(from, to, None, 0, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileW(from: *const u16, to: *const u16) -> i32 {
    MoveFileExW(from, to, MOVEFILE_COPY_ALLOWED)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileWithProgressA(from: *const u8, to: *const u8, progress: crate::copy::ProgressRoutine, data: usize, flags: u32) -> i32 {
    let (f, t) = (ansi_arg(from), ansi_arg(to));
    // SAFETY: forwarded with our strings.
    unsafe { MoveFileWithProgressW(f.as_ptr(), if to.is_null() { core::ptr::null() } else { t.as_ptr() }, progress, data, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileExA(from: *const u8, to: *const u8, flags: u32) -> i32 {
    // SAFETY: no routine.
    unsafe { MoveFileWithProgressA(from, to, None, 0, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileA(from: *const u8, to: *const u8) -> i32 {
    MoveFileExA(from, to, MOVEFILE_COPY_ALLOWED)
}

// ---------------------------------------------------------- replacing ----

const REPLACEFILE_FLAGS: u32 = 0x7;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_UNABLE_TO_REMOVE_REPLACED: u32 = 1175;
const ERROR_UNABLE_TO_MOVE_REPLACEMENT: u32 = 1176;

/// An open file.
struct File(usize);

impl File {
    /// Opens a file (no folder), synchronously.
    fn open(path: &[u16], access: u32, share: u32) -> Result<File, u32> {
        let rights = access | DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
        let (h, _) = open(path, rights, share, 1, 0x20 | 0x40, 0, false).map_err(error_of)?;
        Ok(File(h))
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let error = GetLastError();
        CloseHandle(self.0);
        SetLastError(error);
    }
}

/// The NT path of `path`.
fn target(path: &[u16]) -> Result<Vec<u16>, u32> {
    nt_path(path).map_err(|e| {
        path_error(e);
        GetLastError()
    })
}

/// A name beside `path` for the replaced file until it can go.
fn name_beside(path: &[u16]) -> Vec<u16> {
    let suffix = alloc::format!("~RF{:x}.TMP", crate::system::GetTickCount());
    path.iter().copied().chain(suffix.encode_utf16()).collect()
}

/// Puts file `new` in the place of `old`, which becomes `backup` or goes.
fn replace(old: &[u16], new: &[u16], backup: Option<&[u16]>) -> Result<(), u32> {
    let place = target(old)?;
    let old_file = File::open(old, 0, 0x7)?;
    let basic = query::<40>(old_file.0, class::BASIC).map_err(crate::error::from_status)?;
    if u32_at(&basic, 32) & FILE_ATTRIBUTE_READONLY != 0 {
        return Err(ERROR_ACCESS_DENIED);
    }
    let new_file = File::open(new, FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES, 0)?;
    // The old file goes out of the way first: a file that somebody has open
    // is not replaced by a new name for another, but can be moved.
    let aside = match backup {
        Some(backup) => target(backup)?,
        None => name_beside(&place),
    };
    if rename(old_file.0, &aside, backup.is_some()) < 0 {
        return Err(ERROR_UNABLE_TO_REMOVE_REPLACED);
    }
    if rename(new_file.0, &place, false) < 0 {
        rename(old_file.0, &place, false);
        return Err(ERROR_UNABLE_TO_MOVE_REPLACEMENT);
    }
    // The time of creation and the attributes; the other times stay.
    let mut kept = [0u8; 40];
    kept[..8].copy_from_slice(&basic[..8]);
    kept[32..36].copy_from_slice(&basic[32..36]);
    let mut iosb = IoStatus::default();
    // SAFETY: buffers of the sizes stated.
    unsafe {
        NtSetInformationFile(new_file.0, &mut iosb, kept.as_ptr(), 40, class::BASIC);
        if backup.is_none() {
            NtSetInformationFile(old_file.0, &mut iosb, [1u8].as_ptr(), 1, class::DISPOSITION);
        }
    }
    Ok(())
}

/// # Safety
/// The names are null or end with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReplaceFileW(old: *const u16, new: *const u16, backup: *const u16, flags: u32, exclude: usize, reserved: usize) -> i32 {
    if old.is_null() || new.is_null() || exclude != 0 || reserved != 0 || flags & !REPLACEFILE_FLAGS != 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    match replace(wide_z(old), wide_z(new), (!backup.is_null()).then(|| wide_z(backup))) {
        Ok(()) => 1,
        Err(e) => refuse(e),
    }
}

/// # Safety
/// As [`ReplaceFileW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReplaceFileA(old: *const u8, new: *const u8, backup: *const u8, flags: u32, exclude: usize, reserved: usize) -> i32 {
    let wide = |name: *const u8| (!name.is_null()).then(|| ansi_arg(name));
    let (old, new, backup) = (wide(old), wide(new), wide(backup));
    let pointer = |name: &Option<Vec<u16>>| name.as_ref().map_or(core::ptr::null(), |n| n.as_ptr());
    // SAFETY: our strings.
    unsafe { ReplaceFileW(pointer(&old), pointer(&new), pointer(&backup), flags, exclude, reserved) }
}
