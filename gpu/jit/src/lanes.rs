//! Lanes that look at each other. Only the lanes that run here vote and are
//! read, therefore these stay where the shader has them.

use crate::asm::*;
use crate::flow::Flow;
use crate::ops::IN_ORDER;
use crate::plan::wide;
use opos_shader::run::LANES;
use opos_shader::*;

const HIGH_WORDS: u8 = 0xdd; // vshufps: the odd words of both

impl Flow<'_> {
    /// The lanes where `on`, as bits, for all of them.
    pub fn ballot(&mut self, on: Value, d: Value) {
        let running = self.running();
        let (on, m, t) = (self.c.y(self.c.ent(on)), self.c.m(running), self.c.temp());
        self.c.a.rvm(VANDPS, t, on, m);
        self.c.a.bits(RAX, t);
        self.c.a.rm(VMOVD, t, RAX);
        self.c.a.rm(VBROADCASTSS, t, t);
        self.c.name(self.c.ent(d), t);
    }

    /// Each lane's value is that of the lane it names, or 0.
    pub fn read_lane(&mut self, value: Value, lane: Value, d: Value) {
        let running = self.running();
        let (from, to) = (self.c.ent(value), self.c.ent(d));
        let wide = wide(self.of(value));
        // The words by lane: of 64 bits first the lower, then the upper ones.
        let words = if wide {
            let (a, b) = (self.c.y(from), self.c.m(from + 1));
            let (low, high) = (self.c.temp(), self.c.temp());
            self.c.a.rvmi(VSHUFPS, high, a, b, HIGH_WORDS);
            self.c.a.rmi(VPERMQ, high, high, IN_ORDER);
            self.pack(low, a, b);
            [Some(low), Some(high)]
        } else {
            [Some(self.c.copy(from, &[self.c.ent(lane)])), None]
        };
        let which = self.c.y(self.c.ent(lane));
        let m = self.c.m(running);
        // Lanes beyond the last one read nothing.
        let outside = if self.c.facts(lane).constant.is_some_and(|n| n < LANES as u64) {
            None
        } else {
            let (t, zero) = (self.c.temp(), self.filled(0));
            self.c.a.shift(VPSRLD, t, which, 3);
            self.c.a.rvm(VPCMPEQD, t, t, zero);
            self.c.drop_temp(zero);
            Some(t)
        };
        for y in words.into_iter().flatten() {
            self.c.a.rvm(VANDPS, y, y, m);
            self.c.a.rvm(VPERMD, y, which, y);
            if let Some(there) = outside {
                self.c.a.rvm(VANDPS, y, y, there);
            }
        }
        let [Some(low), high] = words else { unreachable!("a value has words") };
        if let Some(high) = high {
            let t = self.c.temp();
            self.c.a.rmi(VPERMQ, low, low, IN_ORDER);
            self.c.a.rmi(VPERMQ, high, high, IN_ORDER);
            self.c.a.rvm(VUNPCKHPS, t, low, high);
            self.c.a.rvm(VUNPCKLPS, low, low, high);
            self.c.name(to + 1, t);
        }
        self.c.name(to, low);
    }
}
