//! Expressions: operators, names, subscripts. Each gives a node with its type,
//! and its value where that is known.

use super::convert::{join, narrows};
use super::{Check, Meaning, known};
use crate::names::{Name, kw};
use crate::pre::lex::reach;
use crate::report::{Got, Span, Stop};
use crate::token::Suffix;
use crate::tree::{Binary, Do, E, Inside, Role, S, Unary, V, What};
use crate::types::{Kind, NO_END, Scalar, Shape, Ty, Type};
use alloc::vec;
use alloc::vec::Vec;

/// Where `Check::begin` stood.
pub struct Mark {
    written: usize,
    vars: usize,
    slopes: u32,
    literals: u32,
    busy: u32,
}

/// The shape both sides are brought to; None: they do not go together.
fn joined(a: Shape, b: Shape) -> Option<Shape> {
    let line = |s: Shape| match s {
        Shape::Matrix { rows, columns, .. } if rows > 1 && columns > 1 => None,
        s => Some(s.count() as u8),
    };
    if a.count() == 1 || b.count() == 1 {
        return Some(if b.count() > 1 || a == Shape::One { b } else { a });
    }
    match (a, b) {
        (Shape::Matrix { rows, columns, row }, Shape::Matrix { rows: r, columns: c, .. }) => {
            if rows <= r && columns <= c {
                Some(a)
            } else if r <= rows && c <= columns {
                Some(Shape::Matrix { rows: r, columns: c, row })
            } else {
                None
            }
        }
        _ => match (line(a), line(b)) {
            (Some(n), Some(m)) => Some(Shape::Vector(n.min(m))),
            _ if a.count() == 4 && b.count() == 4 => Some(Shape::Vector(4)),
            _ => None,
        },
    }
}

