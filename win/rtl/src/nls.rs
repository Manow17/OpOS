//! Code pages, character types and case mapping (the "NLS" functions).
//!
//! Supported code pages: 1252 (Windows Latin 1, the ANSI code page of a
//! US-English system), 437 (the OEM code page), 850 (the OEM code page of
//! the other Western European systems), 20127 (US-ASCII), 28591 (ISO
//! 8859-1) and 65001 (UTF-8). Character classes and case come from
//! the Unicode tables in Rust's `core`.

/// CP_UTF8.
pub const UTF8: u32 = 65001;
/// The ANSI and OEM code pages OpOS reports.
pub const ANSI: u32 = 1252;
pub const OEM: u32 = 437;

/// MB_ERR_INVALID_CHARS / WC_ERR_INVALID_CHARS.
pub const ERR_INVALID_CHARS: u32 = 0x08;
/// WC_NO_BEST_FIT_CHARS.
pub const NO_BEST_FIT: u32 = 0x400;

/// Code page 1252 for bytes 0x80-0x9F (0xA0-0xFF are Latin-1). Undefined
/// bytes map to the C1 control of the same value, as Windows does.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F, //
    0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// Code page 437 for bytes 0x80-0xFF.
const CP437_HIGH: [u16; 128] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7, 0x00EA, 0x00EB, 0x00E8, 0x00EF, 0x00EE, 0x00EC, 0x00C4, 0x00C5, //
    0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2, 0x00FB, 0x00F9, 0x00FF, 0x00D6, 0x00DC, 0x00A2, 0x00A3, 0x00A5, 0x20A7, 0x0192, //
    0x00E1, 0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA, 0x00BF, 0x2310, 0x00AC, 0x00BD, 0x00BC, 0x00A1, 0x00AB, 0x00BB, //
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556, 0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510, //
    0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567, //
    0x2568, 0x2564, 0x2565, 0x2559, 0x2558, 0x2552, 0x2553, 0x256B, 0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580, //
    0x03B1, 0x00DF, 0x0393, 0x03C0, 0x03A3, 0x03C3, 0x00B5, 0x03C4, 0x03A6, 0x0398, 0x03A9, 0x03B4, 0x221E, 0x03C6, 0x03B5, 0x2229, //
    0x2261, 0x00B1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00F7, 0x2248, 0x00B0, 0x2219, 0x00B7, 0x221A, 0x207F, 0x00B2, 0x25A0, 0x00A0,
];

/// Code page 850 for bytes 0x80-0xFF (measured on Windows).
const CP850_HIGH: [u16; 128] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7, 0x00EA, 0x00EB, 0x00E8, 0x00EF, 0x00EE, 0x00EC, 0x00C4, 0x00C5, //
    0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2, 0x00FB, 0x00F9, 0x00FF, 0x00D6, 0x00DC, 0x00F8, 0x00A3, 0x00D8, 0x00D7, 0x0192, //
    0x00E1, 0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA, 0x00BF, 0x00AE, 0x00AC, 0x00BD, 0x00BC, 0x00A1, 0x00AB, 0x00BB, //
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x00C1, 0x00C2, 0x00C0, 0x00A9, 0x2563, 0x2551, 0x2557, 0x255D, 0x00A2, 0x00A5, 0x2510, //
    0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x00E3, 0x00C3, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x00A4, //
    0x00F0, 0x00D0, 0x00CA, 0x00CB, 0x00C8, 0x0131, 0x00CD, 0x00CE, 0x00CF, 0x2518, 0x250C, 0x2588, 0x2584, 0x00A6, 0x00CC, 0x2580, //
    0x00D3, 0x00DF, 0x00D4, 0x00D2, 0x00F5, 0x00D5, 0x00B5, 0x00FE, 0x00DE, 0x00DA, 0x00DB, 0x00D9, 0x00FD, 0x00DD, 0x00AF, 0x00B4, //
    0x00AD, 0x00B1, 0x2017, 0x00BE, 0x00B6, 0x00A7, 0x00F7, 0x00B8, 0x00B0, 0x00A8, 0x00B7, 0x00B9, 0x00B3, 0x00B2, 0x25A0, 0x00A0,
];

/// True for code pages OpOS converts.
pub fn supported(cp: u32) -> bool {
    matches!(cp, 1252 | 437 | 850 | 20127 | 28591 | UTF8)
}

