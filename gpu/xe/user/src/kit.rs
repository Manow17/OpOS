//! The back end's own shaders: what moves bytes, and what clears and resolves
//! targets. Each is made when it is first asked for, and stays.

use crate::compute::Compute;
use crate::device::Shared;
use crate::graphics::Graphics;
use crate::layout::Tile;
use crate::sync::Lock;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_shader::Builder;

/// Where a move takes elements from or puts them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Shape {
    /// One value all over.
    Value,
    /// Rows, one after another.
    Rows,
    /// Tiles; `cells`: samples that lie beside each other, or 1.
    Tiles { stencil: bool, cells: u8 },
}

impl Shape {
    pub fn of(tile: Tile, cells: u32) -> Shape {
        match tile {
            Tile::Linear => Shape::Rows,
            _ => Shape::Tiles { stencil: tile == Tile::W, cells: cells as u8 },
        }
    }
}

/// The root's words of a move.
pub mod moves {
    /// The views of both sides.
    pub const FROM: u32 = 0;
    pub const TO: u32 = 1;
    /// Elements in a row.
    pub const WIDTH: u32 = 2;
    /// The binary logarithm of an element's bytes.
    pub const BYTES: u32 = 3;
    /// Four words a side ([`super::Shape`]). Rows: the first element, from row
    /// to row, from slice to slice. Tiles: the first element and row, tiles
    /// from row to row of them, rows from slice to slice.
    pub const FROM_AT: u32 = 4;
    pub const TO_AT: u32 = 8;
    /// What is kept of an element's first 32 bits.
    pub const MASK: u32 = 12;
    /// Which sample cells give or take.
    pub const SAMPLE: u32 = 13;
    /// The value where there is no source.
    pub const VALUE: u32 = 14;
}

/// The root's words of clears and resolves.
pub mod fills {
    /// Four numbers in the target's own kind.
    pub const COLOR: u32 = 0;
    pub const DEPTH: u32 = 4;
    /// The view whose samples are resolved.
    pub const VIEW: u32 = 5;
}

/// The elements a thread moves.
pub const TOGETHER: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Fill {
    Color,
    Depth { depth: bool, stencil: bool },
    Resolve { from: u8 },
}

#[derive(Default)]
pub struct Kit {
    moves: Lock<BTreeMap<(Shape, Shape), Arc<Compute>>>,
    /// By what they do, the target's format and its samples.
    fills: Lock<BTreeMap<(Fill, u16, u8), Arc<Graphics>>>,
}

impl Kit {
    pub fn moving(&self, shared: &Shared, from: Shape, to: Shape) -> Result<Arc<Compute>, Error> {
        let mut made = self.moves.lock();
        if let Some(p) = made.get(&(from, to)) {
            return Ok(p.clone());
        }
        let p = Arc::new(Compute::new(shared, &Arc::new(moving(from, to)?))?);
        made.insert((from, to), p.clone());
        Ok(p)
    }

    pub fn filling(&self, shared: &Shared, fill: Fill, format: Format, samples: u32) -> Result<Arc<Graphics>, Error> {
        let key = (fill, format as u16, samples as u8);
        let mut made = self.fills.lock();
        if let Some(p) = made.get(&key) {
            return Ok(p.clone());
        }
        let p = Arc::new(Graphics::new(shared, &filling(fill, format, samples)?, false)?);
        made.insert(key, p.clone());
        Ok(p)
    }
}

/// Short names for whole numbers.
struct Whole<'a>(&'a mut Builder);

