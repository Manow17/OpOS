//! Conversions: which there are, how bad one is, and the nodes that make them.

use super::{Check, known};
use crate::names::Name;
use crate::report::{Got, Span};
use crate::tree::{E, Role, What};
use crate::types::{Scalar, Shape, Ty, Type};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// How far a kind of number lies from another, for choosing among functions
/// (measured: fxc prefers what is less far, and says X3067 where two are equal).
pub fn far(from: Scalar, to: Scalar) -> u32 {
    use Scalar::*;
    let least = matches!(to, Min16Float | Min10Float);
    let large = matches!(to, Float | Double);
    if from == to {
        return 0;
    }
    match from {
        Bool => if to == Half { 2 } else { 1 },
        LitInt => match to {
            Int | Uint => 0,
            Bool => 1,
            _ => 2,
        },
        LitFloat => if least { 2 } else if to.is_float() { 0 } else { 1 },
        Int => match to {
            Uint | LitInt => 1,
            Bool | Min16Int | Min12Int => 2,
            Min16Uint => 4,
            Half => 8,
            _ => 6,
        },
        Uint => match to {
            Int | LitInt => 1,
            Bool | Min16Int | Min12Int | Min16Uint => 2,
            Half => 8,
            _ => 6,
        },
        Min16Int => match to {
            Int | LitInt => 1,
            Bool | Min12Int => 2,
            Half => 6,
            _ => 4,
        },
        Min12Int => match to {
            Int | Min16Int | LitInt => 1,
            Bool => 2,
            Half => 6,
            _ => 4,
        },
        Min16Uint => match to {
            Uint => 1,
            Int | LitInt => 2,
            Bool | Min16Int | Min12Int => 4,
            Half => 8,
            _ => 6,
        },
        Half | Float => if large { 1 } else { 2 },
        Double => 1,
        Min16Float => if large { 1 } else if to == Half { 3 } else { 2 },
        Min10Float => if large || to == Min16Float { 1 } else if to == Half { 3 } else { 2 },
    }
}

/// The type two sides are worked out in.
pub fn join(a: Scalar, b: Scalar) -> Scalar {
    use Scalar::*;
    let (a, b) = if a == Bool && b == Bool { (Int, Int) } else { (a, b) };
    let rank = |s| match s {
        Bool => 0,
        LitInt => 1,
        Min12Int => 2,
        Min16Int => 3,
        Min16Uint => 4,
        Int => 5,
        Uint => 6,
        LitFloat => 7,
        Min10Float => 8,
        Min16Float => 9,
        Half => 10,
        Float => 11,
        Double => 12,
    };
    match if rank(a) > rank(b) { (a, b) } else { (b, a) } {
        (LitInt, Bool) => Int,
        (LitFloat, LitInt | LitFloat) => LitFloat,
        (LitFloat, _) => Float,
        (more, _) => more,
    }
}

/// Whether a number of kind `from` may lose something as `to`.
pub fn narrows(from: Scalar, to: Scalar) -> bool {
    let bits = |s| match s {
        Scalar::Double => 64,
        Scalar::Min16Float | Scalar::Min16Int | Scalar::Min16Uint => 16,
        Scalar::Min10Float => 10,
        Scalar::Min12Int => 12,
        _ => 32,
    };
    let counts = |s: Scalar| s != Scalar::Bool && !s.is_literal();
    counts(from) && counts(to) && bits(from) > bits(to)
}

