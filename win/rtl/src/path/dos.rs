//! What a DOS path means (`RtlGetFullPathName_U` and friends).
//!
//! Measured on Windows 11 (k32ntpath.c):
//! * `/` is a separator like `\`; `.` and `..` are resolved, never above the
//!   root, which is `C:\`, `\\server\share\`, `\\.\` or `\\?\`;
//! * a name that ends in a single dot loses it (`a.\b` is `a\b`; `a..` and
//!   `...` are names), and the whole path the dots and spaces at its end;
//! * `C:x` is relative to the current directory if that is on the drive, else
//!   to its root, and any character can be a drive's letter;
//! * `NUL`, `CON`, `AUX`, `PRN`, `CONIN$`, `CONOUT$`, `COM1` to `COM9` and
//!   `LPT1` to `LPT9` alone are devices, with dots, spaces and colons at the
//!   end or not; with an extension they are files (they were devices until
//!   Windows 11), and in a folder or on a drive only `NUL` is a device.

#[cfg(test)]
mod tests;

use alloc::vec::Vec;
use core::ops::Range;

const BS: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;
const SPACE: u16 = b' ' as u16;

pub fn is_sep(c: u16) -> bool {
    c == BS || c == u16::from(b'/')
}

pub fn upper(c: u16) -> u16 {
    if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
}

/// Whether `path` names nothing: no characters, or only spaces.
pub fn is_blank(path: &[u16]) -> bool {
    path.iter().all(|&c| c == SPACE)
}

/// The forms of a path, with RtlDetermineDosPathNameType_U's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `\\server\share`
    Unc = 1,
    /// `C:\x`
    Absolute,
    /// `C:x`
    OnDrive,
    /// `\x`
    Rooted,
    Relative,
    /// `\\.\x` and `\\?\x`
    Device,
    /// `\\.` and `\\?`
    Devices,
}

pub fn kind(path: &[u16]) -> Kind {
    match path {
        [a, b, rest @ ..] if is_sep(*a) && is_sep(*b) => match rest {
            [c, d, ..] if is_mark(*c) && is_sep(*d) => Kind::Device,
            [c] if is_mark(*c) => Kind::Devices,
            _ => Kind::Unc,
        },
        [a, ..] if is_sep(*a) => Kind::Rooted,
        [_, COLON, c, ..] if is_sep(*c) => Kind::Absolute,
        [_, COLON, ..] => Kind::OnDrive,
        _ => Kind::Relative,
    }
}

/// The third character of a device's path.
fn is_mark(c: u16) -> bool {
    c == DOT || c == u16::from(b'?')
}

/// Where in `path` the name of a DOS device stands, if it means one.
pub fn device(path: &[u16]) -> Option<Range<usize>> {
    let kind = kind(path);
    if matches!(kind, Kind::Unc | Kind::Device | Kind::Devices) {
        return None;
    }
    let after_drive = if matches!(kind, Kind::OnDrive) { 2 } else { 0 };
    let start = path.iter().rposition(|&c| is_sep(c)).map_or(after_drive, |i| i + 1);
    let trimmed = path[start..].iter().rposition(|c| ![DOT, SPACE, COLON].contains(c))? + 1;
    let name = start..start + trimmed;
    (is_nul(&path[name.clone()]) || start == 0 && is_device(&path[name.clone()])).then_some(name)
}

fn is_nul(name: &[u16]) -> bool {
    is_name(name, "NUL")
}

fn is_name(name: &[u16], known: &str) -> bool {
    name.iter().map(|&c| upper(c)).eq(known.encode_utf16())
}

fn is_device(name: &[u16]) -> bool {
    /// The digits, and the superscript ones of Latin-1.
    const PORTS: [Range<u16>; 3] = [0x31..0x3A, 0xB2..0xB4, 0xB9..0xBA];
    match name {
        [port @ .., n] if is_name(port, "COM") || is_name(port, "LPT") => PORTS.iter().any(|p| p.contains(n)),
        _ => ["CON", "AUX", "PRN", "CONIN$", "CONOUT$"].iter().any(|known| is_name(name, known)),
    }
}

