//! From covered blocks to samples in the targets: depth before the shader
//! where that is allowed, quads two at a time through the pixel shader, and
//! what it puts out through the late tests and the blending.

use crate::cover::{self, BIN};
use crate::elsewhere::{Here, Place};
use crate::math::{Four, clamp, round32};
use crate::plan::{Early, Plan};
use crate::setup::{Prim, Slope};
use crate::vertex::{Aligned, Chunk};
use crate::{Counts, Plane, stat};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::SysValue;
use opos_shader::SYSTEM_VALUES;
use opos_shader::run::{Call, LANES};

/// Two by two pixels on their way through the shader.
#[derive(Clone, Copy)]
struct Quad {
    x: i32,
    y: i32,
    layer: u32,
    /// Samples of each pixel that may be written.
    cover: [u8; 4],
    front: bool,
    z: Slope,
    /// The first pixel's place from the reference pixel.
    from: [f32; 2],
    range: [f32; 2],
}

const NONE: Quad = Quad { x: 0, y: 0, layer: 0, cover: [0; 4], front: true, z: [0.0; 3], from: [0.0; 2], range: [0.0; 2] };

/// An input of the primitive at hand: its value at the first corner and how
/// far the other two are from it.
#[derive(Clone, Copy)]
pub struct Span {
    at: f32,
    by: [f32; 2],
}

impl Span {
    /// Of number `from` of the vertices.
    #[inline(always)]
    pub fn new(p: &Plan, chunk: &Chunk, prim: &Prim, from: Option<usize>) -> Span {
        let [a, b, c] = prim.vertices.map(|v| f32::from_bits(chunk.word(p, v, from)));
        Span { at: a, by: [b - a, c - a] }
    }

    #[inline(always)]
    pub fn mix(&self, weights: [Four; 2]) -> Four {
        Four::all(self.at) + Four::all(self.by[0]) * weights[0] + Four::all(self.by[1]) * weights[1]
    }
}

/// What one thread needs to draw bins.
pub struct Painter {
    inputs: Vec<Aligned>,
    outputs: Vec<Aligned>,
    system: Vec<Aligned>,
    scratch: Vec<u8>,
    quads: [Quad; 2],
    count: usize,
    /// Where the quads come from, for shaders that ask.
    places: [Place; 2],
    /// The inputs of the primitive at hand and where they go, group after
    /// group.
    spans: Vec<(usize, Span)>,
    flat: Vec<(usize, u32)>,
    pub counts: Counts,
}

/// The address of a sample; the pixel lies inside the plane.
///
/// # Safety
/// The plane is valid.
#[inline(always)]
unsafe fn place(p: &Plane, bytes: usize, layer: u32, x: i32, y: i32, sample: usize) -> *mut u8 {
    debug_assert!(x >= 0 && y >= 0 && (x as u32) < p.width && (y as u32) < p.height && layer < p.layers.max(1));
    let at = layer as u64 * p.layer + y as u64 * p.row as u64 + ((x as usize * p.samples.max(1) as usize + sample) * bytes) as u64;
    // SAFETY: inside the plane.
    unsafe { p.base.add(at as usize) }
}

#[inline(always)]
fn on(s: Slope, x: f32, y: f32) -> f32 {
    s[0] + s[1] * x + s[2] * y
}

#[inline(always)]
fn on4(s: Slope, x: Four, y: Four) -> Four {
    Four::all(s[0]) + Four::all(s[1]) * x + Four::all(s[2]) * y
}

/// The centres of a quad's pixels, the first being at `from`.
#[inline(always)]
pub fn centres([x, y]: [f32; 2]) -> ([f32; 4], [f32; 4]) {
    ([x, x + 1.0, x, x + 1.0], [y, y, y + 1.0, y + 1.0])
}

/// The weights of the second and the third corner at four places.
#[inline(always)]
pub fn weights(prim: &Prim, perspective: bool, x: [f32; 4], y: [f32; 4]) -> [Four; 2] {
    let (x, y) = (Four::new(x), Four::new(y));
    let weights = prim.weights.map(|w| on4(w, x, y));
    if let (true, Some((corner, slope))) = (perspective, &prim.over_w) {
        let w = Four::all(1.0) / on4(*slope, x, y);
        return [weights[0] * (Four::all(corner[1]) * w), weights[1] * (Four::all(corner[2]) * w)];
    }
    weights
}

