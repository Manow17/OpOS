//! Regions as Windows keeps them: horizontal bands, each a list of spans.
//!
//! A region is a set of pixels. Windows stores it in one canonical form,
//! which GetRegionData shows: bands from top to bottom that do not overlap,
//! each with disjoint spans from left to right that do not touch (touching
//! spans are one span), and no two bands that touch vertically with the
//! same spans (they are one band). Every operation here produces that form,
//! so the rectangles listed are Windows's, in Windows's order (measured
//! with win/tests/c/gdirgn.c).

use alloc::vec::Vec;

/// A rectangle with half-open edges (left and top inside, right and bottom
/// outside), Windows's RECT.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[repr(C)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    /// The same rectangle with its edges in order.
    pub fn ordered(self) -> Self {
        Self { left: self.left.min(self.right), top: self.top.min(self.bottom), right: self.left.max(self.right), bottom: self.top.max(self.bottom) }
    }

    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect { left: self.left.max(o.left), top: self.top.max(o.top), right: self.right.min(o.right), bottom: self.bottom.min(o.bottom) };
        if r.is_empty() { Rect::default() } else { r }
    }

    /// The smallest rectangle holding both (an empty one adds nothing).
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect { left: self.left.min(o.left), top: self.top.min(o.top), right: self.right.max(o.right), bottom: self.bottom.max(o.bottom) }
    }

    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect { left: self.left + dx, top: self.top + dy, right: self.right + dx, bottom: self.bottom + dy }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// One band: the rows `top..bottom` and the spans `[left, right)` they
/// hold.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Band {
    pub top: i32,
    pub bottom: i32,
    pub spans: Vec<(i32, i32)>,
}

/// What CombineRgn does with two regions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    And,
    Or,
    Xor,
    Diff,
}

impl Op {
    fn apply(self, a: bool, b: bool) -> bool {
        match self {
            Op::And => a && b,
            Op::Or => a || b,
            Op::Xor => a != b,
            Op::Diff => a && !b,
        }
    }
}

/// NULLREGION, SIMPLEREGION, COMPLEXREGION.
pub const NULLREGION: i32 = 1;
pub const SIMPLEREGION: i32 = 2;
pub const COMPLEXREGION: i32 = 3;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Rgn {
    bands: Vec<Band>,
}

impl Rgn {
    pub const fn empty() -> Self {
        Self { bands: Vec::new() }
    }

    /// A rectangle (its edges put in order first, as CreateRectRgn does).
    pub fn rect(r: Rect) -> Self {
        let r = r.ordered();
        if r.is_empty() {
            return Self::empty();
        }
        Self { bands: alloc::vec![Band { top: r.top, bottom: r.bottom, spans: alloc::vec![(r.left, r.right)] }] }
    }

    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    pub fn bands(&self) -> &[Band] {
        &self.bands
    }

