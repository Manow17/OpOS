//! Random valid shaders and a world to run them in, for the tests of the
//! interpreter, of the passes and of the compilers (feature `random`).
//!
//! ```ignore
//! let shader = random::shader(seed, &Plan::exact(Stage::Pixel));
//! let mut world = World::new(seed, &shader);
//! let right = world.run(&*interpret(&shader));
//! assert_eq!(world.run(&*compile(&shader)?), right);
//! ```
//!
//! What such a shader does is defined to the bit when its plan is exact: it
//! never looks at a NaN's bits, two lanes never write to one place (but by
//! atomics that may come in any order, whose results it drops), slopes are
//! taken only where all lanes run, a geometry shader writes every output anew
//! before it emits them, and every loop ends.

use crate::build::Builder;
use crate::run::{Call, Help, LANES, Lanes, Program, SampleHow, SoftView};
use alloc::vec;
use alloc::vec::Vec;
use core::array::from_fn;
use core::ffi::c_void;
use opos_gputypes::{ROOT_WORDS, Topology};
use opos_gputypes::front::slot::STREAM;
use opos_gputypes::shader::*;

/// Numbers from a seed (splitmix64).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len() as u64) as usize]
    }

    /// A float likely to matter: an edge, a small number, or any bits.
    pub fn float(&mut self) -> f32 {
        const EDGES: &[f32] = &[0.0, -0.0, 1.0, -1.0, 0.5, 1.5, 2.5, -2.5, 1e-39, -1e-39, f32::MIN_POSITIVE, f32::MAX, f32::MIN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 0.999_999_94, 1.000_000_1, 8_388_607.5, 2_147_483_648.0, 4_294_967_296.0, 1e-19, 1e19];
        match self.below(10) {
            0..3 => self.pick(EDGES),
            3..9 => (self.next() as i32 >> self.below(24)) as f32 / 65536.0,
            _ => f32::from_bits(self.next() as u32),
        }
    }

    pub fn int(&mut self) -> u32 {
        const EDGES: &[u32] = &[0, 1, 2, 3, 31, 32, 33, 0xffff, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
        match self.below(4) {
            0 => self.pick(EDGES),
            1 => self.next() as u32,
            _ => (self.next() as i32 >> self.below(32)) as u32,
        }
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

/// What a random shader may have in it.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub stage: Stage,
    pub steps: u32, // about so many operations
    pub flow: bool,
    pub memory: bool,
    pub textures: bool,
    pub longs: bool,   // I64
    pub doubles: bool, // F64
    pub inexact: bool, // the operations that may differ
    pub later: bool,   // waves, inputs elsewhere, 64-bit atomics and the like, which Xe-LP's compiler refuses
}

impl Plan {
    /// Everything that gives the same bits everywhere.
    pub fn exact(stage: Stage) -> Plan {
        Plan { stage, steps: 40, flow: true, memory: true, textures: true, longs: true, doubles: true, inexact: false, later: true }
    }

    /// Any plan at all.
    pub fn any(seed: u64) -> Plan {
        let mut r = Random(mix(seed));
        let stage = r.pick(&[Stage::Vertex, Stage::Pixel, Stage::Compute, Stage::Pixel, Stage::Compute, Stage::Geometry, Stage::Hull, Stage::Domain]);
        Plan { stage, later: true, ..Plan::early(seed) }
    }

    /// Any without what came later.
    pub fn early(seed: u64) -> Plan {
        let mut r = Random(!seed);
        let bits = r.next();
        let on = |k: u32| bits >> k & 3 != 0;
        let stage = r.pick(&[Stage::Vertex, Stage::Pixel, Stage::Compute]);
        Plan { stage, steps: 1 + r.below(80) as u32, flow: on(0), memory: on(2), textures: on(4), longs: on(6), doubles: on(8), inexact: on(10), later: false }
    }
}

/// Four of its lanes leave the loop; the others never do. Each turn counts in
/// output 0 y; who gets behind the loop writes output 0 x.
pub const ENDLESS: &str = "shader vertex out 0 xy flat var i32 0 {
  v0 i32 = system vertex_id v1 i32 = const 1 v2 i32 = const 4 v3 bool = lt v0 v2
  loop 1 {
    v4 i32 = get x0 v5 i32 = add v4 v1 set x0 v5 output 0 y v5
    if v3 2 { break }
  }
  output 0 x v1
}";

// What `World` holds, and the shaders know.
const TABLE: u32 = 2; // the root word of the views' table
const SAMPLERS: u32 = 3;
const TABLE_AT: u32 = 3; // what it says: where in the heap the shader's views start
const ADDRESS: u32 = 4; // the root words of an address
const VIEWS: u32 = 5;
const WRITE_VIEW: u32 = 0;
const COUNT_VIEW: u32 = 4;
const BUFFER: usize = 256; // bytes of a view's buffer
const VIEW_SIZE: u32 = 250; // what the view shows of it
const MEMORY: usize = 2048; // bytes behind the address
const RESULTS: u32 = 1024; // where in them a compute shader leaves its results
const SHARED: u32 = 512;
const SCRATCH: u32 = 64;
const SLOTS: u32 = 2; // of inputs, and of control points

struct Writer {
    r: Random,
    plan: Plan,
    shape: Shape,
    pool: Vec<(Value, Type)>, // what is seen from here
    vars: Vec<(Var, Type)>,
    lane: Value, // the lane's number
    loops: u32,
    returned: bool, // a Return was written, at any depth: lanes may be gone for good
    left: i32,
}

