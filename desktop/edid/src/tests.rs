//! EDIDs built here, field by field.

use super::*;
use alloc::vec;

fn sum(b: &mut [u8]) {
    b[127] = b[..127].iter().fold(0u8, |s, &v| s.wrapping_sub(v));
}

/// A detailed timing: 10 kHz units, then each direction's pixels and blank.
fn detailed(clock: u16, [w, wb]: [u16; 2], [h, hb]: [u16; 2]) -> [u8; DETAILED] {
    let mut d = [0; DETAILED];
    d[..2].copy_from_slice(&clock.to_le_bytes());
    for (at, v, b) in [(2, w, wb), (5, h, hb)] {
        d[at] = v as u8;
        d[at + 1] = b as u8;
        d[at + 2] = (v >> 8 << 4) as u8 | (b >> 8) as u8;
    }
    d
}

const FULL_HD: ([u16; 2], [u16; 2]) = ([1920, 280], [1080, 45]);

/// 1920x1080 preferred, 1280x800 and 1440x900 as standard timings, 640x480
/// and 1024x768 as established ones.
fn base() -> Vec<u8> {
    let mut b = vec![0u8; BLOCK];
    b[..8].copy_from_slice(&HEADER);
    b[18..20].copy_from_slice(&[1, 4]);
    b[35] = 0x20;
    b[36] = 0x08;
    b[38..54].fill(1);
    b[38..42].copy_from_slice(&[(1280 / 8 - 31) as u8, 0, (1440 / 8 - 31) as u8, 15]);
    b[54..72].copy_from_slice(&detailed(14850, FULL_HD.0, FULL_HD.1));
    sum(&mut b);
    b
}

fn with(mut base: Vec<u8>, change: impl Fn(&mut [u8])) -> Vec<u8> {
    change(&mut base);
    sum(&mut base);
    base
}

fn extended(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut e = with(base(), |b| b[126] = blocks.len() as u8);
    blocks.iter().for_each(|b| e.extend(b));
    e
}

const BASE: [Mode; 5] = [(1920, 1080, 60_000), (1280, 800, 60_000), (1440, 900, 75_000), (640, 480, 60_000), (1024, 768, 60_000)];

#[test]
fn the_base_block() {
    assert_eq!(edid_modes(&base()), BASE);
}

#[test]
fn descriptors() {
    let e = with(base(), |b| {
        b[72..78].copy_from_slice(&[0, 0, 0, 0xFA, 0, (1600 / 8 - 31) as u8]);
        b[78] = 0xC0; // 16:9
        b[79..90].fill(1);
        // 1200 lines, 16:10, at 60 Hz with reduced blanking.
        b[90..99].copy_from_slice(&[0, 0, 0, 0xF8, 0, 1, 0x57, 0x28, 0x01]);
    });
    let m = edid_modes(&e);
    assert_eq!(m[0], BASE[0]);
    assert!(m.contains(&(1600, 900, 60_000)) && m.contains(&(1920, 1200, 60_000)), "{m:?}");
    assert_eq!(m.len(), BASE.len() + 2);
}

#[test]
fn interlaced_modes_are_left_out() {
    assert_eq!(edid_modes(&with(base(), |b| b[71] = 0x80)), BASE[1..]);
}

fn cta() -> Vec<u8> {
    let mut b = vec![0u8; BLOCK];
    // An audio block of 3 bytes, then video codes 16 (native), 97 and 7.
    b[..13].copy_from_slice(&[CTA, 3, 12, 0, 0x23, 9, 7, 7, 0x43, 0x90, 97, 7, 0]);
    b[12..30].copy_from_slice(&detailed(24150, [2560, 160], [1440, 41]));
    sum(&mut b);
    b
}

fn display_id() -> Vec<u8> {
    let mut b = vec![0u8; BLOCK];
    b[..5].copy_from_slice(&[DISPLAY_ID, 0x12, 23, 3, 0]);
    b[5..8].copy_from_slice(&[0x03, 0, 20]);
    let t = &mut b[8..28];
    t[..3].copy_from_slice(&(93_350u32 - 1).to_le_bytes()[..3]);
    for (at, v) in [(4, 5120u16), (6, 160), (12, 2880), (14, 82)] {
        t[at..at + 2].copy_from_slice(&(v - 1).to_le_bytes());
    }
    sum(&mut b);
    b
}

#[test]
fn extensions() {
    let m = edid_modes(&extended(&[cta(), display_id()]));
    assert_eq!(m[..5], BASE);
    assert_eq!(m[5..], [(2560, 1440, 59_951), (3840, 2160, 60_000), (5120, 2880, 59_689)]);
}

#[test]
fn damaged_blocks_are_passed_over() {
    let whole = extended(&[cta(), display_id()]);
    for i in 0..whole.len() {
        let mut e = whole.clone();
        e[i] ^= 0x10;
        let m = edid_modes(&e);
        match i / BLOCK {
            0 => assert!(m.is_empty(), "byte {i}: {m:?}"),
            1 => assert_eq!((m.len(), m[5].0), (6, 5120), "byte {i}"),
            _ => assert_eq!((m.len(), m[6].0), (7, 3840), "byte {i}"),
        }
    }
    for n in 0..whole.len() {
        let m = edid_modes(&whole[..n]).len();
        assert_eq!(m, [0, 5, 7][n / BLOCK], "{n} bytes");
    }
}

#[test]
fn lengths_that_lie() {
    for (block, at) in [(cta(), 2), (cta(), 4), (cta(), 8), (display_id(), 2), (display_id(), 7)] {
        for v in 0..=255 {
            let m = edid_modes(&extended(&[with(block.clone(), |b| b[at] = v)]));
            assert_eq!(m[..5], BASE, "byte {at} is {v}");
        }
    }
    // Every bit set, every bit clear.
    for v in [0u8, 0xFF] {
        let e = with(vec![v; BLOCK], |b| b[..8].copy_from_slice(&HEADER));
        assert!(edid_modes(&e).iter().all(|m| m.0 <= 16384 && m.1 <= 16384));
    }
    assert!(edid_modes(&[]).is_empty());
}
