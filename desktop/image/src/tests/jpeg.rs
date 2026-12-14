//! Baseline JPEG: the inverse DCT against its definition, files of the
//! test encoder (every sampling, restart intervals, separate scans, RGB,
//! greyscale), and what must be refused.

use super::enc::{Jpeg, Rng};
use super::picture;
use crate::{decode, Error};
use std::vec::Vec;
use std::{println, vec};

/// The inverse DCT by its definition (T.81 A.3.3), level-shifted, rounded
/// and clamped.
fn idct_reference(coef: &[i32; 64]) -> [u8; 64] {
    let c = |k: usize| if k == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
    let mut out = [0u8; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for v in 0..8 {
                for u in 0..8 {
                    s += c(u)
                        * c(v)
                        * coef[v * 8 + u] as f64
                        * (((2 * x + 1) * u) as f64 * std::f64::consts::PI / 16.0).cos()
                        * (((2 * y + 1) * v) as f64 * std::f64::consts::PI / 16.0).cos();
                }
            }
            out[y * 8 + x] = (s / 4.0 + 128.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[test]
fn idct_against_its_definition() {
    let mut rng = Rng(17);
    let mut worst = 0i32;
    let mut off = 0u64;
    let mut total = 0u64;
    for i in 0..3000 {
        let mut coef = [0i32; 64];
        // Sparse blocks like real ones, dense ones, and blocks at the
        // clamp.
        let (count, range) = match i % 4 {
            0 => (1, 1024),
            1 => (6, 300),
            2 => (64, 200),
            _ => (64, 4095),
        };
        let mut last = 0;
        for _ in 0..count {
            let k = if count == 1 { 0 } else { rng.below(64) as usize };
            coef[crate::jpeg::ZIGZAG[k] as usize] = rng.below(2 * range + 1) as i32 - range as i32;
            last = last.max(k);
        }
        let want = idct_reference(&coef);
        let mut got = [0u8; 64];
        let mut c = coef;
        crate::jpeg::idct(&mut c, last, &mut got, 8);
        assert!(c.iter().all(|&v| v == 0), "coefficients left behind");
        for k in 0..64 {
            let d = (got[k] as i32 - want[k] as i32).abs();
            worst = worst.max(d);
            off += (d != 0) as u64;
            total += 1;
        }
    }
    println!("idct: largest difference from the definition {worst}, {off} of {total} samples differ");
    assert!(worst <= 1, "the inverse DCT is off by {worst}");
}

fn jpeg(w: usize, h: usize, sampling: &[(usize, usize)], quality: u32) -> Jpeg {
    Jpeg { width: w, height: h, rgb: picture(w, h, (w * 31 + h) as u64), sampling: sampling.to_vec(), quality, restart: 0, separate: false, rgb_space: false }
}

const SAMPLINGS: [&[(usize, usize)]; 8] =
    [&[(1, 1), (1, 1), (1, 1)], &[(2, 1), (1, 1), (1, 1)], &[(2, 2), (1, 1), (1, 1)], &[(1, 2), (1, 1), (1, 1)], &[(4, 1), (1, 1), (1, 1)], &[(2, 2), (2, 1), (1, 2)], &[(1, 1)], &[(2, 2)]];

#[test]
fn restarts_and_separate_scans_change_nothing() {
    // Restart markers and splitting the components into scans leave the
    // coefficients as they are: the pixels must be the same, exactly.
    for (i, s) in SAMPLINGS.iter().enumerate() {
        for (w, h) in [(57, 41), (8, 8), (1, 1), (33, 70)] {
            let base = jpeg(w, h, s, 75);
            let plain = decode(&base.file()).unwrap_or_else(|e| panic!("sampling {i} {w}x{h}: {e}"));
            for (restart, separate) in [(1, false), (3, false), (2, true), (0, true), (7, true)] {
                let mut j = jpeg(w, h, s, 75);
                j.restart = restart;
                j.separate = separate;
                let f = j.file();
                if restart > 0 && w * h > 64 * restart {
                    assert!(f.windows(2).any(|p| p == [0xFF, 0xD0]), "no restart marker written");
                }
                let img = decode(&f).unwrap_or_else(|e| panic!("sampling {i} {w}x{h} restart {restart} separate {separate}: {e}"));
                assert!(img == plain, "sampling {i} {w}x{h} restart {restart} separate {separate}");
            }
        }
    }
}

#[test]
fn own_files_decode_close_to_their_pixels() {
    // At quality 100 (every quantizer 1) only the colour conversion and
    // the DCT's rounding are left for 4:4:4 and RGB; subsampled chroma
    // loses detail, so those are compared by their average error.
    for (i, s) in SAMPLINGS.iter().enumerate() {
        for rgb_space in [false, true] {
            if rgb_space && s.len() != 3 {
                continue;
            }
            let mut j = jpeg(61, 45, s, 100);
            j.rgb_space = rgb_space;
            if s.len() == 1 {
                for p in j.rgb.iter_mut() {
                    *p = [p[0], p[0], p[0]];
                }
            }
            let img = decode(&j.file()).unwrap_or_else(|e| panic!("sampling {i}: {e}"));
            assert!(!img.alpha);
            let (mut worst, mut sum) = (0i32, 0i64);
            for (p, q) in img.pixels.iter().zip(&j.rgb) {
                for (c, &want) in q.iter().enumerate() {
                    let got = (p >> (16 - 8 * c)) as u8;
                    let d = (got as i32 - want as i32).abs();
                    worst = worst.max(d);
                    sum += d as i64;
                }
            }
            let mean = sum as f64 / (3 * j.rgb.len()) as f64;
            let full = s.iter().all(|&f| f == s[0]);
            println!("own file, sampling {i} rgb {rgb_space}: largest difference {worst}, mean {mean:.3}");
            if full {
                assert!(worst <= 3, "sampling {i} rgb {rgb_space}: off by {worst}");
            } else {
                assert!(mean < 6.0, "sampling {i}: mean error {mean}");
            }
        }
    }
}

/// Finds the frame header of a test file.
fn sof_at(f: &[u8]) -> usize {
    (2..f.len()).find(|&i| f[i - 1] == 0xFF && f[i] == 0xC0).unwrap() - 1
}

#[test]
fn unsupported_files() {
    let good = jpeg(20, 12, SAMPLINGS[2], 80).file();
    assert!(decode(&good).is_ok());
    let at = sof_at(&good);
    for (m, why) in [
        (0xC2, "progressive JPEG"),
        (0xC6, "hierarchical JPEG"),
        (0xC3, "lossless JPEG"),
        (0xC9, "arithmetic-coded JPEG"),
        (0xCA, "arithmetic-coded JPEG"),
    ] {
        let mut f = good.clone();
        f[at + 1] = m;
        assert_eq!(decode(&f), Err(Error::Unsupported(why)), "marker {m:x}");
        // The size is still known.
        assert_eq!(crate::info(&f).map(|i| (i.width, i.height)), Ok((20, 12)));
    }
    let mut f = good.clone();
    f[at + 4] = 12;
    assert_eq!(decode(&f), Err(Error::Unsupported("samples of more than 8 bits")));
    let mut f = good.clone();
    f[at + 5..at + 7].copy_from_slice(&[0, 0]);
    assert_eq!(decode(&f), Err(Error::Unsupported("height given by a DNL marker")));
    // Four components (CMYK).
    let mut f = good[..at].to_vec();
    f.extend([0xFF, 0xC0, 0, 20, 8, 0, 12, 0, 20, 4, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11, 0]);
    f.extend(&good[at + 19..]);
    assert_eq!(decode(&f), Err(Error::Unsupported("four-component (CMYK) JPEG")));
    // Sampling factors that do not divide the largest (3 and 2).
    let mut f = good.clone();
    f[at + 11] = 0x31;
    f[at + 14] = 0x21;
    assert_eq!(decode(&f), Err(Error::Unsupported("sampling factors that do not divide the largest")));
}

#[test]
fn bad_files() {
    let mut j = jpeg(40, 24, SAMPLINGS[2], 80);
    j.restart = 2;
    let good = j.file();
    assert!(decode(&good).is_ok());
    // A restart marker out of order.
    let rst = (1..good.len()).find(|&i| good[i - 1] == 0xFF && good[i] == 0xD1).unwrap();
    let mut f = good.clone();
    f[rst] = 0xD5;
    assert_eq!(decode(&f), Err(Error::Corrupt("restart marker missing")));
    // A missing restart marker (two bytes taken out).
    let mut f = good.clone();
    f.drain(rst - 1..rst + 1);
    assert!(matches!(decode(&f), Err(Error::Corrupt(_))));
    // No end of image.
    assert_eq!(decode(&good[..good.len() - 2]), Err(Error::Truncated));
    // No Huffman tables.
    let mut f = Vec::new();
    let mut i = 0;
    while i < good.len() {
        if good[i] == 0xFF && good[i + 1] == 0xC4 {
            i += 2 + u16::from_be_bytes([good[i + 2], good[i + 3]]) as usize;
        } else {
            f.push(good[i]);
            i += 1;
        }
    }
    assert_eq!(decode(&f), Err(Error::Corrupt("missing Huffman table")));
    // A component left out of every scan.
    let mut s = jpeg(16, 16, SAMPLINGS[0], 80);
    s.separate = true;
    let f = s.file();
    let last_sos = (1..f.len()).rev().find(|&i| f[i - 1] == 0xFF && f[i] == 0xDA).unwrap() - 1;
    let mut g = f[..last_sos].to_vec();
    g.extend([0xFF, 0xD9]);
    assert_eq!(decode(&g), Err(Error::Corrupt("a component is in no scan")));
    // A scan before the frame header.
    let at = sof_at(&good);
    let sos = (1..good.len()).find(|&i| good[i - 1] == 0xFF && good[i] == 0xDA).unwrap() - 1;
    let mut f = good[..at].to_vec();
    f.extend(&good[sos..]);
    assert_eq!(decode(&f), Err(Error::Corrupt("scan before the frame header")));
    // Entropy-coded data of all ones: codes no table has, or too many
    // coefficients, never a panic.
    let mut f = good[..sos + 2 + 12].to_vec();
    f.extend(vec![0xFE; 300]);
    f.extend([0xFF, 0xD9]);
    let r = decode(&f);
    assert!(matches!(r, Err(Error::Corrupt(_))), "{r:?}");
    // Every quantization table missing.
    let mut f = Vec::new();
    let mut i = 0;
    while i < good.len() {
        if good[i] == 0xFF && good[i + 1] == 0xDB {
            i += 2 + u16::from_be_bytes([good[i + 2], good[i + 3]]) as usize;
        } else {
            f.push(good[i]);
            i += 1;
        }
    }
    assert_eq!(decode(&f), Err(Error::Corrupt("missing quantization table")));
    // A Huffman table with three codes of one bit.
    let mut f = good[..2].to_vec();
    f.extend([0xFF, 0xC4, 0, 22, 0x00, 3]);
    f.extend([0; 15]);
    f.extend([0, 1, 2]);
    f.extend(&good[2..]);
    assert_eq!(decode(&f), Err(Error::Corrupt("over-subscribed Huffman table")));
    // A frame larger than the data could fill.
    let mut f = good.clone();
    f[at + 5..at + 9].copy_from_slice(&[0x0F, 0xA0, 0x0F, 0xA0]);
    assert_eq!(decode(&f), Err(Error::Truncated));
}

/// A JFIF segment and an Adobe segment saying "no transform": Windows's
/// decoder takes the JFIF one (YCbCr), found by fuzzing against it.
#[test]
fn jfif_with_adobe_no_transform_is_ycbcr_as_windows_decodes_it() {
    let j = Jpeg { width: 16, height: 16, rgb: picture(16, 16, 5), sampling: vec![(1, 1); 3], quality: 90, restart: 0, separate: false, rgb_space: true };
    let a = j.file();
    let mut f = a[..2].to_vec();
    f.extend_from_slice(&[0xFF, 0xE0, 0, 16]);
    f.extend_from_slice(b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0");
    f.extend_from_slice(&a[2..]);
    let mut g = f.clone();
    let at = g.windows(5).position(|w| w == b"Adobe").unwrap();
    g[at + 11] = 1; // YCbCr
    assert_eq!(decode(&f).unwrap().pixels, decode(&g).unwrap().pixels);
}