impl Whole<'_> {
    fn is(&mut self, n: u32) -> Value {
        self.0.i32(n as i32)
    }

    fn word(&mut self, n: u32) -> Value {
        self.0.one(Op::RootWord(n))
    }

    fn add(&mut self, a: Value, b: Value) -> Value {
        self.0.bin(Bin::Add, a, b)
    }

    fn mul(&mut self, a: Value, b: Value) -> Value {
        self.0.bin(Bin::Mul, a, b)
    }

    fn or(&mut self, a: Value, b: Value) -> Value {
        self.0.bin(Bin::Or, a, b)
    }

    /// `count` bits of `a` from bit `from` on, put to bit `to`.
    fn bits(&mut self, a: Value, from: u32, count: u32, to: u32) -> Value {
        let mask = self.is(((1 << count) - 1) << from);
        let a = self.0.bin(Bin::And, a, mask);
        let by = self.is(from.abs_diff(to));
        self.0.bin(if to >= from { Bin::Shl } else { Bin::ShrU }, a, by)
    }

    fn view(&mut self, table: u32) -> Bound {
        Bound { table, index: self.is(0), varies: false }
    }

    /// Which element of a side's view a thread's lane stands for.
    fn element(&mut self, shape: Shape, at: u32, [x, y, z]: [Value; 3]) -> Value {
        let [first, second, row, slice] = [0, 1, 2, 3].map(|n| self.word(at + n));
        let Shape::Tiles { stencil, cells } = shape else {
            // `second`: elements from row to row, `row`: from slice to slice.
            let (y, z) = (self.mul(y, second), self.mul(z, row));
            let (at, x) = (self.add(y, z), self.add(first, x));
            return self.add(at, x);
        };
        let bytes = self.word(moves::BYTES);
        let (x, y) = if cells > 1 { self.sample(cells, x, y) } else { (x, y) };
        let x = self.add(first, x);
        let u = self.0.bin(Bin::Shl, x, bytes);
        let z = self.mul(z, slice);
        let (y, z) = (self.add(second, y), z);
        let v = self.add(y, z);
        // (first bit, how many, where to) of the byte and of the row.
        type Parts<'a> = &'a [(u32, u32, u32)];
        let ([across, down], of_u, of_v): ([u32; 2], Parts, Parts) =
            if stencil { (Tile::W.sides(), &[(0, 1, 0), (1, 1, 2), (2, 1, 4), (3, 3, 9)], &[(0, 1, 1), (1, 1, 3), (2, 4, 5)]) } else { (Tile::Y.sides(), &[(0, 4, 0), (4, 3, 9)], &[(0, 5, 4)]) };
        let mut inside = self.is(0);
        for (a, parts) in [(u, of_u), (v, of_v)] {
            for &(from, count, to) in parts {
                let part = self.bits(a, from, count, to);
                inside = self.or(inside, part);
            }
        }
        let (across, down) = (self.is(across), self.is(down));
        let (tile, above) = (self.0.bin(Bin::ShrU, u, across), self.0.bin(Bin::ShrU, v, down));
        let above = self.mul(above, row);
        let tile = self.add(tile, above);
        // In elements at once: bytes may be more than 32 bits hold.
        let twelve = self.is(12);
        let big = self.0.bin(Bin::Sub, twelve, bytes);
        let (tile, inside) = (self.0.bin(Bin::Shl, tile, big), self.0.bin(Bin::ShrU, inside, bytes));
        self.or(tile, inside)
    }

    /// Where a sample of a pixel lies among the cells (`Plane::sample`).
    fn sample(&mut self, cells: u8, x: Value, y: Value) -> (Value, Value) {
        let s = self.word(moves::SAMPLE);
        let (low, rest) = (self.bits(x, 0, 1, 0), self.bits(x, 1, 30, 1));
        let one = self.is(if cells == 8 { 2 } else { 1 });
        let rest = self.0.bin(Bin::Shl, rest, one);
        let odd = self.bits(s, 0, 1, 1);
        let wide = self.or(low, rest);
        let mut wide = self.or(wide, odd);
        if cells == 8 {
            let far = self.bits(s, 2, 1, 2);
            wide = self.or(wide, far);
        }
        if cells == 2 {
            return (wide, y);
        }
        let (low, rest, second) = (self.bits(y, 0, 1, 0), self.bits(y, 1, 30, 2), self.bits(s, 1, 1, 1));
        let high = self.or(low, rest);
        (wide, self.or(high, second))
    }
}

