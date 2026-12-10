//! Files Windows made, in `desktop/image/testdata`:
//!
//! * `wic-*.bmp` and `wic-*.png`: known pixels (made here by
//!   [`sources`]) encoded by Windows's own encoders (WIC). They must
//!   decode to those pixels exactly.
//! * `wic-*.jpg` (encoded by WIC from [`super::picture`]) and `own-*.jpg`
//!   (the test encoder's restart intervals, separate scans, 4:1:1, 4:4:0,
//!   RGB and greyscale files), each with `.ref`, Windows's decoding of it
//!   (u32 width, u32 height, then B, G, R, A bytes). The decoder must stay
//!   within [`JPEG_TOLERANCE`] of Windows.
//!
//! `make_testdata` (ignored) writes them all again, given the probe:
//! `OPOS_WICIMG=path\to\wicimg.exe cargo test -p opos-image --release --
//! --ignored make_testdata`.

use super::argb;
use super::enc::{Jpeg, Rng};
use super::{picture, testdata, testdata_dir};
use crate::decode;
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, println, vec};

/// The largest difference allowed, per channel, between a JPEG decoded
/// here and decoded by Windows (WIC). T.81 and JFIF do not fix the inverse
/// DCT's arithmetic, the rounding of the colour conversion or how chroma
/// is upsampled, so two correct decoders differ a little:
///
/// * each IDCT is allowed to be off by 1 from the exact transform (this
///   one is, for 4% of samples; see `idct_against_its_definition`), so
///   two of them can disagree by 1 on a Y, Cb or Cr sample;
/// * the colour conversion multiplies that: 1 off in Cb moves blue by
///   1.772, 1 off in Cr moves red by 1.402, and each side rounds its
///   fixed-point result once more (+1);
/// * the chroma upsampling (3/4 and 1/4 weights here; Windows's turns out
///   to be the same interpolation) rounds once more (+1).
///
/// That bounds the difference by about 4, the tolerance. Measured over
/// the 14 files (Windows's own 4:4:4, 4:2:2, 4:2:0, 4:4:0, greyscale and
/// quality 50 and 100 encodings, and the test encoder's restart, separate
/// scan, 4:1:1, 4:4:0, RGB and greyscale files): at most 3, mean at most
/// 0.28 per channel. The mean is held to [`JPEG_MEAN_TOLERANCE`] so that
/// a systematic error (a wrong upsampling phase, say) cannot hide under
/// the per-pixel bound.
pub const JPEG_TOLERANCE: i32 = 4;
pub const JPEG_MEAN_TOLERANCE: f64 = 0.5;

/// A WIC test file: its name, container, WIC pixel format, size, the
/// pixels as WIC takes them, the palette, the encoder's options, and the
/// pixels this decoder must give (none for JPEG).
pub struct Source {
    pub name: String,
    pub container: &'static str,
    pub pixfmt: &'static str,
    pub w: usize,
    pub h: usize,
    pub raw: Vec<u8>,
    pub palette: Vec<u32>,
    pub options: Vec<&'static str>,
    pub want: Vec<u32>,
}

const W: usize = 45;
const H: usize = 37;

