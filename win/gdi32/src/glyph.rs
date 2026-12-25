//! GetGlyphOutline: one glyph's box, outline or image, turned by a matrix.
//!
//! Measured on Windows 11 with OpOS's own font:
//!
//! * Outlines are the font's, unhinted, in 1/64 pixel; lines that follow
//!   each other share a record, and so do curves with no point on the outline
//!   between them. As Bézier curves the control points are (p + 2c + 2) / 3
//!   in 1/65536 pixel.
//! * The box holds every sample a pixel's coverage is taken from: one in the
//!   middle for outlines and bitmaps, 2 x 2, 4 x 4 and 8 x 8 for the three
//!   gray formats, for the metrics alone what the font's quality takes.
//! * A bitmap has the pixels whose middle lies in or on the outline. Up to 32
//!   pixels per em a part too thin to hold a middle has the pixel to its left
//!   or below it (100 of 103 images of Op Sans's ASCII at 6 to 60 pixels are
//!   Windows's; the others differ by a pixel where a curve just touches one).
//! * A glyph with nothing to draw has a box of one pixel and no data.
//!
//! Gray levels are the exact coverage where Windows counts samples, so they
//! can be a level or two off. A synthetic bold widens the images, not the
//! outlines.

use crate::font::{Fonts, Real, pixels};
use crate::state::*;
use crate::sys;
use crate::text::realized;
use crate::xform::floor;
use alloc::vec::Vec;
use opos_font::raster::{Lines, coverage};
use opos_font::{Outline, Point};

const GDI_ERROR: u32 = 0xFFFF_FFFF;

const GGO_METRICS: u32 = 0;
const GGO_BITMAP: u32 = 1;
const GGO_NATIVE: u32 = 2;
const GGO_BEZIER: u32 = 3;
const GGO_GRAY2_BITMAP: u32 = 4;
const GGO_GRAY4_BITMAP: u32 = 5;
const GGO_GRAY8_BITMAP: u32 = 6;
const GGO_GLYPH_INDEX: u32 = 0x80;
const GGO_UNHINTED: u32 = 0x100;

const TT_POLYGON_TYPE: u32 = 24;
const TT_PRIM_LINE: u16 = 1;
const TT_PRIM_QSPLINE: u16 = 2;
const TT_PRIM_CSPLINE: u16 = 3;

/// GLYPHMETRICS.
#[repr(C)]
pub struct GlyphMetrics {
    box_x: u32,
    box_y: u32,
    /// The box's top left corner from the origin, up.
    origin: (i32, i32),
    step_x: i16,
    step_y: i16,
}

/// A MAT2 as numbers.
type Matrix = [f64; 4];

/// The most pixels per em at which thin parts keep pixels.
const MOST_THIN: i32 = 32;

/// A point in 1/64 pixel, y up, and whether it lies on the outline.
type Spot = (i64, i64, bool);

/// The glyph's contours, each starting on the outline.
fn contours(f: &Fonts, r: &Real, gid: u16, m: &Matrix) -> Vec<Vec<Spot>> {
    let (sx, sy) = (r.sx as f64 / 65536.0, r.sy as f64 / 65536.0);
    let spot = |p: &Point| {
        let (x, y) = (p.x * sx + r.slant * p.y * sy, p.y * sy);
        let to = |v: f64| floor(v * 64.0 + 0.5);
        (to(x * m[0] + y * m[2]), to(x * m[1] + y * m[3]), p.on)
    };
    let mut out = Vec::new();
    for c in &f.face(r.face).font.outline(gid, None).contours {
        let mut c: Vec<Spot> = c.iter().map(spot).collect();
        if c.len() < 2 {
            continue;
        }
        match c.iter().position(|p| p.2) {
            Some(i) => c.rotate_left(i),
            None => c.insert(0, ((c[0].0 + c[c.len() - 1].0) / 2, (c[0].1 + c[c.len() - 1].1) / 2, true)),
        }
        out.push(c);
    }
    out
}

// --------------------------------------------------------- outlines ----

