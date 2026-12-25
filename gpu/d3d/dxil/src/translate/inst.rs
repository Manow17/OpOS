//! LLVM's own instructions: arithmetic, comparisons, conversions, vectors.

use super::*;
use crate::module::Predicate;

impl<'a> Cx<'a> {
    /// An instruction that gives nothing, or whose result nobody wants.
    pub fn effect(&mut self, inst: &'a Inst) -> Result<()> {
        match inst {
            Inst::Store { to, value } => self.store_to(*to, *value),
            Inst::Call { callee, args } => self.call(*callee, args, None).map(drop),
            // What ends a block is written with the tree.
            Inst::Return(_) | Inst::Jump(_) | Inst::Branch { .. } | Inst::Switch { .. } | Inst::Unreachable => Ok(()),
            Inst::Fence => {
                self.e.act(Op::Barrier { group: false, memory: true });
                Ok(())
            }
            _ => broken("an instruction whose value is lost"),
        }
    }

    /// An instruction that gives value `v` of type `of`.
    pub fn make(&mut self, inst: &'a Inst, v: ValueId, of: TypeId) -> Result<Val> {
        Ok(match inst {
            Inst::Binary(op, a, b) => {
                let t = self.same(*a, *b)?;
                let (a, b) = (self.val(*a)?, self.val(*b)?);
                self.each(t, &a, &b, 0, &mut |cx, num, a, b| cx.binary(*op, num, a, b))?
            }
            Inst::Compare(p, a, b) => {
                let t = self.same(*a, *b)?;
                let (a, b) = (self.val(*a)?, self.val(*b)?);
                self.each(t, &a, &b, 0, &mut |cx, num, a, b| cx.compare(*p, num, a, b))?
            }
            Inst::Cast(Cast::Bitcast | Cast::AddressSpace, a) if matches!(self.m.of(of), Ir::Pointer { .. }) => Val::One(self.pointer(*a)?.1),
            Inst::Cast(op, a) => {
                let from = self.type_id(*a)?;
                let a = self.val(*a)?;
                self.cast(*op, &a, from, of)?
            }
            Inst::Select { on, then, other } => {
                if self.same(*then, *other)? != of {
                    return broken("two sides differ in type");
                }
                if self.num(self.type_id(*on)?) != Some(Num::Bool) {
                    return self.select_each(*on, *then, *other);
                }
                let on = self.one(*on)?;
                let (a, b) = (self.side(*then, v)?, self.side(*other, v)?);
                let both: Vec<Value> = a.into_iter().zip(b).map(|(a, b)| self.e.select(on, a, b)).collect();
                self.shape(of, &mut both.into_iter(), 0)?
            }
            Inst::Alloca { .. } => Val::One(self.pointer(v)?.1),
            Inst::Gep { of, base, indices } => {
                let (_, start) = self.pointer(*base)?;
                let by = self.offset(*of, indices)?;
                Val::One(self.bin(Bin::Add, start, by))
            }
            Inst::Load { from } => self.load_from(*from, of)?,
            Inst::Rmw { op, at, value } => {
                let old = self.change(*op, *at, *value)?;
                self.shape(of, &mut core::iter::once(old), 0)?
            }
            Inst::CompareSwap { at, compare, value } => {
                let both = self.swap(*at, *compare, *value)?;
                self.shape(of, &mut both.into_iter(), 0)?
            }
            Inst::ExtractValue { of, path } => {
                let mut v = self.val(*of)?;
                for &i in path {
                    v = match &v {
                        Val::Many(parts) => parts.get(i as usize).cloned().ok_or(Refused::Broken("no such part"))?,
                        Val::One(_) => return broken("no such part"),
                    };
                }
                v
            }
            Inst::InsertValue { into, value, path } => {
                let (into, value) = (self.val(*into)?, self.val(*value)?);
                insert(&into, value, path)?
            }
            Inst::Extract { of, at } => {
                let Val::Many(parts) = self.val(*of)? else { return broken("an element of no vector") };
                if let Some(i) = self.number(*at) {
                    parts.get(i as usize).cloned().ok_or(Refused::Broken("no such part"))?
                } else {
                    let index = self.vector_index(*at)?;
                    let mut got = scalars(&parts[0]);
                    for (i, part) in parts.iter().enumerate().skip(1) {
                        let is = self.is(Cmp::Eq, index, i as u32);
                        got = got.iter().zip(scalars(part)).map(|(&old, new)| self.e.select(is, new, old)).collect();
                    }
                    Val::One(got[0])
                }
            }
            Inst::Insert { into, value, at } => {
                let Val::Many(parts) = self.val(*into)? else { return broken("an element of no vector") };
                let new = self.one(*value)?;
                let fixed = self.number(*at);
                let index = if fixed.is_none() { self.vector_index(*at)? } else { Value(0) };
                let mut out = Vec::with_capacity(parts.len());
                for (i, part) in parts.iter().enumerate() {
                    let Val::One(old) = *part else { return broken("a scalar is missing") };
                    if self.e.type_of(old) != self.e.type_of(new) {
                        return broken("a vector's element has another type");
                    }
                    out.push(Val::One(match fixed {
                        Some(n) => if n == i as u64 { new } else { old },
                        None => {
                            let is = self.is(Cmp::Eq, index, i as u32);
                            self.e.select(is, new, old)
                        }
                    }));
                }
                Val::Many(out.into())
            }
            Inst::Shuffle { a, b, mask } => {
                self.same(*a, *b)?;
                let (Val::Many(a), Val::Many(b)) = (self.val(*a)?, self.val(*b)?) else { return broken("an element of no vector") };
                let Val::Many(mask) = self.val(*mask)? else { return broken("an element of no vector") };
                let mut out = Vec::with_capacity(mask.len());
                for m in mask.iter() {
                    let Val::One(m) = m else { return broken("a scalar is missing") };
                    let i = self.e.known(*m).ok_or(Refused::Broken("vectors mixed by what is not constant"))? as usize;
                    out.push(a.iter().chain(b.iter()).nth(i).cloned().ok_or(Refused::Broken("no such part"))?);
                }
                Val::Many(out.into())
            }
            _ => return broken("an instruction that gives nothing"),
        })
    }

