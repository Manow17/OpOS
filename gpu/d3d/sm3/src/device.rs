//! The state of a Direct3D 9 device as programs set it, by Direct3D's own
//! numbers, and what shaders need of it: their keys and their constants.
//! Who keeps the state another way fills in the keys by hand.

use crate::decode::{Semantic, Shape, Usage};
use crate::fixed::Matrix;
use crate::state::*;
use alloc::collections::BTreeMap;
use opos_gputypes::Format;

/// Numbers of D3DRENDERSTATETYPE.
pub mod rs {
    pub const SHADEMODE: usize = 9;
    pub const ALPHATESTENABLE: usize = 15;
    pub const ALPHAREF: usize = 24;
    pub const ALPHAFUNC: usize = 25;
    pub const FOGENABLE: usize = 28;
    pub const SPECULARENABLE: usize = 29;
    pub const FOGCOLOR: usize = 34;
    pub const FOGTABLEMODE: usize = 35;
    pub const FOGSTART: usize = 36;
    pub const FOGEND: usize = 37;
    pub const FOGDENSITY: usize = 38;
    pub const RANGEFOGENABLE: usize = 48;
    pub const TEXTUREFACTOR: usize = 60;
    pub const LIGHTING: usize = 137;
    pub const AMBIENT: usize = 139;
    pub const FOGVERTEXMODE: usize = 140;
    pub const COLORVERTEX: usize = 141;
    pub const LOCALVIEWER: usize = 142;
    pub const NORMALIZENORMALS: usize = 143;
    pub const DIFFUSEMATERIALSOURCE: usize = 145;
    pub const SPECULARMATERIALSOURCE: usize = 146;
    pub const AMBIENTMATERIALSOURCE: usize = 147;
    pub const EMISSIVEMATERIALSOURCE: usize = 148;
    pub const VERTEXBLEND: usize = 151;
    pub const CLIPPLANEENABLE: usize = 152;
    pub const POINTSIZE: usize = 154;
    pub const POINTSIZE_MIN: usize = 155;
    pub const POINTSPRITEENABLE: usize = 156;
    pub const POINTSCALEENABLE: usize = 157;
    pub const POINTSCALE_A: usize = 158;
    pub const POINTSCALE_B: usize = 159;
    pub const POINTSCALE_C: usize = 160;
    pub const POINTSIZE_MAX: usize = 166;
    pub const INDEXEDVERTEXBLENDENABLE: usize = 167;
    pub const TWEENFACTOR: usize = 170;
    pub const COUNT: usize = 210;
}

/// Numbers of D3DTEXTURESTAGESTATETYPE.
pub mod tss {
    pub const COLOROP: usize = 1;
    pub const COLORARG1: usize = 2;
    pub const COLORARG2: usize = 3;
    pub const ALPHAOP: usize = 4;
    pub const ALPHAARG1: usize = 5;
    pub const ALPHAARG2: usize = 6;
    pub const BUMPENVMAT00: usize = 7;
    pub const TEXCOORDINDEX: usize = 11;
    pub const BUMPENVLSCALE: usize = 22;
    pub const BUMPENVLOFFSET: usize = 23;
    pub const TEXTURETRANSFORMFLAGS: usize = 24;
    pub const COLORARG0: usize = 26;
    pub const ALPHAARG0: usize = 27;
    pub const RESULTARG: usize = 28;
    pub const CONSTANT: usize = 32;
    pub const COUNT: usize = 33;
}

