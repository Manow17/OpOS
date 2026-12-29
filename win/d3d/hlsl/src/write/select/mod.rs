//! From the shader form to instructions of DXBC, one operation after the other.
//!
//! What costs nothing where it is used is written there: numbers, constants of
//! buffers, inputs, signs. A variable that keeps its value until the last use
//! of what was read of it is read where it stands ([`Select::until`]).
//!
//! `flow.rs`: when things happen, blocks and variables; `arith.rs`: numbers;
//! `memory.rs`: buffers, and the shader's own memory; `texture.rs`; `stage.rs`:
//! what comes from other stages and goes there.

mod arith;
mod flow;
mod memory;
mod stage;
mod texture;

pub use memory::shared_stride;
pub use texture::{dimension, returns};

use super::ins::{Arg, Ins, Src, Temp, To};
use crate::Unit;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::Opcode;
use opos_shader::{Op, Shader, Type, Value};

/// What is not written: only a mistake in the front leads there.
pub type Got<T> = Result<T, &'static str>;

/// Where a value of the form is.
#[derive(Clone, Copy, Debug)]
enum Val {
    Nowhere,
    One(Src),
    /// 64 bits, the low half first. A sign is a double's.
    Two(Src, Src),
}

/// Instructions of one phase of a shader.
#[derive(Default)]
pub struct Body {
    pub code: Vec<Ins>,
    pub temps: u32,
    /// The first of them are the form's variables: written often.
    pub vars: u32,
    /// Doubles: both halves lie side by side.
    pub pairs: Vec<[Temp; 2]>,
}

pub struct Select<'a> {
    unit: &'a Unit,
    shader: &'a Shader,
    patch: bool,
    out: Body,
    vals: Vec<Val>,
    /// The place in the shader up to which a value may be read where it is.
    until: Vec<u32>,
    vars: Vec<Val>,
    times: flow::Times,
    now: u32,
    slots: stage::Slots,
    /// Instructions with two results of which one is still free, by what they read.
    halves: BTreeMap<(u16, u32, u32), usize>,
}

/// `patch`: the part of a hull shader that runs once a patch.
pub fn select(unit: &Unit, shader: &Shader, patch: bool) -> Got<Body> {
    let mut s = Select {
        unit,
        shader,
        patch,
        out: Body::default(),
        vals: vec![Val::Nowhere; shader.values.len()],
        until: vec![u32::MAX; shader.values.len()],
        vars: Vec::new(),
        times: flow::Times::of(shader),
        now: 0,
        slots: stage::Slots::of(unit, shader.stage, patch),
        halves: BTreeMap::new(),
    };
    s.vars = shader.vars.iter().map(|&t| if wide(t) { s.pair().1 } else { Val::One(Src::temp(s.new())) }).collect();
    s.out.vars = s.out.temps;
    s.block(0)?;
    Ok(s.out)
}

fn wide(t: Type) -> bool {
    matches!(t, Type::I64 | Type::F64)
}

impl<'a> Select<'a> {
    fn new(&mut self) -> Temp {
        self.out.temps += 1;
        self.out.temps - 1
    }

    /// Two that hold a double.
    fn pair(&mut self) -> ([Temp; 2], Val) {
        let both = [self.new(), self.new()];
        self.out.pairs.push(both);
        (both, Val::Two(Src::temp(both[0]), Src::temp(both[1])))
    }

    fn model(&self) -> (u8, u8) {
        let [major, minor] = self.unit.facts.model;
        (major, minor)
    }

    fn ty(&self, v: Value) -> Type {
        self.shader.values[v.0 as usize]
    }

    fn op(&self, v: Value) -> Option<&'a Op> {
        self.times.made(self.shader, v)
    }

    fn is_used(&self, v: Value) -> bool {
        self.times.last[v.0 as usize] != 0
    }

    /// Whether `v`, or what it is made of, can still be read where it was.
    fn holds(&self, v: Value) -> bool {
        self.until[v.0 as usize] > self.times.reach(v, self.now)
    }

    /// `v` stands where `of` does.
    fn put(&mut self, v: Value, val: Val, of: &[Value]) {
        self.vals[v.0 as usize] = val;
        self.until[v.0 as usize] = of.iter().map(|o| self.until[o.0 as usize]).min().unwrap_or(u32::MAX);
    }

    fn put_one(&mut self, v: Value, s: Src) {
        self.vals[v.0 as usize] = Val::One(s);
    }

    /// 32 bits, perhaps with another sign than where they lie.
    fn signed(&self, v: Value) -> Got<Src> {
        match self.vals[v.0 as usize] {
            Val::One(s) => Ok(s),
            _ => Err("a value of 32 bits is not there"),
        }
    }

    /// 32 bits as they are, for whoever takes no sign.
    fn src(&mut self, v: Value) -> Got<Src> {
        let s = self.signed(v)?;
        Ok(if s.changed() { self.moved(s) } else { s })
    }

    fn srcs(&mut self, all: &[Value]) -> Got<Vec<Src>> {
        all.iter().map(|&v| self.src(v)).collect()
    }

    fn two(&self, v: Value) -> Got<(Src, Src)> {
        match self.vals[v.0 as usize] {
            Val::Two(a, b) => Ok((a, b)),
            _ => Err("a value of 64 bits is not there"),
        }
    }

    fn known(&self, v: Value) -> Option<u32> {
        match self.vals[v.0 as usize] {
            Val::One(s) => s.known(),
            _ => None,
        }
    }

    fn ins(&mut self, op: Opcode, to: Vec<To>, from: Vec<Arg>) -> &mut Ins {
        self.out.code.push(Ins::new(op, to, from));
        let last = self.out.code.len() - 1;
        &mut self.out.code[last]
    }

    /// An instruction that makes one number of others.
    fn one(&mut self, op: Opcode, from: &[Src]) -> Src {
        let t = self.new();
        self.ins(op, vec![To::Temps(vec![t])], from.iter().map(|&s| Arg::Each(vec![s])).collect());
        Src::temp(t)
    }

    fn moved(&mut self, s: Src) -> Src {
        self.one(Opcode::Mov, &[s])
    }
}