impl Check<'_> {
    // ---- Numbers and names ----

    pub fn int(&mut self, at: Span, value: u32, suffix: Suffix) -> E {
        let ty = if suffix == Suffix::Unsigned { Ty::UINT } else { Ty::LIT_INT };
        self.constant(at, ty, &[value.into()])
    }

    pub fn float(&mut self, at: Span, value: f64, suffix: Suffix) -> E {
        let (ty, bits) = match suffix {
            Suffix::Float => (Ty::FLOAT, u64::from((value as f32).to_bits())),
            Suffix::Half => (self.with(Scalar::Half, Shape::One), u64::from((value as f32).to_bits())),
            Suffix::Double => (Ty::DOUBLE, value.to_bits()),
            _ => (Ty::LIT_FLOAT, value.to_bits()),
        };
        self.constant(at, ty, &[bits])
    }

    pub fn bool(&mut self, at: Span, value: bool) -> E {
        self.constant(at, Ty::BOOL, &[value.into()])
    }

    pub fn text(&mut self, at: Span, value: Name) -> E {
        self.constant(at, Ty::TEXT, &[value.0.into()])
    }

    pub fn list(&mut self, at: Span, of: Vec<E>) -> E {
        self.expr(at, Ty::LIST, What::List(of))
    }

    pub fn variable(&mut self, at: Span, v: V) -> E {
        let var = &self.p.vars[v.0 as usize];
        let given = matches!(var.role, Role::Constant { .. } | Role::Resource(_)); // its value is a default only
        let (ty, known) = (var.ty, if var.constant && !given { var.known.clone() } else { None });
        let place = !var.constant && !given;
        let e = self.expr(at, ty, What::Variable(v));
        let x = &mut self.p.exprs[e.0 as usize];
        (x.place, x.known) = (place, known);
        e
    }

    pub fn name(&mut self, at: Span, name: Name) -> Got<E> {
        match self.find(name) {
            Some(Meaning::Var(v)) => {
                let v = *v;
                Ok(self.variable(at, v))
            }
            Some(Meaning::Member(k)) => {
                let k = *k;
                match self.this() {
                    Some(this) => {
                        let this = self.variable(at, this);
                        self.field(at, this, k)
                    }
                    None => Err(self.unknown(at, name)),
                }
            }
            _ if name == kw::THIS => match self.this() {
                Some(this) => Ok(self.variable(at, this)),
                None => Err(self.unknown(at, name)),
            },
            Some(Meaning::Functions(_)) => {
                let text = self.names.text(name);
                Err(self.report.error(at, 3005, format_args!("'{text}': identifier represents a function, not a variable")))
            }
            Some(Meaning::Type(_)) => {
                let text = self.names.text(name);
                Err(self.report.error(at, 3005, format_args!("'{text}': identifier represents a type, not a variable")))
            }
            None => Err(self.unknown(at, name)),
        }
    }

    pub fn unknown(&mut self, at: Span, name: Name) -> Stop {
        let text = self.names.text(name);
        self.report.error(at, 3004, format_args!("undeclared identifier '{text}'"))
    }

    // ---- Operators ----

    /// Scalar and shape of an operand, or X3022.
    fn number(&mut self, at: Span, e: E) -> Got<(Scalar, Shape)> {
        match self.numeric(e) {
            Some(n) => Ok(n),
            None => Err(self.report.error(at, 3022, format_args!("scalar, vector, or matrix expected"))),
        }
    }

    pub fn unary(&mut self, at: Span, op: Unary, of: E) -> Got<E> {
        let (s, shape) = self.number(at, of)?;
        let s = match op {
            Unary::Not => Scalar::Bool,
            Unary::Flip if s.is_float() => return Err(self.report.error(at, 3082, format_args!("int or unsigned int type required"))),
            _ if s == Scalar::Bool => Scalar::Int,
            _ => s,
        };
        let ty = self.with(s, shape);
        let of = self.convert(at, of, ty);
        if op == Unary::Neg && s.is_unsigned() {
            self.report.warning(at, 3092, format_args!("unary negate of unsigned value is still unsigned"))?;
        }
        let known = self.p.expr(of).known.as_ref().map(|k| known::unary(op, s, k));
        let e = self.expr(at, ty, What::Unary(op, of));
        self.p.exprs[e.0 as usize].known = known;
        Ok(e)
    }

    pub fn plus(&mut self, at: Span, of: E) -> Got<E> {
        let (s, shape) = self.number(at, of)?;
        let ty = self.with(if s == Scalar::Bool { Scalar::Int } else { s }, shape);
        self.cast(at, ty, of)
    }

    pub fn step(&mut self, at: Span, of: E, down: bool, after: bool) -> Got<E> {
        self.number(at, of)?;
        self.writes(at, of)?;
        let ty = self.ty(of);
        if self.numeric(of).is_some_and(|(s, _)| s == Scalar::Bool) {
            return Err(self.no_bool(at));
        }
        Ok(self.expr(at, ty, What::Step { of, down, after }))
    }

    fn no_bool(&mut self, at: Span) -> Stop {
        self.report.error(at, 3020, format_args!("operator cannot be used with a bool lvalue"))
    }

    /// The scalar an operator works in, and the shape; X3020 where there is none.
    fn sides(&mut self, at: Span, op: Binary, a: E, b: E) -> Got<(Scalar, Shape)> {
        let whole = matches!(op, Binary::And | Binary::Or | Binary::Xor | Binary::Shl | Binary::Shr);
        let (Some((s, x)), Some((t, y))) = (self.numeric(a), self.numeric(b)) else {
            return Err(match op {
                _ if op.compares() => self.report.error(at, 3020, format_args!("type mismatch")),
                _ if whole => self.report.error(at, 3082, format_args!("int or unsigned int type required")),
                _ => self.report.error(at, 3022, format_args!("scalar, vector, or matrix expected")),
            });
        };
        let Some(shape) = joined(x, y) else {
            return Err(self.report.error(at, 3020, format_args!("type mismatch")));
        };
        let truth = matches!(op, Binary::Both | Binary::Either);
        if whole && (s.is_float() || t.is_float()) {
            return Err(self.report.error(at, 3082, format_args!("int or unsigned int type required")));
        }
        if x.count() > shape.count() || y.count() > shape.count() {
            self.report.warning(at, 3206, format_args!("implicit truncation of vector type"))?;
        }
        let scalar = match op {
            _ if truth => Scalar::Bool,
            // The left side says how; the right one only how far.
            Binary::Shl | Binary::Shr => join(s, Scalar::Bool),
            Binary::And | Binary::Or | Binary::Xor if s == Scalar::Bool && t == Scalar::Bool => Scalar::Bool,
            _ => join(s, t),
        };
        Ok((scalar, shape))
    }

    pub fn binary(&mut self, at: Span, op: Binary, a: E, b: E) -> Got<E> {
        let (s, shape) = self.sides(at, op, a, b)?;
        let ty = self.with(s, shape);
        self.surprises(at, op, s, &[a, b])?;
        let (a, b) = (self.convert(at, a, ty), self.convert(at, b, ty));
        let result = if op.compares() { self.with(Scalar::Bool, shape) } else { ty };
        let known = match (&self.p.expr(a).known, &self.p.expr(b).known) {
            (Some(x), Some(y)) => x.iter().zip(y.iter()).map(|(&x, &y)| known::binary(op, s, x, y)).collect::<Option<Vec<u64>>>(),
            _ => None,
        };
        let e = self.expr(at, result, What::Binary(op, a, b));
        self.p.exprs[e.0 as usize].known = known.map(Into::into);
        Ok(e)
    }

    /// What may surprise when an operator works in `s`.
    fn surprises(&mut self, at: Span, op: Binary, s: Scalar, sides: &[E]) -> Got<()> {
        let kinds: Vec<Scalar> = sides.iter().filter_map(|&e| self.numeric(e)).map(|n| n.0).collect();
        if op.compares() && kinds.iter().any(|k| k.is_unsigned()) && kinds.iter().any(|k| !k.is_unsigned() && !k.is_literal()) {
            self.report.warning(at, 3203, format_args!("signed/unsigned mismatch, unsigned assumed"))?;
        }
        if !matches!(op, Binary::Both | Binary::Either | Binary::Shl | Binary::Shr) && kinds.iter().any(|&k| narrows(k, s)) {
            self.report.warning(at, 3205, format_args!("conversion from larger type to smaller, possible loss of data"))?;
        }
        Ok(())
    }

    pub fn assign(&mut self, at: Span, to: E, op: Option<Binary>, from: E) -> Got<E> {
        let ty = self.ty(to);
        let Some(op) = op else {
            let from = self.needs(at, from, ty, None)?;
            self.writes(at, to)?;
            return Ok(self.expr(at, ty, What::Assign(to, from)));
        };
        let left = self.number(at, to)?.0;
        self.number(at, from)?;
        if left == Scalar::Bool {
            return Err(self.no_bool(at));
        }
        let (s, shape) = self.sides(at, op, to, from)?;
        if shape.count() != self.numeric(to).map_or(0, |n| n.1.count()) && self.numeric(to).is_some_and(|n| n.1.count() > 1) {
            let (from, to) = (self.value_name(from), self.type_name(ty));
            return Err(self.report.error(at, 3017, format_args!("cannot implicitly convert from '{from}' to '{to}'")));
        }
        let work = self.with(s, shape);
        self.surprises(at, op, s, &[from])?;
        let from = self.convert(at, from, work);
        if self.numeric(to).is_some_and(|(t, _)| narrows(s, t)) {
            self.report.warning(at, 3205, format_args!("conversion from larger type to smaller, possible loss of data"))?;
        }
        self.writes(at, to)?;
        Ok(self.expr(at, ty, What::Change(op, to, from)))
    }

    pub fn choose(&mut self, at: Span, on: E, yes: E, no: E) -> Got<E> {
        let (_, shape) = self.number(at, on)?;
        let (a, b) = (self.ty(yes), self.ty(no));
        let ty = if let (Some((s, x)), Some((t, y))) = (self.numeric(yes), self.numeric(no)) {
            let Some(mut own) = joined(x, y) else {
                return Err(self.report.error(at, 3020, format_args!("type mismatch between conditional values")));
            };
            if x.count() > own.count() || y.count() > own.count() {
                self.report.warning(at, 3206, format_args!("implicit truncation of vector type"))?;
            }
            if shape.count() > 1 {
                if own.count() == 1 {
                    own = shape;
                } else if own.count() != shape.count() {
                    return Err(self.report.error(at, 3020, format_args!("dimension of conditional does not match value")));
                }
            }
            let s = if s == t { s } else { join(s, t) };
            self.with(s, own)
        } else if self.p.types.same(a, b) && matches!(self.p.types.get(a), Type::Object(_)) {
            a
        } else {
            return Err(self.report.error(at, 3020, format_args!("type mismatch between conditional values")));
        };
        let truth = self.with(Scalar::Bool, shape);
        let on = self.convert(at, on, truth);
        let (yes, no) = (self.convert(at, yes, ty), self.convert(at, no, ty));
        let known = match (&self.p.expr(on).known, &self.p.expr(yes).known, &self.p.expr(no).known) {
            (Some(on), Some(x), Some(y)) => Some((0..x.len()).map(|k| if on[if on.len() == 1 { 0 } else { k }] != 0 { x[k] } else { y[k] }).collect()),
            _ => None,
        };
        let e = self.expr(at, ty, What::Choose { on, yes, no });
        self.p.exprs[e.0 as usize].known = known;
        Ok(e)
    }

    pub fn comma(&mut self, at: Span, a: E, b: E) -> Got<E> {
        if self.p.expr(a).known.is_some() || matches!(self.p.expr(a).kind, What::Variable(_) | What::Pick(..) | What::Member(..) | What::Convert(_) | What::Make(_)) {
            self.report.warning(at, 3081, format_args!("comma expression used where a vector constructor may have been intended"))?;
        }
        let ty = self.ty(b);
        Ok(self.expr(at, ty, What::Comma(a, b)))
    }

    // ---- Parts ----

    /// Member number `k` of a struct.
    pub fn field(&mut self, at: Span, of: E, k: u32) -> Got<E> {
        let from = self.ty(of);
        let from = self.p.types.object(from).map_or(from, |o| o.of);
        let members = self.p.types.members(from);
        let ty = members[k as usize].ty;
        let first: u32 = members[..k as usize].iter().map(|m| self.p.types.leaves(m.ty)).sum();
        let count = self.p.types.leaves(ty);
        let (place, known) = (self.p.expr(of).place, self.p.expr(of).known.as_ref().map(|x| x[first as usize..(first + count) as usize].into()));
        let e = self.expr(at, ty, What::Member(of, k));
        let x = &mut self.p.exprs[e.0 as usize];
        (x.place, x.known) = (place, known);
        Ok(e)
    }

    /// `a.b`: a member, or components.
    pub fn member_of(&mut self, at: Span, of: E, name: Name, _: Span) -> Got<E> {
        let ty = self.ty(of);
        match self.p.types.get(ty) {
            Type::Struct(_) => {
                // A struct's own members stand behind its base's.
                if let Some(k) = self.p.types.members(ty).iter().rposition(|m| m.name == name) {
                    return self.field(at, of, k as u32);
                }
            }
            Type::Number(s, shape) => {
                let picks = subscript(self.names.str(name), shape);
                if let Some(picks) = picks {
                    let to = self.with(s, if picks.len() == 1 { Shape::One } else { Shape::Vector(picks.len() as u8) });
                    return Ok(self.pick(at, of, to, picks));
                }
            }
            Type::Object(o) if o.kind == Kind::ConstantBuffer || o.kind == Kind::TextureBuffer => {
                if let Some(k) = self.p.types.members(o.of).iter().rposition(|m| m.name == name) {
                    return self.field(at, of, k as u32);
                }
            }
            Type::Object(o) if o.kind.is_texture() && !o.kind.is_access() => {
                // Waits for its two subscripts.
                let word = self.names.str(name);
                if word == "mips" && !o.kind.is_multisampled() || word == "sample" && o.kind.is_multisampled() {
                    return Ok(self.expr(at, ty, What::Mips { of, level: of, at: of }));
                }
            }
            _ => {}
        }
        let text = self.names.text(name);
        Err(self.report.error(at, 3018, format_args!("invalid subscript '{text}'")))
    }

    fn pick(&mut self, at: Span, of: E, to: Ty, picks: Vec<u8>) -> E {
        let x = self.p.expr(of);
        let twice = (1..picks.len()).any(|k| picks[..k].contains(&picks[k]));
        let (place, known) = (x.place && !twice, x.known.as_ref().map(|k| picks.iter().map(|&p| k[usize::from(p)]).collect()));
        let e = self.expr(at, to, What::Pick(of, picks));
        let x = &mut self.p.exprs[e.0 as usize];
        (x.place, x.known) = (place, known);
        e
    }

    /// `a[i]`.
    pub fn index(&mut self, at: Span, of: E, index: E) -> Got<E> {
        let from = self.ty(of);
        let (level, waiting) = match self.p.expr(of).kind {
            What::Mips { of: t, level, at } if at == t => (Some((t, level)), true),
            _ => (None, false),
        };
        let object = self.p.types.object(from);
        let wide = match object {
            Some(o) if o.kind.is_texture() && !(waiting && level.is_some_and(|(t, l)| t == l)) => o.kind.coordinates() as u8 + u8::from(o.kind.is_array()),
            _ => 1,
        };
        let good = self.numeric(index).filter(|n| n.1 == if wide == 1 { Shape::One } else { Shape::Vector(wide) });
        let index = match good {
            Some((s, _)) => {
                let to = self.p.types.vector(if s.is_unsigned() { Scalar::Uint } else { Scalar::Int }, wide);
                self.converted(at, index, to, None)?
            }
            None => None,
        };
        let Some(index) = index else {
            return Err(self.report.error(at, 3120, format_args!("invalid type for index - index must be a scalar, or a vector with the correct number of dimensions")));
        };
        if let Some((t, l)) = level {
            // `t.mips[level]`, then `t.mips[level][at]`.
            if t == l {
                return Ok(self.expr(at, from, What::Mips { of: t, level: index, at: t }));
            }
            let ty = object.map_or(Ty::VOID, |o| o.of);
            return Ok(self.expr(at, ty, What::Mips { of: t, level: l, at: index }));
        }
        let bound = |n: u32, x: u64| x as u32 >= n;
        let known = self.p.expr(index).known.as_ref().map(|k| k[0]);
        let (ty, most) = match self.p.types.get(from) {
            Type::Array(of, n) => (of, n),
            Type::Number(s, Shape::Vector(n)) => (self.with(s, Shape::One), n.into()),
            Type::Number(s, Shape::Matrix { rows, columns, .. }) => (self.with(s, Shape::Vector(columns)), rows.into()),
            Type::Object(o) if o.kind.is_texture() || o.kind.is_structured() || matches!(o.kind, Kind::Buffer | Kind::RWBuffer) => {
                if matches!(o.kind, Kind::AppendStructuredBuffer | Kind::ConsumeStructuredBuffer | Kind::TextureCube | Kind::TextureCubeArray) {
                    return Err(self.report.error(at, 3121, format_args!("array, matrix, vector, or indexable object type expected in index expression")));
                }
                (o.of, NO_END)
            }
            Type::Object(o) if o.kind.is_patch() => (o.of, o.count),
            _ => return Err(self.report.error(at, 3121, format_args!("array, matrix, vector, or indexable object type expected in index expression"))),
        };
        if known.is_some_and(|x| most != NO_END && bound(most, x)) {
            return Err(self.report.error(at, 3504, format_args!("array index out of bounds")));
        }
        if known.is_none() && self.p.types.object_in(from).is_some_and(|o| !o.kind.is_patch()) && matches!(self.p.types.get(from), Type::Array(..)) && self.model < (5, 1) {
            self.note_literal();
        }
        self.busy = self.busy.wrapping_add((known.is_none() && matches!(self.p.types.get(from), Type::Array(..))).into());
        let leaves = self.p.types.leaves(ty) as usize;
        let x = self.p.expr(of);
        let place = x.place || object.is_some_and(|o| o.kind.is_access());
        let known = match (&x.known, known) {
            (Some(all), Some(k)) => all.get(k as usize * leaves..(k as usize + 1) * leaves).map(Into::into),
            _ => None,
        };
        let e = self.expr(at, ty, What::Index(of, index));
        let x = &mut self.p.exprs[e.0 as usize];
        (x.place, x.known) = (place, known);
        Ok(e)
    }

    /// A whole number known now.
    pub fn whole(&mut self, e: E) -> Option<i64> {
        let x = self.p.expr(e);
        let (s, _) = self.p.types.numeric(x.ty)?;
        let bits = *x.known.as_ref()?.first()?;
        if x.known.as_ref()?.len() != 1 {
            return None;
        }
        Some(match s {
            s if s.is_unsigned() => i64::from(bits as u32),
            s if s.is_float() => i64::from(known::change(s, Scalar::Int, bits) as i32),
            _ => i64::from(bits as i32),
        })
    }

    // ---- Statements ----

    pub fn stmt(&mut self, at: Span, kind: Do) -> S {
        let slopes = self.slopes != self.slopes_before;
        self.slopes_before = self.slopes;
        let slopes = slopes || matches!(&kind, Do::If { inside, .. } | Do::Loop { inside, .. } | Do::Switch { inside, .. } if inside.slopes) || matches!(&kind, Do::Block(list) if list.iter().any(|&s| self.p.stmt(s).slopes));
        let busy = match &kind {
            Do::If { .. } | Do::Switch { .. } | Do::Break | Do::Return(_) | Do::Discard => true,
            Do::Expr(e) => matches!(self.p.expr(*e).kind, What::Call(..) | What::Method(..) | What::Intrinsic(..)),
            _ => false,
        };
        self.busy = self.busy.wrapping_add(busy.into());
        self.p.stmts.push(crate::tree::Stmt { at, kind, slopes });
        S(self.p.stmts.len() as u32 - 1)
    }

    /// The condition of `if`, `for`, `while`, `do`, `switch`, whose first word stands at `start`.
    pub fn condition(&mut self, start: Span, what: &'static str, e: E) -> Got<E> {
        let at = self.at(e);
        let ty = if what == "switch" { Ty::INT } else { Ty::BOOL };
        match self.numeric(e) {
            Some((s, shape)) if shape.count() == 1 => {
                // fxc's own message says that a float cannot be, and yet it can.
                let ty = if what == "switch" && s.is_float() { Ty::UINT } else { ty };
                Ok(self.convert(at, e, ty))
            }
            None if self.p.types.leaves(self.ty(e)) == 1 && !self.p.types.has_objects(self.ty(e)) => {
                let (word, whole) = if what == "switch" { ("uint", true) } else { ("boolean", what == "if") };
                self.report.error(at, 3020, format_args!("could not cast condition to {word}"));
                let (from, to) = (self.value_name(e), if what == "switch" { "uint1" } else { "bool1" });
                Err(self.report.error(if whole { reach(start, at) } else { at }, 3017, format_args!("cannot convert from '{from}' to 'const {to}'")))
            }
            _ if what == "if" => Err(self.report.error(at, 3019, format_args!("if statement conditional expressions must evaluate to a scalar"))),
            _ => Err(self.report.error(at, 3019, format_args!("scalar value expected"))),
        }
    }

    pub fn begin(&mut self) -> Mark {
        Mark { written: self.written.len(), vars: self.p.vars.len(), slopes: self.slopes, literals: self.literals, busy: self.busy }
    }

    pub fn end(&mut self, mark: Mark) -> Inside {
        let mut writes: Vec<V> = self.written[mark.written..].iter().copied().filter(|v| (v.0 as usize) < mark.vars).collect();
        writes.sort_unstable();
        writes.dedup();
        // Those further out want to know it too, but only once.
        self.written.truncate(mark.written);
        self.written.extend(&writes);
        Inside { writes, slopes: self.slopes != mark.slopes, literal: self.literals != mark.literals, busy: self.busy != mark.busy }
    }

    /// What asks for slopes between pixels calls this.
    pub fn note_slopes(&mut self) {
        self.slopes = self.slopes.wrapping_add(1);
    }

    /// What needs a literal that is not one yet: a loop around it has to be unrolled.
    pub fn note_literal(&mut self) {
        self.literals = self.literals.wrapping_add(1);
    }
}

/// `xyzw`, `rgba`, `_m00_m11`, `_11_22`: which leaves.
fn subscript(word: &str, shape: Shape) -> Option<Vec<u8>> {
    let bytes = word.as_bytes();
    if let Shape::Matrix { rows, columns, .. } = shape {
        let mut picks = vec![];
        let base = if bytes.starts_with(b"_m") { b'0' } else { b'1' };
        for part in word.strip_prefix('_')?.split('_') {
            let part = if base == b'0' { part.strip_prefix('m')? } else { part };
            let &[r, c] = part.as_bytes() else { return None };
            let (r, c) = (r.checked_sub(base)?, c.checked_sub(base)?);
            if r >= rows || c >= columns {
                return None;
            }
            picks.push(r * columns + c);
        }
        return (picks.len() <= 4).then_some(picks);
    }
    if bytes.len() > 4 {
        return None;
    }
    let of = |set: &[u8]| bytes.iter().map(|b| set.iter().position(|s| s == b).filter(|&k| k < shape.count()).map(|k| k as u8)).collect::<Option<Vec<u8>>>();
    of(b"xyzw").or_else(|| of(b"rgba"))
}
