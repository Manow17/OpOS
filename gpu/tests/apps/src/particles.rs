//! Particles that four centres pull and swirl through a box. A compute shader
//! moves them, a step a picture, with exact operations only: so
//! [`Plain`], the same in Rust, must have the same bits after any number of
//! steps.

use crate::Scene;
use crate::cubes::whole;
use crate::kit::{self, SCREEN, becomes, bits, turns};
use crate::maths::*;
use crate::write::{V, Write, shader};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::*;
use opos_shader::Interpolate::Flat;
use opos_shader::{Bin, Cmp, Op, Place, Shader, Stage, Sys, SysValue, Type, Un};

pub const COUNT: u32 = 16384;
/// Threads of a group.
const GROUP: u32 = 64;
const CENTRES: usize = 4;

/// The time of a step, how strong a centre pulls and swirls, what is left of
/// the speed after a step and after a wall.
const STEP: f32 = 1.0 / 64.0;
const PULL: f32 = 3.5;
const KEPT: f32 = 0.9985;
const BOUNCED: f32 = -0.75;

/// A particle in memory: its place, 0, its speed, 0.
const BYTES: u32 = 32;
pub type Particle = [f32; 8];

/// What a step is told: each centre's place and how it swirls.
pub type Centres = [[f32; 4]; CENTRES];

/// Where the root words are.
mod root {
    /// The particles' address.
    pub const PARTICLES: u32 = 0;
    pub const CENTRES: u32 = 4;
    /// The eye's four rows.
    pub const EYE: u32 = 4;
}

const TINTS: [V3; CENTRES] = [[0.35, 0.12, 0.05], [0.06, 0.2, 0.36], [0.1, 0.3, 0.1], [0.28, 0.08, 0.3]];
pub const NIGHT: [f32; 4] = [0.02, 0.02, 0.05, 1.0];
/// A particle's side in pixels.
pub const SIDE: f32 = 2.0;

pub fn centres(step: u64) -> Centres {
    let t = (step % 6283) as f32 * 0.01;
    core::array::from_fn(|i| {
        let a = t + i as f32 * 1.6;
        [0.6 * cos(a), 0.45 * sin(a * 2.0), 0.6 * sin(a), if i % 2 == 0 { 2.5 } else { -2.5 }]
    })
}

pub fn first(i: u32) -> Particle {
    // Spread by the golden ratio's multiples, each axis with a root of its own.
    let spread = |k: u32| (i.wrapping_mul(k) >> 8) as f32 / (1 << 24) as f32 * 1.8 - 0.9;
    [spread(0x9E37_79B9), spread(0xC2B2_AE35), spread(0x85EB_CA6B), 0.0, 0.0, 0.0, 0.0, 0.0]
}

/// Some of the particles, moved by the processor.
pub struct Plain {
    pub some: Vec<(u32, Particle)>,
    pub steps: u64,
}

impl Plain {
    /// Every `every`th.
    pub fn new(every: u32) -> Plain {
        Plain { some: (0..COUNT).step_by(every as usize).map(|i| (i, first(i))).collect(), steps: 0 }
    }

    pub fn step(&mut self) {
        let centres = centres(self.steps);
        for (i, p) in &mut self.some {
            let [cx, cy, cz, swirl] = centres[*i as usize % CENTRES];
            let away = [cx - p[0], cy - p[1], cz - p[2]];
            let pull = [away[0] * PULL + away[2] * swirl, away[1] * PULL, away[2] * PULL - away[0] * swirl];
            for k in 0..3 {
                let speed = (p[4 + k] + pull[k] * STEP) * KEPT;
                let at = p[k] + speed * STEP;
                let out = at.abs() > 1.0;
                p[4 + k] = if out { speed * BOUNCED } else { speed };
                p[k] = if out { if at < 0.0 { -1.0 } else { 1.0 } } else { at };
            }
        }
        self.steps += 1;
    }

    /// Whether `all`, the GPU's after as many steps, have the same bits.
    pub fn same(&self, all: &[Particle]) -> bool {
        self.some.iter().all(|(i, p)| all[*i as usize].map(f32::to_bits) == p.map(f32::to_bits))
    }
}

