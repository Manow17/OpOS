//! The shaders of blits, written in the form itself. All they are told is in
//! root words.

use opos_gputypes::shader::{Bin, Bound, Cmp, Conv, Lod, Op, Place, Shader, Stage, Sys, SysValue, Tri, Type, Value};
use opos_gputypes::{Error, Format, ResolveHow};
use opos_shader::Builder;

/// Root words. Of a clear: its first and its size where those of a stretch are.
pub mod word {
    pub const VIEW: usize = 0; // its slot in the heap
    pub const SAMPLER: usize = 1; // 0
    pub const SCALE: usize = 2; // x, y: texels of the source for each of the target
    pub const OFFSET: usize = 4; // x, y: then this many more; whole numbers for a resolve
    pub const DEPTH: usize = 6; // where in a volume
    pub const SIZE: usize = 7; // x, y, z of the source
    pub const LEAST: usize = 10; // x, y: no sample is taken before it
    pub const MOST: usize = 12; // x, y: nor behind it
    pub const TABLE: usize = 14; // its slot in the heap
    pub const LAST: usize = 15; // of its entries
    pub const COUNT: usize = 16;

    pub const STEPS: usize = 2; // of a mean: x, y, z, texels of the source for each of the target, 1 or 2
    pub const SLICE: usize = 5; // of the target

    pub const FIRST: usize = 2; // x, y, z
    pub const AREA: usize = 5; // x, y
    pub const VALUE: usize = 7; // four words
}

/// What kind of numbers a format has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Combine {
    Float,
    Uint,
    Sint,
}

pub fn number(format: Format) -> Combine {
    use Format::*;
    match format {
        Rgba32Uint | Rgb32Uint | Rgba16Uint | Rg32Uint | X32G8Uint | Rgb10a2Uint | Rgba8Uint | Rg16Uint | R32Uint | X24G8Uint | Rg8Uint | R16Uint | R8Uint => Combine::Uint,
        Rgba32Sint | Rgb32Sint | Rgba16Sint | Rg32Sint | Rgba8Sint | Rg16Sint | R32Sint | Rg8Sint | R16Sint | R8Sint => Combine::Sint,
        _ => Combine::Float,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// A triangle over the whole viewport.
    Cover,
    /// `palette`: `Table`'s, if there is one.
    Stretch { linear: bool, palette: Option<bool> },
    /// Of two texels a side: 4, or 8 of a volume. Exact, which a sampler's
    /// weights are not where a side is no power of two.
    Mean { volume: bool },
    /// `how`: `ResolveHow`'s number. `channel`: which one goes to all, for depth and stencil. `slot`: of the output.
    Resolve { samples: u8, how: u8, kind: Combine, channel: u8, slot: u8 },
    /// Storage: a texture's texels, a typed buffer's, or a raw one's words.
    ClearTexture,
    ClearBuffer,
    ClearWords,
}

/// Where the pixels go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum To {
    Color(Format),
    Depth(Format),
    Stencil(Format),
}

impl To {
    pub fn slot(self) -> u8 {
        match self {
            To::Color(_) => 0,
            To::Depth(_) => 8,
            To::Stencil(_) => 10,
        }
    }
}

/// Threads of a group of a clear: 8 by 8 texels, or 64 of a buffer.
pub const SIDE: u32 = 8;
/// Groups of a buffer's clear in x, the most there are.
pub const ROW: u32 = 65535;

pub fn write(what: What) -> Result<Shader, Error> {
    match what {
        What::Cover => cover(),
        What::Stretch { linear, palette } => stretch(linear, palette),
        What::Mean { volume } => mean(volume),
        What::Resolve { samples, how, kind, channel, slot } => resolve(samples, how, kind, channel, slot),
        What::ClearTexture => clear_texture(),
        What::ClearBuffer | What::ClearWords => clear_buffer(what == What::ClearWords),
    }
}

fn float(b: &mut Builder, word: usize) -> Value {
    b.op_as(Type::F32, 1, Op::RootWord(word as u32))[0]
}

fn whole(b: &mut Builder, word: usize) -> Value {
    b.op(1, Op::RootWord(word as u32))[0]
}

fn view(b: &mut Builder, word: usize) -> Bound {
    Bound { table: word as u32, index: b.i32(0), varies: false }
}

/// Corners at (-1, 1), (3, 1) and (-1, -3).
fn cover() -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Vertex);
    let id = b.one(Op::System(SysValue::VertexId));
    let (one, two) = (b.i32(1), b.i32(2));
    let right = b.cmp(Cmp::Eq, id, one);
    let low = b.cmp(Cmp::Eq, id, two);
    let [near, far, down, zero, w] = [-1.0, 3.0, -3.0, 0.0, 1.0].map(|v| b.f32(v));
    let x = b.select(right, far, near);
    let y = b.select(low, down, w);
    for (c, v) in [x, y, zero, w].into_iter().enumerate() {
        b.output(0, c as u32, Some(Sys::Position), v);
    }
    b.finish()
}