const UN32: &[Un] = &[Un::Neg, Un::Abs, Un::Fract, Un::Floor, Un::Ceil, Un::Trunc, Un::RoundEven, Un::Saturate];
const UN32_INEXACT: &[Un] = &[Un::Sqrt, Un::Rsqrt, Un::Rcp, Un::Exp2, Un::Log2, Un::Sin, Un::Cos];
const UN_INT: &[Un] = &[Un::Neg, Un::Abs, Un::Not, Un::CountBits, Un::FirstLow, Un::FirstHigh, Un::FirstHighSigned, Un::ReverseBits];
const BIN_FLOAT: &[Bin] = &[Bin::Add, Bin::Sub, Bin::Mul, Bin::Min, Bin::Max, Bin::MulLegacy];
const BIN_INT: &[Bin] = &[Bin::Add, Bin::Sub, Bin::Mul, Bin::MulHigh, Bin::MulHighU, Bin::Div, Bin::DivU, Bin::RemU, Bin::Rem, Bin::Min, Bin::Max, Bin::MinU, Bin::MaxU, Bin::And, Bin::Or, Bin::Xor, Bin::Shl, Bin::Shr, Bin::ShrU];
const COMPARE: &[Cmp] = &[Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::LtU, Cmp::LeU];
const ATOMIC: &[AtomicOp] = &[AtomicOp::Add, AtomicOp::And, AtomicOp::Or, AtomicOp::Xor, AtomicOp::Min, AtomicOp::Max, AtomicOp::MinU, AtomicOp::MaxU, AtomicOp::Swap, AtomicOp::CompareSwap];

impl Writer {
    fn keep(&mut self, b: &mut Builder, t: Type, op: Op) -> Value {
        let v = b.op_as(t, 1, op)[0];
        self.pool.push((v, t));
        v
    }

    fn kind(&mut self) -> Type {
        loop {
            let t = self.r.pick(&[Type::F32, Type::F32, Type::F32, Type::I32, Type::I32, Type::I32, Type::Bool, Type::I64, Type::F64]);
            if (self.plan.longs || t != Type::I64) && (self.plan.doubles || t != Type::F64) {
                return t;
            }
        }
    }

    /// A value of this type: one that is there, or a constant.
    fn any(&mut self, b: &mut Builder, t: Type) -> Value {
        if !self.r.chance(12) {
            for _ in 0..12 {
                let (v, is) = self.pool[self.r.below(self.pool.len() as u64) as usize];
                if is == t {
                    return v;
                }
            }
        }
        let bits = match t {
            Type::Bool => self.r.below(2),
            Type::I32 => self.r.int().into(),
            Type::F32 => self.r.float().to_bits().into(),
            Type::I64 => (self.r.int() as i32 as i64 as u64) ^ if self.r.chance(50) { self.r.next() << 32 } else { 0 },
            Type::F64 => if self.r.chance(80) { f64::from(self.r.float()).to_bits() } else { self.r.next() },
        };
        self.keep(b, t, Op::Const(t, bits))
    }

    fn any4(&mut self, b: &mut Builder, t: Type) -> [Value; 4] {
        from_fn(|_| self.any(b, t))
    }

    /// The same number, 0 for a NaN: its bits are the same everywhere.
    fn clean(&mut self, b: &mut Builder, t: Type, v: Value) -> Value {
        if !matches!(t, Type::F32 | Type::F64) {
            return v;
        }
        let zero = b.one(Op::Const(t, 0));
        let number = b.cmp(Cmp::Eq, v, v);
        b.select(number, v, zero)
    }

    /// A value whose 32 bits tell all of `v`'s apart, more or less.
    fn word(&mut self, b: &mut Builder, (v, t): (Value, Type)) -> Value {
        let v = self.clean(b, t, v);
        match t {
            Type::Bool => b.convert(Conv::BoolToInt, Type::I32, v),
            Type::I32 | Type::F32 => v,
            _ => {
                let long = if t == Type::F64 { b.convert(Conv::Bits, Type::I64, v) } else { v };
                let by = b.one(Op::Const(Type::I64, 32));
                let high = b.bin(Bin::ShrU, long, by);
                let both = b.bin(Bin::Xor, long, high);
                b.convert(Conv::Narrow, Type::I32, both)
            }
        }
    }

