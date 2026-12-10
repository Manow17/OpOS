//! Fitting and shrinking images, against a direct computation of the
//! area each result pixel covers.

use crate::scale::{checker, draw_over, fit, over_pixel, percent, shrink};
use std::vec;
use std::vec::Vec;

#[test]
fn fitting() {
    assert_eq!(fit(400, 300, 800, 600), (400, 300));
    assert_eq!(fit(800, 600, 800, 600), (800, 600));
    assert_eq!(fit(1600, 1200, 800, 600), (800, 600));
    assert_eq!(fit(1600, 600, 800, 600), (800, 300));
    assert_eq!(fit(600, 1600, 800, 600), (225, 600));
    assert_eq!(fit(960, 640, 800, 520), (780, 520));
    assert_eq!(fit(10_000, 1, 100, 100), (100, 1));
    assert_eq!(fit(3, 2, 2, 2), (2, 1));
    assert_eq!(fit(0, 5, 100, 100), (0, 0));
    assert_eq!(fit(5, 5, 0, 0), (1, 1));
    // Always within the window, the proportions kept within a pixel.
    for (iw, ih) in [(1001, 999), (7, 3000), (3000, 7), (641, 481)] {
        for (cw, ch) in [(100, 100), (333, 77), (1, 50)] {
            let (w, h) = fit(iw, ih, cw, ch);
            assert!(w <= cw.max(1) && h <= ch.max(1) && w >= 1 && h >= 1);
            let err = (i64::from(w) * i64::from(ih) - i64::from(h) * i64::from(iw)).abs();
            assert!(err <= i64::from(iw.max(ih)), "{iw}x{ih} in {cw}x{ch}: {w}x{h}");
        }
    }
    assert_eq!(percent(780, 960), 81);
    assert_eq!(percent(960, 960), 100);
    assert_eq!(percent(1, 10_000), 1);
}

/// Result pixel (x, y) of shrinking by direct areas: every source pixel's
/// overlap with the result pixel's rectangle (in units where the source
/// is dw × dh pixels... scaled), summed and rounded once.
fn reference(src: &[u32], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u32> {
    let overlap = |a0: u64, a1: u64, b0: u64, b1: u64| a1.min(b1).saturating_sub(a0.max(b0));
    let mut out = vec![0u32; (dw * dh) as usize];
    for y in 0..dh {
        for x in 0..dw {
            let mut sums = [0u64; 4];
            for j in 0..sh {
                let wy = overlap(u64::from(j) * u64::from(dh), u64::from(j + 1) * u64::from(dh), u64::from(y) * u64::from(sh), u64::from(y + 1) * u64::from(sh));
                if wy == 0 {
                    continue;
                }
                for i in 0..sw {
                    let wx = overlap(u64::from(i) * u64::from(dw), u64::from(i + 1) * u64::from(dw), u64::from(x) * u64::from(sw), u64::from(x + 1) * u64::from(sw));
                    let p = src[(j * sw + i) as usize];
                    for (c, s) in sums.iter_mut().enumerate() {
                        *s += u64::from((p >> (8 * c)) & 0xFF) * wx * wy;
                    }
                }
            }
            let denom = u64::from(sw) * u64::from(sh);
            let mut p = 0u32;
            for (c, s) in sums.iter().enumerate() {
                p |= (((s + denom / 2) / denom) as u32) << (8 * c);
            }
            out[(y * dw + x) as usize] = p;
        }
    }
    out
}

/// Premultiplied pixels from a seed.
fn picture(w: u32, h: u32, seed: u64) -> Vec<u32> {
    let mut s = seed | 1;
    (0..w * h)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let a = (s & 0xFF) as u32;
            let ch = |k: u32| ((((s >> k) & 0xFF) as u32) * a + 127) / 255;
            a << 24 | ch(8) << 16 | ch(16) << 8 | ch(24)
        })
        .collect()
}

#[test]
fn shrinking_averages_areas() {
    // A flat colour stays that colour.
    let flat = vec![0x80_40_20_10u32; 97 * 61];
    assert!(shrink(&flat, 97, 61, 13, 7).iter().all(|&p| p == 0x80_40_20_10));
    // Halving averages each 2 × 2 block.
    let src = [0xFF00_0000, 0xFF00_0004, 0xFF00_0008, 0xFF00_000C, 0xFF00_0010, 0xFF00_0014, 0xFF00_0018, 0xFF00_001C];
    assert_eq!(shrink(&src, 4, 2, 2, 1), [0xFF00_000A, 0xFF00_0012]);
    // Three to two: (2a + b) / 3 and (b + 2c) / 3.
    assert_eq!(shrink(&[0xFF00_0000, 0xFF00_0030, 0xFF00_0060], 3, 1, 2, 1), [0xFF00_0010, 0xFF00_0050]);
    // To one pixel: the mean of everything.
    let src: Vec<u32> = (0..10).map(|i| 0xFF00_0000 | i * 10).collect();
    assert_eq!(shrink(&src, 5, 2, 1, 1), [0xFF00_002D]);
    // The same size is a copy.
    let p = picture(7, 5, 3);
    assert_eq!(shrink(&p, 7, 5, 7, 5), p);
    // Against the direct computation, sizes of every kind.
    for (k, (sw, sh, dw, dh)) in [(13, 9, 5, 4), (17, 3, 16, 2), (40, 30, 7, 29), (9, 9, 1, 9), (31, 17, 30, 1), (64, 48, 21, 16), (5, 101, 5, 3)].into_iter().enumerate() {
        let src = picture(sw, sh, 1000 + k as u64);
        let got = shrink(&src, sw, sh, dw, dh);
        assert_eq!(got, reference(&src, sw, sh, dw, dh), "{sw}x{sh} to {dw}x{dh}");
        // Premultiplied stays premultiplied.
        for p in got {
            let a = p >> 24;
            assert!((p & 0xFF) <= a && ((p >> 8) & 0xFF) <= a && ((p >> 16) & 0xFF) <= a);
        }
    }
}

#[test]
fn drawing_over_a_background() {
    assert_eq!(over_pixel(0xFF12_3456, 0xFF00_0000), 0xFF12_3456);
    assert_eq!(over_pixel(0, 0xFF12_3456), 0xFF12_3456);
    // Half transparent white over black and over white.
    assert_eq!(over_pixel(0x8080_8080, 0xFF00_0000), 0xFF80_8080);
    assert_eq!(over_pixel(0x8080_8080, 0xFFFF_FFFF), 0xFFFF_FFFF);
    let mut dst = vec![0xFF00_0000u32; 4 * 3];
    let img = [0xFF11_1111, 0xFF22_2222, 0xFF33_3333, 0xFF44_4444];
    // Partly off the top-left corner: only its last pixel lands.
    draw_over(&mut dst, 4, 3, &img, 2, 2, -1, -1);
    assert_eq!(dst[0], 0xFF44_4444);
    assert_eq!(dst.iter().filter(|&&p| p != 0xFF00_0000).count(), 1);
    // Partly off the bottom-right corner.
    draw_over(&mut dst, 4, 3, &img, 2, 2, 3, 2);
    assert_eq!(dst[2 * 4 + 3], 0xFF11_1111);
    let mut c = vec![0u32; 6 * 4];
    checker(&mut c, 6, 4, [1, 0, 9, 9], 2, 1, 2);
    assert_eq!(&c[..6], &[0, 1, 1, 2, 2, 1]);
    assert_eq!(&c[12..18], &[0, 2, 2, 1, 1, 2]);
}
