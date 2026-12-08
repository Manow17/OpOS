//! Linguistic comparison: the sort keys of `LCMapString(LCMAP_SORTKEY)`
//! and the order of `CompareString`, as Windows makes them.
//!
//! A Windows sort key has five parts separated by 0x01 and ended by 0x00:
//!
//! 1. primary weights, two bytes per sort element (a script byte and a
//!    weight; `æ` and `ß` are two elements, `ae` and `ss`);
//! 2. a diacritic weight per element (2 = none), trailing 2s left out
//!    (French writes them from the last element back);
//! 3. a case weight per element (2 = lower case or none, 0x12 = upper
//!    case, 0x0E superscripts and ordinals), trailing 2s left out;
//!    NORM_IGNORECASE clears the bits 0x18;
//! 4. (Japanese kana and width weights; empty here);
//! 5. special weights: the hyphen, the apostrophe, the dashes and the
//!    control characters do not take part in the primary order ("word
//!    sort"); each adds `FF`, 0xFF - the number of elements before it,
//!    its weight and 0x12. With SORT_STRINGSORT they are instead primary
//!    weights of script 6, which sorts before every other script.
//!
//! The soft hyphen has no weight at all. Keys compare as bytes, and
//! `CompareString` gives the same order.
//!
//! The weights of U+0001-U+017F and of the other characters of code page
//! 1252 were measured on Windows (`tools/sortkeys`); the Swedish and
//! Spanish tables differ from the default in the letters listed below.
//! Other characters get weights in code-unit order after the Latin letters
//! (Windows orders them by its own tables), two sort elements each so that
//! no two of them compare equal.

use alloc::vec::Vec;
use core::cmp::Ordering;

/// The weights of one character.
#[derive(Clone, Copy, Debug)]
pub(super) enum W {
    /// None at all.
    Ignore,
    /// A special weight (a primary weight of script 6 in string sort).
    Special(u8),
    /// One sort element: script, weight, diacritic, case.
    One([u8; 4]),
    /// Two sort elements (`æ` = `a` `e`).
    Two([u8; 4], [u8; 4]),
}

/// The sort table of a locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// English, German, Italian, Dutch, Portuguese ...
    Default,
    /// The default order, but diacritics weigh from the end of the string
    /// back (`côte` before `coté`).
    French,
    /// `ñ` is a letter of its own after `n`.
    Spanish,
    /// `å`, `ä` and `ö` are letters of their own after `z` (`ø` and `ő`
    /// are `ö`s, `ü` and `ű` are `y`s).
    Swedish,
}

/// What `CompareString` and `LCMapString` take from their flags.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    /// SORT_STRINGSORT.
    pub string_sort: bool,
    /// NORM_IGNORECASE.
    pub ignore_case: bool,
}

fn weight(c: u16, table: Table) -> W {
    let local = match (table, c) {
        (Table::Spanish, 0xD1) => Some([0x0E, 0x73, 0x02, 0x12]),
        (Table::Spanish, 0xF1) => Some([0x0E, 0x73, 0x02, 0x02]),
        (Table::Swedish, 0xC5) => Some([0x0E, 0xAD, 0x02, 0x12]),
        (Table::Swedish, 0xE5) => Some([0x0E, 0xAD, 0x02, 0x02]),
        (Table::Swedish, 0xC4) => Some([0x0E, 0xAF, 0x02, 0x12]),
        (Table::Swedish, 0xE4) => Some([0x0E, 0xAF, 0x02, 0x02]),
        (Table::Swedish, 0xD6) => Some([0x0E, 0xB0, 0x02, 0x12]),
        (Table::Swedish, 0xF6) => Some([0x0E, 0xB0, 0x02, 0x02]),
        (Table::Swedish, 0xD8) => Some([0x0E, 0xB0, 0x1E, 0x12]),
        (Table::Swedish, 0xF8) => Some([0x0E, 0xB0, 0x1E, 0x02]),
        (Table::Swedish, 0xDC) => Some([0x0E, 0xA7, 0x7B, 0x12]),
        (Table::Swedish, 0xFC) => Some([0x0E, 0xA7, 0x7B, 0x02]),
        (Table::Swedish, 0x150) => Some([0x0E, 0xB0, 0x1B, 0x12]),
        (Table::Swedish, 0x151) => Some([0x0E, 0xB0, 0x1B, 0x02]),
        (Table::Swedish, 0x170) => Some([0x0E, 0xA7, 0x1B, 0x12]),
        (Table::Swedish, 0x171) => Some([0x0E, 0xA7, 0x1B, 0x02]),
        _ => None,
    };
    if let Some(e) = local {
        return W::One(e);
    }
    if let Ok(i) = WEIGHTS.binary_search_by_key(&c, |&(k, _)| k) {
        return WEIGHTS[i].1;
    }
    if c == 0 {
        return W::Ignore;
    }
    // Not measured: after the Latin letters (script 0x0E), in code-unit
    // order. Weight bytes cannot be 0 or 1 (the key's separators), so one
    // element of two bytes cannot tell 65536 characters apart. Two elements
    // carry the code unit: its top 4 bits in the script byte (0x10-0x1F),
    // the next 6 and the low 6 bits each plus 2 in the next two bytes.
    let case = if super::ctype1(c) & super::C1_UPPER != 0 { 0x12 } else { 0x02 };
    let part = |bits: u16| 0x02 + (bits & 0x3F) as u8;
    W::Two([0x10 + (c >> 12) as u8, part(c >> 6), 0x02, case], [part(c), 0x02, 0x02, 0x02])
}