    fn arithmetic(&mut self, b: &mut Builder) {
        let t = self.kind();
        let inexact = self.plan.inexact && self.r.chance(30);
        match self.r.below(10) {
            0..2 => {
                let op = match t {
                    Type::F32 if inexact => self.r.pick(UN32_INEXACT),
                    Type::F32 => self.r.pick(UN32),
                    Type::F64 if inexact => Un::Rcp,
                    Type::F64 => self.r.pick(&UN32[..2]),
                    Type::I32 => self.r.pick(UN_INT),
                    Type::I64 => self.r.pick(&UN_INT[..3]),
                    Type::Bool => Un::Not,
                };
                let a = self.any(b, t);
                self.keep(b, t, Op::Unary(op, a));
            }
            2..6 => {
                let op = match t {
                    Type::F32 | Type::F64 if inexact => Bin::Div,
                    Type::F32 => self.r.pick(BIN_FLOAT),
                    Type::F64 => self.r.pick(&BIN_FLOAT[..5]),
                    Type::Bool => self.r.pick(&[Bin::And, Bin::Or, Bin::Xor]),
                    _ => self.r.pick(BIN_INT),
                };
                let (x, y) = (self.any(b, t), self.any(b, t));
                self.keep(b, t, Op::Binary(op, x, y));
            }
            6 => {
                let (op, t) = match t {
                    Type::Bool => (self.r.pick(&[Tri::Bits, Tri::BitsU]), Type::I32),
                    Type::I32 => (self.r.pick(&[Tri::Bits, Tri::BitsU, Tri::Mad]), t),
                    Type::I64 => (Tri::Mad, t),
                    _ => (self.r.pick(&[Tri::Mad, Tri::Fma]), t),
                };
                let [x, y, z, _] = self.any4(b, t);
                self.keep(b, t, Op::Ternary(op, x, y, z));
            }
            7 => {
                let n = match t {
                    Type::Bool => 2,
                    Type::F32 | Type::F64 => 4,
                    _ => 6,
                };
                let op = self.r.pick(&COMPARE[..n]);
                let (x, y) = (self.any(b, t), self.any(b, t));
                self.keep(b, Type::Bool, Op::Compare(op, x, y));
            }
            8 => {
                let on = self.any(b, Type::Bool);
                let (x, y) = (self.any(b, t), self.any(b, t));
                self.keep(b, t, Op::Select(on, x, y));
            }
            _ => self.conversion(b),
        }
    }

    fn conversion(&mut self, b: &mut Builder) {
        use Type::*;
        let (from, to) = (self.kind(), self.kind());
        let v = self.any(b, from);
        let pick = |w: &mut Self, list: &[Conv]| w.r.pick(list);
        let c = match (from, to) {
            (Bool, _) => {
                self.keep(b, I32, Op::Convert(Conv::BoolToInt, I32, v));
                return;
            }
            (I32, F32) => pick(self, &[Conv::Bits, Conv::IntToFloat, Conv::UintToFloat, Conv::HalfToFloat]),
            (I64, F64) => pick(self, &[Conv::Bits, Conv::IntToFloat, Conv::UintToFloat]),
            (I32 | I64, F32 | F64) => pick(self, &[Conv::IntToFloat, Conv::UintToFloat]),
            (F32, I32) => pick(self, &[Conv::Bits, Conv::FloatToInt, Conv::FloatToUint, Conv::FloatToHalf]),
            (F64, I64) => pick(self, &[Conv::Bits, Conv::FloatToInt, Conv::FloatToUint]),
            (F32 | F64, I32 | I64) => pick(self, &[Conv::FloatToInt, Conv::FloatToUint]),
            (I32, I64) => pick(self, &[Conv::Widen, Conv::WidenU]),
            (F32, F64) => Conv::Widen,
            (I64, I32) | (F64, F32) => Conv::Narrow,
            _ => return,
        };
        let v = if matches!(c, Conv::Bits | Conv::FloatToHalf) { self.clean(b, from, v) } else { v };
        self.keep(b, to, Op::Convert(c, to, v));
    }

    fn view(&mut self, b: &mut Builder, index: u32) -> Bound {
        Bound { table: TABLE, index: b.i32(index as i32), varies: false }
    }

    /// Any of the views, another for each lane perhaps.
    fn some_view(&mut self, b: &mut Builder, table: u32) -> Bound {
        if self.r.chance(70) {
            return Bound { table, ..self.view(b, 0) };
        }
        let (x, n) = (self.any(b, Type::I32), b.i32(3));
        Bound { table, index: b.bin(Bin::And, x, n), varies: true }
    }

    fn masked(&mut self, b: &mut Builder, mask: i32) -> Value {
        let (x, m) = (self.any(b, Type::I32), b.i32(mask));
        b.bin(Bin::And, x, m)
    }

    /// Bytes of a place that are this lane's alone: 32 of them, four words
    /// fit behind the offset.
    fn own(&mut self, b: &mut Builder, words: u8) -> Value {
        let (within, by) = (self.masked(b, if words > 1 { 16 } else { 31 }), b.i32(32));
        b.tri(Tri::Mad, self.lane, by, within)
    }

    fn memory(&mut self, b: &mut Builder) {
        let place = match self.r.below(5) {
            0 | 1 => Place::View(self.view(b, WRITE_VIEW)),
            2 => Place::Root(ADDRESS),
            3 if self.plan.stage == Stage::Compute => Place::Shared,
            _ => Place::Scratch,
        };
        let count = 1 + self.r.below(4) as u8;
        match self.r.below(8) {
            0..4 => {
                let from = if self.r.chance(30) { Place::View(self.some_view(b, TABLE)) } else { place };
                let at = match from {
                    Place::Root(_) => self.masked(b, 0x3ff),
                    _ if self.r.chance(80) => self.masked(b, 0xff),
                    _ => self.any(b, Type::I32),
                };
                let t = self.r.pick(&[Type::I32, Type::F32]);
                let v = b.op_as(t, count, Op::Load { from, at });
                self.pool.extend(v[..usize::from(count)].iter().map(|&v| (v, t)));
            }
            4..6 => {
                let at = if place == Place::Scratch { self.masked(b, 0x4f) } else { self.own(b, count) };
                let values = from_fn(|_| {
                    let t = self.r.pick(&[Type::I32, Type::F32]);
                    let v = self.any(b, t);
                    self.clean(b, t, v)
                });
                b.op(0, Op::Store { to: place, at, values, count });
            }
            6 if place != Place::Scratch => {
                let op = self.r.pick(ATOMIC);
                let t = self.whole();
                let (at, value) = (self.own(b, 1), self.any(b, t));
                let compare = (op == AtomicOp::CompareSwap).then(|| self.any(b, t));
                self.keep(b, t, Op::Atomic { op, on: place, at, value, compare });
            }
            _ => {
                // All lanes at one word: the order may be any, so nobody looks.
                let on = Place::View(self.view(b, COUNT_VIEW));
                let (at, value) = (b.i32(8), self.any(b, Type::I32));
                b.one(Op::Atomic { op: AtomicOp::Add, on, at, value, compare: None });
                let (view, add) = (self.view(b, COUNT_VIEW), self.r.chance(50));
                b.one(Op::Counter { view, add });
            }
        }
    }

