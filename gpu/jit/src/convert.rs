//! From one type to another.

use crate::asm::*;
use crate::calls;
use crate::flow::Flow;
use crate::ops::{IN_ORDER, TO_ZERO};
use crate::plan::wide;
use opos_shader::*;

impl Flow<'_> {
    pub fn convert(&mut self, op: Conv, a: Value, d: Value) {
        let (from, to) = (self.of(a), self.of(d));
        let (e, r) = (self.c.ent(a), self.c.ent(d));
        match op {
            Conv::Bits | Conv::BoolToInt => {} // the same ent
            Conv::Widen | Conv::WidenU => {
                let x = match (op, from) {
                    (Conv::Widen, Type::F32) => {
                        self.c.flush(false); // denormals become normal
                        VCVTPS2PD
                    }
                    (Conv::Widen, _) => VPMOVSXDQ,
                    _ => VPMOVZXDQ,
                };
                let [low, high] = self.spread(x, e);
                self.c.name(r, low);
                self.c.name(r + 1, high);
            }
            Conv::Narrow if from == Type::I64 => {
                let (low, high) = (self.c.y(e), self.c.m(e + 1));
                let t = self.c.temp();
                self.pack(t, low, high);
                self.c.name(r, t);
            }
            Conv::Narrow => {
                self.c.flush(false);
                let (p, q) = (self.c.m(e), self.c.m(e + 1));
                let (low, high) = (self.c.temp(), self.c.temp());
                self.c.a.rm(VCVTPD2PS, low, p);
                self.c.a.rm(VCVTPD2PS, high, q);
                self.c.a.rvmi(VPERM2F128, low, low, high, 0x20);
                self.c.name(r, low);
            }
            Conv::IntToFloat | Conv::UintToFloat if (from, to) == (Type::I32, Type::F64) => {
                let [low, high] = self.doubles(op == Conv::IntToFloat, e);
                self.c.name(r, low);
                self.c.name(r + 1, high);
            }
            _ if wide(from) || wide(to) => {
                let code = op as u32 | (from as u32) << 8 | (to as u32) << 16;
                self.slowly(calls::convert, code, &[a], d);
            }
            Conv::IntToFloat => self.one(VCVTDQ2PS, d, a),
            Conv::UintToFloat => {
                // Both halves are exact, so their sum is rounded once.
                self.c.flush(true);
                let p = self.c.y(e);
                let (low, high) = (self.c.temp(), self.c.temp());
                let s = &mut self.c.a;
                let (words, up) = (s.all(0xffff), s.all(65_536f32.to_bits()));
                s.rvm(VPAND, low, p, words);
                s.shift(VPSRLD, high, p, 16);
                s.rm(VCVTDQ2PS, low, low);
                s.rm(VCVTDQ2PS, high, high);
                s.rvm(VFMADD231PS, low, high, up);
                self.c.name(r, low);
            }
            Conv::FloatToInt => {
                // What does not fit gives 0x80000000: right below, inverted above.
                self.c.flush(true);
                let p = self.c.y(e);
                let (t, m) = (self.c.temp(), self.c.temp());
                let s = &mut self.c.a;
                let top = s.all(2_147_483_648f32.to_bits());
                s.rm(VCVTTPS2DQ, t, p);
                s.rvmi(VCMPPS, m, p, top, GE);
                s.rvm(VXORPS, t, t, m);
                if !self.c.facts(a).number {
                    self.c.a.rvmi(VCMPPS, m, p, p, ORDERED);
                    self.c.a.rvm(VANDPS, t, t, m);
                }
                self.c.name(r, t);
            }
            Conv::FloatToUint => {
                self.c.flush(true);
                let p = self.c.y(e);
                let (x, t, u) = (self.c.temp(), self.c.temp(), self.c.temp());
                let s = &mut self.c.a;
                let (zero, half, end) = (s.all(0), s.all(2_147_483_648f32.to_bits()), s.all(4_294_967_296f32.to_bits()));
                s.rvm(VMAXPS, x, p, zero); // 0 for a NaN
                s.rm(VCVTTPS2DQ, t, x);
                s.rvm(VSUBPS, u, x, half);
                s.rm(VCVTTPS2DQ, u, u);
                s.rvmi(VCMPPS, x, x, end, GE);
                s.rvm(VPOR, x, x, t);
                s.shift(VPSRAD, t, t, 31);
                s.rvm(VPAND, u, u, t); // the upper half's, where it is one
                s.rvm(VPOR, x, x, u);
                self.c.name(r, x);
            }
            Conv::HalfToFloat => {
                let p = self.c.y(e);
                let t = self.c.temp();
                let words = self.c.a.all(0xffff);
                self.c.a.rvm(VPAND, t, p, words);
                self.c.a.rvm(VPACKUSDW, t, t, t);
                self.c.a.rmi(VPERMQ, t, t, IN_ORDER);
                self.c.a.rm(VCVTPH2PS, t, t);
                self.c.name(r, t);
            }
            Conv::FloatToHalf => {
                let p = self.c.y(e);
                let t = self.c.temp();
                self.c.a.mri(VCVTPS2PH, t, p, TO_ZERO);
                self.c.a.rm(VPMOVZXWD, t, t);
                self.c.name(r, t);
            }
        }
    }
}