    fn vector_index(&mut self, at: ValueId) -> Result<Value> {
        match self.num_of(at)? {
            Num::Int(64) => {
                let v = self.one(at)?;
                Ok(self.e.convert(Conv::Narrow, Type::I32, v))
            }
            Num::Int(_) => self.one(at),
            _ => broken("an element of a number that is none"),
        }
    }

    /// The type of two operands.
    fn same(&self, a: ValueId, b: ValueId) -> Result<TypeId> {
        let t = self.type_id(a)?;
        if self.type_id(b)? == t { Ok(t) } else { broken("two sides differ in type") }
    }

    /// One side of a Select that gives `v`.
    fn side(&mut self, side: ValueId, v: ValueId) -> Result<Vec<Value>> {
        if self.undefined(side) && matches!(self.what[(v - self.base) as usize], What::Handle(_)) {
            return Ok(vec![self.e.int(0)]);
        }
        self.like(side, v)
    }

    /// A vector chosen element by element.
    fn select_each(&mut self, on: ValueId, then: ValueId, other: ValueId) -> Result<Val> {
        let (Val::Many(on), Val::Many(a), Val::Many(b)) = (self.val(on)?, self.val(then)?, self.val(other)?) else { return broken("a choice by no condition") };
        if on.len() != a.len() || a.len() != b.len() {
            return broken("two sides differ in type");
        }
        let mut out = Vec::with_capacity(on.len());
        for ((on, a), b) in on.iter().zip(a.iter()).zip(b.iter()) {
            let (Val::One(on), Val::One(a), Val::One(b)) = (on, a, b) else { return broken("a scalar is missing") };
            if self.e.type_of(*on) != Type::Bool {
                return broken("a choice by no condition");
            }
            out.push(Val::One(self.e.select(*on, *a, *b)));
        }
        Ok(Val::Many(out.into()))
    }

