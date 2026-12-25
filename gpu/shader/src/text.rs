//! A shader as text, for tests and dumps.
//!
//! ```text
//! shader pixel
//! in 0 xy smooth
//! out 0 xyzw flat
//! var i32                          # x0
//! 0 {
//!   v0 f32 = input 0 x
//!   v1 f32 = const 0.5
//!   v2 bool = lt v0 v1
//!   if v2 1 {
//!     v3 i32 f32 = load t3[v9] v8    # v3 and v4, by root word 3's table
//!     output 0 x v1
//!   } else 2 {
//!     discard v2
//!   }
//! }
//! ```
//!
//! Words are parted by blanks, lines mean nothing, `#` starts a comment. The
//! number before a block is its own, so that reading gives the same shader.
//! `t3[v9*]` differs between lanes; a value that nothing makes is declared
//! with `unused v5 f32`. The other kinds of shader say their shape before the
//! slots: `geometry triangle triangle_strip 6 1`, `hull 3 3 triangle odd
//! clockwise 64.0`, `patch 3 3`, `domain triangle 3`; `point` is a slot of the
//! control points.

use crate::check::{BLOCKS, DEPTH, SLOTS, VALUES, check};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use opos_gputypes::{Error, Topology};
use opos_gputypes::shader::*;

/// The words of an enumeration, both ways.
macro_rules! names {
    ($($t:ident $table:ident: $($v:ident $n:literal)*;)*) => { $(
        const $table: &[($t, &str)] = &[$(($t::$v, $n)),*];
        impl Name for $t {
            fn name(self) -> &'static str { match self { $($t::$v => $n),* } }
            fn all() -> &'static [($t, &'static str)] { $table }
        }
    )* };
}

trait Name: Sized + Copy + 'static {
    fn name(self) -> &'static str;
    fn all() -> &'static [(Self, &'static str)];
    fn named(word: &str) -> Option<Self> {
        Self::all().iter().find(|n| n.1 == word).map(|n| n.0)
    }
}

names! {
    Stage STAGES: Vertex "vertex" Pixel "pixel" Compute "compute" Hull "hull" Domain "domain" Geometry "geometry";
    Type TYPES: Bool "bool" I32 "i32" F32 "f32" I64 "i64" F64 "f64";
    Interpolate KINDS: Flat "flat" Smooth "smooth" Linear "linear" Centroid "centroid" LinearCentroid "linear_centroid" Sample "sample" LinearSample "linear_sample";
    Sys SYS: Position "position" ClipDistance "clip_distance" CullDistance "cull_distance" PointSize "point_size" Layer "layer" ViewportIndex "viewport_index" EdgeFactor "edge_factor" InsideFactor "inside_factor" Barycentric "barycentric";
    Un UNARY: Neg "neg" Abs "abs" Not "not" Sqrt "sqrt" Rsqrt "rsqrt" Rcp "rcp" Exp2 "exp2" Log2 "log2" Sin "sin" Cos "cos" Fract "fract" Floor "floor" Ceil "ceil" Trunc "trunc" RoundEven "round_even" Saturate "saturate" CountBits "count_bits" FirstLow "first_low" FirstHigh "first_high" FirstHighSigned "first_high_signed" ReverseBits "reverse_bits";
    Bin BINARY: Add "add" Sub "sub" Mul "mul" MulLegacy "mul_legacy" MulHigh "mul_high" MulHighU "mul_high_u" Div "div" DivU "div_u" RemU "rem_u" Rem "rem" Min "min" Max "max" MinU "min_u" MaxU "max_u" And "and" Or "or" Xor "xor" Shl "shl" Shr "shr" ShrU "shr_u";
    Tri TERNARY: Mad "mad" Fma "fma" BitsU "bits_u" Bits "bits";
    Cmp COMPARE: Eq "eq" Ne "ne" Lt "lt" Le "le" LtU "lt_u" LeU "le_u";
    Conv CONVERT: Bits "bits" FloatToInt "float_to_int" FloatToUint "float_to_uint" IntToFloat "int_to_float" UintToFloat "uint_to_float" Widen "widen" WidenU "widen_u" Narrow "narrow" HalfToFloat "half_to_float" FloatToHalf "float_to_half" BoolToInt "bool_to_int";
    AtomicOp ATOMIC: Add "add" And "and" Or "or" Xor "xor" Min "min" Max "max" MinU "min_u" MaxU "max_u" Swap "swap" CompareSwap "compare_swap";
    SysValue SYSTEM: VertexId "vertex_id" InstanceId "instance_id" PositionX "position_x" PositionY "position_y" PositionZ "position_z" PositionW "position_w" FrontFace "front_face" SampleIndex "sample_index" Coverage "coverage" PrimitiveId "primitive_id" GroupX "group_x" GroupY "group_y" GroupZ "group_z" LocalX "local_x" LocalY "local_y" LocalZ "local_z" LaneAlive "lane_alive" InvocationId "invocation_id" DomainX "domain_x" DomainY "domain_y" DomainZ "domain_z" LaneIndex "lane_index" LaneCount "lane_count";
    Domain DOMAINS: Line "line" Triangle "triangle" Quad "quad";
    Partition PARTITIONS: Whole "whole" Pow2 "pow2" Odd "odd" Even "even";
    TessOutput TESSELLATED: Point "point" Line "line" Clockwise "clockwise" CounterClockwise "counter_clockwise";
}

