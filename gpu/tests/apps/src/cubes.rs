//! A thousand cubes that bob and turn over a floor in the light of one sun:
//! textures with mips, a light that shines, and shadows.
//!
//! A picture is drawn in two passes: the cubes as the sun sees them into a
//! map of depths, then the floor and the cubes as the eye does, where each
//! pixel asks the map whether something stands before the sun.

use crate::Scene;
use crate::kit::{self, DEPTH, DepthFor, SCREEN, becomes, bits};
use crate::maths::*;
use crate::write::{V, Write, shader};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gpu::*;
use opos_shader::Interpolate::{Flat, Smooth};
use opos_shader::{Lod, Op, Shader, Stage, Sys, SysValue, Un};

/// How the cubes stand.
pub const FIELD: [u32; 2] = [40, 25];
pub const COUNT: u32 = FIELD[0] * FIELD[1];
const APART: f32 = 1.25;
/// Half a cube's side.
pub const HALF: f32 = 0.45;
/// Half the floor's side.
pub const FLOOR: f32 = 32.0;
/// How often the floor's texture is repeated in one unit.
pub const FLOOR_TILES: f32 = 0.4;

pub const SKY: [f32; 4] = [0.53, 0.68, 0.84, 1.0];
/// Towards the sun.
pub fn sun() -> V3 {
    unit([0.45, 0.8, -0.35])
}
/// What is lit without it, on a side and on top of that upwards.
pub const AMBIENT: [f32; 2] = [0.26, 0.1];
pub const SUNLIGHT: f32 = 0.72;
/// The light a cube throws back like a mirror; its power is 32.
pub const SHINE: f32 = 0.35;

/// The texture: a layer for the floor, then three for cubes.
pub const TEXELS: u32 = 64;
pub const LAYERS: u32 = 4;
pub const MIPS: u32 = 7;

/// The map of depths, and the box around the field that it shows.
pub const MAP: u32 = 1024;
pub const MAP_SIDE: f32 = 27.0;
const MAP_DEPTH: f32 = 90.0;
/// How much nearer to the sun a pixel is taken to be, so that no face
/// shadows itself.
const NEARER: f32 = 0.0008;

/// Where the root words are.
mod root {
    pub const VIEWS: u32 = 0;
    pub const SAMPLERS: u32 = 1;
    /// How far the cubes have moved.
    pub const TIME: u32 = 2;
    /// Rows: the eye's four, then the sun's three.
    pub const EYE: u32 = 4;
    pub const SUN: u32 = 20;
    pub const LIGHT: u32 = 32;
    pub const PLACE: u32 = 36;
    pub const WORDS: usize = 40;
}

/// How things stand in picture `n`.
pub struct Moment {
    pub time: f32,
    pub eye: V3,
    pub ahead: V3,
}

/// Half the height seen at distance 1.
pub const SLOPE: f32 = 0.42;

impl Moment {
    pub fn of(n: u64) -> Moment {
        // (Whole turns of both, so that the numbers stay small.)
        let time = (n % 6283) as f32 * 0.05;
        let around = 0.6 + (n % 6283) as f32 * 0.004;
        let eye = [31.0 * cos(around), 19.0, 31.0 * sin(around)];
        Moment { time, eye, ahead: sub([0.0, -1.5, 0.0], eye) }
    }

    fn words(&self, target: &Texture) -> [u32; root::WORDS] {
        let aspect = target.desc.width as f32 / target.desc.height as f32;
        let eye = times(&perspective(SLOPE, aspect, 1.0, 120.0), &view(self.eye, self.ahead));
        let sun = sun();
        let from = scaled(sun, MAP_DEPTH / 2.0);
        let map = times(&parallel(MAP_SIDE, MAP_DEPTH), &view(from, scaled(sun, -1.0)));
        let mut words = [0; root::WORDS];
        let mut put = |at: u32, v: &[f32]| words[at as usize..][..v.len()].copy_from_slice(&bits(v));
        put(root::TIME, &[self.time]);
        put(root::EYE, eye.as_flattened());
        put(root::SUN, map[..3].as_flattened());
        put(root::LIGHT, &sun);
        put(root::PLACE, &self.eye);
        words
    }
}

