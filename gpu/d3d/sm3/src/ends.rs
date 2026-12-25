//! What comes after every vertex shader and around every pixel shader,
//! whether it was translated or made from the fixed functions: what Direct3D
//! 10 and later have no state for.

use crate::bind::{Numbers, Texture};
use crate::code::{Code, Four};
use crate::decode::{Semantic, Shape, Usage};
use crate::state::*;
use alloc::vec::Vec;
use core::array::from_fn;
use core::mem::offset_of;
use opos_gputypes::front::slot;
use opos_gputypes::shader::*;
use opos_shader::Builder;

/// Slots of what models 1 and 2 and the fixed functions hand from vertex to
/// pixel; a shader 3.0 has registers of its own, 0 to 11.
pub const COLORS: u8 = 0;
pub const COORDINATES: u8 = 2;
pub const FOG: u8 = 10;
/// Where a point's square begins, left and top, in pixels, and 1 / its size.
pub const SPRITE: u8 = 12;

/// What goes from vertex to pixel in a slot. A slot may have several.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Handed {
    /// None: [`SPRITE`].
    pub semantic: Option<Semantic>,
    pub slot: u8,
    pub mask: u8,
}

pub const fn semantic(usage: Usage, index: u8) -> Semantic {
    Semantic { usage, index }
}

// ------------------------------------------------------------ vertices ----

/// What a vertex shader made.
pub struct Vertex {
    /// In clip space, as Direct3D 9 has it.
    pub position: Four,
    pub size: Option<Value>,
    /// Slot, meaning, components.
    pub varyings: Vec<(u8, Semantic, [Option<Value>; 4])>,
    /// Which side of the user's planes it lies on, where the shader's
    /// position does not say.
    pub distances: Option<[Value; 6]>,
}

impl Vertex {
    pub fn finish(self, b: &mut Builder, state: &Numbers, key: &VertexKey) -> Vec<Handed> {
        let [x, y, z, w] = self.position;
        let half = state.load(b, offset_of!(VertexState, half), 2);
        let (x, y) = (b.mad(half[0], w, x), b.mad(half[1], w, y));
        let position = [x, y, z, w];
        for (c, v) in (0..).zip(position) {
            b.output(slot::POSITION, c, Some(Sys::Position), v);
        }

        let mut handed = Vec::new();
        if key.points {
            let [usual, least, most, _] = state.load(b, offset_of!(VertexState, point), 3);
            let size = b.bin(Bin::Max, self.size.unwrap_or(usual), least);
            let size = b.bin(Bin::Min, size, most);
            b.output(slot::POINT_SIZE, 0, Some(Sys::PointSize), size);
            if key.sprites {
                for (c, v) in (0..).zip(corner(b, state, position, size)) {
                    b.output(SPRITE.into(), c, None, v);
                }
                handed.push(Handed { semantic: None, slot: SPRITE, mask: 7 });
            }
        }
        for (n, plane) in (0..6).filter(|n| key.planes >> n & 1 != 0).enumerate() {
            let d = self.distances.map_or_else(
                || {
                    let plane = state.load(b, offset_of!(VertexState, planes) + 16 * plane, 4);
                    b.dot(&self.position, &plane)
                },
                |d| d[plane],
            );
            b.output(slot::CLIP + n as u32 / 4, n as u32 % 4, Some(Sys::ClipDistance), d);
        }

        for (slot, semantic, values) in self.varyings {
            let mut mask = 0;
            for (c, v) in (0..).zip(values).filter_map(|(c, v)| Some((c, v?))) {
                b.output(slot.into(), c, None, v);
                mask |= 1 << c;
            }
            if mask != 0 {
                handed.push(Handed { semantic: Some(semantic), slot, mask });
            }
        }
        handed
    }
}

/// What [`SPRITE`] has of a point.
fn corner(b: &mut Builder, state: &Numbers, [x, y, _, w]: Four, size: Value) -> [Value; 3] {
    let [left, top, width, height] = state.load(b, offset_of!(VertexState, viewport), 4);
    let away = b.times(size, -0.5);
    let over = b.un(Un::Rcp, w);
    let mut side = |v: Value, by: f32, first: Value, length: Value| {
        let v = b.mul(v, over);
        let v = b.times(v, by);
        let v = b.plus(v, 0.5);
        let v = b.mad(v, length, first);
        b.add(v, away)
    };
    let (x, y) = (side(x, 0.5, left, width), side(y, -0.5, top, height));
    [x, y, b.un(Un::Rcp, size)]
}

// -------------------------------------------------------------- pixels ----

/// The inputs of a pixel shader, and what is done to its first colour.
pub struct Inputs<'a> {
    pub key: &'a PixelKey,
    pub handed: Vec<Handed>,
}