/// Known pixels in one of WIC's pixel formats.
fn known(container: &'static str, pixfmt: &'static str, seed: u64) -> Source {
    let mut rng = Rng(seed * 7919 + 1);
    let (w, h) = (W, H);
    let mut raw = Vec::new();
    let mut want = Vec::new();
    let mut palette = Vec::new();
    let bits = |f: &str| -> usize {
        match f {
            "bw" | "1idx" => 1,
            "2idx" | "2gray" => 2,
            "4idx" | "4gray" => 4,
            _ => 8,
        }
    };
    let v = |x: usize, y: usize, rng: &mut Rng, max: u64| -> u64 {
        match (x * 3 + y * 5) % 4 {
            0 => ((x + y) as u64 * 11) % (max + 1),
            1 => rng.below(max + 1),
            2 => if (x ^ y) & 2 == 0 { 0 } else { max },
            _ => max * x as u64 / (w as u64 - 1),
        }
    };
    match pixfmt {
        "bw" | "1idx" | "2idx" | "4idx" | "8idx" | "2gray" | "4gray" | "8gray" => {
            let b = bits(pixfmt);
            let max = (1u64 << b) - 1;
            if pixfmt.ends_with("idx") {
                // PNG palettes carry alpha; bitmaps' do not.
                palette = (0..=max)
                    .map(|i| {
                        let a = if container == "png" && b >= 2 && i % 3 == 1 { (i * 37 % 256) as u32 } else { 255 };
                        a << 24 | (rng.next() as u32 & 0xFF_FFFF)
                    })
                    .collect();
            }
            let stride = (w * b).div_ceil(8);
            for y in 0..h {
                let mut row = vec![0u8; stride];
                for x in 0..w {
                    let s = v(x, y, &mut rng, max);
                    row[x * b / 8] |= (s as u8) << (8 - b - (x * b) % 8);
                    want.push(if pixfmt.ends_with("idx") {
                        palette[s as usize]
                    } else {
                        let g = (s * 255 / max) as u8;
                        argb(255, g, g, g)
                    });
                }
                raw.extend(row);
            }
        }
        "16gray" => {
            for y in 0..h {
                for x in 0..w {
                    let s = v(x, y, &mut rng, 65535) as u16;
                    raw.extend(s.to_le_bytes());
                    let g = (s >> 8) as u8;
                    want.push(argb(255, g, g, g));
                }
            }
        }
        "555" | "565" => {
            for y in 0..h {
                for x in 0..w {
                    let s = v(x, y, &mut rng, 65535) as u16;
                    raw.extend(s.to_le_bytes());
                    let s = s as u32;
                    let wide5 = |f: u32| (f << 3 | f >> 2) as u8;
                    want.push(if pixfmt == "555" {
                        argb(255, wide5(s >> 10 & 31), wide5(s >> 5 & 31), wide5(s & 31))
                    } else {
                        argb(255, wide5(s >> 11), ((s >> 5 & 63) << 2 | (s >> 9 & 3)) as u8, wide5(s & 31))
                    });
                }
            }
        }
        "24bgr" | "32bgr" | "32bgra" => {
            for y in 0..h {
                for x in 0..w {
                    let (r, g, b) = (v(x, y, &mut rng, 255) as u8, v(y, x, &mut rng, 255) as u8, rng.byte());
                    let a = if pixfmt == "32bgra" { v(x + 1, y, &mut rng, 255) as u8 } else { rng.byte() };
                    raw.extend([b, g, r]);
                    if pixfmt != "24bgr" {
                        raw.push(a);
                    }
                    want.push(argb(if pixfmt == "32bgra" { a } else { 255 }, r, g, b));
                }
            }
        }
        _ => {
            // 48rgb, 64rgba
            let alpha = pixfmt == "64rgba";
            for y in 0..h {
                for x in 0..w {
                    let r = v(x, y, &mut rng, 65535) as u16;
                    let g = v(y, x, &mut rng, 65535) as u16;
                    let b = rng.next() as u16;
                    let a = if alpha { v(x + 2, y, &mut rng, 65535) as u16 } else { 0xFFFF };
                    for s in [r, g, b] {
                        raw.extend(s.to_le_bytes());
                    }
                    if alpha {
                        raw.extend(a.to_le_bytes());
                    }
                    want.push(argb((a >> 8) as u8, (r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8));
                }
            }
        }
    }
    Source { name: format!("wic-{pixfmt}.{container}"), container, pixfmt, w, h, raw, palette, options: Vec::new(), want }
}

/// A picture for a WIC JPEG, as WIC takes it.
fn jpeg_source(pixfmt: &'static str, options: &[&'static str], name: &str) -> Source {
    let (w, h) = (57, 41);
    let pic = picture(w, h, 5);
    let raw: Vec<u8> = if pixfmt == "8gray" {
        pic.iter().map(|p| ((p[0] as u32 * 2 + p[1] as u32 * 5 + p[2] as u32) / 8) as u8).collect()
    } else {
        pic.iter().flat_map(|p| [p[2], p[1], p[0]]).collect()
    };
    Source { name: format!("wic-{name}.jpg"), container: "jpeg", pixfmt, w, h, raw, palette: Vec::new(), options: options.to_vec(), want: Vec::new() }
}

