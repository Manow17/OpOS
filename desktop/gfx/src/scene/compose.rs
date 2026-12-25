//! Drawing a frame: the damage, over a crew's threads.
//!
//! The backdrops of the glass in the damage come first, bottom to top, each
//! one's work spread over the crew; then the picture, in bands of whole rows
//! with about as many damaged pixels each. A pixel is the same whichever
//! band it is drawn in, so the threads' number changes nothing.

use super::{Content, Layer, Scene, lerp, sample_at};
use crate::blur::{Plan, STRIP, room};
use crate::corner::CornerMask;
use crate::image::Target;
use crate::pixel::{self, div255, over, scale};
use crate::rect::Rect;
use crate::region::Region;
use crate::shadow::{self, RowCache, Shadow, ShadowTables};
use crate::share::{Alone, Grid, Parts, Pool, cut, jobs, piece};
use alloc::vec::Vec;
use core::mem;
use core::ops::Range;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_gputypes::Crew;

/// What the last composition did.
#[derive(Clone, Copy, Default, Debug)]
pub struct ComposeStats {
    /// Damaged rectangles drawn.
    pub rects: u32,
    /// Pixels of the damage.
    pub damage_pixels: u64,
    /// Pixels written, all layers counted (overdraw included).
    pub pixels_drawn: u64,
    /// Layer spans skipped because an opaque layer above hid them (in each
    /// band).
    pub layers_hidden: u32,
    /// Glass pixels whose backdrop was blurred.
    pub blur_pixels: u64,
    /// Glass pixels whose blurred backdrop was kept from an earlier frame.
    pub blur_kept_pixels: u64,
    /// Pixels composed behind glass to be blurred.
    pub backdrop_pixels: u64,
}

/// What the bands count.
#[derive(Default)]
struct Tally {
    drawn: AtomicU64,
    hidden: AtomicU32,
}

/// The blurred backdrop of a glass layer over a rectangle.
pub(super) struct Blurred {
    /// The layer's.
    id: u32,
    /// Of everything below it when this was made.
    stamp: u64,
    rect: Rect,
    pixels: Vec<u32>,
    /// Whether the next frames may use it.
    keep: bool,
}

/// Buffers kept between frames: a blur's backdrop is a megabyte or more,
/// and fresh memory each frame costs its page faults.
#[derive(Default)]
pub(super) struct Scratch {
    pens: Pool<Pen>,
    /// Between a blur's steps.
    plane: Vec<u64>,
    halves: Vec<u32>,
    /// Blurred backdrops' pixels, for reuse.
    spare: Vec<Vec<u32>>,
}

/// How many backdrops' buffers wait to be used again.
const SPARE: usize = 4;

/// How many lines of half pixels are made at a time: the picture behind
/// them stays in the processor's cache until they are summed.
const SLICE: usize = 16;

/// What one thread draws with.
#[derive(Default)]
struct Pen {
    brush: Brush,
    /// A slice of the picture behind glass.
    source: Vec<u32>,
    /// Lines being summed.
    sums: Vec<u64>,
}

/// What drawing a layer keeps from one row to the next.
#[derive(Default)]
struct Brush {
    row: Vec<u32>,
    under: Vec<u32>,
    scaled: Scaled,
    shadow: RowCache,
}

/// A scaled image's columns: where each pixel samples the image, and the
/// last two image rows scaled across (each is used by about two rows on
/// the screen).
#[derive(Default)]
struct Scaled {
    xs: Vec<(u32, u32, u32)>,
    rows: [(u32, Vec<u32>); 2],
    /// A chain's picture's row, as it was read.
    source: Vec<u32>,
}

impl Scaled {
    /// Begins with another layer: its columns `x` of `width`, from a picture
    /// `of` pixels wide.
    fn start(&mut self, x: Range<i32>, of: u32, width: i32) {
        self.xs.clear();
        self.xs.extend(x.map(|x| {
            let (a, b, f) = sample_at(x, of as i32, width);
            (a as u32, b as u32, f)
        }));
        self.rows.iter_mut().for_each(|r| r.0 = u32::MAX);
    }

