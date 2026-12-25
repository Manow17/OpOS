//! What of the scene's layers is drawn: only what shows, and each part as
//! simply as it can be.

use alloc::vec;
use alloc::vec::Vec;
use opos_gfx::{Content, Layer, Rect, Scene, shadow};
use opos_gputypes::Format;

/// Rectangles after which no more are cut around what hides them.
const MOST: usize = 64;

/// How a part of a layer comes into the picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// Copied from the layer's picture: it hides all below, of which
    /// nothing is drawn there.
    Copied,
    /// Neither a corner nor the layer's opacity takes anything away.
    Plain { glass: bool },
    Shaded { glass: bool },
}

/// Rectangles of one layer that are drawn alike.
pub struct Part {
    /// None: the background.
    pub layer: Option<usize>,
    pub how: How,
    pub rects: Vec<Rect>,
}

/// The parts that make layers `[0, upto)` in `rects`, which do not overlap,
/// from the bottom to the top.
pub fn parts(scene: &Scene, upto: usize, rects: &[Rect]) -> Vec<Part> {
    // What no layer hides yet, seen from the top.
    let mut open: Vec<Rect> = rects.iter().filter(|r| !r.is_empty()).copied().collect();
    let mut out = Vec::new();
    for (i, l) in scene.layers()[..upto].iter().enumerate().rev().filter(|(_, l)| l.shows()) {
        let mut shown: Vec<Rect> = clip(&open, &l.extent()).into_iter().flat_map(|r| l.drawn_in(r)).collect();
        let mut add = |how, rects| out.push(Part { layer: Some(i), how, rects });
        if open.len() < MOST {
            for r in &hides(l) {
                if copies(l) {
                    add(How::Copied, clip(&shown, r));
                    shown = without(shown, r);
                }
                open = without(open, r);
            }
        } else {
            open.retain(|r| !l.covers_opaquely(r));
        }
        let (glass, rest) = (clip(&shown, &l.glass_area()), without(shown, &l.glass_area()));
        for (glass, rects) in [(true, glass), (false, clear(rest, l))] {
            let (plain, shaded) = plain(rects, l);
            add(How::Plain { glass }, plain);
            add(How::Shaded { glass }, shaded);
        }
    }
    out.push(Part { layer: None, how: How::Plain { glass: false }, rects: open });
    out.retain(|p| !p.rects.is_empty());
    out.reverse();
    out
}

fn clip(rects: &[Rect], to: &Rect) -> Vec<Rect> {
    rects.iter().map(|r| r.intersect(to)).filter(|r| !r.is_empty()).collect()
}

fn without(rects: Vec<Rect>, cut: &Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(rects.len() + 3);
    rects.iter().for_each(|r| r.subtract(cut, |r| out.push(r)));
    out
}

/// All of a rectangle but its round corners, as two that overlap.
fn inner((r, radius): (Rect, u32)) -> [Rect; 2] {
    let radius = radius as i32;
    [Rect::from_edges(r.x0, r.y0 + radius, r.x1, r.y1 - radius), Rect::from_edges(r.x0 + radius, r.y0, r.x1 - radius, r.y1)]
}

/// Whether the layer's picture has the screen's format.
fn copies(l: &Layer) -> bool {
    match &l.content {
        Content::Image(_) => true,
        Content::Frame(f) => f.format != Format::Rgba8Unorm as u32,
        Content::Solid(_) | Content::Shadow(_) => false,
    }
}

/// Where the layer hides all below it, as rectangles that may overlap.
fn hides(l: &Layer) -> Vec<Rect> {
    let own = l.opaque.map_or(l.extent(), |o| o.offset(l.rect.x0, l.rect.y0)).intersect(&l.extent());
    let parts: Vec<Rect> = l.drawn_in(own).collect();
    let whole = inner(l.corners()).iter().flat_map(|r| clip(&parts, r)).collect();
    let mut all = without(whole, &l.glass_area());
    all.retain(|r| l.covers_opaquely(r));
    all
}

/// A shadow draws nothing in its hole.
fn clear(rects: Vec<Rect>, l: &Layer) -> Vec<Rect> {
    let Content::Shadow(s) = &l.content else { return rects };
    if s.hole.is_empty() || l.dest.is_some() {
        return rects;
    }
    let hole = s.hole.offset(l.rect.x0, l.rect.y0);
    inner((hole, shadow::hole_radius(s))).iter().fold(rects, without)
}

/// The plain part of a layer's rectangles, and the rest.
fn plain(rects: Vec<Rect>, l: &Layer) -> (Vec<Rect>, Vec<Rect>) {
    if l.opacity < 255 {
        return (vec![], rects);
    }
    let [tall, wide] = inner(l.corners());
    let mut plain = clip(&rects, &tall);
    let rest = without(rects, &tall);
    plain.extend(clip(&rest, &wide));
    (plain, without(rest, &wide))
}