/// The same step as [`Plain::step`].
fn step() -> Result<Arc<Shader>, Error> {
    shader(Stage::Compute, |w| {
        w.0.group([GROUP, 1, 1], 0);
        let (group, local) = (w.system(SysValue::GroupX), w.system(SysValue::LocalX));
        let (threads, bytes, half) = (w.i(GROUP as i32), w.i(BYTES as i32), w.i(16));
        let first = w.0.bin(Bin::Mul, group, threads);
        let i = w.add(first, local);
        let at = w.mul(i, bytes);
        let speed_at = w.add(at, half);
        let from = Place::Root(root::PARTICLES);
        let place = w.0.op_as(Type::F32, 3, Op::Load { from, at });
        let speed = w.0.op_as(Type::F32, 3, Op::Load { from, at: speed_at });

        let last = w.i(CENTRES as i32 - 1);
        let which = w.0.bin(Bin::And, i, last);
        let [cx, cy, cz, swirl]: [V; 4] = core::array::from_fn(|k| {
            let all: [V; CENTRES] = core::array::from_fn(|c| w.root::<1>(root::CENTRES + 4 * c as u32 + k as u32)[0]);
            (0..CENTRES - 1).rev().fold(all[CENTRES - 1], |v, c| {
                let c_is = w.i(c as i32);
                let on = w.0.cmp(Cmp::Eq, which, c_is);
                w.0.select(on, all[c], v)
            })
        });
        let away = [w.sub(cx, place[0]), w.sub(cy, place[1]), w.sub(cz, place[2])];
        let mut pull = away.map(|a| w.scaled(a, PULL));
        let (x, z) = (w.mul(away[2], swirl), w.mul(away[0], swirl));
        pull[0] = w.add(pull[0], x);
        pull[2] = w.sub(pull[2], z);

        let zero = w.f(0.0);
        let (one, other) = (w.f(1.0), w.f(-1.0));
        let moved: [(V, V); 3] = core::array::from_fn(|k| {
            let more = w.scaled(pull[k], STEP);
            let speed = w.add(speed[k], more);
            let speed = w.scaled(speed, KEPT);
            let far = w.scaled(speed, STEP);
            let at = w.add(place[k], far);
            let size = w.0.un(Un::Abs, at);
            let out = w.0.cmp(Cmp::Lt, one, size);
            let below = w.0.cmp(Cmp::Lt, at, zero);
            let wall = w.0.select(below, other, one);
            let back = w.scaled(speed, BOUNCED);
            (w.0.select(out, wall, at), w.0.select(out, back, speed))
        });
        for (at, v) in [(at, moved.map(|m| m.0)), (speed_at, moved.map(|m| m.1))] {
            w.0.op(0, Op::Store { to: from, at, values: [v[0], v[1], v[2], zero], count: 4 });
        }
    })
}

/// A particle as a point: the faster, the brighter.
fn point() -> Result<Arc<Shader>, Error> {
    shader(Stage::Vertex, |w: &mut Write| {
        let (at, speed): ([V; 3], [V; 3]) = (w.input(0, Flat), w.input(1, Flat));
        let place: [V; 4] = w.moved(root::EYE, at);
        w.give(0, Some(Sys::Position), &place);
        let side = w.f(SIDE);
        w.give(1, Some(Sys::PointSize), &[side]);
        let (id, last) = (w.system(SysValue::VertexId), w.i(CENTRES as i32 - 1));
        let which = w.0.bin(Bin::And, id, last);
        let fast = w.dot(&speed, &speed);
        let bright = w.line(fast, 0.35, 0.5);
        let limit = w.f(1.5);
        let bright = w.0.bin(Bin::Min, bright, limit);
        let color: [V; 3] = core::array::from_fn(|k| {
            let last = w.f(TINTS[CENTRES - 1][k]);
            let tint = (0..CENTRES - 1).fold(last, |v, c| {
                let (c_is, tint) = (w.i(c as i32), w.f(TINTS[c][k]));
                let on = w.0.cmp(Cmp::Eq, which, c_is);
                w.0.select(on, tint, v)
            });
            w.mul(tint, bright)
        });
        w.give(2, None, &color);
    })
}