/// Numbers of D3DTEXTUREOP.
pub mod top {
    pub const DISABLE: u8 = 1;
    pub const SELECTARG1: u8 = 2;
    pub const SELECTARG2: u8 = 3;
    pub const MODULATE: u8 = 4;
    pub const MODULATE2X: u8 = 5;
    pub const MODULATE4X: u8 = 6;
    pub const ADD: u8 = 7;
    pub const ADDSIGNED: u8 = 8;
    pub const ADDSIGNED2X: u8 = 9;
    pub const SUBTRACT: u8 = 10;
    pub const ADDSMOOTH: u8 = 11;
    pub const BLENDDIFFUSEALPHA: u8 = 12;
    pub const BLENDTEXTUREALPHA: u8 = 13;
    pub const BLENDFACTORALPHA: u8 = 14;
    pub const BLENDTEXTUREALPHAPM: u8 = 15;
    pub const BLENDCURRENTALPHA: u8 = 16;
    pub const PREMODULATE: u8 = 17;
    pub const MODULATEALPHA_ADDCOLOR: u8 = 18;
    pub const MODULATECOLOR_ADDALPHA: u8 = 19;
    pub const MODULATEINVALPHA_ADDCOLOR: u8 = 20;
    pub const MODULATEINVCOLOR_ADDALPHA: u8 = 21;
    pub const BUMPENVMAP: u8 = 22;
    pub const BUMPENVMAPLUMINANCE: u8 = 23;
    pub const DOTPRODUCT3: u8 = 24;
    pub const MULTIPLYADD: u8 = 25;
    pub const LERP: u8 = 26;
}

/// Numbers of D3DTA.
pub mod ta {
    pub const DIFFUSE: u8 = 0;
    pub const CURRENT: u8 = 1;
    pub const TEXTURE: u8 = 2;
    pub const TFACTOR: u8 = 3;
    pub const SPECULAR: u8 = 4;
    pub const TEMP: u8 = 5;
    pub const CONSTANT: u8 = 6;
    /// Our own: the alpha of a texture that is not there, 1.
    pub const FULL: u8 = 7;
    /// Which of these; the bits behind it change the value.
    pub const SELECT: u8 = 15;
    pub const COMPLEMENT: u8 = 0x10;
    pub const ALPHAREPLICATE: u8 = 0x20;
}

/// One element of a vertex declaration, as D3DVERTEXELEMENT9 has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Element {
    pub stream: u16,
    pub offset: u16,
    pub kind: u8,
    pub semantic: Semantic,
}

/// How a D3DDECLTYPE is read: the format of the element, and what the shader
/// makes of it.
pub fn format(kind: u8) -> Option<(Format, Fetch)> {
    Some(match kind {
        0 => (Format::R32Float, Fetch::Float),
        1 => (Format::Rg32Float, Fetch::Float),
        2 => (Format::Rgb32Float, Fetch::Float),
        3 => (Format::Rgba32Float, Fetch::Float),
        4 => (Format::Bgra8Unorm, Fetch::Float),
        5 => (Format::Rgba8Uint, Fetch::Uint),
        6 => (Format::Rg16Sint, Fetch::Sint),
        7 => (Format::Rgba16Sint, Fetch::Sint),
        8 => (Format::Rgba8Unorm, Fetch::Float),
        9 => (Format::Rg16Snorm, Fetch::Float),
        10 => (Format::Rgba16Snorm, Fetch::Float),
        11 => (Format::Rg16Unorm, Fetch::Float),
        12 => (Format::Rgba16Unorm, Fetch::Float),
        13 => (Format::R32Uint, Fetch::Udec3),
        14 => (Format::R32Uint, Fetch::Dec3n),
        15 => (Format::Rg16Float, Fetch::Float),
        16 => (Format::Rgba16Float, Fetch::Float),
        _ => return None,
    })
}

/// D3DLIGHT9.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Light {
    /// 1 a point, 2 a spot, 3 directional.
    pub kind: u32,
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub ambient: [f32; 4],
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub falloff: f32,
    pub attenuation: [f32; 3],
    pub theta: f32,
    pub phi: f32,
}

/// D3DMATERIAL9.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Material {
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub specular: [f32; 4],
    pub emissive: [f32; 4],
    pub power: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub render: [u32; rs::COUNT],
    pub stages: [[u32; tss::COUNT]; 8],
    /// The kind of texture of each sampler, if there is one.
    pub textures: [Option<Shape>; 16],
    /// Samplers whose texture holds depths.
    pub shadow: u16,
    pub planes: [[f32; 4]; 6],
    /// x, y, width, height; nearest and farthest depth.
    pub viewport: [f32; 6],
    pub projection: Matrix,
    pub view: Matrix,
    /// D3DTS_WORLDMATRIX(n), where it is not the identity.
    pub worlds: BTreeMap<u8, Matrix>,
    /// D3DTS_TEXTURE0 to 7.
    pub coordinates: [Matrix; 8],
    /// Those that are on, by their index. The first eight shine.
    pub lights: BTreeMap<u32, Light>,
    pub material: Material,
}

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