impl Painter {
    pub fn new(p: &Plan) -> Painter {
        let scratch = p.d.state.pixel.as_ref().map_or(0, |s| s.scratch as usize);
        Painter {
            inputs: vec![Aligned::default(); p.pixel_inputs],
            outputs: vec![Aligned::default(); p.pixel_outputs],
            system: vec![Aligned::default(); SYSTEM_VALUES],
            scratch: vec![0; scratch * LANES],
            quads: [NONE; 2],
            count: 0,
            places: [Place::NONE; 2],
            spans: Vec::new(),
            flat: Vec::new(),
            counts: Counts::default(),
        }
    }

    /// Draws one primitive's part of the bin at pixel (`bx`, `by`).
    ///
    /// # Safety
    /// The planes are valid and this thread alone writes the bin.
    pub unsafe fn primitive(&mut self, p: &Plan, chunk: &Chunk, prim: &Prim, bx: i32, by: i32) {
        let n = p.samples;
        let view = &p.views[prim.view as usize];
        let mut ready = false;
        cover::blocks(p, prim, bx, by, |x, y, masks| {
            if let (Some(tester), true) = (&p.tester, p.early != Early::No) {
                let plane = p.d.depth.as_ref().expect("a tester has a plane");
                let bytes = crate::texel::bytes(plane.format);
                let whole = p.early == Early::Whole;
                // Without a stencil a row of eight is tested at once, if all
                // of it lies in the plane.
                let rows = !tester.stencil() && x as u32 + 8 <= plane.width;
                for (s, mask) in masks[..n].iter_mut().enumerate() {
                    let [sx, sy] = p.sample(s);
                    let (fx, fy) = ((x - prim.at[0]) as f32, (y - prim.at[1]) as f32);
                    let mut left = *mask;
                    while left != 0 {
                        let bit = left.trailing_zeros() as i32;
                        let (column, row) = (bit & 7, bit >> 3);
                        let sample_y = fy + row as f32 + sy;
                        // SAFETY: the masks hold pixels inside the plane.
                        unsafe {
                            if rows {
                                let sample_x = |c: f32| Four::new([fx + c, fx + (c + 1.0), fx + (c + 2.0), fx + (c + 3.0)]) + Four::all(sx);
                                let z = [0.0, 4.0].map(|c| on4(prim.z, sample_x(c), Four::all(sample_y)).clamp(view.depth[0], view.depth[1]));
                                let at = place(plane, bytes, prim.layer, x, y + row, s);
                                let lanes = (*mask >> (row * 8)) as u32 & 0xff;
                                let failed = lanes & !tester.row(at, bytes * n, z, lanes, whole);
                                *mask &= !((failed as u64) << (row * 8));
                                left &= !(0xff << (row * 8));
                                continue;
                            }
                            left &= left - 1;
                            let at = place(plane, bytes, prim.layer, x + column, y + row, s);
                            let z = clamp(on(prim.z, fx + column as f32 + sx, sample_y), view.depth[0], view.depth[1]);
                            if !(if whole { tester.test(at, z, prim.front, p.d.stencil) } else { tester.look(at, z) }) {
                                *mask &= !(1 << bit);
                            }
                        }
                    }
                }
            }
            if p.early == Early::Whole {
                self.counts.samples += masks[..n].iter().map(|m| m.count_ones() as u64).sum::<u64>();
            }
            let any = masks[..n].iter().fold(0, |a, m| a | m);
            if any == 0 || !p.shade {
                if !p.shade && p.early != Early::Whole {
                    unreachable!("without a shader everything is tested early");
                }
                return;
            }
            if !ready {
                self.gather(p, chunk, prim);
                ready = true;
            }
            for q in 0..16 {
                let (qx, qy) = ((q & 3) * 2, (q >> 2) * 2);
                let shift = qy * 8 + qx;
                if any >> shift & 0x303 == 0 {
                    continue;
                }
                let mut cover = [0u8; 4];
                for (s, m) in masks[..n].iter().enumerate() {
                    let m = m >> shift;
                    for (l, c) in cover.iter_mut().enumerate() {
                        *c |= ((m >> (l & 1 | (l >> 1) << 3) & 1) as u8) << s;
                    }
                }
                let quad =
                    Quad { x: x + qx, y: y + qy, layer: prim.layer, cover, front: prim.front, z: prim.z, from: [(x + qx - prim.at[0]) as f32, (y + qy - prim.at[1]) as f32], range: view.depth };
                // SAFETY: the caller's promise.
                unsafe {
                    if p.per_sample {
                        for s in 0..n {
                            let one = cover.map(|c| c & 1 << s);
                            if one != [0; 4] {
                                self.push(p, chunk, prim, Quad { cover: one, ..quad }, cover, s);
                            }
                        }
                    } else {
                        self.push(p, chunk, prim, quad, cover, 0);
                    }
                }
            }
        });
    }

