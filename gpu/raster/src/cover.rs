//! Which samples a primitive covers: exact, in whole numbers.
//!
//! The unit is a block of 8x8 pixels, one 64-bit mask for each sample, bit
//! `y * 8 + x`. Edges are looked at three times: a bin (64x64) that lies
//! wholly inside one never sees it again, then a block, then eight pixels at
//! once. A sample's place inside its pixel is the same for all pixels, so an
//! edge's number at pixel (x, y) is `floor(c / 256) + a x + b y`, which fits
//! 32 bits in a bin the edge crosses.

use crate::plan::Plan;
use crate::setup::{Edge, Prim, Shape};

/// Direct3D's sample positions for 1, 2, 4 and 8 samples, in 1/16 pixel from
/// the centre.
pub const SAMPLES: [&[[i32; 2]]; 4] = [
    &[[0, 0]],
    &[[4, 4], [-4, -4]],
    &[[-2, -6], [6, -2], [-6, 2], [2, 6]],
    &[[1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7]],
];

pub const BIN: i32 = 64;
const BLOCK: i32 = 8;
const ALL: u64 = u64::MAX;

/// The samples' places in 1/256 pixel from the pixel's corner. Beyond the
/// last sample the first is repeated.
pub fn offsets(samples: u32) -> [[i32; 2]; 8] {
    let s = SAMPLES[samples.trailing_zeros().min(3) as usize];
    core::array::from_fn(|i| s.get(i).unwrap_or(&s[0]).map(|v| 128 + v * 16))
}

/// The pixel a coordinate in 1/256 pixel lies in.
pub fn to_pixels(v: i32) -> i32 {
    v >> 8
}

/// The bits of a block inside the pixels x0..x1, y0..y1, counted from its
/// corner.
fn window(x0: i32, y0: i32, x1: i32, y1: i32) -> u64 {
    let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(BLOCK), y1.min(BLOCK));
    if x0 >= x1 || y0 >= y1 {
        return 0;
    }
    let row = (0xffu64 >> (8 - (x1 - x0))) << x0;
    let rows = (ALL >> (8 * (8 - (y1 - y0)))) << (8 * y0);
    (row * 0x0101_0101_0101_0101) & rows
}

/// An edge in one bin: its number at the bin's first pixel for each sample.
#[derive(Clone, Copy, Default)]
struct Local {
    a: i32,
    b: i32,
    at: [i32; 8],
}

/// The bits of a block on the inner side: `e` at its first pixel.
#[inline(always)]
fn inside(e: i32, a: i32, b: i32) -> u64 {
    use core::arch::x86_64::*;
    // The corners that lie farthest in and out.
    let (dx, dy) = (a * 7, b * 7);
    if e + dx.min(0) + dy.min(0) >= 0 {
        return ALL;
    }
    if e + dx.max(0) + dy.max(0) < 0 {
        return 0;
    }
    // SAFETY: SSE2 is part of x86-64.
    unsafe {
        let mut low = _mm_add_epi32(_mm_set1_epi32(e), _mm_setr_epi32(0, a, a * 2, a * 3));
        let mut high = _mm_add_epi32(low, _mm_set1_epi32(a * 4));
        let down = _mm_set1_epi32(b);
        let mut out = 0;
        for y in 0..8 {
            let bits = _mm_movemask_ps(_mm_castsi128_ps(low)) | _mm_movemask_ps(_mm_castsi128_ps(high)) << 4;
            out |= (bits as u64) << (y * 8);
            low = _mm_add_epi32(low, down);
            high = _mm_add_epi32(high, down);
        }
        !out
    }
}

