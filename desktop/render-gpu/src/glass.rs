//! What lies behind glass, blurred: kept for each glass layer in half pixels
//! (`opos_gfx::blur`) as long as nothing below it changes there.

use crate::rounded;
use alloc::vec::Vec;
use opos_gfx::{Layer, Rect, Region, Scene, blur};
use opos_gpu::Device;
use opos_gputypes::{Buffer, Error};

/// The backdrop of a glass layer.
pub struct Backdrop {
    layer: u32,
    /// The part of the screen it is for.
    rect: Rect,
    /// The half pixels it holds, from the memory's first on, `row` to a row.
    pub half: Rect,
    pub pixels: Buffer,
    pub row: u32,
    /// Of what is below, when it was looked at last.
    stamp: u64,
    /// Where it is not what is below, blurred.
    stale: Region,
    /// What is below changed since the last frame.
    moved: bool,
}

/// One backdrop to make: what is below layer `below`, blurred over `rect`.
pub struct Job {
    pub below: usize,
    pub rect: Rect,
}

/// The half pixels that full pixels `q` lie between, on a screen of `half`.
pub fn halves(q: &Rect, half: &Rect) -> Rect {
    let low = |x: i32| (x - 1).div_euclid(2);
    let high = |x: i32| (x - 2).div_euclid(2) + 2;
    Rect::from_edges(low(q.x0), low(q.y0), high(q.x1), high(q.y1)).intersect(half)
}

/// The screen in half pixels.
pub fn half_screen(scene: &Scene) -> Rect {
    Rect::new(0, 0, scene.width.div_ceil(2) as i32, scene.height.div_ceil(2) as i32)
}

/// Changes with what is below layer `i` (FNV-1a).
fn stamp(scene: &Scene, i: usize) -> u64 {
    let below = scene.layers()[..i].iter().flat_map(|l| [u64::from(l.id), l.version()]);
    let all = [u64::from(scene.background()), u64::from(scene.blur_radius())].into_iter().chain(below);
    all.flat_map(u64::to_le_bytes).fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3))
}

/// Whether a layer from `from` up to below `upto` hides all that is under it
/// in `r`.
pub fn hidden(layers: &[Layer], from: usize, upto: usize, r: &Rect) -> bool {
    layers[from..upto].iter().any(|l| l.covers_opaquely(r))
}

#[derive(Default)]
pub struct Backdrops(Vec<Backdrop>);

impl Backdrops {
    pub fn of(&self, layer: &Layer) -> Option<&Backdrop> {
        self.0.iter().find(|b| b.layer == layer.id)
    }

    /// Has a backdrop for each glass layer that shows, and marks as stale
    /// what this frame's damage changes of them.
    pub fn follow(&mut self, device: &Device, scene: &Scene, damage: &Region) -> Result<(), Error> {
        let (screen, half) = (scene.bounds(), half_screen(scene));
        let mut old = core::mem::take(&mut self.0);
        for (i, l) in scene.layers().iter().enumerate() {
            let area = l.glass_area().intersect(&screen);
            if area.is_empty() {
                continue;
            }
            let stamp = stamp(scene, i);
            let was = old.iter().position(|b| b.layer == l.id).map(|n| old.swap_remove(n));
            let pixels = match was {
                Some(mut b) if b.rect.contains(&area) => {
                    b.moved = b.stamp != stamp;
                    if b.moved {
                        b.stamp = stamp;
                        let reach = blur::reach(scene.blur_radius());
                        damage.rects().iter().for_each(|d| b.stale.add(d.inflate(reach).intersect(&b.rect)));
                    }
                    self.0.push(b);
                    continue;
                }
                was => was.map(|b| b.pixels),
            };
            // Where a scaled layer is going too.
            let rect = l.full_glass_area().intersect(&screen);
            let held = halves(&rect, &half);
            let row = rounded(held.width() as u32);
            let bytes = u64::from(row) * u64::from(rounded(held.height() as u32)) * 4;
            let pixels = match pixels {
                Some(b) if bytes <= b.size => b,
                _ => device.buffer(bytes)?,
            };
            self.0.push(Backdrop { layer: l.id, rect, half: held, pixels, row, stamp, stale: Region::from_rect(rect), moved: false });
        }
        Ok(())
    }

    /// The backdrops that have to be made before `drawn` can be, in the
    /// order in which they are made: the lowest first, as one may show in
    /// the glass above it.
    pub fn plan(&mut self, scene: &Scene, drawn: &Region) -> Vec<Job> {
        let layers = scene.layers();
        // Where the layers below a certain one will be drawn.
        let mut asks: Vec<(usize, Rect)> = drawn.rects().iter().map(|r| (layers.len(), *r)).collect();
        let mut jobs = Vec::new();
        for (i, l) in layers.iter().enumerate().rev() {
            let Some(b) = self.0.iter_mut().find(|b| b.layer == l.id) else { continue };
            let area = l.glass_area();
            let shown = asks.iter().filter(|(upto, r)| *upto > i && r.overlaps(&area) && !hidden(layers, i + 1, *upto, r));
            let missing = shown.flat_map(|(_, r)| b.stale.rects().iter().map(|s| s.intersect(r).intersect(&area)));
            let missing = missing.fold(Rect::EMPTY, |all, r| all.bounds(&r));
            if missing.is_empty() {
                continue;
            }
            // What is below may rest while the layer itself grows or moves
            // over it: then the rest is wanted next.
            let rect = if b.moved { missing } else { b.stale.bounds() };
            b.stale.subtract(rect);
            asks.push((i, blur::source_rect(rect, scene.blur_radius(), scene.bounds())));
            jobs.push(Job { below: i, rect });
        }
        jobs.reverse();
        jobs
    }
}
