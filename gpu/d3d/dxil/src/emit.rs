//! Writes a shader in the form, block inside block. What is the same all the
//! time (constants, root words, inputs) is made once, before everything else;
//! what is made of constants only is a constant.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::*;
use opos_shader::arith;
use opos_shader::check::{BLOCKS, VALUES};

/// Which value of those that are made once.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Once {
    Const(u8, u64), // type, bits
    Root(u32),
    System(u8),
    Input(u32, u32, u8), // slot, component, type
}

pub struct Emit {
    pub shader: Shader,
    known: Vec<Option<u64>>, // by value: the bits of a constant
    head: Vec<Inst>,
    once: BTreeMap<Once, Value>,
    open: Vec<Vec<Inst>>,
    /// Too large: what is written from now on is nonsense.
    pub full: bool,
}

impl Emit {
    pub fn new(stage: Stage) -> Emit {
        let shader = Shader {
            stage,
            values: Vec::new(),
            vars: Vec::new(),
            blocks: vec![Vec::new()],
            inputs: Vec::new(),
            outputs: Vec::new(),
            group: [1; 3],
            shared: 0,
            scratch: 0,
            early: false,
            per_sample: false,
            shape: Shape::None,
        };
        Emit { shader, known: Vec::new(), head: Vec::new(), once: BTreeMap::new(), open: vec![Vec::new()], full: false }
    }

    pub fn finish(mut self) -> Shader {
        self.head.append(&mut self.open.swap_remove(0));
        self.shader.blocks[0] = self.head;
        self.shader
    }

    fn values(&mut self, t: Type, count: u8) -> Value {
        let first = self.shader.values.len();
        if first + 4 > VALUES {
            self.full = true;
            return Value(0);
        }
        self.shader.values.resize(first + usize::from(count), t);
        self.known.resize(first + usize::from(count), None);
        Value(first as u32)
    }

    /// An operation that gives nothing.
    pub fn act(&mut self, op: Op) {
        if let Some(block) = self.open.last_mut()
            && !self.full
        {
            block.push(Inst { first: Value(0), count: 0, op });
        }
    }

    /// An operation that gives `count` values of a type, the first of which
    /// this returns.
    pub fn make(&mut self, t: Type, count: u8, op: Op) -> Value {
        let first = self.values(t, count);
        if let Some(block) = self.open.last_mut()
            && !self.full
        {
            block.push(Inst { first, count, op });
        }
        first
    }

    pub fn four(&mut self, t: Type, op: Op) -> [Value; 4] {
        let first = self.make(t, 4, op).0;
        core::array::from_fn(|k| Value(first + k as u32))
    }

    fn once(&mut self, which: Once, t: Type, op: Op) -> Value {
        if let Some(&v) = self.once.get(&which) {
            return v;
        }
        let first = self.values(t, 1);
        if !self.full {
            if let Op::Const(_, bits) = op {
                self.known[first.0 as usize] = Some(bits);
            }
            self.head.push(Inst { first, count: 1, op });
            self.once.insert(which, first);
        }
        first
    }

    pub fn constant(&mut self, t: Type, bits: u64) -> Value {
        self.once(Once::Const(t as u8, bits), t, Op::Const(t, bits))
    }

    pub fn int(&mut self, v: u32) -> Value {
        self.constant(Type::I32, v.into())
    }

    pub fn float(&mut self, v: f32) -> Value {
        self.constant(Type::F32, v.to_bits().into())
    }

    pub fn bool(&mut self, v: bool) -> Value {
        self.constant(Type::Bool, v.into())
    }

    pub fn root(&mut self, word: u32) -> Value {
        self.once(Once::Root(word), Type::I32, Op::RootWord(word))
    }

    pub fn system(&mut self, t: Type, v: SysValue) -> Value {
        self.once(Once::System(v as u8), t, Op::System(v))
    }

    pub fn input(&mut self, t: Type, slot: u32, component: u32) -> Value {
        self.once(Once::Input(slot, component, t as u8), t, Op::Input { slot, component })
    }

    pub fn type_of(&self, v: Value) -> Type {
        self.shader.values.get(v.0 as usize).copied().unwrap_or(Type::I32)
    }

    /// The bits of a constant.
    pub fn known(&self, v: Value) -> Option<u64> {
        self.known.get(v.0 as usize).copied().flatten()
    }