impl Default for Device {
    /// As Direct3D starts: what is not zero.
    fn default() -> Device {
        const ONE: u32 = 0x3f80_0000;
        let mut render = [0; rs::COUNT];
        for (state, value) in [
            (rs::SHADEMODE, 2),
            (rs::ALPHAFUNC, 8),
            (rs::FOGEND, ONE),
            (rs::FOGDENSITY, ONE),
            (rs::TEXTUREFACTOR, !0),
            (rs::LIGHTING, 1),
            (rs::COLORVERTEX, 1),
            (rs::LOCALVIEWER, 1),
            (rs::DIFFUSEMATERIALSOURCE, 1),
            (rs::SPECULARMATERIALSOURCE, 2),
            (rs::POINTSIZE, ONE),
            (rs::POINTSIZE_MIN, ONE),
            (rs::POINTSCALE_A, ONE),
            (rs::POINTSIZE_MAX, 8192f32.to_bits()),
        ] {
            render[state] = value;
        }
        let stages = core::array::from_fn(|n| {
            let mut s = [0; tss::COUNT];
            let first = n == 0;
            for (state, value) in [
                (tss::COLOROP, if first { 4 } else { 1 }),
                (tss::ALPHAOP, if first { 2 } else { 1 }),
                (tss::COLORARG1, 2),
                (tss::COLORARG2, 1),
                (tss::ALPHAARG1, 2),
                (tss::ALPHAARG2, 1),
                (tss::TEXCOORDINDEX, n as u32),
                (tss::COLORARG0, 1),
                (tss::ALPHAARG0, 1),
                (tss::RESULTARG, 1),
            ] {
                s[state] = value;
            }
            s
        });
        Device {
            render,
            stages,
            textures: [None; 16],
            shadow: 0,
            planes: [[0.0; 4]; 6],
            viewport: [0.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            projection: IDENTITY,
            view: IDENTITY,
            worlds: BTreeMap::new(),
            coordinates: [IDENTITY; 8],
            lights: BTreeMap::new(),
            // Black: the documents say white, Windows does otherwise.
            material: Material::default(),
        }
    }
}

/// A D3DCOLOR as red, green, blue, alpha.
pub fn color(c: u32) -> [f32; 4] {
    [16, 8, 0, 24].map(|s| (c >> s & 255) as f32 / 255.0)
}

impl Device {
    pub fn on(&self, state: usize) -> bool {
        self.render[state] != 0
    }

    pub fn real(&self, state: usize) -> f32 {
        f32::from_bits(self.render[state])
    }

    pub(crate) fn mode(&self, state: usize) -> Option<FogMode> {
        match self.render[state] {
            1 => Some(FogMode::Exp),
            2 => Some(FogMode::Exp2),
            3 => Some(FogMode::Linear),
            _ => None,
        }
    }

    /// A matrix by its number in D3DTRANSFORMSTATETYPE.
    pub fn transform(&mut self, which: u32) -> Option<&mut Matrix> {
        match which {
            2 => Some(&mut self.view),
            3 => Some(&mut self.projection),
            16..24 => self.coordinates.get_mut(which as usize - 16),
            256..512 => Some(self.worlds.entry((which - 256) as u8).or_insert(IDENTITY)),
            _ => None,
        }
    }

    pub(crate) fn world(&self, n: usize) -> &Matrix {
        u8::try_from(n).ok().and_then(|n| self.worlds.get(&n)).unwrap_or(&IDENTITY)
    }

    /// The nearest and farthest depth to draw with: vertices that are in
    /// pixels already bring depths the viewport does not change.
    pub fn depths(&self, elements: &[Element]) -> [f32; 2] {
        if ready(elements) { [0.0, 1.0] } else { [self.viewport[4], self.viewport[5]] }
    }