    /// Which of `rows` holds row `sy` of a picture scaled across, making it
    /// in place of a row other than `keep`.
    fn row(&mut self, content: &Content, sy: u32, keep: u32) -> usize {
        if let Some(i) = self.rows.iter().position(|r| r.0 == sy) {
            return i;
        }
        let i = if self.rows[0].0 == keep { 1 } else { 0 };
        let (n, out) = &mut self.rows[i];
        *n = sy;
        out.clear();
        let (from, to) = self.xs.first().zip(self.xs.last()).map_or((0, 0), |(a, b)| (a.0, b.1 + 1));
        let src: &[u32] = match content {
            Content::Image(img) => &img.row(sy)[from as usize..to as usize],
            // Far fewer pixels are used than lie between them.
            Content::Frame(f) if (to - from) as usize / SPARSE > self.xs.len() => {
                out.extend(self.xs.iter().map(|&(a, b, by)| {
                    let mut two = [0; 2];
                    let count = (b - a) as usize + 1;
                    f.read(a, sy, &mut two[..count]);
                    lerp(two[0], two[count - 1], by)
                }));
                return i;
            }
            Content::Frame(f) => {
                let row = room(&mut self.source, (to - from) as usize);
                f.read(from, sy, row);
                row
            }
            Content::Solid(_) | Content::Shadow(_) => unreachable!("only a picture is scaled"),
        };
        out.extend(self.xs.iter().map(|&(a, b, f)| lerp(src[(a - from) as usize], src[(b - from) as usize], f)));
        i
    }

    /// Row `y` of `content` scaled to `height` rows, at the columns this
    /// began with.
    fn pixels(&mut self, content: &Content, y: i32, height: i32, out: &mut [u32]) {
        let rows = content.size().map_or(0, |(_, h)| h as i32);
        let (ya, yb, fy) = sample_at(y, rows, height);
        let ia = self.row(content, ya as u32, yb as u32);
        if fy == 0 || ya == yb {
            pixel::copy(out, &self.rows[ia].1);
        } else {
            let ib = self.row(content, yb as u32, ya as u32);
            pixel::lerp_rows(out, &self.rows[ia].1, &self.rows[ib].1, fy);
        }
    }
}

/// From so many pixels for each one that is used on, only those are read.
const SPARSE: usize = 8;

impl Layer {
    /// The layer's picture as it is on the screen, before opacity and
    /// corners: the pixels in `area`, which counts from the top left corner
    /// of [`Layer::screen_rect`] and lies inside the picture. `out` has a row
    /// after the other.
    pub fn picture(&self, area: Rect, out: &mut [u32]) {
        let size = self.screen_rect();
        let mut scaled = Scaled::default();
        if let Some((of, _)) = self.content.size() {
            scaled.start(area.x0..area.x1, of, size.width());
        }
        for (y, row) in (area.y0..area.y1).zip(out.chunks_exact_mut(area.width().max(1) as usize)) {
            match &self.content {
                Content::Image(_) | Content::Frame(_) if self.dest.is_some() => scaled.pixels(&self.content, y, size.height(), row),
                Content::Image(img) => pixel::copy(row, &img.row(y as u32)[area.x0 as usize..area.x1 as usize]),
                Content::Frame(f) => f.read(area.x0 as u32, y as u32, row),
                Content::Solid(_) | Content::Shadow(_) => unreachable!("only a picture is asked for"),
            }
        }
    }
}

/// A frame being drawn.
struct Drawing<'a> {
    scene: &'a Scene,
    crew: &'a dyn Crew,
    scratch: Scratch,
    /// Backdrops from earlier frames.
    kept: Vec<Blurred>,
    /// Backdrops this frame draws with.
    ready: Vec<Blurred>,
    stats: ComposeStats,
    tally: Tally,
}

