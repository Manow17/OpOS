//! What the tests of the rasterizer share: shaders that are Rust functions,
//! targets, crews, random numbers.
#![allow(dead_code)]

use opos_gputypes::backend::Crew;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_raster::{Counts, Drawing, Plane, Stream};
use opos_shader::run::{Call, Help, LANES, Lanes, Program};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Lanes, slot by slot, component by component.
pub struct In<'a>(pub &'a [Lanes]);
impl In<'_> {
    pub fn f(&self, slot: usize, c: usize, lane: usize) -> f32 {
        f32::from_bits(self.0[slot * 4 + c][lane])
    }
}

/// What a shader made of a function sees of its call.
pub struct Run<'a> {
    pub call: &'a mut Call,
    slots: (usize, usize),
}
impl Run<'_> {
    pub fn lanes(&self) -> impl Iterator<Item = usize> + use<> {
        let live = self.call.live;
        (0..LANES).filter(move |l| live >> l & 1 != 0)
    }
    pub fn helper(&self, lane: usize) -> bool {
        self.call.helpers >> lane & 1 != 0
    }
    pub fn word(&self, slot: usize, c: usize, lane: usize) -> u32 {
        assert!(slot < self.slots.0);
        // SAFETY: the rasterizer gives as many slots as the shader declares.
        unsafe { (&*self.call.inputs.add(slot * 4 + c))[lane] }
    }
    pub fn f(&self, slot: usize, c: usize, lane: usize) -> f32 {
        f32::from_bits(self.word(slot, c, lane))
    }
    pub fn system(&self, v: SysValue, lane: usize) -> u32 {
        // SAFETY: there is one for each value.
        unsafe { (&*self.call.system.add(v as usize))[lane] }
    }
    pub fn set(&mut self, slot: usize, c: usize, lane: usize, v: u32) {
        assert!(slot < self.slots.1);
        // SAFETY: as above.
        unsafe { (&mut *self.call.outputs.add(slot * 4 + c))[lane] = v }
    }
    pub fn set4(&mut self, slot: usize, lane: usize, v: [f32; 4]) {
        for (c, v) in v.into_iter().enumerate() {
            self.set(slot, c, lane, v.to_bits());
        }
    }
}

/// A shader that is a Rust function.
pub struct Native<F>(Arc<Shader>, F);
impl<F: Fn(&mut Run) + Send + Sync> Program for Native<F> {
    unsafe fn run(&self, call: &mut Call) {
        (self.1)(&mut Run { call, slots: (self.0.inputs.len(), self.0.outputs.len()) })
    }
}

pub fn io(kind: Interpolate) -> Io {
    Io { mask: 15, kind, system: None }
}
pub fn sys(s: Sys) -> Io {
    Io { mask: 15, kind: Interpolate::Smooth, system: Some(s) }
}

pub fn shader(stage: Stage, inputs: Vec<Io>, outputs: Vec<Io>) -> Shader {
    Shader { stage, values: vec![], vars: vec![], blocks: vec![vec![]], inputs, outputs, group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None }
}

/// Says which system values a shader reads, as its instructions would.
pub fn asking(mut s: Shader, values: &[SysValue]) -> Shader {
    s.blocks[0].extend(values.iter().map(|&v| Inst { first: Value(0), count: 1, op: Op::System(v) }));
    s
}

pub fn native<F: Fn(&mut Run) + Send + Sync>(s: Shader, f: F) -> (Arc<Shader>, Native<F>) {
    let s = Arc::new(s);
    (s.clone(), Native(s, f))
}

/// Position and `n` slots of four floats, straight from one vertex buffer.
pub fn pass(kinds: &[Interpolate]) -> (Arc<Shader>, Native<impl Fn(&mut Run) + Send + Sync + use<>>) {
    let n = kinds.len();
    let mut outputs = vec![sys(Sys::Position)];
    outputs.extend(kinds.iter().map(|&k| io(k)));
    native(shader(Stage::Vertex, vec![io(Interpolate::Flat); n + 1], outputs), move |r| {
        for l in r.lanes() {
            for s in 0..=n {
                for c in 0..4 {
                    let v = r.word(s, c, l);
                    r.set(s, c, l, v);
                }
            }
        }
    })
}

/// The layout of [`pass`]'s buffer.
pub fn elements(slots: u32) -> Vec<Element> {
    (0..slots).map(|i| Element { slot: 0, format: Format::Rgba32Float, offset: i * 16, instances: 0, input: i }).collect()
}

pub fn stream<T>(v: &[T], stride: usize) -> Stream {
    Stream { base: v.as_ptr().cast(), size: std::mem::size_of_val(v) as u32, stride: stride as u32 }
}

pub const KEEP: StencilFace = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };

pub fn desc(vertex: &Arc<Shader>, pixel: Option<&Arc<Shader>>, elements: Vec<Element>, format: Format, samples: u32) -> GraphicsDesc {
    GraphicsDesc {
        vertex: vertex.clone(),
        middle: None,
        pixel: pixel.cloned(),
        elements,
        topology: Topology::Triangles,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
        depth: Depth { test: None, write: false, stencil: false, read_mask: 0xff, write_mask: 0xff, front: KEEP, back: KEEP },
        depth_format: Format::Unknown,
        targets: vec![Target { format, blend: None, logic: None, mask: 15 }],
        alpha_to_coverage: false,
        samples,
        sample_mask: u32::MAX,
    }
}

