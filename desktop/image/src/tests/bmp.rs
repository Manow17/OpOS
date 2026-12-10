//! BMP: every header, depth and compression, top-down and bottom-up,
//! against the pixels the file was made from.

use super::argb;
use super::enc::{pack_rows, Bmp, Rng};
use crate::{decode, Error};
use std::vec::Vec;
use std::{format, vec};

fn check(name: &str, b: &Bmp, want: &[u32]) {
    let img = decode(&b.file()).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!((img.width as i32, img.height as i32), (b.width, b.height.abs()), "{name}");
    if let Some(i) = (0..want.len()).find(|&i| img.pixels[i] != want[i]) {
        panic!("{name}: pixel ({}, {}) is {:08x}, not {:08x}", i % b.width as usize, i / b.width as usize, img.pixels[i], want[i]);
    }
    assert_eq!(img.alpha, want.iter().any(|&p| p >> 24 != 255), "{name}: alpha");
}

/// A field of `bits` bits widened by repeating it (what WIC does).
fn widen(v: u32, bits: u32) -> u32 {
    if bits >= 8 {
        return v >> (bits - 8);
    }
    let mut out = 0;
    let mut have = 0;
    while have < 8 {
        out = out << bits | v;
        have += bits;
    }
    out >> (have - 8)
}

fn bmp(w: i32, h: i32, bpp: u16, compression: u32, header: u32) -> Bmp {
    Bmp { width: w, height: h, bpp, compression, header, masks: [0; 4], palette: Vec::new(), clr_used: 0, data: Vec::new() }
}

#[test]
fn indexed_depths_and_headers() {
    let mut rng = Rng(7);
    for bpp in [1u16, 2, 4, 8] {
        for header in [12u32, 40, 108, 124] {
            for top_down in [false, true] {
                if header == 12 && (top_down || bpp == 2) {
                    continue;
                }
                for colours in [1usize << bpp, (1 << bpp) / 2 + 1, 2] {
                    let (w, h) = (1 + rng.below(40) as usize, 1 + rng.below(20) as usize);
                    let mut b = bmp(w as i32, if top_down { -(h as i32) } else { h as i32 }, bpp, 0, header);
                    b.palette = (0..colours).map(|_| rng.next() as u32 & 0x00FF_FFFF).collect();
                    b.clr_used = if colours == 1 << bpp && rng.below(2) == 0 { 0 } else { colours as u32 };
                    if header == 12 {
                        b.clr_used = 0;
                        b.palette.resize(1 << bpp, 0x123456);
                    }
                    let idx: Vec<u32> = (0..w * h).map(|_| rng.below(b.palette.len() as u64) as u32).collect();
                    b.data = pack_rows(&idx, w, bpp as usize, top_down);
                    let want: Vec<u32> = idx.iter().map(|&i| 0xFF00_0000 | b.palette[i as usize]).collect();
                    check(&format!("{bpp} bpp, header {header}, top-down {top_down}, {colours} colours"), &b, &want);
                }
            }
        }
    }
    // An index past the colour table is opaque black.
    let mut b = bmp(4, 1, 8, 0, 40);
    b.palette = vec![0x102030, 0x405060];
    b.clr_used = 2;
    b.data = vec![0, 1, 2, 255];
    check("index past the table", &b, &[argb(255, 0x10, 0x20, 0x30), argb(255, 0x40, 0x50, 0x60), argb(255, 0, 0, 0), argb(255, 0, 0, 0)]);
}

