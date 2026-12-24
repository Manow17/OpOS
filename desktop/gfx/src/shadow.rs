//! Soft shadows of rounded rectangles.
//!
//! A shadow is the coverage mask of a rounded rectangle (its corners those
//! of [`CornerMask`]) blurred by three box filters of `2b + 1` pixels in
//! each direction, exactly: the sums are kept whole and divided once. It
//! is black, its darkest alpha given, and it is not drawn under a second
//! rounded rectangle (the window that casts it: a translucent caption
//! shows what is really behind it, not the window's own shadow).
//!
//! It is never computed as an image. The blur of a plain rectangle is a
//! product of two one-dimensional profiles; a rounded rectangle differs
//! from its rectangle only in its four corner squares, and the blur is
//! linear, so the shadow is the rectangle's product minus the blurred
//! corner differences, which [`ShadowTables`] holds for one corner (the
//! others mirror it). A pixel costs a few table reads, whatever the size.

use crate::corner::{CornerMask, clamp_radius};
use crate::pixel::div255;
use crate::rect::Rect;
use alloc::vec;
use alloc::vec::Vec;

/// A shadow as a layer's content (layer coordinates).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shadow {
    /// The rounded rectangle that casts it.
    pub shape: Rect,
    pub radius: u32,
    /// Box radius of each of the three blur passes (each way).
    pub blur: u32,
    /// The darkest alpha.
    pub alpha: u8,
    /// Where it is not drawn (a rounded rectangle; empty for nowhere).
    pub hole: Rect,
    pub hole_radius: u32,
}

impl Shadow {
    /// How far the shadow reaches beyond its shape.
    pub const fn reach(blur: u32) -> i32 {
        3 * blur as i32
    }
}

/// The tables of the shadows of one corner radius and blur.
pub struct ShadowTables {
    pub radius: u32,
    pub blur: u32,
    /// `cum[t + 3b + 1]`: the kernel's weights at offsets `<= t`, for `t`
    /// in `[-3b - 1, 3b]` (0 before, `n^3` from `3b` on).
    cum: Vec<u64>,
    /// The blurred difference between the rectangle and the rounded
    /// rectangle near the top-left corner: `side x side` values, `(0, 0)`
    /// lying `3b` pixels up and left of the shape's corner pixel.
    corner: Vec<u64>,
    side: usize,
    /// `255 * n^6`: a fully covered pixel.
    full: u64,
    /// `ceil(2^shift / (2 full))`: the division of [`alpha`](Self::alpha)
    /// as a multiplication.
    recip: u64,
    shift: u32,
}

/// The kernel of three boxes of `2b + 1`: `6b + 1` integer weights summing
/// to `(2b + 1)^3`.
pub fn kernel(b: u32) -> Vec<u64> {
    let n = 2 * b as usize + 1;
    let mut k = vec![1u64; n];
    for _ in 0..2 {
        let mut next = vec![0u64; k.len() + n - 1];
        for (i, &v) in k.iter().enumerate() {
            for j in 0..n {
                next[i + j] += v;
            }
        }
        k = next;
    }
    k
}

impl ShadowTables {
    pub fn new(radius: u32, blur: u32) -> ShadowTables {
        let k = kernel(blur);
        let reach = 3 * blur as usize;
        let mut cum = Vec::with_capacity(k.len() + 1);
        let mut acc = 0u64;
        cum.push(0);
        for &w in &k {
            acc += w;
            cum.push(acc);
        }
        let rc = radius as usize;
        let side = rc + 2 * reach;
        let mut corner = vec![0u64; side * side];
        if rc > 0 {
            let m = CornerMask::new(radius);
            // D(u, v) = 255 - coverage, in the corner square; blurred
            // along x, then along y.
            let mut tx = vec![0u64; side * rc];
            for v in 0..rc {
                for x in 0..side {
                    let mut s = 0u64;
                    for u in 0..rc {
                        // Offset of the tile column x from source u.
                        let off = x as i64 - reach as i64 - u as i64;
                        if off.unsigned_abs() as usize <= reach {
                            s += u64::from(255 - m.cover[v * rc + u]) * k[(off + reach as i64) as usize];
                        }
                    }
                    tx[v * side + x] = s;
                }
            }
            for y in 0..side {
                for x in 0..side {
                    let mut s = 0u64;
                    for v in 0..rc {
                        let off = y as i64 - reach as i64 - v as i64;
                        if off.unsigned_abs() as usize <= reach {
                            s += tx[v * side + x] * k[(off + reach as i64) as usize];
                        }
                    }
                    corner[y * side + x] = s;
                }
            }
        }
        let n3 = acc;
        let full = 255 * n3 * n3;
        // floor(N recip / 2^shift) = floor(N / d) when N e < 2^shift, e
        // being recip d - 2^shift (< d): true for every N up to 511 full.
        let d = 2 * u128::from(full);
        let shift = 128 - (511 * u128::from(full) * d).leading_zeros();
        let recip = (((1u128 << shift) + d - 1) / d) as u64;
        ShadowTables { radius, blur, cum, corner, side, full, recip, shift }
    }