/// Goes through the blocks of the bin at pixel (`bx`, `by`) that the
/// primitive covers: `f(x, y, masks)`, one mask a sample.
pub fn blocks(p: &Plan, prim: &Prim, bx: i32, by: i32, mut f: impl FnMut(i32, i32, &mut [u64; 8])) {
    let view = &p.views[prim.view as usize];
    let a = prim.area;
    let area = [a[0].max(bx), a[1].max(by), a[2].min(bx + BIN), a[3].min(by + BIN)];
    if area[0] >= area[2] || area[1] >= area[3] {
        return;
    }
    let n = p.samples;
    let o = offsets(n as u32);
    let mut walk = |cover: &mut dyn FnMut(i32, i32, &mut [u64; 8])| {
        for y in (area[1] & !7..area[3]).step_by(8) {
            for x in (area[0] & !7..area[2]).step_by(8) {
                let mut masks = [0; 8];
                let w = window(area[0] - x, area[1] - y, area[2] - x, area[3] - y);
                masks[..n].fill(w);
                cover(x, y, &mut masks);
                if let Some(first) = &view.first {
                    for (m, first) in masks[..n].iter_mut().zip(first) {
                        *m &= window(first[0] - x, first[1] - y, BLOCK, BLOCK);
                    }
                }
                for (s, m) in masks[..n].iter_mut().enumerate() {
                    if p.mask & 1 << s == 0 {
                        *m = 0;
                    }
                }
                if masks[..n].iter().any(|&m| m != 0) {
                    f(x, y, &mut masks);
                }
            }
        }
    };
    match &prim.shape {
        Shape::Triangle(edges) => {
            let mut local = [Local::default(); 3];
            let mut count = 0;
            for e in edges {
                match narrow(e, bx - prim.at[0], by - prim.at[1], &o, n) {
                    Side::Out => return,
                    Side::In => {}
                    Side::Across(l) => {
                        local[count] = l;
                        count += 1;
                    }
                }
            }
            walk(&mut |x, y, masks| {
                for e in &local[..count] {
                    let step = e.a * (x - bx) + e.b * (y - by);
                    for (s, m) in masks[..n].iter_mut().enumerate() {
                        if *m != 0 {
                            *m &= inside(e.at[s] + step, e.a, e.b);
                        }
                    }
                }
            });
        }
        Shape::Rect([x0, y0, x1, y1]) => walk(&mut |x, y, masks| {
            for (m, [ox, oy]) in masks[..n].iter_mut().zip(o) {
                // The first pixel whose sample is not before `v`.
                let from = |v: i32, o: i32| -((o - v) >> 8);
                *m &= window(from(*x0, ox) - x, from(*y0, oy) - y, from(*x1, ox) - x, from(*y1, oy) - y);
            }
        }),
        Shape::Line(l) => {
            let bits = diamonds(l, area, bx, by);
            walk(&mut |x, y, masks| {
                let mut m = 0;
                for row in 0..8 {
                    let y = y - by + row;
                    m |= (bits[y as usize] >> (x - bx) & 0xff) << (row * 8);
                }
                masks[..n].iter_mut().for_each(|k| *k &= m);
            });
        }
    }
}

enum Side {
    Out,
    In,
    Across(Local),
}

/// An edge in the bin `x`, `y` pixels from the reference pixel.
fn narrow(e: &Edge, x: i32, y: i32, o: &[[i32; 2]; 8], n: usize) -> Side {
    let (a, b) = (e.a as i64, e.b as i64);
    let corner = e.c + 256 * (a * x as i64 + b * y as i64);
    let far = (BIN - 1) as i64;
    let (least, most) = ((a * far).min(0) + (b * far).min(0), (a * far).max(0) + (b * far).max(0));
    let at: [i64; 8] = core::array::from_fn(|s| (corner + a * o[s][0] as i64 + b * o[s][1] as i64) >> 8);
    if at[..n].iter().all(|&v| v + most < 0) {
        return Side::Out;
    }
    if at[..n].iter().all(|&v| v + least >= 0) {
        return Side::In;
    }
    Side::Across(Local { a: e.a, b: e.b, at: at.map(|v| v as i32) })
}

/// Whether the bin at pixel (`bx`, `by`) can hold anything of a triangle.
pub fn touches(p: &Plan, prim: &Prim, bx: i32, by: i32) -> bool {
    let Shape::Triangle(edges) = &prim.shape else { return true };
    let o = offsets(p.samples as u32);
    !edges.iter().any(|e| matches!(narrow(e, bx - prim.at[0], by - prim.at[1], &o, p.samples), Side::Out))
}