impl Drawing<'_> {
    /// Makes ready what the glass in the damage shows.
    fn glass(&mut self, damage: &Region, screen: Rect) {
        for (i, l) in self.scene.layers.iter().enumerate() {
            let a = l.glass_area().intersect(&screen);
            let q = damage.rects().iter().fold(Rect::EMPTY, |acc, d| acc.bounds(&d.intersect(&a)));
            if q.is_empty() {
                continue;
            }
            let stamp = self.scene.below_stamp(i);
            let old = self.kept.iter().position(|k| k.id == l.id).map(|n| self.kept.swap_remove(n));
            let b = match old {
                Some(k) if k.stamp == stamp && k.rect.contains(&q) => {
                    self.stats.blur_kept_pixels += q.area();
                    k
                }
                old => {
                    // The whole glass area when the backdrop is the same
                    // and only the damage moved, or when a scaled layer
                    // (growing or shrinking in an animation) has nothing
                    // kept; only the damage when the backdrop changed
                    // (a layer below moved: the pop's own shadow grows
                    // with it, and its backdrop is new every frame).
                    let same = old.as_ref().is_some_and(|k| k.stamp == stamp);
                    let whole = same || (old.is_none() && l.dest.is_some());
                    let rect = if whole { q.bounds(&l.full_glass_area().intersect(&screen)) } else { q };
                    self.scratch.spare.extend(old.map(|k| k.pixels));
                    Blurred { id: l.id, stamp, rect, pixels: self.blurred(i, rect), keep: true }
                }
            };
            self.ready.push(b);
        }
    }

    /// Makes ready what the glass below layer `upto` shows in `area`.
    fn glass_below(&mut self, upto: usize, area: Rect) {
        let scene = self.scene;
        for i in scene.base(upto, &area).unwrap_or(0)..upto {
            let l = &scene.layers[i];
            let g = l.glass_area().intersect(&area);
            let holds = |b: &Blurred| b.id == l.id && b.rect.contains(&g);
            if g.is_empty() || self.ready.iter().any(holds) {
                continue;
            }
            let stamp = scene.below_stamp(i);
            let b = match self.kept.iter().position(|b| holds(b) && b.stamp == stamp) {
                Some(n) => self.kept.swap_remove(n),
                None => Blurred { id: l.id, stamp, rect: g, pixels: self.blurred(i, g), keep: false },
            };
            self.ready.push(b);
        }
    }

    /// The blurred backdrop of glass layer `i` over `rect`.
    fn blurred(&mut self, i: usize, rect: Rect) -> Vec<u32> {
        let (scene, crew) = (self.scene, self.crew);
        let plan = Plan::new(rect, scene.blur_radius, scene.bounds());
        let need = plan.source(&(0..plan.lines()));
        self.glass_below(i, need);
        self.stats.blur_pixels += rect.area();
        self.stats.backdrop_pixels += need.area();
        let (ready, tally) = (&self.ready, &self.tally);
        let Scratch { pens, plane, halves, spare } = &mut self.scratch;
        // Every value is written before it is read.
        let (plane, halves) = (room(plane, plan.plane_len()), room(halves, plan.halves_len()));
        let mut out = spare.pop().unwrap_or_default();
        out.resize(rect.area() as usize, 0);
        let (jobs, width) = (jobs(crew, need.area()), plan.columns());

        // The picture behind it, and its lines summed.
        let n = jobs.min(plan.lines());
        let bands: Parts<_> = cut(plane, (0..n).map(|j| piece(plan.lines(), j, n)), width).collect();
        crew.run(n, &|j| {
            let (lines, plane) = bands.take(j);
            let Pen { brush, source, sums } = &mut *pens.borrow();
            for (first, plane) in lines.clone().step_by(SLICE).zip(plane.chunks_mut(SLICE * width)) {
                let lines = first..(first + SLICE).min(lines.end);
                let s = plan.source(&lines);
                let source = room(source, s.area() as usize);
                scene.render(i, s, &mut Target::at(s, source), ready, brush, tally);
                plan.across(lines, source, s, sums, plane);
            }
        });
        // The columns.
        let strips = width.div_ceil(STRIP);
        let n = jobs.min(strips);
        let grid = Grid::new(halves, width);
        crew.run(n, &|j| {
            let sums = &mut pens.borrow().sums;
            for strip in piece(strips, j, n) {
                // SAFETY: a strip is in one job.
                unsafe { plan.down(strip * STRIP..((strip + 1) * STRIP).min(width), plane, sums, &grid) };
            }
        });
        // Back to full pixels.
        let rows = rect.height() as usize;
        let n = jobs.min(rows);
        let bands: Parts<_> = cut(&mut out, (0..n).map(|j| piece(rows, j, n)), rect.width() as usize).collect();
        crew.run(n, &|j| {
            let (rows, out) = bands.take(j);
            plan.finish(rows, halves, out);
        });
        out
    }

    /// Draws the damage into `t`.
    fn picture(&mut self, damage: &Region, t: &mut Target) {
        self.stats.rects = damage.rects().len() as u32;
        self.stats.damage_pixels = damage.area();
        let rows = bands(damage.rects(), jobs(self.crew, damage.area()));
        let (y0, stride) = (t.y0, t.stride);
        // (A target may begin above the first band.)
        let skipped = rows.first().map_or(0, |b| (b.start - y0) as usize * stride);
        let lens = rows.iter().map(|b| (b.start - y0) as usize..(b.end - y0) as usize);
        let targets: Parts<_> = cut(&mut t.pixels[skipped..], lens, stride)
            .map(|(rows, pixels)| Target { width: t.width, height: rows.len() as u32, stride, pixels, x0: t.x0, y0: y0 + rows.start as i32 })
            .collect();
        let (scene, ready, pens, tally) = (self.scene, &self.ready, &self.scratch.pens, &self.tally);
        self.crew.run(rows.len(), &|j| {
            let mut t = targets.take(j);
            let brush = &mut pens.borrow().brush;
            for r in damage.rects() {
                let r = r.intersect(&t.bounds());
                if !r.is_empty() {
                    scene.render(scene.layers.len(), r, &mut t, ready, brush, tally);
                }
            }
        });
    }
}