fn stretch(linear: bool, palette: Option<bool>) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Pixel);
    let from = view(&mut b, word::VIEW);
    let mut at = [SysValue::PositionX, SysValue::PositionY].map(|v| b.one(Op::System(v)));
    for (i, at) in at.iter_mut().enumerate() {
        let (scale, offset) = (float(&mut b, word::SCALE + i), float(&mut b, word::OFFSET + i));
        let (least, most) = (float(&mut b, word::LEAST + i), float(&mut b, word::MOST + i));
        let v = b.bin(Bin::Mul, *at, scale);
        let v = b.bin(Bin::Add, v, offset);
        let v = b.bin(Bin::Max, v, least);
        *at = b.bin(Bin::Min, v, most);
    }
    let [x, y] = at;
    let z = float(&mut b, word::DEPTH);
    let texel = if linear {
        let mut coordinates = [x, y, z, z];
        for (i, at) in coordinates.iter_mut().enumerate().take(3) {
            let size = float(&mut b, word::SIZE + i);
            *at = b.bin(Bin::Div, *at, size);
        }
        // The view has one layer, the first.
        coordinates[3] = b.f32(0.0);
        let sampler = view(&mut b, word::SAMPLER);
        let lod = Lod::Exact(coordinates[3]);
        b.op(4, Op::Sample { view: from, sampler, at: coordinates, lod, least: None, offset: [0; 3], compare: None })
    } else {
        let [x, y, z] = [x, y, z].map(|v| b.convert(Conv::FloatToInt, Type::I32, v));
        let zero = b.i32(0);
        b.op(4, Op::Fetch { view: from, at: [x, y, z, zero], lod: zero, sample: zero })
    };
    let texel = match palette {
        Some(palette) => changed(&mut b, texel, palette),
        None => texel,
    };
    for (c, v) in texel.into_iter().enumerate() {
        b.output(0, c as u32, None, v);
    }
    b.finish()
}

/// Colours by way of a table.
fn changed(b: &mut Builder, texel: [Value; 4], palette: bool) -> [Value; 4] {
    let table = Place::View(view(b, word::TABLE));
    let last = whole(b, word::LAST);
    let most = b.convert(Conv::IntToFloat, Type::F32, last);
    let [zero, half, one] = [0.0, 0.5, 1.0].map(|v| b.f32(v));
    let (next, bytes) = (b.i32(1), b.i32(16));
    let entry = |b: &mut Builder, n: Value| {
        let at = b.bin(Bin::Mul, n, bytes);
        b.op_as(Type::F32, 4, Op::Load { from: table, at })
    };
    // Where a value lies among the entries. No number is 0.
    let place = |b: &mut Builder, v: Value| {
        let v = b.bin(Bin::Max, v, zero);
        let v = b.bin(Bin::Min, v, one);
        b.bin(Bin::Mul, v, most)
    };
    if palette {
        let at = place(b, texel[0]);
        let at = b.bin(Bin::Add, at, half);
        let n = b.convert(Conv::FloatToInt, Type::I32, at);
        let colors = entry(b, n);
        return core::array::from_fn(|c| colors[c]);
    }
    core::array::from_fn(|c| {
        if c == 3 {
            return texel[3];
        }
        let at = place(b, texel[c]);
        let low = b.convert(Conv::FloatToInt, Type::I32, at);
        // After the last one a view gives zeros, and their share is none.
        let high = b.bin(Bin::Add, low, next);
        let whole = b.convert(Conv::IntToFloat, Type::F32, low);
        let share = b.bin(Bin::Sub, at, whole);
        let (low, high) = (entry(b, low)[c], entry(b, high)[c]);
        let step = b.bin(Bin::Sub, high, low);
        b.tri(Tri::Mad, step, share, low)
    })
}

fn mean(volume: bool) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Pixel);
    let from = view(&mut b, word::VIEW);
    let (zero, one) = (b.i32(0), b.i32(1));
    // The first texel and the last one of each side.
    let sides = [Some(SysValue::PositionX), Some(SysValue::PositionY), None].map(|v| match v {
        Some(v) => {
            let at = b.one(Op::System(v));
            b.convert(Conv::FloatToInt, Type::I32, at)
        }
        None => whole(&mut b, word::SLICE),
    });
    let mut pairs = [[zero; 2]; 3];
    for (i, pair) in pairs.iter_mut().enumerate() {
        let step = whole(&mut b, word::STEPS + i);
        let first = b.bin(Bin::Mul, sides[i], step);
        let end = b.bin(Bin::Add, first, step);
        *pair = [first, b.bin(Bin::Sub, end, one)];
    }
    let [xs, ys, zs] = pairs;
    let mut sum: Option<[Value; 4]> = None;
    for n in 0..if volume { 8 } else { 4 } {
        let at = [xs[n & 1], ys[n >> 1 & 1], zs[n >> 2], zero];
        let texel = b.op(4, Op::Fetch { view: from, at, lod: zero, sample: zero });
        sum = Some(match sum {
            Some(sum) => core::array::from_fn(|c| b.bin(Bin::Add, sum[c], texel[c])),
            None => texel,
        });
    }
    let share = b.f32(if volume { 0.125 } else { 0.25 });
    for (c, v) in sum.into_iter().flatten().enumerate() {
        let v = b.bin(Bin::Mul, v, share);
        b.output(0, c as u32, None, v);
    }
    b.finish()
}

