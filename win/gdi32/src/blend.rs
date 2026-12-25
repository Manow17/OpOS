//! GdiAlphaBlend and GdiTransparentBlt (msimg32's AlphaBlend and
//! TransparentBlt).
//!
//! Measured on Windows 11 (win/tests/c/gdiblend.c), every value of source,
//! destination and alpha: products are divided by 255 and rounded to the
//! nearest. With a constant alpha `a` a channel becomes `(s * a + d * (255 -
//! a)) / 255`, rounded once. With the source's own alpha a pixel of alpha 0
//! leaves the destination alone; else the source (first multiplied by the
//! constant alpha) is added to `d * (255 - alpha) / 255` as one 32-bit
//! number, so a colour brighter than its alpha carries into the next channel.
//! A pixel of alpha 255 under a constant alpha is blended by the constant.
//! The top byte is a channel like the others; bitmaps without one count as
//! opaque. Pixels are repeated and left out as StretchBlt does with
//! COLORONCOLOR, whatever the stretch mode.
//!
//! Both want a source rectangle inside the source bitmap that does not touch
//! the destination, and no negative sizes (a transform may mirror). Into a
//! palette Windows goes through a coarser table; here the nearest colour is
//! taken.

use crate::blit::{Conv, Source};
use crate::dc::touched;
use crate::paint::{Paint, target};
use crate::place::Place;
use crate::state::*;
use crate::sys::{self, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
use opos_gdi::pixel::{self, Kind};
use opos_gdi::{Rect, rop};

/// v / 255 rounded to the nearest (v up to 255 * 255).
fn over_255(v: u32) -> u32 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// `f` of each channel of two pixels.
fn channels(a: u32, b: u32, f: impl Fn(u32, u32) -> u32) -> u32 {
    (0..32).step_by(8).fold(0, |v, k| v | f(a >> k & 0xFF, b >> k & 0xFF) << k)
}

/// Source pixel `s` over `d`, both with their alpha in the top byte.
fn blend(s: u32, d: u32, constant: u32, own_alpha: bool) -> u32 {
    let mixed = || channels(s, d, |s, d| over_255(s * constant + d * (255 - constant)));
    let scaled = |p: u32, by: u32| channels(p, 0, |c, _| over_255(c * by));
    match s >> 24 {
        _ if !own_alpha => mixed(),
        0 => d,
        255 if constant < 255 => mixed(),
        _ => {
            let s = if constant == 255 { s } else { scaled(s, constant) };
            s.wrapping_add(scaled(d, 255 - (s >> 24)))
        }
    }
}

/// The rectangles of a call, logical.
struct Rects {
    dst: [i32; 4],
    src: [i32; 4],
}

/// Runs `f` for a blit from `src` to `dst` that needs its whole source: with
/// the painter, the place, and the source's pixels. 0 (last error set) for
/// rectangles and DCs that cannot be.
fn from_whole(dst: usize, src: usize, r: &Rects, f: impl FnOnce(&Dc, &mut Paint, &Place, &Source, Rect) -> i32) -> i32 {
    with(|g| {
        let (done, bounds) = {
            let gi: &Gdi = g;
            let Some(ddc) = gi.dc(dst) else {
                sys::set_error(ERROR_INVALID_HANDLE);
                return 0;
            };
            let Some(sdc) = gi.dc(src) else { return 0 };
            let Some(s) = Source::of(gi, sdc) else { return 0 };
            let place = Place::new(&ddc.a.map(), r.dst[0], r.dst[1], r.dst[2], r.dst[3]);
            let Place::Upright { rect: from, flip: (false, false) } = Place::new(&sdc.a.map(), r.src[0], r.src[1], r.src[2], r.src[3]) else {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return 0;
            };
            let Some(t) = target(gi, ddc) else { return 1 };
            let inside = from.is_empty() || from.intersect(&s.room()) == from;
            let touching = s.bits.base == t.bits.base
                && match &place {
                    // (Through the DCs' origins: two DCs can share a surface.)
                    Place::Upright { rect, .. } => {
                        let from = from.offset(s.ox - t.ox, s.oy - t.oy);
                        !rect.intersect(&from).is_empty()
                    }
                    Place::Turned { .. } => true,
                };
            if !inside || touching {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return 0;
            }
            let mut p = Paint::new(t, &ddc.eff, rop::R2_COPYPEN);
            (f(ddc, &mut p, &place, &s, from), p.bounds)
        };
        touched(g, dst, bounds);
        done
    })
}

/// A 32-bit pixel, opaque if its bitmap has no alpha.
fn with_alpha(kind: Kind, pal: &[u32], v: u32) -> u32 {
    if kind == Kind::Rgb32 { v } else { 0xFF00_0000 | pixel::to_pixel(Kind::Rgb32, &[], pixel::to_color(kind, pal, v)) }
}

/// `function`: a BLENDFUNCTION (operation, flags, constant alpha, format).
#[unsafe(no_mangle)]
pub extern "system" fn GdiAlphaBlend(
    dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, function: u32,
) -> i32 {
    // The flags byte is ignored, as Windows does.
    let [operation, _, constant, format] = function.to_le_bytes();
    if operation != 0 || format > 1 || [w, h, sw, sh].iter().any(|&v| v < 0) {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if [w, h, sw, sh].contains(&0) {
        return 1;
    }
    let rects = Rects { dst: [x, y, w, h], src: [sx, sy, sw, sh] };
    from_whole(dst, src, &rects, |_, p, place, s, from| {
        let own_alpha = format == 1;
        if own_alpha && s.bits.kind != Kind::Rgb32 {
            sys::set_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        place.each(p, (from.width(), from.height()), |t, (x, y), (sx, sy)| {
            let Some(v) = s.pixel(from.left + sx, from.top + sy) else { return };
            let v = with_alpha(s.bits.kind, s.pal, v);
            let (x, y) = (x + t.ox, y + t.oy);
            // SAFETY: inside the clip, so inside the target.
            unsafe {
                let d = with_alpha(t.bits.kind, t.pal, t.bits.get(x, y));
                let v = blend(v, d, u32::from(constant), own_alpha);
                let v = if t.bits.kind == Kind::Rgb32 { v } else { t.px(pixel::to_color(Kind::Rgb32, &[], v)) };
                t.bits.put(x, y, v);
            }
        });
        1
    })
}

/// Copies the pixels that are not `key` (compared as the source bitmap can
/// show it); the top byte of 32-bit pixels becomes 0.
#[unsafe(no_mangle)]
pub extern "system" fn GdiTransparentBlt(
    dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, key: u32,
) -> i32 {
    if with(|g| g.dc(dst).is_none()) {
        sys::set_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    if [w, h, sw, sh].iter().any(|&v| v <= 0) {
        return 0;
    }
    let rects = Rects { dst: [x, y, w, h], src: [sx, sy, sw, sh] };
    from_whole(dst, src, &rects, |dc, p, place, s, from| {
        // A palette index is no colour here, and nothing is transparent.
        let key = (key >> 24 & 1 == 0).then(|| pixel::to_pixel(s.bits.kind, s.pal, key & 0xFF_FFFF));
        let mut conv = Conv::new(s.bits.kind, s.pal, p.t.bits.kind, p.t.pal, dc.a.text, dc.a.bk, s.bk);
        place.each(p, (from.width(), from.height()), |t, (x, y), (sx, sy)| {
            let Some(v) = s.pixel(from.left + sx, from.top + sy).map(|v| v & 0xFF_FFFF) else { return };
            if Some(v) != key {
                // SAFETY: inside the clip, so inside the target.
                unsafe { t.bits.put(x + t.ox, y + t.oy, conv.px(v)) };
            }
        });
        1
    })
}