/// A cube: where it stands, how far ahead in its motion it is, its layer of
/// the texture.
#[derive(Clone, Copy)]
pub struct Cube {
    pub x: f32,
    pub z: f32,
    pub phase: f32,
    pub layer: f32,
}

pub fn cube(i: u32) -> Cube {
    let (column, row) = (i % FIELD[0], i / FIELD[0]);
    let place = |n: u32, of: u32| (n as f32 - (of - 1) as f32 / 2.0) * APART;
    Cube { x: place(column, FIELD[0]), z: place(row, FIELD[1]), phase: column as f32 * 0.37 + row as f32 * 0.61, layer: (1 + (column * 7 + row * 5) % 3) as f32 }
}

/// How high its middle is, and how far it is turned, times half a cube's
/// time: the shader says the same.
pub fn motion(c: &Cube, time: f32) -> (f32, f32) {
    (1.5 + 0.8 * sin(time + c.phase), time * 0.5 + c.phase)
}

/// A corner of a cube of side 2: its place, its face's direction, its u and v.
type Corner = [f32; 8];

fn corners() -> Vec<Corner> {
    let mut all = Vec::new();
    for face in 0..6 {
        let (axis, side) = (face / 2, if face % 2 == 0 { 1.0 } else { -1.0 });
        for corner in 0..4 {
            let (u, v) = ((corner & 1) as f32, (corner >> 1) as f32);
            let (mut at, mut out) = ([0.0; 3], [0.0; 3]);
            at[axis] = side;
            out[axis] = side;
            at[(axis + 1) % 3] = u * 2.0 - 1.0;
            at[(axis + 2) % 3] = v * 2.0 - 1.0;
            all.push([at[0], at[1], at[2], out[0], out[1], out[2], u, v]);
        }
    }
    all
}

/// Two triangles a face, all seen from outside turning the same way.
fn indices() -> Vec<u16> {
    let turn = |face: u16| if face.is_multiple_of(2) { [0, 1, 2, 2, 1, 3] } else { [0, 2, 1, 1, 2, 3] };
    (0..6).flat_map(|face| turn(face).map(|k| face * 4 + k)).collect()
}

/// A texel of the texture's first mip, 0 to 255.
fn texel(layer: u32, x: u32, y: u32) -> [u8; 4] {
    let grain = ((x * 37 + y * 91 + layer * 13) ^ (x * y)) % 23;
    let edge = x.min(y).min(TEXELS - 1 - x).min(TEXELS - 1 - y) < 5;
    let color: [u32; 3] = match layer {
        0 if (x < TEXELS / 2) == (y < TEXELS / 2) => [150, 152, 150],
        0 => [112, 118, 122],
        1 if edge => [120, 74, 40],
        1 => [188, 134, 80],
        2 if edge => [48, 70, 110],
        2 => [92, 136, 190],
        _ if edge || x.abs_diff(y) < 5 => [128, 46, 44],
        _ => [208, 104, 84],
    };
    let [r, g, b] = color.map(|c| (c + grain) as u8);
    [r, g, b, 255]
}

/// A layer's mips, each the mean of four texels of the one before.
pub fn mips(layer: u32) -> Vec<Vec<[u8; 4]>> {
    let mut all = vec![(0..TEXELS * TEXELS).map(|i| texel(layer, i % TEXELS, i / TEXELS)).collect::<Vec<_>>()];
    for mip in 1..MIPS {
        let (side, before) = ((TEXELS >> mip) as usize, &all[mip as usize - 1]);
        let mean = |i: usize| {
            let (x, y) = (i % side * 2, i / side * 2);
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| before[(y + dy) * side * 2 + x + dx]);
            core::array::from_fn(|k| (four.iter().map(|t| u32::from(t[k])).sum::<u32>().div_ceil(4)) as u8)
        };
        let next = (0..side * side).map(mean).collect();
        all.push(next);
    }
    all
}

// ------------------------------------------------------------- shaders ----

