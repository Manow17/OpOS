//! The pixel shader's threads: what the rasterizer covered becomes their
//! registers, and what they send becomes its colours.

use super::kernel::{Fault, Kernel, Payload, Scratch, read_registers};
use super::state::{self, Stage, State, address};
use super::vertex::Vertices;
use crate::message::{Outputs, Pixels, SLOTS, Seat, World, moved};
use crate::state::surface::bits;
use crate::unit::{Stop, Thread};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_gputypes::shader::SysValue;
use opos_shader::run::{Call, Lanes, Program};

/// The rasterizer's shaders have these inputs beside the position: the
/// weights of a primitive's second and third corner, with perspective and
/// without, and its number.
pub const SMOOTH: usize = 8;
pub const LINEAR: usize = 9;
pub const NUMBER: usize = 10;
/// And the pixel's outputs these behind the targets.
pub const DEPTH: usize = 8;
pub const COVERAGE: usize = 9;

/// One width of the shader.
struct Width {
    kernel: Kernel,
    /// Slots of four pixels a thread has.
    quads: usize,
    /// The register its constants begin at.
    start: u32,
}

/// An attribute's component: a word of the vertex, or a number.
#[derive(Clone, Copy)]
enum Source {
    Word(usize),
    Fixed(u32),
    Primitive,
    /// Not set up: whatever was there.
    Nothing,
}

pub struct Shading<'a> {
    world: World<'a>,
    vertices: &'a Vertices,
    widths: Vec<Width>,
    /// The targets written, and the entries of the binding table they are.
    pub targets: Vec<(usize, u32)>,
    pub effects: bool,
    constants: Vec<[u32; 8]>,
    attributes: Vec<[Source; 4]>,
    /// The attributes that are flat, a bit each.
    flat: u32,
    scratch: Scratch,
    /// The words 0x14, 0x20 and 0x4f of the state.
    wm: u32,
    ps: u32,
    ps_flags: u32,
    extra: u32,
    samples: u32,
    places: [[f32; 2]; 8],
    pub fault: Fault,
}

/// The shader's bits in 3DSTATE_PS_EXTRA that say something of its outputs.
pub fn kills(extra: u32) -> bool {
    bits(extra, 28, 28) == 1
}

pub fn covers(extra: u32) -> bool {
    bits(extra, 29, 29) == 1
}

pub fn gives_depth(extra: u32) -> bool {
    bits(extra, 27, 26) != 0
}

pub fn per_sample(extra: u32) -> bool {
    bits(extra, 6, 6) == 1
}

/// The attributes as the state picks them out of a vertex.
fn attributes(s: &State) -> Result<(Vec<[Source; 4]>, u32), Error> {
    let [_, head, sprites, flat, few, many] = s.get(state::SBE)?;
    let [.., control] = s.get::<9>(state::VS)?;
    let count = bits(head, 27, 22) as usize;
    if count > 32 || sprites != 0 {
        return Err(Error::Unsupported);
    }
    // In pairs of attributes; what the state does not force is the last stage's.
    let length = if bits(head, 29, 29) == 1 { bits(head, 15, 11) } else { bits(control, 20, 16) } as usize * 2;
    let first = if bits(head, 28, 28) == 1 { bits(head, 10, 5) } else { bits(control, 26, 21) } as usize * 2;
    let swizzles = if bits(head, 21, 21) == 1 { Some(s.get::<11>(state::SBE_SWIZ)?) } else { None };
    if swizzles.is_some_and(|s| s[9] | s[10] != 0) {
        return Err(Error::Unsupported);
    }
    let mut all = Vec::with_capacity(count);
    for n in 0..count {
        let active = if n < 16 { few >> (2 * n) & 3 } else { many >> (2 * (n - 16)) & 3 } as usize;
        let detail = swizzles.filter(|_| n < 16).map(|s| s[1 + n / 2] >> (n % 2 * 16) & 0xffff);
        if detail.is_some_and(|d| bits(d, 7, 6) != 0 || bits(d, 11, 11) == 1) {
            return Err(Error::Unsupported);
        }
        let from = detail.map_or(n, |d| bits(d, 4, 0) as usize);
        let mut one = [Source::Nothing; 4];
        for (c, to) in one.iter_mut().enumerate().take(if active == 0 { 0 } else { active + 1 }) {
            if from >= length {
                return Err(Error::Invalid("an attribute behind what is read of a vertex"));
            }
            *to = Source::Word((first + from) * 4 + c);
        }
        for (c, to) in one.iter_mut().enumerate() {
            if let Some(d) = detail.filter(|d| *d >> (12 + c) & 1 == 1) {
                *to = match bits(d, 10, 9) {
                    0 => Source::Fixed(0),
                    1 => Source::Fixed(if c == 3 { 1f32.to_bits() } else { 0 }),
                    2 => Source::Fixed(1f32.to_bits()),
                    _ => Source::Primitive,
                };
            }
            if bits(head, 4, 0) as usize == n && head >> (16 + c) & 1 == 1 {
                *to = Source::Primitive;
            }
        }
        all.push(one);
    }
    Ok((all, flat))
}

