//! Writing DER. What reads it is `opos_crypto::der`.

use crate::oid;
use alloc::vec::Vec;
use opos_crypto::der::{BIT_STRING, INTEGER, NULL, OID, SEQUENCE};

/// An element of these parts.
pub fn element(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(length + 6);
    out.push(tag);
    if length < 0x80 {
        out.push(length as u8);
    } else {
        let digits = (usize::BITS - length.leading_zeros()).div_ceil(8);
        out.push(0x80 | digits as u8);
        (0..digits).rev().for_each(|i| out.push((length >> (8 * i)) as u8));
    }
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

/// A number that is not negative, of big-endian bytes.
pub fn unsigned(bytes: &[u8]) -> Vec<u8> {
    let bytes = &bytes[bytes.iter().take_while(|&&b| b == 0).count()..];
    let sign: &[u8] = if bytes.first().is_none_or(|b| b & 0x80 != 0) { &[0] } else { &[] };
    element(INTEGER, &[sign, bytes])
}

/// A number, as short as it goes.
pub fn int(n: i32) -> Vec<u8> {
    let bytes = n.to_be_bytes();
    let skip = (0..3).take_while(|&i| bytes[i] == (n >> 31) as u8 && ((bytes[i + 1] as i8) < 0) == (n < 0)).count();
    element(INTEGER, &[&bytes[skip..]])
}

pub fn bits(bytes: &[u8], unused: u8) -> Vec<u8> {
    element(BIT_STRING, &[&[unused], bytes])
}

/// Bits of which the last zeros do not count, as key usages are.
pub fn named_bits(bytes: &[u8]) -> Vec<u8> {
    let used = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let bytes = &bytes[..used];
    bits(bytes, bytes.last().map_or(0, |b| b.trailing_zeros() as u8))
}

pub fn identifier(text: &[u8]) -> Option<Vec<u8>> {
    Some(element(OID, &[&oid::content(text)?]))
}

/// An algorithm; none of its parameters are written as NULL.
pub fn algorithm(oid: &[u8], parameters: &[u8]) -> Option<Vec<u8>> {
    let parameters = if parameters.is_empty() { &[NULL, 0] } else { parameters };
    Some(element(SEQUENCE, &[&identifier(oid)?, parameters]))
}

pub fn key_info(oid: &[u8], parameters: &[u8], key: &[u8], unused: u8) -> Option<Vec<u8>> {
    Some(element(SEQUENCE, &[&algorithm(oid, parameters)?, &bits(key, unused)]))
}
