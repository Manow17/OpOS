//! Untrusted input: every truncation of every kind of file, damaged and
//! mutated files, and the size limits. Nothing may panic, and nothing may
//! allocate more than the limits allow.

use super::enc::{pack_rows, Bmp, Jpeg, Mode, Png, Rng};
use super::{peak_of, picture};
use crate::{decode_with, Error, Limits};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::string::String;
use std::time::Instant;
use std::vec::Vec;
use std::{format, println, vec};

/// Small files of every format and kind, all valid.
fn corpus() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut rng = Rng(77);
    // Bitmaps: indexed, 16-bit fields, 24, 32 with alpha, RLE.
    for (bpp, comp, header) in [(4u16, 0u32, 40u32), (8, 0, 12), (16, 3, 124), (24, 0, 40), (32, 3, 124), (1, 0, 40)] {
        // 32 pixels a row: no row padding, so every cut loses pixels.
        let (w, h) = (32usize, 5usize);
        let max = if bpp <= 8 { 1u64 << bpp } else { 1 << 32 };
        let vals: Vec<u32> = (0..w * h).map(|_| rng.below(max) as u32).collect();
        let b = Bmp {
            width: w as i32,
            height: if bpp == 24 { -(h as i32) } else { h as i32 },
            bpp,
            compression: comp,
            header,
            masks: if bpp == 16 { [0xF00, 0xF0, 0xF, 0xF000] } else { [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000] },
            palette: if bpp <= 8 { (0..1u32 << bpp).map(|i| i * 0x10101).collect() } else { Vec::new() },
            clr_used: 0,
            data: pack_rows(&vals, w, bpp as usize, bpp == 24),
        };
        out.push((format!("bmp {bpp}"), b.file()));
    }
    for four in [false, true] {
        let b = Bmp {
            width: 9,
            height: 4,
            bpp: if four { 4 } else { 8 },
            compression: if four { 2 } else { 1 },
            header: 40,
            masks: [0; 4],
            palette: (0..16).map(|i| i * 0x110000).collect(),
            clr_used: 16,
            data: vec![3, 0x12, 0, 3, 1, 2, 3, 0, 0, 0, 0, 2, 2, 1, 4, 5, 0, 0, 9, 7, 0, 1],
        };
        out.push((format!("rle {four}"), b.file()));
    }
    // PNGs of every colour type, interlaced or not.
    for (colour, depth, interlace) in [(0u8, 1u8, false), (0, 16, true), (2, 8, false), (3, 4, true), (4, 8, false), (6, 16, false), (6, 8, true)] {
        let (w, h) = (13usize, 9usize);
        let ch = super::enc::channels(colour);
        let max = if colour == 3 { 15 } else { (1u64 << depth) - 1 };
        let samples: Vec<u16> = (0..w * h * ch).map(|_| rng.below(max + 1) as u16).collect();
        let p = Png {
            width: w,
            height: h,
            depth,
            colour,
            samples,
            palette: if colour == 3 { (0..16).map(|i| [i as u8 * 16, 0, 255 - i as u8]).collect() } else { Vec::new() },
            trns: if colour == 3 { vec![0, 128, 255] } else { Vec::new() },
            interlace,
            filter: 5,
            mode: [Mode::Dynamic, Mode::Fixed, Mode::Stored][depth as usize % 3],
            idat_size: 64,
            seed: colour as u64 + 1,
        };
        out.push((format!("png {colour}/{depth}"), p.file()));
    }
    // JPEGs: greyscale, 4:2:0 with restarts, separate scans.
    let (w, h) = (24usize, 19usize);
    for (sampling, restart, separate) in [(vec![(1, 1)], 2, false), (vec![(2, 2), (1, 1), (1, 1)], 1, false), (vec![(2, 1), (1, 1), (1, 1)], 0, true)] {
        let j = Jpeg { width: w, height: h, rgb: picture(w, h, 3), sampling, quality: 70, restart, separate, rgb_space: false };
        out.push((format!("jpeg restart {restart} separate {separate}"), j.file()));
    }
    // And the files Windows made.
    for name in ["wic-8idx.bmp", "wic-565.bmp", "wic-4idx.png", "wic-64rgba-interlaced.png", "wic-420.jpg", "wic-444.jpg"] {
        out.push((name.into(), super::testdata(name)));
    }
    out
}


