//! From a planned function to the form.
//!
//! * An integer of 8 or 16 bits is an I32 whose upper bits are 0; an i1 is a
//!   Bool. A half is an F32: with native 16-bit types rounded to a half after
//!   every operation, else (minimum precision) with all its bits.
//! * A struct or vector is the list of its scalars; a pointer is a byte offset
//!   into a memory that is known beforehand, a handle an index into a table
//!   that is known beforehand.
//! * A phi is a variable, which every way into its block sets.

mod call;
mod inst;
mod math;
mod memory;
mod resource;
mod stage;
mod wave;

use crate::emit::Emit;
use crate::facts::Entry;
use crate::flow::{Node, Source};
use crate::module::{Binary, Cast, Constant, Inst, Kind, Module, Rmw, Step, Type as Ir, TypeId, ValueId};
use crate::plan::{Plan, entering};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::front::{Places, Refused};
use opos_gputypes::shader::*;
use opos_shader::arith;
use memory::Memory;
use resource::Handle;

type Result<T> = core::result::Result<T, Refused>;

const fn broken<T>(what: &'static str) -> Result<T> {
    Err(Refused::Broken(what))
}

const fn lacks<T>(what: &'static str) -> Result<T> {
    Err(Refused::Unsupported(what))
}

/// A scalar of the module.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Num {
    Bool,
    Int(u32), // 8, 16, 32, 64 bits
    Half,
    Float,
    Double,
}

impl Num {
    fn form(self) -> Type {
        match self {
            Num::Bool => Type::Bool,
            Num::Int(64) => Type::I64,
            Num::Int(_) => Type::I32,
            Num::Half | Num::Float => Type::F32,
            Num::Double => Type::F64,
        }
    }

    fn float(self) -> bool {
        matches!(self, Num::Half | Num::Float | Num::Double)
    }
}

/// A value as the form has it, always of its type's shape.
#[derive(Clone, Debug)]
enum Val {
    One(Value),
    Many(Rc<[Val]>),
}

/// What is known of a pointer or a handle before the shader is written.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Unknown,
    Memory(Memory),
    Handle(Handle),
}

/// Scalars of one value, and how deep types nest in it.
const SCALARS: u64 = 256;
const NEST: u32 = 16;

struct Cx<'a> {
    m: &'a Module,
    entry: &'a Entry,
    plan: &'a Plan,
    places: &'a Places<'a>,
    e: Emit,
    base: u32, // the first value of the function's own
    now: Vec<Option<Val>>, // the values seen here
    log: Vec<u32>,
    kept: BTreeMap<u32, Vec<Var>>,
    phis: BTreeMap<u32, Vec<Var>>,
    what: Vec<What>,
    allocas: BTreeMap<u32, u32>, // where each lies in scratch
    shared: BTreeMap<u32, u32>,  // where each global lies in the group's memory
    tables: BTreeMap<u32, Rc<memory::Table>>,
    data: &'a mut Vec<u32>,
    flags: Vec<Var>,
    goals: Vec<Var>,
    temps: BTreeMap<(u32, u8), Var>,
    used: BTreeMap<ValueId, u32>, // which parts of a value are read
    left: u32, // of what may be done before it is too much
    patch: bool, // the patch's part of a hull shader
    folded: bool, // see `folds`
}

/// Writes one function. `data` gets the constants that need memory.
pub fn write(m: &Module, entry: &Entry, plan: &Plan, patch: bool, places: &Places, data: &mut Vec<u32>) -> Result<Shader> {
    let own = plan.body.values.len();
    let mut cx = Cx {
        m,
        entry,
        plan,
        places,
        e: Emit::new(entry.facts.stage),
        base: m.values.len() as u32,
        now: vec![None; own],
        log: Vec::new(),
        kept: BTreeMap::new(),
        phis: BTreeMap::new(),
        what: vec![What::Unknown; own],
        allocas: BTreeMap::new(),
        shared: BTreeMap::new(),
        tables: BTreeMap::new(),
        data,
        flags: Vec::new(),
        goals: Vec::new(),
        temps: BTreeMap::new(),
        used: BTreeMap::new(),
        left: 1 << 26,
        patch,
        folded: false,
    };
    cx.header();
    cx.used = cx.used();
    cx.folded = cx.folds();
    cx.describe()?;
    cx.flags = (0..plan.shape.flags).map(|_| cx.e.var(Type::Bool)).collect();
    cx.goals = (0..plan.shape.loops).map(|_| cx.e.var(Type::I32)).collect();
    cx.nodes(&plan.shape.nodes)?;
    cx.end()
}

