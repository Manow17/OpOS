//! CRC-32, Adler-32, inflate and PNG against known data and pixels.

use super::argb;
use super::enc::{self, channels, Mode, Png, Rng};
use crate::{crc, decode, inflate, Error};
use std::vec::Vec;
use std::{format, vec};

#[test]
fn checksums() {
    assert_eq!(crc::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(inflate::adler32(b"Wikipedia"), 0x11E6_0398);
    let mut rng = Rng(3);
    for n in [0usize, 1, 7, 8, 9, 100, 5551, 5552, 5553, 70000] {
        let d: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
        assert_eq!(crc::crc32(&d), enc::crc32_slow(&d), "crc of {n} bytes");
        assert_eq!(inflate::adler32(&d), enc::adler32(&d), "adler of {n} bytes");
        let (a, b) = d.split_at(n / 3);
        assert_eq!(crc::update(crc::crc32(a), b), crc::crc32(&d));
    }
    // All 0xFF bytes: the Adler sums at their largest.
    let d = vec![0xFFu8; 100_000];
    assert_eq!(inflate::adler32(&d), enc::adler32(&d));
}

/// Data of several kinds: random, repetitive, runs, text-like.
fn samples(rng: &mut Rng) -> Vec<Vec<u8>> {
    let mut out = vec![Vec::new(), vec![42], vec![0; 1000], (0..=255).collect()];
    out.push((0..70_000).map(|_| rng.byte()).collect());
    out.push((0..100_000).map(|i| (i % 251) as u8 ^ (i / 997) as u8).collect());
    let words: [&[u8]; 6] = [b"pixel ", b"window ", b"OpOS ", b"deflate ", b"\n", b"the "];
    let mut text = Vec::new();
    while text.len() < 50_000 {
        text.extend_from_slice(words[rng.below(6) as usize]);
    }
    out.push(text);
    let mut runs = Vec::new();
    while runs.len() < 40_000 {
        let b = rng.byte();
        runs.extend(std::iter::repeat_n(b, 1 + rng.below(600) as usize));
    }
    out.push(runs);
    out
}

#[test]
fn inflate_every_block_type() {
    let mut rng = Rng(9);
    for (i, data) in samples(&mut rng).iter().enumerate() {
        for mode in [Mode::Stored, Mode::Fixed, Mode::Dynamic, Mode::Mixed(i as u64 + 1), Mode::Mixed(77 * i as u64 + 5)] {
            let z = enc::zlib(data, mode);
            let mut out = vec![0u8; data.len()];
            assert_eq!(inflate::zlib(&z, &mut out), Ok(data.len()), "sample {i} {mode:?}");
            assert!(out == *data, "sample {i} {mode:?}");
            // One byte less room: an error, not an overflow.
            if !data.is_empty() {
                let mut small = vec![0u8; data.len() - 1];
                assert_eq!(inflate::zlib(&z, &mut small), Err(Error::Corrupt("too much data")), "sample {i} {mode:?}");
            }
            // The stream's own end is found: bytes after it are not read.
            let raw = enc::deflate(data, mode);
            let mut tail = raw.clone();
            tail.extend([1, 2, 3]);
            assert_eq!(inflate::inflate(&tail, &mut out), Ok((raw.len(), data.len())));
        }
    }
}

#[test]
fn inflate_rejects_bad_streams() {
    let mut out = vec![0u8; 1000];
    let bad = |bytes: &[u8]| inflate::inflate(bytes, &mut vec![0u8; 1000]);
    // Block type 3.
    assert_eq!(bad(&[0b111]), Err(Error::Corrupt("reserved block type")));
    // Stored block whose NLEN is wrong.
    assert_eq!(bad(&[1, 5, 0, 0xFA, 0xFE, 1, 2, 3, 4, 5]), Err(Error::Corrupt("stored block length")));
    // Stored block cut short.
    assert_eq!(bad(&[1, 5, 0, 0xFA, 0xFF, 1, 2]), Err(Error::Truncated));
    // Fixed block: a match before any output (length 3 = code 257 =
    // 0000001, distance 1 = 00000).
    let mut w = Vec::new();
    let bits: [(u32, u32); 4] = [(1, 1), (1, 2), (0b0000001u32.reverse_bits() >> 25, 7), (0, 5)];
    let (mut acc, mut n) = (0u32, 0);
    for (v, k) in bits {
        acc |= v << n;
        n += k;
    }
    w.extend(acc.to_le_bytes());
    assert_eq!(bad(&w), Err(Error::Corrupt("distance too far back")));
    // Dynamic header with 287 literal/length codes (HLIT = 30).
    assert_eq!(bad(&[0b0000_0101 | 30 << 3, 0, 0]), Err(Error::Corrupt("too many codes")));
    // Dynamic header whose code length code is over-subscribed (three
    // lengths of 1).
    // Final, dynamic, HLIT 257, HDIST 1, HCLEN 4 (all zero fields).
    let mut acc: u64 = 1 | 2 << 1;
    let mut n = 3 + 5 + 5 + 4;
    for _ in 0..3 {
        acc |= 1 << n;
        n += 3;
    }
    assert_eq!(bad(&acc.to_le_bytes()), Err(Error::Corrupt("over-subscribed Huffman code")));
    // Truncated at every length: errors, never a panic.
    let data: Vec<u8> = (0..5000u32).map(|i| (i * i / 7) as u8).collect();
    for mode in [Mode::Stored, Mode::Fixed, Mode::Dynamic] {
        let z = enc::zlib(&data, mode);
        for cut in 0..z.len() {
            let r = inflate::zlib(&z[..cut], &mut out);
            assert!(r.is_err(), "{mode:?} cut at {cut} of {}", z.len());
        }
    }
    // zlib header and checksum.
    let z = enc::zlib(b"hello", Mode::Fixed);
    let mut o = [0u8; 5];
    let mut f = z.clone();
    f[0] = 0x79;
    assert_eq!(inflate::zlib(&f, &mut o), Err(Error::Corrupt("zlib compression method")));
    let mut f = z.clone();
    f[1] ^= 1;
    assert_eq!(inflate::zlib(&f, &mut o), Err(Error::Corrupt("zlib header check")));
    let mut f = z.clone();
    *f.last_mut().unwrap() ^= 1;
    assert_eq!(inflate::zlib(&f, &mut o), Err(Error::Corrupt("zlib checksum")));
    let f = [0x78, 0xBB, 0, 0, 0, 0];
    assert_eq!(inflate::zlib(&f, &mut o), Err(Error::Corrupt("zlib preset dictionary")));
}

/// The pixel a PNG sample set gives, by the rules the decoder documents.
fn expected(p: &Png) -> Vec<u32> {
    let ch = channels(p.colour);
    let d = p.depth as u32;
    let to8 = |v: u16| -> u32 { if d == 16 { (v >> 8) as u32 } else if d == 8 { v as u32 } else { v as u32 * 255 / ((1 << d) - 1) } };
    let key: Option<Vec<u16>> = if p.trns.is_empty() || p.colour == 3 {
        None
    } else {
        let mask = if d == 16 { 0xFFFF } else { (1u16 << d) - 1 };
        Some(p.trns.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]]) & mask).collect())
    };
    (0..p.width * p.height)
        .map(|i| {
            let s = &p.samples[i * ch..(i + 1) * ch];
            let keyed = key.as_ref().is_some_and(|k| k[..] == s[..]);
            match p.colour {
                0 => argb(if keyed { 0 } else { 255 }, to8(s[0]) as u8, to8(s[0]) as u8, to8(s[0]) as u8),
                2 => argb(if keyed { 0 } else { 255 }, to8(s[0]) as u8, to8(s[1]) as u8, to8(s[2]) as u8),
                3 => match p.palette.get(s[0] as usize) {
                    Some(c) => argb(p.trns.get(s[0] as usize).copied().unwrap_or(255), c[0], c[1], c[2]),
                    None => argb(255, 0, 0, 0),
                },
                4 => argb(to8(s[1]) as u8, to8(s[0]) as u8, to8(s[0]) as u8, to8(s[0]) as u8),
                _ => argb(to8(s[3]) as u8, to8(s[0]) as u8, to8(s[1]) as u8, to8(s[2]) as u8),
            }
        })
        .collect()
}

