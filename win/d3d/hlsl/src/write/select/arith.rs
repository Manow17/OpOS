//! Numbers: arithmetic, comparisons, conversions.

use super::super::ins::{Arg, Base, NONZERO, Reg, SATURATE, Src, To};
use super::{Got, Select, Val, wide};
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{File, Opcode};
use opos_shader::{Bin, Cmp, Conv, Inst, Op, SysValue, Tri, Type, Un, Value};

const ONE: Src = Src { base: Base::Word(0x3f80_0000), negate: false, absolute: false };
/// How far a double is followed to what it was.
const DEPTH: u32 = 8;
/// The halves of a double.
const PAIRS: [[u8; 2]; 2] = [[0, 1], [2, 3]];

impl Select<'_> {
    /// Whether the operation was one of these.
    pub fn arith(&mut self, i: &Inst) -> Got<bool> {
        let to = i.first;
        match i.op {
            Op::Const(t, bits) => {
                let val = match t {
                    Type::Bool => Val::One(Src::word(if bits == 0 { 0 } else { u32::MAX })),
                    t if wide(t) => Val::Two(Src::word(bits as u32), Src::word((bits >> 32) as u32)),
                    _ => Val::One(Src::word(bits as u32)),
                };
                self.put(to, val, &[]);
            }
            Op::Unary(op, x) => self.unary(to, op, x)?,
            Op::Binary(op, x, y) if wide(self.ty(x)) => self.double(to, op, x, y)?,
            Op::Binary(op, x, y) => {
                if let Some(s) = self.thread(to) {
                    self.put_one(to, s);
                    return Ok(true);
                }
                let s = self.binary(op, x, y)?;
                self.put_one(to, s);
            }
            Op::Ternary(op, x, y, z) => match self.thread(to) {
                Some(s) => self.put_one(to, s),
                None => self.ternary(to, op, [x, y, z])?,
            },
            Op::Compare(op, x, y) => self.compare(to, op, x, y)?,
            Op::Select(on, x, y) => self.choose(to, on, x, y)?,
            Op::Convert(op, t, x) => self.convert(to, op, t, x)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    // ---- Doubles ----

    /// Both halves for an instruction that reads doubles.
    pub fn whole(&mut self, a: Src, b: Src) -> Arg {
        let side_by_side = match (a.base, b.base) {
            (Base::Temp(x), Base::Temp(y)) => self.out.pairs.binary_search(&[x, y]).is_ok(),
            (Base::Reg(r, x), Base::Reg(s, y)) => r == s && PAIRS.contains(&[x, y]),
            (Base::Word(_), Base::Word(high)) => {
                let high = if a.absolute { high & !(1 << 31) } else { high };
                let high = Src::word(if a.negate { high ^ 1 << 31 } else { high });
                let low = Src { negate: false, absolute: false, ..a };
                return Arg::Four(vec![low, high, low, high]);
            }
            _ => false,
        };
        if side_by_side {
            return Arg::Four(vec![a, b, a, b]);
        }
        let plain = |s: Src| Src { negate: false, absolute: false, ..s };
        let ([x, y], _) = self.pair();
        self.ins(Opcode::Mov, vec![To::Temps(vec![x, y])], vec![Arg::Each(vec![plain(a), plain(b)])]);
        let [x, y] = [x, y].map(|t| Src { base: Base::Temp(t), ..a });
        Arg::Four(vec![x, y, x, y])
    }

    fn wholes(&mut self, all: &[Value]) -> Got<Vec<Arg>> {
        let mut from = Vec::with_capacity(all.len());
        for &v in all {
            let (a, b) = self.two(v)?;
            from.push(self.whole(a, b));
        }
        Ok(from)
    }

    fn make_double(&mut self, to: Value, op: Opcode, from: Vec<Arg>) {
        let (t, val) = self.pair();
        self.ins(op, vec![To::Temps(t.into())], from);
        self.put(to, val, &[]);
    }

    /// 64 whole bits, without a double's sign.
    fn halves(&mut self, v: Value) -> Got<(Src, Src)> {
        let (a, b) = self.two(v)?;
        if !a.changed() {
            return Ok((a, b));
        }
        match self.copy(a, b) {
            Val::Two(a, b) => Ok((a, b)),
            _ => Err("a value of 64 bits is not there"),
        }
    }

    fn double(&mut self, to: Value, op: Bin, x: Value, y: Value) -> Got<()> {
        if self.ty(x) == Type::F64 {
            let op = match op {
                Bin::Add | Bin::Sub => Opcode::DAdd,
                Bin::Mul => Opcode::DMul,
                Bin::Min => Opcode::DMin,
                Bin::Max => Opcode::DMax,
                Bin::Div => Opcode::DDiv,
                _ => return Err("no such operation on doubles"),
            };
            let (a, b) = self.two(x)?;
            let (mut c, mut d) = self.two(y)?;
            if matches!(self.shader_op(to), Some(Op::Binary(Bin::Sub, ..))) {
                (c.negate, d.negate) = (!c.negate, !d.negate);
            }
            let from = vec![self.whole(a, b), self.whole(c, d)];
            self.make_double(to, op, from);
            return Ok(());
        }
        // 64 bits are only put together and taken apart.
        let (low, high) = self.halves(x)?;
        let by = self.two(y)?.0.known();
        let both = |s: &mut Self, op: Opcode, y: Value| -> Got<Val> {
            let (a, b) = s.halves(y)?;
            Ok(Val::Two(s.bits(op, low, a), s.bits(op, high, b)))
        };
        let val = match (op, by) {
            (Bin::Shl, Some(32)) => Val::Two(Src::word(0), low),
            (Bin::ShrU, Some(32)) => Val::Two(high, Src::word(0)),
            (Bin::And, _) => both(self, Opcode::And, y)?,
            (Bin::Or, _) => both(self, Opcode::Or, y)?,
            (Bin::Xor, _) => both(self, Opcode::Xor, y)?,
            _ => return Err("no such operation on 64 bits"),
        };
        self.put(to, val, &[x, y]);
        if !self.lasts(to) {
            if let Val::Two(a, b) = val {
                let val = self.copy(a, b);
                self.put(to, val, &[]);
            }
        }
        Ok(())
    }

    fn shader_op(&self, v: Value) -> Option<&Op> {
        self.op(v)
    }

    /// Whether what a value was put together from stays until its last use.
    fn lasts(&self, v: Value) -> bool {
        self.times.last[v.0 as usize] < self.until[v.0 as usize]
    }

    /// `v` is read as `val` says, if that lasts; else it moves.
    fn lazy(&mut self, v: Value, val: Val, of: &[Value]) {
        self.put(v, val, of);
        if self.lasts(v) {
            return;
        }
        let val = match val {
            Val::One(s) => Val::One(self.moved(s)),
            Val::Two(a, b) => self.copy(a, b),
            Val::Nowhere => val,
        };
        self.put(v, val, &[]);
    }

    fn bits(&mut self, op: Opcode, x: Src, y: Src) -> Src {
        let nothing = if op == Opcode::And { u32::MAX } else { 0 };
        match (x.known(), y.known()) {
            (Some(0), _) | (_, Some(0)) if op == Opcode::And => Src::word(0),
            (Some(n), _) if n == nothing => y,
            (_, Some(n)) if n == nothing => x,
            _ => self.one(op, &[x, y]),
        }
    }

    // ---- One number ----

    fn unary(&mut self, to: Value, op: Un, x: Value) -> Got<()> {
        use Opcode as O;
        let t = self.ty(x);
        if t == Type::F64 {
            let (mut a, mut b) = self.two(x)?;
            for s in [&mut a, &mut b] {
                match op {
                    Un::Neg => s.negate = !s.negate,
                    Un::Abs => (s.negate, s.absolute) = (false, true),
                    _ => {}
                }
            }
            match op {
                Un::Neg | Un::Abs => self.lazy(to, Val::Two(a, b), &[x]),
                Un::Rcp => {
                    let from = self.wholes(&[x])?;
                    self.make_double(to, O::DRcp, from);
                }
                _ => return Err("no such operation on doubles"),
            }
            return Ok(());
        }
        if t == Type::F32 {
            let mut s = self.signed(x)?;
            let plain = match op {
                Un::Neg => {
                    match s.base {
                        Base::Word(w) => s.base = Base::Word(w ^ 1 << 31),
                        _ => s.negate = !s.negate,
                    }
                    self.lazy(to, Val::One(s), &[x]);
                    return Ok(());
                }
                Un::Abs => {
                    match s.base {
                        Base::Word(w) => s.base = Base::Word(w & !(1 << 31)),
                        _ => (s.negate, s.absolute) = (false, true),
                    }
                    self.lazy(to, Val::One(s), &[x]);
                    return Ok(());
                }
                Un::Sin | Un::Cos => {
                    let s = self.half(O::SinCos, usize::from(op == Un::Cos), x, None, vec![Arg::Each(vec![s])]);
                    self.put_one(to, s);
                    return Ok(());
                }
                Un::Saturate => {
                    let s = self.moved(s);
                    if let Some(i) = self.out.code.last_mut() {
                        i.controls |= SATURATE;
                    }
                    self.put_one(to, s);
                    return Ok(());
                }
                Un::Rcp if self.model().0 < 5 => {
                    let s = self.one(O::Div, &[ONE, s]);
                    self.put_one(to, s);
                    return Ok(());
                }
                Un::Rcp => O::Rcp,
                Un::Sqrt => O::Sqrt,
                Un::Rsqrt => O::Rsq,
                Un::Exp2 => O::Exp,
                Un::Log2 => O::Log,
                Un::Fract => O::Frc,
                Un::Floor => O::RoundNi,
                Un::Ceil => O::RoundPi,
                Un::Trunc => O::RoundZ,
                Un::RoundEven => O::RoundNe,
                _ => return Err("no such operation on floats"),
            };
            let s = self.one(plain, &[s]);
            self.put_one(to, s);
            return Ok(());
        }
        let s = self.src(x)?;
        let s = match op {
            Un::Not => self.one(O::Not, &[s]),
            Un::Neg => self.one(O::INeg, &[s]),
            Un::Abs => self.one(O::IMax, &[s, s.minus()]),
            Un::CountBits => self.one(O::CountBits, &[s]),
            Un::FirstLow => self.one(O::FirstBitLo, &[s]),
            Un::FirstHigh => self.one(O::FirstBitHi, &[s]),
            Un::FirstHighSigned => self.one(O::FirstBitShi, &[s]),
            Un::ReverseBits => self.one(O::BfRev, &[s]),
            _ => return Err("no such operation on whole numbers"),
        };
        self.put_one(to, s);
        Ok(())
    }

    /// Result `n` of an instruction that has two.
    fn half(&mut self, op: Opcode, n: usize, x: Value, y: Option<Value>, from: Vec<Arg>) -> Src {
        let key = (op as u16, x.0, y.map_or(u32::MAX, |y| y.0));
        let t = self.new();
        if let Some(&at) = self.halves.get(&key) {
            let before = &mut self.out.code[at];
            // What was read there may be something else by now.
            if before.from == from && self.until[x.0 as usize] == u32::MAX && y.is_none_or(|y| self.until[y.0 as usize] == u32::MAX) {
                if let To::Temps(all) = &before.to[n] {
                    return Src::temp(all[0]);
                }
                before.to[n] = To::Temps(vec![t]);
                return Src::temp(t);
            }
        }
        let mut to = vec![To::Nowhere, To::Nowhere];
        to[n] = To::Temps(vec![t]);
        self.ins(op, to, from);
        self.halves.insert(key, self.out.code.len() - 1);
        Src::temp(t)
    }

    fn binary(&mut self, op: Bin, x: Value, y: Value) -> Got<Src> {
        use Opcode as O;
        if self.ty(x) == Type::F32 {
            let (a, mut b) = (self.signed(x)?, self.signed(y)?);
            let op = match op {
                Bin::Add => O::Add,
                Bin::Sub => {
                    match b.base {
                        Base::Word(w) => b.base = Base::Word(w ^ 1 << 31),
                        _ => b.negate = !b.negate,
                    }
                    O::Add
                }
                Bin::Mul => O::Mul,
                Bin::Div => O::Div,
                Bin::Min => O::Min,
                Bin::Max => O::Max,
                _ => return Err("no such operation on floats"),
            };
            return Ok(self.one(op, &[a, b]));
        }
        let (a, b) = (self.src(x)?, self.src(y)?);
        let both = |s: &mut Self, op: Opcode, n: usize| s.half(op, n, x, Some(y), vec![Arg::Each(vec![a]), Arg::Each(vec![b])]);
        Ok(match op {
            Bin::Add => self.one(O::IAdd, &[a, b]),
            Bin::Sub => self.one(O::IAdd, &[a, b.minus()]),
            Bin::Mul => match (self.known(x).filter(|n| n.is_power_of_two()), self.known(y).filter(|n| n.is_power_of_two())) {
                (_, Some(n)) => self.one(O::IShl, &[a, Src::word(n.trailing_zeros())]),
                (Some(n), _) => self.one(O::IShl, &[b, Src::word(n.trailing_zeros())]),
                _ => both(self, O::IMul, 1),
            },
            Bin::MulHigh => both(self, O::IMul, 0),
            Bin::MulHighU => both(self, O::UMul, 0),
            Bin::DivU => both(self, O::UDiv, 0),
            Bin::RemU => both(self, O::UDiv, 1),
            Bin::Div | Bin::Rem => self.divide(op == Bin::Rem, a, b),
            Bin::Min => self.one(O::IMin, &[a, b]),
            Bin::Max => self.one(O::IMax, &[a, b]),
            Bin::MinU => self.one(O::UMin, &[a, b]),
            Bin::MaxU => self.one(O::UMax, &[a, b]),
            Bin::And => self.one(O::And, &[a, b]),
            Bin::Or => self.one(O::Or, &[a, b]),
            Bin::Xor => self.one(O::Xor, &[a, b]),
            Bin::Shl => self.one(O::IShl, &[a, b]),
            Bin::Shr => self.one(O::IShr, &[a, b]),
            Bin::ShrU => self.one(O::UShr, &[a, b]),
            Bin::MulLegacy => return Err("no such operation on whole numbers"),
        })
    }

    /// With signs: DXBC divides only numbers without.
    fn divide(&mut self, rest: bool, a: Src, b: Src) -> Src {
        let sign = if rest { a } else { self.one(Opcode::Xor, &[a, b]) };
        let sign = self.one(Opcode::And, &[sign, Src::word(1 << 31)]);
        let [x, y] = [a, b].map(|s| match s.known() {
            Some(n) => Src::word((n as i32).unsigned_abs()),
            None => self.one(Opcode::IMax, &[s, s.minus()]),
        });
        let t = self.new();
        let mut to = vec![To::Nowhere, To::Nowhere];
        to[usize::from(rest)] = To::Temps(vec![t]);
        self.ins(Opcode::UDiv, to, vec![Arg::Each(vec![x]), Arg::Each(vec![y])]);
        let less = self.one(Opcode::INeg, &[Src::temp(t)]);
        self.one(Opcode::MovC, &[sign, less, Src::temp(t)])
    }

    fn ternary(&mut self, to: Value, op: Tri, [x, y, z]: [Value; 3]) -> Got<()> {
        let s = match (op, self.ty(x)) {
            (_, Type::F64) => {
                let from = self.wholes(&[x, y, z])?;
                self.make_double(to, Opcode::DFma, from);
                return Ok(());
            }
            (_, Type::F32) => {
                let from = [self.signed(x)?, self.signed(y)?, self.signed(z)?];
                self.one(Opcode::Mad, &from)
            }
            (Tri::Mad, _) => {
                let from = [self.src(x)?, self.src(y)?, self.src(z)?];
                self.one(Opcode::IMad, &from)
            }
            (Tri::Bits | Tri::BitsU, _) if self.model().0 >= 5 => {
                let from = [self.src(z)?, self.src(y)?, self.src(x)?];
                self.one(if op == Tri::Bits { Opcode::Ibfe } else { Opcode::Ubfe }, &from)
            }
            (Tri::Bits | Tri::BitsU, _) => {
                let Some(width) = self.known(z).map(|n| n & 31) else { return Err("an open number of bits") };
                let shift = if op == Tri::Bits { Opcode::IShr } else { Opcode::UShr };
                let s = self.src(x)?;
                match (width, self.known(y).map(|n| n & 31)) {
                    (0, _) => Src::word(0),
                    (_, None) => {
                        let first = self.src(y)?;
                        let low = self.one(Opcode::UShr, &[s, first]);
                        let up = self.one(Opcode::IShl, &[low, Src::word(32 - width)]);
                        self.one(shift, &[up, Src::word(32 - width)])
                    }
                    (_, Some(first)) if first + width >= 32 => self.one(shift, &[s, Src::word(first)]),
                    (_, Some(first)) => {
                        let up = self.one(Opcode::IShl, &[s, Src::word(32 - first - width)]);
                        self.one(shift, &[up, Src::word(32 - width)])
                    }
                }
            }
            _ => return Err("no such operation on whole numbers"),
        };
        self.put_one(to, s);
        Ok(())
    }

    fn compare(&mut self, to: Value, op: Cmp, x: Value, y: Value) -> Got<()> {
        use Opcode as O;
        let t = self.ty(x);
        let at = match t {
            Type::F32 => 0,
            Type::F64 => 1,
            _ => 2,
        };
        // The other way round: `a <= b` is `b >= a`.
        let swap = matches!(op, Cmp::Le | Cmp::LeU);
        let op = match op {
            Cmp::Eq => [O::Eq, O::DEq, O::IEq][at],
            Cmp::Ne => [O::Ne, O::DNe, O::INe][at],
            Cmp::Lt => [O::Lt, O::DLt, O::ILt][at],
            Cmp::Le => [O::Ge, O::DGe, O::IGe][at],
            Cmp::LtU => O::ULt,
            Cmp::LeU => O::UGe,
        };
        let (x, y) = if swap { (y, x) } else { (x, y) };
        let s = match t {
            Type::F64 => {
                let from = self.wholes(&[x, y])?;
                let t = self.new();
                self.ins(op, vec![To::Temps(vec![t])], from);
                Src::temp(t)
            }
            Type::I64 => return Err("no such operation on 64 bits"),
            Type::F32 => {
                let from = [self.signed(x)?, self.signed(y)?];
                self.one(op, &from)
            }
            _ => {
                let from = [self.src(x)?, self.src(y)?];
                self.one(op, &from)
            }
        };
        self.put_one(to, s);
        Ok(())
    }

    fn choose(&mut self, to: Value, on: Value, x: Value, y: Value) -> Got<()> {
        let (on, nonzero) = self.condition(on)?;
        let (x, y) = if nonzero == NONZERO { (x, y) } else { (y, x) };
        if wide(self.ty(x)) {
            let ((a, b), (c, d)) = (self.halves(x)?, self.halves(y)?);
            let (t, val) = self.pair();
            self.ins(Opcode::MovC, vec![To::Temps(t.into())], vec![Arg::Each(vec![on, on]), Arg::Each(vec![a, b]), Arg::Each(vec![c, d])]);
            self.put(to, val, &[]);
        } else {
            let from = [on, self.signed(x)?, self.signed(y)?];
            let s = self.one(Opcode::MovC, &from);
            self.put_one(to, s);
        }
        Ok(())
    }

    /// A double as one f32, if that takes no double: numbers in a source are
    /// doubles until somebody says what they are for.
    fn single(&mut self, v: Value, depth: u32) -> Got<Option<Src>> {
        Ok(match self.op(v) {
            _ if depth == 0 => None,
            Some(&Op::Const(_, bits)) => {
                let f = f64::from_bits(bits) as f32;
                (!f.is_subnormal()).then_some(Src::word(f.to_bits()))
            }
            Some(&Op::Convert(Conv::Widen, _, x)) if self.holds(x) => Some(self.signed(x)?),
            Some(&Op::Select(c, a, b)) if self.holds(c) => {
                let (Some(a), Some(b)) = (self.single(a, depth - 1)?, self.single(b, depth - 1)?) else { return Ok(None) };
                let (on, nonzero) = self.condition(c)?;
                let (a, b) = if nonzero == NONZERO { (a, b) } else { (b, a) };
                Some(self.one(Opcode::MovC, &[on, a, b]))
            }
            _ => None,
        })
    }

    fn convert(&mut self, to: Value, op: Conv, t: Type, x: Value) -> Got<()> {
        use Opcode as O;
        let from = self.ty(x);
        let narrow = |s: &mut Self, op: Opcode| -> Got<Src> {
            let from = s.wholes(&[x])?;
            let t = s.new();
            s.ins(op, vec![To::Temps(vec![t])], from);
            Ok(Src::temp(t))
        };
        let make = match (op, from, t) {
            (Conv::Bits, Type::I64 | Type::F64, _) => {
                let (a, b) = self.halves(x)?;
                self.lazy(to, Val::Two(a, b), &[x]);
                return Ok(());
            }
            (Conv::Bits | Conv::BoolToInt, ..) => {
                let s = self.src(x)?;
                self.lazy(to, Val::One(s), &[x]);
                return Ok(());
            }
            (Conv::WidenU, ..) => {
                let s = self.src(x)?;
                self.lazy(to, Val::Two(s, Src::word(0)), &[x]);
                return Ok(());
            }
            (Conv::Narrow, Type::I64, _) => {
                let s = self.halves(x)?.0;
                self.lazy(to, Val::One(s), &[x]);
                return Ok(());
            }
            (Conv::Widen, Type::F32, _) | (Conv::IntToFloat | Conv::UintToFloat, _, Type::F64) => {
                let (op, s) = match op {
                    Conv::Widen => (O::FtoD, self.signed(x)?),
                    Conv::IntToFloat => (O::ItoD, self.src(x)?),
                    _ => (O::UtoD, self.src(x)?),
                };
                self.make_double(to, op, vec![Arg::Four(vec![s; 4])]);
                return Ok(());
            }
            (Conv::Narrow, Type::F64, _) => match self.single(x, DEPTH)? {
                Some(s) => s,
                None => narrow(self, O::DtoF)?,
            },
            (Conv::FloatToInt, Type::F64, _) => narrow(self, O::DtoI)?,
            (Conv::FloatToUint, Type::F64, _) => narrow(self, O::DtoU)?,
            (Conv::FloatToInt | Conv::FloatToUint | Conv::FloatToHalf, Type::F32, _) => {
                let s = self.signed(x)?;
                self.one(if op == Conv::FloatToInt { O::FtoI } else if op == Conv::FloatToUint { O::FtoU } else { O::F32toF16 }, &[s])
            }
            (Conv::IntToFloat | Conv::UintToFloat | Conv::HalfToFloat, _, Type::F32) => {
                let s = self.src(x)?;
                self.one(if op == Conv::IntToFloat { O::ItoF } else if op == Conv::UintToFloat { O::UtoF } else { O::F16toF32 }, &[s])
            }
            _ => return Err("a conversion that DXBC does not have"),
        };
        self.put_one(to, make);
        Ok(())
    }

    /// `SV_DispatchThreadID` and `SV_GroupIndex`, which the form calculates and
    /// DXBC has.
    fn thread(&self, v: Value) -> Option<Src> {
        use SysValue::*;
        let Some(Op::Binary(Bin::Add, ..) | Op::Ternary(Tri::Mad, ..)) = self.op(v) else { return None };
        let of = |v: Value| if let Some(Op::System(s)) = self.op(v) { Some(*s) } else { None };
        let [w, h, _] = self.shader.group;
        let sum = self.linear(v);
        let has = |s: SysValue, times: u32| sum.terms.iter().any(|t| of(t.0) == Some(s) && t.1 == times);
        if sum.more != 0 {
            return None;
        }
        for (k, (group, local)) in [(GroupX, LocalX), (GroupY, LocalY), (GroupZ, LocalZ)].into_iter().enumerate() {
            if sum.terms.len() == 2 && has(group, self.shader.group[k]) && has(local, 1) {
                return Some(Src::reg(Reg::new(File::ThreadId, &[]), k as u32));
            }
        }
        (sum.terms.len() == 3 && has(LocalX, 1) && has(LocalY, w) && has(LocalZ, w.wrapping_mul(h))).then(|| Src::reg(Reg::new(File::ThreadIndexInGroup, &[]), 0))
    }
}