impl<'a> Cx<'a> {
    fn end(self) -> Result<Shader> {
        if self.e.full {
            return Err(Refused::Large("the shader is too long"));
        }
        let shader = self.e.finish();
        match opos_shader::check(&shader) {
            Ok(()) => Ok(shader),
            Err(opos_gputypes::Error::Shader(why)) if why.starts_with("too ") || why.contains("too large") || why.contains("nest") || why.contains("deep") => Err(Refused::Large(why)),
            Err(opos_gputypes::Error::Shader(why)) => Err(Refused::Broken(why)),
            Err(_) => broken("not a shader of the form"),
        }
    }

    fn spend(&mut self, n: usize) -> Result<()> {
        self.left = self.left.checked_sub(n as u32).ok_or(Refused::Large("the shader does too much"))?;
        Ok(())
    }

    // The tree.

    fn nodes(&mut self, nodes: &'a [Node]) -> Result<()> {
        for n in nodes {
            if self.e.full {
                return Err(Refused::Large("the shader is too long"));
            }
            match n {
                Node::Block(b) => {
                    for step in &self.plan.body.blocks[*b as usize] {
                        self.step(step)?;
                    }
                }
                Node::Enter { from, to } => self.enter(*from, *to)?,
                Node::Choose(Source::Goal(l), arms) => {
                    let goal = self.e.get(self.goals[*l as usize]);
                    self.arms(goal, arms, 0)?;
                }
                Node::Choose(Source::Block(b), arms) => self.choose(*b, arms)?,
                Node::Loop(body) => {
                    self.e.open();
                    self.scope(body)?;
                    self.e.repeat();
                }
                Node::Set(flag, to) => {
                    let to = self.e.bool(*to);
                    self.e.set(self.flags[*flag as usize], to);
                }
                Node::When(flag, body) => {
                    let on = self.e.get(self.flags[*flag as usize]);
                    self.e.open();
                    self.scope(body)?;
                    self.e.when(on);
                }
                Node::Goal(l, way) => {
                    let way = self.e.int(*way);
                    self.e.set(self.goals[*l as usize], way);
                }
                Node::Break => self.e.act(Op::Break),
                Node::Continue => self.e.act(Op::Continue),
                Node::Return => self.e.act(Op::Return),
            }
        }
        Ok(())
    }

    fn scope(&mut self, nodes: &'a [Node]) -> Result<()> {
        let mark = self.log.len();
        self.nodes(nodes)?;
        for own in self.log.drain(mark..) {
            self.now[own as usize] = None;
        }
        Ok(())
    }

    fn choose(&mut self, block: u32, arms: &'a [Vec<Node>]) -> Result<()> {
        let targets = &self.plan.shape.targets[block as usize];
        match self.plan.body.blocks[block as usize].last().map(|s| &s.inst) {
            Some(Inst::Branch { on, .. }) if arms.len() == 2 => {
                let on = self.typed(*on, Num::Bool)?;
                self.e.open();
                self.scope(&arms[0])?;
                self.e.open();
                self.scope(&arms[1])?;
                self.e.either(on);
                Ok(())
            }
            Some(Inst::Switch { on, cases, .. }) => {
                self.spend(cases.len())?;
                let arm: BTreeMap<u32, u32> = targets.iter().enumerate().map(|(i, &t)| (t, i as u32)).collect();
                let on = self.one(*on)?;
                let mut way = self.e.int(0);
                for (case, to) in cases {
                    let case = self.one(*case)?;
                    if self.e.type_of(on) != self.e.type_of(case) {
                        return broken("a switch over another type than its cases");
                    }
                    let (is, to) = (self.e.cmp(Cmp::Eq, on, case), self.e.int(arm[to]));
                    way = self.e.select(is, to, way);
                }
                self.arms(way, arms, 0)
            }
            _ => broken("a choice of nothing"),
        }
    }

    /// Goes the way of a number, by halves: so many ways need little depth.
    fn arms(&mut self, way: Value, arms: &'a [Vec<Node>], first: u32) -> Result<()> {
        match arms {
            [] => Ok(()),
            [one] => self.scope(one),
            _ => {
                let (low, high) = arms.split_at(arms.len() / 2);
                let middle = first + low.len() as u32;
                let number = self.e.int(middle);
                let on = self.e.cmp(Cmp::LtU, way, number);
                self.e.open();
                self.arms(way, low, first)?;
                self.e.open();
                self.arms(way, high, middle)?;
                self.e.either(on);
                Ok(())
            }
        }
    }

