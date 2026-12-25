//! The intrinsic functions in the shader form, as fxc's listings have them.
//!
//! * here: which stages and profiles have what, vectors and matrices, and what
//!   does more than arithmetic; `math.rs`: what works number by number.
//! * `tess.rs`: tessellation factors; `range.rs`: whether a number may be negative.

mod math;
mod range;
mod tess;

use super::Lower;
use super::place::Vals;
use crate::check::COMPATIBLE;
use crate::check::intrinsics::Intrinsic;
use crate::check::known::form;
use crate::report::{Got, Span};
use crate::tree::{E, What};
use crate::types::{Shape, Ty};
use alloc::vec::Vec;
use core::fmt::Arguments;
use opos_shader::{At, AtomicOp, Bin, Cmp, Conv, Op, Stage, Tri, Type, Un, Value};

/// What the names of whole families begin with.
const LOCKED: &str = "Interlocked";
const TESSELLATES: &str = "Process";
const OLD: &str = "tex";

/// Component `k` of argument `j`; a scalar is spread out.
fn pick(a: &[Vals], j: usize, k: usize) -> Value {
    a.get(j).and_then(|v| v.get(k).or(v.last())).copied().unwrap_or(Value(0))
}

/// The components of argument `j`.
fn list(a: &[Vals], j: usize) -> &[Value] {
    match a.get(j) {
        Some(v) => v,
        None => &[],
    }
}

/// The rows and columns of a matrix; a vector's are what `line` says.
fn extent(shape: Shape, line: (usize, usize)) -> (usize, usize) {
    match shape {
        Shape::Matrix { rows, columns, .. } => (rows.into(), columns.into()),
        _ => line,
    }
}