fn moving(from: Shape, to: Shape) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Compute);
    b.group([TOGETHER, 1, 1], 0);
    let mut w = Whole(&mut b);
    let [group, inside, y, z] = [SysValue::GroupX, SysValue::LocalX, SysValue::GroupY, SysValue::GroupZ].map(|v| w.0.one(Op::System(v)));
    let together = w.is(TOGETHER);
    let group = w.mul(group, together);
    let x = w.add(group, inside);
    let width = w.word(moves::WIDTH);
    let some = w.0.cmp(Cmp::LtU, x, width);
    b.when(
        some,
        &mut |b| {
            let mut w = Whole(b);
            let none = w.is(0);
            let mut values = if from == Shape::Value {
                [w.word(moves::VALUE); 4]
            } else {
                let at = w.element(from, moves::FROM_AT, [x, y, z]);
                let view = w.view(moves::FROM);
                w.0.op_as(Type::I32, 4, Op::Fetch { view, at: [at, none, none, none], lod: none, sample: none })
            };
            let mask = w.word(moves::MASK);
            values[0] = w.0.bin(Bin::And, values[0], mask);
            let at = w.element(to, moves::TO_AT, [x, y, z]);
            let view = w.view(moves::TO);
            w.0.op(0, Op::Write { view, at: [at, none, none, none], values });
        },
        None,
    );
    b.finish()
}

/// A triangle over all of a target's layers, one an instance.
fn covering() -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Vertex);
    let mut w = Whole(&mut b);
    let vertex = w.0.one(Op::System(SysValue::VertexId));
    // (-1, 1), (3, 1), (-1, -3).
    let corner = |w: &mut Whole, bit: u32, far: f32| {
        let on = w.bits(vertex, bit, 1, 0);
        let on = w.0.convert(Conv::UintToFloat, Type::F32, on);
        let (far, near) = (w.0.f32(far), w.0.f32(-far.signum()));
        w.0.tri(Tri::Mad, on, far, near)
    };
    let x = corner(&mut w, 0, 4.0);
    let y = corner(&mut w, 1, -4.0);
    let z = w.word(fills::DEPTH);
    let layer = w.0.one(Op::System(SysValue::InstanceId));
    let z = b.convert(Conv::Bits, Type::F32, z);
    let one = b.f32(1.0);
    for (n, v) in [x, y, z, one].into_iter().enumerate() {
        b.output(0, n as u32, Some(Sys::Position), v);
    }
    b.output(1, 0, Some(Sys::Layer), layer);
    b.finish()
}

fn coloring() -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Pixel);
    for n in 0..4 {
        let v = b.one(Op::RootWord(fills::COLOR + n));
        b.output(0, n, None, v);
    }
    b.finish()
}

/// The mean of a pixel's samples.
fn resolving(samples: u8) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Pixel);
    let [x, y] = [SysValue::PositionX, SysValue::PositionY].map(|v| {
        let at = b.one(Op::System(v));
        b.convert(Conv::FloatToInt, Type::I32, at)
    });
    let none = b.i32(0);
    let mut sum = [b.f32(0.0); 4];
    for n in 0..samples {
        let view = Whole(&mut b).view(fills::VIEW);
        let sample = b.i32(n.into());
        let texel = b.op(4, Op::Fetch { view, at: [x, y, none, none], lod: none, sample });
        sum = core::array::from_fn(|k| b.bin(Bin::Add, sum[k], texel[k]));
    }
    let part = b.f32(1.0 / f32::from(samples));
    for (k, v) in sum.into_iter().enumerate() {
        let v = b.bin(Bin::Mul, v, part);
        b.output(0, k as u32, None, v);
    }
    b.finish()
}

fn filling(fill: Fill, format: Format, samples: u32) -> Result<GraphicsDesc, Error> {
    let pixel = match fill {
        Fill::Color => Some(Arc::new(coloring()?)),
        Fill::Depth { .. } => None,
        Fill::Resolve { from } => Some(Arc::new(resolving(from)?)),
    };
    let (depth, stencil) = if let Fill::Depth { depth, stencil } = fill { (depth, stencil) } else { (false, false) };
    let set = StencilFace { fail: StencilOp::Replace, depth_fail: StencilOp::Replace, pass: StencilOp::Replace, test: Compare::Always };
    let targets: Vec<Target> = if pixel.is_some() { vec![Target { format, blend: None, logic: None, mask: 15 }] } else { Vec::new() };
    Ok(GraphicsDesc {
        vertex: Arc::new(covering()?),
        depth_format: if targets.is_empty() { format } else { Format::Unknown },
        middle: None,
        pixel,
        elements: Vec::new(),
        topology: Topology::Triangles,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: false },
        depth: Depth { test: depth.then_some(Compare::Always), write: depth, stencil, read_mask: 255, write_mask: 255, front: set, back: set },
        targets,
        alpha_to_coverage: false,
        samples,
        sample_mask: u32::MAX,
    })
}
