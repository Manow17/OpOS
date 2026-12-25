//! Bytes as Base64 or hexadecimal text and back.
//!
//! Measured on Windows 11 (crtext.c): Base64 stands in lines of 64
//! characters, hexadecimal numbers in rows of 16 with a gap in the middle;
//! reading Base64, the first character that is none ends it if whole bytes
//! came before, and missing `=` are forgiven, a missing half of them is not.

use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;

// CRYPT_STRING_*.
const HEADER: u32 = 0;
const BASE64: u32 = 1;
const BINARY: u32 = 2;
const REQUEST_HEADER: u32 = 3;
const HEX: u32 = 4;
const HEX_ASCII: u32 = 5;
const BASE64_ANY: u32 = 6;
const ANY: u32 = 7;
const HEX_ANY: u32 = 8;
const CRL_HEADER: u32 = 9;
const HEX_ADDRESS: u32 = 10;
const HEX_ASCII_ADDRESS: u32 = 11;
const HEX_RAW: u32 = 12;
const BASE64_URI: u32 = 13;
const STRICT: u32 = 0x2000_0000;
const NO_CRLF: u32 = 0x4000_0000;
const NO_CR: u32 = 0x8000_0000;

const PLAIN: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URI: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with `end` behind each line of 64 characters and the last.
fn base64(bytes: &[u8], end: &str, kind: u32) -> String {
    let digits = if kind == BASE64_URI { URI } else { PLAIN };
    let mut out = String::new();
    for (i, group) in bytes.chunks(3).enumerate() {
        if i > 0 && i % 16 == 0 {
            out.push_str(end);
        }
        let n = group.iter().fold(0, |n, &b| n << 8 | usize::from(b)) << (8 * (3 - group.len()));
        for k in 0..4 {
            if k <= group.len() {
                out.push(digits[n >> (18 - 6 * k) & 63].into());
            } else if kind != BASE64_URI {
                out.push('=');
            }
        }
    }
    out.push_str(end);
    out
}

/// Rows of 16 numbers, with their place before them and their characters
/// behind, as asked for.
fn hex(bytes: &[u8], end: &str, address: bool, ascii: bool) -> String {
    const WIDTH: usize = 16 * 3;
    let mut out = String::new();
    // Rows that no line end parts are one row, without its gaps, if nothing
    // else is written to tell them apart.
    let one = end.is_empty() && !address && !ascii;
    for (i, row) in bytes.chunks(16).enumerate() {
        if address {
            out += &alloc::format!("{:04x}\t", 16 * i);
        }
        let start = out.len();
        for (k, b) in row.iter().enumerate() {
            let gap = match k {
                0 if one && i > 0 => " ",
                0 => "",
                8 if !one => "  ",
                _ => " ",
            };
            out += &alloc::format!("{gap}{b:02x}");
        }
        if ascii {
            out.extend(core::iter::repeat_n(' ', WIDTH + 3 - (out.len() - start)));
            out.extend(row.iter().map(|&b| if (0x20..0x7F).contains(&b) { char::from(b) } else { '.' }));
        }
        out.push_str(end);
    }
    out
}

/// The text of `bytes`, without a zero.
fn write(bytes: &[u8], flags: u32) -> Option<Vec<u8>> {
    let end = match flags {
        f if f & NO_CRLF != 0 => "",
        f if f & NO_CR != 0 => "\n",
        _ => "\r\n",
    };
    let kind = flags & 0xFFFF;
    let headed = |label: &str| alloc::format!("-----BEGIN {label}-----{end}{}-----END {label}-----{end}", base64(bytes, end, kind));
    let text = match kind {
        HEADER => headed("CERTIFICATE"),
        REQUEST_HEADER => headed("NEW CERTIFICATE REQUEST"),
        CRL_HEADER => headed("X509 CRL"),
        BASE64 | BASE64_ANY | ANY | BASE64_URI => base64(bytes, end, kind),
        BINARY => return Some(bytes.to_vec()),
        HEX | HEX_ANY => hex(bytes, end, false, false),
        HEX_ASCII => hex(bytes, end, false, true),
        HEX_ADDRESS => hex(bytes, end, true, false),
        HEX_ASCII_ADDRESS => hex(bytes, end, true, true),
        HEX_RAW => bytes.iter().map(|b| alloc::format!("{b:02x}")).collect::<String>() + end,
        _ => return None,
    };
    (!bytes.is_empty()).then(|| text.into_bytes())
}

