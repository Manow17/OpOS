//! Rectangles: `[x0, x1) x [y0, y1)` in pixels.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: 0, y0: 0, x1: 0, y1: 0 };

    /// The rectangle at (x, y) of size w x h (negative sizes give an empty one).
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x0: x, y0: y, x1: x.saturating_add(if w > 0 { w } else { 0 }), y1: y.saturating_add(if h > 0 { h } else { 0 }) }
    }

    pub const fn from_edges(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// (At most `i32::MAX`, however far its edges are apart.)
    pub const fn width(&self) -> i32 {
        if self.x1 > self.x0 { self.x1.saturating_sub(self.x0) } else { 0 }
    }

    pub const fn height(&self) -> i32 {
        if self.y1 > self.y0 { self.y1.saturating_sub(self.y0) } else { 0 }
    }

    pub const fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// Pixels covered.
    pub const fn area(&self) -> u64 {
        self.width() as u64 * self.height() as u64
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) };
        if r.is_empty() { Rect::EMPTY } else { r }
    }

    pub fn overlaps(&self, o: &Rect) -> bool {
        !self.is_empty() && !o.is_empty() && self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    /// True if `o` lies inside `self` (an empty `o` always does).
    pub fn contains(&self, o: &Rect) -> bool {
        o.is_empty() || (o.x0 >= self.x0 && o.x1 <= self.x1 && o.y0 >= self.y0 && o.y1 <= self.y1)
    }

    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    /// The smallest rectangle holding both (an empty one is ignored).
    pub fn bounds(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }

    /// Grown by `d` on every side (shrunk for a negative `d`).
    pub fn inflate(&self, d: i32) -> Rect {
        let r = Rect { x0: self.x0 - d, y0: self.y0 - d, x1: self.x1 + d, y1: self.y1 + d };
        if r.is_empty() { Rect::EMPTY } else { r }
    }

    /// `self` minus `o`: up to four disjoint pieces, passed to `out`.
    pub fn subtract(&self, o: &Rect, mut out: impl FnMut(Rect)) {
        if !self.overlaps(o) {
            if !self.is_empty() {
                out(*self);
            }
            return;
        }
        // Full-width bands above and below, then the left and right parts
        // of the middle band.
        if o.y0 > self.y0 {
            out(Rect { x0: self.x0, y0: self.y0, x1: self.x1, y1: o.y0 });
        }
        if o.y1 < self.y1 {
            out(Rect { x0: self.x0, y0: o.y1, x1: self.x1, y1: self.y1 });
        }
        let (my0, my1) = (self.y0.max(o.y0), self.y1.min(o.y1));
        if o.x0 > self.x0 {
            out(Rect { x0: self.x0, y0: my0, x1: o.x0, y1: my1 });
        }
        if o.x1 < self.x1 {
            out(Rect { x0: o.x1, y0: my0, x1: self.x1, y1: my1 });
        }
    }
}