    /// Does the same to every pair of scalars.
    fn each(&mut self, t: TypeId, a: &Val, b: &Val, depth: u32, f: &mut dyn FnMut(&mut Self, Num, Value, Value) -> Result<Value>) -> Result<Val> {
        match (a, b, self.m.of(t)) {
            (Val::One(a), Val::One(b), _) => {
                let num = self.num(t).ok_or(Refused::Broken("a scalar is missing"))?;
                Ok(Val::One(f(self, num, *a, *b)?))
            }
            (Val::Many(a), Val::Many(b), Ir::Vector { of, .. }) if depth == 0 => {
                Ok(Val::Many(a.iter().zip(b.iter()).map(|(a, b)| self.each(*of, a, b, 1, f)).collect::<Result<_>>()?))
            }
            _ => broken("arithmetic with what is no number"),
        }
    }

    // Integers.

    /// With the sign of its `bits` bits in all of them.
    pub fn signed(&mut self, v: Value, bits: u32) -> Value {
        if bits >= 32 {
            return v;
        }
        let by = 32 - bits;
        let v = self.with(Bin::Shl, v, by);
        self.with(Bin::Shr, v, by)
    }

    /// The bits that the type has.
    pub fn cut(&mut self, v: Value, bits: u32) -> Value {
        if bits < 32 { self.with(Bin::And, v, (1 << bits) - 1) } else { v }
    }

    pub fn binary(&mut self, op: Binary, num: Num, a: Value, b: Value) -> Result<Value> {
        use Binary::*;
        match num {
            Num::Bool => Ok(match op {
                Add | Sub | Xor => self.bin(Bin::Xor, a, b),
                Mul | And => self.bin(Bin::And, a, b),
                Or => self.bin(Bin::Or, a, b),
                _ => return broken("the operation does not take this type"),
            }),
            Num::Int(bits) => {
                let (mut a, mut b) = (a, b);
                match op {
                    SDiv | SRem | AShr => a = self.signed(a, bits),
                    _ => {}
                }
                match op {
                    SDiv | SRem => b = self.signed(b, bits),
                    Shl | LShr | AShr if bits < 32 => b = self.with(Bin::And, b, bits - 1),
                    _ => {}
                }
                let op = match op {
                    Add => Bin::Add,
                    Sub => Bin::Sub,
                    Mul => Bin::Mul,
                    UDiv => Bin::DivU,
                    SDiv => Bin::Div,
                    URem => Bin::RemU,
                    SRem => Bin::Rem,
                    Shl => Bin::Shl,
                    LShr => Bin::ShrU,
                    AShr => Bin::Shr,
                    And => Bin::And,
                    Or => Bin::Or,
                    Xor => Bin::Xor,
                };
                let v = self.bin(op, a, b);
                Ok(if matches!(op, Bin::DivU if bits < 32) || !matches!(op, Bin::And | Bin::Or | Bin::Xor | Bin::ShrU | Bin::DivU) { self.cut(v, bits) } else { v })
            }
            _ => {
                let v = match op {
                    Add => self.bin(Bin::Add, a, b),
                    Sub => self.bin(Bin::Sub, a, b),
                    Mul => self.bin(Bin::Mul, a, b),
                    SDiv => self.bin(Bin::Div, a, b),
                    SRem => self.remainder(num, a, b),
                    _ => return broken("the operation does not take this type"),
                };
                Ok(self.round(num, v))
            }
        }
    }

    // Comparisons.

