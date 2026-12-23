//! The form of a shader: scalar, typed, structured. ARCHITECTURE.md,
//! "Shaders", says what each operation means.

use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage { Vertex, Pixel, Compute, Hull, Domain, Geometry } // the last three: Phase 9
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Type { Bool, I32, F32, I64, F64 }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Value(pub u32); // index into Shader::values
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Var(pub u32); // index into Shader::vars
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Block(pub u32); // index into Shader::blocks

#[derive(Clone, PartialEq, Debug)]
pub struct Shader {
    pub stage: Stage,
    pub values: Vec<Type>, // of each value
    pub vars: Vec<Type>, // 0 when the shader starts
    pub blocks: Vec<Vec<Inst>>, // the first is the shader's
    pub inputs: Vec<Io>, // by slot
    pub outputs: Vec<Io>, // by slot; a pixel shader's slots 0-7 are its targets, 8 its depth, 9 its coverage
    pub group: [u32; 3], // threads of a compute group
    pub shared: u32, // bytes shared by a group
    pub scratch: u32, // bytes of each lane
    pub early: bool, // depth and stencil are tested before a pixel shader with side effects
    pub per_sample: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Io { pub mask: u8, pub kind: Interpolate, pub system: Option<Sys> } // mask: components used
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interpolate { Flat, Smooth, Linear, Centroid, LinearCentroid, Sample, LinearSample }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sys { Position, ClipDistance, CullDistance, PointSize, Layer, ViewportIndex }

#[derive(Clone, PartialEq, Debug)]
pub struct Inst { pub first: Value, pub count: u8, pub op: Op } // makes `count` values from `first` on

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Un { Neg, Abs, Not, Sqrt, Rsqrt, Rcp, Exp2, Log2, Sin, Cos, Fract, Floor, Ceil, Trunc, RoundEven, Saturate, CountBits, FirstLow, FirstHigh, FirstHighSigned, ReverseBits }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin { Add, Sub, Mul, MulLegacy, MulHigh, MulHighU, Div, DivU, RemU, Rem, Min, Max, MinU, MaxU, And, Or, Xor, Shl, Shr, ShrU }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tri { Mad, Fma, BitsU, Bits } // a*b+c, rounded twice, rounded once; Bits: value, first bit, width
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp { Eq, Ne, Lt, Le, LtU, LeU } // with NaN only Ne holds
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conv { Bits, FloatToInt, FloatToUint, IntToFloat, UintToFloat, Widen, WidenU, Narrow, HalfToFloat, FloatToHalf, BoolToInt }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AtomicOp { Add, And, Or, Xor, Min, Max, MinU, MaxU, Swap, CompareSwap }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SysValue { VertexId, InstanceId, PositionX, PositionY, PositionZ, PositionW, FrontFace, SampleIndex, Coverage, PrimitiveId, GroupX, GroupY, GroupZ, LocalX, LocalY, LocalZ, LaneAlive }

/// A view or sampler: `root[table] + index` in its heap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bound { pub table: u32, pub index: Value, pub varies: bool } // varies: differs between lanes
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place { View(Bound), Root(u32), Shared, Scratch } // Root: an address in root words n and n+1
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lod { Auto, Bias(Value), Exact(Value), Gradient([Value; 3], [Value; 3]) }

#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Const(Type, u64),
    Unary(Un, Value), Binary(Bin, Value, Value), Ternary(Tri, Value, Value, Value),
    Compare(Cmp, Value, Value), Select(Value, Value, Value), Convert(Conv, Type, Value),
    Input { slot: u32, component: u32 }, // interpolated as its Io says
    Output { slot: u32, component: u32, value: Value },
    System(SysValue),
    RootWord(u32),
    Get(Var), Set(Var, Value),
    /// `count` 32-bit values from byte `at`. A structured view takes element * stride + offset.
    Load { from: Place, at: Value }, Store { to: Place, at: Value, values: [Value; 4], count: u8 },
    Atomic { op: AtomicOp, on: Place, at: Value, value: Value, compare: Option<Value> }, // gives the old value
    Sample { view: Bound, sampler: Bound, at: [Value; 4], lod: Lod, offset: [i8; 3], compare: Option<Value> }, // x, y, z, layer as the view's dimension needs; 4 values
    Gather { view: Bound, sampler: Bound, at: [Value; 4], channel: u8, offset: [i8; 3], compare: Option<Value> },
    Fetch { view: Bound, at: [Value; 4], lod: Value, sample: Value }, // whole texel coordinates; 4 values
    Write { view: Bound, at: [Value; 4], values: [Value; 4] },
    AtomicTexel { op: AtomicOp, view: Bound, at: [Value; 4], value: Value, compare: Option<Value> },
    Counter { view: Bound, add: bool }, // one up: gives the old value; one down: gives the new
    Size { view: Bound, lod: Value }, // width, height, depth or layers, mips
    LodOf { view: Bound, sampler: Bound, at: [Value; 4] }, // clamped, unclamped
    Slope { y: bool, fine: bool, value: Value },
    Barrier { group: bool, memory: bool },
    Discard(Value),
    If { on: Value, then: Block, other: Option<Block> },
    Loop(Block), Break, Continue, Return,
}
