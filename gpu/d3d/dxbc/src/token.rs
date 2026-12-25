//! What the words of a shader say.

use crate::Opcode;
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

/// A shader of model `major.minor`: its declarations and instructions in order.
#[derive(Clone, PartialEq, Debug)]
pub struct Code {
    pub stage: Stage,
    pub major: u8,
    pub minor: u8,
    pub tokens: Vec<Token>,
}

impl Code {
    /// Model 5.1 names resources by the number of their declaration and has
    /// ranges and spaces.
    pub fn has_ranges(&self) -> bool {
        (self.major, self.minor) == (5, 1)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Token {
    Do(Inst),
    Declare(Declare),
    /// The constants the shader carries itself, four words each.
    Constants(Vec<u32>),
    /// Data for others: 0 a comment, 1 and 2 for debuggers, 4 a message, 5 clip
    /// planes of Direct3D 9.
    Data(u32, Vec<u32>),
}

/// An instruction.
#[derive(Clone, PartialEq, Debug)]
pub struct Inst {
    pub op: Opcode,
    /// Bits 11 to 23 of its first word, where they stand there.
    pub controls: u32,
    /// Texels added to where a texture is read.
    pub offset: Option<[i8; 3]>,
    /// The kind of resource, with a structure's stride, and what it holds.
    pub resource: Option<(Dimension, u32)>,
    pub returns: Option<[Return; 4]>,
    /// Which function of the class a `fcall` means.
    pub function: u32,
    /// First those written, then those read.
    pub operands: Vec<Operand>,
    /// A word that Microsoft's compiler leaves behind the operands of samples
    /// that give a status and of `samplepos`. It means nothing.
    pub spare: Option<u32>,
}

impl Inst {
    pub fn new(op: Opcode, operands: Vec<Operand>) -> Inst {
        Inst { op, controls: 0, offset: None, resource: None, returns: None, function: 0, operands, spare: None }
    }

    /// The result is cut to 0 to 1.
    pub fn saturate(&self) -> bool {
        self.controls >> 13 & 1 != 0
    }

    /// The condition holds when its value is not zero, else when it is.
    pub fn nonzero(&self) -> bool {
        self.controls >> 18 & 1 != 0
    }

    /// Components whose numbers nothing may change.
    pub fn precise(&self) -> u8 {
        (self.controls >> 19 & 15) as u8
    }

    /// Of `resinfo` 0 floats, 1 their reciprocals, 2 integers; of `sampleinfo` 1
    /// integers.
    pub fn returns_as(&self) -> u32 {
        self.controls >> 11 & 3
    }

    /// Of `sync`: its bits (`sync::*`).
    pub fn sync(&self) -> u32 {
        self.controls >> 11 & 15
    }
}

/// What `sync` waits for.
pub mod sync {
    /// The other threads of the group.
    pub const THREADS: u32 = 1;
    /// Writes to the group's memory.
    pub const SHARED: u32 = 2;
    /// Writes to storage, as the group sees them, and as all do.
    pub const STORAGE_GROUP: u32 = 4;
    pub const STORAGE: u32 = 8;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dimension {
    Unknown,
    Buffer,
    Texture1D,
    Texture2D,
    Texture2DMs,
    Texture3D,
    Cube,
    Texture1DArray,
    Texture2DArray,
    Texture2DMsArray,
    CubeArray,
    Raw,
    Structured,
}

impl Dimension {
    pub const ALL: [Dimension; 13] = [
        Self::Unknown,
        Self::Buffer,
        Self::Texture1D,
        Self::Texture2D,
        Self::Texture2DMs,
        Self::Texture3D,
        Self::Cube,
        Self::Texture1DArray,
        Self::Texture2DArray,
        Self::Texture2DMsArray,
        Self::CubeArray,
        Self::Raw,
        Self::Structured,
    ];

    /// How many numbers say where, without the layer.
    pub fn coordinates(self) -> usize {
        match self {
            Self::Unknown => 0,
            Self::Buffer | Self::Texture1D | Self::Texture1DArray | Self::Raw => 1,
            Self::Texture2D | Self::Texture2DMs | Self::Texture2DArray | Self::Texture2DMsArray | Self::Structured => 2,
            Self::Texture3D | Self::Cube | Self::CubeArray => 3,
        }
    }

    pub fn layered(self) -> bool {
        matches!(self, Self::Texture1DArray | Self::Texture2DArray | Self::Texture2DMsArray | Self::CubeArray)
    }
}

/// What a component of a typed resource holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Return {
    Unorm = 1,
    Snorm,
    Sint,
    Uint,
    Float,
    Mixed,
    Double,
    Continued,
    Unused,
}

impl Return {
    pub const ALL: [Return; 9] = [Self::Unorm, Self::Snorm, Self::Sint, Self::Uint, Self::Float, Self::Mixed, Self::Double, Self::Continued, Self::Unused];
}

/// The files of registers, by number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(u8)]
pub enum File {
    Temp,
    Input,
    Output,
    IndexableTemp,
    Immediate32,
    Immediate64,
    Sampler,
    Resource,
    ConstantBuffer,
    ImmediateConstantBuffer,
    Label,
    PrimitiveId,
    OutputDepth,
    Null,
    Rasterizer,
    OutputCoverage,
    Stream,
    FunctionBody,
    FunctionTable,
    Interface,
    FunctionInput,
    FunctionOutput,
    OutputControlPointId,
    ForkInstanceId,
    JoinInstanceId,
    InputControlPoint,
    OutputControlPoint,
    PatchConstant,
    DomainPoint,
    This,
    Storage,
    Shared,
    ThreadId,
    ThreadGroupId,
    ThreadIdInGroup,
    InputCoverage,
    ThreadIndexInGroup,
    GsInstanceId,
    OutputDepthGe,
    OutputDepthLe,
    CycleCounter,
    OutputStencil,
    InnerCoverage,
}

impl File {
    pub const ALL: [File; 43] = [
        Self::Temp,
        Self::Input,
        Self::Output,
        Self::IndexableTemp,
        Self::Immediate32,
        Self::Immediate64,
        Self::Sampler,
        Self::Resource,
        Self::ConstantBuffer,
        Self::ImmediateConstantBuffer,
        Self::Label,
        Self::PrimitiveId,
        Self::OutputDepth,
        Self::Null,
        Self::Rasterizer,
        Self::OutputCoverage,
        Self::Stream,
        Self::FunctionBody,
        Self::FunctionTable,
        Self::Interface,
        Self::FunctionInput,
        Self::FunctionOutput,
        Self::OutputControlPointId,
        Self::ForkInstanceId,
        Self::JoinInstanceId,
        Self::InputControlPoint,
        Self::OutputControlPoint,
        Self::PatchConstant,
        Self::DomainPoint,
        Self::This,
        Self::Storage,
        Self::Shared,
        Self::ThreadId,
        Self::ThreadGroupId,
        Self::ThreadIdInGroup,
        Self::InputCoverage,
        Self::ThreadIndexInGroup,
        Self::GsInstanceId,
        Self::OutputDepthGe,
        Self::OutputDepthLe,
        Self::CycleCounter,
        Self::OutputStencil,
        Self::InnerCoverage,
    ];
}

/// Which components of a register are meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Select {
    /// It has none (a sampler, a label).
    None,
    /// It has one.
    One,
    /// Those written, the lowest bit x.
    Mask(u8),
    /// Read in this order.
    Swizzle([u8; 4]),
    /// One of four.
    Of(u8),
}

/// The least precision an operand asks for; 0 is full.
pub mod precision {
    pub const FLOAT16: u8 = 1;
    pub const FLOAT10: u8 = 2;
    pub const SINT16: u8 = 4;
    pub const UINT16: u8 = 5;
}

#[derive(Clone, PartialEq, Debug)]
pub struct Operand {
    pub file: File,
    pub select: Select,
    /// None to three.
    pub index: Vec<Index>,
    pub negate: bool,
    pub absolute: bool,
    pub precision: u8,
    /// Its index differs between threads that run together.
    pub non_uniform: bool,
    /// Of an immediate: its words, one or four, or two or four halves of doubles.
    pub words: Vec<u32>,
}

impl Operand {
    pub fn new(file: File, select: Select, index: Vec<Index>) -> Operand {
        Operand { file, select, index, negate: false, absolute: false, precision: 0, non_uniform: false, words: Vec::new() }
    }

