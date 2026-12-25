//! `opos-gputypes`: the words that the graphics layer (`opos-gpu`), its
//! back ends and its users share. ARCHITECTURE.md, "The shared
//! interfaces", is where they are decided; a test of `xtask` compares the
//! two.
//!
//! * here: formats, textures, views, pipelines, commands.
//! * [`backend`]: what a back end does, the system under it, and [`Crew`].
//! * `middle.rs`: what lies between the vertices and the rasterizer.
//! * [`front`]: what the translators of Direct3D's bytecodes take and give.
//! * [`shader`]: the form every shader is written in.

#![no_std]

extern crate alloc;

pub mod backend;
pub mod front;
mod middle;
pub mod shader;

pub use backend::*;
pub use middle::*;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use shader::Shader;

/// DXGI's numbers, so that Phase 9 needs no table.
#[repr(u16)] #[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Unknown = 0,
    Rgba32Float = 2, Rgba32Uint = 3, Rgba32Sint = 4,
    Rgb32Float = 6, Rgb32Uint = 7, Rgb32Sint = 8,
    Rgba16Float = 10, Rgba16Unorm = 11, Rgba16Uint = 12, Rgba16Snorm = 13, Rgba16Sint = 14,
    Rg32Float = 16, Rg32Uint = 17, Rg32Sint = 18,
    D32FloatS8 = 20, R32FloatX8 = 21, X32G8Uint = 22, // the last two: its depth, its stencil in a view
    Rgb10a2Unorm = 24, Rgb10a2Uint = 25, R11g11b10Float = 26,
    Rgba8Unorm = 28, Rgba8Srgb = 29, Rgba8Uint = 30, Rgba8Snorm = 31, Rgba8Sint = 32,
    Rg16Float = 34, Rg16Unorm = 35, Rg16Uint = 36, Rg16Snorm = 37, Rg16Sint = 38,
    D32Float = 40, R32Float = 41, R32Uint = 42, R32Sint = 43,
    D24UnormS8 = 45, R24UnormX8 = 46, X24G8Uint = 47,
    Rg8Unorm = 49, Rg8Uint = 50, Rg8Snorm = 51, Rg8Sint = 52,
    R16Float = 54, D16Unorm = 55, R16Unorm = 56, R16Uint = 57, R16Snorm = 58, R16Sint = 59,
    R8Unorm = 61, R8Uint = 62, R8Snorm = 63, R8Sint = 64, A8Unorm = 65,
    Rgb9e5 = 67,
    Bc1Unorm = 71, Bc1Srgb = 72, Bc2Unorm = 74, Bc2Srgb = 75, Bc3Unorm = 77, Bc3Srgb = 78,
    Bc4Unorm = 80, Bc4Snorm = 81, Bc5Unorm = 83, Bc5Snorm = 84,
    B5g6r5Unorm = 85, B5g5r5a1Unorm = 86,
    Bgra8Unorm = 87, Bgrx8Unorm = 88, Bgra8Srgb = 91, Bgrx8Srgb = 93,
    Bc6hUf16 = 95, Bc6hSf16 = 96, Bc7Unorm = 98, Bc7Srgb = 99,
    Bgra4Unorm = 115,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error { Unsupported, Invalid(&'static str), NoMemory, Lost, Shader(&'static str), Os(i32) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dimension { D1, D2, D3, Cube }

pub mod usage { // of a texture or buffer
    pub const SAMPLED: u32 = 1;
    pub const STORAGE: u32 = 2;
    pub const TARGET: u32 = 4;
    pub const DEPTH: u32 = 8;
    pub const SCREEN: u32 = 16; // linear, as a chain or the screen wants it
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TextureDesc {
    pub dimension: Dimension,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub depth: u32, // 1 but for D3
    pub layers: u32, // 6 a cube
    pub mips: u32,
    pub samples: u32, // 1, 2, 4 or 8
    pub usage: u32,
}
/// Where a texture's parts lie in its memory.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    pub tiling: u32, // 0: linear; else the back end's own number
    pub layer: u64, // bytes from one layer to the next
    pub mips: Vec<MipPlace>,
    pub stencil: Option<Box<Layout>>, // where stencil is a surface of its own; offsets from the texture's start
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MipPlace { pub offset: u64, pub row: u32, pub slice: u64 } // bytes from row to row (of blocks), from depth to depth

/// Memory the GPU and the program see.
pub struct Memory { pub handle: u64, pub size: u64, pub cpu: *mut u8, pub address: u64, pub owner: Option<Arc<dyn Owner>> }
// SAFETY: `cpu` is a mapping that lives as long as the memory; who writes
// there orders it with others by fences.
unsafe impl Send for Memory {}
// SAFETY: as above.
unsafe impl Sync for Memory {}
impl Drop for Memory {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() { owner.free(self) }
    }
}
/// Who takes a memory back when nothing holds it any more. Only the layer
/// sets one. `free` must not panic: it runs in a drop.
pub trait Owner: Send + Sync { fn free(&self, memory: &Memory); }
#[derive(Clone)]
pub struct Buffer { pub memory: Arc<Memory>, pub offset: u64, pub size: u64 }
#[derive(Clone)]
pub struct Texture { pub memory: Arc<Memory>, pub offset: u64, pub desc: TextureDesc, pub layout: Arc<Layout> }

pub const VIEW_BYTES: usize = 64; // one view in a view heap
pub const SAMPLER_BYTES: usize = 16; // one sampler in a sampler heap
pub const ROOT_WORDS: usize = 80;
/// Kinds of memory in Xe-LP's state, numbers of the table the kernel fills.
pub mod mocs {
    pub const CACHED: u8 = 2;
    pub const UNCACHED: u8 = 3;
    pub const SCREEN: u8 = 61; // the hardware's own
}

#[derive(Clone)]
pub enum ViewDesc {
    Null(Dimension),
    /// `stride` 0: typed by `format`, or raw with `Unknown`.
    /// `counter`: a word that `Op::Counter` counts in.
    Buffer { buffer: Buffer, stride: u32, format: Format, write: bool, counter: Option<Buffer> },
    Texture { texture: Texture, format: Format, dimension: Dimension, mip: u32, mips: u32, layer: u32, layers: u32, plane: u8, swizzle: [u8; 4], write: bool }, // plane: 1 stencil; swizzle: 0-3 a channel, 4 zero, 5 one
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter { Point, Linear }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wrap { Repeat, Mirror, Clamp, Border, MirrorOnce }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Compare { Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SamplerDesc {
    pub min: Filter, pub mag: Filter, pub mip: Filter,
    pub anisotropy: u32, // 1 to 16
    pub wrap: [Wrap; 3],
    pub bias: f32, pub min_lod: f32, pub max_lod: f32,
    pub compare: Option<Compare>,
    pub border: [f32; 4],
}

/// Patches: 1 to 32 points each.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Topology { Points, Lines, LineStrip, Triangles, TriangleStrip, TriangleFan, LinesAdjacent, LineStripAdjacent, TrianglesAdjacent, TriangleStripAdjacent, Patches(u8) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Element { pub slot: u32, pub format: Format, pub offset: u32, pub instances: u32, pub input: u32 } // instances 0: a vertex's; input: the shader's slot
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cull { None, Front, Back }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Raster { pub wire: bool, pub cull: Cull, pub front_ccw: bool, pub bias: i32, pub bias_clamp: f32, pub bias_slope: f32, pub clip_depth: bool }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StencilOp { Keep, Zero, Replace, IncClamp, DecClamp, Invert, IncWrap, DecWrap }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StencilFace { pub fail: StencilOp, pub depth_fail: StencilOp, pub pass: StencilOp, pub test: Compare }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Depth { pub test: Option<Compare>, pub write: bool, pub stencil: bool, pub read_mask: u8, pub write_mask: u8, pub front: StencilFace, pub back: StencilFace }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Factor { Zero, One, Src, InvSrc, SrcAlpha, InvSrcAlpha, Dst, InvDst, DstAlpha, InvDstAlpha, SrcAlphaSat, Constant, InvConstant, Src1, InvSrc1, Src1Alpha, InvSrc1Alpha }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlendOp { Add, Sub, RevSub, Min, Max }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blend { pub src: Factor, pub dst: Factor, pub op: BlendOp, pub src_alpha: Factor, pub dst_alpha: Factor, pub op_alpha: BlendOp }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target { pub format: Format, pub blend: Option<Blend>, pub logic: Option<u8>, pub mask: u8 } // logic: Direct3D 12's numbers; mask: red 1 ... alpha 8

#[derive(Clone)]
pub struct GraphicsDesc {
    pub vertex: Arc<Shader>,
    pub middle: Option<Middle>,
    pub pixel: Option<Arc<Shader>>,
    pub elements: Vec<Element>,
    pub topology: Topology,
    pub strip_cut: bool, // the highest index of its width starts a new strip
    pub raster: Raster,
    pub depth: Depth,
    pub depth_format: Format, // Unknown: none
    pub targets: Vec<Target>, // at most 8
    pub alpha_to_coverage: bool,
    pub samples: u32,
    pub sample_mask: u32,
}
#[derive(Clone)]
pub struct ComputeDesc { pub shader: Arc<Shader> }

/// One part of a texture.
#[derive(Clone)]
pub struct Part { pub texture: Texture, pub mip: u32, pub layer: u32, pub plane: u8 } // plane: 0 colour or depth, 1 stencil
#[derive(Clone)]
pub struct Attachment { pub part: Part, pub format: Format, pub layers: u32 }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Viewport { pub x: f32, pub y: f32, pub width: f32, pub height: f32, pub near: f32, pub far: f32 }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area { pub x0: u32, pub y0: u32, pub z0: u32, pub x1: u32, pub y1: u32, pub z1: u32 }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use { Common, Target, DepthWrite, DepthRead, Sampled, Storage, CopyFrom, CopyTo, Vertex, Index, Constant, Indirect, Screen }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueryKind { Samples, AnySample, Time, Statistics, Output(u8) } // Output(stream): two u64, primitives written and needed
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndirectArg { Draw, DrawIndexed, Dispatch, Root { compute: bool, first: u8, count: u8 }, Vertices { slot: u8 }, Indices } // Direct3D 12's layouts, one after another; a draw or dispatch comes last

#[derive(Clone)]
pub enum Command {
    Pipeline(Arc<dyn Pipeline>),
    /// GPU addresses of the view and the sampler heap.
    Heaps { views: u64, samplers: u64 },
    Root { compute: bool, first: u8, count: u8, words: [u32; 16] },
    Vertices { slot: u32, address: u64, size: u32, stride: u32 },
    Indices { address: u64, size: u32, wide: bool },
    Viewports(Vec<Viewport>),
    Scissors(Vec<[i32; 4]>),
    BlendConstant([f32; 4]),
    StencilRef(u8),
    Targets { color: Vec<Option<Attachment>>, depth: Option<Attachment> },
    ClearColor { target: Attachment, color: [f32; 4], areas: Vec<[i32; 4]> }, // no areas: all of it
    ClearDepth { target: Attachment, depth: Option<f32>, stencil: Option<u8>, areas: Vec<[i32; 4]> },
    Draw { vertices: u32, instances: u32, first: u32, first_instance: u32 },
    DrawIndexed { indices: u32, instances: u32, first: u32, base: i32, first_instance: u32 },
    Dispatch { groups: [u32; 3] },
    Indirect { layout: Arc<[IndirectArg]>, args: Buffer, stride: u32, most: u32, counter: Option<Buffer> }, // counter: how many, at most `most`
    FillBuffer { to: Buffer, value: u32 },
    CopyBuffer { from: Buffer, to: Buffer },
    CopyTexture { from: Part, area: Area, to: Part, at: [u32; 3] },
    Upload { from: Buffer, row: u32, slice: u32, to: Part, area: Area },
    Download { from: Part, area: Area, to: Buffer, row: u32, slice: u32 },
    Resolve { from: Part, to: Part, format: Format },
    Barrier { buffer: Option<Buffer>, texture: Option<Texture>, before: Use, after: Use },
    QueryBegin { kind: QueryKind, to: Buffer },
    QueryEnd { kind: QueryKind, to: Buffer }, // u64 results; Statistics: Direct3D 11's eleven
    Predicate { from: Option<Buffer>, equal_zero: bool }, // while the u64, read here, is (not) zero: skips draws, dispatches, indirects, copies, clears, fills and resolves
    Marker(String),
    /// In place of the pipeline's, of the same kind (points, lines,
    /// triangles, patches of the same size), until the next Pipeline.
    Topology(Topology),
    Outputs([Option<Output>; 4]),
    /// As many vertices as `filled` bytes hold at `stride`.
    DrawFilled { filled: Buffer, stride: u32 },
    ClearStorage { view: ViewDesc, value: ClearValue, areas: Vec<[i32; 4]> },
    ResolveArea { from: Part, area: Area, to: Part, at: [u32; 2], format: Format, how: ResolveHow },
}

/// What a back end made of a pipeline description.
pub trait Pipeline: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
