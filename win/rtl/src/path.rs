//! A path as the C runtimes take it apart and put it together
//! (`_splitpath`, `_makepath`): drive, folder, name and extension, in
//! narrow or wide characters.
//!
//! Measured on Windows: the folder keeps its last separator, the extension
//! starts at the last dot after it, even when that dot is the first
//! character (`.x` has no name, `..` is the name `.` and the extension
//! `.`), and only the second character can end a drive.
//!
//! What a path means to the system is in [`dos`].

pub mod dos;
#[cfg(test)]
mod tests;

use alloc::vec::Vec;

/// The parts of a path; together they are the path again.
#[derive(Debug, PartialEq, Eq)]
pub struct Parts<'a, C> {
    /// With its colon.
    pub drive: &'a [C],
    /// With its last separator.
    pub dir: &'a [C],
    pub name: &'a [C],
    /// With its dot.
    pub ext: &'a [C],
}

fn is<C: Copy + PartialEq + From<u8>>(c: C, what: &[u8]) -> bool {
    what.iter().any(|&w| c == C::from(w))
}

/// Takes `path` (without a terminator) apart.
pub fn split<C: Copy + PartialEq + From<u8>>(path: &[C]) -> Parts<'_, C> {
    let (drive, rest) = path.split_at(if path.len() > 1 && is(path[1], b":") { 2 } else { 0 });
    let (dir, file) = rest.split_at(rest.iter().rposition(|&c| is(c, b"\\/")).map_or(0, |i| i + 1));
    let (name, ext) = file.split_at(file.iter().rposition(|&c| is(c, b".")).unwrap_or(file.len()));
    Parts { drive, dir, name, ext }
}

/// Puts a path together: of the drive only its letter counts, the
/// separator after the folder and the dot before the extension are added
/// where they are missing. No terminator.
pub fn join<C: Copy + PartialEq + From<u8>>(parts: &Parts<C>) -> Vec<C> {
    let mut path = Vec::new();
    if let Some(&letter) = parts.drive.first() {
        path.extend([letter, C::from(b':')]);
    }
    path.extend(parts.dir);
    if parts.dir.last().is_some_and(|&c| !is(c, b"\\/")) {
        path.push(C::from(b'\\'));
    }
    path.extend(parts.name);
    if parts.ext.first().is_some_and(|&c| !is(c, b".")) {
        path.push(C::from(b'.'));
    }
    path.extend(parts.ext);
    path
}