    /// Where component `c` of the instruction reads.
    pub fn component(&self, c: usize) -> usize {
        match self.select {
            Select::Swizzle(s) => usize::from(s[c & 3]),
            Select::Of(s) => usize::from(s),
            Select::None | Select::One => 0,
            Select::Mask(_) => c,
        }
    }

    /// The components written, or all that are there.
    pub fn mask(&self) -> u8 {
        match self.select {
            Select::Mask(m) => m,
            Select::One => 1,
            Select::None => 0,
            Select::Swizzle(_) | Select::Of(_) => 15,
        }
    }
}

/// A number, a register, or their sum.
#[derive(Clone, PartialEq, Debug)]
pub struct Index {
    pub base: u32,
    pub plus: Option<Box<Operand>>,
    /// Whether `base` stands in the words: without `plus` it always does, with
    /// one it may be left out when it is 0.
    pub written: bool,
}

impl Index {
    pub fn at(base: u32) -> Index {
        Index { base, plus: None, written: true }
    }

    pub fn by(base: u32, plus: Operand) -> Index {
        Index { base, plus: Some(Box::new(plus)), written: true }
    }
}

/// The registers a declaration stands for. Before model 5.1 one register, whose
/// number is all three.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    /// What instructions call it.
    pub id: u32,
    pub low: u32,
    /// The last one; `u32::MAX`: no end.
    pub high: u32,
    pub space: u32,
}

