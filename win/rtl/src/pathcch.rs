//! Paths as text: the work of Windows's `PathCch*` functions, without their
//! buffers. Measured on Windows 11; the tests compare with it.

use alloc::vec::Vec;

/// PATHCCH_*: how a path is written out.
pub mod flag {
    pub const ALLOW_LONG: u32 = 1;
    pub const FORCE_LONG_AWARE: u32 = 2;
    pub const FORCE_NOT_LONG_AWARE: u32 = 4;
    /// Dots at the end stay.
    pub const KEEP_DOTS: u32 = 8;
    /// `\\?\` goes in front, and dots at the end stay.
    pub const EXTENDED: u32 = 0x10;
    pub const TRAILING_SLASH: u32 = 0x20;
    /// `/` counts as `\`, and several as one.
    pub const SLASHES: u32 = 0x40;
}

/// The most units of a path, with its NUL: without `ALLOW_LONG`, and at all.
pub const MAX_PATH: usize = 260;
pub const MAX_LONG: usize = 0x8000;
/// The most units between two `\` without `ALLOW_LONG`.
const MAX_PART: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// No path of the kind that is needed, or flags that go against another.
    Invalid,
    TooLong,
}

const SLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

fn starts(p: &[u16], with: &str) -> bool {
    p.len() >= with.len() && p.iter().zip(with.bytes()).all(|(&c, w)| u8::try_from(c).is_ok_and(|c| c.eq_ignore_ascii_case(&w)))
}

fn has_drive(p: &[u16]) -> bool {
    matches!(*p, [c, colon, ..] if u8::try_from(c).is_ok_and(|c| c.is_ascii_alphabetic()) && colon == u16::from(b':'))
}

/// `\\?\Volume{...}` with a GUID.
fn has_volume(p: &[u16]) -> bool {
    const SHAPE: &[u8] = b"{00000000-0000-0000-0000-000000000000}";
    let fits = |(&c, &s): (&u16, &u8)| if s == b'0' { u8::try_from(c).is_ok_and(|c| c.is_ascii_hexdigit()) } else { c == u16::from(s) };
    starts(p, r"\\?\Volume") && p.len() >= 10 + SHAPE.len() && p[10..].iter().zip(SHAPE).all(fits)
}

/// Where a path begins.
#[derive(Clone, Copy, PartialEq)]
enum Root {
    /// Server and share begin here.
    Unc(usize),
    /// A drive or a volume ends here.
    Drive(usize),
    /// `\` alone.
    Current,
}

