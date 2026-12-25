//! Other ways to write a text: what FoldString makes of it.
//!
//! The marks, digits and width forms are Windows's for the ranges measured
//! (`fold/table.rs`, and the lists here); compatibility characters elsewhere,
//! such as those of Arabic and the CJK radicals, stay as they are.

mod table;

use alloc::vec::Vec;
use table::{COMPOSED, HALFWIDTH_KANA};

/// First and last character of a run of digits, and the first one's value.
const DIGITS: &[(u16, u16, u8)] = &[
    (0x00B2, 0x00B3, 2),
    (0x00B9, 0x00B9, 1),
    (0x0660, 0x0669, 0),
    (0x06F0, 0x06F9, 0),
    (0x07C0, 0x07C9, 0),
    (0x0966, 0x096F, 0),
    (0x09E6, 0x09EF, 0),
    (0x0A66, 0x0A6F, 0),
    (0x0AE6, 0x0AEF, 0),
    (0x0B66, 0x0B6F, 0),
    (0x0BE6, 0x0BEF, 0),
    (0x0C66, 0x0C6F, 0),
    (0x0C78, 0x0C7B, 0),
    (0x0C7C, 0x0C7E, 1),
    (0x0CE6, 0x0CEF, 0),
    (0x0D66, 0x0D6F, 0),
    (0x0E50, 0x0E59, 0),
    (0x0ED0, 0x0ED9, 0),
    (0x0F20, 0x0F29, 0),
    (0x1040, 0x1049, 0),
    (0x1090, 0x1099, 0),
    (0x1369, 0x1371, 1),
    (0x17E0, 0x17E9, 0),
    (0x1810, 0x1819, 0),
    (0x1946, 0x194F, 0),
    (0x19D0, 0x19D9, 0),
    (0x19DA, 0x19DA, 1),
    (0x1A80, 0x1A89, 0),
    (0x1A90, 0x1A99, 0),
    (0x1B50, 0x1B59, 0),
    (0x1BB0, 0x1BB9, 0),
    (0x1C40, 0x1C49, 0),
    (0x1C50, 0x1C59, 0),
    (0x2070, 0x2070, 0),
    (0x2074, 0x2079, 4),
    (0x2080, 0x2089, 0),
    (0x2460, 0x2468, 1),
    (0x2474, 0x247C, 1),
    (0x2488, 0x2490, 1),
    (0x24EA, 0x24EA, 0),
    (0x24F5, 0x24FD, 1),
    (0x24FF, 0x24FF, 0),
    (0x2776, 0x277E, 1),
    (0x2780, 0x2788, 1),
    (0x278A, 0x2792, 1),
    (0x3007, 0x3007, 0),
    (0x3021, 0x3029, 1),
    (0xA620, 0xA629, 0),
    (0xA8D0, 0xA8D9, 0),
    (0xA8E0, 0xA8E9, 0),
    (0xA900, 0xA909, 0),
    (0xA9D0, 0xA9D9, 0),
    (0xAA50, 0xAA59, 0),
    (0xABF0, 0xABF9, 0),
    (0xFF10, 0xFF19, 0),
];

/// MAP_EXPAND_LIGATURES: Latin and Hebrew ones.
const LIGATURES: &[(u16, &str)] = &[
    (0x00C6, "AE"),
    (0x00DE, "TH"),
    (0x00DF, "ss"),
    (0x00E6, "ae"),
    (0x00FE, "th"),
    (0x0132, "IJ"),
    (0x0133, "ij"),
    (0x0152, "OE"),
    (0x0153, "oe"),
    (0x01C4, "D\u{17D}"),
    (0x01C5, "D\u{17E}"),
    (0x01C6, "d\u{17E}"),
    (0x01C7, "LJ"),
    (0x01C8, "Lj"),
    (0x01C9, "lj"),
    (0x01CA, "NJ"),
    (0x01CB, "Nj"),
    (0x01CC, "nj"),
    (0x01E2, "\u{100}\u{112}"),
    (0x01E3, "\u{101}\u{113}"),
    (0x01F1, "DZ"),
    (0x01F2, "Dz"),
    (0x01F3, "dz"),
    (0x01FC, "\u{C1}\u{C9}"),
    (0x01FD, "\u{E1}\u{E9}"),
    (0x0238, "Db"),
    (0x0239, "Qp"),
    (0x02A9, "fn"),
    (0x02AA, "ls"),
    (0x02AB, "lz"),
    (0x05F0, "\u{5D5}\u{5D5}"),
    (0x05F1, "\u{5D5}\u{5D9}"),
    (0x05F2, "\u{5D9}\u{5D9}"),
    (0xFB00, "ff"),
    (0xFB01, "fi"),
    (0xFB02, "fl"),
    (0xFB03, "ffi"),
    (0xFB04, "ffl"),
    (0xFB05, "\u{17F}t"),
    (0xFB06, "st"),
];