/// Every WIC test file.
pub fn sources() -> Vec<Source> {
    let mut out = Vec::new();
    for (i, f) in ["1idx", "4idx", "8idx", "555", "565", "24bgr", "32bgr", "32bgra"].iter().enumerate() {
        let mut s = known("bmp", f, i as u64);
        if *f == "32bgra" {
            s.options = vec!["--v5"];
        }
        out.push(s);
    }
    let png = ["bw", "1idx", "2idx", "4idx", "8idx", "2gray", "4gray", "8gray", "16gray", "24bgr", "32bgra", "48rgb", "64rgba"];
    for (i, f) in png.iter().enumerate() {
        out.push(known("png", f, 100 + i as u64));
    }
    for (i, f) in ["2idx", "8idx", "16gray", "24bgr", "32bgra", "48rgb", "64rgba"].iter().enumerate() {
        let mut s = known("png", f, 200 + i as u64);
        s.name = format!("wic-{f}-interlaced.png");
        s.options = vec!["--interlace"];
        out.push(s);
    }
    for (i, filter) in ["none", "sub", "up", "avg", "paeth"].iter().enumerate() {
        let mut s = known("png", "24bgr", 300 + i as u64);
        s.name = format!("wic-24bgr-{filter}.png");
        s.options = vec!["--filter", filter];
        out.push(s);
    }
    out.push(jpeg_source("24bgr", &["--subsampling", "444", "--quality", "0.9"], "444"));
    out.push(jpeg_source("24bgr", &["--subsampling", "422", "--quality", "0.9"], "422"));
    out.push(jpeg_source("24bgr", &["--subsampling", "420", "--quality", "0.9"], "420"));
    out.push(jpeg_source("24bgr", &["--subsampling", "440", "--quality", "0.9"], "440"));
    out.push(jpeg_source("24bgr", &["--subsampling", "420", "--quality", "0.5"], "420-q50"));
    out.push(jpeg_source("24bgr", &["--subsampling", "444", "--quality", "1.0"], "444-q100"));
    out.push(jpeg_source("8gray", &["--quality", "0.9"], "grey"));
    out
}

/// The test encoder's JPEG files Windows decodes for comparison.
pub fn own_jpegs() -> Vec<(String, Jpeg)> {
    let (w, h) = (57, 41);
    let j = |sampling: &[(usize, usize)], restart: usize, separate: bool, rgb_space: bool, quality: u32| {
        let mut rgb = picture(w, h, 9);
        if sampling.len() == 1 {
            for p in rgb.iter_mut() {
                let g = ((p[0] as u32 * 2 + p[1] as u32 * 5 + p[2] as u32) / 8) as u8;
                *p = [g, g, g];
            }
        }
        Jpeg { width: w, height: h, rgb, sampling: sampling.to_vec(), quality, restart, separate, rgb_space }
    };
    vec![
        ("own-420-restart2.jpg".to_string(), j(&[(2, 2), (1, 1), (1, 1)], 2, false, false, 85)),
        ("own-444-restart1.jpg".to_string(), j(&[(1, 1), (1, 1), (1, 1)], 1, false, false, 85)),
        ("own-422-separate.jpg".to_string(), j(&[(2, 1), (1, 1), (1, 1)], 3, true, false, 85)),
        ("own-411.jpg".to_string(), j(&[(4, 1), (1, 1), (1, 1)], 0, false, false, 85)),
        ("own-440.jpg".to_string(), j(&[(1, 2), (1, 1), (1, 1)], 0, false, false, 85)),
        ("own-rgb.jpg".to_string(), j(&[(1, 1), (1, 1), (1, 1)], 4, false, true, 90)),
        ("own-grey-restart5.jpg".to_string(), j(&[(1, 1)], 5, false, false, 80)),
    ]
}

