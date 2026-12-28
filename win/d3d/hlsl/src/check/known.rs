//! Working out what is known while compiling: conversions and operators on
//! constants, as the form's own arithmetic does them.

use crate::tree::{Binary, Known, Unary};
use crate::types::{Scalar, Shape, Ty, Types};
use alloc::vec::Vec;
use opos_rtl::math;
use opos_shader::{Bin, Cmp, Conv, Type, Un, arith};

/// The form's type for a kind of number.
pub fn form(s: Scalar) -> Type {
    match s {
        Scalar::Bool => Type::Bool,
        Scalar::Double | Scalar::LitFloat => Type::F64,
        s if s.is_whole() => Type::I32,
        _ => Type::F32,
    }
}

/// How one kind of number becomes another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Path {
    Same,
    /// Not 0.
    Truth,
    /// 1 or 0 of that type.
    Digit(Type),
    By(Conv, Type),
}

pub fn path(from: Scalar, to: Scalar) -> Path {
    let (a, b) = (form(from), form(to));
    match (a, b) {
        _ if a == b => Path::Same,
        (_, Type::Bool) => Path::Truth,
        (Type::Bool, _) => Path::Digit(b),
        (Type::I32, _) => Path::By(if from.is_unsigned() { Conv::UintToFloat } else { Conv::IntToFloat }, b),
        (_, Type::I32) => Path::By(if to.is_unsigned() { Conv::FloatToUint } else { Conv::FloatToInt }, b),
        (Type::F64, _) => Path::By(Conv::Narrow, b),
        _ => Path::By(Conv::Widen, b),
    }
}

/// 1 as that type's bits.
pub fn one(t: Type) -> u64 {
    match t {
        Type::F32 => 1f32.to_bits().into(),
        Type::F64 => 1f64.to_bits(),
        _ => 1,
    }
}

pub fn change(from: Scalar, to: Scalar, bits: u64) -> u64 {
    match path(from, to) {
        Path::Same => bits,
        Path::Truth => arith::compare(Cmp::Ne, form(from), bits, 0).into(),
        Path::Digit(t) => if bits != 0 { one(t) } else { 0 },
        Path::By(c, t) => arith::convert(c, form(from), t, bits),
    }
}

/// Which leaf of a value of shape `from` each leaf of shape `to` is; None:
/// no such conversion. A scalar goes everywhere, what is too long is cut, a
/// matrix of one row or column is a vector, one of 2x2 four numbers.
pub fn fit(from: Shape, to: Shape) -> Option<Vec<u8>> {
    let n = to.count() as u8;
    let whole = |count: u8| (0..count).collect::<Vec<u8>>();
    if from.count() == 1 {
        return Some((0..n).map(|_| 0).collect());
    }
    let line = |s: Shape| match s {
        Shape::Matrix { rows, columns, .. } if rows > 1 && columns > 1 => None,
        s => Some(s.count() as u8),
    };
    match (from, to) {
        (_, to) if to.count() == 1 => Some(whole(1)),
        _ if line(from).is_some() && line(to).is_some() => line(from).filter(|&m| m >= n).map(|_| whole(n)),
        (Shape::Matrix { rows, columns, .. }, Shape::Matrix { rows: r, columns: c, .. }) if r <= rows && c <= columns => Some((0..r).flat_map(|y| (0..c).map(move |x| y * columns + x)).collect()),
        _ if from.count() == 4 && n == 4 => Some(whole(4)),
        _ => None,
    }
}