/// What a pixel is told: its place, its face's direction, u, v and the
/// texture's layer.
struct Told {
    at: [V; 3],
    out: [V; 3],
    texture: [V; 3],
}

/// A corner of cube InstanceId.
fn turned(w: &mut Write) -> Told {
    let ([x, y, z], [nx, ny, nz], [u, v]) = (w.input(0, Flat), w.input(1, Flat), w.input(2, Flat));
    let [cx, cz, phase, layer] = w.input(3, Flat);
    let [time] = w.root(root::TIME);
    let bob = w.add(time, phase);
    let bob = w.0.un(Un::Sin, bob);
    let up = w.line(bob, 0.8, 1.5);
    let half = w.scaled(time, 0.5);
    let angle = w.add(half, phase);
    let (s, c) = (w.0.un(Un::Sin, angle), w.0.un(Un::Cos, angle));
    let turn = |w: &mut Write, x: V, z: V| {
        let (a, b) = (w.mul(x, c), w.mul(z, s));
        let (d, e) = (w.mul(z, c), w.mul(x, s));
        (w.add(a, b), w.sub(d, e))
    };
    let [x, y, z] = [x, y, z].map(|v| w.scaled(v, HALF));
    let ((x, z), (nx, nz)) = (turn(w, x, z), turn(w, nx, nz));
    Told { at: [w.add(x, cx), w.add(y, up), w.add(z, cz)], out: [nx, ny, nz], texture: [u, v, layer] }
}

/// One of the floor's four corners.
fn floor(w: &mut Write) -> Told {
    let id = w.system(SysValue::VertexId);
    let one = w.i(1);
    let (x, z) = (w.0.bin(opos_shader::Bin::And, id, one), w.0.bin(opos_shader::Bin::ShrU, id, one));
    let [x, z] = [x, z].map(|v| {
        let v = w.real(v);
        w.line(v, 2.0 * FLOOR, -FLOOR)
    });
    let (none, up) = (w.f(0.0), w.f(1.0));
    Told { at: [x, none, z], out: [none, up, none], texture: [w.scaled(x, FLOOR_TILES), w.scaled(z, FLOOR_TILES), none] }
}

/// Places a corner for the eye.
fn seen(from: fn(&mut Write) -> Told) -> Result<Arc<Shader>, Error> {
    shader(Stage::Vertex, |w| {
        let t = from(w);
        let place: [V; 4] = w.moved(root::EYE, t.at);
        w.give(0, Some(Sys::Position), &place);
        w.give(1, None, &t.at);
        w.give(2, None, &t.out);
        w.give(3, None, &t.texture);
    })
}

/// Places a cube's corner for the sun.
fn shadowing() -> Result<Arc<Shader>, Error> {
    shader(Stage::Vertex, |w| {
        let t = turned(w);
        let [x, y, z] = w.moved(root::SUN, t.at);
        let one = w.f(1.0);
        w.give(0, Some(Sys::Position), &[x, y, z, one]);
    })
}