    /// The alpha of a blurred coverage `v` for a darkest alpha `a`:
    /// `v a / full`, rounded.
    #[inline]
    pub fn alpha(&self, v: u64, a: u64) -> u32 {
        let n = v * a * 2 + self.full;
        ((u128::from(n) * u128::from(self.recip)) >> self.shift) as u32
    }

    /// The kernel's weights at offsets `<= t`.
    #[inline]
    fn c(&self, t: i32) -> u64 {
        let reach = 3 * self.blur as i32;
        if t < -reach {
            0
        } else if t >= reach {
            self.cum[self.cum.len() - 1]
        } else {
            self.cum[(t + reach + 1) as usize]
        }
    }

    /// The blurred step of `[a, e)` at `x`.
    #[inline]
    fn profile(&self, x: i32, a: i32, e: i32) -> u64 {
        self.c(x - a) - self.c(x - e)
    }

    /// The corner table at tile coordinates (0 outside it).
    #[inline]
    fn tile(&self, tx: i32, ty: i32) -> u64 {
        if tx < 0 || ty < 0 || tx as usize >= self.side || ty as usize >= self.side {
            0
        } else {
            self.corner[ty as usize * self.side + tx as usize]
        }
    }

    /// The blurred coverage of `shape` at `(x, y)`, out of
    /// [`full`](Self::full) (`255 * n^6`).
    fn blurred(&self, s: &Rect, x: i32, y: i32) -> u64 {
        if s.is_empty() {
            return 0;
        }
        let px = self.profile(x, s.x0, s.x1);
        let py = self.profile(y, s.y0, s.y1);
        let mut v = 255 * px * py;
        if self.radius > 0 && v > 0 {
            let reach = 3 * self.blur as i32;
            let (l, r) = (x - s.x0 + reach, (s.x1 - 1 - x) + reach);
            let (t, b) = (y - s.y0 + reach, (s.y1 - 1 - y) + reach);
            v -= self.tile(l, t) + self.tile(r, t) + self.tile(l, b) + self.tile(r, b);
        }
        v
    }
}

