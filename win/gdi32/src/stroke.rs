//! What the selected pen draws along lines in 1/16 pixel.
//!
//! Pens of one pixel draw each line by the line rule (`opos_gdi::raster`),
//! so a pixel two lines draw changes twice with R2_XORPEN. Wider ones are the
//! outline of the widened path, filled once: a band of the pen's width along
//! each segment, for round caps and joins (CreatePen's) a disc of the pen's
//! width at each point, for the others the bevel or miter of the corner. This
//! matches Windows exactly for rectangles (measured with width 3), and is
//! close for slanted lines and curves. Open lines of a round pen up to six
//! pixels wide are drawn with Windows's own pens, which are polygons
//! ([`round_pen`]). Styled cosmetic pens
//! (dashes, dots) use 18/6 dashes and 3/3 dots, not measured. Under a
//! transform that scales x and y differently a wide pen keeps one width (the
//! two scales' geometric mean) where Windows's becomes an ellipse.

use crate::paint::{Ink, Paint, Target};
use crate::path::Fine;
use crate::state::*;
use crate::xform::floor;
use alloc::vec::Vec;
use opos_gdi::raster;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};

/// A pen as it draws.
#[derive(Clone, Copy)]
pub struct PenInfo {
    pub null: bool,
    pub width: i32,
    /// ExtCreatePen's cosmetic kind: one pixel wide whatever happens.
    pub cosmetic: bool,
    pub style: u32,
    /// The colour (a COLORREF), and as a pixel of the target.
    color: u32,
    pub px: u32,
    pub round_caps: bool,
    pub square_caps: bool,
    pub round_joins: bool,
    /// The miter limit of mitered joins.
    pub miter: Option<f64>,
    pub inside_frame: bool,
}

/// The selected pen's shape, whatever it draws on.
pub fn pen_shape(g: &Gdi, dc: &Dc) -> PenInfo {
    let p = match g.get(dc.pen as usize) {
        Some(Obj::Pen(p)) => *p,
        _ => Pen { style: PS_NULL, width: 1, color: 0, ext: false },
    };
    let style = p.style & PS_STYLE_MASK;
    // A pen of width 0 and ExtCreatePen's cosmetic pens stay one pixel wide
    // whatever the coordinates.
    let cosmetic = p.ext && p.style & PS_GEOMETRIC == 0;
    let width = if cosmetic || p.width <= 0 { 1 } else { dc.a.map().length(p.width).max(1) };
    let geometric = width > 1;
    PenInfo {
        null: style == PS_NULL,
        width,
        cosmetic,
        style: if geometric && style != PS_INSIDEFRAME { PS_SOLID } else { style },
        color: if dc.pen == stock(19) { dc.a.pen_color } else { p.color },
        px: 0,
        round_caps: p.style & PS_ENDCAP_MASK == 0,
        square_caps: p.style & PS_ENDCAP_MASK == PS_ENDCAP_SQUARE,
        round_joins: p.style & PS_JOIN_MASK == 0,
        miter: (p.style & PS_JOIN_MASK == PS_JOIN_MITER).then_some(f64::from(dc.a.miter)),
        inside_frame: style == PS_INSIDEFRAME,
    }
}

/// The selected pen drawing on `t`.
pub fn pen_info(g: &Gdi, dc: &Dc, t: &Target) -> PenInfo {
    let pen = pen_shape(g, dc);
    PenInfo { px: t.px(pen.color), ..pen }
}