impl Check<'_> {
    /// Whether an implicit conversion exists, and how bad it is: first by
    /// shape, then by the kind of number.
    pub fn cost(&self, from: Ty, to: Ty) -> Option<u32> {
        let types = &self.p.types;
        if types.same(from, to) {
            return Some(0);
        }
        match (types.get(from), types.get(to)) {
            (Type::Number(s, x), Type::Number(t, y)) => {
                known::fit(x, y)?;
                let shape = u32::from(x.count() != y.count());
                Some(shape * 256 + far(s, t))
            }
            (Type::Object(a), Type::Object(b)) => (a.kind == b.kind && (a.of == b.of || a.kind.is_sampler()) && (a.count == b.count || b.count == 0) || a.kind.is_old_sampler() && b.kind.is_old_sampler()).then_some(1),
            (Type::Struct(_), Type::Struct(_)) => self.alike(from, to).then_some(1),
            (Type::Array(_, n), Type::Array(_, m)) => (n == m && self.alike(from, to)).then_some(1),
            _ => None,
        }
    }

    /// The same numbers in both, however they are put together, and no objects.
    fn alike(&self, a: Ty, b: Ty) -> bool {
        let t = &self.p.types;
        if t.leaves(a) != t.leaves(b) || t.has_objects(a) || t.has_objects(b) {
            return false;
        }
        let (mut x, mut y) = (Vec::new(), Vec::new());
        t.scalars(a, &mut x);
        t.scalars(b, &mut y);
        x == y
    }

    /// Whether the conversion loses components.
    fn cuts(&self, from: Ty, to: Ty) -> bool {
        matches!((self.p.types.numeric(from), self.p.types.numeric(to)), (Some((_, x)), Some((_, y))) if x.count() > y.count())
    }

    /// A Convert node, its value worked out if that is known.
    pub fn convert(&mut self, at: Span, e: E, to: Ty) -> E {
        let x = &self.p.exprs[e.0 as usize];
        if x.ty == to {
            return e;
        }
        let known = x.known.as_ref().and_then(|k| known::convert(&self.p.types, x.ty, to, k));
        let e = self.expr(at, to, What::Convert(e));
        self.p.exprs[e.0 as usize].known = known;
        e
    }

    /// `e` as a value of type `to`, by an implicit conversion; None: there is none.
    pub fn converted(&mut self, at: Span, e: E, to: Ty, who: Option<Name>) -> Got<Option<E>> {
        let from = self.ty(e);
        if let What::List(_) = self.p.expr(e).kind {
            return self.fill(e, to);
        }
        if from == to && from != Ty::VOID {
            return Ok(Some(e));
        }
        if self.cost(from, to).is_none() {
            return Ok(None);
        }
        let who = who.map_or(String::new(), |n| format!("'{}': ", self.names.str(n)));
        if let (Some((s, _)), Some((t, _))) = (self.p.types.numeric(from), self.p.types.numeric(to)) {
            if narrows(s, t) {
                self.report.warning(at, 3205, format_args!("{who}conversion from larger type to smaller, possible loss of data"))?;
            }
        }
        if self.cuts(from, to) {
            self.report.warning(at, 3206, format_args!("{who}implicit truncation of vector type"))?;
        }
        Ok(Some(self.convert(at, e, to)))
    }

    /// The same, where it has to be possible.
    pub fn needs(&mut self, at: Span, e: E, to: Ty, who: Option<Name>) -> Got<E> {
        if let Some(e) = self.converted(at, e, to, who)? {
            return Ok(e);
        }
        let numbers = self.p.types.numeric(self.ty(e)).is_some() && self.p.types.numeric(to).is_some();
        let (from, to) = (self.value_name(e), self.type_name(to));
        let who = who.map_or(String::new(), |n| format!("'{}': ", self.names.str(n)));
        let how = if numbers { "implicitly " } else { "" };
        Err(self.report.error(at, 3017, format_args!("{who}cannot {how}convert from '{from}' to '{to}'")))
    }

    /// The type of an expression in a message: `const` where it is no variable.
    pub fn value_name(&self, e: E) -> String {
        let name = self.type_name(self.ty(e));
        if self.p.expr(e).place { name } else { format!("const {name}") }
    }

    /// The parts of a list, lists in lists opened.
    fn parts(&self, list: E) -> Vec<E> {
        let (mut left, mut all) = (vec![list], Vec::new());
        while let Some(e) = left.pop() {
            match &self.p.expr(e).kind {
                What::List(more) => left.extend(more.iter().rev()),
                _ => all.push(e),
            }
        }
        all
    }

    /// `{ ... }` as a value of type `to`: as many numbers as it has.
    fn fill(&mut self, list: E, to: Ty) -> Got<Option<E>> {
        let parts = self.parts(list);
        let types = &self.p.types;
        let count = parts.iter().fold(0u64, |n, &e| n + u64::from(types.leaves(self.ty(e))));
        if count != u64::from(types.leaves(to)) || parts.iter().any(|&e| self.ty(e) == Ty::VOID || self.ty(e) == Ty::TEXT) {
            return Ok(None);
        }
        if types.has_objects(to) != parts.iter().any(|&e| types.has_objects(self.ty(e))) {
            return Ok(None);
        }
        let at = self.at(list);
        Ok(Some(self.gather(at, to, parts)))
    }

    /// A Make node of parts that have just the leaves of `to`.
    pub fn gather(&mut self, at: Span, to: Ty, parts: Vec<E>) -> E {
        let mut known = Vec::new();
        let mut all = true;
        for &e in &parts {
            let x = self.p.expr(e);
            let Some(k) = &x.known else {
                all = false;
                break;
            };
            let mut from = Vec::new();
            self.p.types.scalars(x.ty, &mut from);
            known.extend(from.into_iter().zip(k.iter().copied()));
        }
        let e = self.expr(at, to, What::Make(parts));
        if all {
            let mut wanted = Vec::new();
            self.p.types.scalars(to, &mut wanted);
            self.p.exprs[e.0 as usize].known = Some(known.into_iter().zip(wanted).map(|((from, bits), to)| known::change(from, to, bits)).collect());
        }
        e
    }

    /// `(T)x`.
    pub fn cast(&mut self, at: Span, to: Ty, of: E) -> Got<E> {
        let from = self.ty(of);
        if to == Ty::VOID {
            return Ok(self.expr(at, to, What::Convert(of)));
        }
        if from == to {
            // No place any more.
            let known = self.p.expr(of).known.clone();
            let e = self.expr(at, to, What::Convert(of));
            self.p.exprs[e.0 as usize].known = known;
            return Ok(e);
        }
        let types = &self.p.types;
        let numbers = types.numeric(from).is_some() && types.numeric(to).is_some();
        let (n, m) = (types.leaves(from), types.leaves(to));
        let fits = if numbers {
            self.cost(from, to).is_some()
        } else {
            let one = n == 1 && types.numeric(from).is_some();
            self.cost(from, to).is_some() || m > 0 && (one || n >= m) && !types.has_objects(from) && !types.has_objects(to)
        };
        if !fits {
            let (from, to) = (self.type_name(from), self.type_name(to));
            return Err(self.report.error(at, 3017, format_args!("cannot convert from '{from}' to '{to}'")));
        }
        Ok(self.convert(at, of, to))
    }

    /// `T(x, y)`.
    pub fn make(&mut self, at: Span, to: Ty, of: Vec<E>) -> Got<E> {
        let Some((scalar, shape)) = self.p.types.numeric(to) else {
            if let [one] = of[..] {
                return self.cast(at, to, one);
            }
            let name = self.type_name(to);
            return Err(self.report.error(at, 3037, format_args!("constructors only defined for numeric base types ('{name}')")));
        };
        for &e in &of {
            if self.p.types.numeric(self.ty(e)).is_none() {
                return Err(self.report.error(at, 3014, format_args!("incorrect number of arguments to numeric-type constructor")));
            }
        }
        if let [one] = of[..] {
            // float4(x) spreads or cuts, as a cast does.
            if shape.count() == 1 || self.p.types.leaves(self.ty(one)) as usize == shape.count() || self.p.types.leaves(self.ty(one)) == 1 {
                return self.cast(at, to, one);
            }
        }
        let count: usize = of.iter().map(|&e| self.p.types.leaves(self.ty(e)) as usize).sum();
        if count != shape.count() {
            return Err(self.report.error(at, 3014, format_args!("incorrect number of arguments to numeric-type constructor")));
        }
        let _ = scalar;
        Ok(self.gather(at, to, of))
    }

    /// An argument for `out`: a place of `to`'s type, or a Convert of one.
    pub fn out_argument(&mut self, e: E, to: Ty) -> Got<E> {
        let at = self.at(e);
        self.gives(at, e, to, None)
    }

    /// The same for `who`'s parameter; the value goes back into as many numbers only.
    pub fn gives(&mut self, at: Span, e: E, to: Ty, who: Option<Name>) -> Got<E> {
        let from = self.ty(e);
        if !self.p.types.same(from, to) {
            let there = self.cost(to, from).is_some();
            if !there || self.p.types.leaves(from) != self.p.types.leaves(to) {
                let how = if there { "" } else { "implicitly " };
                let (from, to) = (self.type_name(from), self.type_name(to));
                let who = who.map_or(String::new(), |n| format!("'{}': ", self.names.str(n)));
                return Err(self.report.error(at, 3017, format_args!("{who}cannot {how}convert output parameter from '{to}' to '{from}'")));
            }
        }
        self.writes(at, e)?;
        if self.p.types.same(from, to) {
            return Ok(e);
        }
        Ok(self.convert(at, e, to))
    }

    /// Notes that a place is written, or says why it cannot be.
    pub fn writes(&mut self, at: Span, e: E) -> Got<()> {
        let mut root = e;
        loop {
            root = match &self.p.expr(root).kind {
                What::Pick(of, _) | What::Member(of, _) | What::Index(of, _) | What::Convert(of) => *of,
                What::Mips { of, .. } => *of,
                What::Variable(v) => {
                    let v = *v;
                    let role = self.p.var(v).role;
                    if self.p.expr(e).place {
                        self.p.vars[v.0 as usize].changed = true;
                        if !matches!(role, Role::Resource(_)) {
                            self.written.push(v);
                            self.p.vars[v.0 as usize].known = None;
                        }
                        return Ok(());
                    }
                    if matches!(role, Role::Constant { .. }) {
                        if self.flags & super::COMPATIBLE != 0 {
                            self.written.push(v);
                            self.p.vars[v.0 as usize].written = true;
                            return Ok(());
                        }
                        return Err(self.report.error(at, 3025, format_args!("global variables are implicitly constant, enable compatibility mode to allow modification")));
                    }
                    break;
                }
                _ if self.p.expr(e).place => return Ok(()),
                _ => break,
            };
        }
        Err(self.report.error(at, 3025, format_args!("l-value specifies const object")))
    }

    /// A constant node.
    pub fn constant(&mut self, at: Span, ty: Ty, bits: &[u64]) -> E {
        let e = self.expr(at, ty, What::Constant);
        self.p.exprs[e.0 as usize].known = Some(Rc::from(bits));
        e
    }

    /// A shape with another kind of number.
    pub fn with(&mut self, s: Scalar, shape: Shape) -> Ty {
        self.p.types.number(s, shape)
    }
}
