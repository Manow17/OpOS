//! Operations that are worked out here, or that something shorter says: on
//! constants what `opos_shader::arith` gives, else only what holds to the bit
//! for every operand. For floats that is little: a zero has a sign, a NaN is
//! in nobody's order, and arithmetic makes zeros of denormals.
//!
//! Constants are made once each, before everything else: a compiler puts them
//! into its instructions, wherever they stand.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_shader::arith;
use opos_shader::*;

/// What is known of a value.
#[derive(Clone, Default)]
pub struct Fact {
    /// The arithmetic that made it, on values that are seen where it is.
    pub op: Option<Op>,
    /// Never a denormal f32: arithmetic leaves it as it is.
    clean: bool,
    /// Never a NaN.
    number: bool,
    /// A float without a fraction, or no number.
    whole: bool,
}

/// What an operation comes to.
#[derive(Clone, PartialEq, Debug)]
pub enum New {
    Value(Value),
    Op(Op),
}

/// All values of a shader that is being written.
#[derive(Default)]
pub struct Values {
    pub types: Vec<Type>,
    pub constants: Vec<Inst>,
    facts: Vec<Fact>,
    pool: BTreeMap<(u8, u64), Value>,
}

/// All bits of a type.
fn ones(t: Type) -> u64 {
    match t {
        Type::Bool => 1,
        Type::I32 | Type::F32 => u32::MAX.into(),
        _ => u64::MAX,
    }
}

/// The bits of 1, of a number type.
fn one(t: Type) -> u64 {
    match t {
        Type::F32 => 1f32.to_bits().into(),
        Type::F64 => 1f64.to_bits(),
        _ => 1,
    }
}

fn sign(t: Type) -> u64 {
    if width(t) == 64 { 1 << 63 } else { 1 << 31 }
}

fn width(t: Type) -> u64 {
    if matches!(t, Type::I64 | Type::F64) { 64 } else { 32 }
}

fn float(t: Type) -> bool {
    matches!(t, Type::F32 | Type::F64)
}

fn commutes(op: Bin, t: Type) -> bool {
    match op {
        Bin::Add | Bin::Mul | Bin::MulLegacy | Bin::MulHigh | Bin::MulHighU | Bin::MinU | Bin::MaxU | Bin::And | Bin::Or | Bin::Xor => true,
        // Of two zeros floats give the first.
        Bin::Min | Bin::Max => !float(t),
        _ => false,
    }
}

fn associates(op: Bin, t: Type) -> bool {
    !float(t) && matches!(op, Bin::Add | Bin::Mul | Bin::Min | Bin::Max | Bin::MinU | Bin::MaxU | Bin::And | Bin::Or | Bin::Xor)
}

/// The right side that changes no whole number or bool, and the one that
/// decides alone.
fn special(op: Bin, t: Type) -> (Option<u64>, Option<(u64, u64)>) {
    let (all, top) = (ones(t), sign(t));
    let same = |x| Some((x, x));
    match op {
        Bin::Add | Bin::Sub | Bin::Shl | Bin::Shr | Bin::ShrU => (Some(0), None),
        Bin::Mul => (Some(1), same(0)),
        Bin::MulHigh | Bin::MulHighU => (None, same(0)),
        Bin::And => (Some(all), same(0)),
        Bin::Or => (Some(0), same(all)),
        Bin::Xor => (Some(0), None),
        Bin::Div | Bin::DivU => (Some(1), Some((0, all))),
        Bin::Rem | Bin::RemU => (None, Some((1, 0))),
        Bin::MinU => (Some(all), same(0)),
        Bin::MaxU => (Some(0), same(all)),
        Bin::Min => (Some(top - 1), same(top)),
        Bin::Max => (Some(top), same(top - 1)),
        Bin::MulLegacy => (None, None),
    }
}

/// Whether a float `x op right` is `x` but for denormals.
fn idle(op: Bin, t: Type, right: u64) -> bool {
    match op {
        Bin::Add => right == sign(t),
        Bin::Sub => right == 0,
        Bin::Mul | Bin::Div => right == one(t),
        _ => false,
    }
}

/// 1 / `x`, where that is exact: of powers of two.
fn inverse(t: Type, x: u64) -> Option<u64> {
    let (fraction, most) = if t == Type::F64 { (52, 0x7ff) } else { (23, 0xff) };
    let exponent = x >> fraction & most;
    let normal = (1..most - 1).contains(&exponent) && x & ((1 << fraction) - 1) == 0;
    normal.then(|| x & sign(t) | (most - 1 - exponent) << fraction)
}

