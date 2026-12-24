//! A picture that shows its own size, for a window that is sized: a border
//! at its edges, lines counted from its corner, and in its middle two walls
//! that stand through each other, which need depth of the same size.

use crate::Scene;
use crate::cubes::whole;
use crate::kit::{self, DEPTH, DepthFor, becomes};
use crate::write::{V, shader};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::*;
use opos_shader::Interpolate::Flat;
use opos_shader::{Bin, Cmp, Conv, Shader, Stage, Sys, SysValue, Type};

/// The border's width, the lines' distance, the width of the bar that moves
/// and how far it goes from picture to picture.
pub const EDGE: u32 = 4;
pub const LINES: u32 = 32;
pub const BAR: u32 = 10;
pub const GOES: u64 = 3;

pub const BORDER: [u8; 3] = [255, 0, 255];
pub const LINE: [u8; 3] = [102, 119, 136];
pub const GROUND: [u8; 3] = [34, 40, 51];
pub const BRIGHT: [u8; 3] = [255, 238, 170];
pub const WALLS: [[u8; 3]; 2] = [[221, 68, 51], [51, 119, 221]];

/// Where the bar begins in picture `n`.
pub fn bar(n: u64, width: u32) -> u32 {
    (n * GOES % u64::from(width)) as u32
}

/// Fills the picture.
fn all() -> Result<Arc<Shader>, Error> {
    shader(Stage::Vertex, |w| {
        let (id, one) = (w.system(SysValue::VertexId), w.i(1));
        let (x, y) = (w.0.bin(Bin::And, id, one), w.0.bin(Bin::ShrU, id, one));
        let [x, y] = [x, y].map(|v| {
            let v = w.real(v);
            w.line(v, 2.0, -1.0)
        });
        let one = w.f(1.0);
        w.give(0, Some(Sys::Position), &[x, y, one, one]);
    })
}

/// The root words are the picture's size and where the bar begins.
fn ground() -> Result<Arc<Shader>, Error> {
    shader(Stage::Pixel, |w| {
        let [x, y] = [SysValue::PositionX, SysValue::PositionY].map(|s| {
            let v = w.system(s);
            w.0.convert(Conv::FloatToInt, Type::I32, v)
        });
        let [width, height, bar] = [0, 1, 2].map(|n| w.0.one(opos_shader::Op::RootWord(n)));
        let or = |w: &mut crate::write::Write, a: V, b: V| w.0.bin(Bin::Or, a, b);
        // (A difference from the bar's start below 0 is a large one unsigned.)
        let (along, side) = (w.sub(x, bar), w.i(BAR as i32));
        let in_bar = w.0.cmp(Cmp::LtU, along, side);
        let mask = w.i(LINES as i32 - 1);
        let (a, b, zero) = (w.0.bin(Bin::And, x, mask), w.0.bin(Bin::And, y, mask), w.i(0));
        let (a, b) = (w.0.cmp(Cmp::Eq, a, zero), w.0.cmp(Cmp::Eq, b, zero));
        let on_line = or(w, a, b);
        let edge = w.i(EDGE as i32);
        let sides = [(x, width), (y, height)].map(|(v, of)| {
            let end = w.sub(of, edge);
            let (low, high) = (w.0.cmp(Cmp::Lt, v, edge), w.0.cmp(Cmp::Le, end, v));
            or(w, low, high)
        });
        let on_edge = or(w, sides[0], sides[1]);
        let color: [V; 3] = core::array::from_fn(|k| {
            let [ground, line, bright, border] = [GROUND, LINE, BRIGHT, BORDER].map(|c| w.f(f32::from(c[k]) / 255.0));
            let v = w.0.select(on_line, line, ground);
            let v = w.0.select(in_bar, bright, v);
            w.0.select(on_edge, border, v)
        });
        let one = w.f(1.0);
        w.give(0, None, &[color[0], color[1], color[2], one]);
    })
}

/// Two walls over the middle half of the picture: one comes nearer from
/// left to right, the other goes away.
fn walls() -> Result<Arc<Shader>, Error> {
    shader(Stage::Vertex, |w| {
        let (id, one) = (w.system(SysValue::VertexId), w.i(1));
        let (u, v) = (w.0.bin(Bin::And, id, one), w.0.bin(Bin::ShrU, id, one));
        let (u, v) = (w.real(u), w.real(v));
        let (x, y) = (w.line(u, 1.0, -0.5), w.line(v, 1.0, -0.5));
        let (goes, comes) = (w.line(u, 0.6, 0.2), w.line(u, -0.6, 0.8));
        let (which, zero) = (w.system(SysValue::InstanceId), w.i(0));
        let first = w.0.cmp(Cmp::Eq, which, zero);
        let z = w.0.select(first, goes, comes);
        let one = w.f(1.0);
        w.give(0, Some(Sys::Position), &[x, y, z, one]);
        let color: [V; 3] = core::array::from_fn(|k| {
            let [a, b] = WALLS.map(|c| w.f(f32::from(c[k]) / 255.0));
            w.0.select(first, a, b)
        });
        w.give(1, None, &color);
    })
}

fn painted() -> Result<Arc<Shader>, Error> {
    shader(Stage::Pixel, |w| {
        let [r, g, b] = w.input(1, Flat);
        let one = w.f(1.0);
        w.give(0, None, &[r, g, b, one]);
    })
}

pub struct Frame {
    device: Device,
    depth: DepthFor,
    ground: Arc<dyn Pipeline>,
    walls: Arc<dyn Pipeline>,
}

impl Frame {
    pub fn new(device: &Device) -> Result<Frame, Error> {
        let mut ground = kit::plain(all()?, ground()?);
        ground.topology = Topology::TriangleStrip;
        ground.depth_format = DEPTH;
        let mut walls = GraphicsDesc { vertex: walls()?, pixel: Some(painted()?), ..ground.clone() };
        walls.depth = kit::depth_test(Some(Compare::Less));
        Ok(Frame { ground: device.graphics(&ground)?, walls: device.graphics(&walls)?, device: device.clone(), depth: DepthFor::default() })
    }
}

impl Scene for Frame {
    fn draw(&mut self, list: &mut List, target: &Texture, n: u64) -> Result<(), Error> {
        let depth = self.depth.of(&self.device, target)?;
        let (width, height) = (target.desc.width, target.desc.height);
        list.targets(&[target], Some(&depth));
        list.push(Command::ClearDepth { target: whole(&depth), depth: Some(1.0), stencil: None, areas: Vec::new() });
        list.root(false, 0, &[width, height, bar(n, width)]);
        for (pipeline, instances) in [(&self.ground, 1), (&self.walls, 2)] {
            list.push(Command::Pipeline(pipeline.clone()));
            list.push(Command::Draw { vertices: 4, instances, first: 0, first_instance: 0 });
        }
        becomes(list, target, Use::Target, Use::Screen);
        Ok(())
    }
}