fn glow() -> Result<Arc<Shader>, Error> {
    shader(Stage::Pixel, |w| {
        let [r, g, b] = w.input(2, Flat);
        let one = w.f(1.0);
        w.give(0, None, &[r, g, b, one]);
    })
}

/// From the box to picture `n` of this size.
pub fn eye(n: u64, width: u32, height: u32) -> Matrix {
    let around = (n % 6283) as f32 * 0.005;
    let from = [2.9 * cos(around), 0.8, 2.9 * sin(around)];
    times(&perspective(0.42, width as f32 / height as f32, 0.5, 10.0), &view(from, scaled(from, -1.0)))
}

pub struct Particles {
    start: Buffer,
    now: Buffer,
    /// How many steps `now` has made once the lists so far have run; None:
    /// it holds nothing yet.
    steps: Option<u64>,
    plain: Plain,
    moves: Arc<dyn Pipeline>,
    points: Arc<dyn Pipeline>,
}

impl Particles {
    pub fn new(device: &Device) -> Result<Particles, Error> {
        let start: Vec<f32> = (0..COUNT).flat_map(first).collect();
        let start = kit::buffer(device, &bits(&start))?;
        let mut points = kit::plain(point()?, glow()?);
        points.topology = Topology::Points;
        points.elements = [0, 16].into_iter().zip(0..).map(|(offset, input)| Element { slot: 0, format: Format::Rgb32Float, offset, instances: 0, input }).collect();
        let sum = Blend { src: Factor::One, dst: Factor::One, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::Zero, op_alpha: BlendOp::Add };
        points.targets[0].blend = Some(sum);
        Ok(Particles {
            now: device.buffer(start.size)?,
            start,
            steps: None,
            plain: Plain::new(16),
            moves: device.compute(&ComputeDesc { shader: step()? })?,
            points: device.graphics(&points)?,
        })
    }

    /// The particles; only while no list runs.
    pub fn now(&self) -> &[Particle] {
        // SAFETY: the buffer has COUNT particles of eight floats, aligned to
        // a page, and nothing writes it meanwhile.
        unsafe { core::slice::from_raw_parts(self.now.memory.cpu.add(self.now.offset as usize).cast(), COUNT as usize) }
    }
}

impl Scene for Particles {
    /// Picture `n` shows them after `n` steps; from the start again where
    /// that is less than before.
    fn draw(&mut self, list: &mut List, target: &Texture, n: u64) -> Result<(), Error> {
        debug_assert!(target.desc.format == SCREEN);
        let done = self.steps.filter(|s| *s <= n).unwrap_or_else(|| {
            list.push(Command::CopyBuffer { from: self.start.clone(), to: self.now.clone() });
            turns(list, &self.now, Use::CopyTo, Use::Storage);
            0
        });
        list.push(Command::Pipeline(self.moves.clone()));
        list.root_address(true, root::PARTICLES, kit::address(&self.now));
        for step in done..n {
            list.root(true, root::CENTRES, &bits(centres(step).as_flattened()));
            list.push(Command::Dispatch { groups: [COUNT / GROUP, 1, 1] });
            turns(list, &self.now, Use::Storage, Use::Storage);
        }
        self.steps = Some(n);
        turns(list, &self.now, Use::Storage, Use::Vertex);

        list.targets(&[target], None);
        list.push(Command::ClearColor { target: whole(target), color: NIGHT, areas: Vec::new() });
        list.push(Command::Pipeline(self.points.clone()));
        list.root(false, root::EYE, &bits(eye(n, target.desc.width, target.desc.height).as_flattened()));
        list.push(Command::Vertices { slot: 0, address: kit::address(&self.now), size: self.now.size as u32, stride: BYTES });
        list.push(Command::Draw { vertices: COUNT, instances: 1, first: 0, first_instance: 0 });
        becomes(list, target, Use::Target, Use::Screen);
        Ok(())
    }

    fn check(&mut self) -> Result<(), &'static str> {
        let Some(steps) = self.steps else { return Ok(()) };
        if self.plain.steps > steps {
            self.plain = Plain::new(16);
        }
        while self.plain.steps < steps {
            self.plain.step();
        }
        if self.plain.same(self.now()) { Ok(()) } else { Err("the GPU moved the particles otherwise than the processor") }
    }
}
