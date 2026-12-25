//! The nearest character of a code page for one that it has not: `A` for
//! `Ā`, `-` for a dash or a line. WideCharToMultiByte takes it unless the
//! caller says WC_NO_BEST_FIT_CHARS, and does not count it as a character
//! that could not be converted; the strings of ntdll do so too.
//!
//! Measured on Windows 11, for every character of the first plane. Letters
//! with marks become the bare letter, and the wide forms the usual ones; the
//! layers have what differs from that.

use super::fold;

/// Runs of characters from the first on, in order, with a byte for each; a
/// zero is none.
type Layer = &'static [(u16, &'static [u8])];

/// The layers of a code page: the first that has a character counts.
fn layers(cp: u32) -> &'static [Layer] {
    match cp {
        1252 => &[WINDOWS, SHARED],
        437 => &[US, DOS, SHARED],
        850 => &[WESTERN, DOS, SHARED],
        28591 => &[LATIN],
        20127 => &[ASCII, LATIN],
        _ => &[],
    }
}

fn find(layer: Layer, c: u16) -> Option<u8> {
    let (first, bytes) = *layer.get(layer.partition_point(|run| run.0 <= c).checked_sub(1)?)?;
    bytes.get(usize::from(c - first)).copied()
}

/// The byte for `c`, which `cp` has not.
pub(super) fn byte(cp: u32, c: u16) -> Option<u8> {
    if let Some(found) = layers(cp).iter().find_map(|layer| find(layer, c)) {
        return (found != 0).then_some(found);
    }
    match c {
        // The wide question mark is what stands for no character.
        0xFF1F => None,
        0xFF01..=0xFF5E => Some((c - 0xFEE0) as u8),
        // Letters of Latin-1 and Latin Extended with marks.
        0xC0..0x1E0 => match fold::decompose(&[c])[..] {
            [letter @ (0x41..=0x5A | 0x61..=0x7A), _, ..] => Some(letter as u8),
            _ => None,
        },
        _ => None,
    }
}

/// What the pages of Windows and DOS share.
#[rustfmt::skip]
const SHARED: Layer = &[
    (0x00A4, b"\x0f"), (0x00A6, b"\xdd\x15\"c"), (0x00AD, b"-r_"), (0x00B3, b"3'"), (0x00B6, b"\x14"), (0x00B8, b",1"),
    (0x00BE, b"_"), (0x00D0, b"D"), (0x00D7, b"xO"), (0x00DE, b"_"), (0x00F0, b"d"), (0x00F8, b"o"), (0x00FE, b"_"),
    (0x0111, b"d"), (0x0126, b"Hh"), (0x0131, b"i"), (0x0141, b"Ll"), (0x0152, b"Oo"), (0x0166, b"Tt"), (0x0180, b"b"),
    (0x0197, b"I"), (0x019A, b"l"), (0x019F, b"O"), (0x01A9, b"\xe4"), (0x01AB, b"t"), (0x01AE, b"T"), (0x01B6, b"z"),
    (0x01C0, b"|"), (0x01C3, b"!"), (0x01E4, b"GgGgKkOoOo"), (0x01F0, b"j"), (0x0261, b"g"), (0x0278, b"\xed"), (0x02B9, b"'\""),
    (0x02BC, b"'"), (0x02C4, b"^"), (0x02C6, b"^"), (0x02C8, b"'"), (0x02CA, b"\xb4`"), (0x02CD, b"_"), (0x02DC, b"~"),
    (0x0300, b"`\xb4^~\xaf\xaf"), (0x0308, b"\xa8"), (0x030E, b"\""), (0x0327, b"\xb8"), (0x0331, b"__"), (0x037E, b";"),
    (0x0391, b"\xe0"), (0x0393, b"G\xeb\xee"), (0x0398, b"T"), (0x03A0, b"\xe3"), (0x03A3, b"S\xe7"), (0x03A6, b"F"),
    (0x03A9, b"O"), (0x03B1, b"a"), (0x03B4, b"de"), (0x03C0, b"p"), (0x03C3, b"st"), (0x03C6, b"f"), (0x04BB, b"h"),
    (0x0589, b":"), (0x066A, b"%"), (0x2000, b"       "), (0x2008, b"   "), (0x2010, b"------"),
    (0x2017, b"=`','\"\",\"+\xd8\x07"), (0x2024, b"\xb7"), (0x2026, b"."), (0x2030, b"%"), (0x2032, b"'\""), (0x2035, b"`\""),
    (0x2039, b"<>"), (0x2044, b"/"), (0x2070, b"\xb0"), (0x2074, b"45678"), (0x207F, b"n0123456789"), (0x20A1, b"\xa2"),
    (0x20A7, b"P"), (0x20DD, b"\t"), (0x2102, b"C"), (0x2107, b"E"), (0x210A, b"gHHHh"), (0x2110, b"IILl"), (0x2115, b"N"),
    (0x2118, b"PPQRRR"), (0x2122, b"T"), (0x2124, b"Z"), (0x2126, b"\xea"), (0x2128, b"Z"), (0x212A, b"K"), (0x212C, b"BCeeEF"),
    (0x2133, b"Mo"), (0x2205, b"\xd8"), (0x2211, b"\xe4-"), (0x2215, b"/\\*"), (0x2219, b"\xb7v"), (0x221E, b"8"), (0x2223, b"|"),
    (0x2229, b"n"), (0x2236, b":"), (0x223C, b"~"), (0x2248, b"\x98"), (0x2261, b"="), (0x2264, b"=="), (0x2303, b"^"),
    (0x2310, b"\xac"), (0x2320, b"()"), (0x2329, b"<>"), (0x2500, b"-"), (0x2502, b"\xa6"), (0x250C, b"+"), (0x2510, b"+"),
    (0x2514, b"+"), (0x2518, b"+"), (0x251C, b"+"), (0x2524, b"\xa6"), (0x252C, b"-"), (0x2534, b"-"), (0x253C, b"+"),
    (0x2550, b"-\xa6++++++++++++\xa6\xa6\xa6\xa6\xa6\xa6------+++"), (0x2580, b"\xaf"), (0x2584, b"_"), (0x2588, b"\xa6"),
    (0x258C, b"\xa6"), (0x2590, b"\xa6\xa6\xa6\xa6"), (0x25A0, b"\xa6"), (0x2713, b"\xfb"), (0x2758, b"|"), (0x3000, b" "),
    (0x3007, b"\t<>"), (0x301A, b"[]"),
];