    /// Gives a block's phis what they are when it follows `from`: all is read
    /// before anything is written, since one may be made of another.
    fn enter(&mut self, from: u32, to: u32) -> Result<()> {
        let list = entering(&self.plan.body, from, to, &mut self.left)?;
        let mut set = Vec::new();
        for (phi, v) in list {
            if phi == v || self.undefined(v) {
                continue;
            }
            let new = self.like(v, phi)?;
            let vars = self.phi(phi)?;
            set.extend(vars.into_iter().zip(new));
        }
        set.into_iter().for_each(|(var, v)| self.e.set(var, v));
        Ok(())
    }

    /// The scalars of `v` as those of `to`, which may be a handle to another
    /// table.
    fn like(&mut self, v: ValueId, to: ValueId) -> Result<Vec<Value>> {
        let of = self.type_id(to)?;
        if self.type_id(v)? != of {
            return broken("a value stands for one of another type");
        }
        if let What::Handle(h) = self.what[(to - self.base) as usize] {
            return Ok(vec![self.index_in(v, &h)?]);
        }
        let v = self.val(v)?;
        Ok(scalars(&v))
    }

    fn phi(&mut self, phi: ValueId) -> Result<Vec<Var>> {
        if let Some(vars) = self.phis.get(&phi) {
            return Ok(vars.clone());
        }
        let vars = self.vars(phi)?;
        self.phis.insert(phi, vars.clone());
        Ok(vars)
    }

    fn vars(&mut self, v: ValueId) -> Result<Vec<Var>> {
        let types = self.scalar_types(self.type_id(v)?)?;
        Ok(types.into_iter().map(|t| self.e.var(t)).collect())
    }

    // Types and values.

    fn num(&self, t: TypeId) -> Option<Num> {
        Some(match self.m.of(t) {
            Ir::Int(1) => Num::Bool,
            Ir::Int(n) => Num::Int(*n),
            Ir::Half => Num::Half,
            Ir::Float => Num::Float,
            Ir::Double => Num::Double,
            _ => return None,
        })
    }

    fn is_handle(&self, t: TypeId) -> bool {
        matches!(self.m.of(t), Ir::Struct { name, .. } if name == "dx.types.Handle")
    }

    /// The scalars a type is made of, in order.
    fn leaves(&mut self, t: TypeId) -> Result<Vec<(TypeId, u32)>> {
        let size = self.m.size(t);
        if size.scalars > SCALARS || size.bytes > 1 << 20 {
            return lacks("a whole array as one value");
        }
        let mut out = Vec::new();
        self.leaves_of(t, 0, 0, &mut out)?;
        Ok(out)
    }

    /// With the byte at which each stands.
    fn leaves_of(&mut self, t: TypeId, at: u32, depth: u32, out: &mut Vec<(TypeId, u32)>) -> Result<()> {
        self.spend(1)?;
        if depth > NEST {
            return Err(Refused::Large("types inside types"));
        }
        let m = self.m;
        match m.of(t) {
            Ir::Array { of, count } | Ir::Vector { of, count } => {
                let step = m.size(*of).bytes as u32;
                if step > 0 || *count <= SCALARS {
                    (0..*count as u32).try_for_each(|i| self.leaves_of(*of, at + i * step, depth + 1, out))?;
                }
            }
            Ir::Struct { parts, packed, .. } if !self.is_handle(t) => {
                for (part, place) in parts.iter().zip(m.places(parts, *packed)) {
                    self.leaves_of(*part, at + place as u32, depth + 1, out)?;
                }
            }
            _ => out.push((t, at)),
        }
        Ok(())
    }

    /// Pointers and handles are one I32.
    fn scalar_type(&self, t: TypeId) -> Result<Type> {
        match self.num(t) {
            Some(n) => Ok(n.form()),
            None if self.is_handle(t) || matches!(self.m.of(t), Ir::Pointer { .. }) => Ok(Type::I32),
            None => broken("a value of a type that has none"),
        }
    }

    fn scalar_types(&mut self, t: TypeId) -> Result<Vec<Type>> {
        self.leaves(t)?.into_iter().map(|l| self.scalar_type(l.0)).collect()
    }

