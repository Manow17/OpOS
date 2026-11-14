//! Key and value names: case-insensitive comparison, the `lh` hash, and
//! the one-byte ("compressed") form names take in a hive file when every
//! character fits in a byte.
//!
//! Names are UTF-16, as the NT services take them. They compare as Windows
//! compares them in a hive: character by character after upper-casing,
//! the shorter name first when one is a prefix of the other.

use core::cmp::Ordering;

/// Simple (one to one) upper case of a UTF-16 unit; units with no single
/// upper-case form (and surrogates) stay as they are.
pub fn upcase(c: u16) -> u16 {
    if c < 0x80 {
        return if (b'a' as u16..=b'z' as u16).contains(&c) { c - 0x20 } else { c };
    }
    let Some(ch) = char::from_u32(u32::from(c)) else { return c };
    let mut it = ch.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) if (u as u32) <= 0xFFFF => u as u16,
        _ => c,
    }
}

/// Compares two names without regard to case.
pub fn compare(a: &[u16], b: &[u16]) -> Ordering {
    for (&x, &y) in a.iter().zip(b) {
        match upcase(x).cmp(&upcase(y)) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    a.len().cmp(&b.len())
}

/// True if the names are the same without regard to case.
pub fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && compare(a, b) == Ordering::Equal
}

/// The hash an `lh` subkey list stores for a name.
pub fn hash(name: &[u16]) -> u32 {
    name.iter().fold(0u32, |h, &c| h.wrapping_mul(37).wrapping_add(u32::from(upcase(c))))
}

/// True if the name can be stored one byte per character (Latin-1).
pub fn compressible(name: &[u16]) -> bool {
    name.iter().all(|&c| c <= 0xFF)
}

/// Bytes the name takes in a hive file.
pub fn stored_len(name: &[u16]) -> usize {
    if compressible(name) { name.len() } else { name.len() * 2 }
}

/// Appends the name as stored in a hive file.
pub fn store(name: &[u16], out: &mut [u8]) {
    if compressible(name) {
        for (o, &c) in out.iter_mut().zip(name) {
            *o = c as u8;
        }
    } else {
        for (o, &c) in out.chunks_exact_mut(2).zip(name) {
            o.copy_from_slice(&c.to_le_bytes());
        }
    }
}

/// A UTF-16 name from `s` (test and kernel convenience).
pub fn utf16(s: &str) -> alloc::vec::Vec<u16> {
    s.encode_utf16().collect()
}
