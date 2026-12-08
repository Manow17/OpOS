//! Coverage masks for rounded corners.
//!
//! A corner of radius `r` is the quarter disc of radius `r` centred `r`
//! pixels in from both edges. The mask is `r x r` bytes for the top-left
//! corner (column `i`, row `j`, 0 at the outer edges): how much of pixel
//! `(i, j)` lies inside the disc, from 0 to 255. It is measured with 16 x
//! 16 samples per pixel, in integers (no floating point), so the same
//! radius always gives the same bytes. The other corners mirror it.

use alloc::vec;
use alloc::vec::Vec;

/// Samples per pixel along each axis.
const SAMPLES: i64 = 16;

pub struct CornerMask {
    pub radius: u32,
    /// `radius * radius` coverages, row by row.
    pub cover: Vec<u8>,
}

impl CornerMask {
    pub fn new(radius: u32) -> CornerMask {
        let r = i64::from(radius);
        let n = radius as usize;
        let mut cover = vec![0u8; n * n];
        // Sample k of pixel i sits at i + (2k + 1) / 32, so in units of
        // 1/32 pixel: 32 i + 2 k + 1. The centre is at 32 r.
        let unit = 2 * SAMPLES;
        let r2 = (unit * r) * (unit * r);
        for j in 0..n {
            for i in 0..n {
                let mut inside = 0i64;
                for sy in 0..SAMPLES {
                    let dy = unit * j as i64 + 2 * sy + 1 - unit * r;
                    for sx in 0..SAMPLES {
                        let dx = unit * i as i64 + 2 * sx + 1 - unit * r;
                        if dx * dx + dy * dy <= r2 {
                            inside += 1;
                        }
                    }
                }
                cover[j * n + i] = ((inside * 255 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8;
            }
        }
        CornerMask { radius, cover }
    }

    /// Coverage of pixel `(x, y)` of a `w x h` rectangle with this corner
    /// radius on all four corners (255 away from the corners).
    #[inline]
    pub fn at(&self, x: u32, y: u32, w: u32, h: u32) -> u8 {
        let r = self.radius;
        let i = if x < r {
            x
        } else if x >= w - r {
            w - 1 - x
        } else {
            return 255;
        };
        let j = if y < r {
            y
        } else if y >= h - r {
            h - 1 - y
        } else {
            return 255;
        };
        self.cover[(j * r + i) as usize]
    }
}

/// The corner radius a `w x h` rectangle can have: at most half its
/// shorter side.
pub fn clamp_radius(radius: u32, w: u32, h: u32) -> u32 {
    radius.min(w / 2).min(h / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Area of the unit-scaled quarter disc inside pixel (i, j), by fine
    /// numerical integration (independent of the sampling above).
    fn exact(r: f64, i: f64, j: f64) -> f64 {
        let steps = 400;
        let mut area = 0.0;
        for k in 0..steps {
            let y = j + (k as f64 + 0.5) / steps as f64;
            let dy = r - y;
            if dy.abs() > r {
                continue;
            }
            let half = (r * r - dy * dy).sqrt();
            let (lo, hi) = ((r - half).max(i), (r + half).min(i + 1.0));
            if hi > lo {
                area += (hi - lo) / steps as f64;
            }
        }
        area
    }

    #[test]
    fn coverage_is_close_to_the_exact_area() {
        for radius in [1u32, 2, 3, 5, 8, 12, 16, 24] {
            let m = CornerMask::new(radius);
            for j in 0..radius {
                for i in 0..radius {
                    let got = f64::from(m.cover[(j * radius + i) as usize]) / 255.0;
                    let want = exact(f64::from(radius), f64::from(i), f64::from(j));
                    // 16 x 16 samples: off by at most a sixteenth of a
                    // pixel along the edge, plus rounding to 1/255.
                    assert!((got - want).abs() <= 1.0 / 16.0 + 1.0 / 255.0, "r={radius} ({i},{j}): {got} vs {want}");
                }
            }
        }
    }

    #[test]
    fn coverage_grows_inwards_and_is_symmetric() {
        let m = CornerMask::new(10);
        for j in 0..10usize {
            for i in 0..10usize {
                let c = m.cover[j * 10 + i];
                assert_eq!(c, m.cover[i * 10 + j], "not symmetric at ({i},{j})");
                if i + 1 < 10 {
                    assert!(m.cover[j * 10 + i + 1] >= c);
                }
                if j + 1 < 10 {
                    assert!(m.cover[(j + 1) * 10 + i] >= c);
                }
            }
        }
        assert_eq!(m.cover[0], 0, "the outer corner pixel is outside");
        assert_eq!(m.cover[99], 255, "the inner pixel is inside");
        // `at` mirrors the corner into all four.
        assert_eq!(m.at(0, 0, 100, 50), 0);
        assert_eq!(m.at(99, 0, 100, 50), 0);
        assert_eq!(m.at(0, 49, 100, 50), 0);
        assert_eq!(m.at(99, 49, 100, 50), 0);
        assert_eq!(m.at(1, 2, 100, 50), m.at(98, 47, 100, 50));
        assert_eq!(m.at(50, 0, 100, 50), 255);
        assert_eq!(m.at(0, 25, 100, 50), 255);
    }
}
