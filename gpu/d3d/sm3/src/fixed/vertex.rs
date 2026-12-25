//! A vertex blended, moved, and given its coordinates, its fog and its size.
//! What the elements lack is as Windows has it.

use super::*;
use crate::Linked;
use crate::bind::{self, Numbers};
use crate::code::{Code, Four};
use crate::ends::{COLORS, COORDINATES, FOG, Vertex};
use crate::state::VertexState;
use crate::translate::fetched;
use core::array::from_fn;
use core::mem::offset_of;
use opos_gputypes::front::{Places, Refused};
use opos_gputypes::shader::{Bin, Cmp, Conv, Stage, Type, Un, Value};
use opos_shader::Builder;

/// Writes the vertex shader that does what this state says. It reads a
/// [`FixedState`] at b1.
pub fn fixed_vertex(key: &FixedVertex, places: &Places) -> Result<Linked, Refused> {
    let mut b = Builder::new(Stage::Vertex);
    let m = Maker { key, state: bind::numbers(places, bind::STATE)? };
    let made = if key.ready { m.ready(&mut b) } else { m.moved(&mut b) };
    let handed = made.finish(&mut b, &m.state, &key.vertex);
    Linked::new(b, &handed)
}

pub struct Maker<'a> {
    pub key: &'a FixedVertex,
    pub state: Numbers,
}

/// Which world matrix: the number of one, or where it lies.
enum Which {
    Number(usize),
    At(Value),
}

/// A vector times a matrix, by the matrix's rows.
fn through(b: &mut Builder, v: &[Value], rows: &[Four]) -> Four {
    from_fn(|c| {
        let mut sum = b.mul(v[0], rows[0][c]);
        for (v, row) in v.iter().zip(rows).skip(1) {
            sum = b.mad(*v, row[c], sum);
        }
        sum
    })
}

pub fn length(b: &mut Builder, v: &[Value; 3]) -> Value {
    let square = b.dot(v, v);
    b.un(Un::Sqrt, square)
}

/// a and b, `t` of b.
fn between(b: &mut Builder, t: Value, from: Value, to: Value) -> Value {
    let rest = b.rest(t);
    let v = b.mul(rest, from);
    b.mad(t, to, v)
}

