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
//! rectangle depend on; [`blur`] computes them from that part, and [`Plan`]
//! in pieces, for several threads. The three channels are summed together,
//! in 21-bit lanes of one 64-bit word, and the columns are summed a whole
//! row at a time.

use crate::rect::Rect;
use crate::share::Grid;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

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

/// Room beside a line, so that a sum may reach past its ends.
const PAD: usize = MAX_RADIUS as usize + 1;

/// One box pass along a line of `n` values, which begins at `line[PAD]`:
/// `dst[x - out.start] =` the sum of the values at `x + d` for `|d| <= r`,
/// through `put`, for `x` in `out`; beyond its ends the line goes on with
/// its last value there.
#[inline(always)]
fn pass_row(line: &mut [u64], n: usize, dst: &mut [u64], r: i32, out: Range<i32>, put: impl Fn(u64) -> u64) {
    let (first, last) = (line[PAD], line[PAD + n - 1]);
    line[..PAD].fill(first);
    line[PAD + n..PAD + n + PAD].fill(last);
    let from = (PAD as i32 + out.start - r) as usize;
    let (len, reach) = (out.len(), 2 * r as usize + 1);
    let mut sum: u64 = line[from..from + reach - 1].iter().sum();
    let (add, sub) = (&line[from + reach - 1..][..len], &line[from..][..len]);
    for ((d, a), s) in dst[..len].iter_mut().zip(add).zip(sub) {
        sum += a;
        *d = put(sum);
        sum -= s;
    }
}

/// Columns summed at once.
pub const STRIP: usize = 32;

/// One box pass down up to [`STRIP`] columns, a whole row of them at a
/// time: `row(y)` is source row `y`, clamped to `[0, hi)` here; `put` gets
/// the sums of each row of `out`.
#[inline(always)]
fn pass_down<'a>(row: impl Fn(usize) -> &'a [u64], n: usize, r: i32, hi: i32, out: Range<i32>, mut put: impl FnMut(usize, &[u64])) {
    let at = |i: i32| &row(i.clamp(0, hi - 1) as usize)[..n];
    let mut sums = [0u64; STRIP];
    let sums = &mut sums[..n];
    for i in out.start - r..=out.start + r {
        sums.iter_mut().zip(at(i)).for_each(|(s, v)| *s += v);
    }
    put(out.start as usize, sums);
    for i in out.start + 1..out.end {
        for ((s, a), b) in sums.iter_mut().zip(at(i + r)).zip(at(i - r - 1)) {
            *s = *s + a - b;
        }
        put(i as usize, sums);
    }
}

/// The first `n` values of `v`, growing it if needed (what is in them is
/// whatever was there).
pub(crate) fn room<T: Copy + Default>(v: &mut Vec<T>, n: usize) -> &mut [T] {
    if v.len() < n {
        v.resize(n, T::default());
    }
    &mut v[..n]
}

/// The blur of one rectangle in three steps, each of which can be cut into
/// pieces for several threads:
///
/// 1. [`across`](Self::across): lines of half pixels, halved from the
///    screen's and summed along the rows, into a plane of
///    [`plane_len`](Self::plane_len) values;
/// 2. [`down`](Self::down): columns of that plane, summed and divided, into
///    half pixels ([`halves_len`](Self::halves_len));
/// 3. [`finish`](Self::finish): rows of full pixels.
///
/// A step needs all of the one before.
pub struct Plan {
    q: Rect,
    screen: Rect,
    /// The part of the screen the values depend on.
    need: Rect,
    r: i32,
    /// `need`'s first half pixel. The rest is counted from there.
    origin: (i32, i32),
    /// Half pixels in a line of `need`.
    width: usize,
    /// Where the screen ends.
    edge: (i32, i32),
    /// The half pixels `q` needs.
    cols: Range<i32>,
    rows: Range<i32>,
    /// The lines the sums down the columns read.
    lines: Range<usize>,
    div: Divider,
}

impl Plan {
    /// The blur of `q`, which lies on the screen and is not empty.
    pub fn new(q: Rect, r: u32, screen: Rect) -> Plan {
        debug_assert!(!q.is_empty() && screen.contains(&q));
        let radius = r.min(MAX_RADIUS);
        let r = radius as i32;
        let need = source_rect(q, radius, screen);
        let origin = (need.x0 / 2, need.y0 / 2);
        let edge = (half(screen.x1 + 1) - origin.0, half(screen.y1 + 1) - origin.1);
        let clip = |(a, b): (i32, i32), origin: i32, edge: i32| (a - origin).max(0)..(b - origin).min(edge);
        let cols = clip(needed(q.x0, q.x1), origin.0, edge.0);
        let rows = clip(needed(q.y0, q.y1), origin.1, edge.1);
        let lines = (rows.start - 3 * r).max(0) as usize..(rows.end + 3 * r).min(edge.1) as usize;
        Plan { q, screen, need, r, origin, width: (half(need.x1 + 1) - origin.0) as usize, edge, cols, rows, lines, div: Divider::new(radius) }
    }