fn resolve(samples: u8, how: u8, kind: Combine, channel: u8, slot: u8) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Pixel);
    let from = view(&mut b, word::VIEW);
    let zero = b.i32(0);
    let [x, y] = [(SysValue::PositionX, 0), (SysValue::PositionY, 1)].map(|(v, i)| {
        let at = b.one(Op::System(v));
        let at = b.convert(Conv::FloatToInt, Type::I32, at);
        let offset = whole(&mut b, word::OFFSET + i);
        b.bin(Bin::Add, at, offset)
    });
    let t = if kind == Combine::Float { Type::F32 } else { Type::I32 };
    let with = if how == ResolveHow::Average as u8 {
        Some(Bin::Add)
    } else if how == ResolveHow::Min as u8 {
        Some(if kind == Combine::Uint { Bin::MinU } else { Bin::Min })
    } else if how == ResolveHow::Max as u8 {
        Some(if kind == Combine::Uint { Bin::MaxU } else { Bin::Max })
    } else {
        None
    };
    let fetch = |b: &mut Builder, sample: Value| b.op_as(t, 4, Op::Fetch { view: from, at: [x, y, zero, zero], lod: zero, sample });
    let mut all = fetch(&mut b, zero);
    for sample in 1..u32::from(samples) {
        let Some(op) = with else { break };
        let sample = b.i32(sample as i32);
        let more = fetch(&mut b, sample);
        for (a, v) in all.iter_mut().zip(more) {
            *a = b.bin(op, *a, v);
        }
    }
    if with == Some(Bin::Add) {
        let share = b.f32(1.0 / f32::from(samples));
        all = all.map(|v| b.bin(Bin::Mul, v, share));
    }
    if slot == 0 {
        for (c, v) in all.into_iter().enumerate() {
            // A plane's one number into red, where a target of colour has it.
            let v = if channel != 0 { all[usize::from(channel)] } else { v };
            b.output(0, c as u32, None, v);
        }
    } else {
        b.output(slot.into(), 0, None, all[usize::from(channel)]);
    }
    b.finish()
}

fn values(b: &mut Builder) -> [Value; 4] {
    core::array::from_fn(|i| whole(b, word::VALUE + i))
}

fn system(b: &mut Builder, v: SysValue) -> Value {
    b.one(Op::System(v))
}

fn clear_texture() -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Compute);
    b.group([SIDE, SIDE, 1], 0);
    let to = view(&mut b, word::VIEW);
    let side = b.i32(SIDE as i32);
    let [(x, in_x), (y, in_y)] = [(SysValue::GroupX, SysValue::LocalX, 0), (SysValue::GroupY, SysValue::LocalY, 1)].map(|(group, local, i)| {
        let (group, local) = (system(&mut b, group), system(&mut b, local));
        let at = b.tri(Tri::Mad, group, side, local);
        let size = whole(&mut b, word::AREA + i);
        let within = b.cmp(Cmp::LtU, at, size);
        let first = whole(&mut b, word::FIRST + i);
        (b.bin(Bin::Add, at, first), within)
    });
    // A slice of a volume, or a layer: the view's dimension takes its own.
    let z = system(&mut b, SysValue::GroupZ);
    let values = values(&mut b);
    let on = b.bin(Bin::And, in_x, in_y);
    b.when(on, &mut |b| _ = b.op(0, Op::Write { view: to, at: [x, y, z, z], values }), None);
    b.finish()
}

fn clear_buffer(words: bool) -> Result<Shader, Error> {
    let mut b = Builder::new(Stage::Compute);
    let threads = SIDE * SIDE;
    b.group([threads, 1, 1], 0);
    let to = view(&mut b, word::VIEW);
    let (row, threads) = (b.i32(ROW as i32), b.i32(threads as i32));
    let [group, line, local] = [SysValue::GroupX, SysValue::GroupY, SysValue::LocalX].map(|v| system(&mut b, v));
    let group = b.tri(Tri::Mad, line, row, group);
    let at = b.tri(Tri::Mad, group, threads, local);
    let size = whole(&mut b, word::AREA);
    let on = b.cmp(Cmp::LtU, at, size);
    let first = whole(&mut b, word::FIRST);
    let at = b.bin(Bin::Add, at, first);
    let zero = b.i32(0);
    let values = values(&mut b);
    let four = b.i32(4);
    let byte = b.bin(Bin::Mul, at, four);
    let op = if words { Op::Store { to: Place::View(to), at: byte, values, count: 1 } } else { Op::Write { view: to, at: [at, zero, zero, zero], values } };
    b.when(on, &mut |b| _ = b.op(0, op.clone()), None);
    b.finish()
}
