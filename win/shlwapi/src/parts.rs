//! The parts of a path: where its root ends, where its last component and
//! its extension start.
//!
//! Every rule was measured on Windows 11 over all strings of up to six of
//! the characters that matter (`a \ : . space /`), also after `\\?\`,
//! `\\?\UNC\`, `c:\` and `\\a\`. Worth knowing:
//!
//! * `/` separates nothing except for the file name;
//! * a point after the last `\` or space starts the extension;
//! * `\\?` that is neither `\\?\c:` nor `\\?\UNC\` is no root at all;
//! * a second `:` in a component is part of the name again.

use opos_shelltext::same;

pub const BACKSLASH: u16 = b'\\' as u16;
pub const SLASH: u16 = b'/' as u16;
pub const COLON: u16 = b':' as u16;
pub const POINT: u16 = b'.' as u16;
pub const SPACE: u16 = b' ' as u16;
pub const QUOTE: u16 = b'"' as u16;
const QUESTION: u16 = b'?' as u16;

/// `\\?\`.
const LONG: [u16; 4] = [BACKSLASH, BACKSLASH, QUESTION, BACKSLASH];
/// What follows it in a share's long path.
const UNC: [u16; 3] = [b'U' as u16, b'N' as u16, b'C' as u16];

/// Whether an ASCII letter.
pub fn is_letter(c: u16) -> bool {
    u8::try_from(c).is_ok_and(|c| c.is_ascii_alphabetic())
}

/// Whether the path starts with `\\?\UNC\`.
fn is_long_unc(s: &[u16]) -> bool {
    s.len() >= 8 && s.starts_with(&LONG) && s[7] == BACKSLASH && same(&s[4..7], &UNC)
}

/// Where the drive's letter is: at the start or after `\\?\`.
pub fn drive_at(s: &[u16]) -> Option<usize> {
    let at = if s.starts_with(&LONG) { 4 } else { 0 };
    (s.len() >= at + 2 && is_letter(s[at]) && s[at + 1] == COLON).then_some(at)
}

/// Whether the path names a share: `\\` with no `?` after it, or `\\?\UNC\`.
pub fn is_unc(s: &[u16]) -> bool {
    s.starts_with(&[BACKSLASH, BACKSLASH]) && (s.get(2) != Some(&QUESTION) || is_long_unc(s))
}

/// Whether the path starts `\\?` and names nothing that has a root.
fn is_odd(s: &[u16]) -> bool {
    s.starts_with(&LONG[..3]) && !is_unc(s) && drive_at(s).is_none()
}

/// Where the server's name of a share's path starts.
pub fn server_at(s: &[u16]) -> usize {
    if is_long_unc(s) { 8 } else { 2 }
}

/// How many `\` follow the server's start.
pub fn unc_depth(s: &[u16]) -> usize {
    s[server_at(s)..].iter().filter(|&&c| c == BACKSLASH).count()
}

/// The place of the next `\` from `from` on.
pub fn next_backslash(s: &[u16], from: usize) -> Option<usize> {
    s[from..].iter().position(|&c| c == BACKSLASH).map(|i| from + i)
}

/// The place of the last `\` from `from` on.
pub fn last_backslash(s: &[u16], from: usize) -> Option<usize> {
    s.get(from..)?.iter().rposition(|&c| c == BACKSLASH).map(|i| from + i)
}

/// What follows the root: `c:\`, `\`, `\\server\share\`.
pub fn skip_root(s: &[u16]) -> Option<usize> {
    if s.is_empty() || is_odd(s) {
        return None;
    }
    if is_unc(s) {
        let Some(server_end) = next_backslash(s, server_at(s)) else { return Some(s.len()) };
        let share = server_end + 1;
        if s.get(share) == Some(&BACKSLASH) {
            return Some(share);
        }
        return Some(next_backslash(s, share).map_or(s.len(), |i| i + 1));
    }
    if s[0] == BACKSLASH && !s.starts_with(&LONG) {
        return Some(1);
    }
    let at = drive_at(s)?;
    if s.get(at + 2) == Some(&BACKSLASH) {
        return Some(at + 3);
    }
    (at != 0).then_some(at + 2)
}

/// Whether the path is a root: `\`, `c:\`, `\\server` or `\\server\share`.
pub fn is_root(s: &[u16]) -> bool {
    if s == [BACKSLASH] {
        return true;
    }
    if is_unc(s) {
        return unc_depth(s) == 0 || unc_depth(s) == 1 && s[s.len() - 1] != BACKSLASH;
    }
    drive_at(s).is_some_and(|at| s[at + 2..] == [BACKSLASH])
}

/// Whether the path starts neither with `\` nor with a drive.
pub fn is_relative(s: &[u16]) -> bool {
    !(s.starts_with(&[BACKSLASH]) || s.len() > 1 && is_letter(s[0]) && s[1] == COLON)
}

/// Where the last component starts. A separator that nothing follows
/// belongs to the component before it.
pub fn file_name(s: &[u16]) -> usize {
    let (mut name, mut component, mut colons) = (0, 0, 0);
    for (i, &c) in s.iter().enumerate() {
        let last = matches!(s.get(i + 1), None | Some(&(BACKSLASH | SLASH)));
        if matches!(c, BACKSLASH | SLASH) {
            if !last {
                (name, component, colons) = (i + 1, i + 1, 0);
            }
        } else if c == COLON {
            colons += 1;
            if colons > 1 {
                name = component;
            } else if !last {
                name = i + 1;
            }
        }
    }
    name
}

/// Where the extension's point is, or the path's end.
pub fn extension(s: &[u16]) -> usize {
    match s.iter().rposition(|&c| matches!(c, POINT | BACKSLASH | SPACE)) {
        Some(i) if s[i] == POINT => i,
        _ => s.len(),
    }
}

/// What follows the first component.
pub fn next_component(s: &[u16]) -> Option<usize> {
    if s.is_empty() {
        return None;
    }
    let Some(i) = next_backslash(s, 0) else { return Some(s.len()) };
    Some(if s.get(i + 1) == Some(&BACKSLASH) { i + 2 } else { i + 1 })
}

/// Where a command line's arguments start: after the first spaces outside
/// quotes.
pub fn arguments(s: &[u16]) -> usize {
    let mut quoted = false;
    for (i, &c) in s.iter().enumerate() {
        if c == QUOTE {
            quoted = !quoted;
        } else if c == SPACE && !quoted {
            return i + s[i..].iter().take_while(|&&c| c == SPACE).count();
        }
    }
    s.len()
}

/// Whether the text starts with a scheme: two or more letters, digits,
/// `+`, `-`, `.` and a `:`. Where its `:` is.
pub fn scheme(s: &[u16]) -> Option<usize> {
    let end = s.iter().position(|&c| c == COLON)?;
    let part = |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c));
    (end > 1 && s[..end].iter().all(part)).then_some(end)
}

/// Whether a name does not fit in 8.3: a space, more than eight characters,
/// more than three after the point, a second point.
pub fn is_long_name(s: &[u16]) -> bool {
    let mut parts = s.split(|&c| c == POINT);
    let base = parts.next().map_or(0, <[u16]>::len);
    let extension = parts.next().map_or(0, <[u16]>::len);
    s.contains(&SPACE) || base > 8 || extension > 3 || parts.next().is_some()
}