fn isqrt(v: i128) -> i128 {
    if v <= 0 {
        return 0;
    }
    let mut x = 1i128 << ((128 - v.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// The pixels within half the pen's width of point (x, y) (a round cap or
/// join): squared distance below (w/2)^2.
fn disc(x: i32, y: i32, w: i32) -> Rgn {
    let r = w / 2 + 1;
    Rgn::from_rows(y - r, y + r + 1, |yy, spans| {
        let dy = i64::from(yy - y);
        // 4(dx^2 + dy^2) < w^2
        let room = i64::from(w) * i64::from(w) - 4 * dy * dy;
        if room <= 0 {
            return;
        }
        // largest dx with 4dx^2 < room
        let mut dx = (isqrt(i128::from(room)) / 2) as i64;
        while 4 * dx * dx >= room {
            dx -= 1;
        }
        while 4 * (dx + 1) * (dx + 1) < room {
            dx += 1;
        }
        spans.push((x - dx as i32, x + dx as i32 + 1));
    })
}

/// A quarter of the polygon that Windows uses as a round pen of width `w`,
/// in 1/16 pixel from its middle, from below it to its right (measured with
/// WidenPath; wider ones are curves).
fn round_pen(w: i32) -> Option<&'static [Fine]> {
    Some(match w {
        2 => &[(8, 16), (16, 0)],
        3 => &[(8, 24), (24, 8)],
        4 => &[(8, 32), (24, 24), (32, 8)],
        5 => &[(8, 40), (24, 32), (32, 24), (40, 8)],
        6 => &[(8, 48), (24, 40), (40, 24), (48, 8)],
        _ => return None,
    })
}

/// What a polygon pen covers along segment a-b. The corners where the pen
/// leaves the segment's sides are its own, those around the two ends lie
/// 1/16 pixel further in; of two corners that lie equally far out on the
/// left the lower one counts, then the one further right (measured).
fn swept(a: Fine, b: Fine, quarter: &[Fine], clip: Option<Rect>) -> Rgn {
    // All around, from below to the right, up, to the left.
    let mut pen: Vec<Fine> = quarter.to_vec();
    pen.extend(quarter.iter().rev().filter(|p| p.1 != 0).map(|p| (p.0, -p.1)));
    pen.extend_from_within(..);
    let half = pen.len() / 2;
    for p in &mut pen[half..] {
        *p = (-p.0, -p.1);
    }
    let along = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    let left = |p: Fine| along.1 * i128::from(p.0) - along.0 * i128::from(p.1);
    let Some(first) = (0..pen.len()).max_by_key(|&i| (left(pen[i]), pen[i].1, pen[i].0)) else { return Rgn::empty() };
    // From the left side around the back, then around the front.
    let mut outline = Vec::with_capacity(pen.len() + 2);
    for (end, start) in [(a, first), (b, first + half)] {
        let at = |i: usize| pen[(start + i) % pen.len()];
        outline.push((end.0 + at(0).0, end.1 + at(0).1));
        outline.extend((1..half).map(at).map(|p| (end.0 + p.0 - p.0.signum(), end.1 + p.1 - p.1.signum())));
        outline.push((end.0 + at(half).0, end.1 + at(half).1));
    }
    raster::polygons_in(&[outline], raster::FillMode::Winding, clip)
}

/// Along segment a-b (points in 1/16 pixel): `side` sixteenths to its right
/// (on the screen, looking from a to b) and `ahead` sixteenths forward. None
/// for a segment of no length.
fn steps(a: Fine, b: Fine, side: i64, ahead: i64) -> Option<(Fine, Fine)> {
    // In 128 bits: the squares (and the products below) of a segment
    // across the whole of the coordinates do not fit in 64.
    let (dx, dy) = (i128::from(b.0) - i128::from(a.0), i128::from(b.1) - i128::from(a.1));
    let len16 = isqrt((dx * dx + dy * dy) * 256);
    if len16 == 0 {
        return None;
    }
    let part = |v: i128, n: i64| {
        let v = v * 16 * i128::from(n);
        (if v >= 0 { (v + len16 / 2) / len16 } else { -((-v + len16 / 2) / len16) }) as i64
    };
    Some(((part(-dy, side), part(dx, side)), (part(dx, ahead), part(dy, ahead))))
}

/// The band of width `w` along segment a-b (points in 1/16 pixel),
/// extended by `ext` sixteenths at both ends.
fn band(a: Fine, b: Fine, w: i32, ext: i64, clip: Option<Rect>) -> Rgn {
    let Some(((nx, ny), (ex, ey))) = steps(a, b, 8 * i64::from(w), ext) else { return Rgn::empty() };
    let (ax, ay) = (a.0 - ex, a.1 - ey);
    let (bx, by) = (b.0 + ex, b.1 + ey);
    raster::polygons_in(&[[(ax + nx, ay + ny), (bx + nx, by + ny), (bx - nx, by - ny), (ax - nx, ay - ny)]], raster::FillMode::Winding, clip)
}

/// What a pen without round joins adds where segments a-p and p-b meet: the
/// corner cut off (a bevel), or drawn out to its tip (a miter) where the tip
/// lies no further than the miter limit allows.
fn corner(a: Fine, p: Fine, b: Fine, pen: &PenInfo, clip: Option<Rect>) -> Rgn {
    let half = 8 * i64::from(pen.width);
    let (Some((m, _)), Some((n, _))) = (steps(a, p, half, 0), steps(p, b, half, 0)) else { return Rgn::empty() };
    let float = |v: Fine| (v.0 as f64, v.1 as f64);
    let (mf, nf) = (float(m), float(n));
    // The outer side is the one the path turns away from.
    let s = if mf.0 * nf.1 - mf.1 * nf.0 > 0.0 { -1 } else { 1 };
    let mut pts = alloc::vec![p, (p.0 + s * m.0, p.1 + s * m.1)];
    // 1 + the cosine of the turn; the tip is sqrt(2 / this) half widths away.
    let open = 1.0 + (mf.0 * nf.0 + mf.1 * nf.1) / (half * half) as f64;
    if pen.miter.is_some_and(|limit| 2.0 <= limit * limit * open) {
        let tip = |v: f64| s * floor(v / open + 0.5);
        pts.push((p.0 + tip(mf.0 + nf.0), p.1 + tip(mf.1 + nf.1)));
    }
    pts.push((p.0 + s * n.0, p.1 + s * n.1));
    raster::polygons_in(&[pts], raster::FillMode::Winding, clip)
}

/// The pixel a point in 1/16 pixel is nearest to (halves down).
fn px_of(v: i64) -> i32 {
    (v - 8).div_euclid(16) as i32 + i32::from((v - 8).rem_euclid(16) != 0)
}

/// The pixels a wide pen covers along a path (device coordinates in 1/16
/// pixel), within `clip` when given.
pub fn wide_region(pts: &[Fine], closed: bool, pen: &PenInfo, clip: Option<Rect>) -> Rgn {
    let w = pen.width;
    let mut out = Rgn::empty();
    let n = pts.len();
    if let Some(quarter) = round_pen(w).filter(|_| !closed && pen.round_caps && pen.round_joins) {
        return pts.windows(2).fold(out, |all, s| Rgn::combine(&all, &swept(s[0], s[1], quarter, clip), Op::Or));
    }
    let segs = if closed { n } else { n.saturating_sub(1) };
    let ext = if pen.square_caps { i64::from(w) * 8 } else { 0 };
    for i in 0..segs {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let is_end = !closed && (i == 0 || i + 1 == segs);
        let e = if is_end { ext } else { 0 };
        out = Rgn::combine(&out, &band(a, b, w, e, clip), Op::Or);
    }
    for (i, &p16) in pts.iter().enumerate() {
        let p = (px_of(p16.0), px_of(p16.1));
        if let Some(c) = clip
            && (p.0 < c.left - w || p.0 >= c.right + w || p.1 < c.top - w || p.1 >= c.bottom + w)
        {
            continue;
        }
        let end = !closed && (i == 0 || i + 1 == n);
        let round = if end { pen.round_caps } else { pen.round_joins };
        if round || n == 1 {
            out = Rgn::combine(&out, &disc(p.0, p.1, w), Op::Or);
        } else if !end {
            let (before, after) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
            out = Rgn::combine(&out, &corner(before, p16, after, pen, clip), Op::Or);
        }
    }
    out
}

/// Draws a path in 1/16 pixel (device coordinates) with the pen.
pub fn stroke(p: &mut Paint, pts: &[Fine], closed: bool, pen: &PenInfo, bk: Option<u32>) {
    if pen.null || pts.len() < 2 {
        return;
    }
    let clip = p.clip.bounds();
    if pen.width > 1 {
        // Windows leaves out what is too long for its pens of one pixel;
        // its wide pens fail even shorter lines, not always alike (not
        // followed). Those lines are left out here too.
        if pts.windows(2).chain(closed.then_some([pts[pts.len() - 1], pts[0]].as_slice())).any(|s| too_long(s[0], s[1])) {
            return;
        }
        let r = wide_region(pts, closed, pen, Some(clip));
        p.fill(&r, &Ink::Solid(pen.px));
        return;
    }
    let dashes: &[u64] = match pen.style {
        1 => &[18, 6],
        2 => &[3, 3],
        3 => &[9, 6, 3, 6],
        4 => &[9, 3, 3, 3, 3, 3],
        8 => &[1, 1],
        _ => &[],
    };
    // Windows leaves out a line 2^27 pixels long or longer (measured).
    let segs: Vec<[Fine; 2]> = (0..if closed { pts.len() } else { pts.len() - 1 })
        .map(|i| [pts[i], pts[(i + 1) % pts.len()]])
        .filter(|s| !too_long(s[0], s[1]))
        .collect();
    if dashes.is_empty() {
        for seg in &segs {
            raster::line16(seg[0], seg[1], Some(clip), |s| {
                if let raster::Step::Pixel(x, y) = s {
                    p.plot(x, y, pen.px)
                }
            });
        }
        return;
    }
    let period: u64 = dashes.iter().sum();
    let (mut k, mut left) = (0usize, dashes[0]);
    let mut each = |s: raster::Step| {
        let n = match s {
            raster::Step::Pixel(x, y) => {
                if k % 2 == 0 {
                    p.plot(x, y, pen.px);
                } else if let Some(b) = bk {
                    p.plot(x, y, b);
                }
                1
            }
            raster::Step::Skip(n) => n % period,
        };
        let mut n = n;
        while n > 0 {
            let t = n.min(left);
            left -= t;
            n -= t;
            if left == 0 {
                k = (k + 1) % dashes.len();
                left = dashes[k];
            }
        }
    };
    for seg in &segs {
        raster::line16(seg[0], seg[1], Some(clip), &mut each);
    }
}

/// 2^27 pixels in 1/16 pixel: Windows draws no line (and no polygon) that
/// long.
pub const TOO_LONG: i64 = 1 << 31;

/// Whether a segment (in 1/16 pixel) is 2^27 pixels long or longer
/// across or down.
fn too_long(a: Fine, b: Fine) -> bool {
    (b.0 - a.0).abs() >= TOO_LONG || (b.1 - a.1).abs() >= TOO_LONG
}