fn root(p: &[u16]) -> Option<Root> {
    if starts(p, r"\\?") {
        return match p.get(4..).filter(|_| p[3] == SLASH)? {
            rest if starts(rest, r"UNC\") => Some(Root::Unc(8)),
            rest if has_drive(rest) => Some(Root::Drive(6)),
            _ if has_volume(p) => Some(Root::Drive(48)),
            _ => None,
        };
    }
    match p {
        [SLASH, SLASH, ..] => Some(Root::Unc(2)),
        [SLASH, ..] => Some(Root::Current),
        _ if has_drive(p) => Some(Root::Drive(2)),
        _ => None,
    }
}

/// PathIsUNCEx: where the server's name begins.
pub fn unc(p: &[u16]) -> Option<usize> {
    match root(p) {
        Some(Root::Unc(at)) => Some(at),
        _ => None,
    }
}

/// The end of the part that begins at `from`, and past the `\` behind it.
fn part(p: &[u16], from: usize) -> (usize, usize) {
    let end = p[from..].iter().position(|&c| c == SLASH).map_or(p.len(), |n| from + n);
    (end, p.len().min(end + 1))
}

/// PathCchSkipRoot: where the root ends, its `\` counted.
pub fn skip_root(p: &[u16]) -> Option<usize> {
    Some(match root(p)? {
        Root::Current => 1,
        Root::Drive(end) => end + usize::from(p.get(end) == Some(&SLASH)),
        Root::Unc(at) => {
            let share = part(p, at).1;
            let (end, next) = part(p, share);
            if end == share { share } else { next }
        }
    })
}

/// PathCchIsRoot.
pub fn is_root(p: &[u16]) -> bool {
    match root(p) {
        None => false,
        Some(Root::Current) => p.len() == 1,
        Some(Root::Drive(end)) => p.len() == end + 1 && p[end] == SLASH,
        Some(Root::Unc(at)) => p.len() == at || p.last() != Some(&SLASH) && p[at..].iter().filter(|&&c| c == SLASH).count() <= 1,
    }
}

/// How long the root is when it stands alone: a share goes without its `\`.
fn root_alone(p: &[u16]) -> Option<usize> {
    let end = skip_root(p)?;
    let bare = unc(p).is_some_and(|at| end > at) && p[end - 1] == SLASH;
    Some(end - usize::from(bare))
}

/// PathCchFindExtension: where it begins, or the end.
pub fn extension(p: &[u16]) -> usize {
    match p.iter().rposition(|&c| c == DOT || c == SLASH || c == u16::from(b' ')) {
        Some(at) if p[at] == DOT => at,
        _ => p.len(),
    }
}

/// Whether PathCchAddExtension takes `ext`: one dot, first, and no blank.
pub fn is_extension(ext: &[u16]) -> bool {
    !ext.iter().enumerate().any(|(i, &c)| c == SLASH || c == u16::from(b' ') || c == DOT && i > 0)
}

/// PathCchRemoveBackslash: the length without the `\` at the end.
pub fn without_backslash(p: &[u16]) -> usize {
    p.len() - usize::from(p.last() == Some(&SLASH) && !is_root(p))
}

/// PathCchRemoveFileSpec: the length without the last part.
pub fn without_file(p: &[u16]) -> usize {
    let least = root_alone(p).unwrap_or(0);
    let last = p.iter().rposition(|&c| c == SLASH).unwrap_or(0);
    let doubled = last > 1 && p[last - 1] == SLASH;
    (last - usize::from(doubled)).max(least)
}

/// PathCchStripToRoot: how long the root is.
pub fn to_root(p: &[u16]) -> Option<usize> {
    root_alone(p)
}

/// PathCchStripPrefix: the path without `\\?\`, if it says the same then.
pub fn without_prefix(p: &[u16]) -> Option<Vec<u16>> {
    match root(p)? {
        Root::Unc(8) => Some([&[SLASH, SLASH], &p[8..]].concat()),
        Root::Drive(6) => Some(p[4..].to_vec()),
        _ => None,
    }
}

/// Appends `p` to `out` without its `.` and `..`, and with `slashes` without
/// every `\` behind another, but for a server's two and one of an empty server.
fn fold(out: &mut Vec<u16>, p: &[u16], slashes: bool) {
    // What stands behind `\\?\` is a path of its own.
    let start = if starts(p, r"\\?\") { 4 } else { 0 };
    let whole = start == 0 && out.is_empty();
    out.extend_from_slice(&p[..start]);
    let p = &p[start..];
    let doubled = if whole && unc(p).is_some() { 2 } else { 0 };
    let (mut at, mut behind_slash) = (0, false);
    while at < p.len() {
        let (end, next) = part(p, at);
        let was_slash = core::mem::replace(&mut behind_slash, end == at);
        match &p[at..end] {
            [] => {
                if !(slashes && was_slash && at > doubled) {
                    out.push(SLASH);
                }
                at = next;
            }
            [DOT] => {
                if next == end && !is_root(out) {
                    out.pop();
                }
                at = next;
            }
            [DOT, DOT] => {
                if out.is_empty() || is_root(out) {
                    at = next;
                } else {
                    out.pop();
                    out.truncate(out.iter().rposition(|&c| c == SLASH).unwrap_or(0));
                    at = end;
                }
            }
            name => {
                out.extend_from_slice(name);
                at = end;
            }
        }
    }
}

/// PathCchCanonicalizeEx. (With a `/` in the `\\?\UNC\` in front, Windows has
/// rules of its own.) `aware`: the program takes long paths as they are.
pub fn canonical(p: &[u16], flags: u32, aware: bool) -> Result<Vec<u16>, Error> {
    use flag::*;
    let has = |f| flags & f != 0;
    let forced = has(FORCE_LONG_AWARE) || has(FORCE_NOT_LONG_AWARE);
    if has(FORCE_LONG_AWARE) && has(FORCE_NOT_LONG_AWARE) || forced && !has(ALLOW_LONG) || has(EXTENDED) && has(ALLOW_LONG) {
        return Err(Error::Invalid);
    }
    let bare = without_prefix(p);
    let p = bare.as_deref().unwrap_or(p);
    let slash = |c| if c == u16::from(b'/') && has(SLASHES) { SLASH } else { c };
    let p: Vec<u16> = p.iter().map(|&c| slash(c)).collect();
    let long = has(ALLOW_LONG) || has(EXTENDED);
    if !long && p.split(|&c| c == SLASH).any(|name| name.len() > MAX_PART) {
        return Err(Error::TooLong);
    }
    // Long paths are made with `\\?\` in front, and lose it if they are short.
    let aware = has(FORCE_LONG_AWARE) || aware && !has(FORCE_NOT_LONG_AWARE);
    let (prefix, from) = match root(&p) {
        _ if !has(EXTENDED) && (!has(ALLOW_LONG) || aware) => ("", 0),
        Some(Root::Unc(at)) => (r"\\?\UNC\", at),
        Some(Root::Drive(2)) => (r"\\?\", 0),
        _ => ("", 0),
    };
    let mut out: Vec<u16> = prefix.encode_utf16().collect();
    fold(&mut out, &p[from..], has(SLASHES));
    if !has(KEEP_DOTS) && !has(EXTENDED) && !has(TRAILING_SLASH) {
        while out.last() == Some(&DOT) && out.iter().nth_back(1) != Some(&u16::from(b'*')) {
            out.pop();
        }
    }
    if out.is_empty() || has(TRAILING_SLASH) && out.last() != Some(&SLASH) {
        out.push(SLASH);
    }
    if !has(EXTENDED)
        && !prefix.is_empty()
        && let Some(bare) = without_prefix(&out).filter(|bare| bare.len() < MAX_PATH)
    {
        out = bare;
    }
    if has_drive(&out) && out.len() == 2 {
        out.push(SLASH);
    }
    if out.len() < if long { MAX_LONG } else { MAX_PATH } { Ok(out) } else { Err(Error::TooLong) }
}

/// PathCchCombineEx; None for a path that is null.
pub fn combined(base: Option<&[u16]>, more: Option<&[u16]>, flags: u32, aware: bool) -> Result<Vec<u16>, Error> {
    if base.is_none() && more.is_none() {
        return Err(Error::Invalid);
    }
    let (base, more) = (base.unwrap_or_default(), more.unwrap_or_default());
    if base.is_empty() || more.is_empty() {
        return canonical(&[base, more].concat(), flags, aware);
    }
    match root(more) {
        Some(Root::Current) => joined(&base[..to_root(base).ok_or(Error::Invalid)?], &more[1..], flags, aware),
        None if !starts(more, r"\\") => joined(base, more, flags, aware),
        _ => canonical(more, flags, aware),
    }
}

/// PathCchAppendEx: as [`combined`], but a `\` in front does not lead to the
/// root.
pub fn appended(base: &[u16], more: &[u16], flags: u32, aware: bool) -> Result<Vec<u16>, Error> {
    let more = if root(more) == Some(Root::Current) { &more[1..] } else { more };
    combined(Some(base), Some(more), flags, aware)
}

fn joined(base: &[u16], more: &[u16], flags: u32, aware: bool) -> Result<Vec<u16>, Error> {
    let between: &[u16] = if base.last() == Some(&SLASH) { &[] } else { &[SLASH] };
    canonical(&[base, between, more].concat(), flags, aware)
}

#[cfg(test)]
mod tests;