/// Bands of rows, at most `n` and without a gap, that hold all of `rects`
/// (which do not overlap), about as many pixels in each.
fn bands(rects: &[Rect], n: usize) -> Vec<Range<i32>> {
    let mut edges: Vec<i32> = rects.iter().flat_map(|r| [r.y0, r.y1]).collect();
    edges.sort_unstable();
    edges.dedup();
    let total: u64 = rects.iter().map(Rect::area).sum();
    let goal = |band: usize| total * (band as u64 + 1) / n as u64;
    let (Some(&top), Some(&bottom)) = (edges.first(), edges.last()) else { return Vec::new() };
    let mut out: Vec<Range<i32>> = Vec::with_capacity(n);
    let (mut start, mut done) = (top, 0);
    for y in edges.windows(2) {
        let wide: u64 = rects.iter().filter(|r| r.y0 <= y[0] && y[0] < r.y1).map(|r| r.width() as u64).sum();
        let mut at = y[0];
        while at < y[1] && out.len() + 1 < n && wide > 0 {
            let rows = goal(out.len()).saturating_sub(done).div_ceil(wide).max(1);
            if rows > (y[1] - at) as u64 {
                break;
            }
            at += rows as i32;
            done += rows * wide;
            out.push(start..at);
            start = at;
        }
        done += (y[1] - at) as u64 * wide;
    }
    if start < bottom {
        out.push(start..bottom);
    }
    out
}

impl Scene {
    /// Draws the damage into `t` and returns it (the damage is cleared).
    pub fn compose(&mut self, t: &mut Target) -> Region {
        self.compose_with(t, &Alone)
    }

    /// Damages the whole screen and draws it.
    pub fn compose_full(&mut self, t: &mut Target) -> Region {
        self.damage_all();
        self.compose(t)
    }

