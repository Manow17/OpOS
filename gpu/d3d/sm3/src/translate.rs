//! From instructions to the shared form: registers, flow, and what goes in
//! and out. `alu.rs` and `texture.rs` have the instructions themselves.
//!
//! A register is four variables. Subroutines are written out where they are
//! called. Registers addressed by `a0` or `aL` lie in the lane's scratch,
//! but for the constants, which are in memory anyway.

use crate::{Linked, Program};
use crate::bind::{self, Numbers, Texture};
use crate::check::{Facts, INPUTS, OUTPUTS};
use crate::code::{Code, Four};
use crate::decode::*;
use crate::ends::{COLORS, COORDINATES, FOG, Inputs, Vertex, semantic};
use crate::op::Op;
use crate::refused::Reason;
use crate::state::*;
use alloc::vec::Vec;
use core::array::from_fn;
use core::cell::RefCell;
use core::mem::offset_of;
use core::ops::Range;
use opos_gputypes::front::{Places, Refused};
use opos_gputypes::shader::{self, Bin, Cmp, Conv, Place, Stage, Type, Un, Value, Var};
use opos_shader::Builder;

/// Instructions at most, subroutines written out.
const MOST: usize = 1 << 14;
/// Rounds of a loop at most, as Direct3D has it.
const ROUNDS: i32 = 255;

/// What an instruction makes: only the components it writes.
pub type Made = [Option<Value>; 4];

pub struct Translator<'a> {
    pub program: &'a Listing,
    pub facts: &'a Facts,
    pub constants: Numbers,
    pub state: Numbers,
    pub textures: [Option<Texture>; 16],
    pub key: PixelKey,
    homes: Vec<((File, u16), [Var; 4])>,
    loops: Vec<Var>,
    /// v#, and t#: before model 1.4 as they came, not as they are now.
    inputs: [[[Option<Value>; 4]; INPUTS]; 2],
    /// Where v# and o# lie in the scratch, when they are addressed.
    scratch: [Option<u32>; 2],
    left: usize,
}

/// Whether what follows in a block still runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Goes,
    Ended,
}