/// Code page 1252.
#[rustfmt::skip]
const WINDOWS: Layer = &[
    (0x0110, b"\xd0"), (0x0189, b"\xd0"), (0x0191, b"\x83"), (0x01A9, b"\0"), (0x0278, b"\0"), (0x02C9, b"\xaf"),
    (0x02DA, b"\xb0"), (0x030A, b"\xb0"), (0x0391, b"\0"), (0x0394, b"\0\0"), (0x03A0, b"\0"), (0x03A4, b"\0"), (0x03B2, b"\xdf"),
    (0x03BC, b"\xb5"), (0x2007, b"\xa0"), (0x202F, b"\xa0"), (0x20A4, b"\xa3"), (0x20DD, b"\0"), (0x2126, b"\0"),
    (0x212B, b"\xc5"), (0x2211, b"\0"), (0x2213, b"\xb1"), (0x2218, b"\xb0"), (0x226A, b"\xab\xbb"), (0x22C5, b"\xb7"),
    (0x2302, b"\xa6"), (0x263C, b"\xa4"), (0x2713, b"\0"), (0x3007, b"\0"), (0x300A, b"\xab\xbb"), (0x30FB, b"\xb7"),
];

/// Code pages 437 and 850.
#[rustfmt::skip]
const DOS: Layer = &[
    (0x0110, b"D"), (0x0189, b"D"), (0x0191, b"\x9f"), (0x02C9, b"\xc4"), (0x02DA, b"\xf8"), (0x030A, b"\xf8"), (0x03B2, b"\xe1"),
    (0x03BC, b"\xe6"), (0x2007, b"\xff"), (0x202F, b"\xff"), (0x203C, b"\x13"), (0x20A4, b"\x9c"), (0x212B, b"\x8f"),
    (0x2190, b"\x1b\x18\x1a\x19\x1d\x12"), (0x21A8, b"\x17"), (0x2213, b"\xf1"), (0x2218, b"\xf8"), (0x221F, b"\x1c"),
    (0x226A, b"\xae\xaf"), (0x22C5, b"\xfa"), (0x2302, b"\x7f"), (0x25AC, b"\x16"), (0x25B2, b"\x1e"), (0x25BA, b"\x10"),
    (0x25BC, b"\x1f"), (0x25C4, b"\x11"), (0x25CB, b"\t"), (0x25D8, b"\x08\n"), (0x263A, b"\x01\x02\x0f"), (0x2640, b"\x0c"),
    (0x2642, b"\x0b"), (0x2660, b"\x06"), (0x2663, b"\x05"), (0x2665, b"\x03\x04"), (0x266A, b"\r\x0e"), (0x300A, b"\xae\xaf"),
    (0x30FB, b"\xfa"),
];

