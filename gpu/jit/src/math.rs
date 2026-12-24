//! Exp2, Log2, Sin and Cos: a polynomial over a short range, and what brings a
//! number there. Direct3D allows an error of 2^-21 (0.0008 for Sin and Cos);
//! these stay within three units in the last place where the functions are not
//! close to zero. The coefficients minimize the largest relative error.

use crate::asm::*;
use crate::flow::Flow;
use crate::ops::NEAREST;
use crate::plan::Ent;
use opos_shader::Un;

// Highest power first.
const EXP2: [f32; 7] = [1.534_581_2e-4, 1.339_993_1e-3, 9.618_489e-3, 5.550_329e-2, 0.240_226_47, 0.693_147_2, 1.0];
/// log2(1 + t) / t.
const LOG2: [f32; 10] = [-0.109_949_55, 0.186_174_96, -0.191_062_75, 0.204_600_62, -0.239_617_4, 0.288_567_4, -0.360_696_65, 0.480_898_24, -0.721_347_35, 1.442_695];
/// (sin(r) / r - 1) / r^2, over r^2.
const SIN: [f32; 3] = [-1.951_759_3e-4, 8.332_181e-3, -0.166_666_55];
const COS: [f32; 5] = [2.443_948_3e-5, -1.388_737_8e-3, 4.166_664_7e-2, -0.5, 1.0];
/// Pi / 2 in three parts, the first ones of 24 bits.
const HALF_PI: [u32; 3] = [0x3fc9_0fdb, 0xb33b_bd2e, 0xa6f7_2ced];
const ROOT_OF_HALF: u32 = 0x3f35_04f3;
const NOT_AT_LEAST: u8 = 0x19; // also with a NaN

impl Flow<'_> {
    fn float(&mut self, x: f32) -> Y {
        let t = self.c.temp();
        self.c.word(t, x.to_bits());
        t
    }

    /// `x` between `-low` and `high`; a NaN stays one.
    fn within(&mut self, x: Y, low: f32, high: f32) {
        for (op, limit) in [(VMINPS, high), (VMAXPS, low)] {
            let l = self.float(limit);
            self.c.a.rvm(op, x, l, x);
            self.c.drop_temp(l);
        }
    }

    fn polynomial(&mut self, x: Y, list: &[f32]) -> Y {
        let p = self.float(list[0]);
        for k in &list[1..] {
            let k = self.c.a.all(k.to_bits());
            self.c.a.rvm(VFMADD213PS, p, x, k);
        }
        p
    }

    pub fn function(&mut self, op: Un, a: Ent, d: Ent) {
        let x = self.c.copy(a, &[]);
        let y = match op {
            Un::Exp2 => self.exp2(x),
            Un::Log2 => self.log2(x),
            _ => self.wave(x, op == Un::Cos),
        };
        self.c.name(d, y);
    }

    fn exp2(&mut self, x: Y) -> Y {
        self.within(x, -151.0, 129.0);
        let n = self.c.temp();
        self.c.a.rmi(VROUNDPS, n, x, 8 | NEAREST);
        self.c.a.rvm(VSUBPS, x, x, n);
        let p = self.polynomial(x, &EXP2);
        // 2^n in two factors: one alone would not reach the ends.
        let s = &mut self.c.a;
        let bias = s.all(127);
        s.rm(VCVTPS2DQ, n, n);
        s.shift(VPSRAD, x, n, 1);
        s.rvm(VPSUBD, n, n, x);
        for half in [x, n] {
            s.rvm(VPADDD, half, half, bias);
            s.shift(VPSLLD, half, half, 23);
            s.rvm(VMULPS, p, p, half);
        }
        p
    }

    fn log2(&mut self, x: Y) -> Y {
        // x = m * 2^n, with m from the root of 1/2 to that of 2.
        let (n, m) = (self.c.temp(), self.c.temp());
        let s = &mut self.c.a;
        let (low, one) = (s.all(ROOT_OF_HALF), s.all(1f32.to_bits()));
        s.rvm(VPSUBD, n, x, low);
        s.shift(VPSRAD, n, n, 23);
        s.shift(VPSLLD, m, n, 23);
        s.rvm(VPSUBD, m, x, m);
        s.rvm(VSUBPS, m, m, one);
        s.rm(VCVTDQ2PS, n, n);
        let p = self.polynomial(m, &LOG2);
        self.c.a.rvm(VFMADD213PS, p, m, n);
        for (from, to) in [(0f32, f32::NEG_INFINITY), (f32::INFINITY, f32::INFINITY)] {
            let (from, to) = (self.c.a.all(from.to_bits()), self.c.a.all(to.to_bits()));
            self.c.a.rvmi(VCMPPS, m, x, from, EQ);
            self.c.a.blend(VBLENDVPS, p, p, to, m);
        }
        let zero = self.c.a.all(0);
        self.c.a.rvmi(VCMPPS, m, x, zero, NOT_AT_LEAST);
        self.c.a.rvm(VORPS, p, p, m);
        p
    }

    fn wave(&mut self, x: Y, cos: bool) -> Y {
        // How many quarters of a turn, and what is left.
        let n = self.c.temp();
        let part = self.c.a.all(core::f32::consts::FRAC_2_PI.to_bits());
        self.c.a.rvm(VMULPS, n, x, part);
        self.c.a.rmi(VROUNDPS, n, n, 8 | NEAREST);
        for part in HALF_PI {
            let part = self.c.a.all(part);
            self.c.a.rvm(VFNMADD231PS, x, n, part);
        }
        self.c.a.rm(VCVTPS2DQ, n, n);
        if cos {
            let one = self.c.a.all(1);
            self.c.a.rvm(VPADDD, n, n, one);
        }
        // Far out nothing is known of the angle, but the result is a sine's.
        self.within(x, -0.8, 0.8);
        let z = self.c.temp();
        self.c.a.rvm(VMULPS, z, x, x);
        let (s, c) = (self.polynomial(z, &SIN), self.polynomial(z, &COS));
        let two = self.c.a.all(2);
        let a = &mut self.c.a;
        a.rvm(VMULPS, s, s, z);
        a.rvm(VFMADD213PS, s, x, x);
        a.shift(VPSLLD, z, n, 31);
        a.blend(VBLENDVPS, s, s, c, z);
        a.rvm(VPAND, n, n, two);
        a.shift(VPSLLD, n, n, 30);
        a.rvm(VXORPS, s, s, n);
        s
    }
}