// --------------------------------------------------------- reading ----

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

fn read_base64(s: &[u8], digits: &[u8; 64], strict: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut count) = (0u32, 0);
    let mut signs = s.iter().copied().filter(|&b| !blank(b)).peekable();
    while let Some(v) = signs.peek().and_then(|&b| digits.iter().position(|&d| d == b)) {
        signs.next();
        n = n << 6 | v as u32;
        count += 1;
        if count == 4 {
            out.extend_from_slice(&n.to_be_bytes()[1..]);
            (n, count) = (0, 0);
        }
    }
    let ended = match (count, signs.next()) {
        (_, None) | (0, Some(b'\0')) => true,
        (0, Some(b)) => b != b'=' && !strict,
        (2, Some(b'=')) => signs.next() == Some(b'='),
        (3, Some(b'=')) => true,
        _ => false,
    };
    if !ended || strict && signs.next().is_some() {
        return None;
    }
    // One character alone still gives a byte, whose upper bits it is.
    let whole = [0, 1, 1, 2][count];
    out.extend_from_slice(&(n << (6 * (4 - count) % 24)).to_be_bytes()[1..1 + whole]);
    Some(out)
}

fn digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

/// Pairs of digits, with blanks between them or not.
fn read_hex(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for word in s.split(|&b| blank(b)) {
        if word.len() % 2 != 0 {
            return None;
        }
        for pair in word.chunks(2) {
            out.push(digit(pair[0])? << 4 | digit(pair[1])?);
        }
    }
    Some(out)
}

/// Rows of numbers with their place before them, their characters behind.
fn read_rows(s: &[u8], address: bool, ascii: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for mut row in s.split(|&b| b == b'\n').map(|r| r.strip_suffix(b"\r").unwrap_or(r)) {
        if row.iter().all(|&b| blank(b)) {
            continue;
        }
        if address {
            let end = row.iter().position(|&b| blank(b)).filter(|&n| n >= 4 && row[..n].iter().all(|&b| digit(b).is_some()))?;
            row = &row[end + 1..];
        }
        if ascii {
            row = &row[..row.windows(3).position(|w| w == b"   ").unwrap_or(row.len())];
        }
        out.extend(read_hex(row)?);
    }
    Some(out)
}

/// What stands between `-----BEGIN …-----` and `-----END …-----`, and where
/// that begins.
fn read_headed(s: &[u8]) -> Option<(Vec<u8>, usize)> {
    let find = |from: usize, what: &[u8]| s[from..].windows(what.len()).position(|w| w == what).map(|i| from + i);
    let start = find(0, b"-----BEGIN ")?;
    let body = find(start + 11, b"-----")? + 5;
    let end = find(body, b"-----END ")?;
    find(end + 9, b"-----")?;
    Some((read_base64(&s[body..end], PLAIN, true)?, start))
}

/// The bytes of a text, how much was left out before it and its kind.
fn read(s: &[u8], flags: u32) -> Option<(Vec<u8>, usize, u32)> {
    let strict = flags & STRICT != 0;
    let of = |kinds: &[u32]| kinds.iter().find_map(|&k| read(s, k | flags & STRICT));
    let kind = flags & 0xFFFF;
    let bytes = match kind {
        HEADER | REQUEST_HEADER | CRL_HEADER => return read_headed(s).map(|(b, skipped)| (b, skipped, kind)),
        BASE64_ANY => return of(&[HEADER, BASE64]),
        ANY => return of(&[HEADER, BASE64, BINARY]),
        HEX_ANY => return of(&[HEX_ADDRESS, HEX_ASCII_ADDRESS, HEX, HEX_RAW, HEX_ASCII]),
        BASE64 => read_base64(s, PLAIN, strict),
        BASE64_URI => read_base64(s, URI, strict),
        BINARY => Some(s.to_vec()),
        HEX | HEX_RAW => read_hex(s),
        HEX_ASCII => read_rows(s, false, true),
        HEX_ADDRESS => read_rows(s, true, false),
        HEX_ASCII_ADDRESS => read_rows(s, true, true),
        _ => None,
    };
    bytes.map(|b| (b, 0, kind))
}

