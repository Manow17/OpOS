//! Object identifiers: DER's bytes and the numbers with dots.

use alloc::vec::Vec;

pub const COMMON_NAME: &[u8] = b"2.5.4.3";
pub const ORGANIZATION: &[u8] = b"2.5.4.10";
pub const UNIT: &[u8] = b"2.5.4.11";
pub const MAIL: &[u8] = b"1.2.840.113549.1.9.1";
pub const SUBJECT_KEY: &[u8] = b"2.5.29.14";
pub const KEY_USAGE: &[u8] = b"2.5.29.15";
pub const ALT_NAME: &[u8] = b"2.5.29.17";
pub const ISSUER_ALT_NAME: &[u8] = b"2.5.29.18";
pub const BASIC_CONSTRAINTS: &[u8] = b"2.5.29.19";
pub const NAME_CONSTRAINTS: &[u8] = b"2.5.29.30";
pub const AUTHORITY_KEY: &[u8] = b"2.5.29.35";
pub const REVOCATION_LISTS: &[u8] = b"2.5.29.31";
pub const AUTHORITY_ACCESS: &[u8] = b"1.3.6.1.5.5.7.1.1";
pub const EXTENDED_USAGE: &[u8] = b"2.5.29.37";
pub const ANY_USAGE: &[u8] = b"2.5.29.37.0";
pub const SERVER: &[u8] = b"1.3.6.1.5.5.7.3.1";
pub const CLIENT: &[u8] = b"1.3.6.1.5.5.7.3.2";
pub const CODE_SIGNING: &[u8] = b"1.3.6.1.5.5.7.3.3";
pub const TIME_STAMPING: &[u8] = b"1.3.6.1.5.5.7.3.8";
pub const UPN: &[u8] = b"1.3.6.1.4.1.311.20.2.3";
pub const RSA: &[u8] = b"1.2.840.113549.1.1.1";

fn decimal(mut n: u64, out: &mut Vec<u8>) {
    let start = out.len();
    loop {
        out.push(b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out[start..].reverse();
}

/// The numbers of an identifier's content, or None if it is none.
pub fn text(content: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut n = 0u64;
    if content.last().is_none_or(|b| b & 0x80 != 0) {
        return None;
    }
    for &b in content {
        n = n.checked_mul(128)? | u64::from(b & 0x7F);
        if b & 0x80 == 0 {
            if out.is_empty() {
                let first = (n / 40).min(2);
                decimal(first, &mut out);
                n -= first * 40;
            }
            out.push(b'.');
            decimal(n, &mut out);
            n = 0;
        }
    }
    Some(out)
}

/// The content of the identifier with these numbers.
pub fn content(text: &[u8]) -> Option<Vec<u8>> {
    let mut numbers = core::str::from_utf8(text).ok()?.split('.').map(|p| p.parse::<u64>().ok());
    let (first, second) = (numbers.next()??, numbers.next()??);
    if first > 2 || first < 2 && second >= 40 {
        return None;
    }
    let mut out = Vec::new();
    for n in core::iter::once(second.checked_add(first * 40)).chain(numbers) {
        let n = n?;
        let digits = (64 - n.leading_zeros()).div_ceil(7).max(1);
        for i in (0..digits).rev() {
            out.push((n >> (7 * i)) as u8 & 0x7F | if i > 0 { 0x80 } else { 0 });
        }
    }
    Some(out)
}