/// Leaf by leaf from one type into another of as many leaves or fewer; a
/// single one is spread out.
pub fn convert(types: &Types, from: Ty, to: Ty, known: &Known) -> Option<Known> {
    if types.same(from, to) {
        return Some(known.clone());
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    if let (Some((s, x)), Some((t, y))) = (types.numeric(from), types.numeric(to)) {
        return Some(fit(x, y)?.into_iter().map(|k| change(s, t, known[usize::from(k)])).collect());
    }
    types.scalars(from, &mut a);
    types.scalars(to, &mut b);
    let at = |k: usize| if a.len() == 1 { 0 } else { k };
    if a.len() != known.len() || a.is_empty() || a.len() > 1 && a.len() < b.len() {
        return None;
    }
    Some(b.iter().enumerate().map(|(k, &t)| change(a[at(k)], t, known[at(k)])).collect())
}

pub fn unary(op: Unary, s: Scalar, a: &Known) -> Known {
    let t = form(s);
    if op == Unary::Neg && s.is_unsigned() {
        return a.iter().map(|&x| whole(-f64::from(x as u32))).collect();
    }
    let op = if op == Unary::Neg { Un::Neg } else { Un::Not };
    a.iter().map(|&x| arith::unary(op, t, x)).collect()
}

pub fn compare(op: Binary, unsigned: bool) -> (Cmp, bool) {
    // The second: the sides change places.
    match (op, unsigned) {
        (Binary::Equal, _) => (Cmp::Eq, false),
        (Binary::NotEqual, _) => (Cmp::Ne, false),
        (Binary::Less, false) => (Cmp::Lt, false),
        (Binary::Less, true) => (Cmp::LtU, false),
        (Binary::LessEqual, false) => (Cmp::Le, false),
        (Binary::LessEqual, true) => (Cmp::LeU, false),
        (Binary::Greater, false) => (Cmp::Lt, true),
        (Binary::Greater, true) => (Cmp::LtU, true),
        (_, false) => (Cmp::Le, true),
        (_, true) => (Cmp::LeU, true),
    }
}

/// The operation in the form, of all but comparisons and the remainder of floats.
pub fn operation(op: Binary, s: Scalar) -> Bin {
    let float = s.is_float();
    match op {
        Binary::Add => Bin::Add,
        Binary::Sub => Bin::Sub,
        Binary::Mul => Bin::Mul,
        Binary::Div if float || !s.is_unsigned() => Bin::Div,
        Binary::Div => Bin::DivU,
        Binary::Rem if s.is_unsigned() => Bin::RemU,
        Binary::Rem => Bin::Rem,
        Binary::Shl => Bin::Shl,
        Binary::Shr if s.is_unsigned() => Bin::ShrU,
        Binary::Shr => Bin::Shr,
        Binary::Or | Binary::Either => Bin::Or,
        Binary::Xor => Bin::Xor,
        _ => Bin::And,
    }
}

/// A double as fxc makes a uint of it: below 0 by way of an int, whose smallest
/// stands for what is too small, else by way of 64 bits, where the largest are 0.
fn whole(v: f64) -> u64 {
    if v < 0.0 {
        return (if v < f64::from(i32::MIN) { i32::MIN } else { v as i32 }) as u32 as u64;
    }
    if v < 9_223_372_036_854_775_808.0 { v as u64 & 0xFFFF_FFFF } else { 0 }
}

/// Both sides of scalar `s`; None where it is left to run.
pub fn binary(op: Binary, s: Scalar, a: u64, b: u64) -> Option<u64> {
    let t = form(s);
    if op.compares() {
        let (cmp, turn) = compare(op, s.is_unsigned());
        return Some(if turn { arith::compare(cmp, t, b, a) } else { arith::compare(cmp, t, a, b) }.into());
    }
    if op == Binary::Rem && s.is_float() {
        // Not `%`: that calls a C runtime, and opd3d.dll has none.
        return Some(match t {
            Type::F64 => math::fmod(f64::from_bits(a), f64::from_bits(b)).0.to_bits(),
            _ => math::fmodf(f32::from_bits(a as u32), f32::from_bits(b as u32)).0.to_bits().into(),
        });
    }
    if matches!(op, Binary::Div | Binary::Rem) && s.is_whole() && b == 0 {
        return None;
    }
    if s.is_whole() && !s.is_unsigned() && matches!(op, Binary::Add | Binary::Sub | Binary::Mul) {
        let (a, b) = (i64::from(a as i32), i64::from(b as i32));
        let sum = match op {
            Binary::Add => a + b,
            Binary::Sub => a - b,
            _ => a * b,
        };
        // fxc works with doubles here; what is too large ends as the smallest.
        return Some(i32::try_from(sum).unwrap_or(i32::MIN) as u32 as u64);
    }
    if s.is_whole() && matches!(op, Binary::Sub | Binary::Mul) {
        let (a, b) = (f64::from(a as u32), f64::from(b as u32));
        return Some(whole(if op == Binary::Mul { a * b } else { a - b }));
    }
    Some(arith::binary(operation(op, s), t, a, b))
}