    fn texture(&mut self, b: &mut Builder) {
        let view = self.some_view(b, TABLE);
        let pixel = self.plan.stage == Stage::Pixel;
        let offset = from_fn(|_| self.r.below(16) as i8 - 8);
        let (count, t, op) = match self.r.below(10) {
            0..4 => {
                let (sampler, at) = (self.some_view(b, SAMPLERS), self.any4(b, Type::F32));
                let lod = match self.r.below(if pixel { 4 } else { 2 }) {
                    0 => Lod::Exact(self.any(b, Type::F32)),
                    1 => Lod::Gradient(from_fn(|_| self.any(b, Type::F32)), from_fn(|_| self.any(b, Type::F32))),
                    2 => Lod::Bias(self.any(b, Type::F32)),
                    _ => Lod::Auto,
                };
                let compare = self.r.chance(30).then(|| self.any(b, Type::F32));
                let least = (self.plan.later && self.r.chance(30)).then(|| self.any(b, Type::F32));
                (4, Type::F32, Op::Sample { view, sampler, at, lod, least, offset, compare })
            }
            4 => {
                let (sampler, at, channel) = (self.some_view(b, SAMPLERS), self.any4(b, Type::F32), self.r.below(4) as u8);
                (4, self.r.pick(&[Type::I32, Type::F32]), Op::Gather { view, sampler, at, channel, offset, compare: None })
            }
            5 => (4, self.r.pick(&[Type::I32, Type::F32]), Op::Fetch { view, at: self.any4(b, Type::I32), lod: self.any(b, Type::I32), sample: self.any(b, Type::I32) }),
            6 => (4, Type::I32, Op::Size { view, lod: self.any(b, Type::I32) }),
            7 if pixel || self.plan.later => {
                let (sampler, at) = (self.some_view(b, SAMPLERS), self.any4(b, Type::F32));
                let slopes = (!pixel || self.plan.later && self.r.chance(50)).then(|| from_fn(|_| from_fn(|_| self.any(b, Type::F32))));
                (2, Type::F32, Op::LodOf { view, sampler, at, slopes })
            }
            8 => {
                let (at, values) = (self.any4(b, Type::I32), self.any4(b, Type::I32));
                (0, Type::I32, Op::Write { view, at, values })
            }
            _ => {
                let op = self.r.pick(ATOMIC);
                let t = self.whole();
                let (at, value) = (self.any4(b, Type::I32), self.any(b, t));
                (1, t, Op::AtomicTexel { op, view, at, value, compare: (op == AtomicOp::CompareSwap).then(|| self.any(b, t)) })
            }
        };
        let v = if count == 0 { b.op(0, op) } else { b.op_as(t, count, op) };
        self.pool.extend(v[..usize::from(count)].iter().map(|&v| (v, t)));
    }

    /// What an atomic operation takes.
    fn whole(&mut self) -> Type {
        if self.plan.later && self.plan.longs && self.r.chance(30) { Type::I64 } else { Type::I32 }
    }

    /// A vertex or a control point: mostly one there is.
    fn corner(&mut self, b: &mut Builder) -> Value {
        match self.r.below(4) {
            0 => self.any(b, Type::I32),
            1 => self.masked(b, 7),
            _ => {
                let n = self.r.below(3) as i32;
                b.i32(n)
            }
        }
    }

    /// What came with Direct3D: lanes that look at each other, and what only
    /// one kind of shader has.
    fn later(&mut self, b: &mut Builder) {
        let (slot, component) = (self.r.below(SLOTS.into()) as u32, self.r.below(4) as u32);
        let word = self.r.pick(&[Type::I32, Type::F32]);
        match self.r.below(12) {
            0..3 => {
                let on = self.any(b, Type::Bool);
                self.keep(b, Type::I32, Op::Ballot(on));
            }
            3..6 => {
                let t = self.kind();
                let value = self.any(b, t);
                let lane = if self.r.chance(80) { self.masked(b, 7) } else { self.any(b, Type::I32) };
                self.keep(b, t, Op::ReadLane { value, lane });
            }
            6 => {
                let v = self.r.pick(&[SysValue::LaneIndex, SysValue::LaneCount]);
                self.keep(b, Type::I32, Op::System(v));
            }
            7 => {
                let some = self.plan.stage != Stage::Pixel || self.r.chance(50);
                let view = some.then(|| self.some_view(b, TABLE));
                self.keep(b, Type::I32, Op::Samples { view });
            }
            _ => match (self.plan.stage, self.shape.clone()) {
                (Stage::Pixel, _) => {
                    let at = match self.r.below(4) {
                        0 => At::Centroid,
                        1 => At::Sample(self.any(b, Type::I32)),
                        2 => At::Offset(self.any(b, Type::I32), self.any(b, Type::I32)),
                        _ => At::Vertex(self.r.below(3) as u8),
                    };
                    self.keep(b, word, Op::InputAt { slot, component, at });
                }
                (_, Shape::Geometry { output, .. }) if self.r.chance(40) => {
                    let stream = if output == Topology::Points { self.r.below(2) as u8 } else { 0 };
                    if self.r.chance(20) {
                        b.op(0, Op::Cut(stream));
                        return;
                    }
                    for component in 0..4 {
                        let t = self.r.pick(&[Type::I32, Type::F32]);
                        let value = self.any(b, t);
                        b.output(u32::from(stream) * STREAM, component, None, value);
                    }
                    b.op(0, Op::Emit(stream));
                }
                (_, Shape::Patch { .. }) if self.r.chance(50) => {
                    let point = self.corner(b);
                    self.keep(b, word, Op::PointOf { point, slot, component });
                }
                (Stage::Geometry | Stage::Hull, _) => {
                    let vertex = self.corner(b);
                    self.keep(b, word, Op::InputOf { vertex, slot, component });
                }
                (Stage::Domain, _) => {
                    let point = self.corner(b);
                    self.keep(b, word, Op::PointOf { point, slot, component });
                }
                _ => {}
            },
        }
    }