/// What a geometry shader makes; no other topology is a shader's.
const MADE: &[(Topology, &str)] = &[(Topology::Points, "points"), (Topology::LineStrip, "line_strip"), (Topology::TriangleStrip, "triangle_strip")];
impl Name for Topology {
    fn name(self) -> &'static str {
        MADE.iter().find(|n| n.0 == self).map_or("not_made", |n| n.1)
    }
    fn all() -> &'static [(Topology, &'static str)] {
        MADE
    }
}

/// How many system values there are: the length of `Call::system`.
pub const SYSTEM_VALUES: usize = SYSTEM.len();

const COMPONENTS: &str = "xyzw";

// ---------------------------------------------------------------- writing ----

/// What can be put into a line, a blank before it.
trait Put {
    fn put(&self, o: &mut String);
}

impl Put for Value {
    fn put(&self, o: &mut String) {
        let _ = write!(o, " v{}", self.0);
    }
}

impl Put for &str {
    fn put(&self, o: &mut String) {
        o.push(' ');
        o.push_str(self);
    }
}

impl Put for u32 {
    fn put(&self, o: &mut String) {
        let _ = write!(o, " {self}");
    }
}

impl Put for i8 {
    fn put(&self, o: &mut String) {
        let _ = write!(o, " {self}");
    }
}

impl<T: Put> Put for [T] {
    fn put(&self, o: &mut String) {
        self.iter().for_each(|v| v.put(o));
    }
}

/// A view, or a sampler, which looks the same.
impl Put for Bound {
    fn put(&self, o: &mut String) {
        let _ = write!(o, " t{}[v{}{}]", self.table, self.index.0, if self.varies { "*" } else { "" });
    }
}

impl Put for Place {
    fn put(&self, o: &mut String) {
        match self {
            Place::View(b) => b.put(o),
            Place::Root(n) => {
                let _ = write!(o, " root{n}");
            }
            Place::Shared => "shared".put(o),
            Place::Scratch => "scratch".put(o),
        }
    }
}

macro_rules! line {
    ($o:expr, $($x:expr),*) => {{ $($x.put($o);)* }};
}

fn tail(o: &mut String, offset: &[i8; 3], compare: Option<Value>) {
    if *offset != [0; 3] {
        line!(o, "offset", offset[..]);
    }
    if let Some(c) = compare {
        line!(o, "compare", c);
    }
}

fn constant(o: &mut String, t: Type, v: u64) {
    let _ = match t {
        Type::Bool => write!(o, " {}", v != 0),
        Type::I32 => write!(o, " {}", v as i32),
        Type::I64 => write!(o, " {}", v as i64),
        // The shortest number that reads back as this one; a NaN by its bits.
        Type::F32 if !f32::from_bits(v as u32).is_nan() => write!(o, " {:?}", f32::from_bits(v as u32)),
        Type::F64 if !f64::from_bits(v).is_nan() => write!(o, " {:?}", f64::from_bits(v)),
        _ => write!(o, " {v:#x}"),
    };
}

