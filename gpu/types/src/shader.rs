//! The form of a shader: scalar, typed, structured. ARCHITECTURE.md,
//! "Shaders", says what each operation means.

use crate::Topology;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage { Vertex, Pixel, Compute, Hull, Domain, Geometry }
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
    pub outputs: Vec<Io>, // by slot; a pixel shader's slots 0-7 are its targets, 8 its depth, 9 its coverage, 10 its stencil reference
    pub group: [u32; 3], // threads of a compute group
    pub shared: u32, // bytes shared by a group
    pub scratch: u32, // bytes of each lane
    pub early: bool, // depth and stencil are tested before a pixel shader with side effects
    pub per_sample: bool,
    pub shape: Shape,
}
/// What a geometry, hull or domain shader says of its primitives.
#[derive(Clone, PartialEq, Debug)]
pub enum Shape {
    None,
    /// Runs `instances` times a primitive, each making `most` vertices at most.
    /// `output`: Points, LineStrip or TriangleStrip. Stream n's outputs start at slot 48 * n.
    Geometry { input: Primitive, output: Topology, most: u32, instances: u32 },
    /// Runs once for each control point it makes (`InvocationId`).
    Hull { input: u8, output: u8, tess: Tess },
    /// The part of a hull shader that runs once a patch, after all its points.
    /// `points`: the control points it made, for `PointOf`. Its outputs are the patch's constants.
    Patch { input: u8, output: u8, points: Vec<Io> },
    /// `points`: the patch's control points, for `PointOf`. Its inputs are the patch's constants.
    Domain { domain: Domain, count: u8, points: Vec<Io> },
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Primitive { Point, Line, Triangle, LineAdjacent, TriangleAdjacent, Patch(u8) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Domain { Line, Triangle, Quad }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tess { pub domain: Domain, pub partition: Partition, pub output: TessOutput, pub most: f32 } // most: the largest factor
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Partition { Whole, Pow2, Odd, Even }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TessOutput { Point, Line, Clockwise, CounterClockwise }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Io { pub mask: u8, pub kind: Interpolate, pub system: Option<Sys> } // mask: components used
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interpolate { Flat, Smooth, Linear, Centroid, LinearCentroid, Sample, LinearSample }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sys { Position, ClipDistance, CullDistance, PointSize, Layer, ViewportIndex, EdgeFactor, InsideFactor, Barycentric }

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
pub enum SysValue { VertexId, InstanceId, PositionX, PositionY, PositionZ, PositionW, FrontFace, SampleIndex, Coverage, PrimitiveId, GroupX, GroupY, GroupZ, LocalX, LocalY, LocalZ, LaneAlive, InvocationId, DomainX, DomainY, DomainZ, LaneIndex, LaneCount }

/// A view or sampler: `root[table] + index` in its heap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bound { pub table: u32, pub index: Value, pub varies: bool } // varies: differs between lanes
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place { View(Bound), Root(u32), Shared, Scratch } // Root: an address in root words n and n+1
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lod { Auto, Bias(Value), Exact(Value), Gradient([Value; 3], [Value; 3]) }

/// Where an input is taken; Offset: I32, sixteenths of a pixel from its middle, -8 to 7;
/// Vertex: what corner 0, 1 or 2 has, not interpolated.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At { Centroid, Sample(Value), Offset(Value, Value), Vertex(u8) }

#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Const(Type, u64),
    Unary(Un, Value), Binary(Bin, Value, Value), Ternary(Tri, Value, Value, Value),
    Compare(Cmp, Value, Value), Select(Value, Value, Value), Convert(Conv, Type, Value),
    Input { slot: u32, component: u32 }, // interpolated as its Io says
    Output { slot: u32, component: u32, value: Value },
    InputOf { vertex: Value, slot: u32, component: u32 }, // of one of the primitive's vertices: geometry and both parts of hull
    PointOf { point: Value, slot: u32, component: u32 }, // of one of the patch's control points: patch and domain
    InputAt { slot: u32, component: u32, at: At }, // a pixel shader's, interpolated elsewhere
    Emit(u8), Cut(u8), // a vertex of the stream from the outputs, which are anything afterwards; the end of its strip
    System(SysValue),
    RootWord(u32),
    Get(Var), Set(Var, Value),
    /// `count` 32-bit values from byte `at`. A structured view takes element * stride + offset.
    Load { from: Place, at: Value }, Store { to: Place, at: Value, values: [Value; 4], count: u8 },
    Atomic { op: AtomicOp, on: Place, at: Value, value: Value, compare: Option<Value> }, // gives the old value; I32, or I64 at multiples of 8
    Sample { view: Bound, sampler: Bound, at: [Value; 4], lod: Lod, least: Option<Value>, offset: [i8; 3], compare: Option<Value> }, // least: no mip below it; x, y, z, layer as the view's dimension needs; 4 values
    Gather { view: Bound, sampler: Bound, at: [Value; 4], channel: u8, offset: [i8; 3], compare: Option<Value> },
    Fetch { view: Bound, at: [Value; 4], lod: Value, sample: Value }, // whole texel coordinates; 4 values
    Write { view: Bound, at: [Value; 4], values: [Value; 4] },
    AtomicTexel { op: AtomicOp, view: Bound, at: [Value; 4], value: Value, compare: Option<Value> },
    Counter { view: Bound, add: bool }, // one up: gives the old value; one down: gives the new
    Size { view: Bound, lod: Value }, // width, height, depth or layers, mips
    LodOf { view: Bound, sampler: Bound, at: [Value; 4], slopes: Option<[[Value; 3]; 2]> }, // clamped, unclamped; slopes: by x and by y, None: a pixel shader's own
    Samples { view: Option<Bound> }, // how many a texture has; None: the pixel shader's targets
    Ballot(Value), // bit k: lane k runs this here too, and its Bool is true; helpers count
    ReadLane { value: Value, lane: Value }, // what `value` is in that lane; 0 where it does not run this
    Slope { y: bool, fine: bool, value: Value },
    Barrier { group: bool, memory: bool },
    Discard(Value),
    If { on: Value, then: Block, other: Option<Block> },
    Loop(Block), Break, Continue, Return,
}