fn lit() -> Result<Arc<Shader>, Error> {
    shader(Stage::Pixel, |w| {
        let at: [V; 3] = w.input(1, Smooth);
        let out: [V; 3] = w.input(2, Smooth);
        let [u, v, layer] = w.input(3, Smooth);
        let zero = w.f(0.0);

        let (view, sampler) = (w.bound(root::VIEWS, 0), w.bound(root::SAMPLERS, 0));
        let base = w.0.op(4, Op::Sample { view, sampler, at: [u, v, zero, layer], lod: Lod::Auto, least: None, offset: [0; 3], compare: None });

        // How much of the sun arrives.
        let [x, y, z] = w.moved(root::SUN, at);
        let (x, y, z) = (w.line(x, 0.5, 0.5), w.line(y, -0.5, 0.5), w.line(z, 1.0, -NEARER));
        let (view, sampler) = (w.bound(root::VIEWS, 1), w.bound(root::SAMPLERS, 1));
        let open = w.0.op(4, Op::Sample { view, sampler, at: [x, y, zero, zero], lod: Lod::Exact(zero), least: None, offset: [0; 3], compare: Some(z) })[0];

        let light: [V; 3] = w.root(root::LIGHT);
        let facing = w.dot(&out, &light);
        let facing = w.positive(facing);
        let sunlight = w.mul(facing, open);
        let direct = w.scaled(sunlight, SUNLIGHT);
        let around = w.line(out[1], AMBIENT[1], AMBIENT[0]);
        let light_here = w.add(around, direct);

        // The mirror's way: how near it is to the eye's.
        let eye: [V; 3] = w.root(root::PLACE);
        let to_eye = core::array::from_fn(|k| w.sub(eye[k], at[k]));
        let to_eye = w.unit(to_eye);
        let half = core::array::from_fn(|k| w.add(to_eye[k], light[k]));
        let half = w.unit(half);
        let near = w.dot(&out, &half);
        let mut shine = w.positive(near);
        for _ in 0..5 {
            shine = w.mul(shine, shine);
        }
        // The floor (layer 0) is dull.
        let polished = w.0.un(Un::Saturate, layer);
        let shine = w.mul(shine, polished);
        let shine = w.mul(shine, sunlight);
        let shine = w.scaled(shine, SHINE);

        let one = w.f(1.0);
        let [r, g, b] = [base[0], base[1], base[2]].map(|c| {
            let c = w.mul(c, light_here);
            w.add(c, shine)
        });
        w.give(0, None, &[r, g, b, one]);
    })
}

// --------------------------------------------------------------- scene ----

pub struct Cubes {
    device: Device,
    views: ViewHeap,
    samplers: SamplerHeap,
    corners: Buffer,
    indices: Buffer,
    cubes: Buffer,
    /// What the texture is filled with, until the first picture did it.
    fill: Vec<(Buffer, u32, u32)>,
    texture: Texture,
    map: Texture,
    depth: DepthFor,
    /// The cubes' and the floor's for the eye, the cubes' for the sun.
    pipelines: [Arc<dyn Pipeline>; 3],
}

impl Cubes {
    pub fn new(device: &Device) -> Result<Cubes, Error> {
        let texture = device.texture(&TextureDesc { layers: LAYERS, mips: MIPS, ..kit::flat(Format::Rgba8Unorm, TEXELS, TEXELS, usage::SAMPLED) })?;
        let map = device.texture(&kit::flat(DEPTH, MAP, MAP, usage::DEPTH | usage::SAMPLED))?;
        let (views, samplers) = (device.views(2)?, device.samplers(2)?);
        let view = |texture: &Texture, format| {
            let TextureDesc { dimension, mips, layers, .. } = texture.desc;
            ViewDesc::Texture { texture: texture.clone(), format, dimension, mip: 0, mips, layer: 0, layers, plane: 0, swizzle: [0, 1, 2, 3], write: false }
        };
        views.set(0, &view(&texture, Format::Rgba8Unorm))?;
        views.set(1, &view(&map, Format::R32Float))?;
        samplers.set(0, &kit::SMOOTH)?;
        // Outside the map nothing stands before the sun.
        samplers.set(1, &SamplerDesc { wrap: [Wrap::Border; 3], compare: Some(Compare::LessEqual), border: [1.0; 4], ..kit::SMOOTH })?;

        let mut fill = Vec::new();
        for layer in 0..LAYERS {
            for (mip, texels) in (0..).zip(mips(layer)) {
                let words: Vec<u32> = texels.into_iter().map(u32::from_le_bytes).collect();
                fill.push((kit::buffer(device, &words)?, layer, mip));
            }
        }
        let element = |slot, format, offset, instances, input| Element { slot, format, offset, instances, input };
        let elements = vec![element(0, Format::Rgb32Float, 0, 0, 0), element(0, Format::Rgb32Float, 12, 0, 1), element(0, Format::Rg32Float, 24, 0, 2), element(1, Format::Rgba32Float, 0, 1, 3)];
        let lit = lit()?;
        let mut cubes = kit::plain(seen(turned)?, lit.clone());
        cubes.elements = elements;
        cubes.raster.cull = Cull::Back;
        cubes.depth = kit::depth_test(Some(Compare::Less));
        cubes.depth_format = DEPTH;
        let floor = GraphicsDesc { vertex: seen(floor)?, topology: Topology::TriangleStrip, elements: Vec::new(), raster: Raster { cull: Cull::None, ..cubes.raster }, ..cubes.clone() };
        let shadows = GraphicsDesc { vertex: shadowing()?, pixel: None, targets: Vec::new(), raster: Raster { bias_slope: 1.5, ..cubes.raster }, ..cubes.clone() };
        let index_words: Vec<u32> = indices().chunks(2).map(|i| u32::from(i[0]) | u32::from(i[1]) << 16).collect();
        let instances: Vec<f32> = (0..COUNT).map(cube).flat_map(|c| [c.x, c.z, c.phase, c.layer]).collect();
        Ok(Cubes {
            corners: kit::buffer(device, &bits(corners().as_flattened()))?,
            indices: kit::buffer(device, &index_words)?,
            cubes: kit::buffer(device, &bits(&instances))?,
            pipelines: [device.graphics(&cubes)?, device.graphics(&floor)?, device.graphics(&shadows)?],
            device: device.clone(),
            views,
            samplers,
            fill,
            texture,
            map,
            depth: DepthFor::default(),
        })
    }