fn slots(o: &mut String, word: &str, list: &[Io]) {
    for (i, io) in list.iter().enumerate() {
        let _ = write!(o, "{word} {i} ");
        o.extend(COMPONENTS.chars().enumerate().filter(|(k, _)| io.mask >> k & 1 == 1).map(|(_, c)| c));
        if io.mask & 15 == 0 {
            o.push('-');
        }
        io.kind.name().put(o);
        if let Some(s) = io.system {
            s.name().put(o);
        }
        o.push('\n');
    }
}

pub fn write(shader: &Shader) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "shader {}", shader.stage.name());
    if shader.group != [1; 3] {
        let [x, y, z] = shader.group;
        let _ = writeln!(o, "group {x} {y} {z}");
    }
    for (word, bytes) in [("shared", shader.shared), ("scratch", shader.scratch)] {
        if bytes != 0 {
            let _ = writeln!(o, "{word} {bytes}");
        }
    }
    for (word, on) in [("early", shader.early), ("per_sample", shader.per_sample)] {
        if on {
            let _ = writeln!(o, "{word}");
        }
    }
    let mut points: &[Io] = &[];
    let _ = match &shader.shape {
        Shape::None => Ok(()),
        Shape::Geometry { input, output, most, instances } => {
            o.push_str("geometry");
            match input {
                Primitive::Point => "point".put(&mut o),
                Primitive::Line => "line".put(&mut o),
                Primitive::Triangle => "triangle".put(&mut o),
                Primitive::LineAdjacent => "line_adjacent".put(&mut o),
                Primitive::TriangleAdjacent => "triangle_adjacent".put(&mut o),
                Primitive::Patch(n) => line!(&mut o, "patch", u32::from(*n)),
            }
            writeln!(o, " {} {most} {instances}", output.name())
        }
        Shape::Hull { input, output, tess: t } => writeln!(o, "hull {input} {output} {} {} {} {:?}", t.domain.name(), t.partition.name(), t.output.name(), t.most),
        Shape::Patch { input, output, points: p } => {
            points = p;
            writeln!(o, "patch {input} {output}")
        }
        Shape::Domain { domain, count, points: p } => {
            points = p;
            writeln!(o, "domain {} {count}", domain.name())
        }
    };
    slots(&mut o, "point", points);
    slots(&mut o, "in", &shader.inputs);
    slots(&mut o, "out", &shader.outputs);
    for (i, t) in shader.vars.iter().enumerate() {
        let _ = writeln!(o, "var {} # x{i}", t.name());
    }
    let mut made = alloc::vec![false; shader.values.len()];
    for inst in shader.blocks.iter().flatten() {
        for v in inst.first.0..inst.first.0.saturating_add(inst.count.into()) {
            if let Some(m) = made.get_mut(v as usize) {
                *m = true;
            }
        }
    }
    for (i, _) in made.iter().enumerate().filter(|m| !m.1) {
        let _ = writeln!(o, "unused v{i} {}", shader.values[i].name());
    }
    o.push_str("0 {\n");
    block(&mut o, shader, Block(0), 1);
    o.push_str("}\n");
    o
}

fn indent(o: &mut String, depth: usize) {
    o.extend(core::iter::repeat_n("  ", depth));
}

fn block(o: &mut String, s: &Shader, b: Block, depth: usize) {
    // A shader that `check` refuses may nest in circles.
    let Some(list) = s.blocks.get(b.0 as usize).filter(|_| depth <= DEPTH + 1) else { return };
    for inst in list {
        indent(o, depth);
        if inst.count > 0 {
            let _ = write!(o, "v{}", inst.first.0);
            for v in inst.first.0..inst.first.0.saturating_add(inst.count.into()) {
                s.values.get(v as usize).map_or("?", |t| t.name()).put(o);
            }
            o.push_str(" =");
        }
        let start = o.len();
        operation(o, s, inst, depth);
        if inst.count == 0 {
            o.remove(start); // the blank
        }
        o.push('\n');
    }
}