impl Values {
    /// A value that `op` makes, or one of those it makes.
    pub fn add(&mut self, t: Type, fact: Fact) -> Value {
        self.types.push(t);
        self.facts.push(fact);
        Value(self.types.len() as u32 - 1)
    }

    pub fn constant(&mut self, t: Type, bits: u64) -> Value {
        if let Some(&v) = self.pool.get(&(t as u8, bits)) {
            return v;
        }
        let op = Op::Const(t, bits);
        let v = self.add(t, self.learn(&op));
        self.constants.push(Inst { first: v, count: 1, op });
        self.pool.insert((t as u8, bits), v);
        v
    }

    pub fn of(&self, v: Value) -> Type {
        self.types[v.0 as usize]
    }

    fn fact(&self, v: Value) -> &Fact {
        &self.facts[v.0 as usize]
    }

    pub fn op(&self, v: Value) -> Option<&Op> {
        self.fact(v).op.as_ref()
    }

    /// The bits, of a constant.
    pub fn bits(&self, v: Value) -> Option<u64> {
        match self.op(v) {
            Some(Op::Const(_, bits)) => Some(*bits),
            _ => None,
        }
    }

    /// Whether it is never a NaN.
    fn number(&self, v: Value) -> bool {
        !float(self.of(v)) || self.fact(v).number
    }

    /// Whether arithmetic gives the value back as it is.
    fn clean(&self, v: Value) -> bool {
        self.of(v) != Type::F32 || self.fact(v).clean
    }

    /// What the results of `op` are known to be.
    pub fn learn(&self, op: &Op) -> Fact {
        let f = |v: &Value| self.fact(*v);
        let is = |v: &Value| self.of(*v);
        let (mut clean, mut number, mut whole) = (false, false, false);
        let mut arithmetic = true;
        match op {
            Op::Const(t, v) => {
                let (x, y) = (f32::from_bits(*v as u32), f64::from_bits(*v));
                clean = !x.is_subnormal();
                number = if *t == Type::F64 { !y.is_nan() } else { *t != Type::F32 || !x.is_nan() };
            }
            Op::Unary(op, a) => {
                clean = true;
                let rounds = matches!(op, Un::Floor | Un::Ceil | Un::Trunc | Un::RoundEven);
                let signs = matches!(op, Un::Neg | Un::Abs);
                number = !float(is(a)) || *op == Un::Saturate || (rounds || signs) && self.number(*a);
                whole = rounds || signs && f(a).whole;
            }
            Op::Binary(op, a, b) => {
                clean = true;
                let picks = matches!(op, Bin::Min | Bin::Max);
                number = !float(is(a)) || picks && (self.number(*a) || self.number(*b));
                whole = picks && f(a).whole && f(b).whole;
            }
            Op::Ternary(_, a, ..) => (clean, number) = (true, !float(is(a))),
            Op::Compare(..) => (clean, number) = (true, true),
            Op::Select(_, a, b) => (clean, number, whole) = (f(a).clean && f(b).clean, self.number(*a) && self.number(*b), f(a).whole && f(b).whole),
            Op::Convert(c, to, a) => match c {
                Conv::IntToFloat | Conv::UintToFloat => (clean, number, whole) = (true, true, true),
                Conv::HalfToFloat => clean = true,
                Conv::Widen if *to == Type::F64 => number = self.number(*a),
                _ => number = !float(*to),
            },
            Op::Slope { .. } => (clean, arithmetic) = (true, false),
            _ => arithmetic = false,
        }
        Fact { op: arithmetic.then(|| op.clone()), clean, number, whole }
    }

    /// `op` as short as it gets.
    pub fn simplify(&mut self, op: Op) -> New {
        let mut op = op;
        // Each step makes it simpler; the bound is for the reader.
        for _ in 0..32 {
            match self.step(&op) {
                Some(New::Op(next)) => op = next,
                Some(done) => return done,
                None => break,
            }
        }
        New::Op(op)
    }

    fn step(&mut self, op: &Op) -> Option<New> {
        match *op {
            Op::Unary(op, a) => self.unary(op, a),
            Op::Binary(op, a, b) => self.binary(op, a, b),
            Op::Ternary(op, a, b, c) => self.ternary(op, a, b, c),
            Op::Compare(op, a, b) => self.compare(op, a, b),
            Op::Select(on, a, b) => self.select(on, a, b),
            Op::Convert(c, to, a) => self.convert(c, to, a),
            Op::Slope { value, .. } => {
                let x = self.bits(value)?;
                self.is(Type::F32, arith::binary(Bin::Sub, Type::F32, x, x))
            }
            _ => None,
        }
    }