    fn pixel(&mut self, b: &mut Builder, depth: u32) {
        match self.r.below(4) {
            // Slopes look at other lanes: outside all blocks, every one is here.
            0..3 if depth == 0 && !self.returned => {
                let (y, fine, value) = (self.r.chance(50), self.r.chance(50), self.any(b, Type::F32));
                self.keep(b, Type::F32, Op::Slope { y, fine, value });
            }
            3 => {
                let on = self.any(b, Type::Bool);
                b.op(0, Op::Discard(on));
            }
            _ => {
                self.keep(b, Type::Bool, Op::System(SysValue::LaneAlive));
            }
        }
    }

    /// A block of its own, with what it makes forgotten after it.
    fn inside(&mut self, b: &mut Builder, write: &mut dyn FnMut(&mut Self, &mut Builder)) -> Block {
        let seen = self.pool.len();
        let block = b.enter();
        write(self, b);
        b.leave();
        self.pool.truncate(seen);
        block
    }

    fn flow(&mut self, b: &mut Builder, depth: u32) {
        let on = self.any(b, Type::Bool);
        match self.r.below(10) {
            0..5 => {
                let then = self.inside(b, &mut |w, b| w.steps(b, depth + 1));
                let other = self.r.chance(50).then(|| self.inside(b, &mut |w, b| w.steps(b, depth + 1)));
                b.nest(Op::If { on, then, other });
            }
            5..8 if self.loops < 2 => {
                let (turn, zero, one) = (b.var(Type::I32), b.i32(0), b.i32(1));
                b.set(turn, zero);
                let most = self.masked(b, 3);
                self.loops += 1;
                let body = self.inside(b, &mut |w, b| {
                    let now = b.get(turn);
                    let done = b.cmp(Cmp::Le, most, now);
                    let out = b.enter();
                    b.op(0, Op::Break);
                    b.leave();
                    b.nest(Op::If { on: done, then: out, other: None });
                    let next = b.bin(Bin::Add, now, one);
                    b.set(turn, next);
                    w.steps(b, depth + 1);
                });
                self.loops -= 1;
                b.nest(Op::Loop(body));
            }
            _ => {
                let end = if self.loops == 0 || self.r.chance(10) { Op::Return } else if self.r.chance(50) {
                    Op::Break
                } else {
                    Op::Continue
                };
                if end == Op::Return && self.r.chance(70) {
                    return;
                }
                let then = self.inside(b, &mut |w, b| {
                    w.step(b, depth + 1);
                    b.op(0, end.clone());
                });
                b.nest(Op::If { on, then, other: None });
                self.returned |= end == Op::Return;
            }
        }
    }

    fn output(&mut self, b: &mut Builder) {
        let t = self.r.pick(&[Type::I32, Type::F32]);
        let v = self.any(b, t);
        let slots = if self.plan.stage == Stage::Geometry { 1 } else { 3 };
        let (slot, component) = (self.r.below(slots) as u32, self.r.below(4) as u32);
        let system = (self.plan.stage == Stage::Vertex && slot == 0).then_some(Sys::Position);
        b.output(slot, component, system, v);
    }

    fn step(&mut self, b: &mut Builder, depth: u32) {
        self.left -= 1;
        match self.r.below(100) {
            0..12 if self.plan.flow && depth < 6 => self.flow(b, depth),
            12..30 if self.plan.memory => self.memory(b),
            30..36 if self.plan.textures => self.texture(b),
            36..42 => {
                let (v, t) = self.vars[self.r.below(self.vars.len() as u64) as usize];
                if self.r.chance(50) {
                    let a = self.any(b, t);
                    b.set(v, a);
                } else {
                    self.keep(b, t, Op::Get(v));
                }
            }
            42..47 if self.plan.stage == Stage::Pixel => self.pixel(b, depth),
            47..50 if self.plan.stage != Stage::Compute => self.output(b),
            50..60 if self.plan.later => self.later(b),
            _ => self.arithmetic(b),
        }
    }

    fn steps(&mut self, b: &mut Builder, depth: u32) {
        for _ in 0..=self.r.below(if depth == 0 { 1000 } else { 8 }) {
            if self.left <= 0 {
                break;
            }
            self.step(b, depth);
        }
    }
}

