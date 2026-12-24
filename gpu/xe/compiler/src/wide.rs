//! Whole numbers of 64 bits, from two of 32: the chip has none of its own.

use crate::code::{Arg, Step, flag, test};
use crate::select::Select;
use opos_gputypes::Error;
use opos_shader::*;
use opos_xe_isa::{Num, Opcode};

type Pair = [Arg; 2]; // low, high

const U: Num = Num::Ud;

fn ud(pair: Pair) -> Pair {
    pair.map(|a| a.of(U))
}

const fn both(bits: u64) -> Pair {
    const fn half(bits: u32) -> Arg {
        Arg::Fixed(opos_xe_isa::Operand::Imm { num: Num::Ud, bits: bits as u64 })
    }
    [half(bits as u32), half((bits >> 32) as u32)]
}

impl Select<'_> {
    fn each2(&mut self, op: Opcode, a: Pair, b: Pair) -> Pair {
        [0, 1].map(|k| {
            let (a, b) = if a[k].imm().is_some() { (b[k], a[k]) } else { (a[k], b[k]) };
            self.op(op, U, &[a, b])
        })
    }

    fn sum2(&mut self, a: Pair, b: Pair) -> Pair {
        let low = self.sum(U, a[0], b[0]);
        // All ones, -1, where it went round.
        let carry = self.compare(test::LESS, U, low, a[0]);
        let high = self.sum(U, a[1], b[1]);
        [low, self.sum(U, high, carry.neg())]
    }

    fn less2(&mut self, a: Pair, b: Pair) -> Pair {
        let a0 = self.reg(a[0]);
        let borrow = self.compare(test::LESS, U, a0, b[0]);
        let low = self.sum(U, a0, b[0].neg());
        let high = self.sum(U, a[1], b[1].neg());
        [low, self.sum(U, high, borrow)]
    }

    fn negative2(&mut self, a: Pair) -> Pair {
        self.less2(both(0), a)
    }

    /// All ones where it is negative.
    fn sign2(&mut self, a: Pair) -> Arg {
        self.op(Opcode::Asr, Num::D, &[a[1].of(Num::D), Arg::ud(31)]).of(U)
    }

    /// Turns the sign where `mask` is all ones.
    fn turn2(&mut self, a: Pair, mask: Arg) -> Pair {
        let a = self.each2(Opcode::Xor, a, [mask; 2]);
        self.less2(a, [mask; 2])
    }

    fn choose2(&mut self, a: Pair, b: Pair) -> Pair {
        [0, 1].map(|k| self.choose(a[k], b[k]))
    }

    /// Two products' halves: the whole of 32 bits by 32.
    fn product2(&mut self, a: Arg, b: Arg) -> Pair {
        [self.binary_int(Bin::Mul, a, b).of(U), self.high(U, a, b)]
    }

    fn high2(&mut self, a: Pair, b: Pair) -> Pair {
        let zero = Arg::ud(0);
        let low = self.high(U, a[0], b[0]);
        let (p, q, top) = (self.product2(a[0], b[1]), self.product2(a[1], b[0]), self.product2(a[1], b[1]));
        // The upper words, and what the middle ones carry into them.
        let middle = self.sum2([p[0], zero], [q[0], zero]);
        let middle = self.sum2(middle, [low, zero]);
        let r = self.sum2(top, [p[1], zero]);
        let r = self.sum2(r, [q[1], zero]);
        self.sum2(r, [middle[1], zero])
    }

    pub fn unary_wide(&mut self, op: Un, a: Pair) -> Result<Pair, Error> {
        let a = ud(a);
        Ok(match op {
            Un::Neg => self.negative2(a),
            Un::Abs => {
                let sign = self.sign2(a);
                self.turn2(a, sign)
            }
            Un::Not => a.map(|a| self.op(Opcode::Not, U, &[a])),
            _ => return Err(Error::Unsupported),
        })
    }

    pub fn binary_wide(&mut self, op: Bin, a: Pair, b: Pair) -> Result<Pair, Error> {
        let (a, b) = (ud(a), ud(b));
        Ok(ud(match op {
            Bin::Add => self.sum2(a, b),
            Bin::Sub => self.less2(a, b),
            Bin::Mul => {
                let [low, high] = self.product2(a[0], b[0]);
                let p = self.binary_int(Bin::Mul, a[0], b[1]).of(U);
                let q = self.binary_int(Bin::Mul, a[1], b[0]).of(U);
                let high = self.sum(U, high, p);
                [low, self.sum(U, high, q)]
            }
            Bin::MulHighU => self.high2(a, b),
            Bin::MulHigh => {
                let r = self.high2(a, b);
                // A negative side counts as 2^64 too much.
                let (x, y) = (self.sign2(a), self.sign2(b));
                let (x, y) = (self.each2(Opcode::And, b, [x; 2]), self.each2(Opcode::And, a, [y; 2]));
                let r = self.less2(r, x);
                self.less2(r, y)
            }
            Bin::Min | Bin::MinU => {
                let less = self.compare_wide(if op == Bin::Min { Cmp::Lt } else { Cmp::LtU }, a, b);
                self.check(less);
                self.choose2(a, b)
            }
            Bin::Max | Bin::MaxU => {
                let less = self.compare_wide(if op == Bin::Max { Cmp::Lt } else { Cmp::LtU }, a, b);
                self.check(less);
                self.choose2(b, a)
            }
            Bin::And => self.each2(Opcode::And, a, b),
            Bin::Or => self.each2(Opcode::Or, a, b),
            Bin::Xor => self.each2(Opcode::Xor, a, b),
            Bin::Shl | Bin::Shr | Bin::ShrU => self.shift2(op, a, b[0]),
            Bin::DivU | Bin::RemU => {
                let [q, r] = self.divide2(a, b);
                let r = if op == Bin::DivU { q } else { r };
                self.unless_zero(b, r)
            }
            Bin::Div | Bin::Rem => {
                let (x, y) = (self.sign2(a), self.sign2(b));
                let (up, down) = (self.turn2(a, x), self.turn2(b, y));
                let [q, r] = self.divide2(up, down);
                let r = if op == Bin::Div {
                    let sign = self.op(Opcode::Xor, U, &[x, y]);
                    self.turn2(q, sign)
                } else {
                    self.turn2(r, x)
                };
                self.unless_zero(b, r)
            }
            Bin::MulLegacy => return Err(Error::Unsupported),
        }))
    }

    /// All ones where `b` is zero.
    fn unless_zero(&mut self, b: Pair, r: Pair) -> Pair {
        let any = self.op(Opcode::Or, U, &if b[0].imm().is_some() { [b[1], b[0]] } else { b });
        self.compare(test::EQUAL, U, any, Arg::ud(0));
        self.choose2(both(!0), r)
    }

    /// Shifts look at five bits of their count, so the sixth is looked at here.
    fn shift2(&mut self, op: Bin, a: Pair, by: Arg) -> Pair {
        let by = self.reg(by);
        let back = self.op(Opcode::Not, U, &[by]);
        let far = self.op(Opcode::And, U, &[by, Arg::ud(32)]);
        // For a shift to the left the words change places.
        let left = op == Bin::Shl;
        let (from, to) = if left { (a[0], a[1]) } else { (a[1], a[0]) };
        let (out, across) = if left { (Opcode::Shl, Opcode::Shr) } else { (Opcode::Shr, Opcode::Shl) };
        // The word that is emptied, and what goes from it into the other.
        let emptied = if op == Bin::Shr { self.op(Opcode::Asr, Num::D, &[from.of(Num::D), by]).of(U) } else { self.op(out, U, &[from, by]) };
        let over = self.op(across, U, &[from, Arg::ud(1)]);
        let over = self.op(across, U, &[over, back]);
        let filled = self.op(out, U, &[to, by]);
        let filled = self.op(Opcode::Or, U, &[filled, over]);
        let rest = if op == Bin::Shr { self.sign2(a) } else { Arg::ud(0) };
        self.compare(test::UNEQUAL, U, far, Arg::ud(0));
        let (filled, emptied) = (self.choose(emptied, filled), self.choose(rest, emptied));
        if left { [emptied, filled] } else { [filled, emptied] }
    }

    /// Quotient and remainder, bit by bit.
    fn divide2(&mut self, a: Pair, b: Pair) -> [Pair; 2] {
        let b = b.map(|b| self.reg(b));
        let own = |c: &mut Self, from: Arg| c.op(Opcode::Mov, U, &[from]);
        let q = a.map(|a| own(self, a));
        let r = [(); 2].map(|()| own(self, Arg::ud(0)));
        let left = own(self, Arg::ud(64));
        let known = self.known.len();
        let start = self.code.label();
        self.code.lines.push(crate::code::Line::Turn(start));
        let top = self.sign2(r); // the bit that falls out of the remainder
        let bits = [q[0], q[1], r[0]].map(|a| self.op(Opcode::Shr, U, &[a, Arg::ud(31)]));
        self.into(q[0], Opcode::Shl, &[q[0], Arg::ud(1)]);
        for (to, bit) in [(q[1], bits[0]), (r[0], bits[1]), (r[1], bits[2])] {
            self.into(to, Opcode::Shl, &[to, Arg::ud(1)]);
            self.into(to, Opcode::Or, &[to, bit]);
        }
        let less = self.compare_wide(Cmp::LtU, r, b);
        let fits = self.op(Opcode::Not, U, &[less]);
        let fits = self.op(Opcode::Or, U, &[fits, top]);
        let took = self.less2(r, b);
        self.check(fits);
        for k in 0..2 {
            self.into_when(flag::TEST, false, r[k], Opcode::Mov, &[took[k]]);
        }
        self.into_when(flag::TEST, false, q[0], Opcode::Or, &[q[0], Arg::ud(1)]);
        self.into(left, Opcode::Add, &[left, Arg::ud(!0)]);
        self.compare(test::UNEQUAL, U, left, Arg::ud(0));
        self.put(Step::new(Opcode::While, self.lanes).when(flag::TEST, false).jump(start, start).lasting());
        self.known.truncate(known);
        [q, r]
    }

    pub fn compare_wide(&mut self, op: Cmp, a: Pair, b: Pair) -> Arg {
        let (a, b) = (ud(a).map(|a| self.reg(a)), ud(b));
        let same = self.compare(test::EQUAL, U, a[1], b[1]);
        match op {
            Cmp::Eq | Cmp::Ne => {
                let low = self.compare(test::EQUAL, U, a[0], b[0]);
                let r = self.op(Opcode::And, U, &[same, low]);
                if op == Cmp::Eq { r } else { self.op(Opcode::Not, U, &[r]) }
            }
            _ => {
                let high = if matches!(op, Cmp::Lt | Cmp::Le) { Num::D } else { U };
                let above = self.compare(test::LESS, high, a[1], b[1]);
                let low = self.compare(if matches!(op, Cmp::Lt | Cmp::LtU) { test::LESS } else { test::NOT_GREATER }, U, a[0], b[0]);
                let low = self.op(Opcode::And, U, &[same, low]);
                self.op(Opcode::Or, U, &[above, low])
            }
        }
    }

    /// Rounded once: the highest 32 bits, the lowest of them standing for all
    /// that is below, then what they were moved by.
    pub fn wide_to_float(&mut self, signed: bool, a: Pair) -> Arg {
        let mut a = ud(a);
        let sign = signed.then(|| self.sign2(a));
        if let Some(sign) = sign {
            a = self.turn2(a, sign);
        }
        let (high, low) = (self.op(Opcode::Lzd, U, &[a[1]]), self.op(Opcode::Lzd, U, &[a[0]]));
        let low = self.sum(U, low, Arg::ud(32));
        self.compare(test::EQUAL, U, high, Arg::ud(32));
        let by = self.choose(low, high);
        let [low, high] = self.shift2(Bin::Shl, a, by);
        self.compare(test::UNEQUAL, U, low, Arg::ud(0));
        let rest = self.choose(Arg::ud(1), Arg::ud(0));
        let bits = self.op(Opcode::Or, U, &[high, rest]);
        let x = self.op(Opcode::Mov, Num::F, &[bits]);
        // 2^(32 - by), as a float's bits.
        let scale = self.sum(U, by.neg(), Arg::ud(127 + 32));
        let scale = self.op(Opcode::Shl, U, &[scale, Arg::ud(23)]);
        let x = self.op(Opcode::Mul, Num::F, &[x, scale.of(Num::F)]);
        let Some(sign) = sign else { return x };
        let sign = self.op(Opcode::And, U, &[sign, Arg::ud(1 << 31)]);
        self.op(Opcode::Or, U, &[x.of(U), sign])
    }

    pub fn float_to_wide(&mut self, signed: bool, a: Arg) -> Pair {
        const WORD: f32 = 4_294_967_296.0; // 2^32
        let f = Num::F;
        let a = self.reg(a);
        let size = if signed { a.abs() } else { a };
        // A negative float gives 0 here, and so does a NaN.
        let size = self.op(Opcode::Add, f, &[size, Arg::f(0.0)]);
        let high = self.op(Opcode::Mul, f, &[size, Arg::f(1.0 / WORD)]);
        let high = self.op(Opcode::Rndz, f, &[high]);
        let low = self.op(Opcode::Mad, f, &[size, high, Arg::f(-WORD)]);
        let whole = |c: &mut Self, x: Arg| {
            let src = c.operands(Opcode::Sel, &[x, Arg::f(0.0)]);
            let x = c.new(f);
            c.put(Step::new(Opcode::Sel, c.lanes).to(x).from(&src).test(test::NOT_LESS, flag::TEST));
            c.op(Opcode::Mov, U, &[x])
        };
        let r = [whole(self, low), whole(self, high)];
        self.compare(test::NOT_LESS, f, size, Arg::f(if signed { WORD / 2.0 } else { WORD } * WORD));
        let r = self.choose2(both(if signed { i64::MAX as u64 } else { u64::MAX }), r);
        if !signed {
            return r;
        }
        let bits = a.of(U);
        let sign = self.op(Opcode::Asr, Num::D, &[bits.of(Num::D), Arg::ud(31)]).of(U);
        let r = self.turn2(r, sign);
        // Far below there is one more than above.
        self.compare(test::NOT_GREATER, f, a, Arg::f(-(WORD / 2.0) * WORD));
        self.choose2(both(1 << 63), r)
    }
}