/// The character byte `b` stands for in single-byte code page `cp`.
pub fn sb_to_wide(cp: u32, b: u8) -> u16 {
    match (cp, b) {
        (_, 0..=0x7F) => u16::from(b),
        (1252, 0x80..=0x9F) => CP1252_HIGH[usize::from(b - 0x80)],
        (437, _) => CP437_HIGH[usize::from(b - 0x80)],
        (850, _) => CP850_HIGH[usize::from(b - 0x80)],
        // 20127 keeps only 7 bits, as Windows does.
        (20127, _) => u16::from(b & 0x7F),
        _ => u16::from(b),
    }
}

/// The byte for `c` in single-byte code page `cp`, if it has one.
pub fn wide_to_sb(cp: u32, c: u16) -> Option<u8> {
    if c < 0x80 {
        return Some(c as u8);
    }
    match cp {
        1252 => {
            if (0xA0..=0xFF).contains(&c) {
                return Some(c as u8);
            }
            CP1252_HIGH.iter().position(|&x| x == c).map(|i| 0x80 + i as u8)
        }
        437 => CP437_HIGH.iter().position(|&x| x == c).map(|i| 0x80 + i as u8),
        850 => CP850_HIGH.iter().position(|&x| x == c).map(|i| 0x80 + i as u8),
        28591 => u8::try_from(c).ok(),
        _ => None,
    }
}

/// The byte for `c` in single-byte code page `cp`, or the one for the nearest
/// character that it has.
pub fn nearest_sb(cp: u32, c: u16) -> Option<u8> {
    wide_to_sb(cp, c).or_else(|| bestfit::byte(cp, c))
}

/// Why a conversion failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NlsError {
    /// ERROR_INVALID_PARAMETER: unknown code page or bad flags.
    InvalidParameter,
    /// ERROR_NO_UNICODE_TRANSLATION: invalid input with the
    /// ERR_INVALID_CHARS flag.
    NoTranslation,
}

/// Decodes `bytes` in code page `cp`, calling `out` for each UTF-16 unit;
/// returns the number of units. Invalid UTF-8 becomes U+FFFD unless
/// `flags` has ERR_INVALID_CHARS.
pub fn decode(cp: u32, bytes: &[u8], flags: u32, mut out: impl FnMut(u16)) -> Result<usize, NlsError> {
    let mut n = 0usize;
    let mut put = |u: u16| {
        out(u);
        n += 1;
    };
    if cp != UTF8 {
        if !supported(cp) {
            return Err(NlsError::InvalidParameter);
        }
        for &b in bytes {
            put(sb_to_wide(cp, b));
        }
        return Ok(n);
    }
    // Windows's replacement rule: after a valid lead byte, the next byte is
    // taken whenever it is a continuation byte (10xxxxxx), even if its value
    // is not allowed after that lead; lead and that byte then make one
    // U+FFFD. Further bytes join only while they continue a valid sequence.
    // Every other stray byte is a U+FFFD of its own.
    let strict = flags & ERR_INVALID_CHARS != 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            put(u16::from(b));
            i += 1;
            continue;
        }
        let (len, second) = match b {
            0xC2..=0xDF => (2, 0x80..=0xBF),
            0xE0 => (3, 0xA0..=0xBF),
            0xE1..=0xEC | 0xEE..=0xEF => (3, 0x80..=0xBF),
            0xED => (3, 0x80..=0x9F),
            0xF0 => (4, 0x90..=0xBF),
            0xF1..=0xF3 => (4, 0x80..=0xBF),
            0xF4 => (4, 0x80..=0x8F),
            _ => {
                if strict {
                    return Err(NlsError::NoTranslation);
                }
                put(0xFFFD);
                i += 1;
                continue;
            }
        };
        let mut cp = u32::from(b) & (0x7F >> len);
        let mut k = 1;
        match bytes.get(i + 1) {
            Some(&c) if second.contains(&c) => {
                cp = cp << 6 | u32::from(c & 0x3F);
                k = 2;
                while k < len && i + k < bytes.len() && bytes[i + k] & 0xC0 == 0x80 {
                    cp = cp << 6 | u32::from(bytes[i + k] & 0x3F);
                    k += 1;
                }
            }
            Some(&c) if c & 0xC0 == 0x80 => k = 2,
            _ => {}
        }
        if k < len || !second.contains(&bytes[i + 1]) {
            if strict {
                return Err(NlsError::NoTranslation);
            }
            put(0xFFFD);
            i += k;
            continue;
        }
        if cp >= 0x1_0000 {
            let v = cp - 0x1_0000;
            put(0xD800 | (v >> 10) as u16);
            put(0xDC00 | (v & 0x3FF) as u16);
        } else {
            put(cp as u16);
        }
        i += len;
    }
    Ok(n)
}

