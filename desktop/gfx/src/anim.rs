//! Animations timed by the frame clock.
//!
//! An animation runs for a whole number of frames from the frame it
//! starts at; its progress at a frame is a fraction in 16.16 fixed point
//! (`0..=ONE`), shaped by an easing curve. Everything is integer
//! arithmetic on frame numbers, never on time, so frame `n` of an
//! animation looks the same on every run (screenshots can be compared).
//!
//! The curves are the usual cubic ones: `OutCubic` starts fast and settles
//! (things arriving: windows opening), `InCubic` starts slowly and leaves
//! fast (things going: windows closing, minimizing), `InOutCubic` does
//! both (things moving from one place to another).

use crate::rect::Rect;

/// 1.0 in 16.16 fixed point.
pub const ONE: u32 = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ease {
    Linear,
    InCubic,
    OutCubic,
    InOutCubic,
}

/// `t^3` for `t` in `0..=ONE`.
#[inline]
fn cube(t: u32) -> u32 {
    let t = u64::from(t);
    ((((t * t) >> 16) * t) >> 16) as u32
}

/// The curve at `t` (`0..=ONE`); 0 at 0 and ONE at ONE.
pub fn ease(e: Ease, t: u32) -> u32 {
    let t = t.min(ONE);
    match e {
        Ease::Linear => t,
        Ease::InCubic => cube(t),
        Ease::OutCubic => ONE - cube(ONE - t),
        Ease::InOutCubic => {
            if t < ONE / 2 {
                4 * cube(t)
            } else {
                ONE - 4 * cube(ONE - t)
            }
        }
    }
}

/// An animation of `frames` frames starting at frame `start`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Anim {
    pub start: u64,
    pub frames: u32,
    pub ease: Ease,
}

impl Anim {
    pub fn new(start: u64, frames: u32, ease: Ease) -> Anim {
        Anim { start, frames: frames.max(1), ease }
    }

    /// The eased progress at `frame` (0 up to the start, ONE from the
    /// last frame on).
    pub fn at(&self, frame: u64) -> u32 {
        let f = frame.saturating_sub(self.start).min(u64::from(self.frames));
        ease(self.ease, (f * u64::from(ONE) / u64::from(self.frames)) as u32)
    }

    /// Whether `frame` is the animation's last frame or after it.
    pub fn done(&self, frame: u64) -> bool {
        frame >= self.start + u64::from(self.frames)
    }
}

/// `a` to `b` by `t` (`0..=ONE`), rounded.
pub fn mix(a: i32, b: i32, t: u32) -> i32 {
    let d = i64::from(b) - i64::from(a);
    a + ((d * i64::from(t) + i64::from(ONE / 2)).div_euclid(i64::from(ONE))) as i32
}

/// Each edge of `a` moved towards `b` by `t`.
pub fn mix_rect(a: Rect, b: Rect, t: u32) -> Rect {
    Rect::from_edges(mix(a.x0, b.x0, t), mix(a.y0, b.y0, t), mix(a.x1, b.x1, t), mix(a.y1, b.y1, t))
}

/// `r` scaled by `s` (`ONE` is its own size) about the point `(cx, cy)`.
pub fn scale_about(r: Rect, s: u32, cx: i32, cy: i32) -> Rect {
    let f = |v: i32, c: i32| c + ((i64::from(v - c) * i64::from(s) + i64::from(ONE / 2)).div_euclid(i64::from(ONE))) as i32;
    Rect::from_edges(f(r.x0, cx), f(r.y0, cy), f(r.x1, cx), f(r.y1, cy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_end_at_one_and_never_go_back() {
        for e in [Ease::Linear, Ease::InCubic, Ease::OutCubic, Ease::InOutCubic] {
            assert_eq!(ease(e, 0), 0, "{e:?}");
            assert_eq!(ease(e, ONE), ONE, "{e:?}");
            let mut last = 0;
            for t in (0..=ONE).step_by(97) {
                let v = ease(e, t);
                assert!(v >= last && v <= ONE, "{e:?} at {t}");
                last = v;
            }
        }
        // Out starts fast, in starts slowly; in-out is symmetric.
        assert!(ease(Ease::OutCubic, ONE / 4) > ONE / 2);
        assert!(ease(Ease::InCubic, ONE / 4) < ONE / 16);
        assert_eq!(ease(Ease::InOutCubic, ONE / 2), ONE / 2);
        for t in (0..=ONE / 2).step_by(331) {
            let (a, b) = (ease(Ease::InOutCubic, t), ease(Ease::InOutCubic, ONE - t));
            assert!((i64::from(a) + i64::from(b) - i64::from(ONE)).abs() <= 1, "{t}: {a} + {b}");
        }
    }

    #[test]
    fn animations_go_by_frame_numbers() {
        let a = Anim::new(100, 10, Ease::Linear);
        assert_eq!(a.at(0), 0);
        assert_eq!(a.at(100), 0);
        assert_eq!(a.at(105), ONE / 2);
        assert_eq!(a.at(110), ONE);
        assert_eq!(a.at(500), ONE);
        assert!(!a.done(109));
        assert!(a.done(110));
        assert_eq!(mix(10, 20, ONE / 2), 15);
        assert_eq!(mix(20, 10, ONE / 4), 18); // 17.5 rounds up
        assert_eq!(mix(-5, 5, ONE), 5);
        let r = Rect::new(100, 100, 200, 100);
        assert_eq!(scale_about(r, ONE, 200, 150), r);
        assert_eq!(scale_about(r, ONE / 2, 200, 150), Rect::from_edges(150, 125, 250, 175));
        assert_eq!(mix_rect(r, Rect::new(0, 0, 10, 10), ONE), Rect::new(0, 0, 10, 10));
    }
}