impl Inputs<'_> {
    fn slot(&mut self, b: &mut Builder, slot: u8, semantic: Option<Semantic>, c: usize, kind: Interpolate) -> Value {
        match self.handed.iter_mut().find(|h| h.slot == slot && h.semantic == semantic) {
            Some(h) => h.mask |= 1 << c,
            None => self.handed.push(Handed { semantic, slot, mask: 1 << c }),
        }
        b.input(slot.into(), c as u32, kind)
    }

    pub fn get(&mut self, b: &mut Builder, slot: u8, s: Semantic, c: usize, centroid: bool) -> Value {
        if self.key.sprites && s.usage == Usage::TexCoord {
            return self.sprite(b, c);
        }
        let kind = match s.usage {
            Usage::Color if self.key.flat => Interpolate::Flat,
            _ if centroid => Interpolate::Centroid,
            _ => Interpolate::Smooth,
        };
        self.slot(b, slot, Some(s), c, kind)
    }

    /// A point sprite's texture coordinates run from 0 to 1 over its square.
    fn sprite(&mut self, b: &mut Builder, c: usize) -> Value {
        if c > 1 {
            return b.f32(if c == 3 { 1.0 } else { 0.0 });
        }
        let first = self.slot(b, SPRITE, None, c, Interpolate::Flat);
        let small = self.slot(b, SPRITE, None, 2, Interpolate::Flat);
        let at = b.one(Op::System([SysValue::PositionX, SysValue::PositionY][c]));
        let in_it = b.sub(at, first);
        b.mul(in_it, small)
    }

    /// What is left of a colour once the fog is before it, 0 to 1.
    fn fog(&mut self, b: &mut Builder, state: &Numbers) -> Option<Value> {
        let (mode, w) = match self.key.fog {
            Fog::None => return None,
            Fog::Vertex => {
                let f = self.slot(b, FOG, Some(semantic(Usage::Fog, 0)), 0, Interpolate::Smooth);
                return Some(b.saturate(f));
            }
            Fog::Table { mode, w } => (mode, w),
        };
        let far = b.one(Op::System(if w { SysValue::PositionW } else { SysValue::PositionZ }));
        let of = state.load(b, offset_of!(PixelState, fog), 3);
        Some(fog(b, mode, far, [of[0], of[1], of[2]]))
    }

    /// Fog and the alpha test, for the colour of the first target.
    pub fn last(&mut self, b: &mut Builder, state: &Numbers, color: Four, fogged: bool) -> Four {
        let mut color = color;
        if let Some(f) = fogged.then(|| self.fog(b, state)).flatten() {
            let fog = state.load(b, offset_of!(PixelState, fog_color), 3);
            for c in 0..3 {
                color[c] = b.mix(f, color[c], fog[c]);
            }
        }
        if (1..8).contains(&self.key.alpha) {
            let [least, ..] = state.load(b, offset_of!(PixelState, alpha), 1);
            let on = compare(b, self.key.alpha, color[3], least);
            let off = b.un(Un::Not, on);
            b.op(0, Op::Discard(off));
        }
        color
    }
}

/// How much is left at a distance: `of` are start, end and density.
pub fn fog(b: &mut Builder, mode: FogMode, far: Value, of: [Value; 3]) -> Value {
    let [start, end, density] = of;
    match mode {
        FogMode::Linear => {
            let (left, all) = (b.sub(end, far), b.sub(end, start));
            let over = b.un(Un::Rcp, all);
            let f = b.mul(left, over);
            b.saturate(f)
        }
        FogMode::Exp | FogMode::Exp2 => {
            let thick = b.mul(far, density);
            let thick = if mode == FogMode::Exp2 { b.mul(thick, thick) } else { thick };
            let thick = b.times(thick, -core::f32::consts::LOG2_E);
            let f = b.un(Un::Exp2, thick);
            b.saturate(f)
        }
    }
}

/// D3DCMP_NEVER to D3DCMP_GREATEREQUAL.
fn compare(b: &mut Builder, how: u8, x: Value, y: Value) -> Value {
    match how {
        1 => b.bool(false),
        2 => b.cmp(Cmp::Lt, x, y),
        3 => b.cmp(Cmp::Eq, x, y),
        4 => b.cmp(Cmp::Le, x, y),
        5 => b.cmp(Cmp::Lt, y, x),
        6 => b.cmp(Cmp::Ne, x, y),
        _ => b.cmp(Cmp::Le, y, x),
    }
}

/// Reads a texture; one of depths compares with the third coordinate.
pub fn sample(b: &mut Builder, from: Texture, shape: Shape, shadow: bool, at: Four, lod: Lod) -> Four {
    let [view, sampler] = [from.view, from.sampler].map(|e| Bound { table: e.word, index: b.i32(e.index as i32), varies: false });
    let compare = shadow.then_some(at[2]);
    let zero = b.zero();
    // A third coordinate that is a constant 0 tells a back end that the texture is flat.
    let z = if shape == Shape::Flat { zero } else { at[2] };
    b.op(4, Op::Sample { view, sampler, at: [at[0], at[1], z, zero], lod, least: None, offset: [0; 3], compare })
}

/// The four components of one value.
pub fn all(v: Value) -> Four {
    from_fn(|_| v)
}