impl Lower<'_> {
    pub fn intrinsic(&mut self, at: Span, which: Intrinsic, args: &[E], ty: Ty) -> Got<Vals> {
        use Intrinsic::*;
        self.allowed(at, which, args)?;
        let name = which.name();
        match which {
            AllMemoryBarrier | DeviceMemoryBarrier | GroupMemoryBarrier => {
                self.c.act(Op::Barrier { group: false, memory: true });
                return Ok(Vals::new());
            }
            AllMemoryBarrierSync | DeviceMemoryBarrierSync | GroupMemoryBarrierSync => {
                self.c.act(Op::Barrier { group: true, memory: true });
                return Ok(Vals::new());
            }
            SourceMark => {
                self.report.warning(at, 3585, format_args!("source_mark is most useful in /Od builds.  Without /Od source_mark can be moved around in the final shader by optimizations."))?;
                return Ok(Vals::new());
            }
            TargetSamples => return Ok(Vals::from([self.c.one(Op::Samples { view: None })])),
            AtCentroid | AtSample | AtSnapped => return self.evaluate(at, which, args),
            _ if name.starts_with(LOCKED) => return self.interlocked(at, which, args),
            _ if name.starts_with(OLD) => return self.old_sample(which, args, ty),
            _ => {}
        }
        // What the function only writes comes behind.
        let takes = match which {
            Modf | Frexp | Sincos | AsUint => 1,
            _ if name.starts_with(TESSELLATES) => 2,
            _ => args.len(),
        };
        let mut a = Vec::with_capacity(takes);
        for &e in args.iter().take(takes) {
            a.push(self.value(e)?);
        }
        let first: Vals = a.first().cloned().unwrap_or_default();
        Ok(match which {
            All => Vals::from([self.all(&first)]),
            Any => Vals::from([self.any(&first)]),
            Dot => Vals::from([self.dot(&first, list(&a, 1))]),
            Length => Vals::from([self.length(&first)]),
            Distance => {
                let far = self.zip(Bin::Sub, &first, list(&a, 1));
                Vals::from([self.length(&far)])
            }
            Normalize => {
                let square = self.dot(&first, &first);
                let by = self.c.un(Un::Rsqrt, square);
                first.iter().map(|&v| self.mul(v, by)).collect()
            }
            Cross => self.cross(&first, list(&a, 1)),
            Reflect => {
                let d = self.dot(&first, list(&a, 1));
                let twice = self.add(d, d);
                let by = self.neg(twice);
                self.each(&a, |l, [i, n, _]| {
                    let v = l.mul(n, by);
                    l.add(v, i)
                })
            }
            Refract => self.refract(&a),
            Faceforward => {
                let d = self.dot(list(&a, 1), list(&a, 2));
                let zero = self.number(self.c.ty(d), false);
                let on = self.c.cmp(Cmp::Le, zero, d);
                self.each(&a, |l, [n, ..]| {
                    let turned = l.neg(n);
                    l.c.select(on, turned, n)
                })
            }
            Determinant => Vals::from([self.determinant(&first)]),
            Transpose => {
                let (rows, columns) = args.first().map_or((1, 1), |&e| extent(self.shape(e), (1, 1)));
                (0..columns).flat_map(|c| (0..rows).map(move |r| r * columns + c)).filter_map(|k| first.get(k).copied()).collect()
            }
            Mul => self.product(&a, args),
            Lit => self.lit([pick(&a, 0, 0), pick(&a, 1, 0), pick(&a, 2, 0)]),
            Dst => {
                let one = self.number(self.c.ty(pick(&a, 0, 0)), true);
                let y = self.mul(pick(&a, 0, 1), pick(&a, 1, 1));
                Vals::from([one, y, pick(&a, 0, 2), pick(&a, 1, 3)])
            }
            ColorToBytes => {
                let most = self.hex(0x437f0080);
                [2, 1, 0, 3].into_iter().map(|k| {
                    let v = self.mul(pick(&a, 0, k), most);
                    self.c.convert(Conv::FloatToInt, Type::I32, v)
                }).collect()
            }
            Msad4 => self.differences(&a),
            AddUint64 => self.add_long(at, &a)?,
            Modf => {
                let whole: Vals = first.iter().map(|&v| self.c.un(Un::Trunc, v)).collect();
                self.give(args.get(1), &whole)?;
                self.zip(Bin::Sub, &first, &whole)
            }
            Frexp => {
                let (parts, powers) = self.parts(&first);
                self.give(args.get(1), &powers)?;
                parts
            }
            Sincos => {
                let sin: Vals = first.iter().map(|&v| self.c.un(Un::Sin, v)).collect();
                let cos: Vals = first.iter().map(|&v| self.c.un(Un::Cos, v)).collect();
                self.give(args.get(1), &sin)?;
                self.give(args.get(2), &cos)?;
                Vals::new()
            }
            AsUint if args.len() > 1 => {
                self.halves(at, &first, args)?;
                Vals::new()
            }
            AsDouble => self.each(&a, |l, [low, high, _]| l.double(low, high)),
            AsFloat => first.iter().map(|&v| self.c.bits(Type::F32, v)).collect(),
            AsInt | AsUint => first.iter().map(|&v| self.c.bits(Type::I32, v)).collect(),
            AccessMapped => first.iter().map(|&v| self.c.truth(v)).collect(),
            NonUniform => first,
            TargetSamplePosition => {
                let count = self.c.one(Op::Samples { view: None });
                self.sample_position(count, pick(&a, 0, 0)).into()
            }
            Clip => {
                self.clip(&first);
                Vals::new()
            }
            _ if name.starts_with(TESSELLATES) => {
                self.tessellate(which, &a, args)?;
                Vals::new()
            }
            _ => {
                let Some(&e) = args.first() else { return Ok(Vals::new()) };
                let (scalar, count) = (self.scalar(e), self.p.types.leaves(ty) as usize);
                let mut all = Vals::with_capacity(count);
                for k in 0..count {
                    all.push(self.math(at, which, scalar, [pick(&a, 0, k), pick(&a, 1, k), pick(&a, 2, k)])?);
                }
                all
            }
        })
    }

    /// fxc's errors where a stage or profile does not have a function.
    fn allowed(&mut self, at: Span, which: Intrinsic, args: &[E]) -> Got<()> {
        use Intrinsic::*;
        let (pixel, compute, old) = (self.stage == Stage::Pixel, self.stage == Stage::Compute, self.model < (5, 0));
        let (profile, name) = (self.profile, which.name());
        match which {
            _ if name.starts_with(OLD) && self.flags & COMPATIBLE == 0 => self.fails(at, 3523, format_args!("DX9-style intrinsics are disabled when not in dx9 compatibility mode.")),
            _ if !pixel && (which == Clip || which.needs_slopes(args.len())) => self.unmapped(at),
            TargetSamples | TargetSamplePosition if !pixel || self.model < (4, 1) => self.unmapped(at),
            Noise => self.unmapped(at),
            Printf | Errorf => self.fails(at, 3693, format_args!("{profile} does not support messages")),
            Abort => self.fails(at, 3692, format_args!("{profile} does not support aborts")),
            AllMemoryBarrier | AllMemoryBarrierSync | GroupMemoryBarrier | GroupMemoryBarrierSync | DeviceMemoryBarrierSync if !compute => self.fails(at, 3664, format_args!("{profile} does not support thread synchronization operations")),
            AtCentroid | AtSample | AtSnapped if !pixel || old => self.fails(at, 3672, format_args!("{profile} does not support pull-model attribute evaluation")),
            AccessMapped | AddUint64 if old => self.fails(at, 3535, format_args!("{name} requires shader model 5 or higher")),
            NonUniform if self.model < (5, 1) => self.fails(at, 3535, format_args!("'{name}' requires shader model 5 or higher")),
            Msad4 if old => self.fails(at, 3535, format_args!("{profile} does not support msad4")),
            _ if old && name.starts_with(LOCKED) => self.fails(at, 3660, format_args!("{profile} does not support interlocked operations")),
            _ if self.stage != Stage::Hull && name.starts_with(TESSELLATES) => self.fails(at, 3535, format_args!("{name} is only valid in hull shaders")),
            _ => Ok(()),
        }
    }

    fn fails<T>(&mut self, at: Span, number: u32, words: Arguments) -> Got<T> {
        Err(self.report.error(at, number, words))
    }

    pub(super) fn unmapped<T>(&mut self, at: Span) -> Got<T> {
        let profile = self.profile;
        self.fails(at, 4532, format_args!("cannot map expression to {profile} instruction set"))
    }

    // ---- Vectors and matrices ----

    /// Component by component of the first argument.
    fn each(&mut self, a: &[Vals], mut f: impl FnMut(&mut Self, [Value; 3]) -> Value) -> Vals {
        (0..a.first().map_or(0, |v| v.len())).map(|k| f(self, [pick(a, 0, k), pick(a, 1, k), pick(a, 2, k)])).collect()
    }

    fn zip(&mut self, op: Bin, a: &[Value], b: &[Value]) -> Vals {
        a.iter().zip(b).map(|(&x, &y)| self.c.bin(op, x, y)).collect()
    }

    fn dot(&mut self, a: &[Value], b: &[Value]) -> Value {
        let mut sum = None;
        for (&x, &y) in a.iter().zip(b) {
            let next = self.mul(x, y);
            sum = Some(match sum {
                Some(s) => self.add(s, next),
                None => next,
            });
        }
        sum.unwrap_or_else(|| self.hex(0))
    }

    fn length(&mut self, a: &[Value]) -> Value {
        if let [one] = *a {
            return self.c.un(Un::Abs, one);
        }
        let square = self.dot(a, a);
        self.c.un(Un::Sqrt, square)
    }

    fn any(&mut self, a: &[Value]) -> Value {
        let Some(&v) = a.first() else { return self.c.bool(false) };
        let t = self.c.ty(v);
        let mut all = v;
        if matches!(t, Type::F32 | Type::F64) {
            all = self.dot(a, a);
        } else {
            for &v in &a[1..] {
                all = self.c.bin(Bin::Or, all, v);
            }
        }
        if t == Type::Bool { all } else { self.c.truth(all) }
    }

    /// Of floats fxc asks whether the product is 0, whose order matters where it is tiny.
    fn all(&mut self, a: &[Value]) -> Value {
        let Some(&v) = a.first() else { return self.c.bool(true) };
        if !matches!(self.c.ty(v), Type::F32 | Type::F64) {
            let mut all = self.c.bool(true);
            for &v in a {
                let on = if self.c.ty(v) == Type::Bool { v } else { self.c.truth(v) };
                all = self.c.bin(Bin::And, all, on);
            }
            return all;
        }
        let mut fours = a.chunks_exact(4);
        let mut product = None;
        if let Some(&[x, y, z, w]) = fours.next() {
            let mut four = [x, y, z, w];
            for next in fours.by_ref() {
                for (v, &n) in four.iter_mut().zip(next) {
                    *v = self.mul(*v, n);
                }
            }
            let (first, second) = (self.mul(four[2], four[0]), self.mul(four[3], four[1]));
            product = Some(self.mul(second, first));
        }
        for &v in fours.remainder() {
            product = Some(match product {
                Some(p) => self.mul(p, v),
                None => v,
            });
        }
        self.c.truth(product.unwrap_or(v))
    }

    fn cross(&mut self, a: &[Value], b: &[Value]) -> Vals {
        let (&[ax, ay, az], &[bx, by, bz]) = (a, b) else { return Vals::new() };
        [(ay, bz, az, by), (az, bx, ax, bz), (ax, by, ay, bx)].into_iter().map(|(p, q, r, s)| self.minor(p, q, r, s)).collect()
    }

    /// `p * q - r * s`.
    fn minor(&mut self, p: Value, q: Value, r: Value, s: Value) -> Value {
        let (first, second) = (self.mul(p, q), self.mul(r, s));
        self.sub(first, second)
    }

    fn refract(&mut self, a: &[Vals]) -> Vals {
        let eta = pick(a, 2, 0);
        let d = self.dot(list(a, 0), list(a, 1));
        let one = self.hex(0x3f800000);
        let square = self.mul(d, d);
        let rest = self.sub(one, square);
        let by = self.mul(eta, eta);
        let rest = self.mul(rest, by);
        let k = self.sub(one, rest);
        let root = self.c.un(Un::Sqrt, k);
        let t = self.mul(eta, d);
        let t = self.add(t, root);
        let zero = self.hex(0);
        let on = self.c.cmp(Cmp::Le, zero, k);
        self.each(a, |l, [i, n, _]| {
            let v = l.minor(i, eta, t, n);
            l.c.select(on, v, zero)
        })
    }

    /// The three products of two rows' columns `p` and `q`, with those of a third.
    fn cofactor(&mut self, (x, y, z): (&[Value], &[Value], &[Value]), p: [usize; 3], q: [usize; 3], of: [usize; 3]) -> Value {
        let get = |r: &[Value], k: usize| r.get(k).copied().unwrap_or(Value(0));
        let (mut minors, mut by) = (Vals::new(), Vals::new());
        for ((p, q), of) in p.into_iter().zip(q).zip(of) {
            minors.push(self.minor(get(y, p), get(z, q), get(y, q), get(z, p)));
            by.push(get(x, of));
        }
        self.dot(&minors, &by)
    }

    fn determinant(&mut self, m: &[Value]) -> Value {
        match *m {
            [one] => one,
            [a, b, c, d] => self.minor(d, a, c, b),
            _ if m.len() == 9 => self.cofactor((&m[..3], &m[3..6], &m[6..]), [1, 2, 0], [2, 0, 1], [0, 1, 2]),
            _ if m.len() == 16 => {
                let rows = (&m[4..8], &m[8..12], &m[12..]);
                let four = [
                    self.cofactor(rows, [2, 3, 1], [3, 1, 2], [1, 2, 3]),
                    self.cofactor(rows, [3, 0, 2], [2, 3, 0], [0, 2, 3]),
                    self.cofactor(rows, [1, 3, 0], [3, 0, 1], [0, 1, 3]),
                    self.cofactor(rows, [2, 0, 1], [1, 2, 0], [0, 1, 2]),
                ];
                self.dot(&four, &m[..4])
            }
            _ => self.hex(0),
        }
    }

    /// `mul`: a vector is a row on the left and a column on the right.
    fn product(&mut self, a: &[Vals], args: &[E]) -> Vals {
        let (&[ref x, ref y], &[left, right]) = (a, args) else { return Vals::new() };
        let (left, right) = (self.shape(left), self.shape(right));
        if left == Shape::One || right == Shape::One {
            return (0..x.len().max(y.len())).map(|k| self.mul(pick(a, 0, k), pick(a, 1, k))).collect();
        }
        let (rows, inner) = extent(left, (1, x.len()));
        let (_, columns) = extent(right, (y.len(), 1));
        let mut all = Vals::with_capacity(rows * columns);
        for r in 0..rows {
            let row: Vals = x.iter().skip(r * inner).take(inner).copied().collect();
            for c in 0..columns {
                let column: Vals = y.iter().skip(c).step_by(columns.max(1)).copied().collect();
                all.push(self.dot(&row, &column));
            }
        }
        all
    }

    fn lit(&mut self, [l, h, m]: [Value; 3]) -> Vals {
        let (one, zero) = (self.hex(0x3f800000), self.hex(0));
        let (lit, shines) = (self.c.cmp(Cmp::Le, zero, l), self.c.cmp(Cmp::Le, zero, h));
        let diffuse = self.c.select(lit, l, zero);
        let log = self.c.un(Un::Log2, h);
        let log = self.mul(log, m);
        let power = self.c.un(Un::Exp2, log);
        let both = self.c.bin(Bin::And, lit, shines);
        let specular = self.c.select(both, power, zero);
        Vals::from([one, diffuse, specular, one])
    }

    /// `msad4`: how far the bytes of the first lie from those of the second
    /// pair of words, from four places on, where the first has any.
    fn differences(&mut self, a: &[Vals]) -> Vals {
        let (by, low, high) = (pick(a, 0, 0), pick(a, 1, 0), pick(a, 1, 1));
        let (zero, eight) = (self.c.i32(0), self.c.i32(8));
        (0..4).map(|k: i32| {
            let mut seen = low;
            if k > 0 {
                let (down, up) = (self.c.i32(8 * k), self.c.i32(32 - 8 * k));
                let (first, second) = (self.c.bin(Bin::ShrU, low, down), self.c.bin(Bin::Shl, high, up));
                seen = self.add(first, second);
            }
            let mut sum = pick(a, 2, k as usize);
            for byte in 0..4 {
                let from = self.c.i32(8 * byte);
                let (w, v) = (self.c.tri(Tri::BitsU, by, from, eight), self.c.tri(Tri::BitsU, seen, from, eight));
                let far = self.sub(w, v);
                let far = self.c.un(Un::Abs, far);
                let on = self.c.cmp(Cmp::Eq, w, zero);
                let far = self.c.select(on, zero, far);
                sum = self.add(sum, far);
            }
            sum
        }).collect()
    }

    /// Pairs of words, the low one first.
    fn add_long(&mut self, at: Span, a: &[Vals]) -> Got<Vals> {
        let count = a.first().map_or(0, |v| v.len());
        if count != 2 && count != 4 {
            return self.fails(at, 3535, format_args!("AddUint64 can only be applied to uint2 and uint4 operands"));
        }
        let mut all = Vals::new();
        for k in (0..count).step_by(2) {
            let low = self.add(pick(a, 0, k), pick(a, 1, k));
            let over = self.c.cmp(Cmp::LtU, low, pick(a, 0, k));
            let carry = self.c.digit(over);
            let high = self.add(pick(a, 0, k + 1), pick(a, 1, k + 1));
            all.push(low);
            all.push(self.add(high, carry));
        }
        Ok(all)
    }

    // ---- The bits of numbers ----

    /// `frexp`: numbers from 0.5 to 1, and the powers of two as floats.
    fn parts(&mut self, a: &[Value]) -> (Vals, Vals) {
        let [exponent, less, shift, rest, half] = [0x7f800000, 0xc1000000, 23, 0x7fffff, 0x3f000000].map(|bits| self.c.u32(bits));
        let (zero, none) = (self.c.i32(0), self.hex(0));
        a.iter().map(|&x| {
            let bits = self.c.bits(Type::I32, x);
            let on = self.c.cmp(Cmp::Ne, x, none);
            let power = self.c.bin(Bin::And, bits, exponent);
            let power = self.add(power, less);
            let power = self.c.bin(Bin::Shr, power, shift);
            let power = self.c.select(on, power, zero);
            let part = self.c.bin(Bin::And, bits, rest);
            let part = self.add(part, half);
            let part = self.c.select(on, part, zero);
            (self.c.bits(Type::F32, part), self.c.convert(Conv::IntToFloat, Type::F32, power))
        }).unzip()
    }

    fn double(&mut self, low: Value, high: Value) -> Value {
        let (low, high) = (self.c.convert(Conv::WidenU, Type::I64, low), self.c.convert(Conv::WidenU, Type::I64, high));
        let shift = self.c.constant(Type::I64, 32);
        let high = self.c.bin(Bin::Shl, high, shift);
        let bits = self.c.bin(Bin::Or, low, high);
        self.c.convert(Conv::Bits, Type::F64, bits)
    }

    /// `asuint(double, out low, out high)`.
    fn halves(&mut self, at: Span, a: &[Value], args: &[E]) -> Got<()> {
        if let Some(&What::Convert(of)) = args.first().map(|&e| &self.p.expr(e).kind) && self.scalar(of).is_literal() {
            let profile = self.profile;
            return self.fails(at, 3543, format_args!("asuint can only be used on double values on {profile}"));
        }
        let shift = self.c.constant(Type::I64, 32);
        let (low, high): (Vals, Vals) = a.iter().map(|&v| {
            let bits = self.c.convert(Conv::Bits, Type::I64, v);
            let high = self.c.bin(Bin::ShrU, bits, shift);
            (self.c.convert(Conv::Narrow, Type::I32, bits), self.c.convert(Conv::Narrow, Type::I32, high))
        }).unzip();
        if let ([low, _], [_, high]) = (&low[..], &high[..]) {
            // fxc mixes the words of two up, and programs get what it gives.
            let both = [*low, *high];
            self.give(args.get(1), &both)?;
            return self.give(args.get(2), &both);
        }
        self.give(args.get(1), &low)?;
        self.give(args.get(2), &high)
    }

    // ---- What does more ----

    /// Writes what a function gives through an `out` argument, if it is there.
    pub(super) fn give(&mut self, to: Option<&E>, v: &[Value]) -> Got<()> {
        if let Some(&e) = to {
            let (p, ty) = (self.p, self.p.expr(e).ty);
            // Into a variable of another type: turned around.
            let to = match p.expr(e).kind {
                What::Convert(inner) => inner,
                _ => e,
            };
            let v = self.converted(ty, p.expr(to).ty, v.to_vec());
            let place = self.target(to)?;
            self.store(&place, &v);
        }
        Ok(())
    }

    pub(super) fn slope(&mut self, y: bool, fine: bool, value: Value) -> Value {
        self.c.one(Op::Slope { y, fine, value })
    }

    fn clip(&mut self, a: &[Value]) {
        let zero = self.hex(0);
        let mut out = self.c.bool(false);
        for &v in a {
            let below = self.c.cmp(Cmp::Lt, v, zero);
            out = self.c.bin(Bin::Or, out, below);
        }
        if let Some(mask) = self.c.mask {
            out = self.c.bin(Bin::And, mask, out);
        }
        self.c.act(Op::Discard(out));
    }

    /// An input elsewhere than its declaration says.
    fn evaluate(&mut self, at: Span, which: Intrinsic, args: &[E]) -> Got<Vals> {
        let Some(&of) = args.first() else { return Ok(Vals::new()) };
        let place = match (which, args.get(1)) {
            (Intrinsic::AtCentroid, _) | (_, None) => At::Centroid,
            (_, Some(&by)) => {
                let by = [self.value(by)?];
                let (x, y) = (pick(&by, 0, 0), pick(&by, 0, 1));
                if which == Intrinsic::AtSample {
                    At::Sample(x)
                } else {
                    // Four bits of each count, one the sign.
                    let (first, width) = (self.c.i32(0), self.c.i32(4));
                    At::Offset(self.c.tri(Tri::Bits, x, first, width), self.c.tri(Tri::Bits, y, first, width))
                }
            }
        };
        let mut all = self.value(of)?;
        for v in &mut all {
            let t = self.c.ty(*v);
            let mut most = usize::MAX;
            let mut from = range::made(&self.c, *v, &mut most);
            if let Some(&Op::Convert(Conv::Bits, _, inner)) = from {
                from = range::made(&self.c, inner, &mut most);
            }
            let Some(&Op::Input { slot, component }) = from else {
                return self.fails(at, 3674, format_args!("attribute evaluation can only be done on values taken directly from inputs"));
            };
            let got = self.c.one(Op::InputAt { slot, component, at: place });
            *v = self.c.bits(t, got);
        }
        Ok(all)
    }

    /// Minimum and maximum: whether they are taken of unsigned numbers.
    pub(super) fn atomic_op(which: Intrinsic, unsigned: bool) -> AtomicOp {
        use Intrinsic::*;
        match (which, unsigned) {
            (InterlockedAnd, _) => AtomicOp::And,
            (InterlockedOr, _) => AtomicOp::Or,
            (InterlockedXor, _) => AtomicOp::Xor,
            (InterlockedMin, false) => AtomicOp::Min,
            (InterlockedMin, true) => AtomicOp::MinU,
            (InterlockedMax, false) => AtomicOp::Max,
            (InterlockedMax, true) => AtomicOp::MaxU,
            (InterlockedExchange, _) => AtomicOp::Swap,
            (InterlockedCompareExchange | InterlockedCompareStore, _) => AtomicOp::CompareSwap,
            _ => AtomicOp::Add,
        }
    }

    /// The numbers that stand behind the target: the new one, what it is
    /// compared with, and where the old one goes.
    pub(super) fn atomic_values<'a>(&mut self, which: Intrinsic, rest: &'a [E]) -> Got<(Value, Option<Value>, Option<&'a E>)> {
        let compares = matches!(which, Intrinsic::InterlockedCompareExchange | Intrinsic::InterlockedCompareStore);
        let mut words = [Value(0); 2];
        for (word, &e) in words.iter_mut().zip(rest).take(1 + usize::from(compares)) {
            let v = self.value(e)?;
            // An exchange takes a float's bits as they are.
            *word = self.c.bits(Type::I32, pick(&[v], 0, 0));
        }
        let [first, second] = words;
        Ok(if compares { (second, Some(first), rest.get(2)) } else { (first, None, rest.get(1)) })
    }

    /// The word that was there before, to an `out` argument, if it is there.
    pub(super) fn give_word(&mut self, to: Option<&E>, word: Value) -> Got<()> {
        let Some(&e) = to else { return Ok(()) };
        let v = self.c.bits(form(self.scalar(e)), word);
        self.give(to, &[v])
    }

    fn interlocked(&mut self, at: Span, which: Intrinsic, args: &[E]) -> Got<Vals> {
        let (Some(&target), Some(rest)) = (args.first(), args.get(1..)) else { return Ok(Vals::new()) };
        let (value, compare, original) = self.atomic_values(which, rest)?;
        let mut unsigned = self.scalar(target).is_unsigned();
        if matches!(which, Intrinsic::InterlockedMin | Intrinsic::InterlockedMax) && rest.first().is_some_and(|&e| self.scalar(e).is_unsigned() != unsigned) {
            self.report.warning(at, 3203, format_args!("signed/unsigned mismatch between destination and value, unsigned assumed"))?;
            unsigned = true;
        }
        let old = self.atomic(at, target, Self::atomic_op(which, unsigned), value, compare)?;
        self.give_word(original, old)?;
        Ok(Vals::new())
    }
}