/// Code page 437.
#[rustfmt::skip]
const US: Layer = &[
    (0x02CA, b"'"), (0x0301, b"'"), (0x0304, b"\xc4\0"), (0x0308, b"\""), (0x0327, b","), (0x2017, b"_"), (0x2024, b"\xfa"),
    (0x2070, b"\xf8"), (0x20A1, b"\0"), (0x2205, b"\xed"),
];

/// Code page 850.
#[rustfmt::skip]
const WESTERN: Layer = &[
    (0x01A9, b"S"), (0x01B6, b"Z"), (0x01C0, b"\xb3"), (0x0278, b"\x9b"), (0x02B9, b"\xef"), (0x02CA, b"\xef'"),
    (0x0300, b"'\xef"), (0x0304, b"\xee\xee"), (0x0308, b"\xf9"), (0x0327, b"\xf7"), (0x0391, b"\0"), (0x0394, b"\0\0"),
    (0x0398, b"\x9d"), (0x03A0, b"\0"), (0x03A4, b"\0"), (0x2018, b"'"), (0x201A, b"'"), (0x201E, b"\""), (0x2020, b"\xc5\xce"),
    (0x2024, b"\x07"), (0x2032, b"\xef"), (0x2035, b"\xef"), (0x2070, b"0"), (0x2078, b"9"), (0x2081, b"\xfb\xfd\xfc"),
    (0x20A1, b"\0"), (0x20DD, b"O"), (0x2126, b"O"), (0x2205, b"\x9d"), (0x2211, b"S"), (0x2216, b"/"), (0x2219, b"\x07V"),
    (0x2223, b"\xb3"), (0x2248, b"~"), (0x2310, b"\xaa"), (0x2552, b"\xc9\xc9"), (0x2555, b"\xbb\xbb"), (0x2558, b"\xc8\xc8"),
    (0x255B, b"\xbc\xbc"), (0x255E, b"\xcc\xcc"), (0x2561, b"\xb9\xb9"), (0x2564, b"\xcb\xcb"), (0x2567, b"\xca\xca"),
    (0x256A, b"\xce\xce"), (0x258C, b"\xdb"), (0x2590, b"\xdb"), (0x2713, b"V"), (0x2758, b"\xb3"), (0x3007, b"O"),
];

/// ISO 8859-1.
#[rustfmt::skip]
const LATIN: Layer = &[
    (0x0110, b"Dd"), (0x0126, b"Hh"), (0x0131, b"i"), (0x0141, b"Ll"), (0x0152, b"Oo"), (0x0166, b"Tt"), (0x0180, b"b"),
    (0x0189, b"D"), (0x0191, b"Ff"), (0x0197, b"I"), (0x019A, b"l"), (0x019F, b"O"), (0x01AB, b"t"), (0x01AE, b"T"),
    (0x01B6, b"z"), (0x01E4, b"GgGgKkOoOo"), (0x01F0, b"j"), (0x0261, b"g"), (0x02B9, b"'\""), (0x02BC, b"'"), (0x02C4, b"^"),
    (0x02C6, b"^"), (0x02C8, b"'"), (0x02CB, b"`"), (0x02CD, b"_"), (0x02DC, b"~"), (0x0300, b"`"), (0x0302, b"^~"),
    (0x030E, b"\""), (0x0331, b"__"), (0x2000, b"       "), (0x2010, b"--"), (0x2013, b"--"), (0x2018, b"'',"),
    (0x201C, b"\"\"\""), (0x2022, b"."), (0x2026, b"."), (0x2032, b"'"), (0x2035, b"`"), (0x2039, b"<>"), (0x2122, b"T"),
];

/// US-ASCII, beside those of [`LATIN`].
#[rustfmt::skip]
const ASCII: Layer = &[
    (0x00A0, b" !c"), (0x00A4, b"$Y|"), (0x00A9, b"Ca<"), (0x00AD, b"-R"), (0x00B2, b"23"), (0x00B7, b".,1o>"), (0x00C6, b"A"),
    (0x00D0, b"D"), (0x00D8, b"O"), (0x00E6, b"a"), (0x00F8, b"o"),
];
