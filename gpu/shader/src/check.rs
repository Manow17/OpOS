//! Whether a shader is valid: what every reader of the form may rely on.
//!
//! * Each value is made once, by an instruction before those that use it, in
//!   their block or one around it; a value that nothing makes is not used.
//! * Each block but the first belongs to one If or Loop, at most [`DEPTH`]
//!   deep. Break, Continue and Return end their block.
//! * An instruction that gives nothing has `first: Value(0)`.
//! * Operands have the types of [`gives`]; slots are declared, with the bit of
//!   the component in the mask; what only one kind of shader has is only there.
//!
//! Not checked, since nothing can go wrong but the picture: slopes and
//! barriers where some lanes do not run, loops that never end.

use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::*;
use opos_gputypes::{Error, ROOT_WORDS, Topology};

/// How deep blocks nest at most.
pub const DEPTH: usize = 64;
/// Values and blocks at most.
pub const VALUES: usize = 1 << 20;
pub const BLOCKS: usize = 1 << 16;
/// Slots of inputs and of outputs at most (`front::slot`); a geometry shader
/// has as many for each of its four streams.
pub const SLOTS: usize = 48;
/// Bytes shared by a group, and of a lane's scratch, at most.
pub const SHARED: u32 = 32 << 10;
pub const SCRATCH: u32 = 64 << 10;

/// What an operation makes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gives {
    Nothing,
    /// So many of this type.
    Of(u8, Type),
    /// So many 32-bit values, I32 or F32 as `values` declares them; the type
    /// is what the builder takes when nobody says.
    Words(u8, Type),
    /// One to four 32-bit values.
    Some(Type),
}

type Bad = &'static str;

fn need(ok: bool, or: Bad) -> Result<(), Bad> {
    if ok { Ok(()) } else { Err(or) }
}

fn float(t: Type) -> bool {
    matches!(t, Type::F32 | Type::F64)
}

fn whole(t: Type) -> bool {
    matches!(t, Type::I32 | Type::I64)
}

/// The type of a value.
fn of(s: &Shader, v: Value) -> Result<Type, Bad> {
    s.values.get(v.0 as usize).copied().ok_or("no such value")
}

fn is(s: &Shader, t: Type, values: &[Value]) -> Result<(), Bad> {
    values.iter().try_for_each(|&v| {
        need(of(s, v)? == t, match t {
            Type::Bool => "an operand must be bool",
            Type::I32 => "an operand must be i32",
            Type::F32 => "an operand must be f32",
            _ => "an operand has the wrong type",
        })
    })
}

fn words(s: &Shader, values: &[Value]) -> Result<(), Bad> {
    values.iter().try_for_each(|&v| need(matches!(of(s, v)?, Type::I32 | Type::F32), "an operand must have 32 bits"))
}

fn bound(s: &Shader, b: &Bound) -> Result<(), Bad> {
    need((b.table as usize) < ROOT_WORDS, "a table is no root word")?;
    is(s, Type::I32, &[b.index])
}

fn place(s: &Shader, p: &Place) -> Result<(), Bad> {
    match p {
        Place::View(b) => bound(s, b),
        Place::Root(n) => need((*n as usize) < ROOT_WORDS - 1, "no such root word"),
        Place::Shared => need(s.stage == Stage::Compute, "only a compute shader shares memory"),
        Place::Scratch => Ok(()),
    }
}

fn atomic(s: &Shader, op: AtomicOp, value: Value, compare: Option<Value>) -> Result<(), Bad> {
    need((op == AtomicOp::CompareSwap) == compare.is_some(), "CompareSwap, and nothing else, compares")?;
    let t = of(s, value)?;
    need(matches!(t, Type::I32 | Type::I64), "an atomic operation takes whole numbers")?;
    compare.map_or(Ok(()), |c| is(s, t, &[c]))
}

fn slot(slots: &[Io], slot: u32, component: u32) -> Result<(), Bad> {
    let io = slots.get(slot as usize).ok_or("a slot is not declared")?;
    need(component < 4 && io.mask >> component & 1 == 1, "a component is not declared")
}

