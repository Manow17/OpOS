//! Every function against this PC's Windows, with paths made of the parts that
//! it looks for.

use super::*;
use std::string::String;
use std::{format, vec};

const TOO_LONG: i32 = 0x8007_00CE_u32 as i32;
const INVALID: i32 = 0x8007_0057_u32 as i32;
const ROOM: usize = MAX_LONG;

#[link(name = "kernelbase", kind = "raw-dylib")]
unsafe extern "system" {
    fn PathCchSkipRoot(p: *const u16, end: *mut *const u16) -> i32;
    fn PathCchIsRoot(p: *const u16) -> i32;
    fn PathIsUNCEx(p: *const u16, server: *mut *const u16) -> i32;
    fn PathCchFindExtension(p: *const u16, room: usize, at: *mut *const u16) -> i32;
    fn PathCchRemoveBackslash(p: *mut u16, room: usize) -> i32;
    fn PathCchRemoveFileSpec(p: *mut u16, room: usize) -> i32;
    fn PathCchStripPrefix(p: *mut u16, room: usize) -> i32;
    fn PathCchStripToRoot(p: *mut u16, room: usize) -> i32;
    fn PathCchCanonicalizeEx(out: *mut u16, room: usize, p: *const u16, flags: u32) -> i32;
    fn PathCchCombineEx(out: *mut u16, room: usize, base: *const u16, more: *const u16, flags: u32) -> i32;
    fn PathCchAppendEx(p: *mut u16, room: usize, more: *const u16, flags: u32) -> i32;
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn ended(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn show(p: &[u16]) -> String {
    String::from_utf16_lossy(p)
}

/// What a function that works in place makes of `p`, and its answer.
fn changed(p: &str, f: unsafe extern "system" fn(*mut u16, usize) -> i32) -> (String, i32) {
    let mut b = ended(p);
    b.resize(400, 0);
    // SAFETY: the buffer and its size.
    let r = unsafe { f(b.as_mut_ptr(), b.len()) };
    (show(b.split(|&c| c == 0).next().unwrap()), r)
}

fn text(ours: Result<Vec<u16>, Error>) -> Result<String, i32> {
    ours.map(|p| show(&p)).map_err(|e| if e == Error::Invalid { INVALID } else { TOO_LONG })
}

/// What a function that fills a buffer writes.
fn written(f: impl FnOnce(*mut u16) -> i32, start: &str) -> Result<String, i32> {
    let mut b = ended(start);
    b.resize(ROOM, 0);
    let r = f(b.as_mut_ptr());
    if r < 0 { Err(r) } else { Ok(show(b.split(|&c| c == 0).next().unwrap())) }
}

fn place(p: &[u16], at: *const u16) -> Option<usize> {
    (!at.is_null()).then(|| (at as usize - p.as_ptr() as usize) / 2)
}

fn check(p: &str) {
    let (own, z) = (units(p), ended(p));
    let (mut end, mut server, mut ext) = (core::ptr::null(), core::ptr::null(), core::ptr::null());
    // SAFETY: a NUL-terminated string and places for the answers.
    unsafe {
        PathCchSkipRoot(z.as_ptr(), &mut end);
        PathIsUNCEx(z.as_ptr(), &mut server);
        PathCchFindExtension(z.as_ptr(), 300, &mut ext);
        assert_eq!(is_root(&own), PathCchIsRoot(z.as_ptr()) != 0, "is root {p}");
    }
    assert_eq!(skip_root(&own), place(&z, end), "root of {p}");
    assert_eq!(unc(&own), place(&z, server), "server of {p}");
    assert_eq!(Some(extension(&own)), place(&z, ext), "extension of {p}");
    assert_eq!(show(&own[..without_backslash(&own)]), changed(p, PathCchRemoveBackslash).0, "backslash of {p}");
    assert_eq!(show(&own[..without_file(&own)]), changed(p, PathCchRemoveFileSpec).0, "file of {p}");
    assert_eq!(show(&without_prefix(&own).unwrap_or(own.clone())), changed(p, PathCchStripPrefix).0, "prefix of {p}");
    assert_eq!(show(&own[..to_root(&own).unwrap_or(0)]), changed(p, PathCchStripToRoot).0, "to root {p}");
    for flags in [0, 3, 5, 8, 0x10, 0x20, 0x40, 0x65, 0x70] {
        // Where `..` goes back into `\\?\` itself, Windows shows what stood there
        // before.
        if flags & 5 == 5 && canonical(&own, flags & !5 | 0x10, true).is_ok_and(|p| [r"\\?", r"\\?\", r"\\?\UNC"].map(units).contains(&p)) {
            continue;
        }
        if flags & 0x40 != 0 && p.starts_with(r"\\?") && p.chars().take(8).any(|c| c == '/') {
            continue;
        }
        // SAFETY: a buffer of `ROOM`, a NUL-terminated string.
        let theirs = written(|out| unsafe { PathCchCanonicalizeEx(out, ROOM, z.as_ptr(), flags) }, "");
        assert_eq!(text(canonical(&own, flags, true)), theirs, "canonical {p}, {flags:x}");
    }
}

/// All paths of up to `most` of `parts`.
fn paths(parts: &[&str], most: u32) -> impl Iterator<Item = String> {
    (0..=most).flat_map(move |n| (0..parts.len().pow(n)).map(move |i| (0..n).map(|k| parts[i / parts.len().pow(k) % parts.len()]).collect()))
}

const PARTS: [&str; 9] = ["\\", ".", "..", "a", "C:", "/", "*", " ", "b.c"];

#[test]
fn short_paths_match() {
    paths(&PARTS, 5).for_each(|p| check(&p));
}

#[test]
fn prefixed_paths_match() {
    let volume = r"\\?\Volume{01234567-89ab-cdef-0123-456789ABCDEF}";
    for prefix in [r"\\?\", r"\\.\", r"\\?\C:", r"\\?\UNC", r"\\?\unc\", r"\\", r"\\s\h", volume, &volume[..47], "C:\\a\\", r"\\?", r"\??\"] {
        for rest in paths(&PARTS[..6], 4) {
            check(&format!("{prefix}{rest}"));
        }
    }
}

#[test]
fn two_paths_match() {
    let all: Vec<String> = paths(&PARTS[..6], 3).chain([r"\\s\h\x", r"\\?\C:\a", r"\\?\UNC\s\h\x", r"\\?\a"].map(String::from)).collect();
    for base in all.iter().step_by(3) {
        for more in &all {
            let (a, b) = (ended(base), ended(more));
            for flags in [0, 0x40] {
                // SAFETY: a buffer of `ROOM`, NUL-terminated strings, here and below.
                let theirs = written(|out| unsafe { PathCchCombineEx(out, 300, a.as_ptr(), b.as_ptr(), flags) }, "");
                assert_eq!(text(combined(Some(&units(base)), Some(&units(more)), flags, true)), theirs, "{base} and {more}, {flags:x}");
                let theirs = written(|out| unsafe { PathCchAppendEx(out, 300, b.as_ptr(), flags) }, base);
                assert_eq!(text(appended(&units(base), &units(more), flags, true)), theirs, "{base} with {more}, {flags:x}");
            }
        }
    }
}

#[test]
fn long_paths_match() {
    for start in ["C:\\", "\\", "", r"\\s\h\", r"\\?\C:\", r"\\?\UNC\s\h\", r"\\?\a\"] {
        for part in [vec!['b'; 400], "bbbbbbbbb\\".chars().cycle().take(400).collect()] {
            for n in 240..280 {
                let p: String = start.chars().chain(part.iter().copied().take(n)).collect();
                for flags in 0..32 {
                    let z = ended(&p);
                    // SAFETY: as above.
                    let theirs = written(|out| unsafe { PathCchCanonicalizeEx(out, ROOM, z.as_ptr(), flags) }, "");
                    // (Whether this program takes long paths is not asked: 1 alone is left out.)
                    if flags & 7 != 1 {
                        assert_eq!(text(canonical(&units(&p), flags, true)), theirs, "{start} and {n}, {flags:x}");
                    }
                }
            }
        }
    }
}
