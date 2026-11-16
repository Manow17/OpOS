//! Differential tests: sort keys and comparisons against the host's
//! `LCMapStringEx` and `CompareStringEx`.

use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LCMapStringEx(name: *const u16, flags: u32, src: *const u16, n: i32, dst: *mut u16, m: i32, v: usize, r: usize, h: usize) -> i32;
    fn CompareStringEx(name: *const u16, flags: u32, a: *const u16, na: i32, b: *const u16, nb: i32, v: usize, r: usize, h: usize) -> i32;
}

const LCMAP_SORTKEY: u32 = 0x400;
const NORM_IGNORECASE: u32 = 0x1;
const SORT_STRINGSORT: u32 = 0x1000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn win_flags(f: Flags) -> u32 {
    (if f.string_sort { SORT_STRINGSORT } else { 0 }) | (if f.ignore_case { NORM_IGNORECASE } else { 0 })
}

fn z(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain([0]).collect()
}

fn theirs_key(locale: &str, s: &[u16], f: Flags) -> Vec<u8> {
    let name = wide(locale);
    let mut k = vec![0u8; 1024];
    let s = z(s);
    // SAFETY: valid buffers; the key length is in bytes.
    let n = unsafe { LCMapStringEx(name.as_ptr(), LCMAP_SORTKEY | win_flags(f), s.as_ptr(), -1, k.as_mut_ptr().cast(), k.len() as i32, 0, 0, 0) };
    assert!(n > 0);
    k.truncate(n as usize);
    k
}

fn theirs_cmp(locale: &str, a: &[u16], b: &[u16], f: Flags) -> Ordering {
    let name = wide(locale);
    let (a, b) = (z(a), z(b));
    // SAFETY: valid strings.
    let r = unsafe { CompareStringEx(name.as_ptr(), win_flags(f), a.as_ptr(), -1, b.as_ptr(), -1, 0, 0, 0) };
    assert!(r > 0);
    (r - 2).cmp(&0)
}

const LOCALES: [(&str, Table); 5] = [("en-US", Table::Default), ("fr-FR", Table::French), ("sv-SE", Table::Swedish), ("es-ES", Table::Spanish), ("de-DE", Table::Default)];

const FLAGS: [Flags; 4] = [
    Flags { string_sort: false, ignore_case: false },
    Flags { string_sort: true, ignore_case: false },
    Flags { string_sort: false, ignore_case: true },
    Flags { string_sort: true, ignore_case: true },
];

/// Every measured character: all its keys, alone.
#[test]
fn single_characters_match_windows() {
    let mut bad = Vec::new();
    for &(loc, table) in &LOCALES {
        for &(c, _) in WEIGHTS {
            for f in FLAGS {
                let s = [c];
                let mut ours = Vec::new();
                sort_key(&s, table, f, &mut ours);
                let theirs = theirs_key(loc, &s, f);
                if ours != theirs {
                    bad.push(format!("{loc} U+{c:04X} {f:?}: windows {theirs:02X?} ours {ours:02X?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}

/// Random strings over letters, digits, symbols and the special
/// characters: keys and comparisons.
#[test]
fn random_strings_match_windows() {
    let alphabet: Vec<u16> = "aAbBeEoOsSzZ09 -'.\u{e4}\u{c4}\u{e5}\u{e9}\u{c9}\u{f1}\u{f6}\u{f8}\u{fc}\u{df}\u{e6}\u{153}\u{ad}\u{2013}\u{2019}\u{101}\u{13}".encode_utf16().collect();
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut bad = Vec::new();
    for _ in 0..5000 {
        let mut make = || -> Vec<u16> { (0..next() % 7).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect() };
        let (a, b) = (make(), make());
        let (loc, table) = LOCALES[(next() % 5) as usize];
        let f = FLAGS[(next() % 4) as usize];
        let mut ours = Vec::new();
        sort_key(&a, table, f, &mut ours);
        let theirs = theirs_key(loc, &a, f);
        if ours != theirs {
            bad.push(format!("{loc} key {:?} {f:?}: windows {theirs:02X?} ours {ours:02X?}", String::from_utf16_lossy(&a)));
        }
        let (o, t) = (compare(&a, &b, table, f), theirs_cmp(loc, &a, &b, f));
        if o != t {
            bad.push(format!("{loc} {:?} vs {:?} {f:?}: windows {t:?} ours {o:?}", String::from_utf16_lossy(&a), String::from_utf16_lossy(&b)));
        }
    }
    bad.truncate(40);
    assert!(bad.is_empty(), "differences:\n{}", bad.join("\n"));
}