/// Windows's best fit for a Latin letter with a diacritic that a code page
/// does not have: the plain letter (`Ā` gives `A`). Derived from the sort
/// weights: the ASCII letter with the same primary weight and case.
pub fn base_letter(c: u16) -> Option<u8> {
    let W::One([0x0E, w, d, case]) = weight(c, Table::Default) else { return None };
    if d == 0x02 {
        return None;
    }
    let base = (b'a'..=b'z').find(|&l| matches!(weight(u16::from(l), Table::Default), W::One([0x0E, x, _, _]) if x == w))?;
    Some(if case & 0x10 != 0 { base.to_ascii_uppercase() } else { base })
}

/// Appends the sort key of `s` to `out`.
pub fn sort_key(s: &[u16], table: Table, flags: Flags, out: &mut Vec<u8>) {
    let mut diac = Vec::new();
    let mut case = Vec::new();
    let mut special = Vec::new();
    let mut elems = 0usize;
    let element = |out: &mut Vec<u8>, diac: &mut Vec<u8>, case: &mut Vec<u8>, e: [u8; 4]| {
        out.extend_from_slice(&e[..2]);
        diac.push(e[2]);
        case.push(e[3]);
    };
    for &c in s {
        match weight(c, table) {
            W::Ignore => {}
            W::Special(w) if flags.string_sort => {
                element(out, &mut diac, &mut case, [0x06, w, 0x02, 0x02]);
                elems += 1;
            }
            W::Special(w) => {
                let pos = 0xFFFF - elems.min(0xFFFF) as u16;
                special.extend_from_slice(&[(pos >> 8) as u8, pos as u8, w, 0x12]);
            }
            W::One(e) => {
                element(out, &mut diac, &mut case, e);
                elems += 1;
            }
            W::Two(a, b) => {
                element(out, &mut diac, &mut case, a);
                element(out, &mut diac, &mut case, b);
                elems += 2;
            }
        }
    }
    let trim = |v: &mut Vec<u8>| {
        while v.last() == Some(&0x02) {
            v.pop();
        }
    };
    if flags.ignore_case {
        // The upper-case bits go; others (superscripts, ordinals) stay.
        for w in &mut case {
            *w &= !0x18;
        }
    }
    if table == Table::French {
        diac.reverse();
    }
    trim(&mut diac);
    trim(&mut case);
    out.push(0x01);
    out.extend_from_slice(&diac);
    out.push(0x01);
    out.extend_from_slice(&case);
    out.push(0x01);
    out.push(0x01);
    out.extend_from_slice(&special);
    out.push(0x00);
}

/// Compares `a` and `b` as `CompareString` does.
pub fn compare(a: &[u16], b: &[u16], table: Table, flags: Flags) -> Ordering {
    let (mut ka, mut kb) = (Vec::new(), Vec::new());
    sort_key(a, table, flags, &mut ka);
    sort_key(b, table, flags, &mut kb);
    ka.cmp(&kb)
}

#[cfg(test)]
mod tests;

include!("collate_table.rs");