    /// The scalars put together as the type says; what is missing at the end
    /// is 0.
    fn shape(&mut self, t: TypeId, list: &mut dyn Iterator<Item = Value>, depth: u32) -> Result<Val> {
        self.spend(1)?;
        if depth > NEST {
            return Err(Refused::Large("types inside types"));
        }
        let m = self.m;
        let parts: Vec<TypeId> = match m.of(t) {
            Ir::Array { of, count } | Ir::Vector { of, count } if *count <= SCALARS => vec![*of; *count as usize],
            Ir::Struct { parts, .. } if !self.is_handle(t) => parts.clone(),
            _ => {
                let of = self.scalar_type(t)?;
                let v = list.next().unwrap_or_else(|| self.e.constant(of, 0));
                return if self.e.type_of(v) == of || self.e.full { Ok(Val::One(v)) } else { broken("a function gives another type than it says") };
            }
        };
        let parts = parts.into_iter().map(|p| self.shape(p, list, depth + 1)).collect::<Result<Rc<[Val]>>>()?;
        Ok(Val::Many(parts))
    }

    fn type_id(&self, v: ValueId) -> Result<TypeId> {
        self.m.value(v, Some(&self.plan.body)).map(|v| v.of).ok_or(Refused::Broken("no such value"))
    }

    fn undefined(&self, v: ValueId) -> bool {
        matches!(self.m.value(v, Some(&self.plan.body)).map(|v| &v.kind), Some(Kind::Constant(Constant::Undef)))
    }

    /// The number a constant is.
    fn number(&self, v: ValueId) -> Option<u64> {
        self.m.number(v, Some(&self.plan.body))
    }

    /// The value where the shader is being written now.
    fn val(&mut self, v: ValueId) -> Result<Val> {
        let of = self.type_id(v)?;
        if matches!(self.m.of(of), Ir::Pointer { .. }) {
            return Ok(Val::One(self.pointer(v)?.1));
        }
        let body = &self.plan.body;
        match self.m.value(v, Some(body)).map(|v| &v.kind) {
            Some(Kind::Constant(c)) => self.constant(c, of, 0),
            Some(Kind::Made(_)) => self.made(v),
            _ => broken("no value"),
        }
    }

    /// The value of an instruction.
    fn made(&mut self, v: ValueId) -> Result<Val> {
        let own = v - self.base;
        if let Some(Some(v)) = self.now.get(own as usize) {
            return Ok(v.clone());
        }
        let vars = self.kept(own)?;
        let of = self.type_id(v)?;
        let got: Vec<Value> = vars.into_iter().map(|v| self.e.get(v)).collect();
        self.shape(of, &mut got.into_iter(), 0)
    }

    fn kept(&mut self, own: u32) -> Result<Vec<Var>> {
        if let Some(vars) = self.kept.get(&own) {
            return Ok(vars.clone());
        }
        let vars = self.vars(own + self.base)?;
        self.kept.insert(own, vars.clone());
        Ok(vars)
    }

    fn constant(&mut self, c: &'a Constant, of: TypeId, depth: u32) -> Result<Val> {
        self.spend(1)?;
        if depth > NEST {
            return Err(Refused::Large("types inside types"));
        }
        let body = &self.plan.body;
        if let Some(num) = self.num(of) {
            let bits = match c {
                Constant::Int(n) | Constant::Float(n) => constant_bits(num, *n),
                Constant::Null | Constant::Undef => 0,
                Constant::Cast(cast, from) => {
                    // Only of a plain number: no chain that the module makes long.
                    let from = self.m.value(*from, Some(body)).ok_or(Refused::Broken("no such value"))?;
                    if !matches!(from.kind, Kind::Constant(Constant::Int(_) | Constant::Float(_) | Constant::Null | Constant::Undef)) {
                        return lacks("a constant made of others");
                    }
                    let Kind::Constant(inner) = &from.kind else { return broken("no constant") };
                    let v = self.constant(inner, from.of, depth + 1)?;
                    return self.cast(*cast, &v, from.of, of);
                }
                _ => return lacks("a constant made of others"),
            };
            return Ok(Val::One(self.e.constant(num.form(), bits)));
        }
        let m = self.m;
        match c {
            Constant::Aggregate(list) => {
                if m.size(of).scalars > SCALARS || list.len() as u64 > SCALARS {
                    return lacks("a whole array as one value");
                }
                let mut parts = Vec::new();
                for (i, &v) in list.iter().enumerate() {
                    let v = m.value(v, Some(body)).ok_or(Refused::Broken("no such value"))?;
                    let Kind::Constant(c) = &v.kind else { return lacks("a constant made of others") };
                    if m.part(of, &[i as u32]).ok() != Some(v.of) && !matches!(m.of(of), Ir::Vector { of, .. } if *of == v.of) {
                        return broken("a constant's part has another type");
                    }
                    parts.push(self.constant(c, v.of, depth + 1)?);
                }
                if parts.len() as u64 == self.parts(of) { Ok(Val::Many(parts.into())) } else { broken("a constant has not all its parts") }
            }
            Constant::Data(list) => {
                let (Ir::Array { of: one, count } | Ir::Vector { of: one, count }) = m.of(of) else { return broken("a constant of no array") };
                let Some(num) = self.num(*one) else { return broken("a constant's part has another type") };
                if *count != list.len() as u64 || *count > SCALARS {
                    return broken("a constant has not all its parts");
                }
                Ok(Val::Many(list.iter().map(|&n| Val::One(self.e.constant(num.form(), constant_bits(num, n)))).collect()))
            }
            Constant::Null | Constant::Undef => {
                self.leaves(of)?;
                self.shape(of, &mut core::iter::empty(), 0)
            }
            _ => lacks("a constant made of others"),
        }
    }