#[test]
fn true_colour_and_bit_fields() {
    let mut rng = Rng(11);
    let (w, h) = (13usize, 9usize);
    // (name, bpp, compression, header, masks)
    let cases: [(&str, u16, u32, u32, [u32; 4]); 14] = [
        ("555 BI_RGB", 16, 0, 40, [0x7C00, 0x3E0, 0x1F, 0]),
        ("565 bit fields", 16, 3, 40, [0xF800, 0x7E0, 0x1F, 0]),
        ("565 bit fields, V4", 16, 3, 108, [0xF800, 0x7E0, 0x1F, 0]),
        ("4444 with alpha, V5", 16, 3, 124, [0xF00, 0xF0, 0xF, 0xF000]),
        ("1555 alpha bit fields", 16, 6, 40, [0x7C00, 0x3E0, 0x1F, 0x8000]),
        ("24 bits", 24, 0, 40, [0; 4]),
        ("24 bits, core header", 24, 0, 12, [0; 4]),
        ("24 bits, V5", 24, 0, 124, [0; 4]),
        ("32 BI_RGB (fourth byte unused)", 32, 0, 40, [0xFF_0000, 0xFF00, 0xFF, 0]),
        ("32 bit fields, no alpha", 32, 3, 40, [0xFF_0000, 0xFF00, 0xFF, 0]),
        ("32 BGRA, V5", 32, 3, 124, [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000]),
        ("32 RGBA order, V3 header", 32, 3, 56, [0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000]),
        ("32 10-10-10-2, V4", 32, 3, 108, [0x3FF0_0000, 0xF_FC00, 0x3FF, 0xC000_0000]),
        ("32 bit fields, V2 header", 32, 3, 52, [0xFF00, 0xFF_0000, 0xFF00_0000, 0]),
    ];
    for (name, bpp, comp, header, masks) in cases {
        for top_down in [false, true] {
            if header == 12 && top_down {
                continue;
            }
            let mut b = bmp(w as i32, if top_down { -(h as i32) } else { h as i32 }, bpp, comp, header);
            b.masks = masks;
            let vals: Vec<u32> = (0..w * h).map(|_| rng.next() as u32 & if bpp == 16 { 0xFFFF } else if bpp == 24 { 0xFF_FFFF } else { !0 }).collect();
            b.data = pack_rows(&vals, w, bpp as usize, top_down);
            let want: Vec<u32> = vals
                .iter()
                .map(|&v| {
                    if bpp == 24 {
                        return 0xFF00_0000 | v;
                    }
                    let f = |m: u32| -> u32 {
                        if m == 0 {
                            return 0;
                        }
                        let s = m.trailing_zeros();
                        widen((v & m) >> s, 32 - m.leading_zeros() - s)
                    };
                    let a = if masks[3] == 0 { 255 } else { f(masks[3]) };
                    a << 24 | f(masks[0]) << 16 | f(masks[1]) << 8 | f(masks[2])
                })
                .collect();
            check(&format!("{name}, top-down {top_down}"), &b, &want);
        }
    }
    // 5 and 6 bits widen as WIC widens them.
    assert_eq!((0..32).map(|v| widen(v, 5)).collect::<Vec<_>>()[..6], [0, 8, 16, 24, 33, 41]);
    assert_eq!(widen(32, 6), 130);
}

/// An RLE picture: (palette index or none for skipped) per pixel, top row
/// first, and the codes that make it.
fn rle_case(four: bool, w: usize, h: usize, rng: &mut Rng, top_down: bool) -> (Vec<u8>, Vec<Option<u8>>) {
    let mut px: Vec<Option<u8>> = vec![None; w * h];
    let mut codes = Vec::new();
    let max = if four { 16 } else { 256 };
    // Rows in file order.
    let rows: Vec<usize> = if top_down { (0..h).collect() } else { (0..h).rev().collect() };
    let (mut x, mut fy) = (0usize, 0usize);
    let stop = h - rng.below(2) as usize; // end the bitmap early sometimes
    while fy < stop {
        let y = rows[fy];
        if x >= w {
            codes.extend([0, 0]);
            x = 0;
            fy += 1;
            continue;
        }
        match rng.below(10) {
            0 if fy + 1 < stop => {
                // Delta.
                let (dx, dy) = (rng.below(3) as usize, rng.below(2) as usize);
                if x + dx > w {
                    continue;
                }
                codes.extend([0, 2, dx as u8, dy as u8]);
                x += dx;
                fy += dy;
            }
            1..=4 => {
                // A run, maybe past the end of the row (dropped).
                let n = 1 + rng.below((w - x + 2) as u64) as usize;
                let c = rng.byte();
                codes.extend([n as u8, c]);
                for k in 0..n {
                    if x + k < w {
                        let i = if four { if k % 2 == 0 { c >> 4 } else { c & 15 } } else { c };
                        px[y * w + x + k] = Some(i);
                    }
                }
                x += n;
            }
            _ => {
                // A literal run of 3 or more.
                let n = (3 + rng.below(6) as usize).min(255);
                let lit: Vec<u8> = (0..n).map(|_| rng.below(max) as u8).collect();
                codes.extend([0, n as u8]);
                let mut bytes: Vec<u8> = if four {
                    lit.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)).collect()
                } else {
                    lit.clone()
                };
                if bytes.len() % 2 == 1 {
                    bytes.push(0);
                }
                codes.extend(bytes);
                for (k, &i) in lit.iter().enumerate() {
                    if x + k < w {
                        px[y * w + x + k] = Some(i);
                    }
                }
                x += n;
            }
        }
    }
    codes.extend([0, 1]);
    (codes, px)
}