fn system(stage: Stage, v: SysValue) -> Result<Type, Bad> {
    use SysValue::*;
    let (of, t) = match v {
        VertexId | InstanceId => (Stage::Vertex, Type::I32),
        InvocationId => {
            need(matches!(stage, Stage::Geometry | Stage::Hull), "this kind of shader has no such system value")?;
            (stage, Type::I32)
        }
        DomainX | DomainY | DomainZ => (Stage::Domain, Type::F32),
        LaneIndex | LaneCount => (stage, Type::I32),
        PrimitiveId => {
            need(!matches!(stage, Stage::Vertex | Stage::Compute), "this kind of shader has no such system value")?;
            (stage, Type::I32)
        }
        PositionX | PositionY | PositionZ | PositionW => (Stage::Pixel, Type::F32),
        FrontFace => (Stage::Pixel, Type::Bool),
        SampleIndex | Coverage => (Stage::Pixel, Type::I32),
        GroupX | GroupY | GroupZ | LocalX | LocalY | LocalZ => (Stage::Compute, Type::I32),
        LaneAlive => (stage, Type::Bool),
    };
    need(of == stage, "this kind of shader has no such system value")?;
    Ok(t)
}

/// What `op` gives, once its operands are found right.
pub fn gives(s: &Shader, op: &Op) -> Result<Gives, Bad> {
    use Gives::{Nothing, Of, Words};
    let pixel = |what| need(s.stage == Stage::Pixel, what);
    Ok(match op {
        Op::Const(t, v) => {
            let most = match t {
                Type::Bool => 1,
                Type::I32 | Type::F32 => u64::from(u32::MAX),
                _ => u64::MAX,
            };
            need(*v <= most, "a constant is too wide")?;
            Of(1, *t)
        }
        Op::Unary(op, a) => {
            let t = of(s, *a)?;
            need(
                match op {
                    Un::Neg | Un::Abs => t != Type::Bool,
                    Un::Not => !float(t),
                    Un::Rcp => float(t),
                    Un::CountBits | Un::FirstLow | Un::FirstHigh | Un::FirstHighSigned | Un::ReverseBits => t == Type::I32,
                    _ => t == Type::F32,
                },
                "the operation does not take this type",
            )?;
            Of(1, t)
        }
        Op::Binary(op, a, b) => {
            let t = of(s, *a)?;
            need(of(s, *b)? == t, "two sides differ in type")?;
            need(
                match op {
                    Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Min | Bin::Max => t != Type::Bool,
                    Bin::MulLegacy => t == Type::F32,
                    Bin::And | Bin::Or | Bin::Xor => !float(t),
                    _ => whole(t),
                },
                "the operation does not take this type",
            )?;
            Of(1, t)
        }
        Op::Ternary(op, a, b, c) => {
            let t = of(s, *a)?;
            need(of(s, *b)? == t && of(s, *c)? == t, "two sides differ in type")?;
            need(
                match op {
                    Tri::Mad => t != Type::Bool,
                    Tri::Fma => float(t),
                    Tri::Bits | Tri::BitsU => t == Type::I32,
                },
                "the operation does not take this type",
            )?;
            Of(1, t)
        }
        Op::Compare(op, a, b) => {
            let t = of(s, *a)?;
            need(of(s, *b)? == t, "two sides differ in type")?;
            need(
                match op {
                    Cmp::Eq | Cmp::Ne => true,
                    Cmp::Lt | Cmp::Le => t != Type::Bool,
                    Cmp::LtU | Cmp::LeU => whole(t),
                },
                "the operation does not take this type",
            )?;
            Of(1, Type::Bool)
        }
        Op::Select(on, a, b) => {
            is(s, Type::Bool, &[*on])?;
            let t = of(s, *a)?;
            need(of(s, *b)? == t, "two sides differ in type")?;
            Of(1, t)
        }
        Op::Convert(c, to, a) => {
            let from = of(s, *a)?;
            use Type::*;
            need(
                match c {
                    Conv::Bits => matches!((from, *to), (I32, F32) | (F32, I32) | (I64, F64) | (F64, I64)),
                    Conv::FloatToInt | Conv::FloatToUint => float(from) && whole(*to),
                    Conv::IntToFloat | Conv::UintToFloat => whole(from) && float(*to),
                    Conv::Widen => matches!((from, *to), (I32, I64) | (F32, F64)),
                    Conv::WidenU => (from, *to) == (I32, I64),
                    Conv::Narrow => matches!((from, *to), (I64, I32) | (F64, F32)),
                    Conv::HalfToFloat => (from, *to) == (I32, F32),
                    Conv::FloatToHalf => (from, *to) == (F32, I32),
                    Conv::BoolToInt => (from, *to) == (Bool, I32),
                },
                "no such conversion",
            )?;
            Of(1, *to)
        }
        Op::Input { slot: n, component } => {
            slot(&s.inputs, *n, *component)?;
            Words(1, Type::F32)
        }
        Op::Output { slot: n, component, value } => {
            slot(&s.outputs, *n, *component)?;
            words(s, &[*value])?;
            if s.stage == Stage::Pixel && *n >= 8 {
                is(s, if *n == 8 { Type::F32 } else { Type::I32 }, &[*value])?;
            }
            Nothing
        }
        Op::InputOf { vertex, slot: n, component } => {
            need(matches!(s.stage, Stage::Geometry | Stage::Hull), "only geometry and hull shaders see a primitive")?;
            is(s, Type::I32, &[*vertex])?;
            slot(&s.inputs, *n, *component)?;
            Words(1, Type::F32)
        }
        Op::PointOf { point, slot: n, component } => {
            let (Shape::Patch { points, .. } | Shape::Domain { points, .. }) = &s.shape else { return Err("only a patch and a domain shader see control points") };
            is(s, Type::I32, &[*point])?;
            slot(points, *n, *component)?;
            Words(1, Type::F32)
        }
        Op::InputAt { slot: n, component, at } => {
            pixel("only a pixel shader interpolates")?;
            slot(&s.inputs, *n, *component)?;
            match at {
                At::Centroid => {}
                At::Sample(n) => is(s, Type::I32, &[*n])?,
                At::Offset(x, y) => is(s, Type::I32, &[*x, *y])?,
                At::Vertex(n) => need(*n < 3, "a triangle has three corners")?,
            }
            Words(1, Type::F32)
        }
        Op::Emit(n) | Op::Cut(n) => {
            need(s.stage == Stage::Geometry && *n < 4, "only a geometry shader has streams, four at most")?;
            Nothing
        }
        Op::Samples { view } => {
            match view {
                Some(b) => bound(s, b)?,
                None => pixel("only a pixel shader has targets")?,
            }
            Of(1, Type::I32)
        }
        Op::Ballot(on) => {
            is(s, Type::Bool, &[*on])?;
            Of(1, Type::I32)
        }
        Op::ReadLane { value, lane } => {
            is(s, Type::I32, &[*lane])?;
            Of(1, of(s, *value)?)
        }
        Op::System(v) => Of(1, system(s.stage, *v)?),
        Op::RootWord(n) => {
            need((*n as usize) < ROOT_WORDS, "no such root word")?;
            Words(1, Type::I32)
        }
        Op::Get(v) => Of(1, *s.vars.get(v.0 as usize).ok_or("no such variable")?),
        Op::Set(v, a) => {
            need(of(s, *a)? == *s.vars.get(v.0 as usize).ok_or("no such variable")?, "a variable has another type")?;
            Nothing
        }
        Op::Load { from, at } => {
            place(s, from)?;
            is(s, Type::I32, &[*at])?;
            Gives::Some(Type::I32)
        }
        Op::Store { to, at, values, count } => {
            place(s, to)?;
            is(s, Type::I32, &[*at])?;
            need((1..=4).contains(count), "one to four values are stored")?;
            words(s, &values[..usize::from(*count)])?;
            Nothing
        }
        Op::Atomic { op, on, at, value, compare } => {
            place(s, on)?;
            need(*on != Place::Scratch, "a lane's scratch needs no atomics")?;
            is(s, Type::I32, &[*at])?;
            atomic(s, *op, *value, *compare)?;
            Of(1, of(s, *value)?)
        }
        Op::Sample { view, sampler, at, lod, least, offset, compare } => {
            bound(s, view)?;
            bound(s, sampler)?;
            is(s, Type::F32, at)?;
            match lod {
                Lod::Auto => pixel("only a pixel shader finds its mip by itself")?,
                Lod::Bias(v) => {
                    pixel("only a pixel shader finds its mip by itself")?;
                    is(s, Type::F32, &[*v])?;
                }
                Lod::Exact(v) => is(s, Type::F32, &[*v])?,
                Lod::Gradient(x, y) => {
                    is(s, Type::F32, x)?;
                    is(s, Type::F32, y)?;
                }
            }
            least.map_or(Ok(()), |v| is(s, Type::F32, &[v]))?;
            compare.map_or(Ok(()), |c| is(s, Type::F32, &[c]))?;
            need(offset.iter().all(|o| (-8..8).contains(o)), "an offset is too large")?;
            Of(4, Type::F32)
        }
        Op::Gather { view, sampler, at, channel, offset, compare } => {
            bound(s, view)?;
            bound(s, sampler)?;
            is(s, Type::F32, at)?;
            compare.map_or(Ok(()), |c| is(s, Type::F32, &[c]))?;
            need(*channel < 4, "no such channel")?;
            need(offset.iter().all(|o| (-32..32).contains(o)), "an offset is too large")?;
            Words(4, Type::F32)
        }
        Op::Fetch { view, at, lod, sample } => {
            bound(s, view)?;
            is(s, Type::I32, at)?;
            is(s, Type::I32, &[*lod, *sample])?;
            Words(4, Type::F32)
        }
        Op::Write { view, at, values } => {
            bound(s, view)?;
            is(s, Type::I32, at)?;
            words(s, values)?;
            Nothing
        }
        Op::AtomicTexel { op, view, at, value, compare } => {
            bound(s, view)?;
            is(s, Type::I32, at)?;
            atomic(s, *op, *value, *compare)?;
            Of(1, of(s, *value)?)
        }
        Op::Counter { view, .. } => {
            bound(s, view)?;
            Of(1, Type::I32)
        }
        Op::Size { view, lod } => {
            bound(s, view)?;
            is(s, Type::I32, &[*lod])?;
            Of(4, Type::I32)
        }
        Op::LodOf { view, sampler, at, slopes } => {
            match slopes {
                Some(by) => is(s, Type::F32, by.as_flattened())?,
                None => pixel("only a pixel shader finds its mip by itself")?,
            }
            bound(s, view)?;
            bound(s, sampler)?;
            is(s, Type::F32, at)?;
            Of(2, Type::F32)
        }
        Op::Slope { value, .. } => {
            pixel("only a pixel shader has slopes")?;
            is(s, Type::F32, &[*value])?;
            Of(1, Type::F32)
        }
        Op::Barrier { group, .. } => {
            need(!group || s.stage == Stage::Compute, "only a compute shader waits for its group")?;
            Nothing
        }
        Op::Discard(on) => {
            pixel("only a pixel shader discards")?;
            is(s, Type::Bool, &[*on])?;
            Nothing
        }
        Op::If { on, .. } => {
            is(s, Type::Bool, &[*on])?;
            Nothing
        }
        Op::Loop(_) | Op::Break | Op::Continue | Op::Return => Nothing,
    })
}

