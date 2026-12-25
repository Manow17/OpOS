//! Curves as Windows draws them: cubic Bézier curves made into lines, and
//! the Bézier paths of ellipses and rounded rectangles. Measured on
//! Windows 11 by reading paths back (BeginPath, Ellipse, EndPath,
//! FlattenPath, GetPath, in a mapping that keeps GDI's 1/16 pixel) and by
//! comparing the pixels drawn (win/tests/c/gdidraw.c). All coordinates
//! here are in 1/16 pixel (28.4 device coordinates).
//!
//! * **Ellipses** (GM_COMPATIBLE): the box runs from the left/top corner
//!   to one pixel inside the right/bottom one; with the NULL pen it is
//!   moved up and left by half a pixel and grown by a quarter pixel on
//!   each side (`16l - 4` to `16(r - 1) - 12`). Four Bézier curves go
//!   round it from the right end of the middle line, upwards first; the
//!   control points lie `k = 4(sqrt 2 - 1)/3` of the radius from the ends,
//!   rounded up across and down along the vertical axis (20000 sizes).
//! * **Rounded rectangles**: the same boxes; the corners' radii are the
//!   width and height asked for (at most the rectangle's) scaled as the box
//!   is (`w (R - L) / (2 (r - l))`, rounded half up), joined by lines.
//! * **Flattening** is adaptive forward differencing, which [`flatten`]
//!   describes. Windows keeps its numbers in a fixed point of its own;
//!   this keeps 20 bits of fraction and so equals Windows for every
//!   ellipse up to about 60 pixels (and every one Orbits draws); larger
//!   curves now and then put a point 1/16 pixel away from Windows's.

use alloc::vec::Vec;

/// `k = 4(sqrt 2 - 1)/3` in 32 bits of fraction (floor).
const K32: i128 = 2_372_044_938;

/// The 13 points of an ellipse's four Bézier curves, or None when
/// Windows draws nothing. `pen`: whether a pen is selected (the NULL pen
/// gives the other box).
pub fn ellipse(l: i32, t: i32, r: i32, b: i32, pen: bool) -> Option<[(i64, i64); 13]> {
    let bx = path_box(l, t, r, b, pen)?;
    let mut out = [(0, 0); 13];
    let c = quarters(bx, (bx.2 - bx.0) / 2, (bx.3 - bx.1) / 2);
    out[0] = c[0][0];
    for (i, arc) in c.iter().enumerate() {
        out[3 * i + 1] = arc[1];
        out[3 * i + 2] = arc[2];
        out[3 * i + 3] = arc[3];
    }
    Some(out)
}

/// A box in 1/16 pixel: left, top, right, bottom. A figure drawn clockwise
/// (SetArcDirection) has top and bottom changed over (measured: that is how
/// its control points are rounded).
pub type Box16 = (i64, i64, i64, i64);

/// The box of an ellipse or rounded rectangle, or None when Windows draws
/// nothing.
pub fn path_box(l: i32, t: i32, r: i32, b: i32, pen: bool) -> Option<Box16> {
    let (l, r) = (i64::from(l.min(r)), i64::from(l.max(r)));
    let (t, b) = (i64::from(t.min(b)), i64::from(t.max(b)));
    if pen {
        (r > l && b > t).then_some((16 * l, 16 * t, 16 * (r - 1), 16 * (b - 1)))
    } else {
        (r - l > 1 && b - t > 1).then_some((16 * l - 4, 16 * t - 4, 16 * (r - 1) - 12, 16 * (b - 1) - 12))
    }
}