impl Translator<'_> {
    fn home(&mut self, b: &mut Builder, file: File, number: u16) -> [Var; 4] {
        if let Some(h) = self.homes.iter().find(|h| h.0 == (file, number)) {
            return h.1;
        }
        let t = match file {
            File::Address => Type::I32,
            File::Predicate => Type::Bool,
            _ => Type::F32,
        };
        let vars = from_fn(|_| b.var(t));
        self.homes.push(((file, number), vars));
        vars
    }

    /// Where a register's variables are, if anything ever used them.
    fn known(&self, file: File, number: u16) -> Option<[Var; 4]> {
        self.homes.iter().find(|h| h.0 == (file, number)).map(|h| h.1)
    }

    // ------------------------------------------------------- operands ----

    /// A register's number, with what is added to it.
    fn index(&mut self, b: &mut Builder, number: u16, r: Relative) -> Value {
        let by = match (r.file, self.loops.last()) {
            (File::Loop, Some(&v)) => b.get(v),
            (File::Loop, None) => b.i32(0),
            _ => {
                let a = self.home(b, File::Address, 0);
                b.get(a[usize::from(r.component)])
            }
        };
        let number = b.i32(number.into());
        b.bin(Bin::Add, by, number)
    }

    /// `at` where it is one of `count` registers, else 0; and whether it is.
    fn bounded(b: &mut Builder, at: Value, count: usize) -> (Value, Value) {
        let (count, zero) = (b.i32(count as i32), b.i32(0));
        let inside = b.cmp(Cmp::LtU, at, count);
        (b.select(inside, at, zero), inside)
    }

    fn constant(&mut self, b: &mut Builder, s: &Src, c: usize) -> Value {
        let Some(r) = s.relative else {
            // Pixel shaders 1 hold them to -1 and 1.
            let held = self.program.stage == Stage::Pixel && self.program.model < 0x20;
            if let Some(v) = self.facts.float(s.number.into()) {
                let v = f32::from_bits(v[c]);
                return b.f32(if held { v.clamp(-1.0, 1.0) } else { v });
            }
            let v = self.constants.load(b, 16 * usize::from(s.number) + 4 * c, 1)[0];
            if !held {
                return v;
            }
            let (least, most) = (b.f32(-1.0), b.f32(1.0));
            let v = b.bin(Bin::Max, v, least);
            return b.bin(Bin::Min, v, most);
        };
        let at = self.index(b, s.number, r);
        let count = if self.program.stage == Stage::Vertex { 256 } else { 224 };
        // Outside of them all is 0, as the PC's GPU and WARP have it.
        let (at, inside) = Self::bounded(b, at, count);
        let four = b.i32(4);
        let byte = b.bin(Bin::Shl, at, four);
        let byte = if c == 0 { byte } else { let more = b.i32(4 * c as i32); b.bin(Bin::Add, byte, more) };
        let v = self.constants.at(b, byte, 16 * count as u32);
        let zero = b.zero();
        b.select(inside, v, zero)
    }

    fn addressed(&mut self, b: &mut Builder, first: u32, s: &Src, c: usize) -> Value {
        let at = match s.relative {
            Some(r) => self.index(b, s.number, r),
            None => b.i32(s.number.into()),
        };
        let (at, inside) = Self::bounded(b, at, INPUTS);
        let byte = Self::byte(b, first, at, c);
        let [v, ..] = b.op_as(Type::F32, 1, shader::Op::Load { from: Place::Scratch, at: byte });
        let zero = b.zero();
        b.select(inside, v, zero)
    }

    fn byte(b: &mut Builder, first: u32, at: Value, c: usize) -> Value {
        let (four, first) = (b.i32(4), b.i32(first as i32 + 4 * c as i32));
        let byte = b.bin(Bin::Shl, at, four);
        b.bin(Bin::Add, byte, first)
    }

    /// Component `c` of a register as it is.
    fn raw(&mut self, b: &mut Builder, s: &Src, c: usize) -> Value {
        match s.file {
            File::Const => self.constant(b, s, c),
            File::Input => match self.scratch[0] {
                Some(first) if s.relative.is_some() => self.addressed(b, first, s, c),
                _ => self.inputs[0][usize::from(s.number)][c].unwrap_or_else(|| b.zero()),
            },
            File::Texture if self.program.model >= 0x14 => self.coordinate(b, s.number.into(), c),
            File::Misc if s.number == 0 => self.position(b, c),
            File::Misc => {
                let front = b.one(shader::Op::System(shader::SysValue::FrontFace));
                let (one, other) = (b.f32(1.0), b.f32(-1.0));
                b.select(front, one, other)
            }
            _ => {
                let home = self.home(b, s.file, s.number);
                b.get(home[c])
            }
        }
    }

    /// vPos: whole numbers at the centres of pixels.
    fn position(&mut self, b: &mut Builder, c: usize) -> Value {
        match c {
            0 | 1 => {
                let at = b.one(shader::Op::System([shader::SysValue::PositionX, shader::SysValue::PositionY][c]));
                b.un(Un::Floor, at)
            }
            _ => b.zero(),
        }
    }

    /// t# as the vertex shader gave it.
    pub fn coordinate(&mut self, b: &mut Builder, number: usize, c: usize) -> Value {
        self.inputs[1][number][c].unwrap_or_else(|| b.zero())
    }

    /// What the instruction sees as component `i` of an operand.
    pub fn src(&mut self, b: &mut Builder, s: &Src, i: usize) -> Value {
        let c = s.component(i);
        let v = self.raw(b, s, c);
        match s.modifier {
            Modifier::None | Modifier::Not => v,
            Modifier::Neg => b.un(Un::Neg, v),
            Modifier::Abs => b.un(Un::Abs, v),
            Modifier::AbsNeg => {
                let v = b.un(Un::Abs, v);
                b.un(Un::Neg, v)
            }
            Modifier::Bias => b.plus(v, -0.5),
            Modifier::BiasNeg => {
                let v = b.plus(v, -0.5);
                b.un(Un::Neg, v)
            }
            Modifier::Sign | Modifier::SignNeg => {
                let v = b.plus(v, -0.5);
                b.times(v, if s.modifier == Modifier::Sign { 2.0 } else { -2.0 })
            }
            Modifier::Comp => b.rest(v),
            Modifier::X2 => b.times(v, 2.0),
            Modifier::X2Neg => b.times(v, -2.0),
            Modifier::Dz | Modifier::Dw => {
                let by = self.raw(b, s, if s.modifier == Modifier::Dz { 2 } else { 3 });
                if i < 2 { b.bin(Bin::Div, v, by) } else { v }
            }
        }
    }

    pub fn src4(&mut self, b: &mut Builder, s: &Src) -> Four {
        from_fn(|i| self.src(b, s, i))
    }

    /// Component `i` of the predicate as an operand names it.
    fn predicate(&mut self, b: &mut Builder, s: &Src, i: usize) -> Value {
        let home = self.home(b, File::Predicate, 0);
        let v = b.get(home[s.component(i)]);
        if s.modifier == Modifier::Not { b.un(Un::Not, v) } else { v }
    }

    /// Whether a boolean constant or the predicate holds.
    fn truth(&mut self, b: &mut Builder, s: &Src) -> Value {
        if s.file == File::Predicate {
            return self.predicate(b, s, 0);
        }
        let not = s.modifier == Modifier::Not;
        if let Some(v) = self.facts.bools[usize::from(s.number)] {
            return b.bool(v != not);
        }
        let at = if self.program.stage == Stage::Vertex { offset_of!(VertexConstants, bools) } else { offset_of!(PixelConstants, bools) };
        let bits = self.constants.whole(b, at);
        let (bit, zero) = (b.i32(1 << s.number), b.i32(0));
        let on = b.bin(Bin::And, bits, bit);
        b.cmp(if not { Cmp::Eq } else { Cmp::Ne }, on, zero)
    }

    /// Component `c` of an integer constant.
    fn int(&mut self, b: &mut Builder, s: &Src, c: usize) -> Value {
        if let Some(v) = self.facts.ints[usize::from(s.number)] {
            return b.i32(v[c]);
        }
        let first = if self.program.stage == Stage::Vertex { offset_of!(VertexConstants, ints) } else { offset_of!(PixelConstants, ints) };
        self.constants.whole(b, first + 16 * usize::from(s.number) + 4 * c)
    }

    // -------------------------------------------------------- results ----

    fn store(&mut self, b: &mut Builder, i: &Inst, made: Made) {
        let Some(d) = &i.dst else { return };
        let floats = !matches!(d.file, File::Address | File::Predicate);
        for (c, v) in made.into_iter().enumerate() {
            let Some(mut v) = v.filter(|_| d.mask >> c & 1 != 0) else { continue };
            if floats && d.shift != 0 {
                v = b.times(v, if d.shift > 0 { f32::from(1i8 << d.shift) } else { 1.0 / f32::from(1i8 << -d.shift) });
            }
            if floats && d.saturate {
                v = b.saturate(v);
            }
            // Written once the predicate says so.
            let on = i.predicate.as_ref().map(|p| self.predicate(b, p, c));
            if let (File::Output, Some(first)) = (d.file, self.scratch[1]) {
                let at = match d.relative {
                    Some(r) => self.index(b, d.number, r),
                    None => b.i32(d.number.into()),
                };
                let (at, inside) = Self::bounded(b, at, OUTPUTS);
                let byte = Self::byte(b, first, at, c);
                let on = on.map_or(inside, |on| b.bin(Bin::And, on, inside));
                let [old, ..] = b.op_as(Type::F32, 1, shader::Op::Load { from: Place::Scratch, at: byte });
                let v = b.select(on, v, old);
                b.op(0, shader::Op::Store { to: Place::Scratch, at: byte, values: [v; 4], count: 1 });
                continue;
            }
            let var = self.home(b, d.file, d.number)[c];
            if let Some(on) = on {
                let old = b.get(var);
                v = b.select(on, v, old);
            }
            b.set(var, v);
        }
    }

    pub fn set_depth(&mut self, b: &mut Builder, v: Value) {
        let home = self.home(b, File::DepthOut, 0);
        b.set(home[0], v);
    }

    // ----------------------------------------------------------- flow ----

    /// The instruction that ends the block opened at `at`, and its `else`.
    fn end(&self, at: usize) -> (Option<usize>, usize) {
        let (mut depth, mut other) = (0, None);
        for (n, i) in self.program.code.iter().enumerate().skip(at) {
            match i.op {
                op if op.opens() => depth += 1,
                Op::Else if depth == 1 => other = Some(n),
                Op::EndIf | Op::EndLoop | Op::EndRep => {
                    depth -= 1;
                    if depth == 0 {
                        return (other, n);
                    }
                }
                _ => {}
            }
        }
        (other, self.program.code.len())
    }

    fn when(&mut self, b: &mut Builder, on: Value, then: Range<usize>, other: Option<Range<usize>>) -> Result<(), Refused> {
        let me = RefCell::new((self, Ok(())));
        let run = |b: &mut Builder, r: Range<usize>| {
            let (me, so_far) = &mut *me.borrow_mut();
            if so_far.is_ok() {
                *so_far = me.block(b, r).map(drop);
            }
        };
        let mut second = |b: &mut Builder| run(b, other.clone().unwrap_or(0..0));
        let second = other.is_some().then_some(&mut second as &mut dyn FnMut(&mut Builder));
        b.when(on, &mut |b| run(b, then.clone()), second);
        me.into_inner().1
    }

    /// `loop` and `rep`: so many rounds, and `aL` goes from a start by a step.
    fn turn(&mut self, b: &mut Builder, count: Value, steps: Option<[Value; 2]>, body: Range<usize>) -> Result<(), Refused> {
        let most = b.i32(ROUNDS);
        let count = b.bin(Bin::Min, count, most);
        let left = b.var(Type::I32);
        b.set(left, count);
        if let Some([start, _]) = steps {
            let al = b.var(Type::I32);
            b.set(al, start);
            self.loops.push(al);
        }
        let mut result = Ok(());
        b.repeat(&mut |b| {
            let (now, zero) = (b.get(left), b.i32(0));
            let over = b.cmp(Cmp::Le, now, zero);
            b.when(over, &mut |b| { b.op(0, shader::Op::Break); }, None);
            let one = b.i32(-1);
            let next = b.bin(Bin::Add, now, one);
            b.set(left, next);
            result = self.block(b, body.clone()).map(|after| {
                if let (After::Goes, Some([_, step]), Some(&al)) = (after, steps, self.loops.last()) {
                    let now = b.get(al);
                    let next = b.bin(Bin::Add, now, step);
                    b.set(al, next);
                }
            });
        });
        if steps.is_some() {
            self.loops.pop();
        }
        result
    }

    fn call(&mut self, b: &mut Builder, label: &Src) -> Result<(), Refused> {
        let first = self.facts.label(label.number).ok_or(Reason::Label)?;
        let length = self.program.code[first..].iter().position(|i| i.op == Op::Ret).unwrap_or(0);
        self.block(b, first..first + length).map(drop)
    }

    fn block(&mut self, b: &mut Builder, r: Range<usize>) -> Result<After, Refused> {
        let program = self.program;
        let mut at = r.start;
        while at < r.end {
            let i = &program.code[at];
            self.left = self.left.checked_sub(1).ok_or(Reason::Large)?;
            let mut next = at + 1;
            match i.op {
                Op::If | Op::IfC => {
                    let on = if i.op == Op::If { self.truth(b, &i.src[0]) } else { self.compare(b, i, 0) };
                    let (other, end) = self.end(at);
                    self.when(b, on, at + 1..other.unwrap_or(end), other.map(|o| o + 1..end))?;
                    next = end + 1;
                }
                Op::Loop | Op::Rep => {
                    let (_, end) = self.end(at);
                    let by = i.src[i.src.len() - 1];
                    let count = self.int(b, &by, 0);
                    let steps = (i.op == Op::Loop).then(|| [1, 2].map(|c| self.int(b, &by, c)));
                    self.turn(b, count, steps, at + 1..end)?;
                    next = end + 1;
                }
                Op::Call => self.call(b, &i.src[0])?,
                Op::CallNz => {
                    let on = self.truth(b, &i.src[1]);
                    let mut result = Ok(());
                    b.when(on, &mut |b| result = self.call(b, &i.src[0]), None);
                    result?;
                }
                Op::Break => {
                    b.op(0, shader::Op::Break);
                    return Ok(After::Ended);
                }
                Op::BreakC | Op::BreakP => {
                    let on = if i.op == Op::BreakP { self.predicate(b, &i.src[0], 0) } else { self.compare(b, i, 0) };
                    b.when(on, &mut |b| { b.op(0, shader::Op::Break); }, None);
                }
                Op::Phase | Op::Nop | Op::Dcl | Op::Def | Op::DefI | Op::DefB | Op::Label | Op::Ret => {}
                Op::Else | Op::EndIf | Op::EndLoop | Op::EndRep => {}
                _ => {
                    // Two that run together both read before either writes.
                    let pair = program.code.get(next).filter(|p| p.together && next < r.end);
                    let first = self.make(b, i);
                    let second = pair.map(|p| self.make(b, p));
                    self.store(b, i, first);
                    if let (Some(p), Some(second)) = (pair, second) {
                        self.store(b, p, second);
                        next += 1;
                    }
                }
            }
            at = next;
        }
        Ok(After::Goes)
    }

    /// Component `c` of the two operands compared as the instruction says. The
    /// codes 0 and 7 are no comparison: the reference takes them for false, and
    /// each other device for something of its own.
    pub fn compare(&mut self, b: &mut Builder, i: &Inst, c: usize) -> Value {
        let (x, y) = (self.src(b, &i.src[0], c), self.src(b, &i.src[1], c));
        match Comparison::from_code(i.control.into()) {
            Some(Comparison::Gt) => b.cmp(Cmp::Lt, y, x),
            Some(Comparison::Eq) => b.cmp(Cmp::Eq, x, y),
            Some(Comparison::Ge) => b.cmp(Cmp::Le, y, x),
            Some(Comparison::Lt) => b.cmp(Cmp::Lt, x, y),
            Some(Comparison::Ne) => b.cmp(Cmp::Ne, x, y),
            Some(Comparison::Le) => b.cmp(Cmp::Le, x, y),
            None => b.bool(false),
        }
    }

    /// Puts v# into the scratch when they are addressed, and makes room for o#.
    fn spread(&mut self, b: &mut Builder) {
        let mut bytes = 0;
        for (n, relative) in self.facts.relative.into_iter().enumerate() {
            if relative {
                self.scratch[n] = Some(bytes);
                bytes += 16 * INPUTS as u32;
            }
        }
        b.scratch(bytes);
        if let Some(first) = self.scratch[0] {
            for (n, v) in self.inputs[0].into_iter().enumerate() {
                for (c, v) in v.into_iter().enumerate() {
                    let v = v.unwrap_or_else(|| b.zero());
                    let at = b.i32((first as usize + 16 * n + 4 * c) as i32);
                    b.op(0, shader::Op::Store { to: Place::Scratch, at, values: [v; 4], count: 1 });
                }
            }
        }
        if let Some(first) = self.scratch[1] {
            let zero = b.zero();
            for n in 0..OUTPUTS {
                let at = b.i32((first as usize + 16 * n) as i32);
                b.op(0, shader::Op::Store { to: Place::Scratch, at, values: [zero; 4], count: 4 });
            }
        }
    }

    /// What a register holds at the end: the components of `mask`.
    fn result(&mut self, b: &mut Builder, file: File, number: u16, mask: u8) -> Made {
        if let (File::Output, Some(first)) = (file, self.scratch[1]) {
            let at = b.i32(first as i32 + 16 * i32::from(number));
            return b.op_as(Type::F32, 4, shader::Op::Load { from: Place::Scratch, at }).map(Some);
        }
        let home = self.known(file, number);
        from_fn(|c| home.filter(|_| mask >> c & 1 != 0).map(|h| b.get(h[c])))
    }
}

