//! Backdrop blur: what lies behind a glass layer, blurred.
//!
//! The blur is defined on the whole screen, so that a pixel's blurred
//! value never depends on which damaged rectangle it is drawn in:
//!
//! 1. the screen is halved: half-resolution pixel `(k, j)` is the rounded
//!    average of full pixels `2k..2k+2 x 2j..2j+2` (those on the screen);
//! 2. three box sums of `2r + 1` pixels run along the rows, each clamping
//!    at the screen's edges (a pixel past the edge is the edge pixel), and
//!    the result is divided by `(2r + 1)^3`, rounded; then the same along
//!    the columns. Three boxes make a curve close to a Gaussian of
//!    `sigma = sqrt(r (r + 1))` half pixels;
//! 3. full pixel `x` takes `3/4` of half pixel `(x - 1) div 2` and `1/4` of
//!    the next for odd `x`, `1/4` and `3/4` for even `x` (bilinear: the
//!    half pixels' centres sit between two full pixels), in both
//!    directions, rounded.
//!
//! Only the colour channels are blurred: the backdrop is opaque (the
//! scene's background is), and the result is too. `r` is at most
//! [`MAX_RADIUS`].
//!
//! [`source_rect`] says which part of the screen the blurred values of a
//! rectangle depend on; [`blur`] computes them from that part. The three
//! channels are summed together, in 21-bit lanes of one 64-bit word, and
//! the columns are summed a whole row at a time.

use crate::rect::Rect;
use alloc::vec::Vec;

/// The largest box radius: three sums of `2r + 1` values of 255 must fit
/// a 21-bit lane, with one more value added before one is taken away.
pub const MAX_RADIUS: u32 = 9;

/// Floor division by 2.
#[inline]
fn half(x: i32) -> i32 {
    x.div_euclid(2)
}

/// The half pixels, along one axis, whose blurred values the full pixels
/// `[a, b)` need (before clamping to the screen).
#[inline]
fn needed(a: i32, b: i32) -> (i32, i32) {
    (half(a - 1), half(b - 2) + 2)
}

/// How far (in full pixels) the blurred value of a pixel reaches.
pub const fn reach(r: u32) -> i32 {
    6 * r as i32 + 4
}

/// The screen rectangle whose pixels the blurred values of `q` depend on,
/// for box radius `r`.
pub fn source_rect(q: Rect, r: u32, screen: Rect) -> Rect {
    let r = r as i32;
    let (hw, hh) = (half(screen.x1 + 1), half(screen.y1 + 1));
    let (x0, x1) = needed(q.x0, q.x1);
    let (y0, y1) = needed(q.y0, q.y1);
    let (x0, x1) = ((x0 - 3 * r).max(0), (x1 + 3 * r).min(hw));
    let (y0, y1) = ((y0 - 3 * r).max(0), (y1 + 3 * r).min(hh));
    Rect::from_edges(2 * x0, 2 * y0, 2 * x1, 2 * y1).intersect(&screen)
}

const LANE: u32 = 21;
const LANE_MASK: u64 = (1 << LANE) - 1;

/// A pixel's colour channels in the lanes of a word.
#[inline(always)]
fn unpack(p: u32) -> u64 {
    u64::from(p & 0xFF) | u64::from((p >> 8) & 0xFF) << LANE | u64::from((p >> 16) & 0xFF) << (2 * LANE)
}

/// Divides sums by `n^3`, rounded: `(2v + n^3) div (2 n^3)` as a
/// multiplication, exact for every sum of `n^3` values up to 255 (a test
/// checks each).
#[derive(Clone, Copy)]
struct Divider {
    n3: u64,
    m: u64,
}

impl Divider {
    fn new(r: u32) -> Divider {
        let n3 = (2 * u64::from(r) + 1).pow(3);
        let d = 2 * n3;
        Divider { n3, m: ((1u64 << 40) + d - 1) / d }
    }

    #[inline(always)]
    fn div(&self, v: u64) -> u64 {
        ((2 * v + self.n3) * self.m) >> 40
    }

    /// Each lane divided, left in its lane.
    #[inline(always)]
    fn lanes(&self, v: u64) -> u64 {
        self.div(v & LANE_MASK) | self.div((v >> LANE) & LANE_MASK) << LANE | self.div(v >> (2 * LANE)) << (2 * LANE)
    }