/// The lane's number, by what each kind of shader is told.
fn lane(b: &mut Builder, stage: Stage) -> Value {
    match stage {
        Stage::Vertex => b.one(Op::System(SysValue::VertexId)),
        Stage::Pixel => {
            let [x, y] = [SysValue::PositionX, SysValue::PositionY].map(|p| {
                let p = b.one(Op::System(p));
                b.convert(Conv::FloatToInt, Type::I32, p)
            });
            let four = b.i32(4);
            b.tri(Tri::Mad, y, four, x)
        }
        Stage::Compute => b.one(Op::System(SysValue::LocalX)),
        Stage::Geometry | Stage::Hull | Stage::Domain => b.one(Op::System(SysValue::LaneIndex)),
    }
}

/// A shape for a kind of shader that has one.
fn shape(r: &mut Random, stage: Stage) -> Shape {
    let points = || (0..SLOTS).map(|_| Io { mask: 15, kind: Interpolate::Flat, system: None }).collect();
    match stage {
        Stage::Geometry => {
            let input = r.pick(&[Primitive::Point, Primitive::Line, Primitive::Triangle, Primitive::LineAdjacent, Primitive::TriangleAdjacent, Primitive::Patch(5)]);
            Shape::Geometry { input, output: r.pick(&[Topology::Points, Topology::TriangleStrip]), most: 64, instances: 2 }
        }
        Stage::Hull if r.chance(50) => Shape::Hull { input: 3, output: 4, tess: Tess { domain: Domain::Quad, partition: Partition::Odd, output: TessOutput::Clockwise, most: 64.0 } },
        Stage::Hull => Shape::Patch { input: 3, output: 4, points: points() },
        Stage::Domain => Shape::Domain { domain: Domain::Quad, count: 4, points: points() },
        _ => Shape::None,
    }
}

pub fn shader(seed: u64, plan: &Plan) -> Shader {
    let mut b = Builder::new(plan.stage);
    b.scratch(SCRATCH);
    let mut r = Random(seed);
    let shape = shape(&mut r, plan.stage);
    b.shape(shape.clone());
    let mut w = Writer { r, plan: *plan, shape, pool: Vec::new(), vars: Vec::new(), lane: lane(&mut b, plan.stage), loops: 0, returned: false, left: plan.steps as i32 };
    w.pool.push((w.lane, Type::I32));
    if plan.stage == Stage::Compute {
        b.group([8, 1 + w.r.below(4) as u32, 1], SHARED);
        for v in [SysValue::LocalY, SysValue::GroupX] {
            w.keep(&mut b, Type::I32, Op::System(v));
        }
    } else if matches!(plan.stage, Stage::Geometry | Stage::Hull) {
        (0..SLOTS).for_each(|slot| b.declare(slot, 15, Interpolate::Flat, None));
        w.keep(&mut b, Type::I32, Op::System(SysValue::InvocationId));
        let vertex = b.i32(0);
        (0..4).for_each(|component| _ = w.keep(&mut b, Type::F32, Op::InputOf { vertex, slot: 0, component }));
    } else {
        for slot in 0..SLOTS {
            for component in 0..4 {
                let v = b.input(slot, component, if slot == 0 { Interpolate::Smooth } else { Interpolate::Flat });
                w.pool.push((v, Type::F32));
            }
        }
    }
    if plan.stage == Stage::Domain {
        for v in [SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ] {
            w.keep(&mut b, Type::F32, Op::System(v));
        }
    }
    if plan.stage == Stage::Pixel {
        w.keep(&mut b, Type::Bool, Op::System(SysValue::FrontFace));
        w.keep(&mut b, Type::I32, Op::System(SysValue::Coverage));
    }
    w.keep(&mut b, Type::I32, Op::RootWord(0));
    w.keep(&mut b, Type::F32, Op::RootWord(1));
    for _ in 0..4 {
        let t = w.kind();
        w.vars.push((b.var(t), t));
    }
    while w.left > 0 {
        w.steps(&mut b, 0);
    }
    // What was made last is seen from outside.
    let last: Vec<_> = w.pool.iter().rev().take(12).copied().collect();
    let base = b.i32(RESULTS as i32);
    let by = b.i32(64);
    let own = b.tri(Tri::Mad, w.lane, by, base);
    for (k, v) in last.into_iter().enumerate() {
        let v = w.word(&mut b, v);
        if matches!(plan.stage, Stage::Compute | Stage::Geometry) {
            let k = b.i32(4 * k as i32);
            let at = b.bin(Bin::Add, own, k);
            b.op(0, Op::Store { to: Place::Root(ADDRESS), at, values: [v; 4], count: 1 });
        } else {
            let slot = k as u32 / 4;
            b.output(slot, k as u32 % 4, (plan.stage == Stage::Vertex && slot == 0).then_some(Sys::Position), v);
        }
    }
    b.finish().unwrap_or_else(|e| panic!("seed {seed:#x}, {plan:?}: {e:?}"))
}

// ------------------------------------------------------------- running one ----

/// All that a random shader touches. `run` starts from the same memory each
/// time.
pub struct World {
    pub live: u32,
    pub helpers: u32,
    pub inputs: Vec<Lanes>,
    pub system: Vec<Lanes>,
    pub root: [u32; ROOT_WORDS],
    pub first: Vec<u32>, // what `memory` holds before a run
    vertices: Vec<Lanes>,
    points: Vec<Lanes>,
    outputs: usize,
    emits: bool,
}

