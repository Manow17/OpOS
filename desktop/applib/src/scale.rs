//! Showing an image in a window: the size that fits, shrinking by
//! averaging areas, and drawing over a background.
//!
//! **Scaling quality.** "Fit" never enlarges: an image that fits is shown
//! at 100 %, pixel for pixel. A larger one is shrunk by area averaging (a
//! box filter of exactly the shrink's size): each pixel of the result is
//! the mean of the part of the image it covers, every source pixel
//! weighted by how much of it falls inside, in premultiplied alpha (so
//! transparent pixels add no colour). The weights are exact integers and
//! the result is rounded once, so a flat colour stays exactly that colour
//! and halving averages each 2 × 2 block. Unlike bilinear sampling (what
//! the compositor's scaled layers use for animations) every source pixel
//! counts, so fine detail and lines do not shimmer or vanish; unlike a
//! wider filter (Lanczos) nothing rings or sharpens. It costs one pass
//! over the image each time the size changes.

use alloc::vec;
use alloc::vec::Vec;

/// The size an image `iw` × `ih` is shown at to fit in `cw` × `ch`,
/// keeping its proportions: as it is if it fits (never larger), else as
/// large as fits, at least 1 × 1.
pub fn fit(iw: u32, ih: u32, cw: u32, ch: u32) -> (u32, u32) {
    if iw == 0 || ih == 0 {
        return (0, 0);
    }
    let (cw, ch) = (cw.max(1), ch.max(1));
    if iw <= cw && ih <= ch {
        return (iw, ih);
    }
    let round = |a: u32, b: u32, c: u32| ((u64::from(a) * u64::from(b) * 2 + u64::from(c)) / (2 * u64::from(c))).max(1) as u32;
    if u64::from(iw) * u64::from(ch) >= u64::from(ih) * u64::from(cw) { (cw, round(ih, cw, iw).min(ch)) } else { (round(iw, ch, ih).min(cw), ch) }
}

/// The zoom in percent of an image `iw` wide shown `dw` wide (rounded,
/// at least 1).
pub fn percent(dw: u32, iw: u32) -> u32 {
    if iw == 0 {
        return 100;
    }
    ((u64::from(dw) * 200 + u64::from(iw)) / (2 * u64::from(iw))).max(1) as u32
}

/// Where source pixel `i` (of `n`) falls among `m` (not more) result
/// pixels: the first it covers, and how much of it falls in that one and
/// in the next, in units where a source pixel is `m` wide and a result
/// pixel `n`.
fn split(i: u32, n: u32, m: u32) -> (usize, u64, u64) {
    let start = u64::from(i) * u64::from(m);
    let first = start / u64::from(n);
    let end_first = (first + 1) * u64::from(n);
    let w0 = (end_first - start).min(u64::from(m));
    (first as usize, w0, u64::from(m) - w0)
}

/// Shrinks premultiplied pixels (0xAARRGGBB, rows top-down) of `sw` ×
/// `sh` to `dw` × `dh` (each at most the source's, at least 1) by
/// averaging areas (see the module).
pub fn shrink(src: &[u32], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u32> {
    assert!(dw >= 1 && dh >= 1 && dw <= sw && dh <= sh && src.len() >= (sw * sh) as usize);
    if dw == sw && dh == sh {
        return src[..(sw * sh) as usize].to_vec();
    }
    let (w, h) = (dw as usize, dh as usize);
    let cols: Vec<(usize, u64, u64)> = (0..sw).map(|i| split(i, sw, dw)).collect();
    let mut out = vec![0u32; w * h];
    // One source row reduced across: four channels per result column,
    // each the sum of channel × weight (weights add up to sw).
    let mut row = vec![0u64; w * 4];
    // The result row being summed and the next one.
    let mut cur = vec![0u64; w * 4];
    let mut next = vec![0u64; w * 4];
    let mut y_cur = 0usize;
    let denom = u64::from(sw) * u64::from(sh);
    for j in 0..sh {
        row.iter_mut().for_each(|v| *v = 0);
        let line = &src[(j * sw) as usize..((j + 1) * sw) as usize];
        for (p, &(x, w0, w1)) in line.iter().zip(&cols) {
            for c in 0..4 {
                let v = u64::from((p >> (8 * c)) & 0xFF);
                row[x * 4 + c] += v * w0;
                if w1 != 0 {
                    row[(x + 1) * 4 + c] += v * w1;
                }
            }
        }
        let (_, v0, v1) = split(j, sh, dh);
        for k in 0..w * 4 {
            cur[k] += row[k] * v0;
            if v1 != 0 {
                next[k] += row[k] * v1;
            }
        }
        // The result row is whole once the source has reached its end.
        if u64::from(j + 1) * u64::from(dh) >= (y_cur as u64 + 1) * u64::from(sh) {
            for x in 0..w {
                let mut p = 0u32;
                for c in 0..4 {
                    let v = (cur[x * 4 + c] + denom / 2) / denom;
                    p |= (v.min(255) as u32) << (8 * c);
                }
                out[y_cur * w + x] = p;
            }
            core::mem::swap(&mut cur, &mut next);
            next.iter_mut().for_each(|v| *v = 0);
            y_cur += 1;
            if y_cur == h {
                break;
            }
        }
    }
    out
}

/// `s` (premultiplied) over the opaque `d`: s + d × (255 − alpha) / 255,
/// each channel rounded.
pub fn over_pixel(s: u32, d: u32) -> u32 {
    let a = s >> 24;
    if a == 255 {
        return s;
    }
    let k = 255 - a;
    let mut out = 0xFF00_0000;
    for c in 0..3 {
        let sc = (s >> (8 * c)) & 0xFF;
        let dc = (d >> (8 * c)) & 0xFF;
        out |= (sc + (dc * k + 127) / 255).min(255) << (8 * c);
    }
    out
}

/// Draws premultiplied `img` (`iw` × `ih`) over the opaque `dst` (`w` ×
/// `h`) with its top-left corner at (x, y), which may be outside: what
/// falls outside `dst` is cut.
pub fn draw_over(dst: &mut [u32], w: u32, h: u32, img: &[u32], iw: u32, ih: u32, x: i32, y: i32) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + iw as i32).min(w as i32);
    let y1 = (y + ih as i32).min(h as i32);
    for dy in y0..y1 {
        let srow = ((dy - y) as u32 * iw) as usize;
        let drow = (dy as u32 * w) as usize;
        for dx in x0..x1 {
            let s = img[srow + (dx - x) as usize];
            let d = &mut dst[drow + dx as usize];
            *d = over_pixel(s, *d);
        }
    }
}

/// Fills `r` (`[x0, y0, x1, y1]`, cut to `dst`) of the opaque `dst` (`w`
/// wide, `h` high) with squares of `size` pixels in two colours, counted
/// from `r`'s corner: the background a transparent image is shown over.
pub fn checker(dst: &mut [u32], w: u32, h: u32, r: [i32; 4], size: u32, light: u32, dark: u32) {
    let size = size.max(1) as i32;
    for y in r[1].max(0)..r[3].min(h as i32) {
        for x in r[0].max(0)..r[2].min(w as i32) {
            let odd = (((x - r[0]) / size) + ((y - r[1]) / size)) & 1 == 1;
            dst[(y as u32 * w + x as u32) as usize] = if odd { dark } else { light };
        }
    }
}
