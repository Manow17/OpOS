//! The pointer's shape: an arrow of OpOS's own design, white with a dark
//! rim, anti-aliased by coverage (16x16 samples per pixel), computed with
//! integers only so that it comes out the same everywhere.
//!
//! The outline is a polygon in sixteenths of a pixel; each sample (at the
//! centre of its sixteenth) is inside it or not (even-odd rule), and an
//! inside sample within [`RIM`] of the outline takes the rim's colour. A
//! pixel's colour is the premultiplied average of its samples.

use crate::image::Image;

/// The arrow's outline, in sixteenths of a pixel: the tip, down the left
/// edge, the notch, the tail, the right wing.
pub const ARROW: [(i32, i32); 7] = [(16, 16), (16, 307), (85, 240), (134, 349), (186, 326), (138, 221), (230, 221)];
/// Width of the rim inside the outline, in 32nds of a pixel.
pub const RIM: i64 = 36;
/// The size of the cursor image.
pub const WIDTH: u32 = 16;
pub const HEIGHT: u32 = 24;
/// The pixel the tip points at (the hot spot).
pub const HOT_X: i32 = 1;
pub const HOT_Y: i32 = 1;

const FILL: u32 = 0xFFFF_FFFF;
const RIM_COLOR: u32 = 0xFF10_1318;

/// Whether (px, py) (32nds of a pixel) is inside the polygon `poly`
/// (also in 32nds), by the even-odd rule.
fn inside(px: i64, py: i64, poly: &[(i64, i64)]) -> bool {
    let mut odd = false;
    for i in 0..poly.len() {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % poly.len()];
        if (y0 > py) != (y1 > py) {
            // Is the sample left of the edge where it crosses the sample's
            // row? (px - x0) / (x1 - x0) < (py - y0) / (y1 - y0), without
            // dividing.
            let lhs = (px - x0) * (y1 - y0);
            let rhs = (py - y0) * (x1 - x0);
            if (y1 > y0 && lhs < rhs) || (y1 < y0 && lhs > rhs) {
                odd = !odd;
            }
        }
    }
    odd
}

/// Whether (px, py) lies closer than `r` to the segment from `a` to `b`
/// (all in the same units).
fn near(px: i64, py: i64, a: (i64, i64), b: (i64, i64), r: i64) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (qx, qy) = (px - a.0, py - a.1);
    let t = qx * dx + qy * dy;
    let len2 = dx * dx + dy * dy;
    if t <= 0 {
        qx * qx + qy * qy < r * r
    } else if t >= len2 {
        let (ex, ey) = (px - b.0, py - b.1);
        ex * ex + ey * ey < r * r
    } else {
        let c = qx * dy - qy * dx;
        c * c < r * r * len2
    }
}

/// The arrow cursor as a premultiplied image of [`WIDTH`] x [`HEIGHT`].
pub fn arrow() -> Image {
    let poly: [(i64, i64); 7] = ARROW.map(|(x, y)| (2 * i64::from(x), 2 * i64::from(y)));
    let mut img = Image::new(WIDTH, HEIGHT, 0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (mut fill, mut rim) = (0u32, 0u32);
            for j in 0..16 {
                let py = (i64::from(y) * 16 + j) * 2 + 1;
                for i in 0..16 {
                    let px = (i64::from(x) * 16 + i) * 2 + 1;
                    if !inside(px, py, &poly) {
                        continue;
                    }
                    let edge = (0..poly.len()).any(|k| near(px, py, poly[k], poly[(k + 1) % poly.len()], RIM));
                    if edge {
                        rim += 1;
                    } else {
                        fill += 1;
                    }
                }
            }
            let channel = |shift: u32| {
                let c = |p: u32| (p >> shift) & 0xFF;
                (fill * c(FILL) + rim * c(RIM_COLOR) + 128) / 256
            };
            let p = (channel(24) << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0);
            img.put(x, y, p);
        }
    }
    img.opaque = false;
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_is_premultiplied_and_shaped() {
        let img = arrow();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let p = img.get(x, y);
                let a = p >> 24;
                for shift in [0, 8, 16] {
                    assert!((p >> shift) & 0xFF <= a, "({x},{y}) {p:08x} is not premultiplied");
                }
            }
        }
        // Nothing above or left of the tip; the tip's pixel is touched.
        assert!((0..WIDTH).all(|x| img.get(x, 0) == 0), "row 0 is not empty");
        assert!((0..HEIGHT).all(|y| img.get(0, y) == 0), "column 0 is not empty");
        assert!(img.get(HOT_X as u32, HOT_Y as u32) >> 24 > 0, "the hot spot's pixel is empty");
        // The body is white, the left edge is the rim, below the wing is
        // outside.
        assert_eq!(img.get(4, 10), FILL);
        let edge = img.get(1, 10);
        assert!(edge >> 24 == 255 && (edge >> 8) & 0xFF < 0x40, "the left edge is {edge:08x}");
        assert_eq!(img.get(13, 18), 0, "below the wing");
        assert_eq!(img.get(3, 21), 0, "left of the tail");
    }

    #[test]
    fn arrow_coverage_matches_its_area() {
        // The polygon's exact area (shoelace formula) against the sum of
        // the pixels' coverage.
        let mut twice = 0i64;
        for i in 0..ARROW.len() {
            let (x0, y0) = ARROW[i];
            let (x1, y1) = ARROW[(i + 1) % ARROW.len()];
            twice += i64::from(x0) * i64::from(y1) - i64::from(x1) * i64::from(y0);
        }
        let area = twice.abs() as f64 / 2.0 / 256.0;
        let img = arrow();
        let covered: f64 = img.pixels.iter().map(|p| f64::from(p >> 24) / 255.0).sum();
        assert!((covered - area).abs() < area * 0.01, "coverage {covered:.2} px for an area of {area:.2} px");
    }
}