/// Draws the shadow's pixels `[x0, x1)` of layer row `y` (layer
/// coordinates) into `out`: premultiplied black of the shadow's alpha.
/// `hole` is the hole's corner mask (for `hole_radius` > 0).
pub fn row(sh: &Shadow, t: &ShadowTables, hole: Option<&CornerMask>, y: i32, x0: i32, x1: i32, out: &mut [u32]) {
    let a = u64::from(sh.alpha);
    let alpha_of = |v: u64| t.alpha(v, a);
    let hr = hole.map_or(0, |m| m.radius as i32);
    let h = &sh.hole;
    let in_hole_rows = y >= h.y0 && y < h.y1 && !h.is_empty();
    let pixel = |x: i32| -> u32 {
        let mut alpha = alpha_of(t.blurred(&sh.shape, x, y));
        if in_hole_rows && x >= h.x0 && x < h.x1 && alpha > 0 {
            let cov = match hole {
                Some(m) if hr > 0 => u32::from(m.at((x - h.x0) as u32, (y - h.y0) as u32, h.width() as u32, h.height() as u32)),
                _ => 255,
            };
            alpha = div255(alpha * (255 - cov));
        }
        alpha << 24
    };
    // Spans that need no pixel's own work: inside the hole away from its
    // rounded corners nothing is drawn; where the shape's profile across
    // the row is whole and no corner is near, the blur is the same along
    // the row (outside the hole).
    let (z0, z1) = clear_span(sh, hr, y).unwrap_or((x0, x0));
    let (h0, h1) = if in_hole_rows { (h.x0, h.x1) } else { (x0, x0) };
    let s = &sh.shape;
    let reach = 3 * t.blur as i32;
    let rc = t.radius as i32;
    let (f0, f1) = if s.is_empty() { (x0, x0) } else { (s.x0 + rc + reach, s.x1 - rc - reach) };
    let flat = if f0 < f1 { alpha_of(t.blurred(s, f0, y)) << 24 } else { 0 };
    let mut x = x0;
    while x < x1 {
        let next = [z0, z1, h0, h1, f0, f1].into_iter().filter(|&b| b > x).min().map_or(x1, |b| b.min(x1));
        let o = &mut out[(x - x0) as usize..(next - x0) as usize];
        if x >= z0 && x < z1 {
            o.fill(0);
        } else if x >= f0 && x < f1 && !(x >= h0 && x < h1) {
            o.fill(flat);
        } else {
            for (p, xx) in o.iter_mut().zip(x..next) {
                *p = pixel(xx);
            }
        }
        x = next;
    }
}

/// Where row `y` of the shadow is clear for certain: inside the hole away
/// from its rounded corners (`hr`: the hole mask's radius, 0 for none).
pub fn clear_span(sh: &Shadow, hr: i32, y: i32) -> Option<(i32, i32)> {
    let h = &sh.hole;
    if h.is_empty() || y < h.y0 || y >= h.y1 {
        None
    } else if y < h.y0 + hr || y >= h.y1 - hr {
        Some((h.x0 + hr, h.x1 - hr))
    } else {
        Some((h.x0, h.x1))
    }
}

/// Rows of a shadow drawn into one span, `[x0, x1)`: away from the
/// shape's corners its rows are alike (the blur across the shape is whole,
/// and the hole, where there is one, is the same), so such a row is made
/// once and copied.
pub struct RowCache {
    /// (class, row): 1 for a row inside the hole's straight part, 2 for
    /// one beside no hole.
    rows: [(u8, Vec<u32>); 2],
}

impl Default for RowCache {
    fn default() -> RowCache {
        RowCache::new()
    }
}

impl RowCache {
    pub fn new() -> RowCache {
        RowCache { rows: [(0, Vec::new()), (0, Vec::new())] }
    }

    /// Forgets the rows, for another shadow or span.
    pub fn clear(&mut self) {
        self.rows.iter_mut().for_each(|r| r.0 = 0);
    }

    /// [`row`], remembering the rows that repeat.
    pub fn row(&mut self, sh: &Shadow, t: &ShadowTables, hole: Option<&CornerMask>, y: i32, x0: i32, x1: i32, out: &mut [u32]) {
        match self.class(sh, t, hole, y) {
            0 => row(sh, t, hole, y, x0, x1, out),
            c => crate::pixel::copy(out, self.remembered(c, sh, t, hole, y, x0, x1)),
        }
    }

    /// [`row`] as a slice: a remembered row, or one made in `buf`.
    #[allow(clippy::too_many_arguments)]
    pub fn row_ref<'a>(&'a mut self, sh: &Shadow, t: &ShadowTables, hole: Option<&CornerMask>, y: i32, x0: i32, x1: i32, buf: &'a mut Vec<u32>) -> &'a [u32] {
        match self.class(sh, t, hole, y) {
            0 => {
                buf.clear();
                buf.resize((x1 - x0) as usize, 0);
                row(sh, t, hole, y, x0, x1, buf);
                buf
            }
            c => self.remembered(c, sh, t, hole, y, x0, x1),
        }
    }

    /// The row of class `c`, made if not yet made.
    #[allow(clippy::too_many_arguments)]
    fn remembered(&mut self, c: u8, sh: &Shadow, t: &ShadowTables, hole: Option<&CornerMask>, y: i32, x0: i32, x1: i32) -> &[u32] {
        let slot = &mut self.rows[c as usize - 1];
        if slot.0 != c {
            slot.0 = c;
            slot.1.clear();
            slot.1.resize((x1 - x0) as usize, 0);
            row(sh, t, hole, y, x0, x1, &mut slot.1);
        }
        &slot.1
    }