struct Walk<'a> {
    s: &'a Shader,
    made: Vec<bool>, // somewhere
    seen: Vec<bool>, // from here
    used: Vec<bool>, // blocks
}

impl Walk<'_> {
    fn block(&mut self, b: Block, depth: usize, looped: bool) -> Result<(), Bad> {
        let i = b.0 as usize;
        let list = self.s.blocks.get(i).ok_or("no such block")?;
        need(depth <= DEPTH, "blocks nest too deep")?;
        need(!core::mem::replace(&mut self.used[i], true), "a block is used twice")?;
        let mut ended = false;
        for inst in list {
            need(!ended, "nothing may follow Break, Continue or Return in a block")?;
            let g = gives(self.s, &inst.op)?;
            let mut all = true;
            crate::uses(&inst.op, &mut |v| all &= self.seen[v.0 as usize]);
            need(all, "a value is used where it is not made")?;
            match inst.op {
                Op::If { then, other, .. } => {
                    self.block(then, depth + 1, looped)?;
                    other.map_or(Ok(()), |b| self.block(b, depth + 1, looped))?;
                }
                Op::Loop(b) => self.block(b, depth + 1, true)?,
                Op::Break | Op::Continue => {
                    need(looped, "Break and Continue belong into a loop")?;
                    ended = true;
                }
                Op::Return => ended = true,
                _ => {}
            }
            self.make(inst, g)?;
        }
        // Whoever comes after this block does not see its values.
        for v in list.iter().flat_map(|i| i.first.0..i.first.0 + u32::from(i.count)) {
            self.seen[v as usize] = false;
        }
        Ok(())
    }

    fn make(&mut self, inst: &Inst, g: Gives) -> Result<(), Bad> {
        let (count, one) = match g {
            Gives::Nothing => (0, None),
            Gives::Of(n, t) => (n, Some(t)),
            Gives::Words(n, _) => (n, None),
            Gives::Some(_) => (inst.count.clamp(1, 4), None),
        };
        need(inst.count == count, "an instruction makes another number of values")?;
        need(count > 0 || inst.first == Value(0), "an instruction without values has a first one")?;
        for k in 0..u32::from(count) {
            let i = inst.first.0.checked_add(k).ok_or("no such value")? as usize;
            let t = *self.s.values.get(i).ok_or("no such value")?;
            need(one.map_or(matches!(t, Type::I32 | Type::F32), |o| o == t), "a value is declared with another type")?;
            need(!self.made[i], "a value is made twice")?;
            (self.made[i], self.seen[i]) = (true, true);
        }
        Ok(())
    }
}

