//! From logical to device coordinates: a DC's world transform (an XFORM)
//! and its page (window and viewport origins and extents) in one matrix.
//!
//! Measured on Windows 11 with whole and broken scales: a mapped coordinate
//! is rounded to the nearest pixel, halves up (also below zero); on the way
//! back the scaled part and the inverse matrix's offset are each rounded,
//! halves away from zero, and then added, so a round trip can be one unit
//! off.

use opos_gdi::Rect;

#[derive(Clone, Copy, PartialEq)]
pub struct Xform {
    pub m11: f64,
    pub m12: f64,
    pub m21: f64,
    pub m22: f64,
    pub dx: f64,
    pub dy: f64,
}

/// `v` rounded down.
pub fn floor(v: f64) -> i64 {
    let i = v as i64;
    if (i as f64) > v { i - 1 } else { i }
}

/// `v` rounded to the nearest whole number, halves up.
pub fn round(v: f64) -> i32 {
    floor(v + 0.5).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// `v` rounded to the nearest whole number, halves away from zero.
fn round_away(v: f64) -> i32 {
    if v < 0.0 { -round(-v) } else { round(v) }
}

impl Xform {
    pub const IDENTITY: Xform = Xform { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: 0.0, dy: 0.0 };

    /// An XFORM (six floats) from the caller.
    pub fn from_floats(v: [f32; 6]) -> Xform {
        let [m11, m12, m21, m22, dx, dy] = v.map(f64::from);
        Xform { m11, m12, m21, m22, dx, dy }
    }

    pub fn floats(&self) -> [f32; 6] {
        [self.m11, self.m12, self.m21, self.m22, self.dx, self.dy].map(|v| v as f32)
    }

    /// This transform, then `b`.
    pub fn then(&self, b: &Xform) -> Xform {
        Xform {
            m11: self.m11 * b.m11 + self.m12 * b.m21,
            m12: self.m11 * b.m12 + self.m12 * b.m22,
            m21: self.m21 * b.m11 + self.m22 * b.m21,
            m22: self.m21 * b.m12 + self.m22 * b.m22,
            dx: self.dx * b.m11 + self.dy * b.m21 + b.dx,
            dy: self.dx * b.m12 + self.dy * b.m22 + b.dy,
        }
    }

    pub fn determinant(&self) -> f64 {
        self.m11 * self.m22 - self.m12 * self.m21
    }

    /// The way back; None for a matrix that has none.
    pub fn inverse(&self) -> Option<Xform> {
        let d = self.determinant();
        if d == 0.0 {
            return None;
        }
        Some(Xform {
            m11: self.m22 / d,
            m12: -self.m12 / d,
            m21: -self.m21 / d,
            m22: self.m11 / d,
            dx: (self.m21 * self.dy - self.m22 * self.dx) / d,
            dy: (self.m12 * self.dx - self.m11 * self.dy) / d,
        })
    }

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.m11 + y * self.m21 + self.dx, x * self.m12 + y * self.m22 + self.dy)
    }

    /// The whole-pixel move this is, if it is nothing else.
    pub fn offset(&self) -> Option<(i32, i32)> {
        let whole = |v: f64| (v == f64::from(v as i32)).then_some(v as i32);
        if (self.m11, self.m12, self.m21, self.m22) != (1.0, 0.0, 0.0, 1.0) {
            return None;
        }
        Some((whole(self.dx)?, whole(self.dy)?))
    }

    /// Whether upright rectangles stay upright (no turning, no shearing).
    pub fn upright(&self) -> bool {
        self.m12 == 0.0 && self.m21 == 0.0
    }

    /// A logical point's pixel.
    pub fn point(&self, (x, y): (i32, i32)) -> (i32, i32) {
        if let Some((dx, dy)) = self.offset() {
            return (x.saturating_add(dx), y.saturating_add(dy));
        }
        let (u, v) = self.apply(f64::from(x), f64::from(y));
        (round(u), round(v))
    }

    /// A logical point in 1/16 pixel.
    pub fn fine(&self, (x, y): (i32, i32)) -> (i64, i64) {
        self.fine16((i64::from(x) * 16, i64::from(y) * 16))
    }

    /// A point in 1/16 logical unit, in 1/16 pixel.
    pub fn fine16(&self, (x, y): (i64, i64)) -> (i64, i64) {
        if let Some((dx, dy)) = self.offset() {
            return (x + i64::from(dx) * 16, y + i64::from(dy) * 16);
        }
        let (u, v) = self.apply(x as f64 / 16.0, y as f64 / 16.0);
        (floor(u * 16.0 + 0.5), floor(v * 16.0 + 0.5))
    }

    /// The pixels of a logical rectangle (of an upright transform), put in
    /// order.
    pub fn rect(&self, r: &Rect) -> Rect {
        let (l, t) = self.point((r.left, r.top));
        let (r, b) = self.point((r.right, r.bottom));
        Rect::new(l, t, r, b).ordered()
    }

    /// The corners of a logical rectangle in 1/16 pixel, in order round it.
    pub fn corners(&self, r: &Rect) -> [(i64, i64); 4] {
        [(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)].map(|p| self.fine(p))
    }

    /// The logical point of a pixel, for this transform's inverse.
    pub fn back(&self, (x, y): (i32, i32)) -> (i32, i32) {
        if self.offset().is_some() {
            return self.point((x, y));
        }
        let (u, v) = Xform { dx: 0.0, dy: 0.0, ..*self }.apply(f64::from(x), f64::from(y));
        (round_away(u).saturating_add(round_away(self.dx)), round_away(v).saturating_add(round_away(self.dy)))
    }

    /// How much longer a line along x and a line along y become.
    pub fn scale(&self) -> (f64, f64) {
        if self.upright() {
            return (magnitude(self.m11), magnitude(self.m22));
        }
        (sqrt(self.m11 * self.m11 + self.m12 * self.m12), sqrt(self.m21 * self.m21 + self.m22 * self.m22))
    }

    /// A length that has no direction (a pen's width), in pixels.
    pub fn length(&self, v: i32) -> i32 {
        if self.offset().is_some() {
            return v;
        }
        round(f64::from(v) * sqrt(magnitude(self.determinant())))
    }
}

pub fn magnitude(v: f64) -> f64 {
    if v < 0.0 { -v } else { v }
}

pub fn sqrt(v: f64) -> f64 {
    use core::arch::x86_64::{_mm_cvtsd_f64, _mm_set_sd, _mm_sqrt_sd};
    // SAFETY: SSE2 is part of x86-64.
    unsafe {
        let v = _mm_set_sd(v);
        _mm_cvtsd_f64(_mm_sqrt_sd(v, v))
    }
}