/// The bytes of a glyph's TTPOLYGONHEADERs and TTPOLYCURVEs.
struct Records {
    out: Vec<u8>,
    /// Where the open record starts, its type and its points.
    curve: Option<(usize, u16, u16)>,
}

impl Records {
    fn word(&mut self, at: usize, v: u16) {
        self.out[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn end(&mut self) {
        if let Some((at, kind, n)) = self.curve.take() {
            self.word(at, kind);
            self.word(at + 2, n);
        }
    }

    /// Adds a point in 1/65536 pixel to a record of `kind`.
    fn point(&mut self, kind: u16, (x, y): (i64, i64)) {
        if self.curve.is_none_or(|c| c.1 != kind) {
            self.end();
            self.curve = Some((self.out.len(), kind, 0));
            self.out.extend_from_slice(&[0; 4]);
        }
        if let Some(c) = &mut self.curve {
            c.2 += 1;
        }
        self.out.extend_from_slice(&(x as i32).to_le_bytes());
        self.out.extend_from_slice(&(y as i32).to_le_bytes());
    }
}

/// The contours as records: quadratic splines as the font has them, or each
/// piece as a cubic one.
fn records(contours: &[Vec<Spot>], cubic: bool) -> Vec<u8> {
    let large = |p: Spot| (p.0 * 1024, p.1 * 1024);
    let mut r = Records { out: Vec::new(), curve: None };
    for c in contours {
        let start = r.out.len();
        r.out.extend_from_slice(&[0; 4]);
        r.out.extend_from_slice(&TT_POLYGON_TYPE.to_le_bytes());
        for v in [large(c[0]).0, large(c[0]).1] {
            r.out.extend_from_slice(&(v as i32).to_le_bytes());
        }
        let mut from = large(c[0]);
        for i in 1..c.len() {
            let p = c[i];
            if p.2 {
                // The end of a curve is written with its control point.
                if c[i - 1].2 {
                    r.point(TT_PRIM_LINE, large(p));
                }
                from = large(p);
                continue;
            }
            // A control point: the curve ends at the next point, or half way
            // to the next control point.
            let next = c[(i + 1) % c.len()];
            let (q, n) = (large(p), large(next));
            let to = if next.2 { n } else { ((q.0 + n.0) / 2, (q.1 + n.1) / 2) };
            if cubic {
                let third = |e: i64, q: i64| (e + 2 * q + 2) / 3;
                r.point(TT_PRIM_CSPLINE, (third(from.0, q.0), third(from.1, q.1)));
                r.point(TT_PRIM_CSPLINE, (third(to.0, q.0), third(to.1, q.1)));
                r.point(TT_PRIM_CSPLINE, to);
            } else {
                r.point(TT_PRIM_QSPLINE, q);
                if next.2 {
                    r.point(TT_PRIM_QSPLINE, to);
                }
            }
            if next.2 {
                r.end();
            }
            from = to;
        }
        r.end();
        let size = (r.out.len() - start) as u32;
        r.out[start..start + 4].copy_from_slice(&size.to_le_bytes());
    }
    r.out
}

// ----------------------------------------------------------- images ----

/// The outline in pixels, y down; a synthetic bold one a pixel wider.
fn lines(contours: Vec<Vec<Spot>>, bold: bool) -> Lines {
    let px = |v: i64| v as f64 / 64.0;
    let points = contours.into_iter().map(|c| c.into_iter().map(|(x, y, on)| Point { x: px(x), y: -px(y), on }).collect()).collect();
    let mut lines = Lines::new();
    Outline { contours: points }.walk(|a, control, b| match control {
        Some(c) => lines.quad(a, c, b),
        None => lines.line(a, b),
    });
    if bold {
        let mut again = lines.clone();
        again.translate(1.0, 0.0);
        lines.segs.extend(again.segs);
    }
    lines
}

/// Coverage from 0 to 1 of a grid of pixels whose top left one is `at`.
struct Image {
    at: (i32, i32),
    size: (usize, usize),
    data: Vec<f64>,
}

impl Image {
    fn shaded(lines: &Lines, at: (i32, i32), size: (usize, usize)) -> Image {
        Image { at, size, data: coverage(lines, at.0, at.1, size.0, size.1) }
    }

    /// Each pixel on or off; `thin` keeps the parts between two middles.
    fn sampled(lines: &Lines, at: (i32, i32), size: (usize, usize), thin: bool) -> Image {
        let mut image = Image { at, size, data: alloc::vec![0.0; size.0 * size.1] };
        // An outline through a middle counts from either side.
        for below in [true, false] {
            image.rows(lines, below, thin);
            if thin {
                image.columns(lines, below);
            }
        }
        image
    }

    fn rows(&mut self, lines: &Lines, below: bool, thin: bool) {
        let (w, h) = self.size;
        for y in 0..h {
            for (from, to) in inside(&lines.segs, 0, f64::from(self.at.1 + y as i32) + 0.5, below) {
                let (from, to) = (from - f64::from(self.at.0), to - f64::from(self.at.0));
                let (first, end) = middles(from, to);
                let end = if first < end {
                    end
                } else if thin {
                    first.clamp(1, w as i64)
                } else {
                    continue;
                };
                for x in first.min(end - 1).max(0)..end.min(w as i64) {
                    self.data[y * w + x as usize] = 1.0;
                }
            }
        }
    }

    /// The parts too thin from top to bottom.
    fn columns(&mut self, lines: &Lines, below: bool) {
        let (w, h) = self.size;
        for x in 0..w {
            for (from, to) in inside(&lines.segs, 1, f64::from(self.at.0 + x as i32) + 0.5, below) {
                let (first, end) = middles(from - f64::from(self.at.1), to - f64::from(self.at.1));
                if first >= end {
                    self.data[end.clamp(0, h as i64 - 1) as usize * w + x] = 1.0;
                }
            }
        }
    }

    /// Rows of one bit a pixel, or of a byte with `levels` + 1 grays; each a
    /// multiple of four bytes long.
    fn bytes(&self, levels: Option<u32>) -> Vec<u8> {
        let w = self.size.0;
        let stride = if levels.is_some() { w.next_multiple_of(4) } else { w.div_ceil(32) * 4 };
        let mut out = alloc::vec![0u8; stride * self.size.1];
        for (i, &v) in self.data.iter().enumerate() {
            let (x, row) = (i % w, i / w * stride);
            match levels {
                Some(n) => out[row + x] = (v * f64::from(n) + 0.5) as u8,
                None if v >= 0.5 => out[row + x / 8] |= 0x80 >> (x % 8),
                None => {}
            }
        }
        out
    }
}

/// The pixels (first, one after the last) whose middles lie from `from` to
/// `to`; none if they are the same.
fn middles(from: f64, to: f64) -> (i64, i64) {
    const NEAR: f64 = 1e-9;
    (-floor(0.5 + NEAR - from), floor(to - 0.5 + NEAR) + 1)
}

/// Where the line at `at` across axis `axis` runs inside the outline; `below`
/// says on which side of a line it touches it is.
fn inside(segs: &[[f64; 4]], axis: usize, at: f64, below: bool) -> Vec<(f64, f64)> {
    let side = |v: f64| if below { v <= at } else { v < at };
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for s in segs {
        let (from, to) = ((s[axis], s[1 - axis]), (s[2 + axis], s[3 - axis]));
        if side(from.1) != side(to.1) {
            let x = from.0 + (at - from.1) * (to.0 - from.0) / (to.1 - from.1);
            crossings.push((x, if to.1 > from.1 { 1 } else { -1 }));
        }
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let (mut winding, mut start) = (0, 0.0);
    for (x, turn) in crossings {
        if winding == 0 {
            start = x;
        }
        winding += turn;
        if winding == 0 {
            out.push((start, x));
        }
    }
    out
}

// --------------------------------------------------------- the calls ----

/// One glyph: its metrics and its data in `format` (without the flags).
fn glyph(f: &Fonts, r: &Real, gid: u16, format: u32, m: &Matrix) -> Option<(GlyphMetrics, Vec<u8>)> {
    let outline = contours(f, r, gid, m);
    let samples = match format {
        GGO_BITMAP | GGO_NATIVE | GGO_BEZIER => (1, 1),
        GGO_GRAY2_BITMAP => (2, 2),
        GGO_GRAY4_BITMAP => (4, 4),
        GGO_GRAY8_BITMAP => (8, 8),
        GGO_METRICS => r.samples,
        _ => return None,
    };
    let advance = f64::from(f.advance(r, gid));
    let step = |v: f64| floor(advance * v + 0.5) as i16;
    let mut metrics = GlyphMetrics { box_x: 1, box_y: 1, origin: (0, 0), step_x: step(m[0]), step_y: step(-m[1]) };
    let range = |of: fn(&Spot) -> i64| {
        let all = || outline.iter().flatten().map(of);
        Some((all().min()?, all().max()?))
    };
    let (Some(across), Some(up)) = (range(|p| p.0), range(|p| p.1)) else { return Some((metrics, Vec::new())) };
    let (mut across, up) = (pixels(across, samples.0), pixels(up, samples.1));
    across.1 += i64::from(r.emb);
    metrics.box_x = (across.1 - across.0) as u32;
    metrics.box_y = (up.1 - up.0) as u32;
    metrics.origin = (across.0 as i32, up.1 as i32);
    let at = (across.0 as i32, -up.1 as i32);
    let size = (metrics.box_x as usize, metrics.box_y as usize);
    let data = match format {
        GGO_METRICS => Vec::new(),
        GGO_NATIVE | GGO_BEZIER => records(&outline, format == GGO_BEZIER),
        GGO_BITMAP => Image::sampled(&lines(outline, r.emb), at, size, r.ppem <= MOST_THIN).bytes(None),
        _ => Image::shaded(&lines(outline, r.emb), at, size).bytes(Some((samples.0 * samples.1) as u32)),
    };
    Some((metrics, data))
}

/// # Safety
/// `metrics` is a GLYPHMETRICS, `matrix` a MAT2, `buf` null or `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphOutlineW(hdc: usize, ch: u32, format: u32, metrics: *mut GlyphMetrics, size: u32, buf: *mut u8, matrix: *const [i32; 4]) -> u32 {
    if metrics.is_null() || matrix.is_null() {
        return GDI_ERROR;
    }
    // SAFETY: four FIXED numbers, the fraction first.
    let m = unsafe { matrix.read_unaligned() }.map(|v| f64::from(v) / 65536.0);
    let kind = format & !(GGO_GLYPH_INDEX | GGO_UNHINTED);
    let found = with(|g| {
        let r = realized(g, hdc)?;
        let f = g.fonts.as_ref()?;
        let gid = if format & GGO_GLYPH_INDEX != 0 { ch as u16 } else { f.gid(&r, ch as u16) };
        glyph(f, &r, gid, kind, &m)
    });
    let Some((of, data)) = found else { return GDI_ERROR };
    // SAFETY: as documented.
    unsafe { metrics.write_unaligned(of) };
    if kind == GGO_METRICS || buf.is_null() || size == 0 {
        return data.len() as u32;
    }
    // An image of nothing cannot be had (an outline of nothing can).
    if (size as usize) < data.len() || (data.is_empty() && kind != GGO_NATIVE && kind != GGO_BEZIER) {
        return GDI_ERROR;
    }
    // SAFETY: as documented.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len()) };
    data.len() as u32
}

/// # Safety
/// As GetGlyphOutlineW, for an ANSI code.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphOutlineA(hdc: usize, ch: u32, format: u32, metrics: *mut GlyphMetrics, size: u32, buf: *mut u8, matrix: *const [i32; 4]) -> u32 {
    let ch = if format & GGO_GLYPH_INDEX != 0 { ch } else { sys::to_wide(&[ch as u8]).first().map_or(ch, |&c| u32::from(c)) };
    // SAFETY: as documented.
    unsafe { GetGlyphOutlineW(hdc, ch, format, metrics, size, buf, matrix) }
}