fn header(s: &Shader) -> Result<(), Bad> {
    need(s.values.len() <= VALUES, "too many values")?;
    need(s.vars.len() <= VALUES, "too many variables")?;
    need((1..=BLOCKS).contains(&s.blocks.len()), "no block, or too many")?;
    let streams = if s.stage == Stage::Geometry { 4 } else { 1 };
    need(s.inputs.len() <= SLOTS && s.outputs.len() <= streams * SLOTS, "too many slots")?;
    shape(s)?;
    need(s.inputs.iter().chain(&s.outputs).all(|io| io.mask < 16), "a slot has four components")?;
    let compute = s.stage == Stage::Compute;
    let pixel = s.stage == Stage::Pixel;
    need(!compute || s.inputs.is_empty() && s.outputs.is_empty(), "a compute shader has no slots")?;
    let [x, y, z] = s.group;
    need(!compute || (1..=1024).contains(&x) && (1..=1024).contains(&y) && (1..=64).contains(&z) && x * y * z <= 1024, "a group has 1 to 1024 threads")?;
    need(compute || s.shared == 0, "only a compute shader shares memory")?;
    need(s.shared <= SHARED && s.shared % 4 == 0, "shared memory is too large, or no whole words")?;
    need(s.scratch <= SCRATCH && s.scratch % 4 == 0, "scratch is too large, or no whole words")?;
    need(pixel || !s.early && !s.per_sample, "only a pixel shader is early or runs per sample")?;
    if pixel {
        need(s.outputs.len() <= 11, "a pixel shader has eleven outputs")?;
        need(s.outputs.iter().skip(8).all(|io| io.mask < 2), "depth, coverage and stencil are one number")?;
    }
    need(!matches!(s.stage, Stage::Vertex | Stage::Compute) || s.inputs.iter().all(|io| io.system.is_none()), "only what follows a vertex shader reads what the rasterizer is told")?;
    need(!matches!(s.stage, Stage::Pixel | Stage::Compute) || s.outputs.iter().all(|io| io.system.is_none()), "only what comes before the rasterizer tells it")?;
    let factors = |io: &Io| matches!(io.system, Some(Sys::EdgeFactor | Sys::InsideFactor));
    need(matches!(s.shape, Shape::Patch { .. }) || !s.outputs.iter().any(factors), "only a patch has tessellation factors")?;
    need(matches!(s.shape, Shape::Domain { .. }) || !s.inputs.iter().any(factors), "only a domain shader reads tessellation factors")?;
    for slots in s.inputs.chunks(SLOTS).chain(s.outputs.chunks(SLOTS)) {
        for one in [Sys::Position, Sys::PointSize, Sys::Layer, Sys::ViewportIndex, Sys::EdgeFactor, Sys::InsideFactor] {
            need(slots.iter().filter(|io| io.system == Some(one)).count() <= 1, "two slots have the same meaning")?;
        }
    }
    Ok(())
}