/// What Base64 with its lines around it or without them stands for.
pub fn from_base64(s: &[u8]) -> Option<Vec<u8>> {
    read(s, BASE64_ANY).map(|r| r.0)
}

// ------------------------------------------------------- functions ----

/// Gives a text out: its length with the zero is asked for, without it told.
///
/// # Safety
/// `out` is null or has room for `size` characters.
unsafe fn give<T: Copy + From<u8>>(bytes: &[u8], flags: u32, out: *mut T, size: *mut u32) -> Result<(), u32> {
    // SAFETY: the caller's word.
    let size = unsafe { size.as_mut() }.ok_or(E_INVALIDARG)?;
    let mut text = write(bytes, flags).ok_or(ERROR_INVALID_PARAMETER)?;
    let length = text.len() as u32;
    if flags & 0xFFFF != BINARY {
        text.push(0);
    }
    if out.is_null() {
        *size = text.len() as u32;
        return Ok(());
    }
    if (*size as usize) < text.len() {
        return Err(ERROR_MORE_DATA);
    }
    for (i, &b) in text.iter().enumerate() {
        // SAFETY: within the caller's room.
        unsafe { out.add(i).write(b.into()) };
    }
    *size = length;
    Ok(())
}

/// # Safety
/// `data` has `len` bytes; `size` is the room at `out`, which may be null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptBinaryToStringA(data: *const u8, len: u32, flags: u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    done(unsafe { give(bytes(data, len), flags, out, size) })
}

/// # Safety
/// As [`CryptBinaryToStringA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptBinaryToStringW(data: *const u8, len: u32, flags: u32, out: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    done(unsafe { give(bytes(data, len), flags, out, size) })
}

/// # Safety
/// `size` is the room at `out`, which may be null; `skipped` and `kind` are
/// null or the caller's.
unsafe fn take(text: &[u8], flags: u32, out: *mut u8, size: *mut u32, skipped: *mut u32, kind: *mut u32) -> Result<(), u32> {
    // SAFETY: the caller's word.
    unsafe {
        let size = size.as_mut().ok_or(E_INVALIDARG)?;
        let Some((bytes, before, was)) = read(text, flags) else {
            *size = 0;
            return Err(ERROR_INVALID_DATA);
        };
        if !out.is_null() {
            if (*size as usize) < bytes.len() {
                return Err(ERROR_MORE_DATA);
            }
            out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
        *size = bytes.len() as u32;
        skipped.as_mut().map(|s| *s = before as u32);
        kind.as_mut().map(|k| *k = was);
    }
    Ok(())
}

/// # Safety
/// `text` has `len` characters, or a zero behind it if that is 0; the rest
/// is null or the caller's, with `size` bytes of room at `out`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptStringToBinaryA(text: *const u8, len: u32, flags: u32, out: *mut u8, size: *mut u32, skipped: *mut u32, kind: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        if text.is_null() {
            return done(Err(ERROR_INVALID_PARAMETER));
        }
        let text = if len == 0 { bytes_z(text) } else { bytes(text, len) };
        done(take(text, flags, out, size, skipped, kind))
    }
}

/// The same for wide characters. Here an empty text is an error.
///
/// # Safety
/// As [`CryptStringToBinaryA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptStringToBinaryW(text: *const u16, len: u32, flags: u32, out: *mut u8, size: *mut u32, skipped: *mut u32, kind: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let text = match (text.is_null(), len) {
            (true, _) => &[],
            (_, 0) => wide_z(text),
            _ => core::slice::from_raw_parts(text, len as usize),
        };
        if text.is_empty() {
            return done(Err(ERROR_INVALID_PARAMETER));
        }
        // What is no byte is no character of any of these texts either.
        let text: Vec<u8> = text.iter().map(|&c| u8::try_from(c).unwrap_or(0xFF)).collect();
        done(take(&text, flags, out, size, skipped, kind))
    }
}
