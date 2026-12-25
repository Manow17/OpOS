//! Win32 (DOS) paths to NT paths, and the current directory. The rules are
//! `opos_rtl::path::dos`'s, those of ntdll's path functions.
//!
//! A `\\?\` path goes to the file system as it is. UNC paths
//! (`\\server\share`) can be named but not opened: there is no network file
//! system.

use crate::nt::{UnicodeString, params};
use alloc::vec::Vec;
use opos_rtl::path::dos::{self, Kind, kind};
pub use opos_rtl::path::dos::{is_blank, is_sep, upper};
use opos_winabi::params as PP;

const BS: u16 = b'\\' as u16;

/// The current directory, with a trailing backslash.
pub fn current_dir() -> Vec<u16> {
    // SAFETY: a field of the process parameters.
    let cd: UnicodeString = unsafe { (params().add(PP::CURRENT_DIRECTORY) as *const UnicodeString).read() };
    // SAFETY: the string's buffer.
    let mut d = unsafe { cd.units() }.to_vec();
    if d.last().is_some_and(|&c| c != BS) {
        d.push(BS);
    }
    d
}

/// Whether `path` is only the name of a DOS device (`NUL`, `CONIN$`).
pub fn is_device_name(path: &[u16]) -> bool {
    dos::device(path).is_some_and(|name| name.start == 0)
}

/// Why a path cannot be converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// ERROR_INVALID_NAME (empty name, bad characters).
    InvalidName,
    /// ERROR_PATH_NOT_FOUND (UNC paths).
    NotFound,
}

/// The full DOS path of `path`, of which there may be a file. A device name
/// gives `\\.\NAME`.
pub fn full_path(path: &[u16]) -> Result<Vec<u16>, PathError> {
    const VERBATIM: [u16; 4] = [BS, BS, b'?' as u16, BS];
    if is_blank(path) {
        return Err(PathError::InvalidName);
    }
    if path.starts_with(&VERBATIM) {
        return Ok(path.to_vec());
    }
    match kind(path) {
        Kind::Unc => Err(PathError::NotFound),
        Kind::Absolute | Kind::OnDrive if !(0x41..=0x5A).contains(&upper(path[0])) => Err(PathError::InvalidName),
        _ => Ok(dos::full(path, &current_dir())),
    }
}

/// GetFullPathName's path of `path`, and where its last name starts.
pub fn full_name(path: &[u16]) -> Result<(Vec<u16>, Option<usize>), PathError> {
    if is_blank(path) {
        return Err(PathError::InvalidName);
    }
    let full = dos::full(path, &current_dir());
    let part = if dos::device(path).is_some() { None } else { dos::file_part(&full) };
    Ok((full, part))
}

/// The NT path for a DOS path (`\??\C:\dir\file`), as NtCreateFile takes it.
pub fn nt_path(path: &[u16]) -> Result<Vec<u16>, PathError> {
    // The file functions report a blank name as a path not found (where
    // GetFullPathName says ERROR_INVALID_NAME).
    if is_blank(path) {
        return Err(PathError::NotFound);
    }
    let full = full_path(path)?;
    let mut nt: Vec<u16> = "\\??\\".encode_utf16().collect();
    // \\?\X and \\.\X become \??\X.
    nt.extend_from_slice(if kind(&full) == Kind::Device { &full[4..] } else { &full });
    Ok(nt)
}