    fn compare(&mut self, p: Predicate, num: Num, a: Value, b: Value) -> Result<Value> {
        use Predicate::*;
        let (mut a, mut b) = (a, b);
        if let Float(bits) = p {
            if !num.float() {
                return broken("the operation does not take this type");
            }
            return Ok(self.compare_floats(bits, a, b));
        }
        if num.float() {
            return broken("the operation does not take this type");
        }
        let bits = match num {
            Num::Bool if !matches!(p, Eq | Ne) => {
                (a, b) = (self.bit(a), self.bit(b));
                1
            }
            Num::Int(bits) => bits,
            _ => 32,
        };
        if matches!(p, Sgt | Sge | Slt | Sle) {
            (a, b) = (self.signed(a, bits), self.signed(b, bits));
        }
        Ok(match p {
            Eq => self.e.cmp(Cmp::Eq, a, b),
            Ne => self.e.cmp(Cmp::Ne, a, b),
            Ugt => self.e.cmp(Cmp::LtU, b, a),
            Uge => self.e.cmp(Cmp::LeU, b, a),
            Ult => self.e.cmp(Cmp::LtU, a, b),
            Ule => self.e.cmp(Cmp::LeU, a, b),
            Sgt => self.e.cmp(Cmp::Lt, b, a),
            Sge => self.e.cmp(Cmp::Le, b, a),
            Slt => self.e.cmp(Cmp::Lt, a, b),
            _ => self.e.cmp(Cmp::Le, a, b),
        })
    }

    fn compare_floats(&mut self, bits: u8, a: Value, b: Value) -> Value {
        // Unordered or something: not the ordered opposite.
        if bits & 8 != 0 && bits != 14 {
            let v = self.compare_floats(!bits & 7, a, b);
            return self.e.un(Un::Not, v);
        }
        match bits {
            0 => self.e.bool(false),
            1 => self.e.cmp(Cmp::Eq, a, b),
            2 => self.e.cmp(Cmp::Lt, b, a),
            3 => self.e.cmp(Cmp::Le, b, a),
            4 => self.e.cmp(Cmp::Lt, a, b),
            5 => self.e.cmp(Cmp::Le, a, b),
            6 => {
                let (less, more) = (self.e.cmp(Cmp::Lt, a, b), self.e.cmp(Cmp::Lt, b, a));
                self.bin(Bin::Or, less, more)
            }
            7 => {
                let (a, b) = (self.e.cmp(Cmp::Eq, a, a), self.e.cmp(Cmp::Eq, b, b));
                self.bin(Bin::And, a, b)
            }
            _ => self.e.cmp(Cmp::Ne, a, b),
        }
    }

    // Conversions.

    /// 1 or 0.
    pub fn bit(&mut self, v: Value) -> Value {
        let (one, zero) = (self.e.int(1), self.e.int(0));
        self.e.select(v, one, zero)
    }

    pub fn cast(&mut self, op: Cast, v: &Val, from: TypeId, to: TypeId) -> Result<Val> {
        match (v, self.m.of(from), self.m.of(to)) {
            (Val::One(v), _, _) => {
                let (Some(from), Some(to)) = (self.num(from), self.num(to)) else { return lacks("a pointer made a number") };
                Ok(Val::One(self.cast_one(op, *v, from, to)?))
            }
            (Val::Many(parts), Ir::Vector { of: a, count }, Ir::Vector { of: b, count: n }) if count == n => {
                let (Some(from), Some(to)) = (self.num(*a), self.num(*b)) else { return lacks("a pointer made a number") };
                let parts = scalars(&Val::Many(parts.clone()));
                Ok(Val::Many(parts.into_iter().map(|v| self.cast_one(op, v, from, to).map(Val::One)).collect::<Result<_>>()?))
            }
            _ => lacks("a conversion between vectors of different lengths"),
        }
    }