/// Limits for the damaged files: small enough that a size a mutation
/// makes up cannot cost much.
const SMALL: Limits = Limits { max_width: 512, max_height: 512, max_pixels: 1 << 16 };

/// The most a decode may allocate: the output and the largest working
/// buffers at the largest size the limits allow, plus copies of the input.
fn bound(input: usize) -> usize {
    // PNG: 8 bytes a pixel of rows plus filter bytes, 4 of output; JPEG:
    // planes padded to whole MCUs (at most 3 components of (w + 31) x
    // (h + 31)). 64 bytes a pixel covers both.
    64 * SMALL.max_pixels as usize + 2 * input + (1 << 16)
}

fn try_decode(name: &str, f: &[u8]) -> Result<crate::Image, Error> {
    let (r, peak) = peak_of(|| catch_unwind(AssertUnwindSafe(|| decode_with(f, &SMALL))));
    let r = r.unwrap_or_else(|_| panic!("{name}: the decoder panicked"));
    assert!(peak <= bound(f.len()), "{name}: allocated {peak} bytes");
    r
}

#[test]
fn every_truncation_is_an_error() {
    for (name, f) in corpus() {
        let whole = try_decode(&name, &f).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Every length for small files; many for larger ones. Only the
        // padding after a bitmap's last row may go without an error, and
        // then nothing may change.
        let step = (f.len() / 3000).max(1);
        for cut in (0..f.len()).step_by(step) {
            if let Ok(img) = try_decode(&format!("{name} cut at {cut}"), &f[..cut]) {
                assert!(name.contains("bmp") && f.len() - cut < 4 && img == whole, "{name} cut at {cut} of {} decoded", f.len());
            }
        }
    }
}

/// Sets the CRC of every chunk of a PNG that still has its structure.
fn reseal(f: &mut [u8]) {
    let mut pos = 8;
    while pos + 12 <= f.len() {
        let len = u32::from_be_bytes([f[pos], f[pos + 1], f[pos + 2], f[pos + 3]]) as usize;
        let Some(end) = pos.checked_add(8 + len).filter(|&e| e + 4 <= f.len()) else { return };
        let c = crate::crc::crc32(&f[pos + 4..end]);
        f[end..end + 4].copy_from_slice(&c.to_be_bytes());
        pos = end + 4;
    }
}

#[test]
fn mutated_files_never_panic() {
    let corpus = corpus();
    // OPOS_IMAGE_FUZZ=rounds[,seed] for a longer run by hand.
    let env = std::env::var("OPOS_IMAGE_FUZZ").unwrap_or_default();
    let mut parts = env.split(',').map(|p| p.trim().parse::<u64>().ok());
    let rounds = parts.next().flatten().unwrap_or(if cfg!(debug_assertions) { 1000 } else { 6000 });
    let mut rng = Rng(parts.next().flatten().unwrap_or(0x0BAD_5EED));
    let start = Instant::now();
    let (mut ok, mut errors) = (0, 0);
    for round in 0..rounds {
        for (name, f) in &corpus {
            let mut m = f.clone();
            for _ in 0..1 + rng.below(4) {
                if m.is_empty() {
                    break;
                }
                let at = rng.below(m.len() as u64) as usize;
                match rng.below(8) {
                    0..=2 => m[at] ^= 1 << rng.below(8),
                    3 => m[at] = rng.byte(),
                    4 => m[at] = [0, 0xFF, 0x7F, 0x80][rng.below(4) as usize],
                    5 => {
                        let n = (1 + rng.below(16) as usize).min(m.len() - at);
                        m.drain(at..at + n);
                    }
                    6 => {
                        let v: Vec<u8> = (0..1 + rng.below(16)).map(|_| rng.byte()).collect();
                        m.splice(at..at, v);
                    }
                    _ => {
                        // A header field set to an extreme.
                        let v = [0u8, 0xFF][rng.below(2) as usize];
                        let n = (1 + rng.below(4) as usize).min(m.len() - at);
                        m[at..at + n].fill(v);
                    }
                }
            }
            // Most PNG mutations would only meet the chunk CRCs: make them
            // right again half the time, so they reach inflate, the
            // filters and the conversion.
            if m.starts_with(&crate::png::SIGNATURE) && rng.below(2) == 0 {
                reseal(&mut m);
            }
            match try_decode(&format!("{name}, round {round}"), &m) {
                Ok(img) => {
                    assert_eq!(img.pixels.len(), img.width as usize * img.height as usize);
                    ok += 1
                }
                Err(_) => errors += 1,
            }
        }
    }
    println!("{} mutated files in {:.2} s: {ok} decoded, {errors} refused", rounds as usize * corpus.len(), start.elapsed().as_secs_f64());
}

