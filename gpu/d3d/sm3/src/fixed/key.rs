//! The keys of the fixed functions, out of the device's state: only what
//! changes the shaders, and odd values as Windows takes them.

use super::*;
use crate::device::{Device, Element, Light, ready, rs, ta, top, tss};
use crate::state::Fog;

// ------------------------------------------------------------ vertices ----

/// How many components an element has to the fixed functions, who know but
/// the types of one to four floats.
fn components(kind: u8) -> u8 {
    if kind < 4 { kind + 1 } else { 1 }
}

impl Device {
    /// The lights that shine.
    pub(crate) fn shining(&self) -> impl Iterator<Item = (&Light, Kind)> {
        let kind = |l: &Light| match l.kind {
            1 => Kind::Point,
            2 => Kind::Spot,
            3 => Kind::Directional,
            _ => Kind::None,
        };
        self.lights.values().map(move |l| (l, kind(l))).filter(|l| l.1 != Kind::None).take(8)
    }

    /// `points`: what is drawn are points.
    pub fn fixed_vertex_key(&self, elements: &[Element], points: bool) -> FixedVertex {
        let ready = ready(elements);
        let wanted: Vec<(u16, Semantic)> = (0..).zip(INPUTS).collect();
        let size = |register: u16| elements.iter().find(|e| e.semantic == INPUTS[usize::from(register)]).map_or(0, |e| components(e.kind));

        // The first 16, and the last as if it were the first of them.
        let mut vertex = self.vertex_key(&wanted[..16], elements, points);
        let last = self.vertex_key(&[(0, INPUTS[16])], elements, points);
        if ready {
            vertex.planes = 0;
        }
        let mut key = FixedVertex { vertex, normal1: last.fetch[0], ready, ..FixedVertex::default() };
        for n in 0..8 {
            key.coordinates[n] = self.coordinate(n, ready, size);
        }
        key.fog = self.vertex_fog(ready);
        key.scaled = points && !ready && self.on(rs::POINTSCALEENABLE);
        if !ready {
            key.blend = self.blend(&key);
            key.lighting = self.on(rs::LIGHTING).then(|| self.lighting(&key));
        }
        self.unread(&mut key);
        key
    }

    fn blend(&self, key: &FixedVertex) -> Blend {
        let weights = match self.render[rs::VERTEXBLEND] {
            n @ 1..4 => n as u8,
            255 if key.has(register::POSITION1) || key.has(register::NORMAL1) => return Blend::Tween,
            256 => 0,
            _ => return Blend::None,
        };
        if self.on(rs::INDEXEDVERTEXBLENDENABLE) {
            Blend::Indexed(weights)
        } else if weights == 0 || !key.has(register::WEIGHTS) {
            Blend::None
        } else {
            Blend::Plain(weights)
        }
    }

    fn lighting(&self, key: &FixedVertex) -> Lighting {
        let specular = self.on(rs::SPECULARENABLE);
        let source = |state: usize| match self.render[state] {
            1 if self.on(rs::COLORVERTEX) && key.has(register::DIFFUSE) => Source::Color1,
            2 if self.on(rs::COLORVERTEX) && key.has(register::SPECULAR) => Source::Color2,
            _ => Source::Material,
        };
        let mut lights = [Kind::None; 8];
        for ((_, kind), light) in self.shining().zip(&mut lights) {
            *light = kind;
        }
        Lighting {
            lights,
            specular,
            from: Sources {
                diffuse: source(rs::DIFFUSEMATERIALSOURCE),
                ambient: source(rs::AMBIENTMATERIALSOURCE),
                specular: if specular { source(rs::SPECULARMATERIALSOURCE) } else { Source::Material },
                emissive: source(rs::EMISSIVEMATERIALSOURCE),
            },
        }
    }

    fn vertex_fog(&self, ready: bool) -> VertexFog {
        if self.fog() != Fog::Vertex {
            return VertexFog::None;
        }
        match self.mode(rs::FOGVERTEXMODE).filter(|_| !ready) {
            Some(mode) => VertexFog::Depth { mode, range: self.on(rs::RANGEFOGENABLE) },
            None => VertexFog::Alpha,
        }
    }