    fn parts(&self, t: TypeId) -> u64 {
        match self.m.of(t) {
            Ir::Array { count, .. } | Ir::Vector { count, .. } => *count,
            Ir::Struct { parts, .. } => parts.len() as u64,
            _ => 1,
        }
    }

    /// A scalar.
    fn one(&mut self, v: ValueId) -> Result<Value> {
        match self.val(v)? {
            Val::One(v) => Ok(v),
            Val::Many(_) => broken("a scalar is missing"),
        }
    }

    fn typed(&mut self, v: ValueId, num: Num) -> Result<Value> {
        if self.num(self.type_id(v)?) == Some(num) { self.one(v) } else { broken("an operand has the wrong type") }
    }

    fn num_of(&self, v: ValueId) -> Result<Num> {
        self.num(self.type_id(v)?).ok_or(Refused::Broken("a scalar is missing"))
    }

    // One instruction.

    fn step(&mut self, step: &'a Step) -> Result<()> {
        self.spend(1)?;
        let Some(v) = step.gives else { return self.effect(&step.inst) };
        let of = self.type_id(v)?;
        let val = match &step.inst {
            Inst::Phi(_) => {
                let vars = self.phi(v)?;
                let got: Vec<Value> = vars.into_iter().map(|v| self.e.get(v)).collect();
                self.shape(of, &mut got.into_iter(), 0)?
            }
            Inst::Call { callee, args } => {
                let got = self.call(*callee, args, Some(v))?;
                self.shape(of, &mut got.into_iter(), 0)?
            }
            inst => self.make(inst, v, of)?,
        };
        let own = v - self.base;
        if self.plan.kept[own as usize] && !self.allocas.contains_key(&own) {
            let vars = self.kept(own)?;
            for (var, v) in vars.into_iter().zip(scalars(&val)) {
                self.e.set(var, v);
            }
        }
        self.now[own as usize] = Some(val);
        self.log.push(own);
        Ok(())
    }

    // Short words for what is written most.

    fn bin(&mut self, op: Bin, a: Value, b: Value) -> Value {
        self.e.bin(op, a, b)
    }

    /// With a constant on the right.
    fn with(&mut self, op: Bin, a: Value, b: u32) -> Value {
        let b = self.e.int(b);
        self.e.bin(op, a, b)
    }

    fn is(&mut self, op: Cmp, a: Value, b: u32) -> Value {
        let b = self.e.int(b);
        self.e.cmp(op, a, b)
    }

    fn sum(&mut self, a: Value, b: u32) -> Value {
        self.with(Bin::Add, a, b)
    }

    fn times(&mut self, a: Value, b: u32) -> Value {
        if b.is_power_of_two() { self.with(Bin::Shl, a, b.trailing_zeros()) } else { self.with(Bin::Mul, a, b) }
    }
}

/// A module's constant as the form has it.
fn constant_bits(num: Num, bits: u64) -> u64 {
    match num {
        Num::Bool => bits & 1,
        Num::Int(64) | Num::Double => bits,
        Num::Int(n) => bits & (u64::MAX >> (64 - n)),
        Num::Half => arith::convert(Conv::HalfToFloat, Type::I32, Type::F32, bits & 0xffff),
        Num::Float => bits & 0xffff_ffff,
    }
}

fn scalars(v: &Val) -> Vec<Value> {
    fn go(v: &Val, out: &mut Vec<Value>) {
        match v {
            Val::One(v) => out.push(*v),
            Val::Many(parts) => parts.iter().for_each(|p| go(p, out)),
        }
    }
    let mut out = Vec::new();
    go(v, &mut out);
    out
}