    fn is(&mut self, t: Type, bits: u64) -> Option<New> {
        Some(New::Value(self.constant(t, bits)))
    }

    /// The value behind one that only had its denormals taken away: the same to
    /// whoever takes them away as well.
    fn bare(&self, v: Value) -> Value {
        let mut v = v;
        while self.of(v) == Type::F32
            && let Some(Op::Binary(op, a, b)) = self.op(v)
            && self.bits(*b).is_some_and(|b| idle(*op, Type::F32, b))
        {
            v = *a;
        }
        v
    }

    fn unary(&mut self, op: Un, a: Value) -> Option<New> {
        let t = self.of(a);
        if let Some(x) = self.bits(a) {
            return self.is(t, arith::unary(op, t, x));
        }
        let bare = self.bare(a);
        if bare != a {
            return Some(New::Op(Op::Unary(op, bare)));
        }
        if self.fact(a).whole && self.clean(a) && matches!(op, Un::Floor | Un::Ceil | Un::Trunc | Un::RoundEven) {
            return Some(New::Value(a));
        }
        match (op, self.op(a)?) {
            (Un::Not, Op::Unary(Un::Not, x)) | (Un::ReverseBits, Op::Unary(Un::ReverseBits, x)) => Some(New::Value(*x)),
            (Un::Neg, Op::Unary(Un::Neg, x)) if self.clean(*x) => Some(New::Value(*x)),
            (Un::Abs, Op::Unary(Un::Neg, x)) => Some(New::Op(Op::Unary(op, *x))),
            (Un::Abs, Op::Unary(Un::Abs, _)) | (Un::Saturate, Op::Unary(Un::Saturate, _)) => Some(New::Value(a)),
            (Un::Not, Op::Compare(c, x, y)) => {
                let (x, y) = (*x, *y);
                let ordered = self.number(x) && self.number(y);
                let (c, x, y) = match c {
                    Cmp::Eq => (Cmp::Ne, x, y),
                    Cmp::Ne => (Cmp::Eq, x, y),
                    Cmp::Lt if ordered => (Cmp::Le, y, x),
                    Cmp::Le if ordered => (Cmp::Lt, y, x),
                    Cmp::LtU => (Cmp::LeU, y, x),
                    Cmp::LeU => (Cmp::LtU, y, x),
                    _ => return None,
                };
                Some(New::Op(Op::Compare(c, x, y)))
            }
            _ => None,
        }
    }

    fn binary(&mut self, op: Bin, a: Value, b: Value) -> Option<New> {
        let t = self.of(a);
        let (x, y) = (self.bits(a), self.bits(b));
        if let (Some(x), Some(y)) = (x, y) {
            return self.is(t, arith::binary(op, t, x, y));
        }
        // Constants to the right, else what was there first to the left.
        if commutes(op, t) && if x.is_some() || y.is_some() { x.is_some() } else { a.0 > b.0 } {
            return Some(New::Op(Op::Binary(op, b, a)));
        }
        if float(t) { self.floats(op, t, [a, b], [x, y]) } else { self.integers(op, t, [a, b], [x, y]) }
    }

    /// What `v` is the negative of.
    fn negative(&self, v: Value) -> Option<Value> {
        match self.op(v) {
            Some(Op::Unary(Un::Neg, x)) => Some(*x),
            _ => None,
        }
    }

    fn floats(&mut self, op: Bin, t: Type, [a, b]: [Value; 2], [x, y]: [Option<u64>; 2]) -> Option<New> {
        let again = |op, a, b| Some(New::Op(Op::Binary(op, a, b)));
        let (p, q) = (self.bare(a), self.bare(b));
        if (p, q) != (a, b) {
            return again(op, p, q);
        }
        if y.is_some_and(|y| idle(op, t, y)) && self.clean(a) {
            return Some(New::Value(a));
        }
        let (minus_a, minus_b) = (self.negative(a), self.negative(b));
        match (op, minus_a, minus_b) {
            (Bin::Min | Bin::Max, ..) if a == b && self.clean(a) => Some(New::Value(a)),
            (Bin::Mul, ..) if y == Some(one(t) | sign(t)) => Some(New::Op(Op::Unary(Un::Neg, a))),
            (Bin::Mul, Some(a), Some(b)) => again(op, a, b),
            (Bin::Sub, ..) if x == Some(sign(t)) => Some(New::Op(Op::Unary(Un::Neg, b))),
            (Bin::Sub, _, Some(b)) => again(Bin::Add, a, b),
            (Bin::Add, _, Some(b)) => again(Bin::Sub, a, b),
            (Bin::Add, Some(a), _) => again(Bin::Sub, b, a),
            (Bin::Div, ..) => {
                let by = self.constant(t, inverse(t, y?)?);
                again(Bin::Mul, a, by)
            }
            _ => None,
        }
    }