    /// The rectangles in Windows's order (GetRegionData).
    pub fn rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.bands.iter().flat_map(|b| b.spans.iter().map(move |&(l, r)| Rect::new(l, b.top, r, b.bottom)))
    }

    pub fn count(&self) -> usize {
        self.bands.iter().map(|b| b.spans.len()).sum()
    }

    /// NULLREGION, SIMPLEREGION or COMPLEXREGION.
    pub fn complexity(&self) -> i32 {
        match self.count() {
            0 => NULLREGION,
            1 => SIMPLEREGION,
            _ => COMPLEXREGION,
        }
    }

    /// The bounding box (all zero for an empty region).
    pub fn bounds(&self) -> Rect {
        let (Some(first), Some(last)) = (self.bands.first(), self.bands.last()) else { return Rect::default() };
        let left = self.bands.iter().map(|b| b.spans[0].0).min().unwrap();
        let right = self.bands.iter().map(|b| b.spans[b.spans.len() - 1].1).max().unwrap();
        Rect::new(left, first.top, right, last.bottom)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.band_at(y).is_some_and(|b| b.spans.iter().any(|&(l, r)| x >= l && x < r))
    }

    fn band_at(&self, y: i32) -> Option<&Band> {
        let i = self.bands.partition_point(|b| b.bottom <= y);
        self.bands.get(i).filter(|b| b.top <= y)
    }

    /// Whether any pixel of `r` is in the region (RectInRegion).
    pub fn overlaps(&self, r: &Rect) -> bool {
        let r = r.ordered();
        self.bands.iter().any(|b| b.top < r.bottom && b.bottom > r.top && b.spans.iter().any(|&(l, rr)| l < r.right && rr > r.left))
    }

    pub fn offset(&mut self, dx: i32, dy: i32) {
        for b in &mut self.bands {
            b.top += dy;
            b.bottom += dy;
            for s in &mut b.spans {
                s.0 += dx;
                s.1 += dx;
            }
        }
    }

    /// CombineRgn's operations.
    pub fn combine(a: &Rgn, b: &Rgn, op: Op) -> Rgn {
        // Quick answers that keep the canonical form.
        match op {
            Op::Or if a.is_empty() => return b.clone(),
            Op::Or | Op::Xor | Op::Diff if b.is_empty() => return a.clone(),
            Op::Xor if a.is_empty() => return b.clone(),
            Op::And | Op::Diff if a.is_empty() => return Rgn::empty(),
            Op::And if b.is_empty() => return Rgn::empty(),
            _ => {}
        }
        let mut ys: Vec<i32> = Vec::with_capacity(2 * (a.bands.len() + b.bands.len()));
        for band in a.bands.iter().chain(b.bands.iter()) {
            ys.push(band.top);
            ys.push(band.bottom);
        }
        ys.sort_unstable();
        ys.dedup();
        let mut out = RgnBuilder::default();
        let (mut ia, mut ib) = (0, 0);
        let mut spans = Vec::new();
        for w in ys.windows(2) {
            let (y0, y1) = (w[0], w[1]);
            while ia < a.bands.len() && a.bands[ia].bottom <= y0 {
                ia += 1;
            }
            while ib < b.bands.len() && b.bands[ib].bottom <= y0 {
                ib += 1;
            }
            let sa: &[(i32, i32)] = a.bands.get(ia).filter(|x| x.top <= y0).map_or(&[], |x| &x.spans);
            let sb: &[(i32, i32)] = b.bands.get(ib).filter(|x| x.top <= y0).map_or(&[], |x| &x.spans);
            spans.clear();
            combine_spans(sa, sb, op, &mut spans);
            out.push(y0, y1, &spans);
        }
        out.finish()
    }

    /// The region of the rows `top..bottom` each holding `spans(y)` (in
    /// order, disjoint; touching spans are merged here).
    pub fn from_rows(top: i32, bottom: i32, mut spans: impl FnMut(i32, &mut Vec<(i32, i32)>)) -> Rgn {
        let mut out = RgnBuilder::default();
        let mut row = Vec::new();
        for y in top..bottom {
            row.clear();
            spans(y, &mut row);
            out.push(y, y + 1, &row);
        }
        out.finish()
    }

    /// Intersection with one rectangle (the common clipping case).
    pub fn clip_rect(&self, r: &Rect) -> Rgn {
        Rgn::combine(self, &Rgn::rect(*r), Op::And)
    }

    /// The region from rectangles in any order (ExtCreateRegion): their
    /// union.
    ///
    /// Made band by band (each rectangle's edges put in order first, as
    /// for [`Rgn::rect`]): between each two rectangle edges, the spans of
    /// the rectangles that cover those rows (time `n` x bands, where adding
    /// the rectangles one by one took time cubic in `n` for a grid).
    pub fn from_rects(rects: &[Rect]) -> Rgn {
        let mut rs: Vec<Rect> = rects.iter().map(|r| r.ordered()).filter(|r| !r.is_empty()).collect();
        rs.sort_unstable_by_key(|r| r.left);
        let mut ys: Vec<i32> = rs.iter().flat_map(|r| [r.top, r.bottom]).collect();
        ys.sort_unstable();
        ys.dedup();
        let mut b = RgnBuilder::default();
        let mut spans = Vec::new();
        for w in ys.windows(2) {
            let (y0, y1) = (w[0], w[1]);
            spans.clear();
            spans.extend(rs.iter().filter(|r| r.top <= y0 && y1 <= r.bottom).map(|r| (r.left, r.right)));
            b.push(y0, y1, &spans);
        }
        b.finish()
    }
}

