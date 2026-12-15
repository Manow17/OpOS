//! The decoder against streams Windows's own encoder wrote (.NET's
//! `DeflateStream`, through PowerShell), streams written by hand, and every
//! truncation and many bit flips of them. PNG's use of it (zlib streams of
//! every block type from an encoder of the tests' own) is tested in
//! `opos-image`.

use crate::inflate::{adler32, inflate, zlib};
use crate::{Error, crc};
use std::format;
use std::string::String;
use std::vec;
use std::vec::Vec;

/// The text `fox.deflate` holds: 200 numbered lines.
fn fox() -> Vec<u8> {
    let mut s = String::new();
    for i in 0..200 {
        s += &format!("Line {i} of the OpOS inflate test: the quick brown fox jumps over the lazy dog.\n");
    }
    s.into_bytes()
}

const FOX: &[u8] = include_bytes!("tests/fox.deflate");

#[test]
fn windows_streams() {
    let want = fox();
    let mut out = vec![0u8; want.len()];
    assert_eq!(inflate(FOX, &mut out), Ok((FOX.len(), want.len())));
    assert_eq!(out, want);
    // "abc" in one fixed-Huffman block.
    let mut out = [0u8; 3];
    assert_eq!(inflate(&[0x4b, 0x4c, 0x4a, 0x06, 0x00], &mut out), Ok((5, 3)));
    assert_eq!(&out, b"abc");
}

#[test]
fn stored_blocks() {
    // Two stored blocks: "ab" (not last), "cde" (last).
    let s = [0x00, 2, 0, 0xFD, 0xFF, b'a', b'b', 0x01, 3, 0, 0xFC, 0xFF, b'c', b'd', b'e'];
    let mut out = [0u8; 5];
    assert_eq!(inflate(&s, &mut out), Ok((s.len(), 5)));
    assert_eq!(&out, b"abcde");
    // A length whose complement disagrees.
    let mut bad = s;
    bad[3] = 0xFE;
    assert!(matches!(inflate(&bad, &mut out), Err(Error::Corrupt(_))));
    // An empty last stored block.
    assert_eq!(inflate(&[0x01, 0, 0, 0xFF, 0xFF], &mut []), Ok((5, 0)));
}

#[test]
fn the_buffer_is_never_overrun() {
    let want = fox();
    let mut short = vec![0u8; want.len() - 1];
    assert_eq!(inflate(FOX, &mut short), Err(Error::Corrupt("too much data")));
}

#[test]
fn every_truncation_is_an_error() {
    let mut out = vec![0u8; fox().len()];
    for cut in 0..FOX.len() {
        let r = inflate(&FOX[..cut], &mut out);
        assert!(r.is_err(), "{cut} bytes: {r:?}");
    }
}

/// Bit flips anywhere give an error or some output, never a panic.
#[test]
fn bit_flips_do_not_panic() {
    let mut out = vec![0u8; fox().len() + 100];
    let mut seed = 0x1234_5678u32;
    for i in 0..FOX.len() * 8 {
        let mut f = FOX.to_vec();
        f[i / 8] ^= 1 << (i % 8);
        let _ = inflate(&f, &mut out);
        // And a second, random flip.
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let j = (seed >> 8) as usize % (FOX.len() * 8);
        f[j / 8] ^= 1 << (j % 8);
        let _ = inflate(&f, &mut out);
    }
}

#[test]
fn checksums() {
    assert_eq!(crc::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc::crc32(b""), 0);
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    // zlib: header 78 9C around the fox stream, Adler-32 at the end.
    let mut z = vec![0x78, 0x9C];
    z.extend_from_slice(FOX);
    z.extend_from_slice(&adler32(&fox()).to_be_bytes());
    let mut out = vec![0u8; fox().len()];
    assert_eq!(zlib(&z, &mut out), Ok(out.len()));
    let n = z.len();
    z[n - 1] ^= 1;
    assert_eq!(zlib(&z, &mut out), Err(Error::Corrupt("zlib checksum")));
}
