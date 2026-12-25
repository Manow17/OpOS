//! The folders of the users' profiles, and whose token it is.
//!
//! OpOS has one user, `User`, whose folder is `C:\Users\User` unless
//! USERPROFILE says otherwise. Measured on Windows 11
//! (win/tests/c/shprofile.c): the size counts the NUL and is written in any
//! case; a buffer that is null or too small is ERROR_INSUFFICIENT_BUFFER,
//! no size ERROR_INVALID_PARAMETER, no token ERROR_INVALID_HANDLE.

use crate::sys::*;
use alloc::vec::Vec;
use opos_shelltext::{put, put_ansi, to_ansi, utf16};

/// `path` on the system drive.
pub fn on_drive(path: &str) -> Vec<u16> {
    let mut out = variable("SystemDrive").unwrap_or_else(|| utf16("C:"));
    out.extend(utf16(path));
    out
}

/// The user's folder.
pub fn profile() -> Vec<u16> {
    variable("USERPROFILE").unwrap_or_else(|| on_drive(r"\Users\User"))
}

/// Whether `token` is a token; the last error says why not.
pub fn is_token(token: usize) -> bool {
    const TOKEN_TYPE: u32 = 8;
    let (mut kind, mut n) = (0_u32, 0);
    if token == 0 {
        return fail(ERROR_INVALID_HANDLE) != 0;
    }
    // SAFETY: a number to fill, and its size.
    unsafe { GetTokenInformation(token, TOKEN_TYPE, (&raw mut kind).cast(), size_of::<u32>() as u32, &mut n) != 0 }
}

/// Writes the size `text` needs and says whether it fits.
///
/// # Safety
/// `size` is null or writable.
unsafe fn fits<C>(to: *mut C, size: *mut u32, length: usize) -> bool {
    if size.is_null() {
        return fail(ERROR_INVALID_PARAMETER) != 0;
    }
    let needed = length as u32 + 1;
    // SAFETY: the caller's pointer.
    let room = unsafe { size.replace(needed) };
    (!to.is_null() && room >= needed) || fail(ERROR_INSUFFICIENT_BUFFER) != 0
}

/// Answers a W function.
///
/// # Safety
/// `size` is null or writable; `to` is null or takes `size` units.
unsafe fn give(path: &[u16], to: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's word; the path fits.
    unsafe {
        let fits = fits(to, size, path.len());
        if fits {
            put(to, path);
        }
        fits.into()
    }
}

/// Answers an A function.
///
/// # Safety
/// `size` is null or writable; `to` is null or takes `size` bytes.
unsafe fn give_ansi(path: &[u16], to: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word; the path fits.
    unsafe {
        let path = to_ansi(path);
        let fits = fits(to, size, path.len());
        if fits {
            put_ansi(to, &path);
        }
        fits.into()
    }
}

/// GetUserProfileDirectoryW.
///
/// # Safety
/// `size` is null or writable; `to` is null or takes `size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserProfileDirectoryW(token: usize, to: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    (is_token(token) && unsafe { give(&profile(), to, size) } != 0).into()
}

/// GetUserProfileDirectoryA.
///
/// # Safety
/// `size` is null or writable; `to` is null or takes `size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserProfileDirectoryA(token: usize, to: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    (is_token(token) && unsafe { give_ansi(&profile(), to, size) } != 0).into()
}

macro_rules! fixed {
    ($($(#[$doc:meta])* $wide:ident $narrow:ident = $path:literal;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// `size` is null or writable; `to` is null or takes `size`
        /// characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(to: *mut u16, size: *mut u32) -> i32 {
            // SAFETY: the caller's word.
            unsafe { give(&on_drive($path), to, size) }
        }
        $(#[$doc])*
        ///
        /// # Safety
        /// `size` is null or writable; `to` is null or takes `size`
        /// characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow(to: *mut u8, size: *mut u32) -> i32 {
            // SAFETY: the caller's word.
            unsafe { give_ansi(&on_drive($path), to, size) }
        }
    )*};
}

fixed! {
    /// GetProfilesDirectory: where the users' folders are.
    GetProfilesDirectoryW GetProfilesDirectoryA = r"\Users";
    /// GetDefaultUserProfileDirectory: what a new user's folder starts as.
    GetDefaultUserProfileDirectoryW GetDefaultUserProfileDirectoryA = r"\Users\Default";
    /// GetAllUsersProfileDirectory: the programs' data for all users.
    GetAllUsersProfileDirectoryW GetAllUsersProfileDirectoryA = r"\ProgramData";
}

/// GetProfileType: an ordinary one, neither temporary nor roaming.
///
/// # Safety
/// `flags` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileType(flags: *mut u32) -> i32 {
    if flags.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's pointer.
    unsafe { flags.write(0) };
    1
}