impl Program {
    /// Translates it for a state of the device, its things bound at `places`.
    pub fn translate(&self, state: &State, places: &Places) -> Result<Linked, Refused> {
        let key = match (state, self.listing.stage) {
            (State::Vertex(_), Stage::Vertex) => PixelKey::default(),
            (State::Pixel(k), Stage::Pixel) => *k,
            _ => return Err(Reason::Stage.into()),
        };
        let mut textures = [None; 16];
        for (n, t) in textures.iter_mut().enumerate().filter(|(n, _)| self.checked.samples >> n & 1 != 0) {
            *t = Some(bind::texture(places, n as u32)?);
        }
        let mut t = Translator {
            program: &self.listing,
            facts: &self.checked,
            constants: bind::numbers(places, bind::CONSTANTS)?,
            state: bind::numbers(places, bind::STATE)?,
            textures,
            key,
            homes: Vec::new(),
            loops: Vec::new(),
            inputs: [[[None; 4]; INPUTS]; 2],
            scratch: [None; 2],
            left: MOST,
        };
        match state {
            State::Vertex(key) => t.vertex(key),
            State::Pixel(_) => t.pixel(),
        }
    }
}

// ------------------------------------------------------------ vertices ----

/// Component `c` of an element as Direct3D 9 gives it to the shader.
pub fn fetched(b: &mut Builder, slot: u32, c: u32, how: Fetch) -> Value {
    let bits = |b: &mut Builder, c: u32| {
        let v = b.input(slot, c, shader::Interpolate::Flat);
        b.convert(Conv::Bits, Type::I32, v)
    };
    match how {
        Fetch::Float => b.input(slot, c, shader::Interpolate::Flat),
        Fetch::Uint => {
            let v = bits(b, c);
            b.convert(Conv::UintToFloat, Type::F32, v)
        }
        // SHORT2 has a whole number 1 in w, as Rg16Sint gives it.
        Fetch::Sint => {
            let v = bits(b, c);
            b.convert(Conv::IntToFloat, Type::F32, v)
        }
        Fetch::Missing => b.f32(if c == 3 { 1.0 } else { 0.0 }),
        Fetch::Udec3 | Fetch::Dec3n if c == 3 => b.f32(1.0),
        Fetch::Udec3 | Fetch::Dec3n => {
            let v = bits(b, 0);
            let (first, width) = (b.i32(10 * c as i32), b.i32(10));
            if how == Fetch::Udec3 {
                let v = b.tri(shader::Tri::BitsU, v, first, width);
                return b.convert(Conv::UintToFloat, Type::F32, v);
            }
            let v = b.tri(shader::Tri::Bits, v, first, width);
            let v = b.convert(Conv::IntToFloat, Type::F32, v);
            let most = b.f32(511.0);
            let v = b.bin(Bin::Div, v, most);
            let least = b.f32(-1.0);
            b.bin(Bin::Max, v, least)
        }
    }
}