/// The shape belongs to the stage, with Direct3D's limits.
fn shape(s: &Shader) -> Result<(), Bad> {
    let points = |n: &u8| need((1..=32).contains(n), "a patch has 1 to 32 control points");
    match (&s.shape, s.stage) {
        (Shape::None, Stage::Vertex | Stage::Pixel | Stage::Compute) => Ok(()),
        (Shape::Geometry { input, output, most, instances }, Stage::Geometry) => {
            if let Primitive::Patch(n) = input {
                points(n)?;
            }
            need(matches!(output, Topology::Points | Topology::LineStrip | Topology::TriangleStrip), "a geometry shader makes points or strips")?;
            need(s.outputs.len() <= SLOTS || *output == Topology::Points, "several streams hold points")?;
            need(*most <= 1024 && (1..=32).contains(instances), "too many vertices or instances")
        }
        (Shape::Hull { input, output, tess }, Stage::Hull) => {
            points(input)?;
            points(output)?;
            need((1.0..=64.0).contains(&tess.most), "a tessellation factor is 1 to 64")
        }
        (Shape::Patch { input, output, points: p }, Stage::Hull) => {
            points(input)?;
            points(output)?;
            need(p.len() <= SLOTS && p.iter().all(|io| io.mask < 16), "too many slots")
        }
        (Shape::Domain { count, points: p, .. }, Stage::Domain) => {
            points(count)?;
            need(p.len() <= SLOTS && p.iter().all(|io| io.mask < 16), "too many slots")
        }
        _ => Err("the shape is of another kind of shader"),
    }
}

