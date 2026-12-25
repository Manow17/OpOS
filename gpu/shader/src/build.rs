//! Writing a shader.

use crate::check::{Gives, check, gives};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_gputypes::shader::*;

/// Writes a shader; blocks are closures. Types are checked as it goes: the
/// first mistake is kept, comes out of `finish`, and until then every call
/// still gives values.
pub struct Builder {
    shader: Shader,
    open: Vec<Block>, // the last is written into
    wrong: Option<&'static str>,
}

impl Builder {
    /// A shader without inputs or outputs; a compute group of one thread.
    pub fn new(stage: Stage) -> Builder {
        let shader = Shader { stage, values: Vec::new(), vars: Vec::new(), blocks: vec![Vec::new()], inputs: Vec::new(), outputs: Vec::new(), group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None };
        Builder { shader, open: vec![Block(0)], wrong: None }
    }

    /// The threads of a compute group, and the bytes they share.
    pub fn group(&mut self, threads: [u32; 3], shared: u32) {
        (self.shader.group, self.shader.shared) = (threads, shared);
    }

    /// Bytes of each lane.
    pub fn scratch(&mut self, bytes: u32) {
        self.shader.scratch = bytes;
    }

    /// Tests depth and stencil before the shader, whatever it does.
    pub fn early(&mut self) {
        self.shader.early = true;
    }

    pub fn per_sample(&mut self) {
        self.shader.per_sample = true;
    }

    /// What a geometry, hull or domain shader is.
    pub fn shape(&mut self, shape: Shape) {
        self.shader.shape = shape;
    }

    /// Declares components of an input for `InputOf`, `InputAt` or a domain shader's own.
    pub fn declare(&mut self, slot: u32, mask: u8, kind: Interpolate, system: Option<Sys>) {
        (0..4).filter(|c| mask >> c & 1 == 1).for_each(|c| self.slot(true, slot, c, kind, system));
    }

    fn slot(&mut self, input: bool, slot: u32, component: u32, kind: Interpolate, system: Option<Sys>) {
        let slots = if input { &mut self.shader.inputs } else { &mut self.shader.outputs };
        let i = slot as usize;
        let streams = if self.shader.stage == Stage::Geometry && !input { 4 } else { 1 };
        if i >= streams * crate::check::SLOTS || component > 3 {
            self.wrong.get_or_insert("no such slot");
            return;
        }
        if slots.len() <= i {
            slots.resize(i + 1, Io { mask: 0, kind: Interpolate::Flat, system: None });
        }
        let new = Io { mask: slots[i].mask | 1 << component, kind, system };
        if slots[i].mask != 0 && (slots[i].kind, slots[i].system) != (kind, system) {
            self.wrong.get_or_insert("a slot is declared in two ways");
        }
        slots[i] = new;
    }

    /// An f32; `Conv::Bits` gives the number of an integer one.
    pub fn input(&mut self, slot: u32, component: u32, kind: Interpolate) -> Value {
        self.input_of(slot, component, kind, None)
    }

    /// An input the rasterizer was told by the vertex shader (its layer).
    pub fn input_of(&mut self, slot: u32, component: u32, kind: Interpolate, system: Option<Sys>) -> Value {
        self.slot(true, slot, component, kind, system);
        self.one(Op::Input { slot, component })
    }

    pub fn output(&mut self, slot: u32, component: u32, system: Option<Sys>, value: Value) {
        self.slot(false, slot, component, Interpolate::Flat, system);
        self.op(0, Op::Output { slot, component, value });
    }

    pub fn f32(&mut self, v: f32) -> Value {
        self.one(Op::Const(Type::F32, u64::from(v.to_bits())))
    }

    pub fn i32(&mut self, v: i32) -> Value {
        self.one(Op::Const(Type::I32, u64::from(v as u32)))
    }

    pub fn bool(&mut self, v: bool) -> Value {
        self.one(Op::Const(Type::Bool, u64::from(v)))
    }

    pub fn var(&mut self, t: Type) -> Var {
        self.shader.vars.push(t);
        Var(self.shader.vars.len() as u32 - 1)
    }

    /// The first `count` count, the others repeat the last. What a load gives
    /// is i32, what a texture or an input gives f32; `op_as` says otherwise.
    pub fn op(&mut self, count: u8, op: Op) -> [Value; 4] {
        self.make(None, count, op)
    }

