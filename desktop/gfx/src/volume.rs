//! What the desktop draws volumes with: the speaker and the slider (the
//! dock's panel, the on-screen level and Settings' Sound page).
//!
//! Colours are straight `0xAARRGGBB`; shapes are measured in integers as
//! in [`crate::paint`], so a volume always looks the same.

use crate::image::Image;
use crate::paint::{self, Mask, UNIT};
use crate::rect::Rect;

/// The shapes of the speaker are laid out on a square this wide.
const GRID: i64 = 1024;

/// Draws the speaker, `size` pixels square, at `(x, y)`: its body and as
/// many of its three waves as `waves` says, the others faint; muted, a
/// cross instead of the waves.
pub fn speaker(img: &mut Image, x: i32, y: i32, size: u32, waves: u32, muted: bool, color: u32) {
    let part = |inside: &dyn Fn(i64, i64) -> bool| {
        let full = i64::from(size.max(1)) * UNIT;
        Mask::of(size, size, |px, py| inside(px * GRID / full, py * GRID / full))
    };
    let lit = part(&|u, v| body(u, v) || if muted { cross(u, v) } else { (0..waves.min(3)).any(|k| wave(u, v, k)) });
    paint::blend_mask(img, x, y, &lit, paint::tint(color, 255));
    if !muted && waves < 3 {
        let faint = part(&|u, v| (waves..3).any(|k| wave(u, v, k)));
        paint::blend_mask(img, x, y, &faint, paint::tint(color, 72));
    }
}

/// The magnet and the cone, which opens to the right.
fn body(u: i64, v: i64) -> bool {
    let dv = (v - GRID / 2).abs();
    match u {
        60..230 => dv <= 140,
        230..440 => dv <= 140 + (u - 230) * 190 / 210,
        _ => false,
    }
}

/// Wave `k` (0 the innermost): a quarter of a ring around the cone.
fn wave(u: i64, v: i64, k: u32) -> bool {
    let (du, dv) = (u - 380, v - GRID / 2);
    let r = 215 + 150 * i64::from(k);
    let d = du * du + dv * dv;
    du > 0 && dv.abs() <= du && d >= (r - 36) * (r - 36) && d <= (r + 36) * (r + 36)
}

fn cross(u: i64, v: i64) -> bool {
    let (du, dv) = (u - 745, v - GRID / 2);
    // Along either diagonal (both sums are longer by the root of 2).
    let (a, b) = ((du + dv).abs(), (du - dv).abs());
    (a <= 56 && b <= 290) || (b <= 56 && a <= 290)
}

/// A slider's colours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SliderLook {
    /// The groove, and the part of it below the value.
    pub groove: u32,
    pub fill: u32,
    /// The thumb's face, its rim, and the dot in it.
    pub thumb: u32,
    pub thumb_rim: u32,
    pub dot: u32,
}

/// The thumb's width and height; a slider is at least this high.
pub const THUMB: i32 = 18;
const GROOVE: i32 = 4;

/// Where the middle of the thumb is in slider `r` at `percent`.
fn thumb_x(r: Rect, percent: u32) -> i32 {
    r.x0 + THUMB / 2 + ((r.width() - THUMB) * percent.min(100) as i32 + 50) / 100
}

/// The percent a press at `x` means in slider `r`.
pub fn slider_at(r: Rect, x: i32) -> u32 {
    let room = (r.width() - THUMB).max(1);
    let at = (x - r.x0 - THUMB / 2).clamp(0, room);
    ((at * 200 + room) / (2 * room)) as u32
}

/// Draws slider `r` at `percent`, its dot larger while it is `hot`
/// (under the cursor or dragged).
pub fn slider(img: &mut Image, r: Rect, percent: u32, hot: bool, look: &SliderLook) {
    let mid = r.y0 + r.height() / 2;
    let x = thumb_x(r, percent);
    let groove = Rect::new(r.x0, mid - GROOVE / 2, r.width(), GROOVE);
    paint::fill_round(img, groove, 2, paint::tint(look.groove, 255));
    paint::fill_round(img, Rect::from_edges(r.x0, groove.y0, x, groove.y1), 2, paint::tint(look.fill, 255));
    let mut disc = |d: i32, color: u32| {
        paint::fill_round(img, Rect::new(x - d / 2, mid - d / 2, d, d), d as u32 / 2, paint::tint(color, 255));
    };
    disc(THUMB, look.thumb_rim);
    disc(THUMB - 2, look.thumb);
    disc(if hot { 12 } else { 10 }, look.dot);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: SliderLook = SliderLook { groove: 0xFF40_4040, fill: 0xFF4C_8DFF, thumb: 0xFFFF_FFFF, thumb_rim: 0xFF80_8080, dot: 0xFF4C_8DFF };

    #[test]
    fn a_press_on_the_thumb_means_its_percent() {
        for w in [118, 119, 196, 218, 400] {
            let r = Rect::new(37, 5, w, THUMB);
            for p in 0..=100 {
                assert_eq!(slider_at(r, thumb_x(r, p)), p, "width {w}");
            }
            assert_eq!((slider_at(r, -500), slider_at(r, 5000)), (0, 100));
        }
    }

    #[test]
    fn a_slider_without_room_does_not_fail() {
        let mut img = Image::new(8, 8, 0);
        for w in 0..THUMB + 2 {
            let r = Rect::new(0, 0, w, 4);
            slider(&mut img, r, 50, true, &LOOK);
            assert!(slider_at(r, 3) <= 100);
        }
    }

    #[test]
    fn the_groove_is_filled_up_to_the_thumb() {
        let mut img = Image::new(200, 20, 0xFF00_0000);
        let r = Rect::new(0, 0, 200, 20);
        slider(&mut img, r, 50, false, &LOOK);
        assert_eq!(img.get(40, 10), LOOK.fill);
        assert_eq!(img.get(160, 10), LOOK.groove);
        assert_eq!(img.get(100, 10), LOOK.dot);
        assert_eq!(img.get(40, 2), 0xFF00_0000);
    }

    /// How much ink the speaker leaves.
    fn ink(waves: u32, muted: bool) -> u64 {
        let mut img = Image::new(22, 22, 0xFF00_0000);
        speaker(&mut img, 0, 0, 22, waves, muted, 0xFFFF_FFFF);
        img.pixels.iter().map(|p| u64::from(p & 0xFF)).sum()
    }

    #[test]
    fn each_wave_adds_to_the_speaker_and_a_muted_one_has_none() {
        assert!(ink(0, false) < ink(1, false) && ink(1, false) < ink(2, false) && ink(2, false) < ink(3, false));
        assert_eq!(ink(3, false), ink(9, false));
        assert_eq!(ink(0, true), ink(3, true));
        assert_ne!(ink(0, true), ink(0, false));
    }

    #[test]
    fn the_speaker_stays_in_its_square() {
        let mut img = Image::new(40, 40, 0);
        speaker(&mut img, 9, 9, 22, 3, false, 0xFFFF_FFFF);
        for y in 0..40 {
            for x in 0..40 {
                assert!((9..31).contains(&x) && (9..31).contains(&y) || img.get(x, y) == 0);
            }
        }
    }
}
