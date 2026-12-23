//! Which formats 2.9 and 2.7 take, as measured on Windows.

use super::*;
use std::vec::Vec;

fn plain(tag: u16, channels: u16, rate: u32, bits: u16) -> WaveFormat {
    let block = channels.wrapping_mul(bits / 8);
    WaveFormat { tag, channels, rate, bytes_per_second: rate.wrapping_mul(block.into()), block, bits, extra: 0 }
}

fn take(version: Version, head: WaveFormat, tail: &[u8]) -> Result<Source, i32> {
    let mut bytes: Vec<u8> = Vec::new();
    let head = WaveFormat { extra: tail.len() as u16, ..head };
    // SAFETY: 18 bytes without padding.
    bytes.extend(unsafe { core::slice::from_raw_parts((&raw const head).cast::<u8>(), 18) });
    bytes.extend(tail);
    // SAFETY: the structure with the bytes that it announces.
    unsafe { read(version, bytes.as_ptr().cast()) }
}

fn extensible(valid: u16, mask: u32, sub: u16) -> Vec<u8> {
    let mut tail: Vec<u8> = valid.to_le_bytes().into();
    tail.extend(mask.to_le_bytes());
    tail.extend(u32::from(sub).to_le_bytes());
    tail.extend([0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    tail
}

fn adpcm_tail(samples: i16) -> Vec<u8> {
    let mut tail: Vec<u8> = samples.to_le_bytes().into();
    tail.extend(7i16.to_le_bytes());
    for (a, b) in adpcm::COEFFICIENTS {
        tail.extend(a.to_le_bytes());
        tail.extend(b.to_le_bytes());
    }
    tail
}

#[test]
fn plain_formats() {
    let ok = |f| take(Version::V9, f, &[]).is_ok();
    for bits in [8, 16, 24, 32] {
        assert!(ok(plain(TAG_PCM, 2, 48_000, bits)));
        assert_eq!(ok(plain(TAG_FLOAT, 2, 48_000, bits)), bits == 32);
    }
    for (channels, rate, right) in [(1, 1000, true), (64, 200_000, true), (65, 48_000, false), (0, 48_000, false), (2, 999, false), (2, 200_001, false)] {
        assert_eq!(ok(plain(TAG_PCM, channels, rate, 16)), right, "{channels} channels at {rate}");
    }
    let f = plain(TAG_PCM, 2, 48_000, 16);
    assert!(!ok(WaveFormat { block: 5, ..f }) && !ok(WaveFormat { bytes_per_second: 192_001, ..f }));
    for tag in [0, 6, 7, 0x11, 0x55, 0x165, 0x166] {
        assert_eq!(take(Version::V9, plain(tag, 2, 48_000, 16), &[]), Err(E_INVALID_CALL));
    }
}

#[test]
fn extensible_formats() {
    let v9 = |bits, tail: &[u8]| take(Version::V9, plain(TAG_EXTENSIBLE, 2, 48_000, bits), tail).is_ok();
    for (bits, valid, sub, right) in [(16, 16, 1, true), (16, 0, 1, true), (16, 8, 1, true), (16, 12, 1, false), (16, 17, 1, false), (24, 20, 1, true), (32, 24, 1, true), (32, 32, 3, true), (32, 0, 3, true), (32, 24, 3, false), (16, 16, 2, false)] {
        assert_eq!(v9(bits, &extensible(valid, 3, sub)), right, "{valid} of {bits} bits, kind {sub}");
    }
    for (mask, right) in [(0, true), (3, true), (0x8004_0000, true), (1, false), (7, false)] {
        assert_eq!(v9(16, &extensible(16, mask, 1)), right, "mask {mask:x}");
    }
    assert!(!v9(16, &extensible(16, 3, 1)[..21]));
    let v7 = |mask| take(Version::V7, plain(TAG_EXTENSIBLE, 2, 48_000, 16), &extensible(12, mask, 9));
    assert!(v7(3).is_ok());
    assert_eq!(v7(7), Err(E_INVALIDARG));
}

#[test]
fn adpcm_formats() {
    let f = |channels: u16, block, bits| WaveFormat { tag: TAG_ADPCM, channels, rate: 44_100, bytes_per_second: 0, block, bits, extra: 0 };
    let ok = |f, tail: &[u8]| take(Version::V9, f, tail).is_ok();
    for (samples, mono) in [(32, 22), (64, 38), (128, 70), (256, 134), (512, 262)] {
        assert!(ok(f(1, mono, 4), &adpcm_tail(samples)) && ok(f(2, 2 * mono, 4), &adpcm_tail(samples)));
        assert!(!ok(f(1, mono + 1, 4), &adpcm_tail(samples)) && !ok(f(1, mono, 16), &adpcm_tail(samples)));
    }
    let tail = adpcm_tail(128);
    for at in 2..tail.len() {
        let mut wrong = tail.clone();
        wrong[at] ^= 1;
        assert!(!ok(f(1, 70, 4), &wrong), "byte {at} is not looked at");
    }
    assert!(!ok(f(1, 70, 4), &tail[..28]) && !ok(f(1, 71, 4), &adpcm_tail(130)));
    let mut odd = tail;
    odd[4] = 1;
    assert!(take(Version::V7, f(1, 70, 4), &odd).is_ok());
}

#[test]
fn lenient_formats() {
    for f in [plain(TAG_PCM, 2, 0, 12), plain(TAG_PCM, 2, 48_000, 20), plain(0x55, 2, 48_000, 16)] {
        assert!(take(Version::V7, f, &[]).is_ok() && take(Version::V9, f, &[]).is_err());
    }
    assert_eq!(take(Version::V7, plain(TAG_PCM, 65, 48_000, 16), &[]), Err(abi::E_XAPO_CREATION_FAILED));
    assert_eq!(take(Version::V7, plain(0x161, 2, 48_000, 16), &[]), Err(E_NO_WMA));
}