    /// How many lines [`across`](Self::across) makes.
    pub fn lines(&self) -> usize {
        self.lines.len()
    }

    /// How many columns [`down`](Self::down) sums.
    pub fn columns(&self) -> usize {
        self.cols.len()
    }

    pub fn plane_len(&self) -> usize {
        self.lines() * self.columns()
    }

    pub fn halves_len(&self) -> usize {
        self.rows.len() * self.columns()
    }

    /// The screen's pixels that `lines` are made of.
    pub fn source(&self, lines: &Range<usize>) -> Rect {
        let y = |line: usize| 2 * (self.origin.1 + (self.lines.start + line) as i32);
        Rect::from_edges(self.need.x0, y(lines.start), self.need.x1, y(lines.end).min(self.screen.y1))
    }

    /// Makes `lines` from the screen's pixels in `s` (rows of `s.width()`
    /// in `src`), which holds their [`source`](Self::source). `out` is their
    /// part of the plane.
    pub fn across(&self, lines: Range<usize>, src: &[u32], s: Rect, work: &mut Vec<u64>, out: &mut [u64]) {
        debug_assert!(s.contains(&self.source(&lines)));
        let (r, n) = (self.r, self.width.min(self.edge.0 as usize));
        let (a, b) = room(work, 2 * (self.width + 2 * PAD)).split_at_mut(self.width + 2 * PAD);
        // The outputs narrow by r each pass; the last is divided.
        let reach = |k: i32| (self.cols.start - k * r).max(0)..(self.cols.end + k * r).min(self.edge.0);
        let (first, second) = (reach(2), reach(1));
        let sw = s.width() as usize;
        for (line, out) in lines.zip(out.chunks_exact_mut(self.columns())) {
            let y = 2 * (self.origin.1 + (self.lines.start + line) as i32);
            self.halve(&src[(y - s.y0) as usize * sw..], sw, y, s.x0, &mut a[PAD..PAD + self.width]);
            pass_row(a, n, &mut b[PAD + first.start as usize..], r, first.clone(), |v| v);
            pass_row(b, n, &mut a[PAD + second.start as usize..], r, second.clone(), |v| v);
            pass_row(a, n, out, r, self.cols.clone(), |v| self.div.lanes(v));
        }
    }