    fn coordinate(&self, stage: usize, ready: bool, size: impl Fn(u16) -> u8) -> Coordinate {
        let (index, flags) = (self.stages[stage][tss::TEXCOORDINDEX], self.stages[stage][tss::TEXTURETRANSFORMFLAGS]);
        // Vertices in pixels are neither turned nor given new coordinates.
        let count = match flags & 255 {
            n @ 2..5 if !ready => n as u8,
            _ => 0,
        };
        let from = match index >> 16 {
            1 if !ready => Origin::Normal,
            2 if !ready => Origin::Position,
            3 if !ready => Origin::Reflection,
            4 if !ready => Origin::Sphere,
            _ => match (index & 0xffff, count) {
                (set @ 0..8, _) if size(register::TEXCOORD + set as u16) > 0 => Origin::Set { set: set as u8, size: size(register::TEXCOORD + set as u16) },
                (_, 0) => Origin::Nothing,
                _ => Origin::Set { set: 0, size: 0 },
            },
        };
        // Which component is the last, if one is divided by.
        let last = match from {
            Origin::Nothing => 4,
            _ if count > 0 => count,
            Origin::Set { size: 1 | 2, .. } if ready => 4,
            Origin::Set { size, .. } => size,
            Origin::Sphere => 2,
            _ => 3,
        };
        Coordinate { from, count, projected: flags & 256 != 0 && last < 4 }
    }

    /// Takes out what the shader will not read.
    fn unread(&self, key: &mut FixedVertex) {
        let made = |f: Origin| key.coordinates.iter().any(|c| c.from == f);
        let lit = key.lighting.is_some_and(|l| l.lights[0] != Kind::None);
        let shines = lit && key.lighting.is_some_and(|l| l.specular);
        let mirrored = made(Origin::Reflection) || made(Origin::Sphere);
        let normal = lit || mirrored || made(Origin::Normal);
        let tween = key.blend == Blend::Tween;
        let from = |s: Source| key.lighting.is_some_and(|l| [l.from.diffuse, l.from.ambient, l.from.specular, l.from.emissive].contains(&s));
        let second = key.lighting.is_none_or(|l| !l.specular) || from(Source::Color2) || key.fog == VertexFog::Alpha;
        let reads = [
            true,
            matches!(key.blend, Blend::Plain(1..) | Blend::Indexed(1..)),
            matches!(key.blend, Blend::Indexed(_)),
            normal,
            key.vertex.points,
            key.lighting.is_none() || from(Source::Color1),
            second,
            tween,
        ];
        let set = |n: usize| key.coordinates.iter().any(|c| matches!(c.from, Origin::Set { set, size: 1.. } if usize::from(set) == n));
        let sets: [bool; 8] = core::array::from_fn(set);
        for (fetch, read) in key.vertex.fetch.iter_mut().zip(reads.into_iter().chain(sets)) {
            if !read {
                *fetch = Fetch::Missing;
            }
        }
        if !(normal && tween) {
            key.normal1 = Fetch::Missing;
        }
        if tween && !key.has(register::POSITION1) && !key.has(register::NORMAL1) {
            key.blend = Blend::None;
        }
        key.normalize = key.has(register::NORMAL) && self.on(rs::NORMALIZENORMALS);
        key.local = (shines || mirrored) && self.on(rs::LOCALVIEWER);
    }
}

// -------------------------------------------------------------- pixels ----

/// Which of its arguments an operation looks at.
pub fn looks(op: u8) -> [bool; 3] {
    match op {
        0 | top::DISABLE | top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE => [false; 3],
        top::SELECTARG1 | top::PREMODULATE => [false, true, false],
        top::SELECTARG2 => [false, false, true],
        top::MULTIPLYADD | top::LERP => [true; 3],
        _ => [false, true, true],
    }
}

/// An argument by its number, without the bits no argument has.
fn argument(v: u32) -> u8 {
    let (which, how) = (v as u8 & ta::SELECT, v as u8 & (ta::COMPLEMENT | ta::ALPHAREPLICATE));
    // An unknown one is told apart from our own.
    (if which > ta::CONSTANT { ta::SELECT } else { which }) | how
}

fn operation(v: u32) -> u8 {
    v as u8 & 31
}

