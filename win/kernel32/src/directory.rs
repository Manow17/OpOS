//! Making and removing folders: `CreateDirectory`, `CreateDirectoryEx` and
//! `RemoveDirectory`.
//!
//! Measured on Windows 11 (k32move.c): CreateDirectoryEx gives the new folder
//! the attributes of the one it is modelled on, which must be a folder that is
//! there.

use crate::error::{fail, refuse};
use crate::file::{CloseHandle, ERROR_DIRECTORY, ERROR_PATH_NOT_FOUND, GetFileAttributesW, SYNCHRONIZE, SetFileAttributesW, ansi_arg, open, wide_z};

const DELETE: u32 = 0x0001_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[unsafe(no_mangle)]
pub extern "system" fn CreateDirectoryW(name: *const u16, _sa: usize) -> i32 {
    // FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_CREATE, FILE_DIRECTORY_FILE.
    match open(wide_z(name), 0x1 | SYNCHRONIZE, 0x3, 2, 0x20 | 0x1, 0x10, false) {
        Ok((h, _)) => {
            CloseHandle(h);
            1
        }
        Err(-1) => 0,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDirectoryA(name: *const u8, sa: usize) -> i32 {
    let w = ansi_arg(name);
    CreateDirectoryW(w.as_ptr(), sa)
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDirectoryW(name: *const u16) -> i32 {
    match open(wide_z(name), DELETE | SYNCHRONIZE, 0x7, 1, 0x20 | 0x1 | 0x1000, 0, false) {
        Ok((h, _)) => {
            CloseHandle(h);
            1
        }
        Err(-1) => 0,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDirectoryA(name: *const u8) -> i32 {
    let w = ansi_arg(name);
    RemoveDirectoryW(w.as_ptr())
}

/// # Safety
/// The names are null or end with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryExW(model: *const u16, name: *const u16, security: usize) -> i32 {
    if model.is_null() || name.is_null() {
        return refuse(ERROR_PATH_NOT_FOUND);
    }
    let attributes = GetFileAttributesW(model);
    if attributes == u32::MAX {
        return 0;
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return refuse(ERROR_DIRECTORY);
    }
    if CreateDirectoryW(name, security) == 0 {
        return 0;
    }
    match attributes & !FILE_ATTRIBUTE_DIRECTORY {
        0 => 1,
        rest => SetFileAttributesW(name, rest),
    }
}

/// # Safety
/// As [`CreateDirectoryExW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryExA(model: *const u8, name: *const u8, security: usize) -> i32 {
    let (model, name) = (ansi_arg(model), ansi_arg(name));
    // SAFETY: our strings (an empty one is not found either).
    unsafe { CreateDirectoryExW(model.as_ptr(), name.as_ptr(), security) }
}
