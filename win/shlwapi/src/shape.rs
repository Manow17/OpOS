//! Paths made from paths: `.` and `..` worked out, two joined, one relative
//! to another, a long one shortened.
//!
//! Measured on Windows 11 like `parts.rs`. Worth knowing:
//!
//! * no `..` goes above the root, and points at the very end go (`a..` is
//!   `a`), except after a `*`;
//! * PathCombine puts a second path that starts with one `\` on the first
//!   one's root, PathAppend below the whole first path;
//! * the common start of two paths has at least three units where the first
//!   has them (`c:\`), so `\a` and `\a` have 3;
//! * a pattern may end in one `*` or `?`, or in `?.?`, that finds nothing.

use crate::parts::*;
use crate::unit::MAX_PATH;
use alloc::vec::Vec;
use opos_rtl::nls::upper;

const STAR: u16 = b'*' as u16;
const ANY: u16 = b'?' as u16;

/// `s` with a `\` at its end; the empty path stays empty.
pub fn with_backslash(s: &[u16]) -> Vec<u16> {
    let mut out = s.to_vec();
    if s.last().is_some_and(|&c| c != BACKSLASH) {
        out.push(BACKSLASH);
    }
    out
}

/// The path without `.`, `..` and `\\?\`. None if it gets too long.
pub fn canonical(s: &[u16]) -> Option<Vec<u16>> {
    let mut out = Vec::with_capacity(s.len() + 2);
    let mut rest = s;
    if is_unc(s) {
        out.extend([BACKSLASH; 2]);
        rest = &s[server_at(s)..];
    } else if let Some(at) = drive_at(s) {
        rest = &s[at..];
    }
    while !rest.is_empty() {
        let end = next_backslash(rest, 0).unwrap_or(rest.len());
        let after = (end + 1).min(rest.len());
        if rest[..end] == [POINT] {
            if end == rest.len() && out.last() == Some(&BACKSLASH) && !is_root(&out) {
                out.pop();
            }
            rest = &rest[after..];
        } else if rest[..end] == [POINT, POINT] {
            if out.is_empty() || is_root(&out) {
                rest = &rest[after..];
            } else {
                // The `\` before the component goes with it; the one after
                // the `..` comes in its place.
                out.truncate(last_backslash(&out[..out.len() - 1], 0).unwrap_or(0));
                rest = &rest[end..];
            }
        } else {
            out.extend(&rest[..after]);
            rest = &rest[after..];
        }
    }
    while out.last() == Some(&POINT) && out.iter().nth_back(1) != Some(&STAR) {
        out.pop();
    }
    if out.is_empty() || out.len() == 2 && out[1] == COLON {
        out.push(BACKSLASH);
    }
    (out.len() < MAX_PATH).then_some(out)
}

/// The path's root alone: `c:\`, `\\server\share`, `c:` of `c:x`.
pub fn root(s: &[u16]) -> Option<Vec<u16>> {
    let end = skip_root(s).or_else(|| drive_at(s).map(|at| at + 2))?;
    let mut out = s[..end].to_vec();
    if is_unc(s) && end > server_at(s) && out[end - 1] == BACKSLASH {
        out.pop();
    }
    Some(out)
}

/// PathCombine: `more` seen from the folder `path`.
pub fn combined(path: &[u16], more: &[u16]) -> Option<Vec<u16>> {
    let from_root = more.first() == Some(&BACKSLASH) && more.get(1) != Some(&BACKSLASH);
    if more.is_empty() {
        return canonical(path);
    }
    if path.is_empty() || !is_relative(more) && !from_root {
        return canonical(more);
    }
    let (start, more) = if from_root { (root(path)?, &more[1..]) } else { (path.to_vec(), more) };
    let mut whole = with_backslash(&start);
    whole.extend(more);
    canonical(&whole)
}

/// PathAppend: `more` below `path`, unless it names a share.
pub fn appended(path: &[u16], more: &[u16]) -> Option<Vec<u16>> {
    let lead = if is_unc(more) { 0 } else { more.iter().take_while(|&&c| c == BACKSLASH).count() };
    combined(path, &more[lead..])
}

/// PathRemoveFileSpec: how much of the path stays.
pub fn folder_end(s: &[u16]) -> usize {
    let leading = s.iter().take(2).take_while(|&&c| c == BACKSLASH).count();
    // A path that only looks like a long one has one `\` to keep.
    let lead = match drive_at(s) {
        Some(at) => at.max(leading),
        None if leading == 2 && s.get(2) == Some(&ANY) && !is_unc(s) => 1,
        None => leading,
    };
    let mut keep = lead;
    if lead != 1 && s.len() > lead + 1 && is_letter(s[lead]) && s[lead + 1] == COLON {
        keep += 2;
        // After `\\` the drive's `\` is a separator like any other.
        if lead != 2 && s.get(keep) == Some(&BACKSLASH) {
            keep += 1;
        }
    }
    let Some(end) = last_backslash(s, keep) else { return keep };
    if end == 2 && keep == 2 {
        return if s.len() > 3 { 3 } else { 2 };
    }
    if end > keep && s[end - 1] == BACKSLASH { end - 1 } else { end }
}