#[test]
fn rle8_and_rle4() {
    let mut rng = Rng(5);
    for four in [false, true] {
        for top_down in [false, true] {
            for _ in 0..40 {
                let (w, h) = (1 + rng.below(30) as usize, 1 + rng.below(12) as usize);
                let (codes, px) = rle_case(four, w, h, &mut rng, top_down);
                let mut b = bmp(w as i32, if top_down { -(h as i32) } else { h as i32 }, if four { 4 } else { 8 }, if four { 2 } else { 1 }, 40);
                b.palette = (0..if four { 16 } else { 256 }).map(|i| (i * 0x010203) as u32 & 0xFF_FFFF).collect();
                b.data = codes;
                let want: Vec<u32> = px.iter().map(|p| p.map_or(0xFF00_0000, |i| 0xFF00_0000 | b.palette[i as usize])).collect();
                check(&format!("RLE{} {w}x{h} top-down {top_down}", if four { 4 } else { 8 }), &b, &want);
            }
        }
    }
    // The picture Windows decoded (see the hand-over notes): a run, a
    // delta, an absolute run, an early end; skipped pixels are black.
    let mut b = bmp(6, 4, 8, 1, 40);
    b.palette = vec![0x112233, 0xFF0000, 0xFF00, 0xFF];
    b.data = vec![3, 1, 0, 0, 0, 2, 2, 0, 2, 2, 0, 0, 0, 3, 3, 1, 2, 0, 0, 1];
    let (k, r, g, bl) = (0xFF00_0000, 0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF);
    check("RLE8 as Windows decodes it", &b, &[k, k, k, k, k, k, bl, r, g, k, k, k, k, k, g, g, k, k, r, r, r, k, k, k]);
}

#[test]
fn bad_bitmaps() {
    let mut b = bmp(4, 4, 24, 0, 40);
    b.data = vec![0; 48];
    let good = b.file();
    assert!(decode(&good).is_ok());
    let set = |at: usize, v: &[u8]| {
        let mut f = good.clone();
        f[at..at + v.len()].copy_from_slice(v);
        decode(&f)
    };
    assert_eq!(set(28, &7u16.to_le_bytes()), Err(Error::Corrupt("bits per pixel")));
    assert_eq!(set(30, &1u32.to_le_bytes()), Err(Error::Corrupt("RLE bits per pixel")));
    assert_eq!(set(30, &4u32.to_le_bytes()), Err(Error::Unsupported("JPEG or PNG inside a bitmap")));
    assert_eq!(set(30, &9u32.to_le_bytes()), Err(Error::Unsupported("bitmap compression")));
    assert_eq!(set(18, &0i32.to_le_bytes()), Err(Error::Corrupt("bitmap size")));
    assert_eq!(set(22, &i32::MIN.to_le_bytes()), Err(Error::Corrupt("bitmap size")));
    assert_eq!(set(14, &64u32.to_le_bytes()), Err(Error::Unsupported("OS/2 2.x bitmap")));
    assert_eq!(set(14, &41u32.to_le_bytes()), Err(Error::Corrupt("bitmap header size")));
    assert_eq!(set(10, &20u32.to_le_bytes()), Err(Error::Corrupt("pixel data overlaps the header")));
    assert_eq!(set(18, &40000i32.to_le_bytes()), Err(Error::TooLarge));
    assert_eq!(decode(&good[..good.len() - 1]), Err(Error::Truncated));
    // The last row's padding may be missing; its pixels may not.
    let mut b = bmp(3, 2, 24, 0, 40);
    b.data = vec![1; 4 * 3 + 9];
    assert!(decode(&b.file()).is_ok());
    b.data.pop();
    assert_eq!(decode(&b.file()), Err(Error::Truncated));
    // RLE that runs out before its end.
    let mut b = bmp(4, 2, 8, 1, 40);
    b.palette = vec![0; 2];
    b.data = vec![4, 1, 0, 0, 2];
    assert_eq!(decode(&b.file()), Err(Error::Truncated));
}