/// The length of `path`'s root in a full path: up to where `..` leads.
fn root(path: &[u16]) -> usize {
    let after = |from: usize| path[from..].iter().position(|&c| is_sep(c)).map_or(path.len(), |i| from + i + 1);
    match kind(path) {
        // The server, and the share.
        Kind::Unc => after(after(2)),
        Kind::Device => 4,
        _ => 3.min(path.len()),
    }
}

/// The full path of `path` (without a terminator) in the directory `cwd`,
/// which ends with a backslash. Of a blank path it is empty.
pub fn full(path: &[u16], cwd: &[u16]) -> Vec<u16> {
    if is_blank(path) {
        return Vec::new();
    }
    if let Some(name) = device(path) {
        return [&[BS, BS, DOT, BS][..], &path[name]].concat();
    }
    let whole: Vec<u16> = match kind(path) {
        Kind::Unc | Kind::Absolute | Kind::Device => path.to_vec(),
        Kind::Devices => [path, &[BS]].concat(),
        Kind::Rooted => [&cwd[..root(cwd)], &path[1..]].concat(),
        Kind::Relative => [cwd, path].concat(),
        Kind::OnDrive => {
            let drive = upper(path[0]);
            if cwd.first().is_some_and(|&c| upper(c) == drive) && cwd.get(1) == Some(&COLON) {
                [cwd, &path[2..]].concat()
            } else {
                [&[drive, COLON, BS][..], &path[2..]].concat()
            }
        }
    };
    resolve(&whole, path.last().is_some_and(|&c| is_sep(c)))
}

/// Resolves the names of a path that has its root; `folder` if it was given
/// with a separator at its end, which then stays.
fn resolve(path: &[u16], folder: bool) -> Vec<u16> {
    let root = root(path);
    let mut out: Vec<u16> = Vec::with_capacity(path.len());
    // Of separators that follow each other only those at the start stay.
    for &c in &path[..root] {
        if !is_sep(c) {
            out.push(c);
        } else if out.len() < 3 || out.last() != Some(&BS) {
            out.push(BS);
        }
    }
    let mut parts: Vec<&[u16]> = Vec::new();
    for name in path[root..].split(|&c| is_sep(c)) {
        match name {
            [] | [DOT] => {}
            [DOT, DOT] => {
                parts.pop();
            }
            // A single dot at the end is dropped, more are part of the name.
            [name @ .., DOT] if name.last() != Some(&DOT) => parts.push(name),
            name => parts.push(name),
        }
    }
    out.extend(parts.join(&BS));
    if folder {
        if out.last() != Some(&BS) {
            out.push(BS);
        }
    } else {
        // Of a last name of only dots and spaces, the separator stays.
        while matches!(out.last(), Some(&DOT | &SPACE)) {
            out.pop();
        }
    }
    out
}

/// Where the last name of a full path starts; None if it has none after its
/// root.
pub fn file_part(full: &[u16]) -> Option<usize> {
    let start = full.iter().rposition(|&c| c == BS)? + 1;
    (start < full.len() && start >= root(full)).then_some(start)
}

/// The NT path of `path`, and the length of its last name (0 if it has none
/// after its root). None for a blank path and, as on Windows, for a `NUL`
/// that is not alone. A `\\?\` path is not resolved.
pub fn nt(path: &[u16], cwd: &[u16]) -> Option<(Vec<u16>, usize)> {
    const PREFIX: &[u16] = &[BS, b'?' as u16, b'?' as u16, BS];
    const VERBATIM: &[u16] = &[BS, BS, b'?' as u16, BS];
    const UNC: &[u16] = &[b'U' as u16, b'N' as u16, b'C' as u16, BS];
    let last = |full: &[u16]| file_part(full).map_or(0, |start| full.len() - start);
    if path.starts_with(PREFIX) || path.starts_with(VERBATIM) {
        return Some(([PREFIX, &path[4..]].concat(), last(&[VERBATIM, &path[4..]].concat())));
    }
    let device = device(path);
    if is_blank(path) || device.as_ref().is_some_and(|name| name.start != 0) {
        return None;
    }
    let full = full(path, cwd);
    let nt = match kind(&full) {
        Kind::Unc => [PREFIX, UNC, &full[2..]].concat(),
        Kind::Device => [PREFIX, &full[4..]].concat(),
        _ => [PREFIX, &full[..]].concat(),
    };
    Some((nt, if device.is_some() { 0 } else { last(&full) }))
}
