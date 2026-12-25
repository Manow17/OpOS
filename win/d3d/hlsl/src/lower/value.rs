//! Expressions, worked out into numbers.

use super::Lower;
use super::place::{Root, Vals};
use crate::check::known::{self, Path, form, path};
use crate::report::{Got, Span};
use crate::tree::{Binary, E, Unary, What};
use crate::types::{Scalar, Ty, Type};
use alloc::vec::Vec;
use opos_shader::{Bin, Cmp, Type as Form, Un, Value};

impl Lower<'_> {
    /// The numbers of an expression, leaf by leaf.
    pub fn value(&mut self, e: E) -> Got<Vals> {
        self.deeper(self.p.expr(e).at)?;
        let v = self.spine(e);
        self.depth -= 1;
        v
    }

    /// Long sums lean to the left: that way it does not go deeper.
    fn spine(&mut self, e: E) -> Got<Vals> {
        let (mut spine, mut at) = (Vec::new(), e);
        let mut v = loop {
            let x = self.p.expr(at);
            if let Some(k) = &x.known {
                break self.constants(x.ty, k);
            }
            match x.kind {
                What::Unary(_, a) | What::Binary(_, a, _) | What::Convert(a) | What::Comma(a, _) => {
                    spine.push(at);
                    at = a;
                }
                What::Variable(_) | What::Member(..) | What::Front(_) | What::Pick(..) | What::Index(..) | What::Mips { .. } => {
                    let p = self.path(at)?;
                    let v = self.load_place(&p);
                    let x = self.p.expr(at);
                    let part = matches!(x.kind, What::Index(of, _) if matches!(self.p.types.get(self.p.expr(of).ty), Type::Array(..)));
                    let works = |&&e: &&E| matches!(self.p.expr(e).kind, What::Unary(..) | What::Binary(..));
                    let by = if part { x.at } else { spine.iter().rev().find(works).map_or(self.reading, |&e| self.p.expr(e).at) };
                    self.c.unset.read(&v, by);
                    break v;
                }
                _ => break self.other(at)?,
            }
        };
        for &e in spine.iter().rev() {
            let x = self.p.expr(e);
            v = match x.kind {
                What::Unary(op, _) => v.into_iter().map(|a| self.unary(op, a)).collect(),
                What::Binary(op, _, b) => {
                    let s = self.scalar(b);
                    let before = core::mem::replace(&mut self.reading, x.at);
                    let b = self.value(b)?;
                    self.reading = before;
                    v.into_iter().zip(b).map(|(a, b)| self.binary(op, s, a, b, x.at)).collect::<Got<Vals>>()?
                }
                What::Convert(a) => {
                    let from = self.p.expr(a).ty;
                    self.no_doubles(from, x.ty, x.at)?;
                    self.converted(from, x.ty, v)
                }
                What::Comma(_, b) => self.value(b)?,
                _ => v,
            };
        }
        Ok(v)
    }

    pub fn constants(&mut self, t: Ty, known: &[u64]) -> Vals {
        self.scalars(t).into_iter().zip(known).map(|(s, &bits)| self.c.constant(form(s), bits)).collect()
    }

    fn unary(&mut self, op: Unary, a: Value) -> Value {
        self.c.un(if op == Unary::Neg { Un::Neg } else { Un::Not }, a)
    }

    /// `a op b`, both of scalar `s`.
    pub fn binary(&mut self, op: Binary, s: Scalar, a: Value, b: Value, at: Span) -> Got<Value> {
        if op.compares() {
            let (cmp, turn) = known::compare(op, s.is_unsigned());
            return Ok(if turn { self.c.cmp(cmp, b, a) } else { self.c.cmp(cmp, a, b) });
        }
        if s.is_float() && op == Binary::Rem {
            if s == Scalar::Double {
                return Err(self.report.error(at, 3684, format_args!("modulo cannot be used with doubles, cast to float first")));
            }
            return Ok(self.float_rem(a, b));
        }
        if form(s) == Form::F32 && op == Binary::Div {
            return Ok(self.quotient(a, b));
        }
        if matches!(op, Binary::Div | Binary::Rem) && s.is_whole() {
            self.whole_division(at, op, s, a, b)?;
        }
        if matches!(op, Binary::Div | Binary::Rem) && s.is_whole() && !s.is_unsigned() && self.c.known(b).is_none() {
            return Ok(self.signed_division(op, a, b));
        }
        Ok(self.c.bin(known::operation(op, s), a, b))
    }

    /// What fxc says of the divisions that are left.
    fn whole_division(&mut self, at: Span, op: Binary, s: Scalar, a: Value, b: Value) -> Got<()> {
        let (a, b) = (self.c.known(a), self.c.known(b));
        let by_zero = (b == Some(0)).then(|| self.report.error(at, 4010, format_args!("Unsigned integer divide by zero")));
        if !s.is_unsigned() && (by_zero.is_some() || a.is_none() || b.is_none()) {
            if s != Scalar::Int && s != Scalar::LitInt {
                let what = if op == Binary::Div { "division" } else { "remainder" };
                return Err(self.report.error(at, 3706, format_args!("signed integer {what} is not supported on minimum-precision types. Cast to int to use 32-bit division.")));
            }
            let what = if op == Binary::Div { "divides" } else { "modulus" };
            self.report.first(at, 3556, format_args!("integer {what} may be much slower, try using uints if possible."))?;
        }
        by_zero.map_or(Ok(()), Err)
    }

    /// By a number that may be 0: fxc divides without the signs, and the rest
    /// of a division by 0 is the same for all shaders.
    fn signed_division(&mut self, op: Binary, a: Value, b: Value) -> Value {
        let (x, y, zero) = (self.c.un(Un::Abs, a), self.c.un(Un::Abs, b), self.c.i32(0));
        let (op, sign) = if op == Binary::Div { (Bin::DivU, self.c.bin(Bin::Xor, a, b)) } else { (Bin::RemU, a) };
        let v = self.c.bin(op, x, y);
        let on = self.c.cmp(Cmp::Lt, sign, zero);
        let other = self.c.un(Un::Neg, v);
        self.c.select(on, other, v)
    }

    pub fn change(&mut self, from: Scalar, to: Scalar, v: Value) -> Value {
        match path(from, to) {
            Path::Same => v,
            Path::Truth => self.c.truth(v),
            Path::Digit(t) if let Some(&word) = self.masks.get(&v.0) => {
                // fxc takes it for one of its own, all ones or 0.
                let one = self.c.i32(known::one(t) as i32);
                let digit = self.c.bin(Bin::And, word, one);
                self.c.bits(t, digit)
            }
            Path::Digit(t) => {
                let (one, zero) = (self.c.constant(t, known::one(t)), self.c.zero(t));
                self.c.select(v, one, zero)
            }
            Path::By(c, t) => self.c.convert(c, t, v),
        }
    }

    /// The numbers of a value of one type as those of another.
    pub fn converted(&mut self, from: Ty, to: Ty, v: Vals) -> Vals {
        if from == to || to == Ty::VOID {
            return if to == Ty::VOID { Vals::new() } else { v };
        }
        let types = &self.p.types;
        if let (Some((s, x)), Some((t, y))) = (types.numeric(from), types.numeric(to)) {
            let Some(which) = known::fit(x, y) else { return v };
            return which.into_iter().map(|k| self.change(s, t, v[usize::from(k)])).collect();
        }
        if types.has_objects(from) || types.has_objects(to) {
            return v;
        }
        let (a, b) = (self.scalars(from), self.scalars(to));
        let one = a.len() == 1;
        b.into_iter().enumerate().map(|(k, t)| self.change(a[if one { 0 } else { k }], t, v[if one { 0 } else { k }])).collect()
    }

    /// Before shader model 5 nothing becomes a double.
    fn no_doubles(&mut self, from: Ty, to: Ty, at: Span) -> Got<()> {
        let double = |t: Ty| self.p.types.numeric(t).is_some_and(|n| n.0 == Scalar::Double);
        if self.model.0 >= 5 || double(from) || !double(to) {
            return Ok(());
        }
        let profile = self.profile;
        Err(self.report.error(at, 3651, format_args!("{profile} does not support doubles")))
    }

    /// What neither stands anywhere nor leans to the left.
    fn other(&mut self, e: E) -> Got<Vals> {
        let x = self.p.expr(e);
        if matches!(x.kind, What::Make(_)) {
            return self.made(e);
        }
        let before = core::mem::replace(&mut self.reading, x.at);
        let v = self.made(e)?;
        self.reading = before;
        Ok(v)
    }

    fn made(&mut self, e: E) -> Got<Vals> {
        let p = self.p;
        let x = p.expr(e);
        match &x.kind {
            &What::Choose { on, yes, no } => {
                let on = self.value(on)?;
                let (yes, no) = (self.value(yes)?, self.value(no)?);
                Ok(yes.into_iter().zip(no).enumerate().map(|(k, (a, b))| self.c.select(on[if on.len() == 1 { 0 } else { k }], a, b)).collect())
            }
            What::Make(parts) => {
                let wanted = self.scalars(x.ty);
                let mut all = Vals::with_capacity(wanted.len());
                for &part in parts {
                    let v = self.value(part)?;
                    for (v, s) in v.into_iter().zip(self.scalars(p.expr(part).ty)) {
                        let v = match wanted.get(all.len()) {
                            Some(&to) => self.change(s, to, v),
                            None => v,
                        };
                        all.push(v);
                    }
                }
                Ok(all)
            }
            &What::Assign(to, from) => {
                let place = self.target(to)?;
                let v = self.value(from)?;
                self.whole_texel(&place, v.len(), x.at)?;
                self.store(&place, &v);
                Ok(v)
            }
            &What::Change(op, to, by) => {
                let (work, own) = (p.expr(by).ty, x.ty);
                let s = self.scalar(by);
                // The value before the old one, and where the value calls a
                // function of the source, fxc looks for the place once more.
                let place = self.target(to)?;
                let again = self.calls(by);
                let by = self.value(by)?;
                let old = if again { self.path(to)? } else { place.clone() };
                let old = self.load_place(&old);
                self.c.unset.read(&old, x.at);
                let old = self.converted(own, work, old);
                let new = old.into_iter().zip(by).map(|(a, b)| self.binary(op, s, a, b, x.at)).collect::<Got<Vals>>()?;
                let new = self.converted(work, own, new);
                self.whole_texel(&place, new.len(), x.at)?;
                self.store(&place, &new);
                Ok(new)
            }
            &What::Step { of, down, after } => {
                let place = self.target(of)?;
                let old = self.load_place(&place);
                self.c.unset.read(&old, x.at);
                let mut new = Vals::with_capacity(old.len());
                for &v in &old {
                    let t = self.c.ty(v);
                    let one = self.c.constant(t, known::one(t));
                    new.push(self.c.bin(if down { Bin::Sub } else { Bin::Add }, v, one));
                }
                self.whole_texel(&place, new.len(), x.at)?;
                self.store(&place, &new);
                Ok(if after { old } else { new })
            }
            What::Call(f, args) => self.call(x.at, *f, args),
            What::Intrinsic(which, args) => self.intrinsic(x.at, *which, args, x.ty),
            What::Method(which, of, args) => self.method(x.at, *which, *of, args, x.ty),
            _ => Err(self.report.error(x.at, 3000, format_args!("syntax error: a value is expected"))),
        }
    }

    /// A typed buffer or texture takes whole elements only.
    fn whole_texel(&mut self, place: &super::place::Place, count: usize, at: Span) -> Got<()> {
        if let Root::Texel { of, .. } = &place.root {
            if self.p.types.leaves(of.of) as usize != count {
                return Err(self.report.error(at, 4596, format_args!("typed UAV stores must write all declared components.")));
            }
        }
        Ok(())
    }

    /// Whether an expression calls a function of the source.
    fn calls(&self, e: E) -> bool {
        let mut left = alloc::vec![e];
        while let Some(e) = left.pop() {
            match &self.p.expr(e).kind {
                What::Call(..) => return true,
                kind => kind.parts(&mut |e| left.push(e)),
            }
        }
        false
    }

    /// The first number of an expression.
    pub fn single(&mut self, e: E) -> Got<Value> {
        let v = self.value(e)?;
        match v.first() {
            Some(&v) => Ok(v),
            None => Err(self.report.error(self.p.expr(e).at, 3019, format_args!("scalar value expected"))),
        }
    }
}