    pub fn fog(&self) -> Fog {
        if !self.on(rs::FOGENABLE) {
            return Fog::None;
        }
        // Without perspective w is 1 everywhere.
        let w = self.projection.map(|row| row[3]) != [0.0, 0.0, 0.0, 1.0];
        self.mode(rs::FOGTABLEMODE).map_or(Fog::Vertex, |mode| Fog::Table { mode, w })
    }

    /// `points`: what is drawn are points.
    pub fn pixel_key(&self, points: bool) -> PixelKey {
        let mut key = PixelKey {
            alpha: if self.on(rs::ALPHATESTENABLE) && self.render[rs::ALPHAFUNC] < 8 { self.render[rs::ALPHAFUNC] as u8 } else { 0 },
            fog: self.fog(),
            flat: self.render[rs::SHADEMODE] == 1,
            sprites: points && self.on(rs::POINTSPRITEENABLE),
            shadow: self.shadow,
            shapes: 0,
            projected: 0,
        };
        for (n, t) in self.textures.iter().take(8).enumerate() {
            key.shapes |= match t {
                Some(Shape::Cube) => 1,
                Some(Shape::Volume) => 2,
                _ => 0,
            } << (2 * n);
        }
        for (n, s) in self.stages.iter().enumerate() {
            if s[tss::TEXTURETRANSFORMFLAGS] & 256 != 0 {
                key.projected |= 1 << n;
            }
        }
        key
    }

    /// `inputs` as [`crate::Program::inputs`] gives them.
    pub fn vertex_key(&self, inputs: &[(u16, Semantic)], elements: &[Element], points: bool) -> VertexKey {
        let mut key = VertexKey { fetch: [Fetch::Missing; 16], planes: self.render[rs::CLIPPLANEENABLE] as u8 & 63, points, sprites: points && self.on(rs::POINTSPRITEENABLE) };
        for (register, semantic) in inputs {
            if let Some((_, how)) = elements.iter().find(|e| same(e.semantic, *semantic)).and_then(|e| format(e.kind)) {
                key.fetch[usize::from(*register)] = how;
            }
        }
        key
    }

    pub fn vertex_state(&self) -> VertexState {
        let [x, y, width, height, ..] = self.viewport;
        VertexState {
            viewport: [x, y, width, height],
            half: [1.0 / width, -1.0 / height],
            zero: [0.0; 2],
            point: [self.real(rs::POINTSIZE), self.real(rs::POINTSIZE_MIN), self.real(rs::POINTSIZE_MAX), 0.0],
            planes: self.planes,
        }
    }

    pub fn pixel_state(&self) -> PixelState {
        let real = |n: usize, state: usize| f32::from_bits(self.stages[n][state]);
        PixelState {
            fog_color: color(self.render[rs::FOGCOLOR]),
            fog: [self.real(rs::FOGSTART), self.real(rs::FOGEND), self.real(rs::FOGDENSITY)],
            alpha: (self.render[rs::ALPHAREF] & 255) as f32 / 255.0,
            bump: core::array::from_fn(|n| core::array::from_fn(|c| real(n, tss::BUMPENVMAT00 + c))),
            luminance: core::array::from_fn(|n| [real(n, tss::BUMPENVLSCALE), real(n, tss::BUMPENVLOFFSET), 0.0, 0.0]),
            factor: color(self.render[rs::TEXTUREFACTOR]),
            constants: core::array::from_fn(|n| color(self.stages[n][tss::CONSTANT])),
        }
    }
}

/// A transformed position is a position to a shader.
pub fn same(element: Semantic, wanted: Semantic) -> bool {
    element == wanted || element.usage == Usage::PositionT && wanted == Semantic { usage: Usage::Position, index: 0 }
}

/// Whether the vertices are in pixels already.
pub fn ready(elements: &[Element]) -> bool {
    elements.iter().any(|e| e.semantic == Semantic { usage: Usage::PositionT, index: 0 })
}