/// Whether every back end can run it. The interpreter, `opos-jit` and the
/// software GPU take all that [`check`] finds valid; Xe-LP's compiler refuses
/// what is refused here: what Phase 9 added to the form.
pub fn plain(shader: &Shader) -> Result<(), Error> {
    let new = |op: &Op| {
        use SysValue::*;
        matches!(op, Op::InputOf { .. } | Op::PointOf { .. } | Op::InputAt { .. } | Op::Emit(_) | Op::Cut(_) | Op::Samples { .. } | Op::Ballot(_) | Op::ReadLane { .. } | Op::Sample { least: Some(_), .. } | Op::LodOf { slopes: Some(_), .. } | Op::System(InvocationId | DomainX | DomainY | DomainZ | LaneIndex | LaneCount))
            || matches!(op, Op::Atomic { value, .. } | Op::AtomicTexel { value, .. } if shader.values[value.0 as usize] == Type::I64)
    };
    let many = shader.inputs.len().max(shader.outputs.len()) > 32 || shader.stage == Stage::Pixel && shader.outputs.len() > 10;
    // In whichever slot they stand.
    let corners = shader.inputs.iter().any(|io| io.system == Some(Sys::Barycentric));
    if shader.shape != Shape::None || many || corners || shader.blocks.iter().flatten().any(|i| new(&i.op)) { Err(Error::Unsupported) } else { Ok(()) }
}

pub fn check(shader: &Shader) -> Result<(), Error> {
    header(shader).map_err(Error::Shader)?;
    let mut w = Walk { s: shader, made: vec![false; shader.values.len()], seen: vec![false; shader.values.len()], used: vec![false; shader.blocks.len()] };
    w.block(Block(0), 0, false).map_err(Error::Shader)?;
    if w.used.contains(&false) { Err(Error::Shader("a block is not used")) } else { Ok(()) }
}