/// What came out, as far as it is defined: NaNs are one, and what lanes leave
/// that do not count is 0.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Outcome {
    pub killed: u32,
    pub outputs: Vec<Lanes>,
    pub memory: Vec<u32>, // the views' buffers, the address's, the group's
    pub emitted: Lanes, // made from each lane's vertices and cuts, in their order
}

/// What `Call::primitive` points to.
struct Emitted {
    outputs: *const Lanes,
    lanes: Lanes,
}

const WORDS: usize = (4 * BUFFER + MEMORY + SHARED as usize) / 4;

impl World {
    pub fn new(seed: u64, shader: &Shader) -> World {
        let mut r = Random(seed ^ 0x5eed);
        let (live, helpers) = if shader.stage == Stage::Pixel { (r.pick(&[0xff, 0xff, 0x0f, 0xf0]), r.next() as u32 & r.next() as u32 & 0xff) } else { (r.pick(&[0xff, 0xff, r.0 as u32 & 0xff | 1]), 0) };
        let mut system = vec![[0; LANES]; crate::SYSTEM_VALUES];
        for (i, v) in system.iter_mut().enumerate() {
            *v = from_fn(|_| r.int());
            if i == SysValue::VertexId as usize || i == SysValue::LocalX as usize {
                *v = from_fn(|k| k as u32);
            } else if i == SysValue::FrontFace as usize {
                *v = from_fn(|_| if r.chance(50) { !0 } else { 0 });
            } else if i == SysValue::PositionX as usize {
                *v = from_fn(|k| ((k & 1 | k >> 1 & 2) as f32 + 0.5).to_bits());
            } else if i == SysValue::PositionY as usize {
                *v = from_fn(|k| ((k >> 1 & 1) as f32 + 0.5).to_bits());
            }
        }
        let mut root = from_fn(|_| r.int());
        (root[1], root[TABLE as usize], root[SAMPLERS as usize]) = (r.float().to_bits(), TABLE_AT, 0);
        let inputs = shader.inputs.iter().flat_map(|_| 0..4).map(|_| from_fn(|_| r.float().to_bits())).collect();
        let first = (0..WORDS).map(|_| if r.chance(50) { r.float().to_bits() } else { r.int() }).collect();
        let mut corners = |count: u32, slots: usize| (0..count as usize * slots * 4).map(|_| from_fn(|_| r.float().to_bits())).collect();
        let [vertices, points] = crate::reach(&shader.shape);
        let slots = if let Shape::Patch { points, .. } | Shape::Domain { points, .. } = &shader.shape { points.len() } else { 0 };
        let (vertices, points) = (corners(vertices, shader.inputs.len()), corners(points, slots));
        World { live, helpers, inputs, system, root, first, vertices, points, outputs: shader.outputs.len() * 4, emits: shader.stage == Stage::Geometry }
    }

    pub fn run(&mut self, program: &dyn Program) -> Outcome {
        let mut memory = self.first.clone();
        let start = memory.as_mut_ptr().cast::<u8>();
        let mut outputs = vec![[0x0bad_0bad; LANES]; self.outputs];
        let mut scratch = vec![0u32; LANES * SCRATCH as usize / 4];
        let at = |bytes: usize| start.expose_provenance() as u64 + bytes as u64;
        let null = SoftView { base: 0, layer: 0, width: 0, height: 0, depth: 0, format: 0, dimension: 0, samples: 0, first_mip: 0, mips: 0, swizzle: 0, first_layer: 0, layers: 0, stride: 0, write: 0, texture_mips: 0, counter: 0 };
        let buffer = |k: usize, write| SoftView { base: at(k * BUFFER), width: VIEW_SIZE, dimension: 1, write, ..null };
        let mut views = vec![null; (TABLE_AT + VIEWS) as usize];
        let list = [buffer(0, 1), buffer(1, 0), null, SoftView { dimension: 3, ..buffer(2, 1) }, SoftView { counter: at(3 * BUFFER), ..buffer(3, 1) }];
        views[TABLE_AT as usize..].copy_from_slice(&list);
        let address = at(4 * BUFFER);
        self.root[ADDRESS as usize..][..2].copy_from_slice(&[address as u32, (address >> 32) as u32]);
        let mut emitted = Emitted { outputs: outputs.as_ptr(), lanes: [0; LANES] };
        let mut call = Call {
            live: self.live,
            helpers: self.helpers & self.live,
            killed: 0,
            reserved: 0,
            inputs: self.inputs.as_ptr(),
            outputs: outputs.as_mut_ptr(),
            system: self.system.as_ptr(),
            root: self.root.as_ptr(),
            views: views.as_ptr().cast(),
            samplers: core::ptr::null(),
            shared: start.wrapping_add(4 * BUFFER + MEMORY),
            scratch: scratch.as_mut_ptr().cast(),
            vertices: self.vertices.as_ptr(),
            points: self.points.as_ptr(),
            primitive: (&raw mut emitted).cast::<c_void>(),
            ..Call::new(&HELP)
        };
        // SAFETY: everything the shader declares is there.
        unsafe { program.run(&mut call) };
        let killed = call.killed & self.live & !self.helpers;
        let counts = self.live & !self.helpers & !killed;
        let one = |x: u32| if f32::from_bits(x).is_nan() { 0x7fc0_0000 } else { x };
        for o in &mut outputs {
            // After the last Emit they are anything.
            *o = from_fn(|i| if counts >> i & 1 == 1 && !self.emits { one(o[i]) } else { 0 });
        }
        Outcome { killed, outputs, memory, emitted: emitted.lanes }
    }
}

