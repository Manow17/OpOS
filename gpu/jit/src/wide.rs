//! Arithmetic on 64 bits: two registers of four lanes.

use crate::asm::*;
use crate::calls;
use crate::flow::Flow;
use crate::ops::ONES;
use crate::plan::Ent;
use opos_shader::*;

impl Flow<'_> {
    pub fn unary_wide(&mut self, op: Un, t: Type, a: Value, d: Value) {
        for (d, (a, _)) in self.triples(d, a, a) {
            let p = self.c.m(a);
            let sign = self.c.pair(1 << 63);
            let y = self.c.temp();
            match (op, t) {
                (Un::Neg, Type::F64) => {
                    self.c.a.rm(VMOVUPS, y, sign);
                    self.c.a.rvm(VXORPS, y, y, p);
                }
                (Un::Abs, Type::F64) => {
                    let rest = self.c.pair(!(1 << 63));
                    self.c.a.rm(VMOVUPS, y, rest);
                    self.c.a.rvm(VANDPS, y, y, p);
                }
                (Un::Rcp, _) => {
                    self.c.flush(false);
                    let one = self.c.pair(1f64.to_bits());
                    self.c.a.rm(VMOVUPS, y, one);
                    self.c.a.rvm(VDIVPD, y, y, p);
                }
                (Un::Neg, _) => {
                    self.c.word(y, 0);
                    self.c.a.rvm(VPSUBQ, y, y, p);
                }
                (Un::Abs, _) => {
                    let m = self.c.temp();
                    self.c.word(m, 0);
                    self.c.a.rvm(VPCMPGTQ, m, m, p);
                    self.c.a.rvm(VPXOR, y, m, p);
                    self.c.a.rvm(VPSUBQ, y, y, m);
                    self.c.drop_temp(m);
                }
                _ => {
                    self.c.word(y, ONES);
                    self.c.a.rvm(VPXOR, y, y, p);
                }
            }
            self.c.name(d, y);
        }
    }

    pub fn binary_double(&mut self, op: Bin, a: Value, b: Value, d: Value) {
        self.c.flush(false);
        match op {
            Bin::Add => self.both(VADDPD, d, a, b),
            Bin::Sub => self.ordered(VSUBPD, d, a, b),
            Bin::Mul => self.both(VMULPD, d, a, b),
            Bin::Div => self.ordered(VDIVPD, d, a, b),
            Bin::Min => self.least(VMINPD, VCMPPD, VBLENDVPD, a, b, d),
            _ => self.least(VMAXPD, VCMPPD, VBLENDVPD, a, b, d),
        }
    }

    /// The low 64 bits of a product.
    pub fn long_product(&mut self, a: Ent, b: Ent) -> Y {
        let (p, q) = (self.c.y(a), self.c.y(b));
        let (t, u) = (self.c.temp(), self.c.temp());
        let s = &mut self.c.a;
        s.shift(VPSRLQ, t, p, 32);
        s.rvm(VPMULUDQ, t, t, q);
        s.shift(VPSRLQ, u, q, 32);
        s.rvm(VPMULUDQ, u, u, p);
        s.rvm(VPADDQ, t, t, u);
        s.shift(VPSLLQ, t, t, 32);
        s.rvm(VPMULUDQ, u, p, q);
        s.rvm(VPADDQ, t, t, u);
        self.c.drop_temp(u);
        t
    }

    pub fn binary_long(&mut self, op: Bin, a: Value, b: Value, d: Value) {
        match op {
            Bin::Add => return self.both(VPADDQ, d, a, b),
            Bin::Sub => return self.ordered(VPSUBQ, d, a, b),
            Bin::And => return self.both(VPAND, d, a, b),
            Bin::Or => return self.both(VPOR, d, a, b),
            Bin::Xor => return self.both(VPXOR, d, a, b),
            Bin::MulHigh | Bin::MulHighU | Bin::Div | Bin::DivU | Bin::Rem | Bin::RemU => return self.slowly(calls::binary, op as u32, &[a, b], d),
            _ => {}
        }
        for (d, (a, b)) in self.triples(d, a, b) {
            let t = match op {
                Bin::Mul => self.long_product(a, b),
                Bin::Shl | Bin::Shr | Bin::ShrU => {
                    let (p, q, n) = (self.c.y(a), self.c.m(b), self.c.temp());
                    let most = self.c.pair(63);
                    self.c.a.rm(VMOVUPS, n, most);
                    self.c.a.rvm(VPAND, n, n, q);
                    match op {
                        Bin::Shl => self.c.a.rvm(VPSLLVQ, n, p, n),
                        Bin::ShrU => self.c.a.rvm(VPSRLVQ, n, p, n),
                        _ => {
                            // Inverted where it is below zero, before and after.
                            let (m, t) = (self.filled(0), self.c.temp());
                            self.c.a.rvm(VPCMPGTQ, m, m, p);
                            self.c.a.rvm(VPXOR, t, p, m);
                            self.c.a.rvm(VPSRLVQ, t, t, n);
                            self.c.a.rvm(VPXOR, n, t, m);
                            self.c.drop_temp(m);
                            self.c.drop_temp(t);
                        }
                    }
                    n
                }
                _ => {
                    let (p, q) = (self.c.y(a), self.c.y(b));
                    let m = self.c.temp();
                    self.above(m, p, q, matches!(op, Bin::MinU | Bin::MaxU));
                    let (p, q) = if matches!(op, Bin::Min | Bin::MinU) { (p, q) } else { (q, p) };
                    self.c.a.blend(VBLENDVPD, m, p, q, m);
                    m
                }
            };
            self.c.name(d, t);
        }
    }

    /// Where 64-bit `p` is above `q`.
    pub fn above(&mut self, m: Y, p: Y, q: Y, unsigned: bool) {
        if !unsigned {
            return self.c.a.rvm(VPCMPGTQ, m, p, q);
        }
        let (sign, t) = (self.c.pair(1 << 63), self.c.temp());
        self.c.a.rm(VMOVUPS, t, sign);
        self.c.a.rvm(VPXOR, m, p, t);
        self.c.a.rvm(VPXOR, t, q, t);
        self.c.a.rvm(VPCMPGTQ, m, m, t);
        self.c.drop_temp(t);
    }
}
