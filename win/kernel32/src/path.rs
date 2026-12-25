//! Win32 (DOS) paths to NT paths, and the current directory.
//!
//! The rules follow Windows's documented path handling:
//! * `/` is a separator like `\`;
//! * `C:\x` is absolute, `\x` is relative to the current drive's root,
//!   `C:x` to the current directory if it is on drive C (else to C:\), and
//!   anything else to the current directory;
//! * `.` and `..` components are resolved, never above the root;
//! * a component ending in a single dot loses it (`a.\b` is `a\b`; `a..` and
//!   `...` are names);
//! * unless the path ends in a separator, trailing dots and spaces of the
//!   result are removed;
//! * a path of only spaces is an empty one;
//! * `\\?\` paths are passed through untouched;
//! * a final component that is a DOS device name (`NUL`, `CON`, `CONIN$`,
//!   `CONOUT$`, `AUX`, `PRN`, `COM1`-`COM9`, `LPT1`-`LPT9`, with any
//!   extension) names that device.
//!
//! UNC paths (`\\server\share`) are not supported: there is no network yet.

use crate::nt::{UnicodeString, params};
use alloc::vec::Vec;
use opos_winabi::params as PP;

const BS: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;
const SPACE: u16 = b' ' as u16;

pub fn is_sep(c: u16) -> bool {
    c == BS || c == SLASH
}

pub fn upper(c: u16) -> u16 {
    if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
}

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

/// The DOS device a file name stands for, if it is one.
pub fn device_name(name: &[u16]) -> Option<&'static str> {
    // Only the part before the first dot, without trailing spaces.
    let base = name.split(|&c| c == DOT).next().unwrap_or(name);
    let mut b = base;
    while let [rest @ .., SPACE] = b {
        b = rest;
    }
    // Device names are ASCII (U+304E is not an 'N').
    if b.iter().any(|&c| c > 0x7F) {
        return None;
    }
    let s: Vec<u8> = b.iter().map(|&c| upper(c) as u8).collect();
    match s.as_slice() {
        b"NUL" => Some("NUL"),
        b"CON" => Some("CON"),
        b"AUX" => Some("AUX"),
        b"PRN" => Some("PRN"),
        b"CONIN$" => Some("CONIN$"),
        b"CONOUT$" => Some("CONOUT$"),
        [b'C', b'O', b'M', d @ b'1'..=b'9'] | [b'L', b'P', b'T', d @ b'1'..=b'9'] if b.len() == 4 => {
            let _ = d;
            Some(if s[0] == b'C' { "COM" } else { "LPT" })
        }
        _ => None,
    }
}

/// Whether `path` names nothing: no characters, or only spaces.
pub fn is_blank(path: &[u16]) -> bool {
    path.iter().all(|&c| c == SPACE)
}

/// Why a path cannot be converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// ERROR_INVALID_NAME (empty name, bad characters).
    InvalidName,
    /// ERROR_PATH_NOT_FOUND (UNC paths, drive forms we cannot resolve).
    NotFound,
}

/// The full DOS path of `path` (GetFullPathName). A device name gives
/// `\\.\NAME`.
pub fn full_path(path: &[u16]) -> Result<Vec<u16>, PathError> {
    if is_blank(path) {
        return Err(PathError::InvalidName);
    }
    // \\?\ and \\.\ paths are taken as they are.
    if path.len() >= 4 && is_sep(path[0]) && is_sep(path[1]) && (path[2] == u16::from(b'?') || path[2] == DOT) && is_sep(path[3]) {
        return Ok(path.to_vec());
    }
    if path.len() >= 2 && is_sep(path[0]) && is_sep(path[1]) {
        return Err(PathError::NotFound); // UNC
    }
    let last = path.rsplit(|&c| is_sep(c)).next().unwrap_or(path);
    let last = if last.len() >= 2 && last[1] == COLON { &last[2..] } else { last };
    if let Some(dev) = device_name(last) {
        let mut v: Vec<u16> = "\\\\.\\".encode_utf16().collect();
        v.extend(dev.encode_utf16());
        if matches!(dev, "COM" | "LPT") {
            // Keep the port number.
            let digit = last.iter().position(|c| (0x30..=0x39).contains(c)).map(|i| last[i]).unwrap_or(u16::from(b'1'));
            v.push(digit);
        }
        return Ok(v);
    }
    let cwd = current_dir();
    let (mut out, rest): (Vec<u16>, &[u16]) = if path.len() >= 2 && path[1] == COLON {
        let drive = upper(path[0]);
        if !(0x41..=0x5A).contains(&drive) {
            return Err(PathError::InvalidName);
        }
        if path.len() >= 3 && is_sep(path[2]) {
            (Vec::from([drive, COLON, BS]), &path[3..])
        } else if upper(cwd[0]) == drive {
            (cwd.clone(), &path[2..])
        } else {
            (Vec::from([drive, COLON, BS]), &path[2..])
        }
    } else if is_sep(path[0]) {
        (cwd[..3.min(cwd.len())].to_vec(), &path[1..])
    } else {
        (cwd.clone(), path)
    };
    if out.len() < 3 {
        return Err(PathError::NotFound);
    }
    let mut parts: Vec<Vec<u16>> = out[3..].split(|&c| c == BS).filter(|c| !c.is_empty()).map(|c| c.to_vec()).collect();
    for c in rest.split(|&c| is_sep(c)) {
        match c {
            [] | [DOT] => {}
            [DOT, DOT] => {
                parts.pop();
            }
            // A single dot at the end is dropped, more are part of the name.
            [name @ .., DOT] if name.last() != Some(&DOT) => parts.push(name.to_vec()),
            name => parts.push(name.to_vec()),
        }
    }
    out.truncate(3);
    out.extend_from_slice(&parts.join(&BS));
    if rest.last().is_some_and(|&c| is_sep(c)) {
        // A path that ended in a separator keeps it (a directory).
        if out.last() != Some(&BS) {
            out.push(BS);
        }
    } else {
        // Of a last name of only dots and spaces, the separator stays.
        while matches!(out.last(), Some(&DOT) | Some(&SPACE)) {
            out.pop();
        }
    }
    Ok(out)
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
    if full.len() >= 4 && full[0] == BS && full[1] == BS && (full[2] == u16::from(b'?') || full[2] == DOT) {
        nt.extend_from_slice(&full[4..]);
    } else {
        nt.extend_from_slice(&full);
    }
    Ok(nt)
}