    /// The same where the 32-bit results are to be of type `t`.
    pub fn op_as(&mut self, t: Type, count: u8, op: Op) -> [Value; 4] {
        self.make(Some(t), count, op)
    }

    fn make(&mut self, want: Option<Type>, count: u8, op: Op) -> [Value; 4] {
        let (n, t) = match gives(&self.shader, &op) {
            _ if matches!(op, Op::If { .. } | Op::Loop(_)) => {
                self.wrong.get_or_insert("`when` and `repeat` write blocks");
                return [Value(0); 4];
            }
            Ok(Gives::Nothing) => (0, Type::I32),
            Ok(Gives::Of(n, t)) => (n, t),
            Ok(Gives::Words(n, t)) => (n, want.unwrap_or(t)),
            Ok(Gives::Some(t)) => (count.clamp(1, 4), want.unwrap_or(t)),
            Err(e) => {
                self.wrong.get_or_insert(e);
                (count.min(4), want.unwrap_or(Type::F32))
            }
        };
        if n != count {
            self.wrong.get_or_insert("an instruction makes another number of values");
        }
        if want.is_some_and(|w| n > 0 && w != t) {
            self.wrong.get_or_insert("the results have another type");
        }
        let first = if n == 0 { 0 } else { self.shader.values.len() as u32 };
        self.shader.values.extend((0..n).map(|_| t));
        self.push(Inst { first: Value(first), count: n, op });
        core::array::from_fn(|k| Value(first + (k as u32).min(u32::from(n.max(1)) - 1)))
    }

    fn push(&mut self, inst: Inst) {
        let at = self.open.last().map_or(0, |b| b.0 as usize);
        self.shader.blocks[at].push(inst);
    }

    /// An operation that gives one value.
    pub fn one(&mut self, op: Op) -> Value {
        self.op(1, op)[0]
    }

    pub fn un(&mut self, op: Un, a: Value) -> Value {
        self.one(Op::Unary(op, a))
    }

    pub fn bin(&mut self, op: Bin, a: Value, b: Value) -> Value {
        self.one(Op::Binary(op, a, b))
    }

    pub fn tri(&mut self, op: Tri, a: Value, b: Value, c: Value) -> Value {
        self.one(Op::Ternary(op, a, b, c))
    }

    pub fn cmp(&mut self, op: Cmp, a: Value, b: Value) -> Value {
        self.one(Op::Compare(op, a, b))
    }

    pub fn select(&mut self, on: Value, a: Value, b: Value) -> Value {
        self.one(Op::Select(on, a, b))
    }

    pub fn convert(&mut self, c: Conv, to: Type, a: Value) -> Value {
        self.one(Op::Convert(c, to, a))
    }

    pub fn get(&mut self, v: Var) -> Value {
        self.one(Op::Get(v))
    }

    pub fn set(&mut self, v: Var, a: Value) {
        self.op(0, Op::Set(v, a));
    }

    /// Opens a block; what follows goes into it until `leave`.
    pub(crate) fn enter(&mut self) -> Block {
        self.shader.blocks.push(Vec::new());
        let b = Block(self.shader.blocks.len() as u32 - 1);
        self.open.push(b);
        b
    }

    pub(crate) fn leave(&mut self) {
        self.open.pop();
    }

    /// Writes the If or Loop whose blocks are written.
    pub(crate) fn nest(&mut self, op: Op) {
        if let Err(e) = gives(&self.shader, &op) {
            self.wrong.get_or_insert(e);
        }
        self.push(Inst { first: Value(0), count: 0, op });
    }

    pub fn when(&mut self, on: Value, then: &mut dyn FnMut(&mut Builder), other: Option<&mut dyn FnMut(&mut Builder)>) {
        let mut block = |write: &mut dyn FnMut(&mut Builder)| {
            let b = self.enter();
            write(self);
            self.leave();
            b
        };
        let then = block(then);
        let other = other.map(block);
        self.nest(Op::If { on, then, other });
    }

    /// Runs `body` again and again, until Break.
    pub fn repeat(&mut self, body: &mut dyn FnMut(&mut Builder)) {
        let b = self.enter();
        body(self);
        self.leave();
        self.nest(Op::Loop(b));
    }

    pub fn finish(self) -> Result<Shader, Error> {
        if let Some(e) = self.wrong {
            return Err(Error::Shader(e));
        }
        check(&self.shader)?;
        Ok(self.shader)
    }
}