#[test]
fn limits() {
    // Each format's largest size, refused before anything is allocated.
    let big = Limits { max_width: 100, max_height: 50, max_pixels: 3000 };
    let mut b = Bmp { width: 101, height: 1, bpp: 24, compression: 0, header: 40, masks: [0; 4], palette: Vec::new(), clr_used: 0, data: vec![0; 304] };
    assert_eq!(decode_with(&b.file(), &big), Err(Error::TooLarge));
    b.width = 100;
    assert!(decode_with(&b.file(), &big).is_ok());
    b.height = -51;
    assert_eq!(decode_with(&b.file(), &big), Err(Error::TooLarge));
    b.height = 31; // 3100 pixels
    assert_eq!(decode_with(&b.file(), &big), Err(Error::TooLarge));
    let p = |w: usize, h: usize| Png {
        width: w,
        height: h,
        depth: 8,
        colour: 0,
        samples: vec![0; w * h],
        palette: Vec::new(),
        trns: Vec::new(),
        interlace: false,
        filter: 0,
        mode: Mode::Dynamic,
        idat_size: 1000,
        seed: 1,
    };
    assert_eq!(decode_with(&p(101, 1).file(), &big), Err(Error::TooLarge));
    assert!(decode_with(&p(60, 50).file(), &big).is_ok());
    assert_eq!(decode_with(&p(60, 51).file(), &big), Err(Error::TooLarge));
    let j = |w: usize, h: usize| Jpeg { width: w, height: h, rgb: vec![[0, 0, 0]; w * h], sampling: vec![(1, 1)], quality: 50, restart: 0, separate: false, rgb_space: false };
    assert_eq!(decode_with(&j(100, 31).file(), &big), Err(Error::TooLarge));
    assert!(decode_with(&j(100, 30).file(), &big).is_ok());
    // A header claiming the largest default size with no data behind it:
    // refused before the image is allocated.
    let mut f = b.file();
    f[18..22].copy_from_slice(&16384i32.to_le_bytes());
    f[22..26].copy_from_slice(&2048i32.to_le_bytes());
    let (r, peak) = peak_of(|| crate::decode(&f));
    assert_eq!(r, Err(Error::Truncated));
    assert!(peak < 1 << 16, "{peak}");
    // A PNG whose few bytes of data could not fill it.
    let mut f = p(1, 1).file();
    f[16..24].copy_from_slice(&[0, 0, 0x40, 0, 0, 0, 0x08, 0]);
    let c = super::enc::crc32_slow(&f[12..29]);
    f[29..33].copy_from_slice(&c.to_be_bytes());
    let (r, peak) = peak_of(|| crate::decode(&f));
    assert_eq!(r, Err(Error::Corrupt("not enough image data")));
    assert!(peak < 1 << 16, "{peak}");
}

/// Limits raised to their largest: the PNG size sums overflowed (a panic
/// with overflow checks). Found by fuzzing.
#[test]
fn the_largest_limits_never_panic() {
    let x = crate::Limits { max_width: u32::MAX, max_height: u32::MAX, max_pixels: u64::MAX };
    for il in [0u8, 1] {
        let ihdr = [0x7F, 0xFF, 0xFF, 0xFF, 0x7F, 0xFF, 0xFF, 0xFF, 16, 6, 0, 0, il];
        let chunks: [(&[u8], &[u8]); 3] = [(b"IHDR", &ihdr), (b"IDAT", &[0x78, 1, 3, 0, 0, 0, 0, 1]), (b"IEND", &[])];
        let mut f = crate::png::SIGNATURE.to_vec();
        for (kind, data) in chunks {
            f.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let at = f.len();
            f.extend_from_slice(kind);
            f.extend_from_slice(data);
            let c = crate::crc::crc32(&f[at..]);
            f.extend_from_slice(&c.to_be_bytes());
        }
        assert!(std::panic::catch_unwind(|| crate::decode_with(&f, &x)).is_ok_and(|r| r.is_err()));
    }
}