    /// 1 or 2 for a row that repeats (see `rows`), else 0.
    fn class(&self, sh: &Shadow, t: &ShadowTables, hole: Option<&CornerMask>, y: i32) -> u8 {
        let (s, h) = (&sh.shape, &sh.hole);
        let reach = 3 * t.blur as i32;
        let rc = t.radius as i32;
        let hr = hole.map_or(0, |m| m.radius as i32);
        let middle = !s.is_empty() && y >= s.y0 + rc + reach && y < s.y1 - rc - reach;
        if !middle {
            0
        } else if h.is_empty() || y < h.y0 || y >= h.y1 {
            2
        } else if y >= h.y0 + hr && y < h.y1 - hr {
            1
        } else {
            0
        }
    }
}

/// The corner radius the hole uses (as a layer's corners do).
pub fn hole_radius(sh: &Shadow) -> u32 {
    clamp_radius(sh.hole_radius, sh.hole.width() as u32, sh.hole.height() as u32)
}

/// The corner radius the shape uses.
pub fn shape_radius(sh: &Shadow) -> u32 {
    clamp_radius(sh.radius, sh.shape.width() as u32, sh.shape.height() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shadow by its definition: the rounded rectangle's coverage
    /// convolved with the kernel in both directions, pixel by pixel.
    fn naive(shape: Rect, radius: u32, b: u32, x: i32, y: i32) -> u64 {
        let k = kernel(b);
        let reach = 3 * b as i32;
        let m = (radius > 0).then(|| CornerMask::new(radius));
        let mut s = 0u64;
        for v in y - reach..=y + reach {
            for u in x - reach..=x + reach {
                if !shape.contains_point(u, v) {
                    continue;
                }
                let cov = m.as_ref().map_or(255, |m| m.at((u - shape.x0) as u32, (v - shape.y0) as u32, shape.width() as u32, shape.height() as u32));
                s += u64::from(cov) * k[(x - u + reach) as usize] * k[(y - v + reach) as usize];
            }
        }
        s
    }

    #[test]
    fn the_kernel_is_three_boxes() {
        assert_eq!(kernel(0), vec![1]);
        assert_eq!(kernel(1), vec![1, 3, 6, 7, 6, 3, 1]);
        for b in 0..8 {
            let n = 2 * b as u64 + 1;
            assert_eq!(kernel(b).iter().sum::<u64>(), n * n * n);
        }
    }

    #[test]
    fn tables_give_the_exact_blur_of_the_rounded_rectangle() {
        for (w, h, radius, b) in [(30, 20, 0u32, 2u32), (40, 26, 8, 3), (17, 9, 4, 2), (12, 12, 6, 4), (50, 31, 8, 6)] {
            let shape = Rect::new(20, 18, w, h);
            let t = ShadowTables::new(clamp_radius(radius, w as u32, h as u32), b);
            let reach = 3 * b as i32;
            for y in shape.y0 - reach - 2..shape.y1 + reach + 2 {
                for x in shape.x0 - reach - 2..shape.x1 + reach + 2 {
                    let want = naive(shape, clamp_radius(radius, w as u32, h as u32), b, x, y);
                    assert_eq!(t.blurred(&shape, x, y), want, "{w}x{h} r={radius} b={b} at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn rows_are_the_shadow_pixel_by_pixel() {
        let cases = [
            (Rect::new(30, 30, 90, 50), 8u32, 4u32, Rect::new(30, 24, 90, 50), 8u32),
            (Rect::new(20, 26, 70, 30), 6, 3, Rect::new(26, 20, 50, 40), 3),
            (Rect::new(12, 12, 100, 60), 0, 2, Rect::EMPTY, 0),
            (Rect::new(16, 14, 20, 70), 9, 5, Rect::new(16, 14, 20, 70), 9),
        ];
        for (shape, radius, blur, hole, hole_radius) in cases {
            let sh = Shadow { shape, radius, blur, alpha: 150, hole, hole_radius };
            let t = ShadowTables::new(shape_radius(&sh), blur);
            let hr = super::hole_radius(&sh);
            let hm = (hr > 0).then(|| CornerMask::new(hr));
            let n = (2 * blur as u64 + 1).pow(3);
            let full = 255 * n * n;
            let mut out = vec![0u32; 140];
            for y in 0..110 {
                for (x0, x1) in [(0, 140), (7, 121), (40, 41), (45, 90)] {
                    row(&sh, &t, hm.as_ref(), y, x0, x1, &mut out);
                    for x in x0..x1 {
                        let v = naive(shape, shape_radius(&sh), blur, x, y);
                        let mut a = ((v * 150 * 2 + full) / (2 * full)) as u32;
                        if hole.contains_point(x, y) {
                            let cov = hm.as_ref().map_or(255, |m| u32::from(m.at((x - hole.x0) as u32, (y - hole.y0) as u32, hole.width() as u32, hole.height() as u32)));
                            a = div255(a * (255 - cov));
                        }
                        assert_eq!(out[(x - x0) as usize], a << 24, "{shape:?} hole {hole:?} at ({x},{y}) in [{x0},{x1})");
                    }
                }
            }
        }
    }

    #[test]
    fn the_division_by_multiplication_is_exact() {
        for b in [1u32, 4, 7, 12] {
            let t = ShadowTables::new(0, b);
            let full = t.full;
            let mut vs: Vec<u64> = (0..2000).chain(full - 2000..=full).collect();
            // Around every rounding edge of some alphas.
            for a in [1u64, 37, 120, 254, 255] {
                for q in 0..=a {
                    let edge = (2 * q + 1) * full / (2 * a).max(1);
                    vs.extend(edge.saturating_sub(2)..=(edge + 2).min(full));
                }
            }
            for &v in &vs {
                for a in [0u64, 1, 37, 120, 254, 255] {
                    assert_eq!(t.alpha(v, a), ((v * a * 2 + full) / (2 * full)) as u32, "b={b} v={v} a={a}");
                }
            }
        }
    }

    #[test]
    fn cached_rows_are_the_rows() {
        let sh = Shadow { shape: Rect::new(20, 26, 90, 60), radius: 8, blur: 3, alpha: 130, hole: Rect::new(20, 20, 90, 60), hole_radius: 8 };
        let t = ShadowTables::new(8, 3);
        let hm = CornerMask::new(8);
        let mut c = RowCache::new();
        let (mut a, mut b) = (vec![0u32; 120], vec![0u32; 120]);
        for y in 0..100 {
            c.row(&sh, &t, Some(&hm), y, 5, 125, &mut a);
            row(&sh, &t, Some(&hm), y, 5, 125, &mut b);
            assert_eq!(a, b, "row {y}");
        }
    }

    #[test]
    fn a_shadow_fades_out_and_spares_its_hole() {
        let sh = Shadow { shape: Rect::new(24, 24, 60, 40), radius: 8, blur: 4, alpha: 120, hole: Rect::new(24, 20, 60, 40), hole_radius: 8 };
        let t = ShadowTables::new(8, 4);
        let hole = CornerMask::new(8);
        let mut out = vec![0u32; 120];
        // Far outside: nothing; inside the hole: nothing; just below the
        // hole's bottom edge, in the middle: nearly the full alpha.
        row(&sh, &t, Some(&hole), 2, 0, 120, &mut out);
        assert!(out.iter().all(|&p| p == 0));
        row(&sh, &t, Some(&hole), 40, 0, 120, &mut out);
        assert_eq!(out[50], 0);
        row(&sh, &t, Some(&hole), 61, 0, 120, &mut out);
        assert!(out[54] >> 24 > 70, "{:08x}", out[54]);
        // Fading away from the edge, symmetric about the middle.
        let mut last = 255;
        for y in 61..80 {
            row(&sh, &t, Some(&hole), y, 0, 120, &mut out);
            let a = out[54] >> 24;
            assert!(a <= last);
            last = a;
            assert_eq!(out[30] >> 24, out[107 - 30] >> 24, "row {y}");
        }
        assert_eq!(last, 0);
    }
}
