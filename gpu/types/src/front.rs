//! What the translators of Direct3D's bytecodes (`gpu/d3d/*`) take and give.
//! ARCHITECTURE.md, "Direct3D and Game Mode (Phase 9)".

use crate::Dimension;
use crate::shader::Shader;
use alloc::string::String;
use alloc::vec::Vec;

/// Why a shader is not taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The bytes break the format's rules: the caller's error.
    Broken(&'static str),
    /// Right, but not translated: the runtime says it lacks the feature.
    Unsupported(&'static str),
    /// Beyond a limit of `limit`, or of `opos_shader::check`.
    Large(&'static str),
    /// No `Binding` names a register that the shader uses.
    Unbound(Class, u32, u32), // space, register
}

/// Whatever the bytes say, nothing larger is made of them.
pub mod limit {
    pub const BYTES: usize = 16 << 20; // of a container or a token stream
    pub const RESOURCES: usize = 4096; // ranges, not registers
    pub const DATA: usize = 1 << 20; // words of `Front::data`
}

/// Direct3D's four kinds of register: b, t, u, s.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Class { Constants, View, Access, Sampler }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Constants { bytes: u32 }, // as declared
    Texture { dimension: Dimension, array: bool, samples: bool },
    Buffer, // typed
    Raw,
    Structured { stride: u32 },
    Sampler { compare: bool },
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Number { Unknown, Float, Uint, Sint, Unorm, Snorm, Double }

/// One range of registers that a shader declares.
#[derive(Clone, PartialEq, Debug)]
pub struct Resource {
    pub class: Class,
    pub space: u32, // 0 before shader model 5.1
    pub first: u32,
    pub count: u32, // u32::MAX: no end
    pub kind: Kind,
    pub number: Number, // of a typed one
    pub counter: bool, // its hidden counter is used
}

/// Where a range of registers is found. The first that fits counts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Binding { pub class: Class, pub space: u32, pub first: u32, pub count: u32, pub to: Where }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Where {
    /// Register r is entry `root[word] + first + (r - Binding::first)` of the
    /// view heap, or of the sampler heap. Constants there are a raw view.
    Table { word: u32, first: u32 },
    /// One register: a buffer's address in root words `word` and `word + 1`.
    /// `bytes` of it can be read, what lies beyond is 0; 0: nobody checks.
    Address { word: u32, bytes: u32 },
    /// One constant buffer: `words` root words are its contents, the rest is 0.
    Root { word: u32, words: u32 },
}

/// How a shader is joined to its caller.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Places<'a> {
    pub bindings: &'a [Binding],
    /// A root word that always holds 0: the table of what a shader takes from
    /// the heaps by number (shader model 6.6).
    pub zero: Option<u32>,
    /// Root words with the address of `Front::data`. None: a shader that needs it is refused.
    pub data: Option<u32>,
    pub fused: bool, // Info::fused
}

/// One element of a signature. A semantic of several rows is several elements.
#[derive(Clone, PartialEq, Debug)]
pub struct Semantic {
    pub name: String, // as written; compared without regard to case
    pub index: u32,
    pub register: u32, // u32::MAX: none (a pixel shader's depth and coverage)
    pub mask: u8, // of the register
    pub used: u8, // inputs: components read; outputs: components written
    pub number: Number,
    pub system: u32, // D3D_NAME's number; 0: the program's own
    pub stream: u8,
    pub precision: u8, // D3D_MIN_PRECISION's number
    /// The first component of `mask` is component `at` of `slot` in the form.
    /// u32::MAX: a system value, or nothing in the form.
    pub slot: u32,
    pub at: u8,
}

/// Slots of the form. 0 to 31 are Direct3D's registers of the same number;
/// what tells the rasterizer something has slots of its own.
pub mod slot {
    pub const POSITION: u32 = 32;
    pub const CLIP: u32 = 33; // and 34: up to eight, in the order of their semantic indices
    pub const CULL: u32 = 35; // and 36
    pub const POINT_SIZE: u32 = 37;
    pub const LAYER: u32 = 38;
    pub const VIEWPORT: u32 = 39;
    pub const EDGES: u32 = 40; // tessellation factors, up to four
    pub const INSIDE: u32 = 41; // up to two
    pub const BARYCENTRIC: u32 = 42; // x, y, z of a pixel shader's input, with perspective
    pub const BARYCENTRIC_LINEAR: u32 = 43; // without; a shader may read both
    pub const STREAM: u32 = 48; // stream n of a geometry shader starts at n times this
}

/// What a shader needs beyond the plain form.
pub mod needs {
    pub const DOUBLES: u32 = 1;
    pub const INT64: u32 = 2;
    pub const WAVES: u32 = 4;
    pub const EARLY: u32 = 8; // it asks for depth and stencil before it
    pub const LAYER: u32 = 16; // a layer or a viewport from a vertex or a domain shader
    pub const DEPTH_MORE: u32 = 32; // depth no less than the rasterizer's
    pub const DEPTH_LESS: u32 = 64;
    pub const ORDERED: u32 = 128; // rasterizer-ordered views: read as plain ones
    pub const TILED: u32 = 256; // asks what is mapped: always all of it
    pub const HEAP: u32 = 512; // takes views or samplers from the heaps by number
    pub const DENORMALS: u32 = 1024; // wants small f32 kept; the form makes them 0
    pub const STENCIL: u32 = 2048; // gives the stencil reference
    pub const BARYCENTRICS: u32 = 4096;
    pub const INT64_ATOMICS: u32 = 8192;
    pub const SAMPLE_RATE: u32 = 1 << 14; // runs once a sample
}

/// What the bytes say by themselves, before anything is bound.
#[derive(Clone, PartialEq, Debug)]
pub struct Facts {
    pub stage: crate::shader::Stage,
    pub model: [u8; 2],
    pub group: [u32; 3],
    pub resources: Vec<Resource>,
    pub inputs: Vec<Semantic>,
    pub outputs: Vec<Semantic>,
    pub patch: Vec<Semantic>, // patch constants: a hull shader's outputs, a domain shader's inputs
    pub needs: u32,
}

/// A shader in the form.
#[derive(Clone, PartialEq, Debug)]
pub struct Front {
    pub shader: Shader,
    pub patch: Option<Shader>, // a hull shader's second part, once a patch
    pub data: Vec<u32>, // constants it indexes; the caller puts them into a buffer, 16-aligned
}