    /// [`compose`](Self::compose) spread over `crew`: the same pixels,
    /// whatever the number of threads. Little damage is drawn by the caller
    /// alone.
    pub fn compose_with(&mut self, target: &mut Target, crew: &dyn Crew) -> Region {
        let screen = self.bounds().intersect(&target.bounds());
        let damage = self.take_damage_in(screen);
        let (mut scratch, kept) = (mem::take(&mut self.scratch), mem::take(&mut self.kept));
        scratch.pens.reserve(crew.threads());
        let mut d = Drawing { scene: self, crew, scratch, kept, ready: Vec::new(), stats: ComposeStats::default(), tally: Tally::default() };
        d.glass(&damage, screen);
        d.picture(&damage, target);
        let Drawing { mut scratch, kept, ready, mut stats, tally, .. } = d;
        stats.pixels_drawn = tally.drawn.into_inner();
        stats.layers_hidden = tally.hidden.into_inner();
        self.stats = stats;
        // Kept for the next frames: this frame's, and the earlier ones of
        // glass layers that are still there and had no damage.
        for b in kept.into_iter().chain(ready) {
            if b.keep && self.layers.iter().any(|l| l.id == b.id && !l.glass.is_empty()) {
                self.kept.push(b);
            } else {
                scratch.spare.push(b.pixels);
            }
        }
        scratch.spare.truncate(SPARE);
        self.scratch = scratch;
        damage
    }

    /// The topmost layer below `upto` that hides everything under it in `r`.
    fn base(&self, upto: usize, r: &Rect) -> Option<usize> {
        self.layers[..upto].iter().rposition(|l| l.covers_opaquely(r))
    }

    /// Draws layers `[0, upto)` and the background in `r` into `t`; `ready`
    /// holds what their glass shows there.
    fn render(&self, upto: usize, r: Rect, t: &mut Target, ready: &[Blurred], brush: &mut Brush, tally: &Tally) {
        let mut drawn = 0;
        let base = self.base(upto, &r);
        match base {
            Some(i) => {
                let hidden = self.layers[..i].iter().filter(|l| l.shows() && l.extent().overlaps(&r)).count();
                tally.hidden.fetch_add(hidden as u32, Ordering::Relaxed);
            }
            None => {
                for y in r.y0..r.y1 {
                    pixel::fill(t.span(y, r.x0, r.x1), self.background);
                }
                drawn += r.area();
            }
        }
        for l in &self.layers[base.unwrap_or(0)..upto] {
            let c = l.extent().intersect(&r);
            if !l.shows() || c.is_empty() {
                continue;
            }
            let g = l.glass_area().intersect(&c);
            let glass = (!g.is_empty()).then(|| ready.iter().find(|b| b.id == l.id && b.rect.contains(&g)).expect("a backdrop for the glass"));
            for part in l.drawn_in(c) {
                self.draw_layer(l, part, glass, brush, t);
                drawn += part.area();
            }
        }
        tally.drawn.fetch_add(drawn, Ordering::Relaxed);
    }

    /// Row `y` (layer row `ly`) of a plain shadow layer at `x0`, drawn in
    /// `c` at opacity `k`: only what lies outside its hole.
    #[inline(never)]
    fn shadow_row(&self, sh: &Shadow, brush: &mut Brush, c: Rect, x0: i32, y: i32, ly: i32, k: u32, t: &mut Target) {
        let (tables, hole) = self.shadow_tables(sh);
        let hr = hole.map_or(0, |m| m.radius as i32);
        let (z0, z1) = shadow::clear_span(sh, hr, ly).map_or((c.x0, c.x0), |(a, b)| (a + x0, b + x0));
        let z0 = z0.clamp(c.x0, c.x1);
        let z1 = z1.clamp(z0, c.x1);
        let src = brush.shadow.row_ref(sh, tables, hole, ly, c.x0 - x0, c.x1 - x0, &mut brush.row);
        let dst = t.span(y, c.x0, c.x1);
        for (a, b) in [(c.x0, z0), (z1, c.x1)] {
            let (a, b) = ((a - c.x0) as usize, (b - c.x0) as usize);
            if a < b {
                pixel::blend_scaled(&mut dst[a..b], &src[a..b], k);
            }
        }
    }

    /// A shadow's tables and its hole's corner mask.
    fn shadow_tables(&self, sh: &Shadow) -> (&ShadowTables, Option<&CornerMask>) {
        let (sr, hr) = (shadow::shape_radius(sh), shadow::hole_radius(sh));
        let t = self.shadows.iter().find(|t| t.radius == sr && t.blur == sh.blur).expect("shadow tables");
        (t, self.mask(hr))
    }

    fn mask(&self, r: u32) -> Option<&CornerMask> {
        if r > 0 { self.masks.iter().find(|m| m.radius == r) } else { None }
    }