/// Encodes `wide` in code page `cp`, calling `out` for each byte; returns
/// (bytes, whether the default character had to be used). `default` is the
/// replacement for characters without a byte (default '?'); unless `flags` has
/// NO_BEST_FIT, one that is near enough does.
pub fn encode(cp: u32, wide: &[u16], flags: u32, default: Option<u8>, mut out: impl FnMut(u8)) -> Result<(usize, bool), NlsError> {
    let mut n = 0usize;
    let mut used_default = false;
    let mut put = |b: u8| {
        out(b);
        n += 1;
    };
    if cp != UTF8 {
        if !supported(cp) {
            return Err(NlsError::InvalidParameter);
        }
        let byte = if flags & NO_BEST_FIT != 0 { wide_to_sb } else { nearest_sb };
        for &c in wide {
            match byte(cp, c) {
                Some(b) => put(b),
                None => {
                    used_default = true;
                    put(default.unwrap_or(b'?'));
                }
            }
        }
        return Ok((n, used_default));
    }
    let strict = flags & ERR_INVALID_CHARS != 0;
    let mut i = 0;
    while i < wide.len() {
        let c = u32::from(wide[i]);
        let cp = if (0xD800..0xDC00).contains(&c) && i + 1 < wide.len() && (0xDC00..0xE000).contains(&u32::from(wide[i + 1])) {
            i += 1;
            0x1_0000 + ((c - 0xD800) << 10) + (u32::from(wide[i]) - 0xDC00)
        } else if (0xD800..0xE000).contains(&c) {
            if strict {
                return Err(NlsError::NoTranslation);
            }
            0xFFFD
        } else {
            c
        };
        i += 1;
        match cp {
            0..=0x7F => put(cp as u8),
            0x80..=0x7FF => {
                put(0xC0 | (cp >> 6) as u8);
                put(0x80 | (cp & 0x3F) as u8);
            }
            0x800..=0xFFFF => {
                put(0xE0 | (cp >> 12) as u8);
                put(0x80 | ((cp >> 6) & 0x3F) as u8);
                put(0x80 | (cp & 0x3F) as u8);
            }
            _ => {
                put(0xF0 | (cp >> 18) as u8);
                put(0x80 | ((cp >> 12) & 0x3F) as u8);
                put(0x80 | ((cp >> 6) & 0x3F) as u8);
                put(0x80 | (cp & 0x3F) as u8);
            }
        }
    }
    Ok((n, false))
}

pub const C1_UPPER: u16 = 0x0001;
pub const C1_LOWER: u16 = 0x0002;
pub const C1_DIGIT: u16 = 0x0004;
pub const C1_SPACE: u16 = 0x0008;
pub const C1_PUNCT: u16 = 0x0010;
pub const C1_CNTRL: u16 = 0x0020;
pub const C1_BLANK: u16 = 0x0040;
pub const C1_XDIGIT: u16 = 0x0080;
pub const C1_ALPHA: u16 = 0x0100;
pub const C1_DEFINED: u16 = 0x0200;

/// The CT_CTYPE1 class bits of `c` (GetStringTypeW). Exact (as Windows
/// reports them) for Latin-1, Latin Extended-A/B and every character of
/// code pages 1252 and 437; elsewhere derived from Unicode properties,
/// which can differ from Windows's older tables (Windows reports
/// unassigned code points as having no class at all, for instance).
pub fn ctype1(c: u16) -> u16 {
    // Windows's own classes where they differ from the Unicode properties.
    match c {
        // Feminine and masculine ordinals, micro sign.
        0xAA | 0xB5 | 0xBA => return C1_LOWER | C1_PUNCT | C1_ALPHA | C1_DEFINED,
        // Soft hyphen.
        0xAD => return C1_PUNCT | C1_CNTRL | C1_DEFINED,
        // Superscript digits.
        0xB2 | 0xB3 | 0xB9 => return C1_DIGIT | C1_PUNCT | C1_DEFINED,
        // Vulgar fractions.
        0xBC..=0xBE => return C1_PUNCT | C1_DEFINED,
        // Symbols outside Latin-1 have no class: euro sign, trade mark,
        // modifier circumflex and tilde.
        0x20AC | 0x2122 | 0x02C6 | 0x02DC => return C1_DEFINED,
        _ => {}
    }
    let Some(ch) = char::from_u32(u32::from(c)) else {
        // Surrogate halves are defined but have no class.
        return C1_DEFINED;
    };
    let mut t = C1_DEFINED;
    if ch.is_ascii_digit() {
        t |= C1_DIGIT;
    }
    if ch.is_ascii_hexdigit() || ('\u{FF10}'..='\u{FF19}').contains(&ch) || ('\u{FF21}'..='\u{FF26}').contains(&ch) || ('\u{FF41}'..='\u{FF46}').contains(&ch) {
        t |= C1_XDIGIT;
    }
    if ch.is_whitespace() {
        t |= C1_SPACE;
    }
    if matches!(c, 0x09 | 0x20 | 0xA0 | 0x3000) || matches!(c, 0x2000..=0x200A) {
        t |= C1_BLANK;
    }
    if ch.is_control() {
        t |= C1_CNTRL;
    }
    if ch.is_uppercase() {
        t |= C1_UPPER | C1_ALPHA;
    }
    if ch.is_lowercase() {
        t |= C1_LOWER | C1_ALPHA;
    }
    if ch.is_alphabetic() && t & C1_ALPHA == 0 && !ch.is_numeric() {
        t |= C1_ALPHA;
        // Titlecase letters (e.g. U+01C5) are both upper and lower case.
        if ch.to_uppercase().ne([ch]) && ch.to_lowercase().ne([ch]) {
            t |= C1_UPPER | C1_LOWER;
        }
    }
    if !ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control() && t & (C1_SPACE | C1_CNTRL) == 0 && (ch.is_ascii_punctuation() || (0x80..0x100).contains(&c) || is_punctuation(c)) {
        t |= C1_PUNCT;
    }
    if c == 0 {
        t = C1_CNTRL | C1_DEFINED;
    }
    t
}

