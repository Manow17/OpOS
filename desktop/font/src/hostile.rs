//! Host tests with hostile font files (a program can hand gdi32 any font
//! through AddFontMemResourceEx): each must be read, measured and drawn
//! quickly without a panic. The files are made here by a small TrueType
//! writer (cmap format 4, long loca, no OS/2 table).

use crate::{Data, Face, Font, Style};
use std::time::{Duration, Instant};
use std::vec;
use std::vec::Vec;

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}

fn be32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}

/// A font of the raw `glyf` entries `glyphs`, characters mapped to glyphs
/// by `map`, with hhea's descender `descender`.
fn font(glyphs: &[Vec<u8>], map: &[(u16, u16)], descender: i16) -> Vec<u8> {
    let n = glyphs.len() as u16;
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&descender.to_be_bytes());
    hhea[34..36].copy_from_slice(&n.to_be_bytes());
    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&n.to_be_bytes());
    let mut hmtx = Vec::new();
    for _ in 0..n {
        be16(&mut hmtx, 500);
        be16(&mut hmtx, 0);
    }
    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    for g in glyphs {
        be32(&mut loca, glyf.len() as u32);
        glyf.extend_from_slice(g);
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    be32(&mut loca, glyf.len() as u32);
    let mut map = map.to_vec();
    map.sort();
    let segs = map.len() + 1;
    let mut sub = Vec::new();
    for v in [4, 0, 0, (segs * 2) as u16, 0, 0, 0] {
        be16(&mut sub, v);
    }
    for &(c, _) in &map {
        be16(&mut sub, c);
    }
    be16(&mut sub, 0xFFFF);
    be16(&mut sub, 0);
    for &(c, _) in &map {
        be16(&mut sub, c);
    }
    be16(&mut sub, 0xFFFF);
    for &(c, g) in &map {
        be16(&mut sub, g.wrapping_sub(c));
    }
    be16(&mut sub, 1);
    for _ in 0..segs {
        be16(&mut sub, 0);
    }
    let l = sub.len() as u16;
    sub[2..4].copy_from_slice(&l.to_be_bytes());
    let mut cmap = Vec::new();
    for v in [0, 1, 3, 1] {
        be16(&mut cmap, v);
    }
    be32(&mut cmap, 12);
    cmap.extend_from_slice(&sub);
    let tables: [(&[u8; 4], Vec<u8>); 7] =
        [(b"cmap", cmap), (b"glyf", glyf), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx), (b"loca", loca), (b"maxp", maxp)];
    let mut out = Vec::new();
    be32(&mut out, 0x0001_0000);
    for v in [tables.len() as u16, 0, 0, 0] {
        be16(&mut out, v);
    }
    let mut body = Vec::new();
    for (tag, t) in &tables {
        out.extend_from_slice(*tag);
        be32(&mut out, 0);
        be32(&mut out, (12 + 16 * tables.len() + body.len()) as u32);
        be32(&mut out, t.len() as u32);
        body.extend_from_slice(t);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend_from_slice(&body);
    out
}

/// A composite glyph of `k` components, each glyph `child`.
fn composite(child: u16, k: usize) -> Vec<u8> {
    let mut g = Vec::new();
    be16(&mut g, 0xFFFF);
    g.extend_from_slice(&[0; 8]);
    for i in 0..k {
        be16(&mut g, 0x0002 | if i + 1 < k { 0x0020 } else { 0 });
        be16(&mut g, child);
        g.extend_from_slice(&[0, 0]);
    }
    g
}

/// A simple glyph of contours of on-curve points.
fn simple(contours: &[Vec<(i16, i16)>]) -> Vec<u8> {
    let mut g = Vec::new();
    be16(&mut g, contours.len() as u16);
    g.extend_from_slice(&[0; 8]);
    let mut end = 0usize;
    for c in contours {
        end += c.len();
        be16(&mut g, (end - 1) as u16);
    }
    be16(&mut g, 0);
    let pts: Vec<(i16, i16)> = contours.iter().flatten().copied().collect();
    g.extend(pts.iter().map(|_| 1u8));
    let (mut px, mut py) = (0i16, 0i16);
    for &(x, _) in &pts {
        be16(&mut g, x.wrapping_sub(px) as u16);
        px = x;
    }
    for &(_, y) in &pts {
        be16(&mut g, y.wrapping_sub(py) as u16);
        py = y;
    }
    g
}

/// hhea's descender at -32768 with no OS/2 table: its negation
/// overflowed (a panic where overflow is checked).
#[test]
fn the_lowest_descender_without_os2_is_read() {
    let f = Font::parse(Data::Owned(font(&[Vec::new(), Vec::new()], &[], i16::MIN))).expect("parsed");
    assert_eq!(f.metrics.win_descent, 32768);
}

/// Eight levels of composites, each of twelve copies of the next, ending
/// in an empty glyph: 12^8 components without a single point, which took
/// 10 s to read (and hours with 30 copies) when it is the 'o' the hinter
/// measures as the font is opened.
#[test]
fn composites_that_fan_out_are_cut_short() {
    let mut gl = vec![Vec::new()];
    for i in 1..=8u16 {
        gl.push(composite(i + 1, 12));
    }
    gl.push(Vec::new());
    let data = font(&gl, &[(u16::from(b'o'), 1)], -200);
    let t = Instant::now();
    let face = Face::new(Data::Owned(data)).expect("opened");
    let _ = face.render(1, &Style::new(16.0));
    assert!(t.elapsed() < Duration::from_secs(1), "took {:?}", t.elapsed());
}

/// One glyph of 8000 identical rectangles: every pair of its edges was a
/// stem to fit (7 s in a release build, 38 s in a debug one, and
/// gigabytes for the largest glyphs).
#[test]
fn a_glyph_of_thousands_of_edges_is_drawn_quickly() {
    let rect = vec![(0i16, 0i16), (0, 50), (1000, 50), (1000, 0)];
    let contours: Vec<Vec<(i16, i16)>> = (0..8000).map(|_| rect.clone()).collect();
    let face = Face::new(Data::Owned(font(&[Vec::new(), simple(&contours)], &[], -200))).expect("opened");
    let t = Instant::now();
    let b = face.render(1, &Style::new(16.0));
    // (Drawing 8000 contours unhinted takes ~3 s in a debug build.)
    assert!(t.elapsed() < Duration::from_secs(5), "took {:?}", t.elapsed());
    assert!(b.width > 0 && b.height > 0);
}
