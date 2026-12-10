//! A text file's bytes and the edit control's text: encodings and line
//! endings.
//!
//! Reading: a byte order mark says UTF-8, UTF-16 LE or UTF-16 BE;
//! without one, bytes that are valid UTF-8 are UTF-8 and anything else
//! is the ANSI code page. The first line break found (CR LF, LF or CR)
//! is the file's line ending; every line break becomes CR LF, the only
//! one the edit control breaks lines at. NUL characters, which would end
//! the control's text, become spaces.
//!
//! Writing: the text in the encoding chosen, its line breaks as the file
//! had them. A new file is UTF-8 without a byte order mark with CR LF
//! line breaks, as Windows's Notepad writes them.

use crate::sys;
use alloc::vec::Vec;

const CR: u16 = 13;
const LF: u16 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Ansi,
    Utf16Le,
    Utf16Be,
    Utf8,
    Utf8Bom,
}

impl Encoding {
    /// In the order of the Save As dialog's list.
    pub const ALL: [Encoding; 5] = [Encoding::Ansi, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Utf8, Encoding::Utf8Bom];

    pub fn name(self) -> &'static str {
        match self {
            Encoding::Ansi => "ANSI",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 with BOM",
        }
    }

    pub fn index(self) -> usize {
        Encoding::ALL.iter().position(|&e| e == self).unwrap_or(3)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    pub fn name(self) -> &'static str {
        match self {
            Eol::Crlf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }
}

/// A file's text as the edit control takes it.
pub struct Decoded {
    /// UTF-16, line breaks CR LF.
    pub text: Vec<u16>,
    pub encoding: Encoding,
    pub eol: Eol,
}

pub fn decode(b: &[u8]) -> Decoded {
    let (encoding, body) = if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (Encoding::Utf8Bom, r)
    } else if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        (Encoding::Utf16Le, r)
    } else if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        (Encoding::Utf16Be, r)
    } else if core::str::from_utf8(b).is_ok() {
        (Encoding::Utf8, b)
    } else {
        (Encoding::Ansi, b)
    };
    let units: Vec<u16> = match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => alloc::string::String::from_utf8_lossy(body).encode_utf16().collect(),
        Encoding::Utf16Le => body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect(),
        Encoding::Utf16Be => body.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect(),
        Encoding::Ansi => sys::ansi_to_wide(body),
    };
    let eol = first_eol(&units).unwrap_or(Eol::Crlf);
    let mut text = Vec::with_capacity(units.len() + units.len() / 16);
    let mut i = 0;
    while i < units.len() {
        match units[i] {
            CR => {
                text.extend_from_slice(&[CR, LF]);
                if units.get(i + 1) == Some(&LF) {
                    i += 1;
                }
            }
            LF => text.extend_from_slice(&[CR, LF]),
            0 => text.push(0x20),
            c => text.push(c),
        }
        i += 1;
    }
    Decoded { text, encoding, eol }
}

fn first_eol(t: &[u16]) -> Option<Eol> {
    let i = t.iter().position(|&c| c == CR || c == LF)?;
    Some(match (t[i], t.get(i + 1)) {
        (CR, Some(&LF)) => Eol::Crlf,
        (CR, _) => Eol::Cr,
        _ => Eol::Lf,
    })
}

/// The bytes of `text` (the edit control's: line breaks CR LF) in
/// `encoding` with line breaks `eol`; and whether characters were lost
/// (ANSI only).
pub fn encode(text: &[u16], encoding: Encoding, eol: Eol) -> (Vec<u8>, bool) {
    let mut t = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == CR && text.get(i + 1) == Some(&LF) {
            match eol {
                Eol::Crlf => t.extend_from_slice(&[CR, LF]),
                Eol::Lf => t.push(LF),
                Eol::Cr => t.push(CR),
            }
            i += 2;
            continue;
        }
        t.push(text[i]);
        i += 1;
    }
    let mut out = Vec::with_capacity(t.len() * 2 + 3);
    let mut lost = false;
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => {
            if encoding == Encoding::Utf8Bom {
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            out.extend_from_slice(alloc::string::String::from_utf16_lossy(&t).as_bytes());
        }
        Encoding::Utf16Le => {
            out.extend_from_slice(&[0xFF, 0xFE]);
            t.iter().for_each(|c| out.extend_from_slice(&c.to_le_bytes()));
        }
        Encoding::Utf16Be => {
            out.extend_from_slice(&[0xFE, 0xFF]);
            t.iter().for_each(|c| out.extend_from_slice(&c.to_be_bytes()));
        }
        Encoding::Ansi => {
            let (b, l) = sys::wide_to_ansi(&t);
            out = b;
            lost = l;
        }
    }
    (out, lost)
}

/// `c` without case, for Find without Match case (the cases Unicode maps
/// one UTF-16 unit to one).
pub fn fold(c: u16) -> u16 {
    if c < 0x80 {
        return (c as u8).to_ascii_lowercase() as u16;
    }
    let Some(ch) = char::from_u32(u32::from(c)) else { return c };
    let mut l = ch.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) if (x as u32) < 0x1_0000 => x as u16,
        _ => c,
    }
}

/// Where `what` is in `text`: the first place at or after `from` going
/// down, or the last that ends at or before `from` going up.
pub fn find(text: &[u16], what: &[u16], from: usize, down: bool, case: bool) -> Option<usize> {
    let n = what.len();
    if n == 0 || n > text.len() {
        return None;
    }
    let eq = |i: usize| (0..n).all(|k| if case { text[i + k] == what[k] } else { fold(text[i + k]) == fold(what[k]) });
    if down {
        (from.min(text.len())..=text.len() - n).find(|&i| eq(i))
    } else {
        let last = from.min(text.len()).checked_sub(n)?;
        (0..=last).rev().find(|&i| eq(i))
    }
}

/// Whether `a` and `b` are the same text (`case`: with case).
pub fn same(a: &[u16], b: &[u16], case: bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| if case { x == y } else { fold(x) == fold(y) })
}