    fn integers(&mut self, op: Bin, t: Type, [a, b]: [Value; 2], [x, y]: [Option<u64>; 2]) -> Option<New> {
        let again = |op, a, b| Some(New::Op(Op::Binary(op, a, b)));
        let shifts = matches!(op, Bin::Shl | Bin::Shr | Bin::ShrU);
        if a == b {
            match op {
                Bin::And | Bin::Or | Bin::Min | Bin::Max | Bin::MinU | Bin::MaxU => return Some(New::Value(a)),
                Bin::Xor | Bin::Sub => return self.is(t, 0),
                _ => {}
            }
        }
        if x == Some(0) && shifts {
            return Some(New::Value(a));
        }
        match (op, self.negative(a), self.negative(b)) {
            (Bin::Sub, ..) if x == Some(0) => return Some(New::Op(Op::Unary(Un::Neg, b))),
            (Bin::Sub, _, Some(b)) => return again(Bin::Add, a, b),
            (Bin::Add, _, Some(b)) => return again(Bin::Sub, a, b),
            (Bin::Add, Some(a), _) if y.is_none() => return again(Bin::Sub, b, a),
            _ => {}
        }

        let y = y?;
        let (same, alone) = special(op, t);
        if same == Some(y) {
            return Some(New::Value(a));
        }
        if let Some((_, gives)) = alone.filter(|s| s.0 == y) {
            return self.is(t, gives);
        }
        let mut with = |op, a, bits| again(op, a, self.constant(t, bits));
        match op {
            Bin::Rem | Bin::RemU if y == 0 => return self.is(t, ones(t)),
            Bin::Shl | Bin::Shr | Bin::ShrU if y >= width(t) => return with(op, a, y & (width(t) - 1)),
            Bin::Sub => return with(Bin::Add, a, y.wrapping_neg() & ones(t)),
            Bin::Xor if y == ones(t) => return Some(New::Op(Op::Unary(Un::Not, a))),
            Bin::Mul if y == ones(t) => return Some(New::Op(Op::Unary(Un::Neg, a))),
            Bin::Mul if y.is_power_of_two() => return with(Bin::Shl, a, y.trailing_zeros().into()),
            Bin::DivU if y.is_power_of_two() => return with(Bin::ShrU, a, y.trailing_zeros().into()),
            Bin::RemU if y.is_power_of_two() => return with(Bin::And, a, y - 1),
            _ => {}
        }
        // The same once more, with another constant.
        let Some(&Op::Binary(before, c, d)) = self.op(a) else { return None };
        let z = self.bits(d).filter(|_| before == op)?;
        if associates(op, t) {
            let both = self.constant(t, arith::binary(op, t, z, y));
            return again(op, c, both);
        }
        // Amounts that are not below the width yet become so first.
        if shifts && z < width(t) {
            let sum = y + z;
            if sum >= width(t) && op != Bin::Shr {
                return self.is(t, 0);
            }
            let by = self.constant(t, sum.min(width(t) - 1));
            return again(op, c, by);
        }
        None
    }