    /// One line of half pixels from the screen's row `y` on (`src` begins
    /// with it, at column `x0`, rows `sw` apart), into lanes.
    fn halve(&self, src: &[u32], sw: usize, y: i32, x0: i32, line: &mut [u64]) {
        let first = 2 * self.origin.0;
        let at = (first - x0) as usize;
        // The half pixels made of four pixels; at the screen's right and
        // bottom edges there may be fewer.
        let whole = if y + 1 < self.screen.y1 { ((self.screen.x1 - first) / 2) as usize } else { 0 }.min(line.len());
        let (line, edge) = line.split_at_mut(whole);
        if whole > 0 {
            let top = src[at..at + 2 * whole].chunks_exact(2);
            let below = src[at + sw..at + sw + 2 * whole].chunks_exact(2);
            for ((v, p), q) in line.iter_mut().zip(top).zip(below) {
                let rb = (p[0] & 0xFF_00FF) + (p[1] & 0xFF_00FF) + (q[0] & 0xFF_00FF) + (q[1] & 0xFF_00FF);
                let g = (p[0] & 0xFF00) + (p[1] & 0xFF00) + (q[0] & 0xFF00) + (q[1] & 0xFF00);
                *v = unpack((((rb + 0x2_0002) >> 2) & 0xFF_00FF) | (((g + 0x200) >> 2) & 0xFF00));
            }
        }
        for (k, v) in edge.iter_mut().enumerate() {
            let x = first + 2 * (whole + k) as i32;
            let i = (x - x0) as usize;
            let (mut acc, mut cnt) = ([0u32; 3], 0u32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                if x + dx < self.screen.x1 && y + dy < self.screen.y1 {
                    let p = src[i + dy as usize * sw + dx as usize];
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += (p >> (8 * c)) & 0xFF;
                    }
                    cnt += 1;
                }
            }
            *v = unpack(acc.iter().enumerate().fold(0, |p, (c, &v)| p | ((v + cnt / 2) / cnt) << (8 * c)));
        }
    }

    /// Sums columns `cols` (at most [`STRIP`]) of `plane` and divides them
    /// into `halves`, rows of [`columns`](Self::columns).
    ///
    /// # Safety
    /// Nobody else uses these columns of `halves`.
    pub unsafe fn down(&self, cols: Range<usize>, plane: &[u64], work: &mut Vec<u64>, halves: &Grid<u32>) {
        let (n, w) = (cols.len(), self.columns());
        let (r, hi, top) = (self.r, self.edge.1, self.lines.start);
        let (a, b) = room(work, 2 * n * self.lines.end).split_at_mut(n * self.lines.end);
        let reach = |n: i32| (self.rows.start - n * r).max(0)..(self.rows.end + n * r).min(hi);
        pass_down(|y| &plane[(y - top) * w + cols.start..], n, r, hi, reach(2), |y, sums| a[y * n..][..n].copy_from_slice(sums));
        pass_down(|y| &a[y * n..], n, r, hi, reach(1), |y, sums| b[y * n..][..n].copy_from_slice(sums));
        pass_down(|y| &b[y * n..], n, r, hi, self.rows.clone(), |y, sums| {
            // SAFETY: these columns are the caller's.
            let out = unsafe { halves.span(y - self.rows.start as usize, cols.clone()) };
            out.iter_mut().zip(sums).for_each(|(d, &v)| *d = self.div.pixel(v));
        });
    }

    /// Rows `rows` of the rectangle (0: its first), from the half pixels:
    /// bilinear, weights in quarters, down the columns, then along the row.
    /// Even pixel 2m takes 1/4 of half column m - 1 and 3/4 of m, odd pixel
    /// 2m + 1 3/4 of m and 1/4 of m + 1. `out` is their part of the result.
    pub fn finish(&self, rows: Range<usize>, halves: &[u32], out: &mut [u32]) {
        let q = self.q;
        let w = self.columns();
        let pack = |(rb, g): (u32, u32)| 0xFF00_0000 | (((rb + 0x8_0008) >> 4) & 0xFF_00FF) | (((g + 0x800) >> 4) & 0xFF00);
        // `a + 3 b`, lane by lane.
        let mix = |a: (u32, u32), b: (u32, u32)| pack((a.0 + 3 * b.0, a.1 + 3 * b.1));
        let qw = q.width() as usize;
        for (y, row) in (q.y0 + rows.start as i32..q.y0 + rows.end as i32).zip(out.chunks_exact_mut(qw)) {
            let jy = half(y - 1) - self.origin.1;
            let (wy0, wy1) = if y & 1 == 0 { (1, 3) } else { (3, 1) };
            let line = |j: i32| &halves[(j.clamp(self.rows.start, self.rows.end - 1) - self.rows.start) as usize * w..][..w];
            let (r0, r1) = (line(jy), line(jy + 1));
            let column = |k: i32| -> (u32, u32) {
                let c = (k - self.cols.start).clamp(0, w as i32 - 1) as usize;
                let (p0, p1) = (r0[c], r1[c]);
                (wy0 * (p0 & 0xFF_00FF) + wy1 * (p1 & 0xFF_00FF), wy0 * (p0 & 0xFF00) + wy1 * (p1 & 0xFF00))
            };
            let mut i = 0;
            let mut x = q.x0;
            if x & 1 == 1 {
                let m = half(x) - self.origin.0;
                row[0] = mix(column(m + 1), column(m));
                i = 1;
                x += 1;
            }
            let mut m = half(x) - self.origin.0;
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
}

/// The blurred values of `q` (screen coordinates), written to `out`
/// (`q.width()` per row). `src` holds the screen's pixels in `s`
/// (`s.width()` per row), which must contain [`source_rect`]`(q, r,
/// screen)`. `q` must lie on the screen.
pub fn blur(src: &[u32], s: Rect, q: Rect, r: u32, screen: Rect, out: &mut [u32]) {
    if q.is_empty() {
        return;
    }
    let plan = Plan::new(q, r, screen);
    let mut work = Vec::new();
    let mut plane = vec![0; plan.plane_len()];
    plan.across(0..plan.lines(), src, s, &mut work, &mut plane);
    let mut halves = vec![0; plan.halves_len()];
    let grid = Grid::new(&mut halves, plan.columns());
    for c in (0..plan.columns()).step_by(STRIP) {
        // SAFETY: nobody else is here.
        unsafe { plan.down(c..(c + STRIP).min(plan.columns()), &plane, &mut work, &grid) };
    }
    plan.finish(0..q.height() as usize, &halves, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::tests::Rng;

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