/// MAP_FOLDCZONE's other characters below U+0100 and above U+FFDF.
const COMPATIBLE: &[(u16, &str)] = &[
    (0x00A0, " "),
    (0x00A8, " \u{308}"),
    (0x00AA, "a"),
    (0x00AF, " \u{304}"),
    (0x00B2, "2"),
    (0x00B3, "3"),
    (0x00B4, " \u{301}"),
    (0x00B5, "\u{3BC}"),
    (0x00B8, " \u{327}"),
    (0x00B9, "1"),
    (0x00BA, "o"),
    (0x00BC, "1\u{2044}4"),
    (0x00BD, "1\u{2044}2"),
    (0x00BE, "3\u{2044}4"),
    (0xFB00, "ff"),
    (0xFB01, "fi"),
    (0xFB02, "fl"),
    (0xFB03, "ffi"),
    (0xFB04, "ffl"),
    (0xFF5F, "\u{2985}"),
    (0xFF60, "\u{2986}"),
    (0xFFE0, "¢"),
    (0xFFE1, "£"),
    (0xFFE2, "¬"),
    (0xFFE3, " \u{304}"),
    (0xFFE4, "¦"),
    (0xFFE5, "¥"),
    (0xFFE6, "₩"),
];

/// Appends what `list` has for `c`, or `c` itself.
fn mapped(list: &[(u16, &str)], c: u16, out: &mut Vec<u16>) {
    match list.binary_search_by_key(&c, |e| e.0) {
        Ok(i) => out.extend(list[i].1.encode_utf16()),
        Err(_) => out.push(c),
    }
}

/// MAP_EXPAND_LIGATURES.
pub fn expand_ligatures(s: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    s.iter().for_each(|&c| mapped(LIGATURES, c, &mut out));
    out
}

/// MAP_FOLDDIGITS.
pub fn fold_digits(s: &[u16]) -> Vec<u16> {
    let digit = |c: u16| {
        let run = DIGITS.iter().find(|r| (r.0..=r.1).contains(&c))?;
        Some(u16::from(b'0' + run.2) + c - run.0)
    };
    s.iter().map(|&c| digit(c).unwrap_or(c)).collect()
}

/// MAP_FOLDCZONE.
pub fn fold_compatible(s: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        match c {
            0xFF01..=0xFF5E => out.push(c - 0xFEE0),
            0xFF61..=0xFF9F => out.push(HALFWIDTH_KANA[usize::from(c - 0xFF61)]),
            _ => mapped(COMPATIBLE, c, &mut out),
        }
    }
    out
}

/// The order in which marks are written after their letter (Unicode's
/// combining class); 0 for what is no mark.
fn class(c: u16) -> u8 {
    match c {
        0x0334..=0x0338 => 1,
        0x3099 | 0x309A => 8,
        0x0321 | 0x0322 | 0x0327 | 0x0328 => 202,
        0x031B => 216,
        0x0316..=0x0319 | 0x031C..=0x0320 | 0x0323..=0x0326 | 0x0329..=0x0333 => 220,
        0x0315 | 0x031A => 232,
        0x0345 => 240,
        0x0300..=0x0344 => 230,
        _ => 0,
    }
}

/// The syllables of Korean are numbered by their two or three letters.
mod hangul {
    pub const SYLLABLES: u16 = 0xAC00;
    pub const LAST_SYLLABLE: u16 = 0xD7A3;
    pub const LEADS: u16 = 0x1100;
    pub const VOWELS: u16 = 0x1161;
    /// One before the first tail: 0 is a syllable without one.
    pub const TAILS: u16 = 0x11A7;
    pub const LEAD_COUNT: u16 = 19;
    pub const VOWEL_COUNT: u16 = 21;
    pub const TAIL_COUNT: u16 = 28;
}