fn operation(o: &mut String, s: &Shader, inst: &Inst, depth: usize) {
    let component = |c: u32| COMPONENTS.get(c as usize..c as usize + 1).unwrap_or("?");
    match &inst.op {
        Op::Const(t, v) => {
            "const".put(o);
            constant(o, *t, *v);
        }
        Op::Unary(op, a) => line!(o, op.name(), a),
        Op::Binary(op, a, b) => line!(o, op.name(), a, b),
        Op::Ternary(op, a, b, c) => line!(o, op.name(), a, b, c),
        Op::Compare(op, a, b) => line!(o, op.name(), a, b),
        Op::Select(on, a, b) => line!(o, "select", on, a, b),
        Op::Convert(c, _, a) => line!(o, "convert", c.name(), a),
        Op::Input { slot, component: c } => line!(o, "input", slot, component(*c)),
        Op::Output { slot, component: c, value } => line!(o, "output", slot, component(*c), value),
        Op::System(v) => line!(o, "system", v.name()),
        Op::InputOf { vertex, slot, component: c } => line!(o, "input_of", vertex, slot, component(*c)),
        Op::PointOf { point, slot, component: c } => line!(o, "point_of", point, slot, component(*c)),
        Op::InputAt { slot, component: c, at } => {
            line!(o, "input_at", slot, component(*c));
            match at {
                At::Centroid => "centroid".put(o),
                At::Sample(n) => line!(o, "sample", n),
                At::Offset(x, y) => line!(o, "offset", x, y),
                At::Vertex(n) => line!(o, "vertex", u32::from(*n)),
            }
        }
        Op::Emit(n) => line!(o, "emit", u32::from(*n)),
        Op::Cut(n) => line!(o, "cut", u32::from(*n)),
        Op::Samples { view } => {
            "samples".put(o);
            match view {
                Some(b) => b.put(o),
                None => "targets".put(o),
            }
        }
        Op::Ballot(a) => line!(o, "ballot", a),
        Op::ReadLane { value, lane } => line!(o, "read_lane", value, lane),
        Op::RootWord(n) => line!(o, "root", n),
        Op::Get(v) => {
            let _ = write!(o, " get x{}", v.0);
        }
        Op::Set(v, a) => {
            let _ = write!(o, " set x{} v{}", v.0, a.0);
        }
        Op::Load { from, at } => line!(o, "load", from, at),
        Op::Store { to, at, values, count } => line!(o, "store", to, at, u32::from(*count), values[..]),
        Op::Atomic { op, on, at, value, compare } => {
            line!(o, "atomic", op.name(), on, at, value);
            compare.iter().for_each(|c| c.put(o));
        }
        Op::Sample { view, sampler, at, lod, least, offset, compare } => {
            line!(o, "sample", view, sampler, at[..]);
            match lod {
                Lod::Auto => "auto".put(o),
                Lod::Bias(v) => line!(o, "bias", v),
                Lod::Exact(v) => line!(o, "exact", v),
                Lod::Gradient(x, y) => line!(o, "gradient", x[..], y[..]),
            }
            if let Some(v) = least {
                line!(o, "least", v);
            }
            tail(o, offset, *compare);
        }
        Op::Gather { view, sampler, at, channel, offset, compare } => {
            line!(o, "gather", view, sampler, at[..], u32::from(*channel));
            tail(o, offset, *compare);
        }
        Op::Fetch { view, at, lod, sample } => line!(o, "fetch", view, at[..], lod, sample),
        Op::Write { view, at, values } => line!(o, "write", view, at[..], values[..]),
        Op::AtomicTexel { op, view, at, value, compare } => {
            line!(o, "atomic_texel", op.name(), view, at[..], value);
            compare.iter().for_each(|c| c.put(o));
        }
        Op::Counter { view, add } => line!(o, "counter", if *add { "up" } else { "down" }, view),
        Op::Size { view, lod } => line!(o, "size", view, lod),
        Op::LodOf { view, sampler, at, slopes } => {
            line!(o, "lod_of", view, sampler, at[..]);
            if let Some([x, y]) = slopes {
                line!(o, "slopes", x[..], y[..]);
            }
        }
        Op::Slope { y, fine, value } => line!(o, "slope", if *y { "y" } else { "x" }, if *fine { "fine" } else { "coarse" }, value),
        Op::Barrier { group, memory } => line!(o, "barrier", if *group { "group" } else { "alone" }, if *memory { "memory" } else { "nothing" }),
        Op::Discard(on) => line!(o, "discard", on),
        Op::If { on, then, other } => {
            line!(o, "if", on, then.0, "{\n");
            block(o, s, *then, depth + 1);
            indent(o, depth);
            o.push('}');
            if let Some(b) = other {
                line!(o, "else", b.0, "{\n");
                block(o, s, *b, depth + 1);
                indent(o, depth);
                o.push('}');
            }
        }
        Op::Loop(b) => {
            line!(o, "loop", b.0, "{\n");
            block(o, s, *b, depth + 1);
            indent(o, depth);
            o.push('}');
        }
        Op::Break => "break".put(o),
        Op::Continue => "continue".put(o),
        Op::Return => "return".put(o),
    }
}