    /// Fetches what the shader reads of a primitive's corners.
    fn gather(&mut self, p: &Plan, chunk: &Chunk, prim: &Prim) {
        self.spans.clear();
        for i in p.groups.iter().flat_map(|g| &g.inputs) {
            self.spans.push((i.to, Span::new(p, chunk, prim, i.from)));
        }
        self.flat.clear();
        self.flat.extend(p.flat.iter().map(|i| (i.to, chunk.word(p, prim.flat, i.from))));
    }

    /// Puts a quad with its inputs into the queue, `whole` being the coverage
    /// the shader sees.
    ///
    /// # Safety
    /// As for [`primitive`](Self::primitive).
    unsafe fn push(&mut self, p: &Plan, chunk: &Chunk, prim: &Prim, quad: Quad, whole: [u8; 4], sample: usize) {
        let centre = centres(quad.from);
        let mut spans = self.spans.iter();
        for group in &p.groups {
            let (mut x, mut y) = centre;
            for l in 0..4 {
                let Some(s) = p.spot(group.at, whole[l], sample) else { continue };
                let [sx, sy] = p.sample(s);
                x[l] += sx;
                y[l] += sy;
            }
            let weights = weights(prim, group.perspective, x, y);
            for (to, span) in spans.by_ref().take(group.inputs.len()) {
                *self.inputs[*to].half_mut(self.count) = span.mix(weights).to_bits();
            }
        }
        for &(to, v) in &self.flat {
            *self.inputs[to].half_mut(self.count) = [v; 4];
        }
        let mut system = |v: SysValue, lanes: &dyn Fn(usize) -> u32| {
            if p.asks >> v as u32 & 1 != 0 {
                *self.system[v as usize].half_mut(self.count) = core::array::from_fn(lanes);
            }
        };
        let (x, y) = (quad.x as f32 + 0.5, quad.y as f32 + 0.5);
        system(SysValue::PositionX, &|l| (x + (l & 1) as f32).to_bits());
        system(SysValue::PositionY, &|l| (y + (l >> 1) as f32).to_bits());
        system(SysValue::PositionZ, &|l| on(prim.z, centre.0[l], centre.1[l]).to_bits());
        system(SysValue::PositionW, &|l| prim.over_w.as_ref().map_or(prim.w, |(_, s)| 1.0 / on(*s, centre.0[l], centre.1[l])).to_bits());
        system(SysValue::FrontFace, &|_| if prim.front { u32::MAX } else { 0 });
        system(SysValue::SampleIndex, &|_| sample as u32);
        system(SysValue::Coverage, &|l| whole[l] as u32);
        system(SysValue::PrimitiveId, &|_| prim.id);
        system(SysValue::LaneAlive, &|l| if quad.cover[l] != 0 { u32::MAX } else { 0 });
        if p.elsewhere {
            self.places[self.count] = Place { chunk, prim, from: quad.from, whole };
        }
        self.quads[self.count] = quad;
        self.count += 1;
        if self.count == 2 {
            // SAFETY: the caller's promise.
            unsafe { self.flush(p) };
        }
    }

