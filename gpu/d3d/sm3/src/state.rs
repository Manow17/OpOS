//! What the caller gives beside the bytecode: where things are bound, what
//! of the device's state changes a shader (the keys), and the numbers a
//! shader reads as it runs (the blocks of constants).
//!
//! Numbers of Direct3D's that a key takes as they are: comparisons (D3DCMP),
//! fog modes (D3DFOG).

use crate::decode::Shape;

// ---------------------------------------------------------- constants ----

/// c0 to c255, i0 to i15, and b0 to b15 as bits.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Constants<const N: usize> {
    pub floats: [[f32; 4]; N],
    pub ints: [[i32; 4]; 16],
    pub bools: u32,
    pub zero: [u32; 3],
}
pub type VertexConstants = Constants<256>;
pub type PixelConstants = Constants<224>;

impl<const N: usize> Default for Constants<N> {
    fn default() -> Self {
        Constants { floats: [[0.0; 4]; N], ints: [[0; 4]; 16], bools: 0, zero: [0; 3] }
    }
}

/// What every vertex shader reads of the state; the fixed functions read
/// [`FixedState`](crate::FixedState), which begins with it.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct VertexState {
    /// x, y, width, height in pixels.
    pub viewport: [f32; 4],
    /// Direct3D 9 has pixel centres at whole numbers, everybody else at
    /// halves: 1 / width and -1 / height of the viewport moves the one to
    /// the other.
    pub half: [f32; 2],
    pub zero: [f32; 2],
    /// Size, least, most (D3DRS_POINTSIZE and its limits).
    pub point: [f32; 4],
    /// Of clip space for a shader, of the world for the fixed functions.
    pub planes: [[f32; 4]; 6],
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct PixelState {
    pub fog_color: [f32; 4],
    /// D3DRS_FOGSTART, _FOGEND, _FOGDENSITY.
    pub fog: [f32; 3],
    /// D3DRS_ALPHAREF / 255.
    pub alpha: f32,
    /// D3DTSS_BUMPENVMAT00, 01, 10, 11 of each stage.
    pub bump: [[f32; 4]; 8],
    /// D3DTSS_BUMPENVLSCALE and LOFFSET.
    pub luminance: [[f32; 4]; 8],
    /// D3DRS_TEXTUREFACTOR, and D3DTSS_CONSTANT of each stage.
    pub factor: [f32; 4],
    pub constants: [[f32; 4]; 8],
}

// ---------------------------------------------------------------- keys ----

/// How the numbers of a vertex's element reach the shader.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub enum Fetch {
    /// As floats: every type that is none of the following.
    #[default]
    Float,
    /// UBYTE4, as whole numbers.
    Uint,
    /// SHORT2 and SHORT4, as whole numbers.
    Sint,
    /// UDEC3 and DEC3N, as one whole number of 32 bits.
    Udec3,
    Dec3n,
    /// The vertices have no such element.
    Missing,
}

/// What a translation depends on beside the bytecode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum State {
    Vertex(VertexKey),
    Pixel(PixelKey),
}

/// The state a vertex shader depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct VertexKey {
    /// By input register.
    pub fetch: [Fetch; 16],
    /// D3DRS_CLIPPLANEENABLE.
    pub planes: u8,
    /// Points are drawn, so their size counts.
    pub points: bool,
    /// And D3DRS_POINTSPRITEENABLE is set.
    pub sprites: bool,
}

/// The state a pixel shader depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct PixelKey {
    /// D3DRS_ALPHAFUNC; 0 without the test.
    pub alpha: u8,
    pub fog: Fog,
    /// D3DSHADE_FLAT: colours are those of the first vertex.
    pub flat: bool,
    /// Points are drawn with D3DRS_POINTSPRITEENABLE.
    pub sprites: bool,
    /// Samplers with a texture of depths: they compare.
    pub shadow: u16,
    /// Two bits a sampler: which kind of texture is there (0 flat, 1 cube, 2
    /// volume). Models 2 and 3 say it themselves.
    pub shapes: u16,
    /// A bit a stage, before model 1.4 and for the fixed functions:
    /// D3DTTFF_PROJECTED divides by w. (The fixed vertex shader puts the last
    /// component there.)
    pub projected: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub enum Fog {
    #[default]
    None,
    /// The vertex shader says how much.
    Vertex,
    /// By D3DRS_FOGTABLEMODE, from the pixel's depth, or with `w` from its w:
    /// Direct3D takes that where the projection has perspective.
    Table { mode: FogMode, w: bool },
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum FogMode {
    Exp,
    Exp2,
    Linear,
}

impl PixelKey {
    pub(crate) fn shape(&self, sampler: u32) -> Shape {
        match self.shapes >> (2 * sampler) & 3 {
            1 => Shape::Cube,
            2 => Shape::Volume,
            _ => Shape::Flat,
        }
    }
}