impl<'a> Shading<'a> {
    /// None: the draw has no pixel shader.
    pub fn new(s: &State, world: World<'a>, vertices: &'a Vertices, samples: u32, places: [[f32; 2]; 8], threads: usize) -> Result<Option<Shading<'a>>, Error> {
        let extra = s.word(state::PS_EXTRA)?;
        if bits(extra, 31, 31) == 0 {
            return Ok(None);
        }
        let [_, low0, high0, ps, scratch, _, flags, starts, low1, high1, low2, high2] = s.get(state::PS)?;
        // Planes instead of weights, a stencil made by the shader, coarse
        // pixels, other kinds of coverage; two polygons a thread; clears.
        if bits(extra, 21, 19) | bits(extra, 5, 4) != 0 || bits(extra, 1, 0) > 1 || bits(flags, 8, 5) != 0 || bits(flags, 4, 3) == 1 {
            return Err(Error::Unsupported);
        }
        // What is taken at a sample's place wants a thread for each sample, the
        // weights as well as depth and w (2d:151, 2d:152).
        let wm = s.word(state::WM)?;
        if !per_sample(extra) && (wm >> 11 & 0b10_0100 != 0 || bits(wm, 18, 17) == 3) {
            return Err(Error::Invalid("a sample's place in a shader that runs for whole pixels"));
        }
        let on = [bits(flags, 0, 0) == 1, bits(flags, 1, 1) == 1, bits(flags, 2, 2) == 1];
        // One width alone is the first program; else 32 lanes are the second
        // and 16 the third.
        let alone = on.iter().filter(|on| **on).count() == 1;
        let programs = [(address(low0, high0), bits(starts, 22, 16)), (address(low1, high1), bits(starts, 14, 8)), (address(low2, high2), bits(starts, 6, 0))];
        let mut widths = Vec::new();
        for (n, quads) in [(0, 2), (1, 4)] {
            if on[n] {
                let (place, start) = programs[if alone || n == 0 { 0 } else { 2 }];
                widths.push(Width { kernel: Kernel::load(world.memory, world.bases.code + (place & !63))?, quads, start });
            }
        }
        // Thirty-two lanes alone.
        let first = &widths.first().ok_or(Error::Unsupported)?.kernel;
        let mut targets = first.targets.clone();
        targets.sort();
        for w in &widths[1..] {
            let mut other = w.kernel.targets.clone();
            other.sort();
            if other != targets {
                return Err(Error::Invalid("two widths of a shader that write two sets of targets"));
            }
        }
        let effects = widths.iter().any(|w| w.kernel.effects);
        let constants = if bits(flags, 11, 11) == 1 {
            let all = s.constants(Stage::Pixel)?;
            all.iter().flat_map(|(at, count)| read_registers(world.memory, *at, *count)).collect()
        } else {
            Vec::new()
        };
        let (attributes, flat) = if bits(extra, 8, 8) == 1 { attributes(s)? } else { (Vec::new(), 0) };
        Ok(Some(Shading {
            world,
            vertices,
            widths,
            targets,
            effects,
            constants,
            attributes,
            flat,
            // Pairs of threads for each dispatcher. How many of those there are
            // is not told; each serves two subslices, so eight are plenty.
            scratch: Scratch::new(scratch, (bits(flags, 31, 23) + 1) * 2 * 8, 1, threads),
            wm,
            ps,
            ps_flags: flags,
            extra,
            samples,
            places,
            fault: Fault::new(),
        }))
    }

    /// A source's value at a corner of the primitive.
    fn value(&self, source: Source, vertex: u32, id: u32) -> Result<u32, Error> {
        match source {
            Source::Word(n) => self.vertices.word(vertex, n),
            Source::Fixed(value) => Ok(value),
            Source::Primitive => Ok(id),
            Source::Nothing => Ok(0xcdcd_cdcd),
        }
    }

    /// An attribute's two registers: for each component how far the second and
    /// the third corner are from the first, and the first.
    fn attribute(&self, n: usize, primitive: usize) -> Result<[[u32; 8]; 2], Error> {
        let p = &self.vertices.primitives[primitive];
        let mut out = [[0; 8]; 2];
        for (c, &source) in self.attributes[n].iter().enumerate() {
            let flat = self.flat >> n & 1 == 1 || matches!(source, Source::Primitive | Source::Nothing);
            let to = &mut out[c / 2][c % 2 * 4..][..4];
            if flat {
                to[3] = self.value(source, p.flat, p.id)?;
                continue;
            }
            let [a, b, c] = p.vertices.map(|v| self.value(source, v, p.id).map(f32::from_bits));
            let (a, b, c) = (a?, b?, c?);
            to.copy_from_slice(&[(b - a).to_bits(), (c - a).to_bits(), 0, a.to_bits()]);
        }
        Ok(out)
    }
}

