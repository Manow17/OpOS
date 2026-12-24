//! A batch by hand: its state in memory, its packets' words, and the shaders'
//! instructions. The numbers come from the manual, not from the code tested.
#![allow(dead_code)]

use super::common::*;
use super::ram::Ram;
use super::surface::{Image, image};
use opos_gputypes::{Crew, Error};
use opos_xe_eu::replay;
use opos_xe_isa::{Instr, Num, Opcode, Operand, TokenUse, encode};
use opos_xe_model::Packet;
use opos_xe_model::decode::{self, COPY, RENDER, order::Order};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const SURFACES: u64 = 0x1_0000;
pub const TABLES: u64 = 0x1_8000;
pub const DYNAMIC: u64 = 0x2_0000;
pub const CODE: u64 = 0x3_0000;
pub const VERTICES: u64 = 0x4_0000;
pub const INDICES: u64 = 0x4_8000;
pub const DATA: u64 = 0x5_0000;
pub const TARGET: u64 = 0x10_0000;
pub const TARGET_2: u64 = 0x14_0000;
pub const DEPTH: u64 = 0x18_0000;
pub const STENCIL: u64 = 0x1c_0000;
pub const TEXTURE: u64 = 0x20_0000;
const MEMORY: usize = 0x28_0000;

/// Places from the dynamic state's start.
pub const VIEWPORT: u64 = 0;
const DEPTHS: u64 = 0x40;
const SCISSOR: u64 = 0x80;
pub const BLEND: u64 = 0xc0;
const COLOR: u64 = 0x140;
pub const SAMPLERS: u64 = 0x180;
pub const CONSTANTS: u64 = 0x200;
pub const DESCRIPTORS: u64 = 0x400;

/// Pixels of a side.
pub const SIDE: u32 = 64;
pub const RGBA8: u32 = 0xc7;
pub const RGBA32F: u32 = 0;
pub const RGB32F: u32 = 0x40;
pub const TILE_Y: u32 = 3;

pub fn bits(v: f32) -> u32 {
    v.to_bits()
}

/// The state's packets by their opcodes, those of a plain draw at first.
pub struct Batch {
    pub ram: Ram,
    /// Commands done with.
    pub words: Vec<u32>,
    pub state: BTreeMap<u32, Vec<u32>>,
}

pub fn three(kind: u32, body: &[u32]) -> Vec<u32> {
    [&[3 << 29 | 3 << 27 | kind << 16 | (body.len() as u32 - 1)], body].concat()
}

impl Batch {
    pub fn empty() -> Batch {
        Batch { ram: Ram::new(MEMORY), words: Vec::new(), state: BTreeMap::new() }
    }

    /// Everything a draw needs: one target of 64x64, no depth.
    pub fn new() -> Batch {
        let mut b = Batch::empty();
        b.flush();
        b.words.push(0x6904_0300);
        b.bases();
        b.words.push(0x680b_0001);
        b.target(0, &target(RGBA8), TARGET);
        let (half, zero) = (bits(SIDE as f32 / 2.0), bits(0.0));
        let border = bits(SIDE as f32 - 1.0);
        b.ram.words(DYNAMIC + VIEWPORT, &[half, bits(-32.0), bits(1.0), half, half, zero, 0, 0, bits(-2.0), bits(2.0), bits(-2.0), bits(2.0), zero, border, zero, border]);
        b.ram.words(DYNAMIC + DEPTHS, &[zero, bits(1.0)]);
        b.scissor([0, 0, SIDE, SIDE]);
        b.set(0x05, &[7 << 29 | 1 << 24, 0, 0, 0, 0, 0, 0]);
        b.set(0x06, &[7 << 29, 0, 0, 0, 0, 0, 0]);
        b.set(0x07, &[0; 4]);
        b.set(0x0c, &[!0]);
        b.set(0x0d, &[0]);
        b.set(0x0e, &[COLOR as u32 | 1]);
        b.set(0x0f, &[SCISSOR as u32]);
        [0x11, 0x1b, 0x1c, 0x1d, 0x1e].iter().zip([9, 8, 4, 10, 4]).for_each(|(kind, n)| b.set(*kind, &vec![0; n]));
        b.set(0x12, &[1 << 10, 1 << 31 | 1 << 28, 0]);
        b.set(0x13, &[128 << 12 | 1 << 1, 0, 1 << 11 | 8]);
        b.set(0x18, &[0xffff]);
        b.set(0x21, &[VIEWPORT as u32]);
        b.set(0x23, &[DEPTHS as u32]);
        b.set(0x24, &[BLEND as u32 | 1]);
        b.set(0x26, &[0]);
        b.set(0x2a, &[0]);
        b.set(0x2b, &[SAMPLERS as u32]);
        b.set(0x2f, &[SAMPLERS as u32]);
        b.set(0x4a, &[0]);
        b.set(0x4b, &[4]);
        b.set(0x4c, &[0]);
        b.set(0x4d, &[1 << 30]);
        b.set(0x4e, &[0; 3]);
        b.set(0x50, &[1 << 26 | 1 << 16 | 1 << 1 | 1, 0, 0, 0]);
        b.set(0x56, &[0; 2]);
        // No constants, for all stages.
        b.state.insert(0x6d, vec![0x786d_1f00, 0]);
        b.set(0x100, &[0, (SIDE - 1) << 16 | (SIDE - 1), 0]);
        b.set(0x119, &[TABLES as u32 | 1 << 11, 0, 0x4000]);
        b.vertex_shader(&vertex_shader(1), 2);
        b
    }

