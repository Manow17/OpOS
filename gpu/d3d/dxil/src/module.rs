//! A module of LLVM 3.7 as DXIL uses it: types, constants, functions and
//! metadata, read from its bitcode. Nothing here knows what a shader is.
//!
//! The blocks and most records are those of LLVM's document "LLVM Bitcode File
//! Format"; it leaves out the numbers of the records of constants and
//! instructions, which were compared with the listings that `dxc` prints of
//! the same modules (`tests/windows.rs`).
//!
//! Whatever the bytes are, reading ends with a module or an error, and needs
//! memory in proportion to them. In a module that was read, every number of a
//! type, a value or a block names one that exists; whether an instruction's
//! operands have the types it needs is for who uses them to ask.

use crate::Bad;
use crate::bits::{Item, Stream};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

type Result<T> = core::result::Result<T, Bad>;

pub type TypeId = u32;
/// First the module's (globals, functions, constants), then the function's own.
pub type ValueId = u32;
pub type MetaId = u32;

#[derive(Clone, PartialEq, Debug)]
pub enum Type {
    Void,
    Half,
    Float,
    Double,
    Int(u32),
    Label,
    Metadata,
    Opaque,
    Pointer { to: TypeId, space: u32 },
    Array { of: TypeId, count: u64 },
    Vector { of: TypeId, count: u64 },
    Struct { parts: Vec<TypeId>, packed: bool, name: String },
    Function { gives: TypeId, takes: Vec<TypeId> },
    /// One that no shader has.
    Other,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Constant {
    Null,
    Undef,
    /// The bits, as wide as the type.
    Int(u64),
    /// The bits of a half, float or double.
    Float(u64),
    Aggregate(Vec<ValueId>),
    /// The elements' bits.
    Data(Vec<u64>),
    Cast(Cast, ValueId),
    Gep { of: TypeId, base: ValueId, indices: Vec<ValueId> },
    /// A kind this reader does not take.
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cast { Trunc, ZExt, SExt, FpToUi, FpToSi, UiToFp, SiToFp, FpTrunc, FpExt, PtrToInt, IntToPtr, Bitcast, AddressSpace }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binary { Add, Sub, Mul, UDiv, SDiv, URem, SRem, Shl, LShr, AShr, And, Or, Xor }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rmw { Swap, Add, Sub, And, Nand, Or, Xor, Max, Min, UMax, UMin }
/// Floats: the bits say when it holds: equal 1, greater 2, less 4, unordered 8.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Predicate { Float(u8), Eq, Ne, Ugt, Uge, Ult, Ule, Sgt, Sge, Slt, Sle }

#[derive(Clone, PartialEq, Debug)]
pub enum Inst {
    Binary(Binary, ValueId, ValueId),
    Cast(Cast, ValueId),
    Gep { of: TypeId, base: ValueId, indices: Vec<ValueId> },
    Select { on: ValueId, then: ValueId, other: ValueId },
    Extract { of: ValueId, at: ValueId },
    Insert { into: ValueId, value: ValueId, at: ValueId },
    Shuffle { a: ValueId, b: ValueId, mask: ValueId },
    Compare(Predicate, ValueId, ValueId),
    Phi(Vec<(ValueId, u32)>),
    Alloca { of: TypeId, count: ValueId },
    Load { from: ValueId },
    Store { to: ValueId, value: ValueId },
    ExtractValue { of: ValueId, path: Vec<u32> },
    InsertValue { into: ValueId, value: ValueId, path: Vec<u32> },
    Call { callee: ValueId, args: Vec<ValueId> },
    CompareSwap { at: ValueId, compare: ValueId, value: ValueId },
    Rmw { op: Rmw, at: ValueId, value: ValueId },
    Fence,
    Return(Option<ValueId>),
    Jump(u32),
    Branch { on: ValueId, then: u32, other: u32 },
    Switch { on: ValueId, default: u32, cases: Vec<(ValueId, u32)> },
    Unreachable,
}

impl Inst {
    /// Whether it ends its block.
    pub fn ends(&self) -> bool {
        matches!(self, Inst::Return(_) | Inst::Jump(_) | Inst::Branch { .. } | Inst::Switch { .. } | Inst::Unreachable)
    }

    /// The blocks that may follow, one that several ways lead to as often.
    pub fn targets(&self) -> Vec<u32> {
        match self {
            Inst::Jump(to) => vec![*to],
            Inst::Branch { then, other, .. } => vec![*then, *other],
            Inst::Switch { default, cases, .. } => core::iter::once(*default).chain(cases.iter().map(|c| c.1)).collect(),
            _ => Vec::new(),
        }
    }

    /// The values it uses, but a phi's.
    pub fn uses(&self, f: &mut dyn FnMut(ValueId)) {
        match self {
            Inst::Binary(_, a, b) | Inst::Compare(_, a, b) => [*a, *b].into_iter().for_each(f),
            Inst::Cast(_, a) | Inst::Alloca { count: a, .. } | Inst::Load { from: a } | Inst::ExtractValue { of: a, .. } | Inst::Return(Some(a)) => f(*a),
            Inst::Branch { on, .. } | Inst::Switch { on, .. } => f(*on),
            Inst::Gep { base, indices, .. } => core::iter::once(base).chain(indices).for_each(|&v| f(v)),
            Inst::Select { on: a, then: b, other: c } | Inst::Insert { into: a, value: b, at: c } | Inst::Shuffle { a, b, mask: c } | Inst::CompareSwap { at: a, compare: b, value: c } => [*a, *b, *c].into_iter().for_each(f),
            Inst::Extract { of: a, at: b } | Inst::Store { to: a, value: b } | Inst::InsertValue { into: a, value: b, .. } | Inst::Rmw { at: a, value: b, .. } => [*a, *b].into_iter().for_each(f),
            Inst::Call { args, .. } => args.iter().for_each(|&v| f(v)),
            Inst::Phi(_) | Inst::Fence | Inst::Return(None) | Inst::Jump(_) | Inst::Unreachable => {}
        }
    }

    /// Changes the numbers of its values, a phi's and the cases' too, and of
    /// its blocks.
    pub fn change(&mut self, value: &mut dyn FnMut(&mut ValueId), block: &mut dyn FnMut(&mut u32)) {
        match self {
            Inst::Binary(_, a, b) | Inst::Compare(_, a, b) => [a, b].into_iter().for_each(value),
            Inst::Cast(_, a) | Inst::Alloca { count: a, .. } | Inst::Load { from: a } | Inst::ExtractValue { of: a, .. } | Inst::Return(Some(a)) => value(a),
            Inst::Gep { base, indices, .. } => core::iter::once(base).chain(indices).for_each(value),
            Inst::Select { on: a, then: b, other: c } | Inst::Insert { into: a, value: b, at: c } | Inst::Shuffle { a, b, mask: c } | Inst::CompareSwap { at: a, compare: b, value: c } => [a, b, c].into_iter().for_each(value),
            Inst::Extract { of: a, at: b } | Inst::Store { to: a, value: b } | Inst::InsertValue { into: a, value: b, .. } | Inst::Rmw { at: a, value: b, .. } => [a, b].into_iter().for_each(value),
            Inst::Call { args, .. } => args.iter_mut().for_each(value),
            Inst::Phi(from) => from.iter_mut().for_each(|(v, b)| {
                value(v);
                block(b);
            }),
            Inst::Jump(to) => block(to),
            Inst::Branch { on, then, other } => {
                value(on);
                block(then);
                block(other);
            }
            Inst::Switch { on, default, cases } => {
                value(on);
                block(default);
                cases.iter_mut().for_each(|(v, b)| {
                    value(v);
                    block(b);
                });
            }
            Inst::Fence | Inst::Return(None) | Inst::Unreachable => {}
        }
    }
}

impl Constant {
    /// Changes the numbers of the constants it is made of.
    pub fn change(&mut self, value: &mut dyn FnMut(&mut ValueId)) {
        match self {
            Constant::Aggregate(list) => list.iter_mut().for_each(value),
            Constant::Cast(_, v) => value(v),
            Constant::Gep { base, indices, .. } => core::iter::once(base).chain(indices).for_each(value),
            _ => {}
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Step {
    /// The value it makes, if one.
    pub gives: Option<ValueId>,
    pub inst: Inst,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Global(u32),
    Function(u32),
    Constant(Constant),
    /// An argument of the function.
    Argument(u32),
    /// Made by an instruction of the function's block.
    Made(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Value {
    pub kind: Kind,
    pub of: TypeId,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Global {
    pub of: TypeId, // what it holds
    pub space: u32,
    pub constant: bool,
    pub start: Option<ValueId>,
    pub name: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Function {
    pub of: TypeId,
    pub name: String,
    pub body: Option<Body>,
    /// Attributes with a name and a value, of the function itself.
    pub attributes: u32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Body {
    pub values: Vec<Value>, // numbered on from the module's
    pub blocks: Vec<Vec<Step>>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Meta {
    Text(String),
    Value(ValueId),
    Node(Vec<Option<MetaId>>),
    /// Of a debugger.
    Other,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Module {
    pub types: Vec<Type>,
    pub sizes: Vec<Size>, // by type
    pub values: Vec<Value>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    pub meta: Vec<Meta>,
    pub named: BTreeMap<String, Vec<MetaId>>,
    pub layout: String,
    pub attributes: Vec<Vec<(String, String)>>, // by Function::attributes, from 1 on
    pointers: BTreeMap<(TypeId, u32), TypeId>,
}

/// Of a type: bytes with what follows up to the next one's place, its
/// alignment, how many scalars it holds. Of huge ones u64::MAX.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size {
    pub bytes: u64,
    pub align: u32,
    pub scalars: u64,
}

mod block {
    pub const MODULE: u32 = 8;
    pub const ATTRIBUTES: u32 = 9;
    pub const ATTRIBUTE_GROUPS: u32 = 10;
    pub const CONSTANTS: u32 = 11;
    pub const FUNCTION: u32 = 12;
    pub const NAMES: u32 = 14;
    pub const METADATA: u32 = 15;
    pub const TYPES: u32 = 17;
}

fn text(record: &[u64]) -> String {
    let bytes: Vec<u8> = record.iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A number whose lowest bit is its sign.
fn signed(v: u64) -> u64 {
    match v {
        1 => 1 << 63,
        _ if v & 1 == 1 => (v >> 1).wrapping_neg(),
        _ => v >> 1,
    }
}

fn at(record: &[u64], i: usize) -> Result<u64> {
    record.get(i).copied().ok_or("a record is too short")
}

fn id(v: u64) -> Result<u32> {
    u32::try_from(v).map_err(|_| "a number is too large")
}

fn cast(v: u64) -> Result<Cast> {
    use Cast::*;
    [Trunc, ZExt, SExt, FpToUi, FpToSi, UiToFp, SiToFp, FpTrunc, FpExt, PtrToInt, IntToPtr, Bitcast, AddressSpace].get(v as usize).copied().ok_or("an unknown conversion")
}

impl Module {
    pub fn read(bitcode: &[u8]) -> Result<Module> {
        let mut r = Reader { s: Stream::new(bitcode)?, m: Module::default(), relative: false, bodies: Vec::new(), groups: BTreeMap::new() };
        loop {
            match r.s.next()? {
                Item::End => return Err("no module"),
                Item::Block(block::MODULE) => break,
                Item::Block(_) => r.s.skip(),
                Item::Record(_) => {}
            }
        }
        r.module()?;
        Ok(r.m)
    }

    pub fn of(&self, t: TypeId) -> &Type {
        self.types.get(t as usize).unwrap_or(&Type::Other)
    }

    pub fn size(&self, t: TypeId) -> Size {
        self.sizes.get(t as usize).copied().unwrap_or(Size { bytes: 0, align: 1, scalars: 0 })
    }

    /// The entries of a named list, `dx.version` and the like.
    pub fn list(&self, name: &str) -> &[MetaId] {
        self.named.get(name).map_or(&[], Vec::as_slice)
    }

    /// Whether 16-bit values lie in four bytes: the layout of modules without
    /// native ones.
    fn wide_halves(&self) -> bool {
        self.layout.split('-').any(|part| part == "f16:32" || part == "i16:32")
    }

    /// Every type's size: once the layout is known, which stands behind the
    /// types. What a type holds itself comes before it.
    fn measure(&mut self) {
        let wide = self.wide_halves();
        self.sizes = Vec::with_capacity(self.types.len());
        for t in &self.types {
            let whole = |n: u32| Size { bytes: n.into(), align: n, scalars: 1 };
            let known = |i: &TypeId| self.size(*i);
            let size = match t {
                Type::Half | Type::Int(8 | 16) if wide => whole(4),
                Type::Half | Type::Int(16) => whole(2),
                Type::Float | Type::Int(1 | 32) | Type::Pointer { .. } => whole(4),
                Type::Int(8) => whole(1),
                Type::Double | Type::Int(_) => whole(8),
                Type::Array { of, count } | Type::Vector { of, count } => {
                    let one = known(of);
                    Size { bytes: one.bytes.saturating_mul(*count), align: one.align, scalars: one.scalars.saturating_mul(*count) }
                }
                Type::Struct { parts, packed, .. } => {
                    let mut all = Size { bytes: 0, align: 1, scalars: 0 };
                    for part in parts.iter().map(known) {
                        let align = if *packed { 1 } else { part.align };
                        all.bytes = all.bytes.checked_next_multiple_of(align.into()).unwrap_or(u64::MAX).saturating_add(part.bytes);
                        all.align = all.align.max(align);
                        all.scalars = all.scalars.saturating_add(part.scalars);
                    }
                    all.bytes = all.bytes.checked_next_multiple_of(all.align.into()).unwrap_or(u64::MAX);
                    all
                }
                _ => Size { bytes: 0, align: 1, scalars: 0 },
            };
            self.sizes.push(size);
        }
    }

    fn add_type(&mut self, t: Type) -> TypeId {
        let new = self.types.len() as TypeId;
        if let Type::Pointer { to, space } = t {
            self.pointers.entry((to, space)).or_insert(new);
        }
        self.types.push(t);
        new
    }

    fn pointer(&mut self, to: TypeId, space: u32) -> TypeId {
        match self.pointers.get(&(to, space)) {
            Some(&t) => t,
            None => self.add_type(Type::Pointer { to, space }),
        }
    }

    fn simple(&mut self, t: Type) -> TypeId {
        match self.types.iter().position(|known| *known == t) {
            Some(i) => i as TypeId,
            None => self.add_type(t),
        }
    }

    /// Where the parts of a struct begin.
    pub fn places(&self, parts: &[TypeId], packed: bool) -> Vec<u64> {
        let mut end = 0u64;
        parts
            .iter()
            .map(|&p| {
                let size = self.size(p);
                let start = if packed { end } else { end.checked_next_multiple_of(size.align.into()).unwrap_or(u64::MAX) };
                end = start.saturating_add(size.bytes);
                start
            })
            .collect()
    }

    /// The part of an aggregate at a path of numbers.
    pub fn part(&self, mut of: TypeId, path: &[u32]) -> Result<TypeId> {
        for &i in path {
            of = match self.of(of) {
                Type::Struct { parts, .. } => *parts.get(i as usize).ok_or("no such part")?,
                Type::Array { of, count } if u64::from(i) < *count => *of,
                _ => return Err("no such part"),
            };
        }
        Ok(of)
    }

    /// What a pointer names after `indices` steps into `of`, the first of
    /// which goes over whole ones. `index` gives a constant's number.
    fn stepped(&self, mut of: TypeId, indices: &[ValueId], body: Option<&Body>) -> Result<TypeId> {
        for &i in indices.get(1..).ok_or("a pointer moved by nothing")? {
            of = match self.of(of) {
                Type::Array { of, .. } | Type::Vector { of, .. } => *of,
                Type::Struct { parts, .. } => {
                    let which = self.number(i, body).ok_or("a part of a struct that is not known")?;
                    *parts.get(usize::try_from(which).unwrap_or(usize::MAX)).ok_or("no such part")?
                }
                _ => return Err("a pointer moved into what has no parts"),
            };
        }
        Ok(of)
    }

    pub fn value<'a>(&'a self, v: ValueId, body: Option<&'a Body>) -> Option<&'a Value> {
        self.values.get(v as usize).or_else(|| body?.values.get(v as usize - self.values.len()))
    }

    /// The number a constant is.
    pub fn number(&self, v: ValueId, body: Option<&Body>) -> Option<u64> {
        match self.value(v, body)?.kind {
            Kind::Constant(Constant::Int(n)) => Some(n),
            Kind::Constant(Constant::Null) => Some(0),
            _ => None,
        }
    }
}

struct Reader<'a> {
    s: Stream<'a>,
    m: Module,
    relative: bool,
    bodies: Vec<u32>, // functions whose bodies come, in order
    groups: BTreeMap<u32, (u32, Vec<(String, String)>)>, // what they are of, their attributes
}

impl Reader<'_> {
    fn type_id(&self, v: u64) -> Result<TypeId> {
        let t = id(v)?;
        if (t as usize) < self.m.types.len() { Ok(t) } else { Err("no such type") }
    }

    fn module(&mut self) -> Result<()> {
        let mut next = 0; // of `bodies`
        let mut starts = Vec::new(); // globals and their values
        loop {
            match self.s.next()? {
                Item::End => break,
                Item::Block(block::TYPES) => self.types()?,
                Item::Block(block::ATTRIBUTE_GROUPS) => self.attribute_groups()?,
                Item::Block(block::ATTRIBUTES) => self.attributes()?,
                Item::Block(block::CONSTANTS) => {
                    let mut values = core::mem::take(&mut self.m.values);
                    let done = self.constants(&mut values, 0);
                    self.m.values = values;
                    done?;
                }
                Item::Block(block::METADATA) => self.metadata()?,
                Item::Block(block::NAMES) => self.names()?,
                Item::Block(block::FUNCTION) => {
                    let which = *self.bodies.get(next).ok_or("a body of no function")?;
                    next += 1;
                    let body = self.body(which)?;
                    self.m.functions[which as usize].body = Some(body);
                }
                Item::Block(_) => self.s.skip(),
                Item::Record(code) => {
                    let r = core::mem::take(&mut self.s.record);
                    self.top(code, &r, &mut starts)?;
                    self.s.record = r;
                }
            }
        }
        if next < self.bodies.len() {
            return Err("a function without its body");
        }
        self.m.measure();
        for (global, value) in starts {
            if value as usize >= self.m.values.len() {
                return Err("no such value");
            }
            self.m.globals[global].start = Some(value);
        }
        // Constants and metadata may name what comes later.
        let (m, all) = (&self.m, self.m.values.len() as u32);
        let good = m.values.iter().all(|v| constant_uses(&v.kind).all(|u| u < all))
            && m.functions.iter().filter_map(|f| f.body.as_ref()).all(|b| b.values.iter().all(|v| constant_uses(&v.kind).all(|u| (u as usize) < all as usize + b.values.len())))
            && m.meta.iter().all(|x| match x {
                Meta::Value(v) => *v < all,
                Meta::Node(parts) => parts.iter().flatten().all(|&p| (p as usize) < m.meta.len()),
                _ => true,
            })
            && m.named.values().flatten().all(|&p| (p as usize) < m.meta.len());
        if good { Ok(()) } else { Err("no such value") }
    }

    fn top(&mut self, code: u32, r: &[u64], starts: &mut Vec<(usize, ValueId)>) -> Result<()> {
        match code {
            1 => match at(r, 0)? {
                0 => self.relative = false,
                1 => self.relative = true,
                _ => return Err("bitcode of another version"),
            },
            3 => self.m.layout = text(r),
            7 => {
                let (mut of, flags) = (self.type_id(at(r, 0)?)?, at(r, 1)?);
                let mut space = id(flags >> 2)?;
                if flags & 2 == 0 {
                    let Type::Pointer { to, space: s } = *self.m.of(of) else { return Err("a global is no pointer") };
                    (of, space) = (to, s);
                }
                let start = at(r, 2)?;
                if start != 0 {
                    starts.push((self.m.globals.len(), id(start - 1)?));
                }
                let pointer = self.m.pointer(of, space);
                self.m.values.push(Value { kind: Kind::Global(self.m.globals.len() as u32), of: pointer });
                self.m.globals.push(Global { of, space, constant: flags & 1 == 1, start: None, name: String::new() });
            }
            8 => {
                let mut of = self.type_id(at(r, 0)?)?;
                if let Type::Pointer { to, .. } = *self.m.of(of) {
                    of = to;
                }
                if !matches!(self.m.of(of), Type::Function { .. }) {
                    return Err("a function has no function's type");
                }
                let number = self.m.functions.len() as u32;
                if at(r, 2)? == 0 {
                    self.bodies.push(number);
                }
                let pointer = self.m.pointer(of, 0);
                self.m.values.push(Value { kind: Kind::Function(number), of: pointer });
                self.m.functions.push(Function { of, name: String::new(), body: None, attributes: id(at(r, 4)?)? });
            }
            _ => {}
        }
        Ok(())
    }

    fn types(&mut self) -> Result<()> {
        if !self.m.types.is_empty() {
            return Err("types come twice");
        }
        let mut name = String::new();
        let mut count = None;
        loop {
            let code = match self.s.next()? {
                Item::End => break,
                Item::Block(_) => {
                    self.s.skip();
                    continue;
                }
                Item::Record(code) => code,
            };
            let r = &self.s.record;
            let all = count.unwrap_or(0);
            let here = self.m.types.len() as u64;
            // Pointers and functions may name a type to come; what holds its
            // parts itself only one before it, so that no type holds itself.
            let any = |v: u64| if v < all { Ok(v as TypeId) } else { Err("no such type") };
            let before = |v: u64| if v < here { Ok(v as TypeId) } else { Err("a type holds one that comes later") };
            let new = match code {
                1 => {
                    count = Some(at(r, 0)?);
                    continue;
                }
                19 => {
                    name = text(r);
                    continue;
                }
                2 => Type::Void,
                3 => Type::Float,
                4 => Type::Double,
                5 => Type::Label,
                6 => {
                    name.clear();
                    Type::Opaque
                }
                7 => match at(r, 0)? {
                    n @ (1 | 8 | 16 | 32 | 64) => Type::Int(n as u32),
                    _ => Type::Other,
                },
                8 => Type::Pointer { to: any(at(r, 0)?)?, space: id(r.get(1).copied().unwrap_or(0))? },
                10 => Type::Half,
                11 => Type::Array { count: at(r, 0)?, of: before(at(r, 1)?)? },
                12 => Type::Vector { count: at(r, 0)?, of: before(at(r, 1)?)? },
                16 => Type::Metadata,
                18 | 20 => Type::Struct {
                    packed: at(r, 0)? != 0,
                    parts: r[1..].iter().map(|&p| before(p)).collect::<Result<_>>()?,
                    name: if code == 20 { core::mem::take(&mut name) } else { String::new() },
                },
                21 => Type::Function { gives: any(at(r, 1)?)?, takes: r[2..].iter().map(|&p| any(p)).collect::<Result<_>>()? },
                _ => Type::Other,
            };
            if here >= all {
                return Err("more types than there should be");
            }
            self.m.add_type(new);
        }
        if count.unwrap_or(0) == self.m.types.len() as u64 { Ok(()) } else { Err("fewer types than there should be") }
    }

    /// Records: the group's number, what it is of, then attributes, of which
    /// those with a name (kinds 3 and 4) are kept.
    fn attribute_groups(&mut self) -> Result<()> {
        loop {
            match self.s.next()? {
                Item::End => return Ok(()),
                Item::Block(_) => self.s.skip(),
                Item::Record(3) => {
                    let r = &self.s.record;
                    let (group, of) = (id(at(r, 0)?)?, id(at(r, 1)?)?);
                    let mut list = Vec::new();
                    let mut i = 2;
                    let word = |i: &mut usize| {
                        let from = (*i).min(r.len());
                        let n = r[from..].iter().position(|&c| c == 0).unwrap_or(r.len() - from);
                        *i = from + n + 1;
                        text(&r[from..from + n])
                    };
                    while i < r.len() {
                        i += 1;
                        match r[i - 1] {
                            0 => i += 1,
                            1 => i += 2,
                            3 => list.push((word(&mut i), String::new())),
                            4 => {
                                let key = word(&mut i);
                                list.push((key, word(&mut i)));
                            }
                            _ => return Err("an unknown attribute"),
                        }
                    }
                    self.groups.insert(group, (of, list));
                }
                Item::Record(_) => {}
            }
        }
    }

    fn attributes(&mut self) -> Result<()> {
        loop {
            match self.s.next()? {
                Item::End => return Ok(()),
                Item::Block(_) => self.s.skip(),
                Item::Record(2) => {
                    // Of the function itself, not of its arguments.
                    let of = self.s.record.iter().filter_map(|g| self.groups.get(&u32::try_from(*g).ok()?)).filter(|(of, _)| *of == u32::MAX);
                    // A list names a group once; no more of them than that.
                    let list: Vec<_> = of.flat_map(|(_, list)| list.iter().cloned()).take(64).collect();
                    self.m.attributes.push(list);
                }
                Item::Record(_) => self.m.attributes.push(Vec::new()),
            }
        }
    }

    /// `first`: the number of `values[0]`.
    fn constants(&mut self, values: &mut Vec<Value>, first: u32) -> Result<()> {
        let mut of = None;
        loop {
            let code = match self.s.next()? {
                Item::End => return Ok(()),
                Item::Block(_) => {
                    self.s.skip();
                    continue;
                }
                Item::Record(code) => code,
            };
            let r = &self.s.record;
            if code == 1 {
                of = Some(self.type_id(at(r, 0)?)?);
                continue;
            }
            let of = of.ok_or("a constant without a type")?;
            let t = self.m.of(of);
            let constant = match code {
                2 => Constant::Null,
                3 => Constant::Undef,
                4 => match t {
                    Type::Int(n) => Constant::Int(signed(at(r, 0)?) & u64::MAX >> (64 - n)),
                    _ => return Err("a number of no number's type"),
                },
                6 => match t {
                    Type::Half | Type::Float | Type::Double => Constant::Float(at(r, 0)?),
                    _ => Constant::Other,
                },
                7 => Constant::Aggregate(r.iter().map(|&v| id(v)).collect::<Result<_>>()?),
                8 | 22 => Constant::Data(r.clone()),
                9 => Constant::Data(r.iter().copied().chain([0]).collect()),
                11 => {
                    self.type_id(at(r, 1)?)?;
                    Constant::Cast(cast(at(r, 0)?)?, id(at(r, 2)?)?)
                }
                // With its element's type in front, or, older, without.
                12 | 20 => {
                    let mut pairs = &r[..];
                    let mut element = None;
                    if r.len() % 2 == 1 {
                        element = Some(self.type_id(r[0])?);
                        pairs = &r[1..];
                    }
                    if pairs.len() < 2 {
                        return Err("a record is too short");
                    }
                    let element = match (element, self.m.of(self.type_id(pairs[0])?)) {
                        (Some(e), _) => e,
                        (None, Type::Pointer { to, .. }) => *to,
                        _ => return Err("a pointer moved that is none"),
                    };
                    let ids = pairs.chunks_exact(2).map(|p| id(p[1])).collect::<Result<Vec<_>>>()?;
                    Constant::Gep { of: element, base: ids[0], indices: ids[1..].to_vec() }
                }
                _ => Constant::Other,
            };
            if first.checked_add(values.len() as u32 + 1).is_none() {
                return Err("too many values");
            }
            values.push(Value { kind: Kind::Constant(constant), of });
        }
    }

    fn metadata(&mut self) -> Result<()> {
        let mut name = None;
        loop {
            let code = match self.s.next()? {
                Item::End => return Ok(()),
                Item::Block(_) => {
                    self.s.skip();
                    continue;
                }
                Item::Record(code) => code,
            };
            let r = &self.s.record;
            let new = match code {
                1 => Meta::Text(text(r)),
                2 => {
                    self.type_id(at(r, 0)?)?;
                    Meta::Value(id(at(r, 1)?)?)
                }
                3 | 5 => Meta::Node(r.iter().map(|&p| p.checked_sub(1).map(id).transpose()).collect::<Result<_>>()?),
                4 => {
                    name = Some(text(r));
                    continue;
                }
                10 => {
                    let list = r.iter().map(|&p| id(p)).collect::<Result<_>>()?;
                    self.m.named.insert(name.take().ok_or("a list without a name")?, list);
                    continue;
                }
                6 | 11 => continue,
                _ => Meta::Other,
            };
            self.m.meta.push(new);
        }
    }

    fn names(&mut self) -> Result<()> {
        loop {
            match self.s.next()? {
                Item::End => return Ok(()),
                Item::Block(_) => self.s.skip(),
                Item::Record(1) => {
                    let r = &self.s.record;
                    let which = id(at(r, 0)?)?;
                    let name = text(&r[1..]);
                    match self.m.values.get(which as usize).map(|v| &v.kind) {
                        Some(&Kind::Function(f)) => self.m.functions[f as usize].name = name,
                        Some(&Kind::Global(g)) => self.m.globals[g as usize].name = name,
                        _ => {}
                    }
                }
                Item::Record(_) => {}
            }
        }
    }

    fn body(&mut self, which: u32) -> Result<Body> {
        let base = self.m.values.len() as u32;
        let Type::Function { takes, .. } = self.m.of(self.m.functions[which as usize].of).clone() else { return Err("a function has no function's type") };
        let mut b = Writer { body: Body::default(), base, relative: self.relative, block: 0 };
        b.body.values.extend(takes.iter().enumerate().map(|(i, &of)| Value { kind: Kind::Argument(i as u32), of }));
        let mut open = false; // a block that has no end yet
        loop {
            match self.s.next()? {
                Item::End => break,
                Item::Block(block::CONSTANTS) => self.constants(&mut b.body.values, base)?,
                Item::Block(_) => self.s.skip(),
                Item::Record(1) => {
                    let count = at(&self.s.record, 0)?;
                    // Each has at least its last instruction, of some bits.
                    if !b.body.blocks.is_empty() || count == 0 || count > 1 << 20 {
                        return Err("a function's number of blocks is wrong");
                    }
                    b.body.blocks.resize(count as usize, Vec::new());
                }
                // Lines of source.
                Item::Record(33 | 35) => {}
                Item::Record(code) => {
                    let block = b.block as usize;
                    if block >= b.body.blocks.len() {
                        return Err("an instruction behind the last block");
                    }
                    let (inst, gives) = b.read(&mut self.m, code, &self.s.record)?;
                    let gives = match gives {
                        Some(of) => {
                            b.body.values.push(Value { kind: Kind::Made(b.block), of });
                            Some(b.next() - 1)
                        }
                        None => None,
                    };
                    open = !inst.ends();
                    b.block += u32::from(!open);
                    b.body.blocks[block].push(Step { gives, inst });
                }
            }
        }
        if open || b.block as usize != b.body.blocks.len() || b.body.blocks.is_empty() {
            return Err("a function ends too early");
        }
        b.check()?;
        Ok(b.body)
    }
}

fn constant_uses(kind: &Kind) -> impl Iterator<Item = ValueId> + '_ {
    let (one, list): (Option<ValueId>, &[ValueId]) = match kind {
        Kind::Constant(Constant::Aggregate(list)) => (None, list),
        Kind::Constant(Constant::Cast(_, v)) => (Some(*v), &[]),
        Kind::Constant(Constant::Gep { base, indices, .. }) => (Some(*base), indices),
        _ => (None, &[]),
    };
    one.into_iter().chain(list.iter().copied())
}

/// Reads one function's instructions.
struct Writer {
    body: Body,
    base: u32,
    relative: bool,
    block: u32,
}

/// Goes through a record's operands.
struct Operands<'a> {
    r: &'a [u64],
    i: usize,
}

impl Operands<'_> {
    fn next(&mut self) -> Result<u64> {
        self.i += 1;
        at(self.r, self.i - 1)
    }

    fn more(&self) -> bool {
        self.i < self.r.len()
    }
}

impl Writer {
    fn next(&self) -> u32 {
        self.base + self.body.values.len() as u32
    }

    /// A value's number as an operand has it.
    fn number(&self, v: u64) -> Result<ValueId> {
        Ok(if self.relative { self.next().wrapping_sub(v as u32) } else { id(v)? })
    }

    fn value(&self, o: &mut Operands) -> Result<ValueId> {
        self.number(o.next()?)
    }

    fn type_of(&self, m: &Module, v: ValueId) -> Result<TypeId> {
        m.value(v, Some(&self.body)).map(|v| v.of).ok_or("no such value")
    }

    /// A value and its type, which stands behind it only when the value is
    /// yet to come.
    fn typed(&self, m: &Module, o: &mut Operands) -> Result<(ValueId, TypeId)> {
        let v = self.value(o)?;
        if v < self.next() {
            return Ok((v, self.type_of(m, v)?));
        }
        let t = id(o.next()?)?;
        if t as usize >= m.types.len() { Err("no such type") } else { Ok((v, t)) }
    }

    fn block(&self, v: u64) -> Result<u32> {
        if v < self.body.blocks.len() as u64 { Ok(v as u32) } else { Err("no such block") }
    }

    /// The instruction and the type of what it gives.
    fn read(&self, m: &mut Module, code: u32, r: &[u64]) -> Result<(Inst, Option<TypeId>)> {
        let o = &mut Operands { r, i: 0 };
        let known = |m: &Module, t: u64| if t < m.types.len() as u64 { Ok(t as TypeId) } else { Err("no such type") };
        Ok(match code {
            2 => {
                let (a, of) = self.typed(m, o)?;
                let b = self.value(o)?;
                use Binary::*;
                let op = [Add, Sub, Mul, UDiv, SDiv, URem, SRem, Shl, LShr, AShr, And, Or, Xor].get(o.next()? as usize).copied().ok_or("an unknown operation")?;
                (Inst::Binary(op, a, b), Some(of))
            }
            3 => {
                let (a, _) = self.typed(m, o)?;
                let to = known(m, o.next()?)?;
                (Inst::Cast(cast(o.next()?)?, a), Some(to))
            }
            43 => {
                o.next()?;
                let of = known(m, o.next()?)?;
                let (base, pointer) = self.typed(m, o)?;
                let Type::Pointer { space, .. } = *m.of(pointer) else { return Err("a pointer moved that is none") };
                let mut indices = Vec::new();
                while o.more() {
                    indices.push(self.typed(m, o)?.0);
                }
                let to = m.stepped(of, &indices, Some(&self.body))?;
                (Inst::Gep { of, base, indices }, Some(m.pointer(to, space)))
            }
            29 => {
                let (then, of) = self.typed(m, o)?;
                let other = self.value(o)?;
                let (on, _) = self.typed(m, o)?;
                (Inst::Select { on, then, other }, Some(of))
            }
            6 => {
                let (of, t) = self.typed(m, o)?;
                let (at, _) = self.typed(m, o)?;
                let Type::Vector { of: element, .. } = *m.of(t) else { return Err("an element of no vector") };
                (Inst::Extract { of, at }, Some(element))
            }
            7 => {
                let (into, t) = self.typed(m, o)?;
                let value = self.value(o)?;
                let (at, _) = self.typed(m, o)?;
                (Inst::Insert { into, value, at }, Some(t))
            }
            8 => {
                let (a, t) = self.typed(m, o)?;
                let b = self.value(o)?;
                let (mask, how) = self.typed(m, o)?;
                let (Type::Vector { of, .. }, Type::Vector { count, .. }) = (m.of(t), m.of(how)) else { return Err("an element of no vector") };
                let new = Type::Vector { of: *of, count: *count };
                (Inst::Shuffle { a, b, mask }, Some(m.simple(new)))
            }
            9 | 28 => {
                let (a, of) = self.typed(m, o)?;
                let b = self.value(o)?;
                use Predicate::*;
                let p = match o.next()? {
                    n @ 0..16 => Float(n as u8),
                    n @ 32..42 => [Eq, Ne, Ugt, Uge, Ult, Ule, Sgt, Sge, Slt, Sle][n as usize - 32],
                    _ => return Err("an unknown comparison"),
                };
                let bool = m.simple(Type::Int(1));
                let to = match *m.of(of) {
                    Type::Vector { count, .. } => m.simple(Type::Vector { of: bool, count }),
                    _ => bool,
                };
                (Inst::Compare(p, a, b), Some(to))
            }
            10 if r.is_empty() => (Inst::Return(None), None),
            10 => (Inst::Return(Some(self.typed(m, o)?.0)), None),
            11 => {
                let then = self.block(o.next()?)?;
                if !o.more() {
                    return Ok((Inst::Jump(then), None));
                }
                let other = self.block(o.next()?)?;
                (Inst::Branch { on: self.value(o)?, then, other }, None)
            }
            12 => {
                known(m, o.next()?)?;
                let (on, default) = (self.value(o)?, self.block(o.next()?)?);
                let mut cases = Vec::new();
                while o.more() {
                    cases.push((id(o.next()?)?, self.block(o.next()?)?));
                }
                (Inst::Switch { on, default, cases }, None)
            }
            15 => (Inst::Unreachable, None),
            16 => {
                let of = known(m, o.next()?)?;
                let mut from = Vec::new();
                while o.more() {
                    let v = o.next()?;
                    // Often of values to come, so with a sign.
                    let v = if self.relative { self.next().wrapping_sub(signed(v) as u32) } else { id(v)? };
                    from.push((v, self.block(o.next()?)?));
                }
                (Inst::Phi(from), Some(of))
            }
            19 => {
                let mut of = known(m, o.next()?)?;
                o.next()?;
                let count = id(o.next()?)?;
                if o.next()? >> 6 & 1 == 0 {
                    let Type::Pointer { to, .. } = *m.of(of) else { return Err("a variable is no pointer") };
                    of = to;
                }
                (Inst::Alloca { of, count }, Some(m.pointer(of, 0)))
            }
            20 | 41 => {
                let (from, t) = self.typed(m, o)?;
                let Type::Pointer { to, .. } = *m.of(t) else { return Err("a load from no pointer") };
                (Inst::Load { from }, Some(to))
            }
            44 | 45 => {
                let (to, _) = self.typed(m, o)?;
                (Inst::Store { to, value: self.typed(m, o)?.0 }, None)
            }
            26 | 27 => {
                let (of, t) = self.typed(m, o)?;
                let value = if code == 27 { Some(self.typed(m, o)?.0) } else { None };
                let path = r[o.i..].iter().map(|&p| id(p)).collect::<Result<Vec<_>>>()?;
                let part = m.part(t, &path)?;
                match value {
                    Some(value) => (Inst::InsertValue { into: of, value, path }, Some(t)),
                    None => (Inst::ExtractValue { of, path }, Some(part)),
                }
            }
            34 => {
                o.next()?;
                let how = o.next()?;
                if how >> 17 & 1 == 1 {
                    o.next()?;
                }
                if how >> 15 & 1 == 1 {
                    known(m, o.next()?)?;
                }
                let (callee, _) = self.typed(m, o)?;
                let Some(&Kind::Function(f)) = m.value(callee, None).map(|v| &v.kind) else { return Err("a call of what is no function") };
                let Type::Function { gives, takes } = m.of(m.functions[f as usize].of) else { return Err("a call of what is no function") };
                let mut args = Vec::with_capacity(takes.len());
                for &t in takes {
                    // A debugger's metadata has numbers of its own.
                    if *m.of(t) == Type::Metadata {
                        o.next()?;
                    } else {
                        args.push(self.value(o)?);
                    }
                }
                let gives = Some(*gives).filter(|&g| *m.of(g) != Type::Void);
                (Inst::Call { callee, args }, gives)
            }
            46 => {
                let (at, _) = self.typed(m, o)?;
                let (compare, t) = self.typed(m, o)?;
                let value = self.value(o)?;
                let bool = m.simple(Type::Int(1));
                let both = m.simple(Type::Struct { parts: vec![t, bool], packed: false, name: String::new() });
                (Inst::CompareSwap { at, compare, value }, Some(both))
            }
            38 => {
                let (at, t) = self.typed(m, o)?;
                let value = self.value(o)?;
                use Rmw::*;
                let op = [Swap, Add, Sub, And, Nand, Or, Xor, Max, Min, UMax, UMin].get(o.next()? as usize).copied().ok_or("an unknown operation")?;
                let Type::Pointer { to, .. } = *m.of(t) else { return Err("a change of no pointer") };
                (Inst::Rmw { op, at, value }, Some(to))
            }
            36 => (Inst::Fence, None),
            _ => return Err("an instruction that no shader has"),
        })
    }

    /// Whether every value that is used is made somewhere.
    fn check(&self) -> Result<()> {
        let end = self.next();
        let mut good = true;
        for step in self.body.blocks.iter().flatten() {
            step.inst.uses(&mut |v| good &= v < end);
            match &step.inst {
                Inst::Phi(from) => good &= from.iter().all(|f| f.0 < end),
                Inst::Switch { cases, .. } => good &= cases.iter().all(|c| c.0 < end),
                _ => {}
            }
        }
        if good { Ok(()) } else { Err("no such value") }
    }
}