/// A quad of the rasterizer's call: which half it is, and the slots it gets.
#[derive(Clone, Copy)]
struct Quad {
    half: usize,
    slot: usize,
}

impl Quad {
    /// Its lanes in the rasterizer's call, and in the thread.
    fn lanes(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let (half, slot) = (4 * self.half, 4 * self.slot);
        (0..4).map(move |l| (half + l, slot + l))
    }
}

/// What a call says, by lanes.
struct Lit<'a> {
    call: &'a Call,
}

impl Lit<'_> {
    fn system(&self, value: SysValue) -> Lanes {
        // SAFETY: the rasterizer gives every value the shader's description names.
        unsafe { *self.call.system.add(value as usize) }
    }

    fn input(&self, slot: usize, component: usize) -> Lanes {
        // SAFETY: as above, for its inputs.
        unsafe { *self.call.inputs.add(slot * 4 + component) }
    }
}

/// A number that depends on the place alone: the same choices every time.
fn choice(x: u32, y: u32) -> u32 {
    let mixed = (x / 2).wrapping_mul(0x9e37_79b1) ^ (y / 2).wrapping_mul(0x85eb_ca77);
    (mixed ^ mixed >> 15).wrapping_mul(0xc2b2_ae3d) >> 24
}

impl Shading<'_> {
    /// Splits a call into threads and runs them.
    fn shade(&self, call: &mut Call) -> Result<(), Error> {
        let lit = Lit { call };
        let (x, y) = (lit.system(SysValue::PositionX), lit.system(SysValue::PositionY));
        let (number, sample) = (lit.input(NUMBER, 0), lit.system(SysValue::SampleIndex));
        let halves: Vec<usize> = (0..2).filter(|h| call.live >> (4 * h) & 15 != 0).collect();
        let place = |h: usize| [f32::from_bits(x[4 * h]) as u32, f32::from_bits(y[4 * h]) as u32];
        let by_sample = per_sample(self.extra) && self.samples > 1;

        let [px, py] = place(halves.first().copied().unwrap_or(0));
        let choice = choice(px, py);
        let width = &self.widths[choice as usize % self.widths.len()];
        // The slots a quad has: by its sample, or any that is free. Real
        // threads are filled from the front; a shader must not mind.
        let slot = |n: usize, h: usize| {
            if by_sample {
                let s = sample[4 * h] as usize;
                s % width.quads + if self.samples == 2 && width.quads == 4 { choice as usize / 2 % 2 * 2 } else { 0 }
            } else if width.quads == 2 {
                n
            } else {
                [[0, 1], [0, 2], [1, 3], [2, 3]][choice as usize / 2 % 4][n]
            }
        };
        let quads: Vec<Quad> = halves.iter().enumerate().map(|(n, h)| Quad { half: *h, slot: slot(n, *h) }).collect();
        // Quads of one thread are of one primitive, and with samples of one pixel's.
        let group = |h: usize| if by_sample { (number[4 * h], place(h), sample[4 * h] as usize / width.quads) } else { (number[4 * h], [0; 2], 0) };
        match quads[..] {
            [a, b] if group(a.half) == group(b.half) && a.slot != b.slot => self.thread(call, width, &quads),
            _ => quads.iter().try_for_each(|q| self.thread(call, width, &[*q])),
        }
    }

    fn thread(&self, call: &mut Call, width: &Width, quads: &[Quad]) -> Result<(), Error> {
        let lit = Lit { call: &*call };
        let spread = |lanes: Lanes| {
            let mut row = [0; SLOTS];
            quads.iter().flat_map(Quad::lanes).for_each(|(from, to)| row[to] = lanes[from]);
            row
        };
        let floats = |lanes: Lanes| spread(lanes).map(f32::from_bits);
        let covered = call.live & !call.helpers;
        let dispatched = quads.iter().flat_map(Quad::lanes).fold(0u32, |m, (from, to)| m | (covered >> from & 1) << to);

        let mut pixels = Pixels {
            linear: [0, 1].map(|c| floats(lit.input(LINEAR, c))),
            perspective: [0, 1].map(|c| floats(lit.input(SMOOTH, c))),
            over_w: floats(lit.system(SysValue::PositionW)).map(|w| 1.0 / w),
            coverage: spread(lit.system(SysValue::Coverage)),
            samples: self.places,
            count: self.samples,
        };
        // Slots of nobody are not divided by.
        pixels.over_w.iter_mut().filter(|w| !w.is_finite()).for_each(|w| *w = 1.0);
        let sample = spread(lit.system(SysValue::SampleIndex));
        let depth = floats(lit.system(SysValue::PositionZ));
        let primitive = lit.input(NUMBER, 0)[4 * quads[0].half] as usize;
        let front = lit.system(SysValue::FrontFace)[4 * quads[0].half] != 0;
        let (x, y) = (lit.system(SysValue::PositionX), lit.system(SysValue::PositionY));

        let wide = width.quads / 2;
        let rows = |row: &[u32; SLOTS]| -> Vec<[u32; 8]> { (0..wide).map(|n| core::array::from_fn(|l| row[8 * n + l])).collect() };
        // The three places of a value: the centre, the centroid, the sample.
        let offset = |slot: usize, place: u32| match place {
            0 => [0.0; 2],
            1 => pixels.centroid(slot),
            _ => pixels.sample(sample[slot]),
        };

        let p = &self.vertices.primitives[primitive];
        let mut start = [0u32; 16];
        start[0] = u32::from(covers(self.extra)) << 12 | u32::from(gives_depth(self.extra)) << 13;
        start[4] = self.world.table.offset;
        for q in quads {
            start[8] |= sample[4 * q.slot] << (4 * q.slot);
            start[10 + q.slot] = f32::from_bits(x[4 * q.half]) as u32 | (f32::from_bits(y[4 * q.half]) as u32) << 16;
        }
        start[8] |= self.samples << 16;
        let by_sample = per_sample(self.extra) && self.samples > 1;
        let pair = if by_sample { sample[4 * quads[0].slot] as usize / width.quads * width.quads / 2 } else { 0 };
        let [layer, viewport] = [1, 2].map(|n| self.vertices.word(p.flat, n));
        start[9] = (viewport? & 15) << 27 | (layer? & 0x7ff) << 16 | u32::from(!front) << 15 | (pair as u32) << 6;
        start[15] = dispatched << 16 | dispatched;

        let mut outputs = Outputs { per_sample: by_sample, ..Outputs::default() };
        self.scratch.with(|space, place| {
            start[3] = self.world.samplers as u32 | space;
            start[5] = place(0);
            outputs.start = start;
            let mut r = Payload::new();
            let (first, second) = start.split_at(8);
            r.push(first.try_into().expect("eight of sixteen"))?;
            r.push(second.try_into().expect("eight of sixteen"))?;

            for mode in (0..6).filter(|m| self.wm >> (11 + m) & 1 == 1) {
                let at: [[f32; 2]; SLOTS] = core::array::from_fn(|slot| pixels.at(slot, mode < 3, offset(slot, mode % 3)));
                for n in 0..wide {
                    for weight in 0..2 {
                        r.push(core::array::from_fn(|l| at[8 * n + l][weight].to_bits()))?;
                    }
                }
            }
            let place = [0, 0, 1, 2][bits(self.wm, 18, 17) as usize];
            if bits(self.extra, 24, 24) == 1 {
                r.extend(&rows(&core::array::from_fn(|slot| moved(&depth, slot, offset(slot, place)).to_bits())))?;
            }
            if bits(self.extra, 23, 23) == 1 {
                r.extend(&rows(&core::array::from_fn(|slot| (1.0 / moved(&pixels.over_w, slot, offset(slot, place))).to_bits())))?;
            }
            if let kind @ 2..=3 = bits(self.ps_flags, 4, 3) {
                // Sixteenths from the upper left corner, two bytes a slot.
                let half = |slot: usize| offset(slot, kind - 1).map(|o| ((o + 0.5) * 16.0) as u32);
                r.push(core::array::from_fn(|n| {
                    let [[ax, ay], [bx, by]] = [half(2 * n), half(2 * n + 1)];
                    ax | ay << 8 | bx << 16 | by << 24
                }))?;
            }
            if bits(self.extra, 1, 0) == 1 {
                r.extend(&rows(&pixels.coverage))?;
            }
            if bits(self.extra, 18, 18) == 1 {
                let corner = |s: usize, c: usize| if s < self.samples as usize { ((self.places[s][c] + 0.5) * 16.0) as u32 } else { 0 };
                r.push(core::array::from_fn(|n| (0..4).fold(0, |w, b| w | corner(n % 4 * 4 + b, n / 4) << (8 * b))))?;
            }
            r.skip_to(width.start)?;
            r.extend(&self.constants)?;
            for n in 0..self.attributes.len() {
                r.extend(&self.attribute(n, primitive)?)?;
            }

            // Whole quads run where the state wants them to, for slopes.
            let whole = quads.iter().fold(0, |m, q| m | 15 << (4 * q.slot));
            let lanes = if bits(self.ps, 30, 30) == 1 { whole } else { dispatched };
            let mut seat = Seat { pixels: Some(&pixels), outputs: Some(&mut outputs), ..Seat::default() };
            match width.kernel.run(&mut Thread::new(0, lanes), &self.world, &mut seat, &mut r.registers)? {
                Stop::End => Ok(()),
                Stop::Barrier => Err(Error::Invalid("a barrier in a pixel shader")),
            }
        })?;
        if !outputs.last {
            return Err(Error::Invalid("a pixel shader without a last message to its targets"));
        }
        let lit = outputs.lit & dispatched;
        if lit != dispatched && !kills(self.extra) {
            return Err(Error::Invalid("pixels killed by a shader whose state says it kills none"));
        }
        if self.targets.iter().any(|(n, _)| outputs.written[*n] & dispatched != lit) {
            return Err(Error::Unsupported); // some pixels in one target, others in another
        }

        let give = |slot: usize, component: usize, row: &[u32; SLOTS]| {
            for (to, from) in quads.iter().flat_map(Quad::lanes) {
                // SAFETY: the shader's description has ten slots of outputs.
                unsafe { (*call.outputs.add(slot * 4 + component))[to] = row[from] };
            }
        };
        for c in 0..4 {
            self.targets.iter().for_each(|(n, _)| give(*n, c, &outputs.colors[*n][c]));
            // Blending with two colours has one target, and the second's place.
            if !self.targets.iter().any(|(n, _)| *n == 1) {
                give(1, c, &outputs.second[c]);
            }
        }
        if let Some(alpha) = &outputs.alpha {
            give(0, 3, alpha);
        }
        give(DEPTH, 0, &outputs.depth);
        give(COVERAGE, 0, &outputs.coverage);
        for (from, to) in quads.iter().flat_map(Quad::lanes) {
            call.killed |= (dispatched & !lit) >> to << from & 1 << from;
        }
        Ok(())
    }
}

impl Program for Shading<'_> {
    unsafe fn run(&self, call: &mut Call) {
        self.fault.watch(|| self.shade(call));
    }
}