    /// Each lane divided, as a pixel's channels (alpha 0).
    #[inline(always)]
    fn pixel(&self, v: u64) -> u32 {
        (self.div(v & LANE_MASK) | self.div((v >> LANE) & LANE_MASK) << 8 | self.div(v >> (2 * LANE)) << 16) as u32
    }
}

/// One box pass along the rows `lines` of a plane `w` wide: `dst[x] =` the
/// sum of `src[x + d]` for `|d| <= r`, clamping `x + d` to `[0, hi)`; only
/// `[o0, o1)` is written, each sum through `put`.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn pass_rows(src: &[u64], dst: &mut [u64], lines: core::ops::Range<usize>, w: usize, r: i32, hi: i32, o0: i32, o1: i32, put: impl Fn(u64) -> u64) {
    if o0 >= o1 {
        return;
    }
    let at = |i: i32| i.clamp(0, hi - 1) as usize;
    // Where neither index needs clamping.
    let m0 = (r + 1).max(o0 + 1).min(o1);
    let m1 = (hi - r).max(m0).min(o1);
    for line in lines {
        let s = &src[line * w..(line + 1) * w];
        let d = &mut dst[line * w..(line + 1) * w];
        let mut sum = 0u64;
        for k in -r..=r {
            sum += s[at(o0 + k)];
        }
        d[o0 as usize] = put(sum);
        for i in o0 + 1..m0 {
            sum += s[at(i + r)];
            sum -= s[at(i - r - 1)];
            d[i as usize] = put(sum);
        }
        for i in m0 as usize..m1 as usize {
            sum += s[i + r as usize];
            sum -= s[i - r as usize - 1];
            d[i] = put(sum);
        }
        for i in m1..o1 {
            sum += s[at(i + r)];
            sum -= s[at(i - r - 1)];
            d[i as usize] = put(sum);
        }
    }
}

/// One box pass along the columns `[c0, c1)` of a plane `w` wide: the sum
/// of `src[y + d]` for `|d| <= r`, clamping `y + d` to `[0, hi)`, for rows
/// `[o0, o1)`, given to `put` with its index. Four columns are summed at
/// once.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn pass_columns(src: &[u64], c0: usize, c1: usize, w: usize, r: i32, hi: i32, o0: i32, o1: i32, mut put: impl FnMut(usize, u64)) {
    if o0 >= o1 {
        return;
    }
    let at = |i: i32| i.clamp(0, hi - 1) as usize * w;
    let mut c = c0;
    while c + 4 <= c1 {
        let mut sum = [0u64; 4];
        for k in -r..=r {
            let row = &src[at(o0 + k) + c..at(o0 + k) + c + 4];
            for (s, v) in sum.iter_mut().zip(row) {
                *s += v;
            }
        }
        let o = o0 as usize * w + c;
        for (j, &s) in sum.iter().enumerate() {
            put(o + j, s);
        }
        for i in o0 + 1..o1 {
            let add = &src[at(i + r) + c..at(i + r) + c + 4];
            let sub = &src[at(i - r - 1) + c..at(i - r - 1) + c + 4];
            let o = i as usize * w + c;
            for j in 0..4 {
                sum[j] += add[j];
                sum[j] -= sub[j];
                put(o + j, sum[j]);
            }
        }
        c += 4;
    }
    for c in c..c1 {
        let mut sum = 0u64;
        for k in -r..=r {
            sum += src[at(o0 + k) + c];
        }
        put(o0 as usize * w + c, sum);
        for i in o0 + 1..o1 {
            sum += src[at(i + r) + c];
            sum -= src[at(i - r - 1) + c];
            put(i as usize * w + c, sum);
        }
    }
}

/// The working planes of [`blur_with`], kept from one blur to the next
/// (nothing in them is read before it is written).
#[derive(Default)]
pub struct Buffers {
    a: Vec<u64>,
    b: Vec<u64>,
    d: Vec<u32>,
}

/// The first `n` values of `v`, growing it if needed.
fn room<T: Copy + Default>(v: &mut Vec<T>, n: usize) -> &mut [T] {
    if v.len() < n {
        v.resize(n, T::default());
    }
    &mut v[..n]
}