#[test]
fn windows_bmp_and_png_files_decode_exactly() {
    let mut n = 0;
    for s in sources().iter().filter(|s| s.container != "jpeg") {
        let img = decode(&testdata(&s.name)).unwrap_or_else(|e| panic!("{}: {e}", s.name));
        assert_eq!((img.width as usize, img.height as usize), (s.w, s.h), "{}", s.name);
        if let Some(i) = (0..s.want.len()).find(|&i| img.pixels[i] != s.want[i]) {
            panic!("{}: pixel ({}, {}) is {:08x}, not {:08x}", s.name, i % s.w, i / s.w, img.pixels[i], s.want[i]);
        }
        n += 1;
    }
    assert_eq!(n, 33);
}

/// Windows's decoding of a test file.
fn reference(name: &str) -> (usize, usize, Vec<u32>) {
    let r = testdata(&format!("{name}.ref"));
    let w = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
    let h = u32::from_le_bytes([r[4], r[5], r[6], r[7]]) as usize;
    let px = r[8..].chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
    (w, h, px)
}

#[test]
fn jpeg_files_decode_as_windows_decodes_them() {
    let names: Vec<String> = sources().into_iter().filter(|s| s.container == "jpeg").map(|s| s.name).chain(own_jpegs().into_iter().map(|j| j.0)).collect();
    let mut overall = 0;
    for name in &names {
        let img = decode(&testdata(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (w, h, want) = reference(name);
        assert_eq!((img.width as usize, img.height as usize), (w, h), "{name}");
        let (mut worst, mut sum, mut at) = (0i32, 0i64, 0);
        for (i, (&p, &q)) in img.pixels.iter().zip(&want).enumerate() {
            for c in 0..3 {
                let d = ((p >> (8 * c)) as u8 as i32 - (q >> (8 * c)) as u8 as i32).abs();
                if d > worst {
                    worst = d;
                    at = i;
                }
                sum += d as i64;
            }
            assert_eq!(p >> 24, 255);
        }
        let mean = sum as f64 / (3 * w * h) as f64;
        println!("{name}: largest difference from Windows {worst} (at {}, {}), mean {mean:.3}", at % w, at / w);
        assert!(worst <= JPEG_TOLERANCE, "{name}: {worst} from Windows at ({}, {})", at % w, at / w);
        assert!(mean <= JPEG_MEAN_TOLERANCE, "{name}: mean difference {mean}");
        overall = overall.max(worst);
    }
    println!("JPEG: largest difference from Windows over {} files: {overall}", names.len());
    assert_eq!(names.len(), 14);
}

/// Writes the test files again with the WIC probe.
#[test]
#[ignore]
fn make_testdata() {
    use std::process::Command;
    let probe = std::env::var("OPOS_WICIMG").expect("set OPOS_WICIMG to wicimg.exe");
    let tmp = std::env::temp_dir().join("opos-image-sources");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = testdata_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(&probe).args(args).output().unwrap();
        assert!(out.status.success(), "wicimg {args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        println!("{}", String::from_utf8_lossy(&out.stdout).trim());
    };
    for s in sources() {
        let src = tmp.join(format!("{}.bin", s.name));
        std::fs::write(&src, &s.raw).unwrap();
        let file = dir.join(&s.name);
        let (ws, hs) = (s.w.to_string(), s.h.to_string());
        let mut args = vec!["encode", s.container, s.pixfmt, &ws, &hs, src.to_str().unwrap(), file.to_str().unwrap()];
        let pal = tmp.join(format!("{}.pal", s.name));
        let pal_s = pal.to_str().unwrap().to_string();
        if !s.palette.is_empty() {
            let bytes: Vec<u8> = s.palette.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(&pal, bytes).unwrap();
            args.extend(["--palette", &pal_s]);
        }
        args.extend(s.options.iter().copied());
        run(&args);
        if s.container == "jpeg" {
            let r = dir.join(format!("{}.ref", s.name));
            run(&["decode", file.to_str().unwrap(), r.to_str().unwrap()]);
        }
    }
    for (name, j) in own_jpegs() {
        let file = dir.join(&name);
        std::fs::write(&file, j.file()).unwrap();
        let r = dir.join(format!("{name}.ref"));
        run(&["decode", file.to_str().unwrap(), r.to_str().unwrap()]);
    }
}