// ---------------------------------------------------------------- reading ----

type Bad = &'static str;

struct Reader<'a> {
    rest: &'a str,
    values: Vec<Option<Type>>,
    blocks: Vec<Option<Vec<Inst>>>,
}

fn number(word: &str) -> Result<u32, Bad> {
    if word.bytes().all(|b| b.is_ascii_digit()) { word.parse().map_err(|_| "a number is too large") } else { Err("a number is missing") }
}

/// A number behind a letter or word.
fn after(word: &str, prefix: &str, or: Bad) -> Result<u32, Bad> {
    word.strip_prefix(prefix).and_then(|n| number(n).ok()).ok_or(or)
}

fn component(word: &str) -> Result<u32, Bad> {
    if word.len() == 1 { COMPONENTS.find(word).map(|c| c as u32).ok_or("no such component") } else { Err("no such component") }
}

fn value(word: &str) -> Result<Value, Bad> {
    after(word, "v", "a value is missing").map(Value)
}

fn read_constant(t: Type, w: &str) -> Result<u64, Bad> {
    const BAD: Bad = "a constant is not of its type";
    if let Some(hex) = w.strip_prefix("0x") {
        return if hex.starts_with('+') { Err(BAD) } else { u64::from_str_radix(hex, 16).map_err(|_| BAD) };
    }
    match t {
        Type::Bool => match w {
            "false" => Some(0),
            "true" => Some(1),
            _ => None,
        },
        Type::I32 => w.parse::<i32>().ok().map(|v| u64::from(v as u32)),
        Type::I64 => w.parse::<i64>().ok().map(|v| v as u64),
        Type::F32 => w.parse::<f32>().ok().map(|v| u64::from(v.to_bits())),
        Type::F64 => w.parse::<f64>().ok().map(f64::to_bits),
    }
    .ok_or(BAD)
}