/// A target with its memory.
pub struct Image {
    pub plane: Plane,
    pub bytes: usize,
    memory: Vec<u128>,
}
impl Image {
    pub fn new(w: u32, h: u32, layers: u32, samples: u32, format: Format, bytes: usize) -> Image {
        let row = (w as usize * samples as usize * bytes).next_multiple_of(64);
        let layer = row * h as usize;
        let mut memory = vec![0u128; (layer * layers as usize).div_ceil(16)];
        Image { plane: Plane { base: memory.as_mut_ptr().cast(), row: row as u32, layer: layer as u64, layers, width: w, height: h, samples, format }, bytes, memory }
    }
    pub fn all(&mut self) -> &mut [u8] {
        // SAFETY: the memory is ours.
        unsafe { std::slice::from_raw_parts_mut(self.memory.as_mut_ptr().cast(), self.memory.len() * 16) }
    }
    pub fn at(&self, layer: u32, x: u32, y: u32, s: u32) -> &[u8] {
        let p = &self.plane;
        let at = layer as usize * p.layer as usize + y as usize * p.row as usize + (x * p.samples + s) as usize * self.bytes;
        // SAFETY: the memory is ours.
        unsafe { &std::slice::from_raw_parts(self.memory.as_ptr().cast::<u8>(), self.memory.len() * 16)[at..at + self.bytes] }
    }
    pub fn f(&self, x: u32, y: u32, s: u32) -> Vec<f32> {
        self.at(0, x, y, s).chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    }
}

/// `n` threads, fresh for each job.
pub struct Threads(pub usize);
impl Crew for Threads {
    fn threads(&self) -> usize {
        self.0
    }
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        let go = || {
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= jobs {
                    break;
                }
                work(i);
            }
        };
        std::thread::scope(|s| {
            for _ in 1..self.0.min(jobs) {
                s.spawn(go);
            }
            go();
        });
    }
}

unsafe extern "C" fn no_sample(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const opos_shader::run::SampleHow, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
unsafe extern "C" fn no_fetch(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
unsafe extern "C" fn no_write(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32) {}
unsafe extern "C" fn no_atomic(_: *const Call, _: *const Lanes, _: u32, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
unsafe extern "C" fn no_size(_: *const Call, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
unsafe extern "C" fn no_barrier(_: *const Call) {}
pub static HELP: Help = Help { sample: no_sample, fetch: no_fetch, write: no_write, atomic: no_atomic, size: no_size, barrier: no_barrier, ..opos_shader::run::REFUSED };
pub static ROOT: [u32; ROOT_WORDS] = [0; ROOT_WORDS];

/// Scissors that cut nothing off.
pub static EVERYWHERE: [[i32; 4]; 16] = [[0, 0, 16384, 16384]; 16];

pub fn full(w: u32, h: u32) -> Viewport {
    Viewport { x: 0.0, y: 0.0, width: w as f32, height: h as f32, near: 0.0, far: 1.0 }
}

pub fn drawing<'a>(state: &'a GraphicsDesc, vertex: &'a dyn Program, pixel: Option<&'a dyn Program>, target: Option<&Image>, viewports: &'a [Viewport], data: Stream, count: u32) -> Drawing<'a> {
    let mut streams = [None; 32];
    streams[0] = Some(data);
    let mut color = [None; 8];
    color[0] = target.map(|t| t.plane);
    Drawing {
        state,
        topology: state.topology,
        vertex,
        pixel,
        color,
        depth: None,
        viewports,
        scissors: &EVERYWHERE,
        blend: [0.0; 4],
        stencil: 0,
        streams,
        indices: None,
        first: 0,
        count,
        base: 0,
        first_instance: 0,
        instances: 1,
        root: &ROOT,
        views: std::ptr::null(),
        samplers: std::ptr::null(),
        help: &HELP,
        stop: &opos_shader::run::NEVER,
    }
}

pub fn draw(d: &Drawing, threads: usize) -> Counts {
    // SAFETY: the tests' memory is theirs.
    unsafe { opos_raster::draw(d, &Threads(threads)) }
}

/// xorshift64*, as in `warp/*.cpp`.
pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(2685821657736338717) >> 32) as u32
    }
    pub fn between(&mut self, a: i32, b: i32) -> i32 {
        a + (self.next() % (b - a + 1) as u32) as i32
    }
    pub fn unit(&mut self) -> f32 {
        self.next() as f32 / 4294967296.0
    }
    pub fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.next() as usize % v.len()]
    }
}

/// A corner given in pixels of a `w` x `h` viewport, for w = 1.
pub fn at(x: f32, y: f32, w: f32, h: f32, z: f32) -> [f32; 4] {
    [x / w * 2.0 - 1.0, 1.0 - y / h * 2.0, z, 1.0]
}