// ------------------------------------------------------ made-up textures ----

/// Answers made from the questions alone, so that who asks the same gets the
/// same. A NaN's bits are not looked at.
fn answer(parts: &[u32]) -> u32 {
    parts.iter().fold(0, |h, &p| mix(h ^ u64::from(if f32::from_bits(p).is_nan() { 0x7fc0_0000 } else { p })).wrapping_add(1)) as u32
}

unsafe fn fill(live: u32, out: *mut Lanes, count: usize, float: bool, ask: impl Fn(usize) -> u32) {
    for i in (0..LANES).filter(|i| live >> i & 1 == 1) {
        for k in 0..count {
            let v = answer(&[ask(i), k as u32]);
            // SAFETY: `out` has four Lanes.
            unsafe { (*out.add(k))[i] = if float { ((v as i32 >> 8) as f32 / 65536.0).to_bits() } else { v } };
        }
    }
}

unsafe fn lane4(v: *const Lanes, i: usize) -> [u32; 4] {
    // SAFETY: four Lanes.
    from_fn(|k| unsafe { (*v.add(k))[i] })
}

unsafe extern "C" fn sample(_: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    // SAFETY: as `Help` says, for all of these functions.
    unsafe {
        let how = *how;
        let lods = [0, 1, 1, 6][(how.kind >> 8 & 3) as usize];
        fill(live, out, 4, true, |i| {
            let [x, y, z, w] = lane4(at, i);
            let h = answer(&[(*view)[i], (*sampler)[i], how.kind, how.channel, how.offset[0] as u32, how.offset[1] as u32, how.offset[2] as u32, x, y, z, w]);
            let h = (0..lods).fold(h, |h, k| answer(&[h, (*lod.add(k))[i]]));
            let h = if how.kind >> 10 & 1 == 1 { answer(&[h, (*lod.add(6))[i]]) } else { h };
            if compare.is_null() { h } else { answer(&[h, (*compare)[i]]) }
        });
    }
}

unsafe extern "C" fn fetch(_: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        fill(live, out, 4, true, |i| {
            let [x, y, z, w] = lane4(at, i);
            answer(&[(*view)[i], x, y, z, w, (*lod)[i], (*sample)[i]])
        });
    }
}

/// Adds what is written to one word: any order gives the same.
unsafe extern "C" fn write(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32) {
    unsafe {
        let table = (*call).views.cast::<SoftView>().add((TABLE_AT + COUNT_VIEW) as usize).read_unaligned();
        for i in (0..LANES).filter(|i| live >> i & 1 == 1) {
            let ([x, y, z, w], [a, b, c, d]) = (lane4(at, i), lane4(values, i));
            let sum = (table.base as *mut u32).add(3);
            *sum = (*sum).wrapping_add(answer(&[(*view)[i], x, y, z, w, a, b, c, d]));
        }
    }
}

unsafe extern "C" fn atomic(_: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        let compares = op & 255 == AtomicOp::CompareSwap as u32;
        if op & 256 != 0 {
            let two = |v: *const Lanes, i: usize| {
                let v = (*v.cast::<[u64; LANES]>())[i];
                [v as u32, (v >> 32) as u32]
            };
            for i in (0..LANES).filter(|i| live >> i & 1 == 1) {
                let ([x, y, z, w], [a, b]) = (lane4(at, i), two(value, i));
                let [c, d] = if compares { two(compare, i) } else { [0; 2] };
                let ask = [(*view)[i], op, x, y, z, w, a, b, c, d];
                (*out.cast::<[u64; LANES]>())[i] = u64::from(answer(&ask)) << 32 | u64::from(!answer(&ask[1..]));
            }
            return;
        }
        fill(live, out, 1, false, |i| {
            let [x, y, z, w] = lane4(at, i);
            answer(&[(*view)[i], op, x, y, z, w, (*value)[i], if compares { (*compare)[i] } else { 0 }])
        });
    }
}

unsafe extern "C" fn size(_: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe { fill(live, out, 4, false, |i| answer(&[(*view)[i], (*lod)[i]])) };
}

unsafe extern "C" fn barrier(_: *const Call) {}

unsafe extern "C" fn emit(call: *const Call, stream: u32, cut: u32, live: u32) {
    unsafe {
        let to = &mut *(*call).primitive.cast::<Emitted>().cast_mut();
        for i in (0..LANES).filter(|i| live >> i & 1 == 1) {
            let [x, y, z, w] = if cut != 0 { [0; 4] } else { lane4(to.outputs.add((stream * STREAM * 4) as usize), i) };
            to.lanes[i] = answer(&[to.lanes[i], stream, cut, x, y, z, w]);
        }
    }
}

unsafe extern "C" fn at(_: *const Call, slot: u32, component: u32, how: u32, x: *const Lanes, y: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        fill(live, out, 1, true, |i| {
            let x = if how == 0 { 0 } else { (*x)[i] };
            let y = if how == 2 { (*y)[i] } else { 0 };
            answer(&[slot, component, how, x, y])
        });
    }
}

unsafe extern "C" fn samples(_: *const Call, view: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe { fill(live, out, 1, false, |i| if view.is_null() { 0 } else { answer(&[(*view)[i]]) }) };
}

/// The textures of a [`World`].
pub static HELP: Help = Help { sample, fetch, write, atomic, size, barrier, emit, at, samples };