/// The pixels of a bin that a line leaves through their diamond, a word of
/// bits a row. A diamond is what lies less than half a pixel from the centre,
/// |x| + |y|, with a part of its border (see [`leaves`]).
fn diamonds(l: &[i32; 4], area: [i32; 4], bx: i32, by: i32) -> [u64; 64] {
    let mut rows = [0; 64];
    let [x0, y0, x1, y1] = l.map(|v| v as i64);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let steep = dy.abs() > dx.abs();
    // Along the longer axis a pixel's diamond can only be met where the line,
    // drawn on, passes its centre at most half a pixel away.
    let (from, to) = if steep { (area[1], area[3]) } else { (area[0], area[2]) };
    for m in from..to {
        let c = m as i64 * 256 + 128;
        let at = if steep { x0 + (dx * (c - y0)).div_euclid(dy) } else { y0 + (dy * (c - x0)).div_euclid(dx) };
        let near = (at >> 8) as i32;
        for k in near - 1..=near + 1 {
            let (x, y) = if steep { (k, m) } else { (m, k) };
            if x < area[0] || y < area[1] || x >= area[2] || y >= area[3] {
                continue;
            }
            let (cx, cy) = (x as i64 * 256 + 128, y as i64 * 256 + 128);
            if leaves([x0 - cx, y0 - cy], [x1 - cx, y1 - cy], steep) {
                rows[(y - by) as usize] |= 1 << (x - bx);
            }
        }
    }
    rows
}

/// Whether the way from `from` to `to` meets the diamond around 0 and leaves
/// it. In `s = x + y` and `d = x - y` the diamond is a square of 128 to each
/// side. The two lower sides and the lower corner belong to it, and for a
/// line that is more upright than flat the right corner. An end on the
/// opposite corner is taken as inside too, as WARP does.
fn leaves(from: [i64; 2], to: [i64; 2], steep: bool) -> bool {
    let turn = |[x, y]: [i64; 2]| [x + y, x - y];
    let (a, b) = (turn(from), turn(to));
    let within = |v: [i64; 2]| (v[0] > -128 && v[0] <= 128 && v[1] >= -128 && v[1] < 128) || steep && v == [128, 128];
    // The corner a line just passes through: the lower one, or the right one.
    let corner = if steep { [128, 128] } else { [128, -128] };
    if within(b) || b == corner.map(|v: i64| -v) {
        return ends_drawn(from, to, steep);
    }
    if within(a) {
        return true;
    }
    let step = [b[0] - a[0], b[1] - a[1]];
    let rest = [corner[0] - a[0], corner[1] - a[1]];
    let between = |i: usize| if step[i] == 0 { rest[i] == 0 } else { (rest[i] * step[i].signum()) > 0 && rest[i].abs() < step[i].abs() };
    if rest[0] * step[1] == rest[1] * step[0] && between(0) && between(1) {
        return true;
    }
    // The part of the way 0..1 inside the square, as fractions with a
    // positive lower half.
    let (mut lo, mut hi) = ((0i64, 1i64), (1i64, 1i64));
    let less = |x: (i64, i64), y: (i64, i64)| (x.0 as i128 * y.1 as i128) < y.0 as i128 * x.1 as i128;
    for i in 0..2 {
        if step[i] == 0 {
            if a[i].abs() >= 128 {
                return false;
            }
            continue;
        }
        let (d, a) = (step[i].abs(), a[i] * step[i].signum());
        let (enter, leave) = ((-128 - a, d), (128 - a, d));
        if less(lo, enter) {
            lo = enter;
        }
        if less(leave, hi) {
            hi = leave;
        }
    }
    less(lo, hi)
}

/// The pixel a line ends in, though it does not leave its diamond: by the
/// rule it is not drawn. WARP draws it where the line, drawn on, meets the
/// pixel's middle (across the shorter axis) between the diamond's corner on
/// the side it comes from and the centre. That was measured, end by end.
fn ends_drawn(from: [i64; 2], to: [i64; 2], steep: bool) -> bool {
    let (long, short) = if steep { (1, 0) } else { (0, 1) };
    let (dl, ds) = (to[long] - from[long], to[short] - from[short]);
    // Both axes turned so that the line grows along them.
    let (l, s) = (to[long] * dl.signum(), to[short] * ds.signum());
    let (dl, ds) = (dl.abs(), ds.abs());
    // Above the centre's column, times the length: s - l * ds / dl.
    let at = s * dl - l * ds;
    at > 0 && at < 128 * ds
}