/// The four corner arcs of a box with radii rx, ry: top right, top left,
/// bottom left, bottom right, each from its first end to its second going
/// anticlockwise on the screen (clockwise, from the bottom right, in a box
/// changed over).
pub fn quarters(bx: Box16, rx: i64, ry: i64) -> [[(i64, i64); 4]; 4] {
    let (l, t, r, b) = bx;
    let kx = -((i128::from(-rx) * K32) >> 32) as i64; // ceil(rx k)
    let ky = ((i128::from(ry) * K32) >> 32) as i64; // floor(ry k)
    let (cxr, cxl, cyt, cyb) = (r - rx, l + rx, t + ry, b - ry);
    [
        [(r, cyt), (r, cyt - ky), (cxr + kx, t), (cxr, t)],
        [(cxl, t), (cxl - kx, t), (l, cyt - ky), (l, cyt)],
        [(l, cyb), (l, cyb + ky), (cxl - kx, b), (cxl, b)],
        [(cxr, b), (cxr + kx, b), (r, cyb + ky), (r, cyb)],
    ]
}

/// The radii of the corners of a rounded rectangle `size` pixels large in
/// box `bx`, when corners of `w` x `h` pixels are asked for: round half up of
/// w (R - L) / (2 (r - l)).
pub fn radii(bx: Box16, size: (i64, i64), w: i32, h: i32) -> (i64, i64) {
    // In 128 bits (a corner of 2^31 pixels across a box of 2^36 sixteenths
    // overflows 64).
    let radius = |a: i32, span: i64, whole: i64| {
        let (a, span, whole) = (i128::from(i64::from(a.unsigned_abs()).min(whole)), i128::from(span), i128::from(whole));
        (2 * a * span + 2 * whole).div_euclid(4 * whole) as i64
    };
    (radius(w, bx.2 - bx.0, size.0), radius(h, bx.3 - bx.1, size.1))
}

/// A rounded rectangle's outline made into lines (closed: the last point
/// joins the first), or None when Windows draws nothing.
pub fn round_rect(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32, pen: bool) -> Option<Vec<(i64, i64)>> {
    let bx = path_box(l, t, r, b, pen)?;
    if w == 0 || h == 0 {
        let (l, t, r, b) = bx;
        return Some(alloc::vec![(r, t), (l, t), (l, b), (r, b)]);
    }
    let (rx, ry) = radii(bx, (i64::from(l.abs_diff(r)), i64::from(t.abs_diff(b))), w, h);
    let mut out = Vec::new();
    for arc in quarters(bx, rx, ry) {
        out.push(arc[0]);
        flatten(arc, &mut out);
    }
    Some(out)
}

/// An ellipse's outline made into lines (closed), or None.
pub fn ellipse_lines(l: i32, t: i32, r: i32, b: i32, pen: bool) -> Option<Vec<(i64, i64)>> {
    let p = ellipse(l, t, r, b, pen)?;
    let mut out = alloc::vec![p[0]];
    for q in 0..4 {
        let c = [p[3 * q], p[3 * q + 1], p[3 * q + 2], p[3 * q + 3]];
        flatten(c, &mut out);
    }
    out.pop(); // the end is the start
    Some(out)
}

/// Bits of fraction the flattener keeps below 1/16 pixel.
const FRAC: u32 = 20;
/// The most halvings of one curve (a step of 2^-32 of it).
const MAX_LEVEL: u32 = 32;