    /// STATE_BASE_ADDRESS.
    pub fn bases(&mut self) {
        let mut w = [0; 22];
        w[0] = 0x6101_0014;
        w[1] = 1;
        for (n, base) in [(4, SURFACES), (6, DYNAMIC), (8, DATA), (10, CODE), (16, SURFACES), (19, DYNAMIC)] {
            w[n] = base as u32 | 1;
        }
        (12..16).for_each(|n| w[n] = 0xffff_f001);
        (w[18], w[21]) = (0x1f_f000, 0xf000);
        self.words.extend(w);
    }

    pub fn set(&mut self, kind: u32, body: &[u32]) {
        self.state.insert(kind, three(kind, body));
    }

    /// A binding table's entry, for all stages. The pool's entries have 16
    /// bits, which stand for bits 21 to 6 of a state's place (9:522).
    pub fn target(&mut self, n: u64, i: &Image, base: u64) {
        self.ram.words(SURFACES + 64 * n, &image(i, base));
        self.ram.put(TABLES + n * 2, &(n as u16).to_le_bytes());
    }

    /// Entries of 32 bits instead, bits 31 to 6 of a state's place: tables at
    /// multiples of 256 bytes, or no pool.
    pub fn wide_table(&mut self, entries: u32) {
        (0..entries).for_each(|n| self.ram.words(TABLES + u64::from(n) * 4, &[64 * n]));
    }

    /// The pixels from the first corner to before the second.
    pub fn scissor(&mut self, [x0, y0, x1, y1]: [u32; 4]) {
        self.ram.words(DYNAMIC + SCISSOR, &[y0 << 16 | x0, (y1 - 1) << 16 | (x1 - 1)]);
    }

    pub fn code(&mut self, at: u64, program: &[Instr]) {
        for (n, i) in program.iter().enumerate() {
            self.ram.put(CODE + at + 16 * n as u64, &encode(i).unwrap_or_else(|e| panic!("instruction {n}: {e:?}: {i:?}")));
        }
    }

    /// With `elements` of four numbers each in its registers from r2 on.
    pub fn vertex_shader(&mut self, program: &[Instr], elements: u32) {
        self.code(0, program);
        let size = 4;
        self.set(0x30, &[4 << 25 | (size - 1) << 16 | 192]);
        [0x31, 0x32, 0x33].iter().for_each(|k| self.set(*k, &[4 << 25]));
        self.set(0x10, &[0, 0, 0, 0, 0, 2 << 20 | elements.div_ceil(2) << 11, 100 << 22 | 1 << 10 | 1 << 2 | 1, 1 << 21 | 1 << 16]);
    }

    /// `widths`: 1 for eight pixels, 2 for sixteen, 3 for both. The programs
    /// have `attributes` from r4 and r6 on.
    pub fn pixel_shader(&mut self, eight: &[Instr], sixteen: &[Instr], widths: u32, attributes: u32) {
        self.code(0x4000, eight);
        self.code(0x6000, sixteen);
        let [first, second] = match widths {
            1 => [(0x4000, 4), (0, 0)],
            2 => [(0x6000, 6), (0, 0)],
            _ => [(0x4000, 4), (0x6000, 6)],
        };
        self.set(0x20, &[first.0, 0, 1 << 30, 0, 0, 63 << 23 | widths, first.1 << 16 | second.1, 0, 0, second.0, 0]);
        self.set(0x14, &[1 << 31 | 1 << 11]);
        self.set(0x4f, &[1 << 31 | u32::from(attributes > 0) << 8]);
        self.set(0x1f, &[1 << 29 | 1 << 28 | attributes << 22 | attributes.div_ceil(2).max(1) << 11 | 1 << 5, 0, 0, !0, !0]);
    }