fn decompose_one(c: u16, out: &mut Vec<u16>) {
    use hangul::*;
    if (SYLLABLES..=LAST_SYLLABLE).contains(&c) {
        let n = c - SYLLABLES;
        out.push(LEADS + n / (VOWEL_COUNT * TAIL_COUNT));
        out.push(VOWELS + n / TAIL_COUNT % VOWEL_COUNT);
        if !n.is_multiple_of(TAIL_COUNT) {
            out.push(TAILS + n % TAIL_COUNT);
        }
        return;
    }
    match COMPOSED.binary_search_by_key(&c, |e| e.0) {
        Ok(i) => {
            let (_, letter, mark) = COMPOSED[i];
            decompose_one(letter, out);
            if mark != 0 {
                out.push(mark);
            }
        }
        Err(_) => out.push(c),
    }
}

/// MAP_COMPOSITE: letters and marks apart, the marks in their order.
pub fn decompose(s: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    s.iter().for_each(|&c| decompose_one(c, &mut out));
    for marks in out.chunk_by_mut(|&a, &b| class(a) != 0 && class(b) != 0) {
        marks.sort_by_key(|&c| class(c));
    }
    out
}

/// The character made of `a` and `b`.
fn composed(a: u16, b: u16) -> Option<u16> {
    use hangul::*;
    if (LEADS..LEADS + LEAD_COUNT).contains(&a) && (VOWELS..VOWELS + VOWEL_COUNT).contains(&b) {
        return Some(SYLLABLES + ((a - LEADS) * VOWEL_COUNT + b - VOWELS) * TAIL_COUNT);
    }
    if (SYLLABLES..=LAST_SYLLABLE).contains(&a) && (a - SYLLABLES).is_multiple_of(TAIL_COUNT) && (TAILS + 1..TAILS + TAIL_COUNT).contains(&b) {
        return Some(a + b - TAILS);
    }
    if class(b) == 0 || class(a) != 0 {
        return None;
    }
    COMPOSED.iter().find(|e| (e.1, e.2) == (a, b)).map(|e| e.0)
}

/// MAP_PRECOMPOSED: each letter takes the marks after it that make another
/// character with it, unless one of the same class stands between.
pub fn compose(s: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut letter = None;
    let mut last = 0;
    for c in decompose(s) {
        let own = class(c);
        if let Some(at) = letter
            && (at + 1 == out.len() || last < own)
            && let Some(new) = composed(out[at], c)
        {
            out[at] = new;
            continue;
        }
        if own == 0 {
            letter = Some(out.len());
        }
        last = own;
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn FoldStringW(flags: u32, src: *const u16, n: i32, dst: *mut u16, m: i32) -> i32;
    }

    fn theirs(flags: u32, s: &[u16]) -> Vec<u16> {
        let mut out = vec![0u16; 8 * s.len() + 32];
        // SAFETY: valid buffers.
        let n = unsafe { FoldStringW(flags, s.as_ptr(), s.len() as i32, out.as_mut_ptr(), out.len() as i32) };
        out.truncate(n as usize);
        out
    }

    /// The characters whose marks were measured, and Korean.
    fn measured() -> impl Iterator<Item = u16> {
        (1..0x500).chain(0x1E00..0x2000).chain(0x3000..0x3100).chain(0xAC00..0xD7A4)
    }

    #[test]
    fn single_characters_match() {
        for c in measured() {
            assert_eq!(decompose(&[c]), theirs(0x40, &[c]), "{c:x}");
            assert_eq!(compose(&[c]), theirs(0x20, &[c]), "{c:x}");
            let apart = decompose(&[c]);
            assert_eq!(compose(&apart), theirs(0x20, &apart), "{c:x}");
        }
        for c in (1..0xD800).chain(0xE000..=0xFFFF) {
            assert_eq!(fold_digits(&[c]), theirs(0x80, &[c]), "{c:x}");
        }
        for c in (1..0x100).chain(0xFF00..0xFFA0) {
            assert_eq!(fold_compatible(&[c]), theirs(0x10, &[c]), "{c:x}");
        }
        for c in (1..0x300).chain(0xFB00..0xFB07) {
            assert_eq!(expand_ligatures(&[c]), theirs(0x2000, &[c]), "{c:x}");
        }
    }

    #[test]
    fn marks_in_any_order_match() {
        const UNITS: [u16; 12] = [0x61, 0x75, 0x41, 0x3B1, 0x301, 0x302, 0x308, 0x323, 0x327, 0x328, 0x316, 0xE2];
        for i in 0..UNITS.len().pow(4) {
            let s: Vec<u16> = (0..4).map(|k| UNITS[i / UNITS.len().pow(k) % UNITS.len()]).collect();
            assert_eq!(decompose(&s), theirs(0x40, &s), "{s:x?}");
            assert_eq!(compose(&s), theirs(0x20, &s), "{s:x?}");
        }
    }
}