impl Maker<'_> {
    pub fn read(&self, b: &mut Builder, register: u16, c: usize) -> Value {
        fetched(b, register.into(), c as u32, self.key.fetch(register))
    }

    fn matrix(&self, b: &mut Builder, byte: usize) -> [Four; 4] {
        from_fn(|r| self.state.load(b, byte + 16 * r, 4))
    }

    /// Colours the vertices bring, held to 0 and 1: white, and black, where
    /// they do not.
    fn brought(&self, b: &mut Builder, register: u16) -> Four {
        if self.key.has(register) {
            return from_fn(|c| {
                let v = self.read(b, register, c);
                b.saturate(v)
            });
        }
        let first = register == register::DIFFUSE;
        // The alpha of the second is 1 too, but for vertices in pixels.
        [first, first, first, first || !self.key.ready].map(|on| b.f32(if on { 1.0 } else { 0.0 }))
    }

    /// What the second colour's alpha leaves of a colour; it is all fog without.
    fn alpha_fog(&self, b: &mut Builder) -> Value {
        if self.key.has(register::SPECULAR) { self.read(b, register::SPECULAR, 3) } else { b.zero() }
    }

    fn finished(&self, b: &mut Builder, position: Four, colors: [Four; 2], coordinates: [Option<Four>; 8], fog: Option<Value>) -> Vertex {
        let mut varyings = Vec::new();
        for (n, color) in (0..).zip(colors) {
            varyings.push((COLORS + n, semantic(Usage::Color, n), color.map(Some)));
        }
        for (n, at) in (0..).zip(coordinates).filter_map(|(n, at)| Some((n, at?))) {
            varyings.push((COORDINATES + n, semantic(Usage::TexCoord, n), at.map(Some)));
        }
        if let Some(f) = fog {
            varyings.push((FOG, semantic(Usage::Fog, 0), [Some(f), None, None, None]));
        }
        let size = self.key.has(register::SIZE).then(|| self.read(b, register::SIZE, 0));
        Vertex { position, size, varyings, distances: None }
    }

    // ------------------------------------------------ already in pixels ----

    fn ready(&self, b: &mut Builder) -> Vertex {
        let [x, y, z, over]: Four = from_fn(|c| self.read(b, register::POSITION, c));
        let (zero, one) = (b.zero(), b.f32(1.0));
        let none = b.cmp(Cmp::Eq, over, zero);
        let w = b.un(Un::Rcp, over);
        let w = b.un(Un::Abs, w);
        let w = b.select(none, one, w);
        let [left, top, width, height] = self.state.load(b, offset_of!(VertexState, viewport), 4);
        let mut side = |v: Value, first: Value, size: Value, by: f32| {
            let v = b.sub(v, first);
            let v = b.bin(Bin::Div, v, size);
            let v = b.times(v, 2.0 * by);
            let v = b.plus(v, -by);
            b.mul(v, w)
        };
        let (x, y) = (side(x, left, width, 1.0), side(y, top, height, -1.0));
        // No plane of depth cuts them.
        let z = b.saturate(z);
        let position = [x, y, b.mul(z, w), w];

        let colors = [register::DIFFUSE, register::SPECULAR].map(|r| self.brought(b, r));
        let coordinates = self.key.coordinates.map(|c| match c.from {
            Origin::Set { set, size } if size > 0 => {
                let mut at: Four = from_fn(|n| if n < usize::from(size) { self.read(b, register::TEXCOORD + u16::from(set), n) } else { b.f32(if n == 3 { 1.0 } else { 0.0 }) });
                if c.projected {
                    at[3] = at[usize::from(size - 1)];
                }
                Some(at)
            }
            _ => None,
        });
        let fog = (self.key.fog != VertexFog::None).then(|| self.alpha_fog(b));
        self.finished(b, position, colors, coordinates, fog)
    }

    // ------------------------------------------------------ in the world ----

    fn moved(&self, b: &mut Builder) -> Vertex {
        let (place, normal) = self.placed(b);
        let projection = self.matrix(b, offset_of!(FixedState, projection));
        let position = through(b, &place, &projection);
        let at = [place[0], place[1], place[2]];

        let colors = match &self.key.lighting {
            Some(l) => {
                let (diffuse, specular) = self.lit(b, l, at, normal);
                [diffuse, specular.unwrap_or_else(|| self.brought(b, register::SPECULAR))]
            }
            None => [register::DIFFUSE, register::SPECULAR].map(|r| self.brought(b, r)),
        };
        let coordinates = from_fn(|n| self.coordinate(b, n, at, normal));
        let fog = self.fog(b, at);
        let mut made = self.finished(b, position, colors, coordinates, fog);
        if self.key.scaled {
            made.size = Some(self.scaled(b, made.size, at));
        }
        if self.key.vertex.planes != 0 {
            made.distances = Some(from_fn(|n| {
                if self.key.vertex.planes >> n & 1 == 0 {
                    return b.zero();
                }
                let plane = self.state.load(b, offset_of!(VertexState, planes) + 16 * n, 4);
                b.dot(&place, &plane)
            }));
        }
        made
    }

    /// The rows of a world matrix times the view from byte `first` of its [`Joint`].
    fn joint<const N: usize>(&self, b: &mut Builder, which: &Which, first: usize) -> [Four; N] {
        let first = offset_of!(FixedState, joints) + first;
        from_fn(|r| match which {
            Which::Number(n) => self.state.load(b, first + n * size_of::<Joint>() + 16 * r, 4),
            Which::At(byte) => from_fn(|c| {
                let more = b.i32((first + 16 * r + 4 * c) as i32);
                let at = b.bin(Bin::Add, *byte, more);
                self.state.at(b, at, size_of::<FixedState>() as u32)
            }),
        })
    }

    /// The vertex's place and its normal, in view space.
    fn placed(&self, b: &mut Builder) -> (Four, [Value; 3]) {
        let key = self.key;
        let one = b.f32(1.0);
        let mut place: [Value; 3] = from_fn(|c| self.read(b, register::POSITION, c));
        let mut normal = key.has(register::NORMAL).then(|| from_fn(|c| self.read(b, register::NORMAL, c)));
        if key.blend == Blend::Tween {
            let [t, ..] = self.state.load(b, offset_of!(FixedState, tween), 1);
            let second = |b: &mut Builder, register: u16, first: [Value; 3]| {
                if !key.has(register) {
                    return first;
                }
                from_fn(|c| {
                    let to = self.read(b, register, c);
                    between(b, t, first[c], to)
                })
            };
            place = second(b, register::POSITION1, place);
            normal = normal.map(|n| second(b, register::NORMAL1, n));
        }
        let place = [place[0], place[1], place[2], one];

        let (count, indexed) = match key.blend {
            Blend::Plain(n) => (usize::from(n.min(3)), false),
            Blend::Indexed(n) => (usize::from(n.min(3)), true),
            _ => (0, false),
        };
        let mut left = one;
        let mut sum: Option<(Four, Option<Four>)> = None;
        for n in 0..=count {
            // The last weight is what the others leave.
            let weight = match n {
                _ if n == count => left,
                // 0 where the vertices have fewer.
                _ => self.read(b, register::WEIGHTS, n),
            };
            left = b.sub(left, weight);
            let which = if indexed { Which::At(self.index(b, n)) } else { Which::Number(n) };
            let rows: [Four; 4] = self.joint(b, &which, offset_of!(Joint, place));
            let here = through(b, &place, &rows);
            let turned = normal.map(|v| {
                let rows: [Four; 3] = self.joint(b, &which, offset_of!(Joint, normal));
                through(b, &v, &rows)
            });
            if count == 0 {
                sum = Some((here, turned));
                break;
            }
            let mut add = |now: Option<Four>, v: Four| -> Four {
                from_fn(|c| {
                    let v = b.mul(v[c], weight);
                    now.map_or(v, |now| b.add(now[c], v))
                })
            };
            let here = add(sum.map(|s| s.0), here);
            let turned = turned.map(|t| add(sum.and_then(|s| s.1), t));
            sum = Some((here, turned));
        }
        let zero = b.zero();
        let (place, normal) = sum.unwrap_or(([zero; 4], None));
        let normal = normal.map_or([zero; 3], |n| [n[0], n[1], n[2]]);
        (place, if key.normalize { b.unit(normal) } else { normal })
    }

    /// The byte where the matrix of the vertex's index `n` begins, from the
    /// first. A colour's components are 0 to 1 here, as on Windows.
    fn index(&self, b: &mut Builder, n: usize) -> Value {
        let v = self.read(b, register::INDICES, n);
        let v = b.convert(Conv::FloatToInt, Type::I32, v);
        let (most, size) = (b.i32(255), b.i32(size_of::<Joint>() as i32));
        let v = b.bin(Bin::MinU, v, most);
        b.bin(Bin::Mul, v, size)
    }

    /// Where the viewer sees `at`, thrown back by the surface.
    fn reflection(&self, b: &mut Builder, at: [Value; 3], normal: [Value; 3]) -> [Value; 3] {
        let eye = if self.key.local { b.unit(at) } else { [b.zero(), b.zero(), b.f32(1.0)] };
        let along = b.dot(&eye, &normal);
        let twice = b.times(along, -2.0);
        from_fn(|c| b.mad(twice, normal[c], eye[c]))
    }

    fn coordinate(&self, b: &mut Builder, stage: usize, at: [Value; 3], normal: [Value; 3]) -> Option<Four> {
        let c = self.key.coordinates[stage];
        let (zero, one) = (b.zero(), b.f32(1.0));
        // How many components there are, and what a matrix finds after them.
        let (v, size) = match c.from {
            Origin::Nothing => return None,
            // Windows takes it to be as long as in the vertices before; one
            // component is what it begins with.
            Origin::Set { size: 0, .. } => ([zero, one, zero, zero], 1),
            Origin::Set { set, size } => {
                let size = usize::from(size.min(4));
                let v = from_fn(|n| match n {
                    _ if n < size => self.read(b, register::TEXCOORD + u16::from(set), n),
                    _ if n == size => one,
                    _ => zero,
                });
                (v, size)
            }
            Origin::Normal => ([normal[0], normal[1], normal[2], one], 3),
            Origin::Position => ([at[0], at[1], at[2], one], 3),
            Origin::Reflection => {
                let r = self.reflection(b, at, normal);
                ([r[0], r[1], r[2], one], 3)
            }
            Origin::Sphere => {
                let r = self.reflection(b, at, normal);
                let ahead = b.plus(r[2], -1.0);
                let r = [r[0], r[1], ahead];
                let square = b.dot(&r, &r);
                let over = b.un(Un::Rsqrt, square);
                let half = b.times(over, 0.5);
                let [u, v] = [r[0], r[1]].map(|v| {
                    let v = b.mul(v, half);
                    b.plus(v, 0.5)
                });
                ([u, v, one, zero], 2)
            }
        };
        let (v, size) = match c.count {
            0 => (v, size),
            n => {
                let rows = self.matrix(b, offset_of!(FixedState, textures) + size_of::<Matrix>() * stage);
                (through(b, &v, &rows), usize::from(n.min(4)))
            }
        };
        let mut made: Four = from_fn(|n| if n < size { v[n] } else { zero });
        if c.projected {
            made[3] = v[size - 1];
        }
        Some(made)
    }

    fn fog(&self, b: &mut Builder, at: [Value; 3]) -> Option<Value> {
        let (mode, range) = match self.key.fog {
            VertexFog::None => return None,
            VertexFog::Alpha => return Some(self.alpha_fog(b)),
            VertexFog::Depth { mode, range } => (mode, range),
        };
        let far = if range { length(b, &at) } else { b.un(Un::Abs, at[2]) };
        let [end, over, density, _] = self.state.load(b, offset_of!(FixedState, fog), 3);
        Some(match mode {
            // Held to 0 and 1 in the pixel, not here.
            FogMode::Linear => {
                let left = b.sub(end, far);
                b.mul(left, over)
            }
            _ => crate::ends::fog(b, mode, far, [end, end, density]),
        })
    }

    /// A point's size by its distance.
    fn scaled(&self, b: &mut Builder, size: Option<Value>, at: [Value; 3]) -> Value {
        let size = size.unwrap_or_else(|| self.state.load(b, offset_of!(VertexState, point), 1)[0]);
        let height = self.state.load(b, offset_of!(VertexState, viewport) + 12, 1)[0];
        let by = self.state.load(b, offset_of!(FixedState, scale), 3);
        let far = length(b, &at);
        let v = b.mad(by[2], far, by[1]);
        let v = b.mad(v, far, by[0]);
        let over = b.un(Un::Rsqrt, v);
        let size = b.mul(size, height);
        b.mul(size, over)
    }
}