/// The blurred values of `q` (screen coordinates), written to `out`
/// (`q.width()` per row). `src` holds the screen's pixels in `s`
/// (`s.width()` per row), which must contain [`source_rect`]`(q, r,
/// screen)`. `q` must lie on the screen.
pub fn blur(src: &[u32], s: Rect, q: Rect, r: u32, screen: Rect, out: &mut [u32]) {
    blur_with(&mut Buffers::default(), src, s, q, r, screen, out);
}

/// [`blur`] with working planes kept by the caller.
pub fn blur_with(bufs: &mut Buffers, src: &[u32], s: Rect, q: Rect, r: u32, screen: Rect, out: &mut [u32]) {
    if q.is_empty() {
        return;
    }
    let r = r.min(MAX_RADIUS);
    let ri = r as i32;
    let need = source_rect(q, r, screen);
    debug_assert!(s.contains(&need), "blur source {s:?} does not hold {need:?}");
    // Half-resolution planes over the half pixels of `need`.
    let (hx0, hy0) = (need.x0 / 2, need.y0 / 2);
    let (hx1, hy1) = (half(need.x1 + 1), half(need.y1 + 1));
    let (hw, hh) = ((hx1 - hx0) as usize, (hy1 - hy0) as usize);
    // The screen's half-resolution edges, in plane coordinates.
    let (sx1, sy1) = (half(screen.x1 + 1) - hx0, half(screen.y1 + 1) - hy0);
    // The half pixels q needs, in plane coordinates.
    let (nx0, nx1) = needed(q.x0, q.x1);
    let (ny0, ny1) = needed(q.y0, q.y1);
    let (bx0, bx1) = ((nx0 - hx0).max(0), (nx1 - hx0).min(sx1));
    let (by0, by1) = ((ny0 - hy0).max(0), (ny1 - hy0).min(sy1));
    // The rows the column passes read.
    let rows = (by0 - 3 * ri).max(0) as usize..(by1 + 3 * ri).min(sy1) as usize;
    // 1. Halved, into lanes.
    let Buffers { a, b, d } = bufs;
    let (mut a, mut b) = (room(a, hw * hh), room(b, hw * hh));
    let d = room(d, hw * hh);
    let sw = s.width() as usize;
    for j in rows.clone() {
        let y = 2 * (hy0 + j as i32);
        let base = (y - s.y0) as usize * sw;
        let line = &mut a[j * hw..(j + 1) * hw];
        for (k, v) in line.iter_mut().enumerate() {
            let x = 2 * (hx0 + k as i32);
            let i = base + (x - s.x0) as usize;
            let p = if x + 1 < screen.x1 && y + 1 < screen.y1 {
                let (p0, p1, p2, p3) = (src[i], src[i + 1], src[i + sw], src[i + sw + 1]);
                let rb = (p0 & 0xFF_00FF) + (p1 & 0xFF_00FF) + (p2 & 0xFF_00FF) + (p3 & 0xFF_00FF);
                let g = (p0 & 0xFF00) + (p1 & 0xFF00) + (p2 & 0xFF00) + (p3 & 0xFF00);
                (((rb + 0x2_0002) >> 2) & 0xFF_00FF) | (((g + 0x200) >> 2) & 0xFF00)
            } else {
                // At the screen's right or bottom edge.
                let (mut acc, mut cnt) = ([0u32; 3], 0u32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    if x + dx < screen.x1 && y + dy < screen.y1 {
                        let p = src[i + dy as usize * sw + dx as usize];
                        for (c, a) in acc.iter_mut().enumerate() {
                            *a += (p >> (8 * c)) & 0xFF;
                        }
                        cnt += 1;
                    }
                }
                acc.iter().enumerate().fold(0, |p, (c, &v)| p | ((v + cnt / 2) / cnt) << (8 * c))
            };
            *v = unpack(p);
        }
    }
    let div = Divider::new(r);
    // 2. Along the rows, the outputs narrowing by r each pass, the last
    // divided.
    for p in 0..3 {
        let (o0, o1) = ((bx0 - (2 - p) * ri).max(0), (bx1 + (2 - p) * ri).min(sx1));
        if p < 2 {
            pass_rows(a, b, rows.clone(), hw, ri, sx1, o0, o1, |v| v);
        } else {
            pass_rows(a, b, rows.clone(), hw, ri, sx1, o0, o1, |v| div.lanes(v));
        }
        core::mem::swap(&mut a, &mut b);
    }
    // Then along the columns, the last divided into pixels.
    let (c0, c1) = (bx0 as usize, bx1 as usize);
    for p in 0..2 {
        let (o0, o1) = ((by0 - (2 - p) * ri).max(0), (by1 + (2 - p) * ri).min(sy1));
        pass_columns(a, c0, c1, hw, ri, sy1, o0, o1, |i, v| b[i] = v);
        core::mem::swap(&mut a, &mut b);
    }
    pass_columns(a, c0, c1, hw, ri, sy1, by0, by1, |i, v| d[i] = div.pixel(v));
    // 3. Bilinear, weights in quarters: down the columns, then along the
    // row. Even pixel 2m takes 1/4 of half column m - 1 and 3/4 of m, odd
    // pixel 2m + 1 3/4 of m and 1/4 of m + 1.
    let qw = q.width() as usize;
    let pack = |(rb, g): (u32, u32)| 0xFF00_0000 | (((rb + 0x8_0008) >> 4) & 0xFF_00FF) | (((g + 0x800) >> 4) & 0xFF00);
    // `a + 3 b`, lane by lane.
    let mix = |a: (u32, u32), b: (u32, u32)| pack((a.0 + 3 * b.0, a.1 + 3 * b.1));
    for y in q.y0..q.y1 {
        let jy = half(y - 1) - hy0;
        let (wy0, wy1) = if y & 1 == 0 { (1, 3) } else { (3, 1) };
        let r0 = jy.clamp(by0, by1 - 1) as usize * hw;
        let r1 = (jy + 1).clamp(by0, by1 - 1) as usize * hw;
        let column = |k: i32| -> (u32, u32) {
            let c = k.clamp(bx0, bx1 - 1) as usize;
            let (p0, p1) = (d[r0 + c], d[r1 + c]);
            (wy0 * (p0 & 0xFF_00FF) + wy1 * (p1 & 0xFF_00FF), wy0 * (p0 & 0xFF00) + wy1 * (p1 & 0xFF00))
        };
        let row = &mut out[(y - q.y0) as usize * qw..(y - q.y0 + 1) as usize * qw];
        let mut i = 0;
        let mut x = q.x0;
        if x & 1 == 1 {
            let m = half(x) - hx0;
            row[0] = mix(column(m + 1), column(m));
            i = 1;
            x += 1;
        }
        let mut m = half(x) - hx0;
        let (mut left, mut mid) = (column(m - 1), column(m));
        while i + 1 < qw {
            let right = column(m + 1);
            row[i] = mix(left, mid);
            row[i + 1] = mix(right, mid);
            (left, mid) = (mid, right);
            m += 1;
            i += 2;
        }
        if i < qw {
            row[i] = mix(left, mid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::tests::Rng;
    use alloc::vec;

    /// Channel `c` (0 blue, 1 green, 2 red) of `p`.
    fn ch(p: u32, c: u32) -> u32 {
        (p >> (8 * c)) & 0xFF
    }

    /// The definition, on the whole screen, with no shortcuts.
    fn reference(img: &[u32], w: i32, h: i32, r: u32) -> Vec<u32> {
        let (hw, hh) = (half(w + 1), half(h + 1));
        let mut planes = vec![vec![0u64; (hw * hh) as usize]; 3];
        for j in 0..hh {
            for k in 0..hw {
                for c in 0..3 {
                    let (mut acc, mut cnt) = (0u64, 0u64);
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (x, y) = (2 * k + dx, 2 * j + dy);
                        if x < w && y < h {
                            acc += u64::from(ch(img[(y * w + x) as usize], c));
                            cnt += 1;
                        }
                    }
                    planes[c as usize][(j * hw + k) as usize] = (acc + cnt / 2) / cnt;
                }
            }
        }
        let n3 = (2 * r as u64 + 1).pow(3);
        let r = r as i32;
        for plane in planes.iter_mut() {
            for _ in 0..3 {
                let src = plane.clone();
                for j in 0..hh {
                    for k in 0..hw {
                        plane[(j * hw + k) as usize] = (-r..=r).map(|d| src[(j * hw + (k + d).clamp(0, hw - 1)) as usize]).sum();
                    }
                }
            }
            for v in plane.iter_mut() {
                *v = (*v * 2 + n3) / (2 * n3);
            }
            for _ in 0..3 {
                let src = plane.clone();
                for j in 0..hh {
                    for k in 0..hw {
                        plane[(j * hw + k) as usize] = (-r..=r).map(|d| src[((j + d).clamp(0, hh - 1) * hw + k) as usize]).sum();
                    }
                }
            }
            for v in plane.iter_mut() {
                *v = (*v * 2 + n3) / (2 * n3);
            }
        }
        let b = |c: usize, k: i32, j: i32| planes[c][(j.clamp(0, hh - 1) * hw + k.clamp(0, hw - 1)) as usize];
        let mut out = vec![0u32; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let (k, j) = (half(x - 1), half(y - 1));
                let (wx0, wx1) = if x & 1 == 0 { (1, 3) } else { (3, 1) };
                let (wy0, wy1) = if y & 1 == 0 { (1, 3) } else { (3, 1) };
                let mut p = 0xFF00_0000u32;
                for c in 0..3 {
                    let v = wy0 * (wx0 * b(c, k, j) + wx1 * b(c, k + 1, j)) + wy1 * (wx0 * b(c, k, j + 1) + wx1 * b(c, k + 1, j + 1));
                    p |= (((v + 8) >> 4) as u32) << (8 * c);
                }
                out[(y * w + x) as usize] = p;
            }
        }
        out
    }

    #[test]
    fn any_rectangle_blurs_as_the_whole_screen_does() {
        for (w, h, r, seed) in [(37, 29, 1u32, 1u64), (64, 48, 2, 2), (51, 40, 3, 3), (90, 61, 5, 4), (20, 15, 5, 5), (75, 52, 9, 6)] {
            let mut g = Rng::new(seed * 7_919);
            // Blocks of colour with noise: edges in every direction.
            let img: Vec<u32> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    let base = if (x / 7 + y / 5) % 2 == 0 { 0x00C0_4020 } else { 0x0010_80F0 };
                    0xFF00_0000 | (base ^ (g.next() as u32 & 0x001F_1F1F))
                })
                .collect();
            let want = reference(&img, w, h, r);
            let screen = Rect::new(0, 0, w, h);
            for _ in 0..40 {
                let x0 = g.below(w as u64) as i32;
                let y0 = g.below(h as u64) as i32;
                let q = Rect::from_edges(x0, y0, x0 + 1 + g.below((w - x0) as u64) as i32, y0 + 1 + g.below((h - y0) as u64) as i32);
                let s = source_rect(q, r, screen);
                assert!(s.contains(&q));
                let src: Vec<u32> = (s.y0..s.y1).flat_map(|y| (s.x0..s.x1).map(move |x| (x, y))).map(|(x, y)| img[(y * w + x) as usize]).collect();
                let mut out = vec![0u32; q.area() as usize];
                blur(&src, s, q, r, screen, &mut out);
                for y in q.y0..q.y1 {
                    for x in q.x0..q.x1 {
                        let got = out[((y - q.y0) * q.width() + x - q.x0) as usize];
                        assert_eq!(got, want[(y * w + x) as usize], "{w}x{h} r={r} q={q:?} at ({x},{y})");
                    }
                }
            }
        }
    }

    #[test]
    fn the_division_by_multiplication_is_exact() {
        for r in 0..=MAX_RADIUS {
            let d = Divider::new(r);
            for v in 0..=255 * d.n3 + 1 {
                assert_eq!(d.div(v), (2 * v + d.n3) / (2 * d.n3), "r={r} v={v}");
            }
        }
    }

    #[test]
    fn a_flat_backdrop_stays_flat() {
        let (w, h) = (40, 30);
        let img = vec![0xFF33_6699u32; (w * h) as usize];
        let screen = Rect::new(0, 0, w, h);
        let q = Rect::new(5, 6, 20, 10);
        let s = source_rect(q, 4, screen);
        let src = vec![0xFF33_6699u32; s.area() as usize];
        let mut out = vec![0u32; q.area() as usize];
        blur(&src, s, q, 4, screen, &mut out);
        assert!(out.iter().all(|&p| p == 0xFF33_6699));
        assert_eq!(reference(&img, w, h, 4), img);
    }
}