    fn fill(&mut self, list: &mut List) {
        for (from, layer, mip) in self.fill.drain(..) {
            let side = TEXELS >> mip;
            let to = Part { texture: self.texture.clone(), mip, layer, plane: 0 };
            list.push(Command::Upload { from, row: side * 4, slice: side * side * 4, to, area: Area { x0: 0, y0: 0, z0: 0, x1: side, y1: side, z1: 1 } });
        }
        becomes(list, &self.texture, Use::CopyTo, Use::Sampled);
    }

    fn draw_cubes(&self, list: &mut List, pipeline: usize) {
        list.push(Command::Pipeline(self.pipelines[pipeline].clone()));
        list.push(Command::DrawIndexed { indices: 36, instances: COUNT, first: 0, base: 0, first_instance: 0 });
    }
}

fn clear_depth(t: &Texture) -> Command {
    Command::ClearDepth { target: whole(t), depth: Some(1.0), stencil: None, areas: Vec::new() }
}

/// A picture's first mip and layer as something to draw into.
pub(crate) fn whole(t: &Texture) -> Attachment {
    Attachment { part: Part { texture: t.clone(), mip: 0, layer: 0, plane: 0 }, format: t.desc.format, layers: 1 }
}

impl Scene for Cubes {
    fn draw(&mut self, list: &mut List, target: &Texture, n: u64) -> Result<(), Error> {
        debug_assert!(target.desc.format == SCREEN);
        if !self.fill.is_empty() {
            self.fill(list);
        }
        let depth = self.depth.of(&self.device, target)?;
        list.push(Command::Heaps { views: self.views.address(), samplers: self.samplers.address() });
        list.root(false, 0, &Moment::of(n).words(target));
        for (slot, b, stride) in [(0, &self.corners, 32), (1, &self.cubes, 16)] {
            list.push(Command::Vertices { slot, address: kit::address(b), size: b.size as u32, stride });
        }
        list.push(Command::Indices { address: kit::address(&self.indices), size: self.indices.size as u32, wide: false });

        list.targets(&[], Some(&self.map));
        list.push(clear_depth(&self.map));
        self.draw_cubes(list, 2);
        becomes(list, &self.map, Use::DepthWrite, Use::Sampled);

        list.targets(&[target], Some(&depth));
        list.push(Command::ClearColor { target: whole(target), color: SKY, areas: Vec::new() });
        list.push(clear_depth(&depth));
        self.draw_cubes(list, 0);
        list.push(Command::Pipeline(self.pipelines[1].clone()));
        list.push(Command::Draw { vertices: 4, instances: 1, first: 0, first_instance: 0 });
        becomes(list, &self.map, Use::Sampled, Use::DepthWrite);
        becomes(list, target, Use::Target, Use::Screen);
        Ok(())
    }
}