fn textured(c: &Combine) -> bool {
    c.args.iter().any(|a| a & ta::SELECT == ta::TEXTURE)
}

impl Combine {
    fn new(op: u32, args: [u32; 3]) -> Combine {
        // Its low five bits count; 0 for what is no operation.
        let op = operation(op);
        let op = if (top::SELECTARG1..=top::LERP).contains(&op) { op } else { 0 };
        let looks = looks(op);
        Combine { op, args: core::array::from_fn(|n| if looks[n] { argument(args[n]) } else { 0 }) }
    }

    /// Argument 1 as it is.
    fn first(self) -> Combine {
        Combine { op: top::SELECTARG1, args: [0, self.args[1], 0] }
    }
}

impl FixedPixel {
    /// Whether a stage's texture is read, by itself or by the one before.
    pub(crate) fn reads(&self, n: usize) -> bool {
        let s = &self.stages[n];
        let own = [s.color, s.alpha].iter().any(|c| textured(c) || matches!(c.op, top::BLENDTEXTUREALPHA | top::BLENDTEXTUREALPHAPM | top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE));
        let before = n > 0 && [self.stages[n - 1].color.op, self.stages[n - 1].alpha.op].contains(&top::PREMODULATE);
        own || before
    }
}

impl Device {
    /// `points`: what is drawn are points.
    pub fn fixed_pixel_key(&self, points: bool) -> FixedPixel {
        let mut key = FixedPixel { pixel: self.pixel_key(points), stages: [TextureStage::default(); 8], specular: self.on(rs::SPECULARENABLE) };
        for n in 0..8 {
            let Some(stage) = self.stage(n) else { break };
            key.stages[n] = stage;
        }
        for n in 0..8 {
            if !key.reads(n) {
                key.pixel.shapes &= !(3 << (2 * n));
                key.pixel.projected &= !(1 << n);
                key.pixel.shadow &= !(1 << n);
            }
        }
        key.pixel.shadow &= 255;
        key
    }

    /// A stage, unless the stages end before it.
    fn stage(&self, n: usize) -> Option<TextureStage> {
        let s = &self.stages[n];
        let missing = |n: usize| self.textures.get(n).is_none_or(|t| t.is_none()) || n > 7;
        let mut color = Combine::new(s[tss::COLOROP], [s[tss::COLORARG0], s[tss::COLORARG1], s[tss::COLORARG2]]);
        let mut alpha = Combine::new(s[tss::ALPHAOP], [s[tss::ALPHAARG0], s[tss::ALPHAARG1], s[tss::ALPHAARG2]]);
        // A colour that wants a texture that is not there is the other end.
        if operation(s[tss::COLOROP]) == top::DISABLE || missing(n) && textured(&color) {
            return None;
        }
        let same = Combine { op: top::SELECTARG1, args: [0, ta::CURRENT, 0] };
        let bumps = matches!(color.op, top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE);
        if color.op == 0 {
            color = same;
        }
        // These have no alpha of their own, or make both.
        if (top::MODULATEALPHA_ADDCOLOR..=top::DOTPRODUCT3).contains(&alpha.op) || bumps || color.op == top::DOTPRODUCT3 {
            alpha = Combine::default();
        }
        if missing(n) {
            // It is black, and its alpha 1.
            for a in alpha.args.iter_mut().filter(|a| **a & ta::SELECT == ta::TEXTURE) {
                *a = *a & !ta::SELECT | ta::FULL;
            }
            for c in [&mut color, &mut alpha] {
                match c.op {
                    top::BLENDTEXTUREALPHA | top::BLENDTEXTUREALPHAPM => *c = c.first(),
                    top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE => *c = same,
                    _ => {}
                }
            }
        }
        // The next stage's texture counts if that stage is on.
        let alone = missing(n + 1) || operation(self.stages[n + 1][tss::COLOROP]) == top::DISABLE;
        for c in [&mut color, &mut alpha] {
            if c.op == top::PREMODULATE && alone {
                *c = c.first();
            }
        }
        // Bumps go to the next stage only.
        Some(TextureStage { color, alpha, temp: !bumps && s[tss::RESULTARG] == u32::from(ta::TEMP) })
    }
}