impl Range {
    pub fn one(register: u32) -> Range {
        Range { id: register, low: register, high: register, space: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interpolation {
    Undefined,
    Constant,
    Linear,
    LinearCentroid,
    LinearNoPerspective,
    LinearNoPerspectiveCentroid,
    LinearSample,
    LinearNoPerspectiveSample,
}

impl Interpolation {
    pub const ALL: [Interpolation; 8] = [
        Self::Undefined,
        Self::Constant,
        Self::Linear,
        Self::LinearCentroid,
        Self::LinearNoPerspective,
        Self::LinearNoPerspectiveCentroid,
        Self::LinearSample,
        Self::LinearNoPerspectiveSample,
    ];
}

/// What a register means to the hardware (`D3D10_SB_NAME`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Name {
    Undefined,
    Position,
    ClipDistance,
    CullDistance,
    RenderTargetArrayIndex,
    ViewportArrayIndex,
    VertexId,
    PrimitiveId,
    InstanceId,
    IsFrontFace,
    SampleIndex,
    /// The factors of a patch: a quad's edges and inside, a triangle's, a line's.
    QuadU0Edge,
    QuadV0Edge,
    QuadU1Edge,
    QuadV1Edge,
    QuadUInside,
    QuadVInside,
    TriUEdge,
    TriVEdge,
    TriWEdge,
    TriInside,
    LineDetail,
    LineDensity,
}

impl Name {
    pub const ALL: [Name; 23] = [
        Self::Undefined,
        Self::Position,
        Self::ClipDistance,
        Self::CullDistance,
        Self::RenderTargetArrayIndex,
        Self::ViewportArrayIndex,
        Self::VertexId,
        Self::PrimitiveId,
        Self::InstanceId,
        Self::IsFrontFace,
        Self::SampleIndex,
        Self::QuadU0Edge,
        Self::QuadV0Edge,
        Self::QuadU1Edge,
        Self::QuadV1Edge,
        Self::QuadUInside,
        Self::QuadVInside,
        Self::TriUEdge,
        Self::TriVEdge,
        Self::TriWEdge,
        Self::TriInside,
        Self::LineDetail,
        Self::LineDensity,
    ];
}

/// Who gives a register's special value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Given {
    /// Nobody; it has no name.
    Plain,
    /// The hardware makes it (`sgv`).
    Made(Name),
    /// A stage gives it and the hardware reads it (`siv`).
    Read(Name),
}

/// `dcl_globalFlags`, as bits from 11 on.
pub mod flags {
    pub const REFACTORING: u32 = 1 << 11;
    pub const DOUBLES: u32 = 1 << 12;
    pub const EARLY_DEPTH: u32 = 1 << 13;
    pub const RAW_AND_STRUCTURED: u32 = 1 << 14;
    pub const NO_OPTIMIZATION: u32 = 1 << 15;
    pub const MINIMUM_PRECISION: u32 = 1 << 16;
    pub const MORE_DOUBLES: u32 = 1 << 17;
    pub const MORE_SHADERS: u32 = 1 << 18;
    pub const ALL_BOUND: u32 = 1 << 19;
}

/// Bits of a storage view's declaration.
pub mod storage {
    pub const COHERENT: u32 = 1 << 16;
    pub const ORDERED: u32 = 1 << 17;
    pub const COUNTER: u32 = 1 << 23;
}

#[derive(Clone, PartialEq, Debug)]
pub enum Declare {
    Flags(u32),
    Resource { range: Range, dimension: Dimension, samples: u8, returns: [Return; 4] },
    ResourceRaw(Range),
    ResourceStructured { range: Range, stride: u32 },
    Storage { range: Range, dimension: Dimension, returns: [Return; 4], flags: u32 },
    StorageRaw { range: Range, flags: u32 },
    StorageStructured { range: Range, stride: u32, flags: u32 },
    /// `size` in fours of words.
    ConstantBuffer { range: Range, size: u32, dynamic: bool },
    /// 0 plain, 1 compares, 2 mono.
    Sampler { range: Range, mode: u8 },
    Input { register: Operand, interpolation: Option<Interpolation>, given: Given },
    Output { register: Operand, given: Given },
    /// `count` registers from this one on are read or written by index.
    IndexRange { first: Operand, count: u32 },
    Temps(u32),
    IndexableTemp { register: u32, size: u32, components: u32 },
    /// A geometry shader's input: 1 points, 2 lines, 3 triangles, 6 and 7 the
    /// latter two with neighbours, 8 to 39 patches of 1 to 32 points.
    GsInput(u32),
    /// Its output: 1 points, 3 line strips, 5 triangle strips.
    GsOutput(u32),
    MostVertices(u32),
    GsInstances(u32),
    Stream(Operand),
    FunctionBody(u32),
    FunctionTable { id: u32, bodies: Vec<u32> },
    Interface { id: u32, dynamic: bool, functions: u32, count: u32, tables: Vec<u32> },
    InputPoints(u32),
    OutputPoints(u32),
    /// 1 lines, 2 a triangle, 3 a square.
    Domain(u32),
    /// 1 whole numbers, 2 powers of two, 3 odd, 4 even.
    Partitioning(u32),
    /// 1 points, 2 lines, 3 triangles clockwise, 4 the other way.
    TessellatorOutput(u32),
    /// An f32's bits.
    GreatestFactor(u32),
    ForkInstances(u32),
    JoinInstances(u32),
    Group([u32; 3]),
    SharedRaw { register: u32, bytes: u32 },
    SharedStructured { register: u32, stride: u32, count: u32 },
}
