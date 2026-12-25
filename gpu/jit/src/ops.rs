//! Arithmetic, and what else looks at registers alone. What each operation
//! gives is `opos_shader::arith`'s to say. 64 bits are in `wide.rs`.

use crate::asm::*;
use crate::code::*;
use crate::flow::{Flow, KILLED, Kind};
use crate::plan::{Ent, pure, wide};
use core::mem::offset_of;
use opos_shader::run::Call;
use opos_shader::*;

pub const SIGN: u32 = 1 << 31;
pub const ONES: u32 = u32::MAX;
const ONE: u32 = 0x3f80_0000;
const BELOW_ONE: u32 = 0x3f7f_ffff;
const LOW_WORDS: u8 = 0x88; // vshufps: the even words of both
pub const IN_ORDER: u8 = 0xd8; // vpermq: after that, or a pack

/// Both halves of a value: the same ent twice if it has 32 bits.
pub type Halves = [Ent; 2];

impl Flow<'_> {
    pub fn halves(&self, v: Value) -> Halves {
        let e = self.c.ent(v);
        [e, e + u32::from(wide(self.of(v)))]
    }

    pub fn of(&self, v: Value) -> Type {
        self.c.s.values[v.0 as usize]
    }

    pub fn step(&mut self, i: &Inst) {
        let d = i.first;
        if pure(&i.op) && (i.first.0..i.first.0 + u32::from(i.count)).all(|v| self.halves(Value(v)).iter().all(|&e| !self.c.lives(e))) {
            return;
        }
        let c = &mut self.c;
        match &i.op {
            Op::Const(t, v) => match t {
                Type::Bool => c.home(c.ent(d), Home::Word(if *v == 0 { 0 } else { ONES })),
                _ if wide(*t) => self.halves(d).into_iter().for_each(|e| self.c.home(e, Home::Pair(*v))),
                _ => c.home(c.ent(d), Home::Word(*v as u32)),
            },
            Op::RootWord(n) => c.home(c.ent(d), Home::Spread(at(ROOT, 4 * *n as i32))),
            Op::Input { slot, component } => c.home(c.ent(d), Home::At(at(INPUTS, 32 * (slot * 4 + component) as i32))),
            Op::System(v) => self.system(*v, d),
            Op::Get(v) => {
                let (from, to) = (c.plan.vars[v.0 as usize], self.halves(d));
                for h in 0..=u32::from(wide(self.of(d))) {
                    if to[0] != from {
                        let y = self.c.copy(from + h, &[]);
                        self.c.name(to[0] + h, y);
                    }
                }
            }
            Op::Set(v, a) => self.set(*v, *a),
            Op::Output { slot, component, value } => {
                let to = at(OUTPUTS, 32 * (slot * 4 + component) as i32);
                let mask = self.running();
                let v = self.c.y(self.c.ent(*value));
                if self.all_here() {
                    self.c.a.mr(VMOVUPS_OUT, to, v);
                } else {
                    let (m, t) = (self.c.y(mask), self.c.temp());
                    self.c.a.rm(VMOVUPS, t, to);
                    self.c.a.blend(VBLENDVPS, t, t, v, m);
                    self.c.a.mr(VMOVUPS_OUT, to, t);
                }
            }
            Op::Discard(on) => {
                let mask = self.running();
                let (on, m) = (self.c.y(self.c.ent(*on)), self.c.m(mask));
                let (t, a) = (self.c.temp(), &mut self.c.a);
                a.rvm(VANDPS, t, on, m);
                a.rvm(VANDPS, t, t, at(RSP, WRITES));
                a.bits(RAX, t);
                a.alu_out(Alu::Or, D, at(CALL, KILLED), RAX);
                a.rvm(VANDNPS, t, t, at(RSP, WRITES));
                a.mr(VMOVAPS_OUT, at(RSP, WRITES), t);
            }
            Op::Slope { y, fine, value } => self.slope(*y, *fine, *value, d),
            Op::Select(on, a, b) => self.select(*on, *a, *b, d),
            Op::Unary(op, a) => match self.of(*a) {
                Type::F32 => self.unary_float(*op, *a, d),
                Type::I32 => self.unary_int(*op, *a, d),
                Type::Bool => self.with(VXORPS, self.c.ent(d), self.c.ent(*a), ONES),
                t => self.unary_wide(*op, t, *a, d),
            },
            Op::Binary(op, a, b) => match self.of(*a) {
                Type::F32 => self.binary_float(*op, *a, *b, d),
                Type::I32 => self.binary_int(*op, *a, *b, d),
                Type::Bool => {
                    let x = match op {
                        Bin::And => VANDPS,
                        Bin::Or => VORPS,
                        _ => VXORPS,
                    };
                    self.both(x, d, *a, *b);
                }
                Type::F64 => self.binary_double(*op, *a, *b, d),
                Type::I64 => self.binary_long(*op, *a, *b, d),
            },
            Op::Ternary(op, a, b, c) => self.ternary(*op, [*a, *b, *c], d),
            Op::Compare(op, a, b) => self.compare(*op, *a, *b, d),
            Op::Convert(op, _, a) => self.convert(*op, *a, d),
            Op::Load { from, at } => self.load(i, from, *at),
            Op::Store { to, at, values, count } => self.store(to, *at, &values[..usize::from(*count)]),
            Op::Atomic { op, on, at, value, compare } => self.atomic(*op, on, *at, *value, *compare, d),
            Op::Counter { view, add } => self.counter(view, *add, d),
            Op::Barrier { group, memory } => self.barrier(*group, *memory),
            Op::Ballot(on) => self.ballot(*on, d),
            Op::ReadLane { value, lane } => self.read_lane(*value, *lane, d),
            Op::InputOf { vertex, slot, component } => {
                let from = (offset_of!(Call, vertices), self.c.s.inputs.len(), reach(&self.c.s.shape)[0]);
                self.corner(from, *vertex, slot * 4 + component, d);
            }
            Op::PointOf { point, slot, component } => {
                let (Shape::Patch { points, .. } | Shape::Domain { points, .. }) = &self.c.s.shape else { unreachable!("check() refuses it") };
                let from = (offset_of!(Call, points), points.len(), reach(&self.c.s.shape)[1]);
                self.corner(from, *point, slot * 4 + component, d);
            }
            Op::InputAt { slot, component, at } => self.input_at(i, *slot, *component, *at),
            Op::Samples { view } => self.samples(i, view.as_ref()),
            Op::Emit(n) => self.emit(*n, false),
            Op::Cut(n) => self.emit(*n, true),
            _ => self.texture(i),
        }
    }

    fn system(&mut self, v: SysValue, d: Value) {
        let (e, from) = (self.c.ent(d), at(SYSTEM, 32 * v as i32));
        match v {
            SysValue::LaneAlive => {
                let y = self.c.fresh(e);
                self.c.a.rm(VMOVAPS, y, at(RSP, WRITES));
            }
            SysValue::LaneIndex => {
                let numbers = self.c.a.data(core::array::from_fn(|i| i as u32));
                self.c.home(e, Home::At(numbers));
            }
            SysValue::LaneCount => self.c.home(e, Home::Word(run::LANES as u32)),
            _ if self.of(d) == Type::Bool => {
                let (y, zero) = (self.c.fresh(e), self.c.temp());
                self.c.word(zero, 0);
                self.c.a.rvm(VPCMPEQD, y, zero, from);
                self.invert(y);
            }
            _ => self.c.home(e, Home::At(from)),
        }
    }

    // ---------------------------------------------- what they have in common ----

    /// `d = a op b`; `b` is a word for all lanes.
    fn with(&mut self, x: Vex, d: Ent, a: Ent, b: u32) {
        let (p, q) = (self.c.y(a), self.c.a.all(b));
        self.c.done(a);
        let y = self.c.fresh(d);
        self.c.a.rvm(x, y, p, q);
    }

    /// `d = a op b` where the sides may change places.
    pub fn both(&mut self, x: Vex, d: Value, a: Value, b: Value) {
        for (d, (a, b)) in self.triples(d, a, b) {
            let (a, b) = if self.c.outside(a) && !self.c.outside(b) { (b, a) } else { (a, b) };
            self.apply(x, d, a, b);
        }
    }

    /// `d = a op b`, in this order.
    pub fn ordered(&mut self, x: Vex, d: Value, a: Value, b: Value) {
        for (d, (a, b)) in self.triples(d, a, b) {
            self.apply(x, d, a, b);
        }
    }

    pub fn triples(&self, d: Value, a: Value, b: Value) -> impl Iterator<Item = (Ent, (Ent, Ent))> + use<> {
        let (d, a, b) = (self.halves(d), self.halves(a), self.halves(b));
        // A mask of two halves is not one of these.
        let n = if a[0] == a[1] && b[0] == b[1] && d[0] == d[1] { 1 } else { 2 };
        (0..n).map(move |h| (d[h], (a[h], b[h])))
    }

    fn apply(&mut self, x: Vex, d: Ent, a: Ent, b: Ent) {
        let (p, q) = (self.c.y(a), self.c.m(b));
        self.c.done(a);
        self.c.done(b);
        let y = self.c.fresh(d);
        self.c.a.rvm(x, y, p, q);
    }

    pub fn one(&mut self, x: Vex, d: Value, a: Value) {
        let (d, a) = (self.c.ent(d), self.c.ent(a));
        let p = self.c.m(a);
        self.c.done(a);
        let y = self.c.fresh(d);
        self.c.a.rm(x, y, p);
    }

    pub fn invert(&mut self, y: Y) {
        let m = self.c.a.all(ONES);
        self.c.a.rvm(VXORPS, y, y, m);
    }

    /// A temporary with this word in all lanes.
    pub fn filled(&mut self, x: u32) -> Y {
        let t = self.c.temp();
        self.c.word(t, x);
        t
    }

    /// `x` of 128 bits, for the lower and the upper four lanes of a value.
    pub fn spread(&mut self, x: Vex, a: Ent) -> [Y; 2] {
        let from = self.c.m(a);
        let (low, high) = (self.c.temp(), self.c.temp());
        self.spread_to(x, from, low, high);
        [low, high]
    }

    pub fn spread_to(&mut self, x: Vex, from: Rm, low: Y, high: Y) {
        match from {
            Rm::Mem(m) => self.c.a.rm(x, high, m.plus(16)),
            Rm::Reg(r) => {
                self.c.a.mri(VEXTRACTF128, high, Y(r), 1);
                self.c.a.rm(x, high, high);
            }
        }
        self.c.a.rm(x, low, from);
    }

    /// The low words of two halves, in the lanes' order.
    pub fn pack(&mut self, d: Y, low: Y, high: impl Into<Rm>) {
        self.c.a.rvmi(VSHUFPS, d, low, high, LOW_WORDS);
        self.c.a.rmi(VPERMQ, d, d, IN_ORDER);
    }

    fn set(&mut self, v: Var, a: Value) {
        let x = self.c.plan.vars[v.0 as usize];
        let t = self.c.s.vars[v.0 as usize];
        let from = self.c.ent(a);
        let halves = 0..=u32::from(wide(t));
        if x == from || halves.clone().all(|h| !self.c.lives(x + h)) {
            return;
        }
        // Lanes that are not here must keep theirs, if they will look at it.
        let scope = self.scopes.last().expect("a block is being written");
        let keep = match scope.kind {
            Kind::Whole => false,
            Kind::Turn { alone, end } => !alone || halves.clone().any(|h| self.c.plan.last(x + h) > end),
            Kind::Then => true,
        };
        let mask = scope.mask;
        let masks = if keep && wide(t) { Some(self.spread(VPMOVSXDQ, mask)) } else { None };
        for h in halves {
            if !keep {
                let y = self.c.copy(from + h, &[]);
                self.c.name(x + h, y);
                continue;
            }
            let (old, new) = (self.c.y(x + h), self.c.m(from + h));
            let m = masks.map_or_else(|| self.c.y(mask), |m| m[h as usize]);
            let y = self.c.fresh(x + h);
            self.c.a.blend(VBLENDVPS, y, old, new, m);
        }
    }

    fn slope(&mut self, y: bool, fine: bool, value: Value, d: Value) {
        self.c.flush(true);
        let v = self.c.ent(value);
        let from = self.c.m(v);
        let (first, other) = (self.c.temp(), self.c.temp());
        // The lanes of a quad that each lane looks at.
        let (a, b) = match (y, fine) {
            (false, false) => (0x00, 0x55),
            (true, false) => (0x00, 0xaa),
            (false, true) => (0xa0, 0xf5),
            (true, true) => (0x44, 0xee),
        };
        self.c.a.rmi(VPERMILPS, first, from, a);
        self.c.a.rmi(VPERMILPS, other, from, b);
        let y = self.c.fresh(self.c.ent(d));
        self.c.a.rvm(VSUBPS, y, other, first);
    }

    fn select(&mut self, on: Value, a: Value, b: Value, d: Value) {
        let t = self.of(a);
        let on = self.c.ent(on);
        let zero = |f: &Self, v| f.c.facts(v).constant == Some(0);
        if wide(t) {
            let masks = self.spread(VPMOVSXDQ, on);
            for (h, (d, (a, b))) in self.triples(d, a, b).enumerate() {
                let (p, q) = (self.c.y(b), self.c.m(a));
                let y = self.c.fresh(d);
                self.c.a.blend(VBLENDVPS, y, p, q, masks[h]);
            }
        } else if zero(self, b) {
            self.apply(VANDPS, self.c.ent(d), on, self.c.ent(a));
        } else if zero(self, a) {
            self.apply(VANDNPS, self.c.ent(d), on, self.c.ent(b));
        } else {
            let (a, b) = (self.c.ent(a), self.c.ent(b));
            let (p, q, m) = (self.c.y(b), self.c.m(a), self.c.y(on));
            [a, b, on].into_iter().for_each(|e| self.c.done(e));
            let y = self.c.fresh(self.c.ent(d));
            self.c.a.blend(VBLENDVPS, y, p, q, m);
        }
    }

    // ----------------------------------------------------- 32-bit floats ----

    fn unary_float(&mut self, op: Un, a: Value, d: Value) {
        self.c.flush(true);
        let (e, to, clean) = (self.c.ent(a), self.c.ent(d), self.c.facts(a).clean);
        let round = |f: &mut Self, how: u8| {
            let p = f.c.m(e);
            f.c.done(e);
            let y = f.c.fresh(to);
            f.c.a.rmi(VROUNDPS, y, p, 8 | how);
        };
        match op {
            Un::Neg if clean => self.with(VXORPS, to, e, SIGN),
            // A denormal becomes a zero on the way.
            Un::Neg => self.with(VMULPS, to, e, ONE | SIGN),
            Un::Abs => {
                self.with(VANDPS, to, e, !SIGN);
                if !clean {
                    self.flushed(d);
                }
            }
            Un::Sqrt => self.one(VSQRTPS, d, a),
            Un::Rcp | Un::Rsqrt => {
                let p = self.c.m(e);
                let (one, y) = (self.filled(ONE), self.c.fresh(to));
                if op == Un::Rcp {
                    self.c.a.rvm(VDIVPS, y, one, p);
                } else {
                    self.c.a.rm(VSQRTPS, y, p);
                    self.c.a.rvm(VDIVPS, y, one, y);
                }
            }
            Un::Fract => {
                let p = self.c.y(e);
                let (below, y) = (self.filled(BELOW_ONE), self.c.fresh(to));
                self.c.a.rmi(VROUNDPS, y, p, 8 | DOWN);
                self.c.a.rvm(VSUBPS, y, p, y);
                self.c.a.rvm(VMINPS, y, below, y);
            }
            Un::Floor => round(self, DOWN),
            Un::Ceil => round(self, UP),
            Un::Trunc => round(self, TO_ZERO),
            Un::RoundEven => round(self, NEAREST),
            Un::Saturate => {
                // A NaN becomes the second side, 0.
                self.with(VMAXPS, to, e, 0);
                let (y, one) = (self.c.fresh(to), self.c.a.all(ONE));
                self.c.a.rvm(VMINPS, y, y, one);
            }
            _ => self.function(op, e, to),
        }
    }

    /// Its denormals become zeros.
    fn flushed(&mut self, d: Value) {
        let (y, one) = (self.c.fresh(self.c.ent(d)), self.c.a.all(ONE));
        self.c.a.rvm(VMULPS, y, y, one);
    }

    fn binary_float(&mut self, op: Bin, a: Value, b: Value, d: Value) {
        self.c.flush(true);
        match op {
            Bin::Add => self.both(VADDPS, d, a, b),
            Bin::Sub => self.ordered(VSUBPS, d, a, b),
            Bin::Mul => self.both(VMULPS, d, a, b),
            Bin::Div => self.ordered(VDIVPS, d, a, b),
            Bin::Min | Bin::Max => {
                self.least(if op == Bin::Min { VMINPS } else { VMAXPS }, VCMPPS, VBLENDVPS, a, b, d);
                // They compare denormals as zeros, but give their bits.
                if !(self.c.facts(a).clean && self.c.facts(b).clean) {
                    self.flushed(d);
                }
            }
            _ => {
                // Zero wherever a side is zero.
                let (x, y) = (self.c.y(self.c.ent(a)), self.c.y(self.c.ent(b)));
                let (zero, m) = (self.filled(0), self.c.temp());
                let to = self.c.fresh(self.c.ent(d));
                let s = &mut self.c.a;
                s.rvmi(VCMPPS, m, x, zero, NE);
                s.rvmi(VCMPPS, zero, y, zero, NE);
                s.rvm(VANDPS, m, m, zero);
                s.rvm(VMULPS, to, x, y);
                s.rvm(VANDPS, to, to, m);
            }
        }
    }

    /// Min and Max: the number if one side is none, the first of equals. The
    /// processor gives its second side in both cases.
    pub fn least(&mut self, x: Vex, compare: Vex, blend: Vex, a: Value, b: Value, d: Value) {
        let (f, g) = (self.c.facts(a), self.c.facts(b));
        if f.number {
            return self.ordered(x, d, b, a);
        }
        // No zero of this side can equal one of the other.
        if g.number && g.constant.is_some_and(|c| c << 1 & if wide(self.of(b)) { u64::MAX } else { ONES.into() } != 0) && g.clean {
            return self.ordered(x, d, a, b);
        }
        for (d, (a, b)) in self.triples(d, a, b) {
            let (p, q) = (self.c.y(a), self.c.y(b));
            let (m, y) = (self.c.temp(), self.c.fresh(d));
            self.c.a.rvmi(compare, m, p, p, UNORDERED);
            self.c.a.rvm(x, y, q, p);
            self.c.a.blend(blend, y, y, q, m);
        }
    }

    fn ternary(&mut self, op: Tri, [a, b, c]: [Value; 3], d: Value) {
        let t = self.of(a);
        match (op, t) {
            (Tri::Fma, _) => {
                self.c.flush(t == Type::F32);
                let (x, y) = if t == Type::F32 { (VFMADD213PS, VFMADD231PS) } else { (VFMADD213PD, VFMADD231PD) };
                let c = self.halves(c);
                for (h, (d, (a, b))) in self.triples(d, a, b).enumerate() {
                    self.fused(x, y, d, a, b, c[h]);
                }
            }
            (Tri::Mad, Type::F32 | Type::I32 | Type::F64) => {
                self.c.flush(t == Type::F32);
                let (times, plus) = match t {
                    Type::F32 => (VMULPS, VADDPS),
                    Type::I32 => (VPMULLD, VPADDD),
                    _ => (VMULPD, VADDPD),
                };
                let c = self.halves(c);
                for (h, (d, (a, b))) in self.triples(d, a, b).enumerate() {
                    let (a, b) = if self.c.outside(a) && !self.c.outside(b) { (b, a) } else { (a, b) };
                    let (p, q, r) = (self.c.y(a), self.c.m(b), self.c.m(c[h]));
                    let t = self.c.temp();
                    self.c.a.rvm(times, t, p, q);
                    self.c.a.rvm(plus, t, t, r);
                    self.c.name(d, t);
                }
            }
            (Tri::Mad, _) => {
                let c = self.halves(c);
                for (h, (d, (a, b))) in self.triples(d, a, b).enumerate() {
                    let t = self.long_product(a, b);
                    let r = self.c.m(c[h]);
                    self.c.a.rvm(VPADDQ, t, t, r);
                    self.c.name(d, t);
                }
            }
            (Tri::Bits | Tri::BitsU, _) => self.field(op == Tri::Bits, a, b, c, d),
        }
    }

    /// `d = a * b + c`, rounded once.
    fn fused(&mut self, x213: Vex, x231: Vex, d: Ent, a: Ent, b: Ent, c: Ent) {
        let (a, b) = if self.c.outside(a) && !self.c.outside(b) { (b, a) } else { (a, b) };
        let p = self.c.y(a);
        let y = if self.c.take(a).is_some() && self.c.take(c).is_none() && a != b && a != c {
            let (q, r) = (self.c.y(b), self.c.m(c));
            let t = self.c.copy(a, &[]);
            self.c.a.rvm(x213, t, q, r);
            t
        } else {
            let q = self.c.m(b);
            let t = self.c.copy(c, &[a, b]);
            self.c.a.rvm(x231, t, p, q);
            t
        };
        self.c.name(d, y);
    }

    // --------------------------------------------------- 32-bit integers ----

    fn unary_int(&mut self, op: Un, a: Value, d: Value) {
        let (e, to) = (self.c.ent(a), self.c.ent(d));
        match op {
            Un::Not => return self.with(VXORPS, to, e, ONES),
            Un::Abs => return self.one(VPABSD, d, a),
            Un::Neg => {
                let p = self.c.m(e);
                let (zero, y) = (self.filled(0), self.c.fresh(to));
                self.c.a.rvm(VPSUBD, y, zero, p);
                return;
            }
            Un::ReverseBits => return self.reverse(e, to),
            _ => {}
        }
        let t = self.c.copy(e, &[]);
        if op == Un::CountBits {
            self.count(t);
            return self.c.name(to, t);
        }
        let u = self.c.temp();
        if op == Un::FirstHighSigned {
            self.c.a.shift(VPSRAD, u, t, 31);
            self.c.a.rvm(VPXOR, t, t, u);
        }
        let none = self.filled(0);
        self.c.a.rvm(VPCMPEQD, none, t, none);
        let ones = self.filled(ONES);
        if op == Un::FirstLow {
            // What is below the lowest bit: x & -x, less one, which is !x & (x - 1).
            self.c.a.rvm(VPADDD, u, t, ones);
            self.c.a.rvm(VANDNPS, t, t, u);
            self.c.drop_temp(u);
            self.c.drop_temp(ones);
            self.count(t);
        } else {
            for n in [1, 2, 4, 8, 16] {
                self.c.a.shift(VPSRLD, u, t, n);
                self.c.a.rvm(VPOR, t, t, u);
            }
            self.c.a.rvm(VPXOR, t, t, ones);
            self.c.drop_temp(u);
            self.c.drop_temp(ones);
            self.count(t);
        }
        self.c.a.rvm(VPOR, t, t, none);
        self.c.name(to, t);
    }

    /// Sixteen bytes, for each half of a register.
    fn table(&mut self, f: impl Fn(u8) -> u8) -> Y {
        let word = |i: usize| u32::from_le_bytes(core::array::from_fn(|k| f(((i & 3) * 4 + k) as u8)));
        let m = self.c.a.data(core::array::from_fn(word));
        let t = self.c.temp();
        self.c.a.rm(VMOVUPS, t, m);
        t
    }

    /// Two tables, by the low and the high four bits of each byte, added.
    fn nibbles(&mut self, t: Y, low: impl Fn(u8) -> u8, high: impl Fn(u8) -> u8) {
        let (low, high, u) = (self.table(low), self.table(high), self.c.temp());
        let s = &mut self.c.a;
        let four = s.all(0x0f0f_0f0f);
        s.shift(VPSRLD, u, t, 4);
        s.rvm(VPAND, t, t, four);
        s.rvm(VPAND, u, u, four);
        s.rvm(VPSHUFB, t, low, t);
        s.rvm(VPSHUFB, u, high, u);
        s.rvm(VPADDB, t, t, u);
        [low, high, u].into_iter().for_each(|y| self.c.drop_temp(y));
    }

    /// The number of bits set in each lane.
    fn count(&mut self, t: Y) {
        self.nibbles(t, |i| i.count_ones() as u8, |i| i.count_ones() as u8);
        let (bytes, words) = (self.c.a.all(0x0101_0101), self.c.a.all(0x0001_0001));
        self.c.a.rvm(VPMADDUBSW, t, t, bytes);
        self.c.a.rvm(VPMADDWD, t, t, words);
    }

    fn reverse(&mut self, e: Ent, d: Ent) {
        let t = self.c.copy(e, &[]);
        self.nibbles(t, u8::reverse_bits, |i| i.reverse_bits() >> 4);
        let bytes = self.c.a.data(core::array::from_fn(|i| 0x0001_0203 + 0x0404_0404 * (i as u32 & 3)));
        self.c.a.rvm(VPSHUFB, t, t, bytes);
        self.c.name(d, t);
    }

    fn binary_int(&mut self, op: Bin, a: Value, b: Value, d: Value) {
        match op {
            Bin::Add => self.both(VPADDD, d, a, b),
            Bin::Sub => self.ordered(VPSUBD, d, a, b),
            Bin::Mul => self.both(VPMULLD, d, a, b),
            Bin::And => self.both(VPAND, d, a, b),
            Bin::Or => self.both(VPOR, d, a, b),
            Bin::Xor => self.both(VPXOR, d, a, b),
            Bin::Min => self.both(VPMINSD, d, a, b),
            Bin::Max => self.both(VPMAXSD, d, a, b),
            Bin::MinU => self.both(VPMINUD, d, a, b),
            Bin::MaxU => self.both(VPMAXUD, d, a, b),
            Bin::Shl | Bin::Shr | Bin::ShrU => {
                let (by, each) = match op {
                    Bin::Shl => (VPSLLD, VPSLLVD),
                    Bin::Shr => (VPSRAD, VPSRAVD),
                    _ => (VPSRLD, VPSRLVD),
                };
                let (e, to) = (self.c.ent(a), self.c.ent(d));
                let p = self.c.y(e);
                if let Some(n) = self.c.facts(b).constant {
                    self.c.done(e);
                    let y = self.c.fresh(to);
                    self.c.a.shift(by, y, p, n as u8 & 31);
                } else {
                    let (q, t) = (self.c.y(self.c.ent(b)), self.c.temp());
                    let most = self.c.a.all(31);
                    self.c.a.rvm(VPAND, t, q, most);
                    self.c.a.rvm(each, t, p, t);
                    self.c.name(to, t);
                }
            }
            Bin::MulHigh | Bin::MulHighU => {
                let x = if op == Bin::MulHigh { VPMULDQ } else { VPMULUDQ };
                let (p, q) = (self.c.y(self.c.ent(a)), self.c.y(self.c.ent(b)));
                let (even, odd, t) = (self.c.temp(), self.c.temp(), self.c.temp());
                let s = &mut self.c.a;
                s.rvm(x, even, p, q);
                s.shift(VPSRLQ, odd, p, 32);
                s.shift(VPSRLQ, t, q, 32);
                s.rvm(x, odd, odd, t);
                s.shift(VPSRLQ, even, even, 32);
                s.rvmi(VPBLENDD, odd, even, odd, 0xaa);
                self.c.name(self.c.ent(d), odd);
            }
            _ => self.divide(matches!(op, Bin::Div | Bin::Rem), matches!(op, Bin::Rem | Bin::RemU), a, b, d),
        }
    }

    /// 32-bit integers as doubles, four and four.
    pub fn doubles(&mut self, signed: bool, a: Ent) -> [Y; 2] {
        if signed {
            return self.spread(VCVTDQ2PD, a);
        }
        let p = self.c.y(a);
        let (low, high) = (self.c.temp(), self.c.temp());
        let sign = self.c.a.all(SIGN);
        self.c.a.rvm(VPXOR, low, p, sign);
        self.spread_to(VCVTDQ2PD, low.into(), low, high);
        let back = self.c.pair(2_147_483_648f64.to_bits());
        for y in [low, high] {
            self.c.a.rvm(VADDPD, y, y, back);
        }
        [low, high]
    }

    /// Through doubles: a quotient of 32-bit numbers never rounds up to a whole
    /// number it does not reach. Division by zero gives all ones.
    fn divide(&mut self, signed: bool, rest: bool, a: Value, b: Value, d: Value) {
        let (a, b) = (self.c.ent(a), self.c.ent(b));
        let (n, by) = (self.doubles(signed, a), self.doubles(signed, b));
        // The low word of 2^52 + 2^51 + n is n, below zero too.
        let whole = self.c.pair(0x4338 << 48);
        for h in 0..2 {
            self.c.a.rvm(VDIVPD, n[h], n[h], by[h]);
            self.c.a.rmi(VROUNDPD, n[h], n[h], 8 | TO_ZERO);
            self.c.a.rvm(VADDPD, n[h], n[h], whole);
            self.c.drop_temp(by[h]);
        }
        let t = n[0];
        self.pack(t, n[0], n[1]);
        self.c.drop_temp(n[1]);
        let q = self.c.y(b);
        if rest {
            let p = self.c.y(a);
            self.c.a.rvm(VPMULLD, t, t, q);
            self.c.a.rvm(VPSUBD, t, p, t);
        }
        let zero = self.filled(0);
        self.c.a.rvm(VPCMPEQD, zero, q, zero);
        self.c.a.rvm(VPOR, t, t, zero);
        self.c.name(self.c.ent(d), t);
    }

    /// `width` bits of `a` from bit `at` on.
    fn field(&mut self, signed: bool, a: Value, from: Value, width: Value, d: Value) {
        let (e, to) = (self.c.ent(a), self.c.ent(d));
        let (by, each) = if signed { (VPSRAD, VPSRAVD) } else { (VPSRLD, VPSRLVD) };
        if let (Some(f), Some(w)) = (self.c.facts(from).constant, self.c.facts(width).constant) {
            let (f, w) = (f as u8 & 31, w as u8 & 31);
            let up = 32u8.saturating_sub(f + w);
            if w == 0 {
                let y = self.c.fresh(to);
                return self.c.word(y, 0);
            }
            let mut p = self.c.y(e);
            self.c.done(e);
            let y = self.c.fresh(to);
            if up > 0 {
                self.c.a.shift(VPSLLD, y, p, up);
                p = y;
            }
            return self.c.a.shift(by, y, p, up + f);
        }
        let (p, f, w) = (self.c.y(e), self.c.y(self.c.ent(from)), self.c.y(self.c.ent(width)));
        let (f1, w1, up, t) = (self.c.temp(), self.c.temp(), self.c.temp(), self.c.temp());
        let s = &mut self.c.a;
        let (most, all) = (s.all(31), s.all(32));
        s.rvm(VPAND, f1, f, most);
        s.rvm(VPAND, w1, w, most);
        s.rm(VMOVUPS, up, all);
        s.rvm(VPSUBD, up, up, f1);
        s.rvm(VPSUBD, up, up, w1);
        s.rvm(VPXOR, t, t, t);
        s.rvm(VPMAXSD, up, up, t);
        s.rvm(VPCMPEQD, w1, w1, t); // no bits at all
        s.rvm(VPSLLVD, t, p, up);
        s.rvm(VPADDD, up, up, f1);
        s.rvm(each, t, t, up);
        s.rvm(VANDNPS, t, w1, t);
        self.c.name(to, t);
    }

    fn compare(&mut self, op: Cmp, a: Value, b: Value, d: Value) {
        let t = self.of(a);
        let how = match op {
            Cmp::Eq => EQ,
            Cmp::Ne => NE,
            Cmp::Lt | Cmp::LtU => LT,
            Cmp::Le | Cmp::LeU => LE,
        };
        let to = self.c.ent(d);
        match t {
            Type::F32 => {
                self.c.flush(true);
                let (a, b) = (self.c.ent(a), self.c.ent(b));
                let (p, q) = (self.c.y(a), self.c.m(b));
                self.c.done(a);
                self.c.done(b);
                let y = self.c.fresh(to);
                self.c.a.rvmi(VCMPPS, y, p, q, how);
            }
            Type::I32 | Type::Bool => {
                // The negation of Lt is Le the other way round.
                let not = match op {
                    Cmp::Eq | Cmp::Ne => {
                        self.both(VPCMPEQD, d, a, b);
                        op == Cmp::Ne
                    }
                    Cmp::Lt => {
                        self.ordered(VPCMPGTD, d, b, a);
                        false
                    }
                    Cmp::Le => {
                        self.ordered(VPCMPGTD, d, a, b);
                        true
                    }
                    Cmp::LtU | Cmp::LeU => {
                        let (a, b) = if op == Cmp::LeU { (a, b) } else { (b, a) };
                        let (p, q) = (self.c.y(self.c.ent(a)), self.c.m(self.c.ent(b)));
                        let t = self.c.temp();
                        self.c.a.rvm(VPMINUD, t, p, q);
                        self.c.a.rvm(VPCMPEQD, t, t, p);
                        self.c.name(to, t);
                        op == Cmp::LtU
                    }
                };
                if not {
                    let y = self.c.fresh(to);
                    self.invert(y);
                }
            }
            _ => {
                let (a, b) = (self.halves(a), self.halves(b));
                let m = [self.c.temp(), self.c.temp()];
                for h in 0..2 {
                    let (p, q) = (self.c.y(a[h]), self.c.y(b[h]));
                    match op {
                        _ if t == Type::F64 => {
                            self.c.flush(false);
                            self.c.a.rvmi(VCMPPD, m[h], p, q, how);
                        }
                        Cmp::Eq | Cmp::Ne => self.c.a.rvm(VPCMPEQQ, m[h], p, q),
                        Cmp::Lt | Cmp::LtU => self.above(m[h], q, p, op == Cmp::LtU),
                        Cmp::Le | Cmp::LeU => self.above(m[h], p, q, op == Cmp::LeU),
                    }
                    self.c.unpin(&[p, q]);
                }
                self.pack(m[0], m[0], m[1]);
                if t == Type::I64 && matches!(op, Cmp::Ne | Cmp::Le | Cmp::LeU) {
                    self.invert(m[0]);
                }
                self.c.name(to, m[0]);
            }
        }
    }
}

// How vroundps and vcvtps2ph round.
pub const NEAREST: u8 = 0;
pub const DOWN: u8 = 1;
const UP: u8 = 2;
pub const TO_ZERO: u8 = 3;
