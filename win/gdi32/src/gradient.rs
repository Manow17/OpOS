//! GdiGradientFill (msimg32's GradientFill): rectangles and triangles whose
//! colours run between their corners.
//!
//! Measured on Windows 11 (win/tests/c/gdiblend.c): along a rectangle each
//! channel starts at the first corner's 16-bit value and grows by a step of
//! `(b - a) * 65536 / n`, rounded down, for each pixel; what is seen is the
//! top byte. In a triangle a channel is the plane through the three corners,
//! rounded to a whole 16-bit value. A triangle covers the pixels Polygon
//! fills. The alpha channel goes into the top byte of 32-bit pixels. On
//! 16-bit bitmaps Windows dithers a little; here the low bits are dropped.

use crate::dc::touched;
use crate::paint::{Ink, Paint, target};
use crate::state::*;
use crate::sys::{self, ERROR_INVALID_PARAMETER};
use crate::xform::round;
use alloc::vec::Vec;
use opos_gdi::pixel::{self, Kind};
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn, raster, rop};

const GRADIENT_FILL_RECT_H: u32 = 0;
const GRADIENT_FILL_RECT_V: u32 = 1;
const GRADIENT_FILL_TRIANGLE: u32 = 2;

/// TRIVERTEX: a corner and its red, green, blue and alpha.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    x: i32,
    y: i32,
    color: [u16; 4],
}

/// The pixel of 8-bit red, green, blue and alpha.
fn pixel_of(p: &Paint, c: [u32; 4]) -> u32 {
    match p.t.bits.kind {
        Kind::Rgb32 => c[3] << 24 | c[0] << 16 | c[1] << 8 | c[2],
        kind => pixel::to_pixel(kind, p.t.pal, pixel::colorref(c[0], c[1], c[2])),
    }
}

/// Fills the rectangle between `a` and `b`, the colours running down it or
/// across.
fn fill_rect(p: &mut Paint, a: &Vertex, b: &Vertex, down: bool) {
    let rect = Rect::new(a.x, a.y, b.x, b.y).ordered();
    let (start, n, turned) = if down { (rect.top, rect.height(), b.y < a.y) } else { (rect.left, rect.width(), b.x < a.x) };
    if rect.is_empty() {
        return;
    }
    let (a, b) = if turned { (b, a) } else { (a, b) };
    let shown = rect.intersect(&p.clip.bounds());
    let (first, last) = if down { (shown.top, shown.bottom) } else { (shown.left, shown.right) };
    for at in first..last {
        let i = i64::from(at) - i64::from(start);
        let mut c = [0u32; 4];
        for (k, c) in c.iter_mut().enumerate() {
            let (from, to) = (i64::from(a.color[k]), i64::from(b.color[k]));
            let step = ((to - from) << 16).div_euclid(i64::from(n));
            *c = (((from << 16) + step * i) >> 24) as u32 & 0xFF;
        }
        let ink = Ink::Solid(pixel_of(p, c));
        let line = if down { Rect::new(shown.left, at, shown.right, at + 1) } else { Rect::new(at, shown.top, at + 1, shown.bottom) };
        p.fill(&Rgn::rect(line), &ink);
    }
}

fn fill_triangle(p: &mut Paint, v: [&Vertex; 3]) {
    let corner = |v: &Vertex| (i64::from(v.x) * 16, i64::from(v.y) * 16);
    let area = raster::polygons_in(&[v.map(corner)], raster::FillMode::Winding, Some(p.clip.bounds()));
    let area = Rgn::combine(&area, p.clip, Op::And);
    let side = |k: usize| (f64::from(v[k].x) - f64::from(v[0].x), f64::from(v[k].y) - f64::from(v[0].y));
    let ((x1, y1), (x2, y2)) = (side(1), side(2));
    let twice = x1 * y2 - x2 * y1;
    if twice == 0.0 || area.is_empty() {
        return;
    }
    // Each channel's start and its growth along x and y (times `twice`).
    let planes: [(f64, f64, f64); 4] = core::array::from_fn(|k| {
        let c = v.map(|v| f64::from(v.color[k]));
        let (d1, d2) = (c[1] - c[0], c[2] - c[0]);
        (c[0], d1 * y2 - d2 * y1, d2 * x1 - d1 * x2)
    });
    for r in area.rects() {
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                let (dx, dy) = (f64::from(x) - f64::from(v[0].x), f64::from(y) - f64::from(v[0].y));
                let c = planes.map(|(c, gx, gy)| (round(c + (gx * dx + gy * dy) / twice).clamp(0, 0xFFFF) >> 8) as u32);
                let px = pixel_of(p, c);
                p.plot(x, y, px);
            }
        }
    }
}

/// Rectangles under a transform that turns them are refused.
///
/// # Safety
/// `vertices` holds `count` TRIVERTEXes, `mesh` `meshes` GRADIENT_RECTs or
/// GRADIENT_TRIANGLEs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdiGradientFill(hdc: usize, vertices: *const Vertex, count: u32, mesh: *const u32, meshes: u32, mode: u32) -> i32 {
    if vertices.is_null() || mesh.is_null() || count == 0 || meshes == 0 || mode > GRADIENT_FILL_TRIANGLE {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let corners = if mode == GRADIENT_FILL_TRIANGLE { 3 } else { 2 };
    // SAFETY: as documented.
    let index: Vec<usize> = (0..meshes as usize * corners).map(|i| unsafe { mesh.add(i).read_unaligned() } as usize).collect();
    if index.iter().any(|&i| i >= count as usize) {
        return 0;
    }
    with(|g| {
        let bounds = {
            let gi: &Gdi = g;
            let Some(dc) = gi.dc(hdc) else {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return 0;
            };
            let map = dc.a.map();
            if mode != GRADIENT_FILL_TRIANGLE && !map.upright() {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return 0;
            }
            let Some(t) = target(gi, dc) else { return 1 };
            let mut p = Paint::new(t, &dc.eff, rop::R2_COPYPEN);
            let vertex = |i: usize| {
                // SAFETY: `i` is below `count`.
                let v = unsafe { vertices.add(i).read_unaligned() };
                let (x, y) = map.point((v.x, v.y));
                Vertex { x, y, ..v }
            };
            for m in index.chunks_exact(corners) {
                let (a, b) = (vertex(m[0]), vertex(m[1]));
                match mode {
                    GRADIENT_FILL_RECT_H => fill_rect(&mut p, &a, &b, false),
                    GRADIENT_FILL_RECT_V => fill_rect(&mut p, &a, &b, true),
                    _ => fill_triangle(&mut p, [&a, &b, &vertex(m[2])]),
                }
            }
            p.bounds
        };
        touched(g, hdc, bounds);
        1
    })
}