    /// Vertices of two times four floats: position and colour.
    pub fn vertices(&mut self, all: &[[[f32; 4]; 2]]) {
        let words: Vec<u32> = all.iter().flatten().flatten().map(|v| v.to_bits()).collect();
        self.ram.words(VERTICES, &words);
        self.set(0x08, &[1 << 14 | 32, VERTICES as u32, 0, words.len() as u32 * 4]);
        self.set(0x09, &[element(0, RGBA32F, 0), ALL, element(0, RGBA32F, 16), ALL]);
        [0, 1].iter().for_each(|n| self.instancing(*n, None));
    }

    pub fn instancing(&mut self, element: u32, rate: Option<u32>) {
        // The builder's own numbers: the packet is the same for each element.
        self.state.insert(0x4900 + element, three(0x49, &[u32::from(rate.is_some()) << 8 | element, rate.unwrap_or(0)]));
    }

    pub fn blend(&mut self, first: u32, entries: &[[u32; 2]]) {
        self.ram.words(DYNAMIC + BLEND, &[first]);
        entries.iter().enumerate().for_each(|(n, e)| self.ram.words(DYNAMIC + BLEND + 4 + 8 * n as u64, e));
    }

    pub fn blend_constant(&mut self, color: [f32; 4]) {
        self.ram.words(DYNAMIC + COLOR + 8, &color.map(f32::to_bits));
    }

    /// 3DPRIMITIVE after all of the state.
    pub fn draw(&mut self, indexed: bool, [count, start, instances, first_instance, base]: [u32; 5]) {
        self.state.values().for_each(|p| self.words.extend(p));
        self.words.extend([0x7b00_0005, u32::from(indexed) << 8, count, start, instances, first_instance, base]);
    }

    /// Colours before depth, whose stall holds them back.
    pub fn flush(&mut self) {
        self.words.extend([0x7a00_0004, 1 << 20 | 1 << 12, 0, 0, 0, 0]);
        self.words.extend([0x7a00_0004, 1 << 20 | 1 << 13 | 1 << 10 | 1 << 5 | 1, 0, 0, 0, 0]);
    }

    /// The commands cut apart: here, and by the engine's model.
    pub fn packets(&self, engine: u8) -> Vec<Packet> {
        let packets = self.cut(engine);
        let mut order = Order::new(engine);
        packets.iter().for_each(|p| order.next(p).unwrap_or_else(|b| panic!("{b:x?}")));
        packets
    }

    /// The commands alone, whatever their order.
    pub fn cut(&self, engine: u8) -> Vec<Packet> {
        let words = [&self.words[..], &[0x0500_0000]].concat();
        decode::batch(engine, 0x1000, &words).unwrap_or_else(|b| panic!("{b:x?}"))
    }

    pub fn run(&self) -> Result<Vec<Vec<u8>>, Error> {
        replay(&self.packets(RENDER), &self.ram, &Threads(4))
    }

    pub fn copies(&self) -> Result<Vec<Vec<u8>>, Error> {
        replay(&self.packets(COPY), &self.ram, &Threads(1))
    }

    /// The one target's pixels.
    pub fn picture(&self) -> Picture {
        let mut all = self.run().unwrap();
        assert_eq!(all.len(), 1);
        Picture(all.remove(0))
    }
}

pub struct Picture(pub Vec<u8>);

impl Picture {
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.sample(1, x, y, 0)
    }

    pub fn sample(&self, samples: u32, x: u32, y: u32, s: u32) -> [u8; 4] {
        self.0[((y * SIDE + x) * samples + s) as usize * 4..][..4].try_into().unwrap()
    }

    /// Every pixel is what `expected` says of its centre, to a unit.
    pub fn check(&self, expected: impl Fn(f32, f32) -> [f32; 4]) {
        for (x, y) in (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)) {
            let (got, want) = (self.at(x, y), expected(x as f32 + 0.5, y as f32 + 0.5));
            let near = got.iter().zip(want).all(|(g, w)| (f32::from(*g) - w.clamp(0.0, 1.0) * 255.0).abs() <= 1.0);
            assert!(near, "{x} {y}: {got:?}, not {:?}", want.map(|w| w * 255.0));
        }
    }
}

/// A target of 64x64, in tiles of the Y kind.
pub fn target(format: u32) -> Image {
    let bytes = if format == RGBA32F { 16 } else { 4 };
    Image { format, tile: TILE_Y, size: [SIDE; 2], pitch: (SIDE * bytes).next_multiple_of(128), slice: SIDE, layers: 1, mips: 1 }
}