/// PathCommonPrefix: how many units of `a` start both paths, in whole
/// components.
pub fn common(a: &[u16], b: &[u16]) -> usize {
    if a.is_empty() || b.is_empty() || is_unc(a) != is_unc(b) {
        return 0;
    }
    let mut i = if is_unc(a) { 2 } else { 0 };
    let mut common = 0;
    let ends = |s: &[u16], i: usize| s.get(i).is_none_or(|&c| c == BACKSLASH);
    loop {
        if ends(a, i) && ends(b, i) {
            common = i;
        }
        match (a.get(i), b.get(i)) {
            (Some(&x), Some(&y)) if upper(x) == upper(y) => i += 1,
            _ => break,
        }
    }
    // The root of a drive has its `\`.
    if common == 2 { 3 } else { common }
}

/// PathRelativePathTo: `to` as seen from the folder `from`.
pub fn relative_to(from: &[u16], to: &[u16]) -> Option<Vec<u16>> {
    let mut start = common(from, to);
    if start == 0 {
        // `c:name`, on the drive of `from`, counts as in its root.
        let drive = |s: &[u16]| drive_at(s).map(|_| upper(s[0]));
        if drive(to).is_none() || drive(from) != drive(to) || to.contains(&BACKSLASH) {
            return None;
        }
        start = 3;
    }
    let drive = drive_at(to).is_some() && to.len() <= 3;
    if to.len() <= start && !drive {
        // The target is a folder above, or this one: by its own name.
        start = last_backslash(to, 0).filter(|&i| i > 1)?;
    }
    let ups = from.get(start..).unwrap_or(&[]).split(|&c| c == BACKSLASH).filter(|part| !part.is_empty()).count();
    let mut out = Vec::new();
    for _ in 0..ups {
        out.extend(if out.is_empty() { &[POINT, POINT][..] } else { &[BACKSLASH, POINT, POINT] });
    }
    if ups == 0 {
        out.push(POINT);
    }
    let rest = to.get(start..).unwrap_or(&[]);
    if rest.first().is_some_and(|&c| c != BACKSLASH) {
        // The `\` in front (or what is there after a drive: `c:name`).
        out.push(to[start - 1]);
    }
    out.extend(rest);
    Some(out)
}

/// PathCompactPathEx: the path in at most `size - 1` units, its middle and
/// then its name's end left out for `...`. `size` is not 0.
pub fn compact(s: &[u16], size: usize) -> Vec<u16> {
    const DOTS: [u16; 3] = [POINT; 3];
    if s.len() + 1 < size {
        return s.to_vec();
    }
    // A name cut to `room` units.
    let cut = |name: &[u16], room: usize| {
        let mut out = if room < 3 { Vec::new() } else { name[..room - 3].to_vec() };
        out.extend(&DOTS[..room.min(3)]);
        out
    };
    let (room, at) = (size - 1, file_name(s));
    if at == 0 || room <= 3 {
        return cut(if at == 0 { s } else { &[] }, room);
    }
    let name = &s[at..];
    let left = room - 4;
    let name = if left == 1 || name.len() > left { cut(name, left) } else { name.to_vec() };
    let mut out = s[..left - name.len()].to_vec();
    out.extend(DOTS);
    out.push(s.iter().copied().rfind(|&c| matches!(c, BACKSLASH | SLASH)).unwrap_or(BACKSLASH));
    out.extend(name);
    out
}

/// PathMatchSpec: whether the whole name fits one pattern.
pub fn fits(name: &[u16], pattern: &[u16]) -> bool {
    let wild = |c: u16| matches!(c, STAR | ANY);
    let Some((&first, rest)) = pattern.split_first() else { return name.is_empty() };
    if name.is_empty() {
        return matches!(*pattern, [c] if wild(c)) || matches!(*pattern, [a, POINT, b] if wild(a) && wild(b));
    }
    if first == STAR {
        // `*.*` fits names without a point, too.
        return rest.is_empty() || *rest == [POINT, STAR] || (0..name.len()).any(|i| fits(&name[i..], rest));
    }
    (first == ANY || upper(first) == upper(name[0])) && fits(&name[1..], rest)
}

/// The patterns of a list with `;` between them; one at its end is none.
pub fn patterns(list: &[u16]) -> impl Iterator<Item = &[u16]> {
    const SEMICOLON: u16 = b';' as u16;
    let list = list.strip_suffix(&[SEMICOLON]).unwrap_or(list);
    list.split(|&c| c == SEMICOLON)
}

/// Without the spaces at its start.
pub fn without_lead(s: &[u16]) -> &[u16] {
    &s[s.iter().take_while(|&&c| c == SPACE).count()..]
}

/// PathUndecorate: the name without a `[number]` before its extension.
pub fn undecorated(s: &[u16]) -> Option<Vec<u16>> {
    let (open, close) = (u16::from(b'['), u16::from(b']'));
    let extension = extension(s);
    let inside = s[..extension].strip_suffix(&[close])?;
    let digits = inside.iter().rev().take_while(|&&c| (0x30..0x3A).contains(&c)).count();
    let at = (inside.len() - digits).checked_sub(1)?;
    if s[at] != open || at <= file_name(s) {
        return None;
    }
    Some([&s[..at], &s[extension..]].concat())
}
