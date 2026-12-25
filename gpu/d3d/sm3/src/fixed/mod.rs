//! What Direct3D 9 calculates where a program sets no shader: the fixed
//! functions, written as shaders from keys that say which of them are on.
//!
//! * `key.rs`: the keys out of the device's state; `state.rs`: the numbers.
//! * `vertex.rs`: a vertex blended, moved and given its coordinates;
//!   `light.rs`: its colours. `pixel.rs`: the texture stages.
//!
//! The rules are those of the PC's GPU and WARP, which agree; the reference
//! rasterizer goes its own way in a few, and rounds lit colours to 8 bits.

mod key;
mod light;
mod pixel;
mod state;
mod vertex;

pub use pixel::fixed_pixel;
pub use state::{FixedState, Joint, LightState, Matrix};
pub use vertex::fixed_vertex;

use crate::decode::{Semantic, Usage};
use crate::ends::semantic;
use crate::state::{Fetch, FogMode, PixelKey, VertexKey};
use alloc::vec::Vec;

/// Input registers of the fixed vertex shader.
pub mod register {
    pub const POSITION: u16 = 0;
    pub const WEIGHTS: u16 = 1;
    pub const INDICES: u16 = 2;
    pub const NORMAL: u16 = 3;
    pub const SIZE: u16 = 4;
    pub const DIFFUSE: u16 = 5;
    pub const SPECULAR: u16 = 6;
    pub const POSITION1: u16 = 7;
    /// And the seven after it.
    pub const TEXCOORD: u16 = 8;
    pub const NORMAL1: u16 = 16;
}

/// What each input register takes.
pub(crate) const INPUTS: [Semantic; 17] = [
    semantic(Usage::Position, 0),
    semantic(Usage::BlendWeight, 0),
    semantic(Usage::BlendIndices, 0),
    semantic(Usage::Normal, 0),
    semantic(Usage::PointSize, 0),
    semantic(Usage::Color, 0),
    semantic(Usage::Color, 1),
    semantic(Usage::Position, 1),
    semantic(Usage::TexCoord, 0),
    semantic(Usage::TexCoord, 1),
    semantic(Usage::TexCoord, 2),
    semantic(Usage::TexCoord, 3),
    semantic(Usage::TexCoord, 4),
    semantic(Usage::TexCoord, 5),
    semantic(Usage::TexCoord, 6),
    semantic(Usage::TexCoord, 7),
    semantic(Usage::Normal, 1),
];

// ------------------------------------------------------------ vertices ----

/// The state the fixed vertex function depends on. What cannot matter is as
/// by default, so that equal shaders have equal keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FixedVertex {
    /// Elements that are not read are missing here.
    pub vertex: VertexKey,
    /// Of register 16, which the key above has no room for.
    pub normal1: Fetch,
    /// POSITIONT: the vertices are in pixels already.
    pub ready: bool,
    pub blend: Blend,
    pub normalize: bool,
    /// D3DRS_LOCALVIEWER.
    pub local: bool,
    pub lighting: Option<Lighting>,
    pub fog: VertexFog,
    /// D3DRS_POINTSCALEENABLE.
    pub scaled: bool,
    /// What each stage gets.
    pub coordinates: [Coordinate; 8],
}

/// How a vertex is put together: so many weights, one matrix more.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Blend {
    /// The first world matrix.
    #[default]
    None,
    /// The first few.
    Plain(u8),
    /// Those the vertex names.
    Indexed(u8),
    /// Between two positions.
    Tween,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Lighting {
    pub lights: [Kind; 8],
    /// D3DRS_SPECULARENABLE.
    pub specular: bool,
    /// Where the colours of the material come from.
    pub from: Sources,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Sources {
    pub diffuse: Source,
    pub ambient: Source,
    pub specular: Source,
    pub emissive: Source,
}

/// D3DMATERIALCOLORSOURCE.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Source {
    #[default]
    Material,
    Color1,
    Color2,
}

/// D3DLIGHTTYPE.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Kind {
    #[default]
    None,
    Point,
    Spot,
    Directional,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum VertexFog {
    #[default]
    None,
    /// The second colour's alpha.
    Alpha,
    /// By the depth in view space, or with `range` by the distance.
    Depth { mode: FogMode, range: bool },
}

/// The coordinates of a stage.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Coordinate {
    pub from: Origin,
    /// So many components come out of the stage's matrix, 2 to 4; 0: it is
    /// not used.
    pub count: u8,
    /// D3DTTFF_PROJECTED: the last component stands in w too.
    pub projected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Origin {
    /// Zeros.
    #[default]
    Nothing,
    /// An element of the vertex and how many components it has; 0: the
    /// vertices lack it, but a matrix makes something of that.
    Set { set: u8, size: u8 },
    Normal,
    Position,
    Reflection,
    Sphere,
}

impl FixedVertex {
    pub fn fetch(&self, register: u16) -> Fetch {
        if register == register::NORMAL1 { self.normal1 } else { self.vertex.fetch[usize::from(register)] }
    }

    pub(crate) fn has(&self, register: u16) -> bool {
        self.fetch(register) != Fetch::Missing
    }

    /// Which input register takes which element, as
    /// [`crate::Program::inputs`] says it.
    pub fn inputs(&self) -> Vec<(u16, Semantic)> {
        (0..).zip(INPUTS).filter(|(r, _)| self.has(*r)).collect()
    }
}

// -------------------------------------------------------------- pixels ----

/// The state the texture stages depend on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FixedPixel {
    /// Of stages that read no texture its bits are 0.
    pub pixel: PixelKey,
    /// Up to the first whose colour has no operation.
    pub stages: [TextureStage; 8],
    /// D3DRS_SPECULARENABLE: the second colour is added at the end.
    pub specular: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct TextureStage {
    pub color: Combine,
    /// Without an operation the alpha stays as it was.
    pub alpha: Combine,
    /// D3DTSS_RESULTARG is D3DTA_TEMP.
    pub temp: bool,
}

/// An operation by its number in D3DTEXTUREOP (`device::top`), 0 for none,
/// and its arguments 0, 1 and 2 by theirs (`device::ta`). Arguments it does
/// not look at are 0.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Combine {
    pub op: u8,
    pub args: [u8; 3],
}