impl<'a> Reader<'a> {
    fn peek(&mut self) -> &'a str {
        loop {
            self.rest = self.rest.trim_ascii_start();
            match self.rest.strip_prefix('#') {
                Some(r) => self.rest = r.find('\n').map_or("", |e| &r[e..]),
                None => break,
            }
        }
        let end = self.rest.find(|c: char| c.is_ascii_whitespace() || c == '#').unwrap_or(self.rest.len());
        &self.rest[..end]
    }

    fn word(&mut self) -> Result<&'a str, Bad> {
        let w = self.peek();
        self.rest = &self.rest[w.len()..];
        if w.is_empty() { Err("the text ends too early") } else { Ok(w) }
    }

    /// Takes the next word if it is this one.
    fn took(&mut self, w: &str) -> bool {
        let is = self.peek() == w;
        if is {
            self.rest = &self.rest[w.len()..];
        }
        is
    }

    fn expect(&mut self, w: &str, or: Bad) -> Result<(), Bad> {
        if self.took(w) { Ok(()) } else { Err(or) }
    }

    fn name<T: Name>(&mut self, or: Bad) -> Result<T, Bad> {
        T::named(self.word()?).ok_or(or)
    }

    fn number(&mut self) -> Result<u32, Bad> {
        number(self.word()?)
    }

    fn value(&mut self) -> Result<Value, Bad> {
        value(self.word()?)
    }

    fn values<const N: usize>(&mut self) -> Result<[Value; N], Bad> {
        let mut v = [Value(0); N];
        for x in &mut v {
            *x = self.value()?;
        }
        Ok(v)
    }

    fn compare_value(&mut self, op: AtomicOp) -> Result<Option<Value>, Bad> {
        if op == AtomicOp::CompareSwap { self.value().map(Some) } else { Ok(None) }
    }

    fn bound(&mut self) -> Result<Bound, Bad> {
        let w = self.word()?;
        Self::bound_of(w)
    }

    fn bound_of(w: &str) -> Result<Bound, Bad> {
        const BAD: Bad = "a view is written t0[v1]";
        let (table, index) = w.strip_suffix(']').and_then(|w| w.split_once('[')).ok_or(BAD)?;
        let plain = index.strip_suffix('*');
        Ok(Bound { table: after(table, "t", BAD)?, index: value(plain.unwrap_or(index))?, varies: plain.is_some() })
    }

    fn place(&mut self) -> Result<Place, Bad> {
        Ok(match self.word()? {
            "shared" => Place::Shared,
            "scratch" => Place::Scratch,
            w if w.starts_with("root") => Place::Root(after(w, "root", "a place is unknown")?),
            w => Place::View(Self::bound_of(w)?),
        })
    }

    fn tail(&mut self) -> Result<([i8; 3], Option<Value>), Bad> {
        let mut offset = [0; 3];
        if self.took("offset") {
            for o in &mut offset {
                *o = self.word()?.parse().map_err(|_| "an offset is no small number")?;
            }
        }
        Ok((offset, if self.took("compare") { Some(self.value()?) } else { None }))
    }

    fn declare(&mut self, i: u32, t: Type) -> Result<(), Bad> {
        let i = i as usize;
        if i >= VALUES {
            return Err("too many values");
        }
        if self.values.len() <= i {
            self.values.resize(i + 1, None);
        }
        if self.values[i].replace(t).is_some() { Err("a value is made twice") } else { Ok(()) }
    }

    /// A block, from its number on.
    fn block(&mut self, depth: usize) -> Result<Block, Bad> {
        let n = self.number()?;
        let i = n as usize;
        if i >= BLOCKS || depth > DEPTH {
            return Err("too many blocks");
        }
        self.expect("{", "a block starts with {")?;
        let mut list = Vec::new();
        while !self.took("}") {
            list.push(self.inst(depth)?);
        }
        if self.blocks.len() <= i {
            self.blocks.resize(i + 1, None);
        }
        if self.blocks[i].replace(list).is_some() { Err("a block has two texts") } else { Ok(Block(n)) }
    }

    fn inst(&mut self, depth: usize) -> Result<Inst, Bad> {
        let mut w = self.word()?;
        let (mut first, mut count, mut t) = (0, 0, Type::I32);
        if let Some(n) = w.strip_prefix('v').and_then(|n| number(n).ok()) {
            first = n;
            while !self.took("=") {
                t = self.name("a type is unknown")?;
                if count == 4 {
                    return Err("an instruction makes another number of values");
                }
                self.declare(first.checked_add(count).ok_or("too many values")?, t)?;
                count += 1;
            }
            w = self.word()?;
        }
        Ok(Inst { first: Value(first), count: count as u8, op: self.operation(w, t, depth)? })
    }

    /// `t`: what the instruction gives.
    fn operation(&mut self, w: &str, t: Type, depth: usize) -> Result<Op, Bad> {
        const ATOMIC: Bad = "an atomic operation is unknown";
        Ok(match w {
            "const" => Op::Const(t, read_constant(t, self.word()?)?),
            "select" => {
                let [on, a, b] = self.values()?;
                Op::Select(on, a, b)
            }
            "convert" => Op::Convert(self.name("a conversion is unknown")?, t, self.value()?),
            "input" => Op::Input { slot: self.number()?, component: component(self.word()?)? },
            "output" => Op::Output { slot: self.number()?, component: component(self.word()?)?, value: self.value()? },
            "input_of" => Op::InputOf { vertex: self.value()?, slot: self.number()?, component: component(self.word()?)? },
            "point_of" => Op::PointOf { point: self.value()?, slot: self.number()?, component: component(self.word()?)? },
            "input_at" => {
                let (slot, component) = (self.number()?, component(self.word()?)?);
                let at = match self.word()? {
                    "centroid" => At::Centroid,
                    "sample" => At::Sample(self.value()?),
                    "offset" => At::Offset(self.value()?, self.value()?),
                    "vertex" => At::Vertex(self.small()?),
                    _ => return Err("an input is taken at the centroid, a sample, an offset or a vertex"),
                };
                Op::InputAt { slot, component, at }
            }
            "emit" => Op::Emit(self.small()?),
            "cut" => Op::Cut(self.small()?),
            "samples" => Op::Samples { view: if self.took("targets") { None } else { Some(self.bound()?) } },
            "ballot" => Op::Ballot(self.value()?),
            "read_lane" => Op::ReadLane { value: self.value()?, lane: self.value()? },
            "system" => Op::System(self.name("a system value is unknown")?),
            "root" => Op::RootWord(self.number()?),
            "get" => Op::Get(self.var()?),
            "set" => Op::Set(self.var()?, self.value()?),
            "load" => Op::Load { from: self.place()?, at: self.value()? },
            "store" => {
                let (to, at) = (self.place()?, self.value()?);
                let count = self.number()?.try_into().map_err(|_| "one to four values are stored")?;
                Op::Store { to, at, values: self.values()?, count }
            }
            "atomic" => {
                let op = self.name(ATOMIC)?;
                Op::Atomic { op, on: self.place()?, at: self.value()?, value: self.value()?, compare: self.compare_value(op)? }
            }
            "sample" => {
                let (view, sampler, at) = (self.bound()?, self.bound()?, self.values()?);
                let lod = match self.word()? {
                    "auto" => Lod::Auto,
                    "bias" => Lod::Bias(self.value()?),
                    "exact" => Lod::Exact(self.value()?),
                    "gradient" => Lod::Gradient(self.values()?, self.values()?),
                    _ => return Err("a sample chooses its mip: auto, bias, exact or gradient"),
                };
                let least = if self.took("least") { Some(self.value()?) } else { None };
                let (offset, compare) = self.tail()?;
                Op::Sample { view, sampler, at, lod, least, offset, compare }
            }
            "gather" => {
                let (view, sampler, at) = (self.bound()?, self.bound()?, self.values()?);
                let channel = self.number()?.try_into().map_err(|_| "no such channel")?;
                let (offset, compare) = self.tail()?;
                Op::Gather { view, sampler, at, channel, offset, compare }
            }
            "fetch" => Op::Fetch { view: self.bound()?, at: self.values()?, lod: self.value()?, sample: self.value()? },
            "write" => Op::Write { view: self.bound()?, at: self.values()?, values: self.values()? },
            "atomic_texel" => {
                let op = self.name(ATOMIC)?;
                Op::AtomicTexel { op, view: self.bound()?, at: self.values()?, value: self.value()?, compare: self.compare_value(op)? }
            }
            "counter" => Op::Counter { add: self.either("up", "down")?, view: self.bound()? },
            "size" => Op::Size { view: self.bound()?, lod: self.value()? },
            "lod_of" => {
                let (view, sampler, at) = (self.bound()?, self.bound()?, self.values()?);
                Op::LodOf { view, sampler, at, slopes: if self.took("slopes") { Some([self.values()?, self.values()?]) } else { None } }
            }
            "slope" => Op::Slope { y: self.either("y", "x")?, fine: self.either("fine", "coarse")?, value: self.value()? },
            "barrier" => Op::Barrier { group: self.either("group", "alone")?, memory: self.either("memory", "nothing")? },
            "discard" => Op::Discard(self.value()?),
            "if" => {
                let (on, then) = (self.value()?, self.block(depth + 1)?);
                Op::If { on, then, other: if self.took("else") { Some(self.block(depth + 1)?) } else { None } }
            }
            "loop" => Op::Loop(self.block(depth + 1)?),
            "break" => Op::Break,
            "continue" => Op::Continue,
            "return" => Op::Return,
            _ => {
                if let Some(op) = Un::named(w) {
                    Op::Unary(op, self.value()?)
                } else if let Some(op) = Bin::named(w) {
                    Op::Binary(op, self.value()?, self.value()?)
                } else if let Some(op) = Cmp::named(w) {
                    Op::Compare(op, self.value()?, self.value()?)
                } else if let Some(op) = Tri::named(w) {
                    Op::Ternary(op, self.value()?, self.value()?, self.value()?)
                } else {
                    return Err("an operation is unknown");
                }
            }
        })
    }

    fn small(&mut self) -> Result<u8, Bad> {
        self.number()?.try_into().map_err(|_| "a number is too large")
    }

    /// The slots of control points, once a shape that has them is known.
    fn points(s: &mut Shader) -> Result<&mut Vec<Io>, Bad> {
        match &mut s.shape {
            Shape::Patch { points, .. } | Shape::Domain { points, .. } => Ok(points),
            _ => Err("only a patch and a domain shader have control points"),
        }
    }

    fn var(&mut self) -> Result<Var, Bad> {
        after(self.word()?, "x", "a variable is missing").map(Var)
    }

    fn either(&mut self, yes: &str, no: &str) -> Result<bool, Bad> {
        match self.word()? {
            w if w == yes => Ok(true),
            w if w == no => Ok(false),
            _ => Err("a word is unknown"),
        }
    }

    fn slot(&mut self, list: &mut Vec<Io>) -> Result<(), Bad> {
        if self.number()? as usize != list.len() || list.len() >= 4 * SLOTS {
            return Err("slots come in order, and not too many");
        }
        let mut mask = 0;
        let components = self.word()?;
        for c in components.chars().filter(|_| components != "-") {
            mask |= 1 << COMPONENTS.find(c).ok_or("no such component")?;
        }
        let kind = self.name("a way to interpolate is unknown")?;
        let system = Sys::named(self.peek());
        if system.is_some() {
            self.word()?;
        }
        list.push(Io { mask, kind, system });
        Ok(())
    }

    fn shader(&mut self) -> Result<Shader, Bad> {
        self.expect("shader", "a text starts with `shader`")?;
        let mut s = Shader { stage: self.name("a kind of shader is unknown")?, values: Vec::new(), vars: Vec::new(), blocks: Vec::new(), inputs: Vec::new(), outputs: Vec::new(), group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None };
        while self.peek() != "0" {
            match self.word()? {
                "group" => s.group = [self.number()?, self.number()?, self.number()?],
                "shared" => s.shared = self.number()?,
                "scratch" => s.scratch = self.number()?,
                "early" => s.early = true,
                "per_sample" => s.per_sample = true,
                "geometry" => {
                    let input = match self.word()? {
                        "point" => Primitive::Point,
                        "line" => Primitive::Line,
                        "triangle" => Primitive::Triangle,
                        "line_adjacent" => Primitive::LineAdjacent,
                        "triangle_adjacent" => Primitive::TriangleAdjacent,
                        "patch" => Primitive::Patch(self.small()?),
                        _ => return Err("a primitive is unknown"),
                    };
                    s.shape = Shape::Geometry { input, output: self.name("a topology is unknown")?, most: self.number()?, instances: self.number()? };
                }
                "hull" => {
                    let (input, output) = (self.small()?, self.small()?);
                    let tess = Tess { domain: self.name("a domain is unknown")?, partition: self.name("a partition is unknown")?, output: self.name("a kind of output is unknown")?, most: self.word()?.parse().map_err(|_| "a factor is no number")? };
                    s.shape = Shape::Hull { input, output, tess };
                }
                "patch" => s.shape = Shape::Patch { input: self.small()?, output: self.small()?, points: Vec::new() },
                "domain" => s.shape = Shape::Domain { domain: self.name("a domain is unknown")?, count: self.small()?, points: Vec::new() },
                "point" => self.slot(Self::points(&mut s)?)?,
                "in" => self.slot(&mut s.inputs)?,
                "out" => self.slot(&mut s.outputs)?,
                "var" => s.vars.push(self.name("a type is unknown")?),
                "unused" => {
                    let v = self.value()?;
                    let t = self.name("a type is unknown")?;
                    self.declare(v.0, t)?;
                }
                _ => return Err("a line before the first block is unknown"),
            }
        }
        self.block(0)?;
        if !self.peek().is_empty() {
            return Err("text after the first block");
        }
        s.values = self.values.iter().copied().collect::<Option<_>>().ok_or("a value is not declared")?;
        s.blocks = core::mem::take(&mut self.blocks).into_iter().collect::<Option<_>>().ok_or("a block is missing")?;
        Ok(s)
    }
}

/// The shader a text describes, if it is a valid one.
pub fn read(text: &str) -> Result<Shader, Error> {
    let s = Reader { rest: text, values: Vec::new(), blocks: Vec::new() }.shader().map_err(Error::Shader)?;
    check(&s)?;
    Ok(s)
}
