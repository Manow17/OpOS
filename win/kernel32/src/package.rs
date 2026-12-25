//! What a program asks about the app package it came in. Programs of OpOS
//! come in none, and none is installed: the answers are those that Windows 11
//! gives a program without a package (k32pack.c).

use crate::error::ERROR_INVALID_PARAMETER;

const ERROR_SUCCESS: u32 = 0;
const ERROR_NOT_FOUND: u32 = 1168;
const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
const APPMODEL_ERROR_NO_APPLICATION: u32 = 15703;

/// Whether a length and a buffer are what the functions take: a buffer may
/// only be missing with length 0.
///
/// # Safety
/// `length` is null or readable.
unsafe fn usable(length: *const u32, buffer: usize) -> bool {
    // SAFETY: the caller's contract.
    !length.is_null() && (buffer != 0 || unsafe { length.read_unaligned() } == 0)
}

macro_rules! none {
    ($($(#[$doc:meta])* $name:ident($($before:ident)?) = $error:expr;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// `length` is null or readable.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($before: usize,)? length: *mut u32, buffer: usize) -> u32 {
            $(let _ = $before;)?
            // SAFETY: the caller's contract.
            if unsafe { usable(length, buffer) } { $error } else { ERROR_INVALID_PARAMETER }
        }
    )*};
}

none! {
    /// The full name of the program's own package.
    GetCurrentPackageFullName() = APPMODEL_ERROR_NO_PACKAGE;
    /// The family of the program's own package.
    GetCurrentPackageFamilyName() = APPMODEL_ERROR_NO_PACKAGE;
    /// The folder of the program's own package.
    GetCurrentPackagePath() = APPMODEL_ERROR_NO_PACKAGE;
    /// The identity of the program's own package.
    GetCurrentPackageId() = APPMODEL_ERROR_NO_PACKAGE;
    /// The app of the package that the program is.
    GetCurrentApplicationUserModelId() = APPMODEL_ERROR_NO_APPLICATION;
    /// The full name of a process's package.
    GetPackageFullName(process) = APPMODEL_ERROR_NO_PACKAGE;
    /// The family of a process's package.
    GetPackageFamilyName(process) = APPMODEL_ERROR_NO_PACKAGE;
    /// The app of a package that a process is.
    GetApplicationUserModelId(process) = APPMODEL_ERROR_NO_APPLICATION;
}

/// The folder of a package that is installed.
///
/// # Safety
/// `length` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPackagePathByFullName(name: *const u16, length: *mut u32, path: usize) -> u32 {
    // SAFETY: the caller's contract.
    if !name.is_null() && unsafe { usable(length, path) } { ERROR_NOT_FOUND } else { ERROR_INVALID_PARAMETER }
}

/// Whether `name` can be a package family's: a name of 3 to 50 letters,
/// digits, dots and hyphens, and a publisher's id of 13 characters.
fn is_family(name: &[u16]) -> bool {
    let is_letter = |c: u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric());
    let Some(end) = name.iter().rposition(|&c| c == u16::from(b'_')) else { return false };
    let (name, publisher) = (&name[..end], &name[end + 1..]);
    let in_name = |c: u16| is_letter(c) || c == u16::from(b'.') || c == u16::from(b'-');
    (3..=50).contains(&name.len()) && name.iter().all(|&c| in_name(c)) && publisher.len() == 13 && publisher.iter().all(|&c| is_letter(c))
}

/// The packages of a family that are installed: none, which is no error.
///
/// # Safety
/// `family` is null or ends with a NUL; `count` and `length` are null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPackagesByPackageFamily(family: *const u16, count: *mut u32, names: usize, length: *mut u32, buffer: usize) -> u32 {
    // SAFETY: the caller's contract.
    unsafe {
        if !is_family(crate::file::wide_z(family)) || !usable(count, names) || !usable(length, buffer) {
            return ERROR_INVALID_PARAMETER;
        }
        count.write_unaligned(0);
        length.write_unaligned(0);
    }
    ERROR_SUCCESS
}