    /// Draws the part `c` (screen coordinates, inside the layer's extent)
    /// of layer `l`; `glass` is its backdrop, over at least the glass in `c`.
    fn draw_layer(&self, l: &Layer, c: Rect, glass: Option<&Blurred>, brush: &mut Brush, t: &mut Target) {
        let sr = l.screen_rect();
        // (Where the corners are rounded: the layer's own rectangle, or its
        // clip.)
        let (cr, radius) = l.corners();
        let (w, h) = (cr.width() as u32, cr.height() as u32);
        let k = u32::from(l.opacity);
        let mask = self.mask(radius);
        let r = mask.map_or(0, |m| m.radius as i32);
        let ga = l.glass_area();
        let simple = l.dest.is_none() && !matches!(l.content, Content::Shadow(_) | Content::Frame(_));
        match (&l.content, l.content.size(), l.dest) {
            (Content::Shadow(_), ..) => brush.shadow.clear(),
            (_, Some((of, _)), Some(d)) => brush.scaled.start(c.x0 - d.x0..c.x1 - d.x0, of, d.width()),
            _ => {}
        }
        let width = c.width() as usize;
        for y in c.y0..c.y1 {
            let ly = (y - sr.y0) as u32;
            let cy = (y - cr.y0) as u32;
            let glass_row = glass.filter(|_| y >= ga.y0 && y < ga.y1);
            if simple && glass_row.is_none() {
                if r > 0 && (cy < r as u32 || cy >= h - r as u32) {
                    let m = mask.unwrap();
                    let left = Rect::from_edges(cr.x0, y, cr.x0 + r, y + 1).intersect(&c);
                    let right = Rect::from_edges(cr.x1 - r, y, cr.x1, y + 1).intersect(&c);
                    let mid = Rect::from_edges(cr.x0 + r, y, cr.x1 - r, y + 1).intersect(&c);
                    for part in [left, right] {
                        for x in part.x0..part.x1 {
                            let lx = (x - sr.x0) as u32;
                            let kk = div255(k * u32::from(m.at((x - cr.x0) as u32, cy, w, h)));
                            let d = &mut t.span(y, x, x + 1)[0];
                            *d = over(scale(content_at(l, lx, ly), kk), *d);
                        }
                    }
                    if !mid.is_empty() {
                        span(l, y, ly, mid.x0, mid.x1, k, t);
                    }
                } else {
                    span(l, y, ly, c.x0, c.x1, k, t);
                }
                continue;
            }
            // A shadow, plain: nothing to draw inside its hole.
            if let (Content::Shadow(sh), None, 0, None) = (&l.content, glass_row, r, l.dest) {
                self.shadow_row(sh, brush, c, sr.x0, y, ly as i32, k, t);
                continue;
            }
            // The general way: the row's content, the glass under it, then
            // the coverage. (Every pixel of the row is written.)
            let Brush { row, under, scaled, shadow } = brush;
            let row = room(row, width);
            self.fetch(l, y, c.x0, c.x1, scaled, shadow, row);
            if let Some(b) = glass_row {
                // The content over the blurred backdrop.
                let (x0, x1) = (ga.x0.max(c.x0), ga.x1.min(c.x1));
                let at = (y - b.rect.y0) as usize * b.rect.width() as usize;
                let under = room(under, (x1 - x0) as usize);
                pixel::copy(under, &b.pixels[at + (x0 - b.rect.x0) as usize..at + (x1 - b.rect.x0) as usize]);
                let part = &mut row[(x0 - c.x0) as usize..(x1 - c.x0) as usize];
                pixel::blend(under, part);
                pixel::copy(part, under);
            }
            let dst = t.span(y, c.x0, c.x1);
            if r > 0 && (cy < r as u32 || cy >= h - r as u32) {
                // The corners' coverage pixel by pixel, the rest at once.
                let m = mask.unwrap();
                let a = (cr.x0 + r).clamp(c.x0, c.x1);
                let b = (cr.x1 - r).clamp(a, c.x1);
                for x in (c.x0..a).chain(b..c.x1) {
                    let i = (x - c.x0) as usize;
                    let kk = div255(k * u32::from(m.at((x - cr.x0) as u32, cy, w, h)));
                    dst[i] = over(scale(row[i], kk), dst[i]);
                }
                let (a, b) = ((a - c.x0) as usize, (b - c.x0) as usize);
                pixel::blend_scaled(&mut dst[a..b], &row[a..b], k);
            } else {
                pixel::blend_scaled(dst, row, k);
            }
        }
    }

