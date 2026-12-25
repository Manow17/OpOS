//! Regions: sets of disjoint rectangles.
//!
//! The compositor's damage is a region of the screen. Rectangles are kept
//! disjoint, so drawing every rectangle of a region touches each pixel
//! once. Neighbours that line up exactly are merged. When a region holds
//! more than its limit, pairs of rectangles are replaced by their bounding
//! box (the pair that adds the least area first): the region then covers
//! a little more than was asked, which for damage only means redrawing a
//! few pixels more.

use crate::rect::Rect;
use alloc::vec::Vec;

/// Rectangles a region keeps before it starts merging.
pub const DEFAULT_LIMIT: usize = 32;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Region {
    rects: Vec<Rect>,
    limit: usize,
}

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

impl Region {
    pub const fn new() -> Region {
        Region { rects: Vec::new(), limit: DEFAULT_LIMIT }
    }

    /// A region that keeps at most `limit` rectangles (at least 1).
    pub fn with_limit(limit: usize) -> Region {
        Region { rects: Vec::new(), limit: limit.max(1) }
    }

    pub fn from_rect(r: Rect) -> Region {
        let mut g = Region::new();
        g.add(r);
        g
    }

    /// Exactly these rectangles, however many, which must not overlap.
    pub fn exactly(mut rects: Vec<Rect>) -> Region {
        rects.retain(|r| !r.is_empty());
        Region { rects, limit: usize::MAX }
    }

    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }

    /// Pixels covered.
    pub fn area(&self) -> u64 {
        self.rects.iter().map(Rect::area).sum()
    }

    pub fn bounds(&self) -> Rect {
        self.rects.iter().fold(Rect::EMPTY, |b, r| b.bounds(r))
    }

    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        self.rects.iter().any(|r| r.contains_point(x, y))
    }

    /// Adds `r` (union).
    pub fn add(&mut self, r: Rect) {
        if r.is_empty() || self.rects.iter().any(|e| e.contains(&r)) {
            return;
        }
        self.rects.retain(|e| !r.contains(e));
        let mut pieces = Vec::new();
        pieces.push(r);
        for e in &self.rects {
            if !pieces.iter().any(|p| p.overlaps(e)) {
                continue;
            }
            let mut next = Vec::with_capacity(pieces.len() + 3);
            for p in &pieces {
                p.subtract(e, |q| next.push(q));
            }
            pieces = next;
        }
        self.rects.extend(pieces);
        self.coalesce();
        self.reduce();
    }

    /// Adds every rectangle of `o`.
    pub fn add_region(&mut self, o: &Region) {
        for r in &o.rects {
            self.add(*r);
        }
    }

    /// Removes `r` (difference).
    pub fn subtract(&mut self, r: Rect) {
        if r.is_empty() || !self.rects.iter().any(|e| e.overlaps(&r)) {
            return;
        }
        let mut out = Vec::with_capacity(self.rects.len() + 4);
        for e in &self.rects {
            e.subtract(&r, |q| out.push(q));
        }
        self.rects = out;
        self.coalesce();
        self.reduce();
    }

    /// Keeps only what lies inside `r`.
    pub fn clip(&mut self, r: Rect) {
        self.rects = self.rects.iter().map(|e| e.intersect(&r)).filter(|e| !e.is_empty()).collect();
    }

    /// Merges neighbours that share a whole edge (no pixel is added).
    fn coalesce(&mut self) {
        loop {
            let mut merged = false;
            'outer: for i in 0..self.rects.len() {
                for j in i + 1..self.rects.len() {
                    let (a, b) = (self.rects[i], self.rects[j]);
                    let joined = if a.x0 == b.x0 && a.x1 == b.x1 && (a.y1 == b.y0 || b.y1 == a.y0) {
                        Some(Rect::from_edges(a.x0, a.y0.min(b.y0), a.x1, a.y1.max(b.y1)))
                    } else if a.y0 == b.y0 && a.y1 == b.y1 && (a.x1 == b.x0 || b.x1 == a.x0) {
                        Some(Rect::from_edges(a.x0.min(b.x0), a.y0, a.x1.max(b.x1), a.y1))
                    } else {
                        None
                    };
                    if let Some(u) = joined {
                        self.rects[i] = u;
                        self.rects.swap_remove(j);
                        merged = true;
                        break 'outer;
                    }
                }
            }
            if !merged {
                return;
            }
        }
    }

    /// Brings the count down to the limit by merging pairs into their
    /// bounding boxes (never losing a pixel).
    fn reduce(&mut self) {
        let mut rounds = 0;
        while self.rects.len() > self.limit {
            rounds += 1;
            if rounds > 4 * self.limit + 16 {
                let b = self.bounds();
                self.rects.clear();
                self.rects.push(b);
                return;
            }
            // The pair whose bounding box adds the least area.
            let mut best = (u64::MAX, 0, 1);
            for i in 0..self.rects.len() {
                for j in i + 1..self.rects.len() {
                    let (a, b) = (self.rects[i], self.rects[j]);
                    let waste = a.bounds(&b).area() - a.area() - b.area();
                    if waste < best.0 {
                        best = (waste, i, j);
                    }
                }
            }
            let bbox = self.rects[best.1].bounds(&self.rects[best.2]);
            let mut out = Vec::with_capacity(self.rects.len() + 4);
            for e in &self.rects {
                if !bbox.contains(e) {
                    e.subtract(&bbox, |q| out.push(q));
                }
            }
            out.push(bbox);
            self.rects = out;
            self.coalesce();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::vec;

    /// A tiny random generator (xorshift), so the tests need no crates.
    pub struct Rng(u64);
    impl Rng {
        pub fn new(seed: u64) -> Rng {
            Rng(seed | 1)
        }
        pub fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        pub fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const N: i32 = 48;

    fn rand_rect(g: &mut Rng) -> Rect {
        let x = g.below(N as u64 + 8) as i32 - 4;
        let y = g.below(N as u64 + 8) as i32 - 4;
        Rect::new(x, y, g.below(24) as i32, g.below(24) as i32)
    }

    fn paint(model: &mut [bool], r: Rect, v: bool) {
        for y in r.y0.max(0)..r.y1.min(N) {
            for x in r.x0.max(0)..r.x1.min(N) {
                model[(y * N + x) as usize] = v;
            }
        }
    }

    fn check_disjoint(g: &Region) {
        for (i, a) in g.rects().iter().enumerate() {
            assert!(!a.is_empty());
            for b in &g.rects()[i + 1..] {
                assert!(!a.overlaps(b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn subtract_gives_disjoint_pieces_covering_the_difference() {
        let mut g = Rng::new(7);
        for _ in 0..2000 {
            let (a, b) = (rand_rect(&mut g), rand_rect(&mut g));
            let mut pieces = vec![];
            a.subtract(&b, |p| pieces.push(p));
            for y in -4..N + 4 {
                for x in -4..N + 4 {
                    let want = a.contains_point(x, y) && !b.contains_point(x, y);
                    let n = pieces.iter().filter(|p| p.contains_point(x, y)).count();
                    assert_eq!(n, want as usize, "{a:?} - {b:?} at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn random_operations_match_a_pixel_model() {
        // Without the limit the region is exact; with a small limit it may
        // only grow beyond the model, never miss a pixel.
        for (seed, limit) in [(1u64, 1000usize), (2, 1000), (3, 4), (4, 8), (5, 2)] {
            let mut g = Rng::new(seed);
            let mut region = Region::with_limit(limit);
            let mut model = vec![false; (N * N) as usize];
            for step in 0..400 {
                let r = rand_rect(&mut g);
                let op = g.below(3);
                match op {
                    0 | 1 => {
                        region.add(r);
                        paint(&mut model, r, true);
                    }
                    _ if limit >= 1000 => {
                        region.subtract(r);
                        paint(&mut model, r, false);
                    }
                    _ => {
                        region.add(r);
                        paint(&mut model, r, true);
                    }
                }
                region.clip(Rect::new(0, 0, N, N));
                check_disjoint(&region);
                assert!(region.rects().len() <= limit.max(1) || limit >= 1000);
                for y in 0..N {
                    for x in 0..N {
                        let m = model[(y * N + x) as usize];
                        let r = region.contains_point(x, y);
                        if limit >= 1000 {
                            assert_eq!(m, r, "seed {seed} step {step} op {op} at ({x},{y})");
                        } else {
                            assert!(!m || r, "seed {seed} step {step}: pixel ({x},{y}) lost");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn neighbours_are_merged() {
        let mut g = Region::new();
        for i in 0..10 {
            g.add(Rect::new(i * 10, 0, 10, 5));
        }
        assert_eq!(g.rects(), &[Rect::new(0, 0, 100, 5)]);
        g.add(Rect::new(0, 5, 100, 5));
        assert_eq!(g.rects(), &[Rect::new(0, 0, 100, 10)]);
        g.subtract(Rect::new(0, 0, 100, 10));
        assert!(g.is_empty());
    }
}