    /// Runs the shader for the quads that wait and writes what it gives.
    ///
    /// # Safety
    /// As for [`primitive`](Self::primitive).
    pub unsafe fn flush(&mut self, p: &Plan) {
        let quads = core::mem::take(&mut self.count);
        if quads == 0 {
            return;
        }
        let live = (1u32 << (quads * 4)) - 1;
        let covered = self.quads[..quads].iter().flat_map(|q| q.cover).enumerate().fold(0, |m, (l, c)| m | ((c != 0) as u32) << l);
        for o in &mut self.outputs[..p.declared] {
            o.0 = [0; LANES];
        }
        let here = Here { plan: p, places: &self.places };
        let mut call = Call {
            live,
            helpers: live & !covered,
            killed: 0,
            reserved: 0,
            inputs: self.inputs.as_ptr().cast(),
            outputs: self.outputs.as_mut_ptr().cast(),
            system: self.system.as_ptr().cast(),
            root: p.d.root.as_ptr(),
            views: p.d.views,
            samplers: p.d.samplers,
            shared: core::ptr::null_mut(),
            scratch: self.scratch.as_mut_ptr(),
            primitive: (&raw const here).cast(),
            stop: p.d.stop,
            ..Call::new(&p.help)
        };
        let program = p.d.pixel.expect("only shaded pixels are queued");
        // SAFETY: the buffers have the sizes the shader declares; `here` is
        // what `Plan::help` expects, and its chunks are there until the bin
        // is done, which ends with a flush.
        unsafe { program.run(&mut call) };
        self.counts.statistics[stat::PIXEL_RUNS] += live.count_ones() as u64;
        let out = |c: usize, l: usize| self.outputs[c].0[l];
        for (i, q) in self.quads[..quads].iter().enumerate() {
            let first = i * 4;
            let mut cover = q.cover;
            for (l, cover) in cover.iter_mut().enumerate() {
                let l = first + l;
                if call.killed >> l & 1 != 0 {
                    *cover = 0;
                }
                if let Some(c) = p.coverage_out {
                    *cover &= out(c, l) as u8;
                }
                if p.d.state.alpha_to_coverage {
                    let lit = round32(clamp(f32::from_bits(out(3, l)), 0.0, 1.0) * p.samples as f32);
                    *cover &= ((1u32 << lit) - 1) as u8;
                }
            }
            for s in 0..p.samples {
                let mut lanes = (0..4).fold(0, |m, l| m | (cover[l] as u32 >> s & 1) << l);
                if lanes == 0 {
                    continue;
                }
                // The addresses of pixels not covered are not used.
                let at = |plane: &Plane, bytes: usize| {
                    // SAFETY: a quad begins inside every plane.
                    let one = unsafe { place(plane, bytes, q.layer, q.x, q.y, s) };
                    let (right, down) = (bytes * p.samples, plane.row as usize);
                    [one, one.wrapping_add(right), one.wrapping_add(down), one.wrapping_add(right + down)]
                };
                if p.early != Early::Whole {
                    if let (Some(tester), Some(plane)) = (&p.tester, &p.d.depth) {
                        let at = at(plane, crate::texel::bytes(plane.format));
                        let [sx, sy] = p.sample(s);
                        let left = lanes;
                        for l in (0..4).filter(|l| left >> l & 1 != 0) {
                            let z = match p.depth_out {
                                Some(c) => f32::from_bits(out(c, first + l)),
                                None => on(q.z, q.from[0] + (l & 1) as f32 + sx, q.from[1] + (l >> 1) as f32 + sy),
                            };
                            let reference = p.reference_out.map_or(p.d.stencil, |c| out(c, first + l) as u8);
                            // SAFETY: covered samples lie inside every plane.
                            if !unsafe { tester.test(at[l], clamp(z, q.range[0], q.range[1]), q.front, reference) } {
                                lanes &= !(1 << l);
                            }
                        }
                    }
                    self.counts.samples += lanes.count_ones() as u64;
                }
                let colours = |slot: usize| core::array::from_fn(|c| self.outputs[slot * 4 + c].half(i));
                let second = if p.dual { colours(1) } else { [[0; 4]; 4] };
                for (slot, w) in &p.writers {
                    // SAFETY: as above.
                    unsafe { w.write(at(&w.plane, w.bytes), lanes, &colours(*slot), &second) };
                }
            }
        }
    }
}

/// The bins a primitive's pixels lie in, as columns and rows of the grid.
pub fn bins(prim: &Prim) -> [i32; 4] {
    let a = prim.area;
    [a[0] / BIN, a[1] / BIN, (a[2] - 1) / BIN, (a[3] - 1) / BIN]
}