/// Builds a canonical region band by band, top to bottom.
#[derive(Default)]
struct RgnBuilder {
    bands: Vec<Band>,
}

impl RgnBuilder {
    /// Adds the rows `y0..y1` with `spans` (sorted; touching spans merge).
    fn push(&mut self, y0: i32, y1: i32, spans: &[(i32, i32)]) {
        let mut merged: Vec<(i32, i32)> = Vec::with_capacity(spans.len());
        for &(l, r) in spans {
            if l >= r {
                continue;
            }
            match merged.last_mut() {
                Some(last) if l <= last.1 => last.1 = last.1.max(r),
                _ => merged.push((l, r)),
            }
        }
        if merged.is_empty() {
            return;
        }
        if let Some(last) = self.bands.last_mut() {
            if last.bottom == y0 && last.spans == merged {
                last.bottom = y1;
                return;
            }
        }
        self.bands.push(Band { top: y0, bottom: y1, spans: merged });
    }

    fn finish(self) -> Rgn {
        Rgn { bands: self.bands }
    }
}

/// The boolean `op` of two sorted lists of disjoint spans.
fn combine_spans(a: &[(i32, i32)], b: &[(i32, i32)], op: Op, out: &mut Vec<(i32, i32)>) {
    let (mut i, mut j) = (0, 0);
    let mut x = i32::MIN;
    let mut start: Option<i32> = None;
    loop {
        // The next edge at or after x in either list.
        let in_a = i < a.len() && a[i].0 <= x && x < a[i].1;
        let in_b = j < b.len() && b[j].0 <= x && x < b[j].1;
        let on = op.apply(in_a, in_b);
        match (on, start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                out.push((s, x));
                start = None;
            }
            _ => {}
        }
        let na = if i < a.len() { if x < a[i].0 { a[i].0 } else { a[i].1 } } else { i32::MAX };
        let nb = if j < b.len() { if x < b[j].0 { b[j].0 } else { b[j].1 } } else { i32::MAX };
        let next = na.min(nb);
        if next == i32::MAX {
            if let Some(s) = start {
                out.push((s, i32::MAX));
            }
            break;
        }
        x = next;
        while i < a.len() && a[i].1 <= x {
            i += 1;
        }
        while j < b.len() && b[j].1 <= x {
            j += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn pixels(r: &Rgn) -> BTreeSet<(i32, i32)> {
        r.rects().flat_map(|x| (x.top..x.bottom).flat_map(move |y| (x.left..x.right).map(move |xx| (xx, y)))).collect()
    }

    fn canonical(r: &Rgn) -> bool {
        let mut prev: Option<&Band> = None;
        for b in r.bands() {
            if b.top >= b.bottom || b.spans.is_empty() {
                return false;
            }
            for w in b.spans.windows(2) {
                if w[0].1 >= w[1].0 {
                    return false;
                }
            }
            if let Some(p) = prev {
                if p.bottom > b.top || (p.bottom == b.top && p.spans == b.spans) {
                    return false;
                }
            }
            prev = Some(b);
        }
        true
    }

    #[test]
    fn two_rectangles_as_windows_lists_them() {
        let a = Rgn::rect(Rect::new(10, 10, 50, 40));
        let b = Rgn::rect(Rect::new(30, 20, 70, 60));
        let or: Vec<Rect> = Rgn::combine(&a, &b, Op::Or).rects().collect();
        assert_eq!(or, [Rect::new(10, 10, 50, 20), Rect::new(10, 20, 70, 40), Rect::new(30, 40, 70, 60)]);
        let xor: Vec<Rect> = Rgn::combine(&a, &b, Op::Xor).rects().collect();
        assert_eq!(xor, [Rect::new(10, 10, 50, 20), Rect::new(10, 20, 30, 40), Rect::new(50, 20, 70, 40), Rect::new(30, 40, 70, 60)]);
        let side = Rgn::combine(&Rgn::rect(Rect::new(0, 0, 10, 10)), &Rgn::rect(Rect::new(10, 0, 20, 10)), Op::Or);
        let all = Rgn::combine(&side, &Rgn::rect(Rect::new(0, 10, 20, 20)), Op::Or);
        assert_eq!(all.rects().collect::<Vec<_>>(), [Rect::new(0, 0, 20, 20)]);
    }

    #[test]
    fn a_list_of_rectangles_is_their_union() {
        let mut seed = 7u32;
        let mut rnd = |n: i32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            ((seed >> 16) % n as u32) as i32
        };
        for round in 0..50 {
            let mut v = Vec::new();
            for _ in 0..round {
                let x = rnd(40) - 5;
                let y = rnd(40) - 5;
                // Some empty and some upside down (as callers may pass).
                v.push(Rect::new(x, y, x + rnd(20) - 2, y + rnd(20) - 2));
            }
            let mut fold = Rgn::empty();
            for r in &v {
                fold = Rgn::combine(&fold, &Rgn::rect(*r), Op::Or);
            }
            let got = Rgn::from_rects(&v);
            assert!(canonical(&got));
            assert_eq!(got.rects().collect::<Vec<_>>(), fold.rects().collect::<Vec<_>>(), "round {round}");
        }
    }

    /// A system call reads up to 4096 rectangles from a program into a
    /// region. Strips across and down make a grid of 2048 x 2048 cells;
    /// adding them one by one took time cubic in their number.
    #[test]
    fn a_grid_of_strips_is_made_quickly() {
        let mut v = Vec::new();
        for i in 0..2048 {
            v.push(Rect::new(2 * i, 0, 2 * i + 1, 4096));
            v.push(Rect::new(0, 2 * i, 4096, 2 * i + 1));
        }
        let t = std::time::Instant::now();
        let r = Rgn::from_rects(&v);
        assert!(t.elapsed() < std::time::Duration::from_secs(3), "took {:?}", t.elapsed());
        assert_eq!(r.bands().len(), 4096);
    }

    #[test]
    fn random_operations_against_a_pixel_model() {
        let mut seed = 99u32;
        let mut rnd = |n: i32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            ((seed >> 16) % n as u32) as i32
        };
        let mut acc = Rgn::empty();
        let mut model = BTreeSet::new();
        for _ in 0..400 {
            let x = rnd(40);
            let y = rnd(40);
            let r = Rect::new(x, y, x + 1 + rnd(20), y + 1 + rnd(20));
            let rp: BTreeSet<(i32, i32)> = (r.top..r.bottom).flat_map(|yy| (r.left..r.right).map(move |xx| (xx, yy))).collect();
            let op = [Op::And, Op::Or, Op::Xor, Op::Diff][rnd(4) as usize];
            let op = if op == Op::And && rnd(3) != 0 { Op::Or } else { op };
            acc = Rgn::combine(&acc, &Rgn::rect(r), op);
            model = match op {
                Op::And => model.intersection(&rp).copied().collect(),
                Op::Or => model.union(&rp).copied().collect(),
                Op::Xor => model.symmetric_difference(&rp).copied().collect(),
                Op::Diff => model.difference(&rp).copied().collect(),
            };
            assert_eq!(pixels(&acc), model);
            assert!(canonical(&acc));
        }
    }
}