/// Makes a cubic Bézier curve into lines as Windows's FlattenPath does,
/// pushing the points after the first (the last is the curve's end).
///
/// Adaptive forward differencing: an interval of the curve is kept as its
/// end points A and B and E2, E3, six times the second differences of the
/// control polygon at its two ends scaled to the interval (for the whole
/// curve `6(P0 - 2P1 + P2)` and `6(P1 - 2P2 + P3)`). While a coordinate of
/// E2 or E3 is more than 1023/16 (measured: exactly that, per level), the
/// interval is halved: `B = (A + B)/2 - (E2 + E3)/16`, `E3 = (E2 + E3)/8`,
/// `E2 = E2/4`. B is a point of the line (rounded half up). The next
/// interval of the same length follows from these (`B = 2B - A + E3`,
/// `E2 = E3`, `E3 = 2E3 - E2`), and where it starts at an even multiple of
/// its length and twice the length still passes the test, the length is
/// doubled (`E2 = 4E2`, `E3 = 4(2E3 - E2)`, the end extrapolated).
pub fn flatten(p: [(i64, i64); 4], out: &mut Vec<(i64, i64)>) {
    let s = |v: i64| i128::from(v) << FRAC;
    let mut a = [s(p[0].0), s(p[0].1)];
    let mut b = [s(p[3].0), s(p[3].1)];
    let mut e2 = [0i128; 2];
    let mut e3 = [0i128; 2];
    for i in 0..2 {
        let c = |k: usize| if i == 0 { p[k].0 } else { p[k].1 };
        e2[i] = 6 * (s(c(0)) - 2 * s(c(1)) + s(c(2)));
        e3[i] = 6 * (s(c(1)) - 2 * s(c(2)) + s(c(3)));
    }
    let tol: i128 = 1023 << (FRAC - 4);
    let err = |e2: &[i128; 2], e3: &[i128; 2]| e2[0].abs().max(e2[1].abs()).max(e3[0].abs()).max(e3[1].abs());
    let half: i128 = 1 << (FRAC - 1);
    let (mut level, mut pos) = (0u32, 0u64);
    loop {
        while err(&e2, &e3) > tol && level < MAX_LEVEL {
            for i in 0..2 {
                let nb = (a[i] + b[i] - ((e2[i] + e3[i]) >> 3)) >> 1;
                e3[i] = (e2[i] + e3[i]) >> 3;
                e2[i] >>= 2;
                b[i] = nb;
            }
            level += 1;
            pos *= 2;
        }
        out.push((((b[0] + half) >> FRAC) as i64, ((b[1] + half) >> FRAC) as i64));
        pos += 1;
        if pos == 1u64 << level {
            return;
        }
        for i in 0..2 {
            let nb = 2 * b[i] - a[i] + e3[i];
            let n3 = 2 * e3[i] - e2[i];
            a[i] = b[i];
            b[i] = nb;
            e2[i] = e3[i];
            e3[i] = n3;
        }
        while level > 0 && pos % 2 == 0 {
            let d2 = [4 * e2[0], 4 * e2[1]];
            let d3 = [4 * (2 * e3[0] - e2[0]), 4 * (2 * e3[1] - e2[1])];
            if err(&d2, &d3) > tol {
                break;
            }
            for i in 0..2 {
                b[i] = 2 * b[i] - a[i] + e3[i];
            }
            e2 = d2;
            e3 = d3;
            level -= 1;
            pos /= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn flat(p: [(i64, i64); 4]) -> Vec<(i64, i64)> {
        let mut v = std::vec![p[0]];
        flatten(p, &mut v);
        v
    }

    #[test]
    fn beziers_are_made_into_lines_as_windows_does() {
        // FlattenPath on Windows 11 (GM_ADVANCED, world transform 1/16).
        assert_eq!(
            flat([(3184, 792), (3184, 355), (2472, 0), (1592, 0)]),
            [(3184, 792), (3176, 711), (3152, 633), (3059, 484), (2912, 349), (2718, 232), (2482, 135), (2212, 62), (1913, 16), (1592, 0)]
        );
        assert_eq!(
            flat([(0, 0), (0, 0), (1600, 0), (1600, 0)]),
            [(0, 0), (18, 0), (69, 0), (148, 0), (250, 0), (371, 0), (506, 0), (800, 0), (1094, 0), (1229, 0), (1350, 0), (1452, 0), (1531, 0), (1582, 0), (1600, 0)]
        );
        assert_eq!(flat([(0, 0), (0, 16), (160, 16), (160, 0)]), [(0, 0), (25, 9), (80, 12), (135, 9), (160, 0)]);
        assert_eq!(flat([(0, 0), (0, 0), (0, 0), (0, 0)]), [(0, 0), (0, 0)]);
        // The tolerance, 1023/16 per level: (0,0)(160,a)(320,a)(480,0).
        let segs = |a: i64| flat([(0, 0), (160, a), (320, a), (480, 0)]).len() - 1;
        for (a, n) in [(10, 1), (11, 2), (42, 2), (43, 4), (170, 4), (171, 8), (682, 8), (683, 16), (2728, 16), (2729, 32), (10912, 32), (10913, 64)] {
            assert_eq!(segs(a), n, "a = {a}");
        }
    }

    #[test]
    fn ellipse_paths_are_windows_paths() {
        // GetPath of Ellipse(10, 10, 20, 18) in 1/16 pixel, with a pen and
        // with the NULL pen.
        assert_eq!(
            ellipse(10, 10, 20, 18, true).unwrap(),
            [(304, 216), (304, 186), (272, 160), (232, 160), (192, 160), (160, 186), (160, 216), (160, 246), (192, 272), (232, 272), (272, 272), (304, 246), (304, 216)]
        );
        assert_eq!(
            ellipse(0, 0, 10, 10, false).unwrap(),
            [(132, 64), (132, 27), (102, -4), (64, -4), (26, -4), (-4, 27), (-4, 64), (-4, 101), (26, 132), (64, 132), (102, 132), (132, 101), (132, 64)]
        );
        assert_eq!(ellipse_lines(0, 0, 10, 10, false).unwrap(), [(132, 64), (112, 16), (64, -4), (16, 16), (-4, 64), (16, 112), (64, 132), (112, 112)]);
        assert!(ellipse(0, 0, 1, 5, false).is_none());
        assert!(ellipse(0, 0, 0, 5, true).is_none());
        assert!(ellipse(0, 0, 1, 5, true).is_some());
        // Corners in either order.
        assert_eq!(ellipse(20, 18, 10, 10, true), ellipse(10, 10, 20, 18, true));
    }

    #[test]
    fn round_rect_corners_are_scaled_as_the_box() {
        // RoundRect(0, 0, 20, 10, 6, 4): corners of 46 x 29 sixteenths.
        let v = round_rect(0, 0, 20, 10, 6, 4, true).unwrap();
        assert_eq!(v[0], (304, 29));
        assert!(v.contains(&(258, 0)) && v.contains(&(46, 0)) && v.contains(&(0, 115)));
        // NULL pen: 44 x 27 in the other box.
        let v = round_rect(0, 0, 20, 10, 6, 4, false).unwrap();
        assert_eq!(v[0], (292, 23));
        assert!(v.contains(&(248, -4)));
        // As large as the rectangle: the ellipse.
        let e = ellipse_lines(0, 0, 20, 10, true).unwrap();
        let mut rr = round_rect(0, 0, 20, 10, 40, 40, true).unwrap();
        rr.dedup();
        rr.pop();
        assert_eq!(rr, e);
        assert_eq!(round_rect(0, 0, 20, 10, 0, 5, true).unwrap(), [(304, 0), (0, 0), (0, 144), (304, 144)]);
    }

    #[test]
    fn huge_round_rects_have_their_corners() {
        // Corners as large as the rectangle (the radii's products
        // overflowed 64 bits): each half the box, rounded up, so the first
        // arc runs from the right side's middle to the top's.
        for (l, t, r, b) in [(-0x4000_0000, -0x4000_0000, 0x3FFF_FFFF, 0x3FFF_FFFF), (-0x4000_0000, 7, 0x3FFF_FFFF, 0x2000_0000), (0, 0, 20, 10)] {
            let v = round_rect(l, t, r, b, i32::MAX, i32::MIN, true).unwrap();
            let (l, t, r, b) = (16 * i64::from(l), 16 * i64::from(t), 16 * (i64::from(r) - 1), 16 * (i64::from(b) - 1));
            let (rx, ry) = ((r - l + 1) / 2, (b - t + 1) / 2);
            assert_eq!(v[0], (r, t + ry), "{l} {t} {r} {b}");
            assert!(v.contains(&(r - rx, t)), "{l} {t} {r} {b}");
        }
    }
}