/// Punctuation (rather than symbols) above Latin-1: Windows classes only
/// these as C1_PUNCT; currency, mathematical, box-drawing and other
/// symbols get no class.
fn is_punctuation(c: u16) -> bool {
    matches!(c,
        0x037E | 0x0387 | 0x055A..=0x055F | 0x0589 | 0x058A | 0x05BE | 0x05C0 | 0x05C3 | 0x05C6 | 0x05F3 | 0x05F4
        | 0x060C | 0x060D | 0x061B | 0x061F | 0x066A..=0x066D | 0x06D4
        | 0x2010..=0x2027 | 0x2030..=0x2043 | 0x2045..=0x2051 | 0x2053..=0x205E
        | 0x207D | 0x207E | 0x208D | 0x208E | 0x2329 | 0x232A
        | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F | 0x3030 | 0x303D
        | 0xFE10..=0xFE19 | 0xFE30..=0xFE52 | 0xFE54..=0xFE61 | 0xFE63 | 0xFE68 | 0xFE6A | 0xFE6B
        | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

/// `c` through one of Unicode's case mappings, if that gives one character of
/// the first plane.
fn single(c: u16, map: impl Iterator<Item = char>) -> u16 {
    let mut units = map.map(|m| u16::try_from(u32::from(m)));
    match (units.next(), units.next()) {
        (Some(Ok(m)), None) => m,
        _ => c,
    }
}

/// The capital letters (and Cherokee, both cases) that Unicode has paired
/// since the version Windows' tables are from.
const UNPAIRED: [core::ops::RangeInclusive<u16>; 13] = [
    0x37F..=0x37F,
    0x524..=0x52F,
    0x10C7..=0x10C7,
    0x10CD..=0x10CD,
    0x13A0..=0x13FD,
    0x1C80..=0x1CBF,
    0x2C2F..=0x2C2F,
    0x2C70..=0x2C70,
    0x2C7E..=0x2C7F,
    0x2CEB..=0x2CF3,
    0xA660..=0xA661,
    0xA698..=0xA69B,
    0xA78D..=0xA7FF,
];

/// Simple (one to one) upper case. As on Windows it is only for letters that
/// are their capital's small letter: the dotless i, the long s, the final
/// sigma and the micro sign stay as they are.
pub fn upper(c: u16) -> u16 {
    match c {
        0..0x80 => return if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c },
        // Greek with an iota below: its capital has it beside it.
        0x1F80..=0x1FAF => return c | 8,
        0x1FB3 | 0x1FC3 | 0x1FF3 => return c + 9,
        _ => {}
    }
    let Some(ch) = char::from_u32(c.into()) else { return c };
    let capital = single(c, ch.to_uppercase());
    let back = char::from_u32(capital.into()).map_or(capital, |ch| single(capital, ch.to_lowercase()));
    if back != c || UNPAIRED.iter().any(|r| r.contains(&c) || r.contains(&capital)) { c } else { capital }
}

/// Simple (one to one) lower case, of the capitals that [`upper`] gives.
pub fn lower(c: u16) -> u16 {
    if c < 0x80 {
        return if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c };
    }
    let Some(ch) = char::from_u32(c.into()) else { return c };
    let small = single(c, ch.to_lowercase());
    if upper(small) == c { small } else { c }
}

mod bestfit;
pub mod collate;
pub mod fold;
pub mod idn;
pub mod numbers;

#[cfg(test)]
mod tests;