/// All four components from memory.
pub const ALL: u32 = 1 << 28 | 1 << 24 | 1 << 20 | 1 << 16;

pub fn element(buffer: u32, format: u32, offset: u32) -> u32 {
    buffer << 26 | 1 << 25 | format << 16 | offset
}

fn mov(to_reg: u8, from: Operand) -> Instr {
    op(Opcode::Mov, 8, to(to_reg, Num::F, 1), &[from])
}

/// Position and `attributes`, from r2 on, into the URB.
pub fn vertex_shader(attributes: u8) -> Vec<Instr> {
    let mut all: Vec<Instr> = (0..4).map(|n| mov(100 + n, float(0.0))).collect();
    all.extend((0..4).map(|n| mov(104 + n, row(2 + n, Num::F))));
    all.push(message(send(6, 8, null(Num::Ud), 0, [(1, 1), (100, 8)]), 1 << 19 | 7, 0, false));
    all.push(op(Opcode::Mov, 8, to(119, Num::Ud, 1), &[row(1, Num::Ud)]));
    all.extend((0..4 * attributes).map(|n| mov(120 + n, row(6 + n, Num::F))));
    // Behind the header: two times sixteen bytes on.
    all.push(message(send(6, 8, null(Num::Ud), 0, [(119, 1), (120, 4 * attributes)]), 1 << 19 | 2 << 4 | 7, 0, true));
    all
}

/// The rest of a message's two words.
pub fn message(mut i: Instr, descriptor: u32, extended: u32, end: bool) -> Instr {
    use opos_xe_isa::Desc::Imm;
    let m = i.message.as_mut().unwrap();
    let (Imm(a), Imm(b)) = (m.descriptor, m.extended) else { unreachable!() };
    (m.descriptor, m.extended, m.end) = (Imm(a | descriptor), Imm(b | extended), end);
    i.depend.token = Some((1, TokenUse::Set));
    i
}

/// Waits for the last message's answer.
pub fn answered() -> Instr {
    Instr { depend: opos_xe_isa::Depend::token(1, TokenUse::WaitWrite), ..op(Opcode::Sync, 1, Operand::NOTHING, &[]) }
}

/// An attribute's component by the weights in `weights` and the register
/// after it, for eight lanes from `lane` on.
pub fn interpolate(to_reg: u8, setup: u8, component: u8, weights: u8, lane: u8) -> Vec<Instr> {
    let (g, sub) = (setup + component / 2, component % 2 * 4);
    let part = |n| one(g, sub + n, Num::F);
    let mut all = vec![
        op(Opcode::Mul, 8, to(to_reg, Num::F, 1), &[row(weights, Num::F), part(0)]),
        op(Opcode::Mul, 8, to(90, Num::F, 1), &[row(weights + 1, Num::F), part(1)]),
        op(Opcode::Add, 8, to(to_reg, Num::F, 1), &[row(to_reg, Num::F), row(90, Num::F)]),
        op(Opcode::Add, 8, to(to_reg, Num::F, 1), &[row(to_reg, Num::F), part(3)]),
    ];
    all.iter_mut().for_each(|i| i.first_lane = lane);
    all
}

/// A colour's message, the thread's last: eight slots from r124 on or sixteen
/// from r120 on.
pub fn color(lanes: u8) -> Instr {
    let from = if lanes == 8 { (124, 4) } else { (120, 8) };
    let kind = if lanes == 8 { 4 } else { 0 };
    message(send(5, lanes, null(Num::Ud), 0, [from, (0, 0)]), 0xc << 14 | 1 << 12 | kind << 8, 0, true)
}

/// The first attribute as the colour.
pub fn smooth(lanes: u8) -> Vec<Instr> {
    let mut all = Vec::new();
    for c in 0..4 {
        if lanes == 8 {
            all.extend(interpolate(124 + c, 4, c, 2, 0));
        } else {
            all.extend(interpolate(120 + 2 * c, 6, c, 2, 0));
            all.extend(interpolate(121 + 2 * c, 6, c, 4, 8));
        }
    }
    all.push(color(lanes));
    all
}

/// The same colour everywhere.
pub fn plain(rgba: [f32; 4]) -> Vec<Instr> {
    let mut all: Vec<Instr> = rgba.iter().zip(124..).map(|(v, n)| mov(n, float(*v))).collect();
    all.push(color(8));
    all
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
            while let Some(n) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|n| *n < jobs) {
                work(n);
            }
        };
        std::thread::scope(|s| {
            (1..self.0.min(jobs)).for_each(|_| drop(s.spawn(go)));
            go();
        });
    }
}