    /// The content of screen pixels `[x0, x1)` of row `y` of layer `l`
    /// (inside its extent), before opacity and corners.
    #[allow(clippy::too_many_arguments)]
    fn fetch(&self, l: &Layer, y: i32, x0: i32, x1: i32, s: &mut Scaled, rows: &mut RowCache, out: &mut [u32]) {
        let sr = l.screen_rect();
        match (&l.content, l.dest) {
            (Content::Solid(c), _) => out.fill(*c),
            (Content::Image(img), None) => {
                let row = img.row((y - sr.y0) as u32);
                pixel::copy(out, &row[(x0 - sr.x0) as usize..(x1 - sr.x0) as usize]);
            }
            (Content::Frame(f), None) => f.read((x0 - sr.x0) as u32, (y - sr.y0) as u32, out),
            (Content::Image(_) | Content::Frame(_), Some(d)) => s.pixels(&l.content, y - d.y0, d.height(), out),
            (Content::Shadow(sh), _) => {
                let (t, hole) = self.shadow_tables(sh);
                rows.row(sh, t, hole, y - sr.y0, x0 - sr.x0, x1 - sr.x0, out);
            }
        }
    }
}

/// Content pixel `(lx, ly)` of an unscaled layer (inside its extent).
#[inline]
fn content_at(l: &Layer, lx: u32, ly: u32) -> u32 {
    match &l.content {
        Content::Solid(c) => *c,
        Content::Image(img) => img.get(lx, ly),
        Content::Shadow(_) | Content::Frame(_) => 0,
    }
}

/// Pixels `[x0, x1)` of screen row `y` (layer row `ly`) of an unscaled
/// solid or image layer, away from corners.
#[inline]
fn span(l: &Layer, y: i32, ly: u32, x0: i32, x1: i32, k: u32, t: &mut Target) {
    let dst = t.span(y, x0, x1);
    match &l.content {
        Content::Solid(c) => pixel::blend_solid(dst, if k == 255 { *c } else { scale(*c, k) }),
        Content::Image(img) => {
            let row = img.row(ly);
            let src = &row[(x0 - l.rect.x0) as usize..(x1 - l.rect.x0) as usize];
            if img.opaque && k == 255 {
                pixel::copy(dst, src);
            } else {
                pixel::blend_scaled(dst, src, k);
            }
        }
        Content::Shadow(_) | Content::Frame(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::tests::Rng;

    #[test]
    fn bands_hold_every_rectangle_and_share_them_out() {
        let mut g = Rng::new(0xBA4D);
        for _ in 0..500 {
            let mut damage = Region::new();
            for _ in 0..1 + g.below(6) {
                damage.add(Rect::new(g.below(300) as i32, g.below(200) as i32, 1 + g.below(300) as i32, 1 + g.below(120) as i32));
            }
            let n = 1 + g.below(40) as usize;
            let bands = bands(damage.rects(), n);
            let all = damage.rects().iter().fold(Rect::EMPTY, |a, r| a.bounds(r));
            assert!(bands.len() <= n);
            assert_eq!((bands[0].start, bands[bands.len() - 1].end), (all.y0, all.y1));
            assert!(bands.iter().all(|b| !b.is_empty()) && bands.windows(2).all(|b| b[0].end == b[1].start));
            // None is more than a row above its share.
            for b in &bands {
                let area: u64 = damage.rects().iter().map(|r| r.intersect(&Rect::from_edges(0, b.start, 1000, b.end)).area()).sum();
                assert!(area <= damage.area() / n as u64 + 2 * all.width() as u64, "{area} of {} in {n}", damage.area());
            }
        }
        assert!(bands(&[], 4).is_empty());
    }
}