fn check(name: &str, p: &Png) {
    let f = p.file();
    let img = decode(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!((img.width as usize, img.height as usize), (p.width, p.height), "{name}");
    let want = expected(p);
    if let Some(i) = (0..want.len()).find(|&i| img.pixels[i] != want[i]) {
        panic!("{name}: pixel ({}, {}) is {:08x}, not {:08x}", i % p.width, i / p.width, img.pixels[i], want[i]);
    }
    assert_eq!(img.alpha, want.iter().any(|&p| p >> 24 != 255), "{name}: alpha");
}

/// Samples with gradients, noise and the extreme values.
fn png_samples(w: usize, h: usize, colour: u8, depth: u8, rng: &mut Rng, palette_len: usize) -> Vec<u16> {
    let ch = channels(colour);
    let max = if colour == 3 { palette_len as u32 - 1 } else { (1u32 << depth) - 1 };
    let mut s = Vec::with_capacity(w * h * ch);
    for y in 0..h {
        for x in 0..w {
            for c in 0..ch {
                let v = match (x + y + c) % 4 {
                    0 => (x * 7 + y * 3 + c * 50) as u32 % (max + 1),
                    1 => rng.below(max as u64 + 1) as u32,
                    2 => if (x ^ y) & 1 == 0 { 0 } else { max },
                    _ => (max as u64 * x as u64 / w.max(1) as u64) as u32,
                };
                s.push(v as u16);
            }
        }
    }
    s
}

#[test]
fn every_colour_type_depth_filter_and_interlace() {
    let mut rng = Rng(21);
    let kinds: [(u8, &[u8]); 5] = [(0, &[1, 2, 4, 8, 16]), (2, &[8, 16]), (3, &[1, 2, 4, 8]), (4, &[8, 16]), (6, &[8, 16])];
    let sizes = [(1, 1), (2, 3), (5, 5), (9, 9), (33, 17), (8, 1), (1, 13), (70, 3)];
    let mut n = 0;
    for (colour, depths) in kinds {
        for &depth in depths {
            for &(w, h) in &sizes {
                for interlace in [false, true] {
                    let filter = (n % 6) as u8;
                    let mode = [Mode::Stored, Mode::Fixed, Mode::Dynamic, Mode::Mixed(n as u64)][n % 4];
                    n += 1;
                    let palette: Vec<[u8; 3]> =
                        if colour == 3 { (0..(1usize << depth).min(1 + rng.below(256) as usize)).map(|_| [rng.byte(), rng.byte(), rng.byte()]).collect() } else { Vec::new() };
                    let samples = png_samples(w, h, colour, depth, &mut rng, palette.len().max(1));
                    let p = Png {
                        width: w,
                        height: h,
                        depth,
                        colour,
                        samples,
                        palette,
                        trns: Vec::new(),
                        interlace,
                        filter,
                        mode,
                        idat_size: 1 + rng.below(200) as usize,
                        seed: n as u64,
                    };
                    check(&format!("colour {colour} depth {depth} {w}x{h} interlace {interlace} filter {filter} {mode:?}"), &p);
                }
            }
        }
    }
    // Larger images with each filter alone.
    for filter in 0..6 {
        for (colour, depth) in [(2u8, 8u8), (6, 16), (0, 4)] {
            let samples = png_samples(97, 61, colour, depth, &mut rng, 1);
            let p = Png { width: 97, height: 61, depth, colour, samples, palette: Vec::new(), trns: Vec::new(), interlace: filter % 2 == 1, filter, mode: Mode::Dynamic, idat_size: 8192, seed: 3 };
            check(&format!("97x61 colour {colour} depth {depth} filter {filter}"), &p);
        }
    }
}

#[test]
fn transparency() {
    let mut rng = Rng(33);
    // Colour keys for greyscale and truecolour at every depth; the key's
    // bits above the depth are masked off.
    for (colour, depth) in [(0u8, 1u8), (0, 2), (0, 4), (0, 8), (0, 16), (2, 8), (2, 16)] {
        let (w, h) = (23, 11);
        let mut samples = png_samples(w, h, colour, depth, &mut rng, 1);
        let ch = channels(colour);
        let key: Vec<u16> = samples[5 * ch..6 * ch].to_vec();
        // A near miss: same high byte, other low byte.
        if depth == 16 {
            samples[7 * ch] = key[0] ^ 1;
        }
        let high = if depth < 16 { 0xFF00u16 & !((1 << depth) - 1) } else { 0 };
        let trns: Vec<u8> = key.iter().flat_map(|&k| (k | high).to_be_bytes()).collect();
        let p = Png { width: w, height: h, depth, colour, samples, palette: Vec::new(), trns, interlace: false, filter: 5, mode: Mode::Dynamic, idat_size: 50, seed: 1 };
        check(&format!("key colour {colour} depth {depth}"), &p);
    }
    // Palette alpha, fewer entries than the palette (the rest opaque),
    // and an index past the palette (opaque black).
    for depth in [1u8, 2, 4, 8] {
        let n = 1usize << depth;
        let palette: Vec<[u8; 3]> = (0..n).map(|_| [rng.byte(), rng.byte(), rng.byte()]).collect();
        let trns: Vec<u8> = (0..n / 2 + 1).map(|_| rng.byte()).collect();
        let mut samples = png_samples(19, 7, 3, depth, &mut rng, n);
        let p = Png { width: 19, height: 7, depth, colour: 3, samples: samples.clone(), palette: palette.clone(), trns: trns.clone(), interlace: depth == 2, filter: 5, mode: Mode::Dynamic, idat_size: 30, seed: 2 };
        check(&format!("palette alpha depth {depth}"), &p);
        if depth > 1 {
            samples[3] = (n - 1) as u16;
            let short: Vec<[u8; 3]> = palette[..n - 1].to_vec();
            let p = Png { width: 19, height: 7, depth, colour: 3, samples, palette: short, trns: Vec::new(), interlace: false, filter: 0, mode: Mode::Stored, idat_size: 1000, seed: 2 };
            check(&format!("index past the palette, depth {depth}"), &p);
        }
    }
}

/// A valid small PNG to break.
pub fn small_png() -> Vec<u8> {
    let mut rng = Rng(1);
    let samples = png_samples(10, 6, 2, 8, &mut rng, 1);
    Png { width: 10, height: 6, depth: 8, colour: 2, samples, palette: Vec::new(), trns: Vec::new(), interlace: false, filter: 5, mode: Mode::Dynamic, idat_size: 40, seed: 4 }.file()
}

#[test]
fn bad_pngs() {
    let good = small_png();
    assert!(decode(&good).is_ok());
    // Chunks in order: signature, IHDR at 8, gAMA at 33, tEXt...
    let mut f = good.clone();
    f[42] ^= 1; // gAMA's data
    assert_eq!(decode(&f), Err(Error::Corrupt("chunk CRC")));
    // A bad IHDR, its CRC made right again.
    let with_ihdr = |depth: u8, colour: u8, interlace: u8, w: u32| {
        let mut f = good.clone();
        f[16..20].copy_from_slice(&w.to_be_bytes());
        f[24] = depth;
        f[25] = colour;
        f[28] = interlace;
        let c = enc::crc32_slow(&f[12..29]);
        f[29..33].copy_from_slice(&c.to_be_bytes());
        decode(&f)
    };
    assert_eq!(with_ihdr(16, 3, 0, 10), Err(Error::Corrupt("colour type and bit depth")));
    assert_eq!(with_ihdr(8, 5, 0, 10), Err(Error::Corrupt("colour type and bit depth")));
    assert_eq!(with_ihdr(8, 2, 2, 10), Err(Error::Corrupt("interlace method")));
    assert_eq!(with_ihdr(8, 2, 0, 0), Err(Error::Corrupt("image size")));
    assert_eq!(with_ihdr(8, 2, 0, 20000), Err(Error::TooLarge));
    // The rows say less than the header: the image data runs out.
    assert_eq!(with_ihdr(8, 2, 0, 11), Err(Error::Corrupt("not enough image data")));
    assert_eq!(with_ihdr(8, 2, 0, 9), Err(Error::Corrupt("too much data")));
    assert!(with_ihdr(8, 0, 0, 10).is_err());
    // No IEND.
    assert_eq!(decode(&good[..good.len() - 12]), Err(Error::Truncated));
    // An unknown critical chunk.
    let mut f = good[..33].to_vec();
    enc::chunk(&mut f, b"OPOS", b"x");
    f.extend(&good[33..]);
    assert_eq!(decode(&f), Err(Error::Unsupported("unknown critical chunk")));
    // A palette image without a palette.
    let p = Png { width: 2, height: 2, depth: 8, colour: 3, samples: vec![0; 4], palette: Vec::new(), trns: Vec::new(), interlace: false, filter: 0, mode: Mode::Stored, idat_size: 99, seed: 1 };
    assert_eq!(decode(&p.file()), Err(Error::Corrupt("no PLTE")));
    // A bad filter type.
    let mut raw = vec![5u8, 1, 2, 3];
    raw.extend([0u8, 1, 2, 3]);
    let mut f = crate::png::SIGNATURE.to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend(2u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    enc::chunk(&mut f, b"IHDR", &ihdr);
    enc::chunk(&mut f, b"IDAT", &enc::zlib(&raw, Mode::Fixed));
    enc::chunk(&mut f, b"IEND", &[]);
    assert_eq!(decode(&f), Err(Error::Corrupt("filter type")));
    // IDAT chunks with another chunk between them.
    let mut f = crate::png::SIGNATURE.to_vec();
    enc::chunk(&mut f, b"IHDR", &ihdr);
    raw[0] = 0;
    let z = enc::zlib(&raw, Mode::Stored);
    enc::chunk(&mut f, b"IDAT", &z[..5]);
    enc::chunk(&mut f, b"tEXt", b"a\0b");
    enc::chunk(&mut f, b"IDAT", &z[5..]);
    enc::chunk(&mut f, b"IEND", &[]);
    assert_eq!(decode(&f), Err(Error::Corrupt("IDAT chunks not consecutive")));
}