impl Translator<'_> {
    fn vertex(&mut self, key: &VertexKey) -> Result<Linked, Refused> {
        let mut b = Builder::new(Stage::Vertex);
        for n in 0..INPUTS {
            let known = self.facts.inputs.iter().any(|d| usize::from(d.register) == n);
            let mask = if self.facts.relative[0] && known { 15 } else { self.facts.reads[0][n] };
            for c in (0..4).filter(|c| mask >> c & 1 != 0) {
                self.inputs[0][n][c] = Some(fetched(&mut b, n as u32, c as u32, key.fetch[n]));
            }
        }
        self.spread(&mut b);
        self.block(&mut b, 0..self.facts.main)?;
        let made = if self.program.model >= 0x30 { self.named(&mut b) } else { self.numbered(&mut b) };
        let handed = made.finish(&mut b, &self.state, key);
        Linked::new(b, &handed)
    }

    /// What a vertex shader 3.0 made: its outputs have semantics.
    fn named(&mut self, b: &mut Builder) -> Vertex {
        let mut made = Vertex { position: [b.zero(); 4], size: None, varyings: Vec::new(), distances: None };
        for d in &self.facts.outputs {
            let v = self.result(b, File::Output, d.register, d.mask);
            match d.semantic {
                Semantic { usage: Usage::Position, index: 0 } => made.position = v.map(|v| v.unwrap_or_else(|| b.zero())),
                Semantic { usage: Usage::PointSize, .. } => made.size = v.into_iter().flatten().next(),
                _ => {}
            }
            made.varyings.push((d.register as u8, d.semantic, v));
        }
        made
    }

    /// What older ones made: their outputs have names.
    fn numbered(&mut self, b: &mut Builder) -> Vertex {
        let mut made = Vertex { position: [b.zero(); 4], size: None, varyings: Vec::new(), distances: None };
        if let Some(home) = self.known(File::RastOut, 0) {
            made.position = home.map(|v| b.get(v));
        }
        let writes = self.facts.writes;
        for n in 0..2 {
            let v = self.result(b, File::AttrOut, n.into(), writes[8 + usize::from(n)]);
            made.varyings.push((COLORS + n, semantic(Usage::Color, n), v.map(|v| v.map(|v| b.saturate(v)))));
        }
        for n in 0..8 {
            let v = self.result(b, File::Output, n.into(), writes[usize::from(n)]);
            made.varyings.push((COORDINATES + n, semantic(Usage::TexCoord, n), v));
        }
        if self.facts.fog {
            let [f, ..] = self.result(b, File::RastOut, 1, 1);
            made.varyings.push((FOG, semantic(Usage::Fog, 0), [f, None, None, None]));
        }
        if self.facts.size {
            [made.size, ..] = self.result(b, File::RastOut, 2, 1);
        }
        made
    }

    // ------------------------------------------------------------ pixels ----

    /// Reads the inputs a pixel shader uses.
    fn interpolated(&mut self, b: &mut Builder, inputs: &mut Inputs) {
        let three = self.program.model >= 0x30;
        for (n, c) in (0..INPUTS).flat_map(|n| (0..4).map(move |c| (n, c))) {
            for (file, usage, first) in [(0, Usage::Color, COLORS), (1, Usage::TexCoord, COORDINATES)] {
                let declared = Facts::declared(&self.facts.inputs, n, c).filter(|d| three || d.semantic.usage == usage);
                let addressed = file == 0 && self.facts.relative[0] && declared.is_some();
                if self.facts.reads[file][n] >> c & 1 == 0 && !addressed {
                    continue;
                }
                let centroid = declared.is_some_and(|d| d.centroid);
                let v = match declared {
                    Some(d) if three => inputs.get(b, n as u8, d.semantic, c, centroid),
                    None if three => b.zero(),
                    _ => inputs.get(b, first + n as u8, semantic(usage, n as u8), c, centroid),
                };
                self.inputs[file][n][c] = Some(if !three && file == 0 { b.saturate(v) } else { v });
            }
        }
    }

    fn pixel(&mut self) -> Result<Linked, Refused> {
        let mut b = Builder::new(Stage::Pixel);
        let key = self.key;
        let mut inputs = Inputs { key: &key, handed: Vec::new() };
        self.interpolated(&mut b, &mut inputs);
        self.spread(&mut b);
        self.block(&mut b, 0..self.facts.main)?;

        let model = self.program.model;
        let (file, count) = if model < 0x20 { (File::Temp, 1) } else { (File::ColorOut, 4) };
        for n in 0..count {
            if file == File::ColorOut && self.facts.writes[usize::from(n)] == 0 {
                continue;
            }
            let home = self.home(&mut b, file, n);
            let mut color = home.map(|v| b.get(v));
            if model < 0x20 {
                color = color.map(|v| b.saturate(v));
            }
            if n == 0 {
                color = inputs.last(&mut b, &self.state, color, model < 0x30);
            }
            for (c, v) in (0..).zip(color) {
                b.output(n.into(), c, None, v);
            }
        }
        if let Some(home) = self.known(File::DepthOut, 0) {
            let v = b.get(home[0]);
            b.output(8, 0, None, v);
        }
        Linked::new(b, &inputs.handed)
    }
}