    pub fn un(&mut self, op: Un, a: Value) -> Value {
        let t = self.type_of(a);
        match self.known(a) {
            Some(a) => self.constant(t, arith::unary(op, t, a)),
            None => self.make(t, 1, Op::Unary(op, a)),
        }
    }

    pub fn bin(&mut self, op: Bin, a: Value, b: Value) -> Value {
        let t = self.type_of(a);
        match (self.known(a), self.known(b)) {
            (Some(a), Some(b)) => self.constant(t, arith::binary(op, t, a, b)),
            (_, Some(0)) if matches!(t, Type::I32 | Type::I64) && matches!(op, Bin::Add | Bin::Sub | Bin::Or | Bin::Shl | Bin::ShrU) => a,
            (Some(0), _) if matches!(t, Type::I32 | Type::I64) && matches!(op, Bin::Add | Bin::Or) => b,
            (_, Some(1)) if matches!(t, Type::I32 | Type::I64) && op == Bin::Mul => a,
            _ => self.make(t, 1, Op::Binary(op, a, b)),
        }
    }

    pub fn tri(&mut self, op: Tri, a: Value, b: Value, c: Value) -> Value {
        self.make(self.type_of(a), 1, Op::Ternary(op, a, b, c))
    }

    pub fn cmp(&mut self, op: Cmp, a: Value, b: Value) -> Value {
        match (self.known(a), self.known(b)) {
            (Some(x), Some(y)) => self.bool(arith::compare(op, self.type_of(a), x, y)),
            _ => self.make(Type::Bool, 1, Op::Compare(op, a, b)),
        }
    }

    pub fn select(&mut self, on: Value, a: Value, b: Value) -> Value {
        match self.known(on) {
            Some(0) => b,
            Some(_) => a,
            None if a == b => a,
            None => self.make(self.type_of(a), 1, Op::Select(on, a, b)),
        }
    }

    pub fn convert(&mut self, c: Conv, to: Type, a: Value) -> Value {
        let from = self.type_of(a);
        match self.known(a) {
            Some(a) => self.constant(to, arith::convert(c, from, to, a)),
            None => self.make(to, 1, Op::Convert(c, to, a)),
        }
    }

    pub fn var(&mut self, t: Type) -> Var {
        self.full |= self.shader.vars.len() >= VALUES;
        if !self.full {
            self.shader.vars.push(t);
        }
        Var(self.shader.vars.len().saturating_sub(1) as u32)
    }

    pub fn get(&mut self, v: Var) -> Value {
        let t = self.shader.vars.get(v.0 as usize).copied().unwrap_or(Type::I32);
        self.make(t, 1, Op::Get(v))
    }

    pub fn set(&mut self, v: Var, a: Value) {
        self.act(Op::Set(v, a));
    }

    /// Begins a block, which `close` ends.
    pub fn open(&mut self) {
        self.open.push(Vec::new());
    }

    /// None: there is nothing in it.
    fn close(&mut self) -> Option<Block> {
        let block = if self.open.len() > 1 { self.open.pop()? } else { return None };
        if block.is_empty() {
            return None;
        }
        self.block(block)
    }

    fn block(&mut self, block: Vec<Inst>) -> Option<Block> {
        if self.shader.blocks.len() >= BLOCKS {
            self.full = true;
            return None;
        }
        self.shader.blocks.push(block);
        Some(Block(self.shader.blocks.len() as u32 - 1))
    }

    /// Ends the block of what happens when `on` holds.
    pub fn when(&mut self, on: Value) {
        if let Some(then) = self.close() {
            self.act(Op::If { on, then, other: None });
        }
    }

    /// Ends two blocks, the first of them for when `on` holds.
    pub fn either(&mut self, on: Value) {
        let other = self.close();
        match (self.close(), other) {
            (Some(then), other) => self.act(Op::If { on, then, other }),
            (None, Some(other)) => {
                let off = self.un(Un::Not, on);
                self.act(Op::If { on: off, then: other, other: None });
            }
            (None, None) => {}
        }
    }

    /// Ends a loop's body.
    pub fn repeat(&mut self) {
        let body = if self.open.len() > 1 { self.open.pop().unwrap_or_default() } else { Vec::new() };
        if let Some(body) = self.block(body) {
            self.act(Op::Loop(body));
        }
    }
}