    fn ternary(&mut self, op: Tri, a: Value, b: Value, c: Value) -> Option<New> {
        let t = self.of(a);
        let [x, y, z] = [a, b, c].map(|v| self.bits(v));
        if let (Some(x), Some(y), Some(z)) = (x, y, z) {
            return self.is(t, arith::ternary(op, t, x, y, z));
        }
        let to = |op, a, b| Some(New::Op(Op::Binary(op, a, b)));
        if matches!(op, Tri::Bits | Tri::BitsU) {
            let (at, bits) = (y? & 31, z? & 31);
            return match op {
                _ if bits == 0 => self.is(t, 0),
                Tri::BitsU if at == 0 => to(Bin::And, a, self.constant(t, (1 << bits) - 1)),
                _ if at + bits >= 32 => to(if op == Tri::Bits { Bin::Shr } else { Bin::ShrU }, a, self.constant(t, at)),
                _ => None,
            };
        }
        if if x.is_some() || y.is_some() { x.is_some() && y.is_none() } else { a.0 > b.0 } {
            return Some(New::Op(Op::Ternary(op, b, a, c)));
        }
        let bare = [a, b, c].map(|v| self.bare(v));
        if bare != [a, b, c] {
            return Some(New::Op(Op::Ternary(op, bare[0], bare[1], bare[2])));
        }
        match (x, y) {
            // The sum comes after a rounding of its own.
            (Some(x), Some(y)) if op == Tri::Mad => to(Bin::Add, self.constant(t, arith::binary(Bin::Mul, t, x, y)), c),
            (_, Some(y)) if y == one(t) => to(Bin::Add, a, c),
            (_, Some(0)) if !float(t) => Some(New::Value(c)),
            _ if z == Some(if float(t) { sign(t) } else { 0 }) => to(Bin::Mul, a, b),
            _ => None,
        }
    }

    fn compare(&mut self, op: Cmp, a: Value, b: Value) -> Option<New> {
        let t = self.of(a);
        let (x, y) = (self.bits(a), self.bits(b));
        if let (Some(x), Some(y)) = (x, y) {
            return self.is(Type::Bool, arith::compare(op, t, x, y).into());
        }
        let equality = matches!(op, Cmp::Eq | Cmp::Ne);
        if equality && if x.is_some() || y.is_some() { x.is_some() } else { a.0 > b.0 } {
            return Some(New::Op(Op::Compare(op, b, a)));
        }
        let (p, q) = (self.bare(a), self.bare(b));
        if (p, q) != (a, b) {
            return Some(New::Op(Op::Compare(op, p, q)));
        }
        if a == b {
            let holds = matches!(op, Cmp::Eq | Cmp::Le | Cmp::LeU);
            // A NaN is not even itself.
            return if self.number(a) || op == Cmp::Lt { self.is(Type::Bool, holds.into()) } else { None };
        }
        if op == Cmp::LtU && y == Some(0) || op == Cmp::LeU && x == Some(0) {
            return self.is(Type::Bool, (op == Cmp::LeU).into());
        }
        // What is true if `a` is all ones, and if it is zero.
        let (y, bool) = match self.op(a) {
            Some(Op::Convert(Conv::BoolToInt, _, from)) if equality => (y?, *from),
            _ if equality && t == Type::Bool => (y? * ones(Type::I32), a),
            _ => return None,
        };
        let [set, unset] = [ones(Type::I32), 0].map(|a| (a == y) == (op == Cmp::Eq));
        match (set, unset) {
            (true, false) => Some(New::Value(bool)),
            (false, true) => Some(New::Op(Op::Unary(Un::Not, bool))),
            _ => self.is(Type::Bool, set.into()),
        }
    }

    fn select(&mut self, on: Value, a: Value, b: Value) -> Option<New> {
        if let Some(on) = self.bits(on) {
            return Some(New::Value(if on != 0 { a } else { b }));
        }
        if a == b {
            return Some(New::Value(a));
        }
        if self.of(a) == Type::Bool {
            match (self.bits(a), self.bits(b)) {
                (Some(1), Some(0)) => return Some(New::Value(on)),
                (Some(0), Some(1)) => return Some(New::Op(Op::Unary(Un::Not, on))),
                _ => {}
            }
        }
        if let Some(&Op::Unary(Un::Not, on)) = self.op(on) {
            return Some(New::Op(Op::Select(on, b, a)));
        }
        match (self.op(a), self.op(b)) {
            (Some(&Op::Select(c, a, _)), _) if c == on => Some(New::Op(Op::Select(on, a, b))),
            (_, Some(&Op::Select(c, _, b))) if c == on => Some(New::Op(Op::Select(on, a, b))),
            _ => None,
        }
    }

    fn convert(&mut self, c: Conv, to: Type, a: Value) -> Option<New> {
        if let Some(x) = self.bits(a) {
            return self.is(to, arith::convert(c, self.of(a), to, x));
        }
        match (c, self.op(a)?) {
            // Neither of the two changes a bit that is left.
            (Conv::Bits, Op::Convert(Conv::Bits, _, x)) | (Conv::Narrow, Op::Convert(Conv::Widen | Conv::WidenU, _, x)) => Some(New::Value(*x)),
            _ => None,
        }
    }
}