    fn cast_one(&mut self, op: Cast, v: Value, from: Num, to: Num) -> Result<Value> {
        const WRONG: Refused = Refused::Broken("no such conversion");
        let whole = |n: Num| match n {
            Num::Bool => Ok(1),
            Num::Int(bits) => Ok(bits),
            _ => Err(WRONG),
        };
        Ok(match op {
            Cast::Trunc => {
                let (a, b) = (whole(from)?, whole(to)?);
                if b >= a {
                    return Err(WRONG);
                }
                let v = if a == 64 { self.e.convert(Conv::Narrow, Type::I32, v) } else { v };
                self.narrow(v, b)
            }
            Cast::ZExt | Cast::SExt => {
                let (a, b) = (whole(from)?, whole(to)?);
                if b <= a {
                    return Err(WRONG);
                }
                let signed = op == Cast::SExt;
                let v = match a {
                    1 if signed => self.e.convert(Conv::BoolToInt, Type::I32, v),
                    1 => self.bit(v),
                    _ if signed => self.signed(v, a),
                    _ => v,
                };
                match b {
                    64 => self.e.convert(if signed { Conv::Widen } else { Conv::WidenU }, Type::I64, v),
                    _ if signed => self.cut(v, b),
                    _ => v,
                }
            }
            Cast::FpToUi | Cast::FpToSi => {
                let bits = whole(to)?;
                if !from.float() {
                    return Err(WRONG);
                }
                let v = self.e.convert(if op == Cast::FpToUi { Conv::FloatToUint } else { Conv::FloatToInt }, if bits == 64 { Type::I64 } else { Type::I32 }, v);
                if bits == 64 { v } else { self.narrow(v, bits) }
            }
            Cast::UiToFp | Cast::SiToFp => {
                let bits = whole(from)?;
                if !to.float() {
                    return Err(WRONG);
                }
                let signed = op == Cast::SiToFp;
                let v = match bits {
                    1 if signed => self.e.convert(Conv::BoolToInt, Type::I32, v),
                    1 => self.bit(v),
                    _ if signed => self.signed(v, bits),
                    _ => v,
                };
                let v = self.e.convert(if signed { Conv::IntToFloat } else { Conv::UintToFloat }, to.form(), v);
                self.round(to, v)
            }
            Cast::FpTrunc | Cast::FpExt => match (from, to) {
                (Num::Double, Num::Float) if op == Cast::FpTrunc => self.e.convert(Conv::Narrow, Type::F32, v),
                (Num::Double, Num::Half) if op == Cast::FpTrunc => {
                    let v = self.e.convert(Conv::Narrow, Type::F32, v);
                    self.shorten(v)
                }
                (Num::Float, Num::Half) if op == Cast::FpTrunc => self.shorten(v),
                (Num::Half, Num::Float) if op == Cast::FpExt => v,
                (Num::Half | Num::Float, Num::Double) if op == Cast::FpExt => self.e.convert(Conv::Widen, Type::F64, v),
                _ => return Err(WRONG),
            },
            Cast::Bitcast => match (from, to) {
                (a, b) if a == b => v,
                (Num::Int(32) | Num::Float, Num::Int(32) | Num::Float) | (Num::Int(64) | Num::Double, Num::Int(64) | Num::Double) => self.e.convert(Conv::Bits, to.form(), v),
                (Num::Int(16), Num::Half) => self.e.convert(Conv::HalfToFloat, Type::F32, v),
                (Num::Half, Num::Int(16)) => self.half_bits(v),
                _ => return Err(WRONG),
            },
            Cast::PtrToInt | Cast::IntToPtr | Cast::AddressSpace => return lacks("a pointer made a number"),
        })
    }

    fn narrow(&mut self, v: Value, bits: u32) -> Value {
        if bits == 1 {
            let v = self.with(Bin::And, v, 1);
            return self.is(Cmp::Ne, v, 0);
        }
        self.cut(v, bits)
    }
}

/// The value with one of its parts another.
fn insert(into: &Val, value: Val, path: &[u32]) -> Result<Val> {
    // From the inside out, without a call for each step.
    let mut levels: Vec<(Rc<[Val]>, usize)> = Vec::new();
    let mut now = into.clone();
    for &i in path {
        let Val::Many(parts) = now else { return broken("no such part") };
        now = parts.get(i as usize).cloned().ok_or(Refused::Broken("no such part"))?;
        levels.push((parts, i as usize));
    }
    if !alike(&now, &value) {
        return broken("a part of another type");
    }
    let mut new = value;
    for (parts, i) in levels.into_iter().rev() {
        new = Val::Many(parts.iter().enumerate().map(|(k, p)| if k == i { new.clone() } else { p.clone() }).collect());
    }
    Ok(new)
}

fn alike(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::One(_), Val::One(_)) => true,
        (Val::Many(a), Val::Many(b)) => a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| alike(a, b)),
        _ => false,
    }
}
