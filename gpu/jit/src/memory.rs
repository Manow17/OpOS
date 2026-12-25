//! Loads, stores, atomics and counters, and what lies in memory of other
//! vertices. Every word is checked by itself: one
//! that does not lie wholly inside reads as 0 and is not written. An offset
//! counts in words, so none of these sums can wrap: `at >> 2` is below 2^30.

use crate::asm::*;
use crate::code::*;
use crate::flow::Flow;
use crate::plan::wide;
use alloc::vec::Vec;
use core::mem::offset_of;
use opos_gputypes::VIEW_BYTES;
use opos_shader::run::{Call, LANES, SoftView};
use opos_shader::*;

const BUFFER: i32 = 1; // SoftView::dimension

// What the code here keeps in general registers.
const LEFT: R = RAX; // lanes still to do
const LANE: R = RCX;
const WORD: R = RDX; // of the offset
const VIEW: R = R8;
const BASE: R = R9;
const COUNT: R = R10; // words there
const T: R = R11;
const U: R = R15;

// The area, by Lanes.
const INDEX: i32 = 0;
const OFFSET: i32 = 1;
const COMPARE: i32 = 2;
const VALUES: i32 = 4;
const KEPT: i32 = 6; // of an atomic operation: `LEFT`
const OUT: i32 = 8;

pub fn area(k: i32) -> Mem {
    at(RSP, AREA + 32 * k)
}

fn field(offset: usize) -> i32 {
    offset as i32
}

/// A lane's first word, whose number is in the area. Changes `WORD`.
fn lane(a: &mut Asm, i: i32) -> Mem {
    a.load(D, WORD, area(OFFSET).plus(4 * i));
    at(BASE, 0).by(WORD, 2)
}

/// What each lane loads or stores, in words.
struct Words {
    at: Y,
    /// From `BASE`: scratch has its own for each lane.
    start: Y,
    count: Y,
    t: Y, // for whoever asks
}

impl Words {
    /// `t`: the lanes that have the word `k` after their first.
    fn inside(&self, a: &mut Asm, k: u32) {
        let k = a.all(k);
        a.rvm(VPADDD, self.t, self.at, k);
        a.rvm(VPCMPGTD, self.t, self.count, self.t);
    }

    /// Goes to `other` unless every lane is in `mask`, if there is one, and has
    /// it; else the area holds where each starts.
    fn every(&self, a: &mut Asm, k: u32, mask: Option<Rm>, other: Label) {
        self.inside(a, k);
        if let Some(mask) = mask {
            a.rvm(VANDPS, self.t, self.t, mask);
        }
        a.bits(LANE, self.t);
        a.alu_imm(Alu::Cmp, D, LANE, 0xff);
        a.jump_if(If::NotZero, other);
        a.mr(VMOVAPS_OUT, area(OFFSET), self.start);
    }
}

impl Flow<'_> {
    /// Stores a value's lanes where they can be read one by one.
    pub fn put(&mut self, v: Value, k: i32) {
        for h in 0..=u32::from(wide(self.of(v))) {
            let y = self.c.y(self.c.ent(v) + h);
            self.c.a.mr(VMOVAPS_OUT, area(k + h as i32), y);
            self.c.unpin(&[y]);
        }
    }

    /// The lanes that run (or of those, the ones whose writes count) as bits.
    pub fn lanes(&mut self, d: R, writes: bool) {
        let mask = self.running();
        let m = self.c.y(mask);
        if writes {
            let t = self.c.temp();
            self.c.a.rvm(VANDPS, t, m, at(RSP, WRITES));
            self.c.a.bits(d, t);
            self.c.drop_temp(t);
        } else {
            self.c.a.bits(d, m);
        }
        self.c.unpin(&[m]);
    }

    /// A value that is the same in all lanes.
    fn scalar(&mut self, d: R, v: Value) {
        if let Some(x) = self.c.facts(v).constant {
            return self.c.a.imm(d, x);
        }
        let y = self.c.y(self.c.ent(v));
        self.c.a.mr(VMOVD_OUT, d, y);
    }

    /// Whether all lanes look at the same view.
    fn common(&self, p: &Place) -> bool {
        match p {
            Place::View(b) => !b.varies || self.c.facts(b.index).uniform,
            Place::Scratch => false,
            _ => true,
        }
    }

    /// The address of a view whose index is in `VIEW`.
    fn view(&mut self, table: u32) {
        let a = &mut self.c.a;
        a.alu(Alu::Add, D, VIEW, at(ROOT, 4 * table as i32));
        a.shift_imm(Shift::Left, Q, VIEW, VIEW_BYTES.trailing_zeros() as u8);
        a.alu(Alu::Add, Q, VIEW, VIEWS);
    }

    /// Of the buffer at `VIEW`: where it starts and how many words it has, none
    /// if it is no buffer or must not be written. Changes `T`.
    fn buffer(&mut self, write: bool) {
        let a = &mut self.c.a;
        let of = |offset| at(VIEW, field(offset));
        a.load_byte(T, of(offset_of!(SoftView, dimension)));
        a.load(D, COUNT, of(offset_of!(SoftView, width)));
        a.shift_imm(Shift::Right, D, COUNT, 2);
        a.load(Q, BASE, of(offset_of!(SoftView, base)));
        a.alu_imm(Alu::Cmp, D, T, BUFFER);
        a.imm(T, 0);
        a.mov_if(If::NotZero, D, COUNT, T);
        if write {
            a.alu_imm(Alu::Cmp, D, of(offset_of!(SoftView, write)), 0);
            a.mov_if(If::Zero, D, COUNT, T);
        }
    }

    /// The address of the view that all lanes share. Changes `LANE`.
    fn view_of_all(&mut self, b: &Bound) {
        if self.c.facts(b.index).uniform {
            self.scalar(VIEW, b.index);
        } else {
            // The shader says it is one; any lane that runs knows.
            self.put(b.index, INDEX);
            self.lanes(LANE, false);
            self.c.a.lowest(LANE, LANE);
            self.c.a.load(D, VIEW, area(INDEX).by(LANE, 2));
        }
        self.view(b.table);
    }

    /// `BASE` and `COUNT` of a place that all lanes share. Changes `VIEW`, `T`,
    /// `LANE`.
    fn shared(&mut self, p: &Place, write: bool) {
        match p {
            Place::View(b) => {
                self.view_of_all(b);
                self.buffer(write);
            }
            Place::Root(n) => {
                let a = &mut self.c.a;
                a.load(Q, BASE, at(ROOT, 4 * *n as i32));
                a.imm(COUNT, i32::MAX as u64);
                a.imm(T, 0);
                a.test(Q, BASE, BASE);
                a.mov_if(If::Zero, D, COUNT, T);
            }
            Place::Shared => {
                self.c.a.load(Q, BASE, at(CALL, field(offset_of!(Call, shared))));
                self.c.a.imm(COUNT, (self.c.s.shared / 4).into());
            }
            Place::Scratch => {
                self.c.a.load(Q, BASE, at(CALL, field(offset_of!(Call, scratch))));
                self.c.a.imm(COUNT, (self.c.s.scratch / 4).into());
            }
        }
    }

    /// Writes code that runs for each lane in `LEFT`, in their order.
    fn each_lane(&mut self, body: impl FnOnce(&mut Self)) {
        let (again, end) = (self.c.a.label(), self.c.a.label());
        self.c.a.test(D, LEFT, LEFT);
        self.c.a.jump_if(If::Zero, end);
        self.c.a.here(again);
        self.c.a.lowest(LANE, LEFT);
        body(self);
        self.c.a.clear_lowest(LEFT, LEFT);
        self.c.a.jump_if(If::NotZero, again);
        self.c.a.here(end);
    }

    /// In a lane: its own `BASE` and `COUNT` if the place differs, then `WORD`.
    fn lane_place(&mut self, p: &Place, write: bool) {
        match p {
            Place::View(b) if !self.common(p) => {
                self.c.a.load(D, VIEW, area(INDEX).by(LANE, 2));
                self.view(b.table);
                self.buffer(write);
            }
            Place::Scratch => {
                self.c.a.mul_imm(D, BASE, LANE, self.c.s.scratch as i32);
                self.c.a.alu(Alu::Add, Q, BASE, at(CALL, field(offset_of!(Call, scratch))));
            }
            _ => {}
        }
        self.c.a.load(D, WORD, area(OFFSET).by(LANE, 2));
        self.c.a.shift_imm(Shift::Right, D, WORD, 2);
    }

    /// What lies in memory for the lanes one by one, before the loop.
    fn lanes_ready(&mut self, p: &Place, offset: Value, write: bool) {
        self.put(offset, OFFSET);
        if self.common(p) || *p == Place::Scratch {
            self.shared(p, write);
        } else if let Place::View(b) = p {
            self.put(b.index, INDEX);
        }
    }

    pub fn load(&mut self, i: &Inst, from: &Place, offset: Value) {
        let made: [Value; 4] = core::array::from_fn(|k| Value(i.first.0 + k as u32));
        let made = &made[..i.count.into()];
        if !self.common(from) && *from != Place::Scratch {
            return self.load_apart(made, from, offset);
        }
        self.shared(from, false);
        if self.c.facts(offset).uniform && *from != Place::Scratch {
            // One word for all; a word outside is read from a zero.
            self.scalar(WORD, offset);
            let zero = self.c.a.all(0);
            self.c.a.shift_imm(Shift::Right, D, WORD, 2);
            self.c.a.lea(U, zero);
            for (k, &v) in made.iter().enumerate() {
                let e = self.c.ent(v);
                if !self.c.lives(e) {
                    continue;
                }
                let y = self.c.fresh(e);
                let a = &mut self.c.a;
                a.lea(T, at(WORD, k as i32));
                a.alu(Alu::Cmp, D, T, COUNT);
                a.lea(T, at(BASE, 4 * k as i32).by(WORD, 2));
                a.mov_if(If::NotBelow, Q, T, U);
                a.rm(VBROADCASTSS, y, at(T, 0));
            }
            return;
        }
        let words = self.words(from, offset);
        let running = self.c.m(self.running());
        let live = |c: &Code, k: usize| made.get(k).is_some_and(|&v| c.lives(c.ent(v)));
        // Three are read as four.
        let regs = made.len().next_power_of_two();
        let to: Vec<Y> = (0..regs).map(|k| if live(&self.c, k) { self.c.fresh(self.c.ent(made[k])) } else { self.c.temp() }).collect();
        let (slow, end) = (self.c.a.label(), self.c.a.label());
        if regs > 1 {
            words.every(&mut self.c.a, regs as u32 - 1, Some(running), slow);
            Self::load_whole(&mut self.c.a, &to, words.t);
            self.c.a.jump(end);
        }
        self.c.a.here(slow);
        for (k, &y) in to.iter().enumerate() {
            if !live(&self.c, k) {
                continue;
            }
            words.inside(&mut self.c.a, k as u32);
            if matches!(from, Place::Root(_)) {
                // An address has no end: lanes that do not run stay away.
                self.c.a.rvm(VANDPS, words.t, words.t, running);
            }
            self.c.word(y, 0);
            self.c.a.gather(y, at(BASE, 4 * k as i32).lanes(words.start, 2), words.t);
        }
        self.c.a.here(end);
    }

    /// The offsets of a place with one `BASE` and `COUNT`, in words.
    fn words(&mut self, p: &Place, offset: Value) -> Words {
        let from = self.c.y(self.c.ent(offset));
        let (at, count, t) = (self.c.temp(), self.c.temp(), self.c.temp());
        self.c.a.shift(VPSRLD, at, from, 2);
        self.c.a.rm(VMOVD, count, COUNT);
        self.c.a.rm(VBROADCASTSS, count, count);
        let mut start = at;
        if *p == Place::Scratch {
            let step = self.c.s.scratch / 4;
            start = self.c.temp();
            let steps = self.c.a.data(core::array::from_fn(|i| i as u32 * step));
            self.c.a.rvm(VPADDD, start, at, steps);
        }
        Words { at, start, count, t }
    }

    /// Two or four words of each lane, from where the area says: read together,
    /// then turned. Several times as fast as gathers.
    fn load_whole(a: &mut Asm, to: &[Y], t: Y) {
        if let &[x, y] = to {
            for (d, i) in [(x, 0), (y, 2)] {
                for (d, i) in [(d, i), (t, i + 4)] {
                    let m = lane(a, i);
                    a.rm(VMOVSD, d, m);
                    let m = lane(a, i + 1);
                    a.rvm(VMOVHPS, d, d, m);
                }
                a.rvmi(VINSERTF128, d, d, t, 1);
            }
            a.rvmi(VSHUFPS, t, x, y, 0xdd);
            a.rvmi(VSHUFPS, x, x, y, 0x88);
            return a.rm(VMOVAPS, y, t);
        }
        for (&d, i) in to.iter().zip(0..) {
            let m = lane(a, i);
            a.rm(XMM_LOADU, d, m);
            let m = lane(a, i + 4);
            a.rvmi(VINSERTF128, d, d, m, 1);
        }
        let &[x, y, z, w] = to else { unreachable!("two or four") };
        a.rvm(VUNPCKLPS, t, x, y);
        a.rvm(VUNPCKHPS, y, x, y);
        a.rvm(VUNPCKLPS, x, z, w);
        a.rvm(VUNPCKHPS, w, z, w);
        a.rvmi(VSHUFPS, z, y, w, 0x44);
        a.rvmi(VSHUFPS, w, y, w, 0xee);
        a.rvmi(VSHUFPS, y, t, x, 0xee);
        a.rvmi(VSHUFPS, x, t, x, 0x44);
    }

    /// Each lane from its own view.
    fn load_apart(&mut self, made: &[Value], from: &Place, offset: Value) {
        self.lanes_ready(from, offset, false);
        let zero = self.c.temp();
        self.c.word(zero, 0);
        for k in 0..made.len() {
            self.c.a.mr(VMOVAPS_OUT, area(OUT + k as i32), zero);
        }
        self.lanes(LEFT, false);
        self.each_lane(|f| {
            f.lane_place(from, false);
            for k in 0..made.len() as i32 {
                let a = &mut f.c.a;
                let skip = a.label();
                a.lea(T, at(WORD, k));
                a.alu(Alu::Cmp, D, T, COUNT);
                a.jump_if(If::NotBelow, skip);
                a.load(D, T, at(BASE, 4 * k).by(WORD, 2));
                a.store(D, area(OUT + k).by(LANE, 2), T);
                a.here(skip);
            }
        });
        for (k, &v) in made.iter().enumerate() {
            self.result(v, OUT + k as i32);
        }
    }

    /// Loads what lies in the area for a new value.
    pub fn result(&mut self, v: Value, k: i32) {
        for h in 0..=u32::from(wide(self.of(v))) {
            let e = self.c.ent(v) + h;
            if self.c.lives(e) {
                let y = self.c.fresh(e);
                self.c.a.rm(VMOVAPS, y, area(k + h as i32));
                self.c.unpin(&[y]);
            }
        }
    }

    pub fn store(&mut self, to: &Place, offset: Value, values: &[Value]) {
        self.lanes_ready(to, offset, true);
        for (k, &v) in values.iter().enumerate() {
            self.put(v, VALUES + k as i32);
        }
        // A helper writes its own scratch.
        self.lanes(LEFT, *to != Place::Scratch);
        let end = self.c.a.label();
        if values.len() == 4 && (self.common(to) || *to == Place::Scratch) {
            let words = self.words(to, offset);
            let turned = [self.c.temp(), self.c.temp(), self.c.temp(), self.c.temp()];
            let a = &mut self.c.a;
            let slow = a.label();
            a.alu_imm(Alu::Cmp, D, LEFT, 0xff);
            a.jump_if(If::NotZero, slow);
            words.every(a, 3, None, slow);
            Self::store_whole(a, turned, words.t);
            a.jump(end);
            a.here(slow);
        }
        self.each_lane(|f| {
            f.lane_place(to, true);
            for k in 0..values.len() as i32 {
                let a = &mut f.c.a;
                let skip = a.label();
                a.lea(T, at(WORD, k));
                a.alu(Alu::Cmp, D, T, COUNT);
                a.jump_if(If::NotBelow, skip);
                a.load(D, T, area(VALUES + k).by(LANE, 2));
                a.store(D, at(BASE, 4 * k).by(WORD, 2), T);
                a.here(skip);
            }
        });
        self.c.a.here(end);
    }

    /// The four values in the area, turned and stored lane after lane.
    fn store_whole(a: &mut Asm, [p, q, r, s]: [Y; 4], t: Y) {
        let of = |k: i32| area(VALUES + k);
        a.rm(VMOVAPS, q, of(0));
        a.rm(VMOVAPS, s, of(2));
        a.rvm(VUNPCKLPS, p, q, of(1));
        a.rvm(VUNPCKHPS, q, q, of(1));
        a.rvm(VUNPCKLPS, r, s, of(3));
        a.rvm(VUNPCKHPS, s, s, of(3));
        a.rvmi(VSHUFPS, t, p, r, 0x44);
        a.rvmi(VSHUFPS, p, p, r, 0xee);
        a.rvmi(VSHUFPS, r, q, s, 0x44);
        a.rvmi(VSHUFPS, s, q, s, 0xee);
        for (y, i) in [t, p, r, s].into_iter().zip(0..) {
            let m = lane(a, i);
            a.mr(XMM_STOREU, m, y);
        }
        for (y, i) in [t, p, r, s].into_iter().zip(4..) {
            let m = lane(a, i);
            a.mri(VEXTRACTF128, m, y, 1);
        }
    }

    /// One addition for all lanes in `LEFT`, of `T` for each. `d` is what
    /// every lane would have found (or left, with `after`) one by one.
    fn add_once(&mut self, lock: bool, to: Mem, d: Value, after: bool) {
        let live = self.c.lives(self.c.ent(d));
        // All that needs a register, before anything is jumped over.
        let (before, by, mask) = if live { (self.c.temp(), self.c.temp(), self.c.temp()) } else { (Y(0), Y(0), Y(0)) };
        let a = &mut self.c.a;
        let end = a.label();
        a.test(D, LEFT, LEFT);
        a.jump_if(If::Zero, end);
        a.count_bits(LANE, LEFT);
        a.mul(D, LANE, T);
        a.exchange_add(lock, D, to, LANE);
        if live {
            // A byte for each lane; times ones, each is the sum of those below.
            a.imm(U, 0x0101_0101_0101_0101);
            a.deposit(LEFT, LEFT, U);
            a.rm(VMOVQ, mask, LEFT);
            a.rm(VPMOVZXBD, mask, mask);
            if !after {
                a.shift_imm(Shift::Left, Q, U, 8);
            }
            a.mul(Q, LEFT, U);
            a.rm(VMOVQ, before, LEFT);
            a.rm(VPMOVZXBD, before, before);
            a.rm(VMOVD, by, T);
            a.rm(VBROADCASTSS, by, by);
            a.rvm(VPMULLD, before, before, by);
            a.rm(VMOVD, by, LANE);
            a.rm(VBROADCASTSS, by, by);
            a.rvm(VPADDD, before, before, by);
            a.rvm(VPMULLD, before, before, mask);
            a.mr(VMOVAPS_OUT, area(OUT), before);
        }
        a.here(end);
    }

    pub fn atomic(&mut self, op: AtomicOp, on: &Place, offset: Value, value: Value, compare: Option<Value>, d: Value) {
        let long = wide(self.of(value));
        let size = if long { Q } else { D };
        if op == AtomicOp::Add && !long && self.common(on) && self.c.facts(offset).uniform && self.c.facts(value).uniform {
            self.nothing_yet(d);
            self.shared(on, true);
            self.scalar(WORD, offset);
            self.scalar(T, value);
            self.lanes(LEFT, true);
            let a = &mut self.c.a;
            a.shift_imm(Shift::Right, D, WORD, 2);
            a.imm(U, 0);
            a.alu(Alu::Cmp, D, WORD, COUNT);
            a.mov_if(If::NotBelow, D, LEFT, U);
            self.add_once(*on != Place::Shared, at(BASE, 0).by(WORD, 2), d, false);
            return self.result(d, OUT);
        }
        self.lanes_ready(on, offset, true);
        self.put(value, VALUES);
        if let Some(v) = compare {
            self.put(v, COMPARE);
        }
        self.nothing_yet(d);
        // A group's threads take turns, so its memory needs no lock.
        let lock = *on != Place::Shared;
        self.lanes(LEFT, true);
        self.each_lane(|f| {
            f.lane_place(on, true);
            let a = &mut f.c.a;
            let skip = a.label();
            let to = at(BASE, 0).by(WORD, 2);
            if long {
                // Two words, both inside, at a multiple of 8.
                a.alu_imm(Alu::And, D, WORD, -2);
                a.lea(T, at(WORD, 1));
                a.alu(Alu::Cmp, D, T, COUNT);
                a.jump_if(If::NotBelow, skip);
                a.lea(T, to);
                a.alu_imm(Alu::And, D, T, 7);
                a.jump_if(If::NotZero, skip);
            } else {
                a.alu(Alu::Cmp, D, WORD, COUNT);
                a.jump_if(If::NotBelow, skip);
            }
            let each = if long { 3 } else { 2 };
            a.load(size, T, area(VALUES).by(LANE, each));
            match op {
                AtomicOp::Add => a.exchange_add(lock, size, to, T),
                AtomicOp::Swap => a.exchange(size, to, T),
                _ => {
                    // The exchange compares with rax, where the lanes are.
                    a.store(D, area(KEPT), LEFT);
                    if op == AtomicOp::CompareSwap {
                        a.load(size, RAX, area(COMPARE).by(LANE, each));
                        a.compare_exchange(lock, size, to, T);
                    } else {
                        let again = a.label();
                        a.load(size, RAX, to);
                        a.here(again);
                        a.load(size, U, RAX);
                        let other = |a: &mut Asm, on| {
                            a.alu(Alu::Cmp, size, U, T);
                            a.mov_if(on, size, U, T);
                        };
                        match op {
                            AtomicOp::And => a.alu(Alu::And, size, U, T),
                            AtomicOp::Or => a.alu(Alu::Or, size, U, T),
                            AtomicOp::Xor => a.alu(Alu::Xor, size, U, T),
                            AtomicOp::Min => other(a, If::Greater),
                            AtomicOp::Max => other(a, If::Less),
                            AtomicOp::MinU => other(a, If::Above),
                            _ => other(a, If::Below),
                        }
                        a.compare_exchange(lock, size, to, U);
                        a.jump_if(If::NotZero, again);
                    }
                    a.load(size, T, RAX);
                    a.load(D, LEFT, area(KEPT));
                }
            }
            a.store(size, area(OUT).by(LANE, each), T);
            a.here(skip);
        });
        self.result(d, OUT);
    }

    /// Zeros where a result will be, for lanes that get none.
    fn nothing_yet(&mut self, d: Value) {
        let zero = self.c.temp();
        self.c.word(zero, 0);
        for h in 0..=i32::from(wide(self.of(d))) {
            self.c.a.mr(VMOVAPS_OUT, area(OUT + h), zero);
        }
        self.c.drop_temp(zero);
    }

    /// The counter of the view in `VIEW`: `BASE`, 0 if it has none that may be
    /// written. Changes `T`.
    fn counter_of(&mut self) {
        let a = &mut self.c.a;
        let of = |offset| at(VIEW, field(offset));
        a.load_byte(T, of(offset_of!(SoftView, dimension)));
        a.load(Q, BASE, of(offset_of!(SoftView, counter)));
        a.alu_imm(Alu::Cmp, D, T, BUFFER);
        a.imm(T, 0);
        a.mov_if(If::NotZero, Q, BASE, T);
        a.alu_imm(Alu::Cmp, D, of(offset_of!(SoftView, write)), 0);
        a.mov_if(If::Zero, Q, BASE, T);
        a.test(Q, BASE, BASE);
    }

    /// Up gives what was there, down what is there then.
    pub fn counter(&mut self, view: &Bound, add: bool, d: Value) {
        let by = if add { 1 } else { u32::MAX.into() };
        self.nothing_yet(d);
        if self.common(&Place::View(*view)) {
            self.view_of_all(view);
            self.lanes(LEFT, true);
            self.counter_of();
            self.c.a.mov_if(If::Zero, D, LEFT, T);
            self.c.a.imm(T, by);
            self.add_once(true, at(BASE, 0), d, !add);
            return self.result(d, OUT);
        }
        self.put(view.index, INDEX);
        self.lanes(LEFT, true);
        self.each_lane(|f| {
            f.c.a.load(D, VIEW, area(INDEX).by(LANE, 2));
            f.view(view.table);
            f.counter_of();
            let a = &mut f.c.a;
            let skip = a.label();
            a.jump_if(If::Zero, skip);
            a.imm(T, by);
            a.exchange_add(true, D, at(BASE, 0), T);
            if !add {
                a.alu_imm(Alu::Sub, D, T, 1);
            }
            a.store(D, area(OUT).by(LANE, 2), T);
            a.here(skip);
        });
        self.result(d, OUT);
    }

    /// Word `k` of the vertex or control point each lane names: `slots` slots
    /// for each of `count`, where the field `list` of the call says.
    pub fn corner(&mut self, (list, slots, count): (usize, usize, u32), which: Value, k: u32, d: Value) {
        let (e, k) = (self.c.ent(d), 32 * k as i32);
        let stride = slots as u32 * 4 * LANES as u32; // in words
        if let Some(n) = self.c.facts(which).constant {
            if n >= count.into() {
                return self.c.home(e, Home::Word(0));
            }
            let y = self.c.fresh(e);
            self.c.a.load(Q, BASE, at(CALL, field(list)));
            return self.c.a.rm(VMOVUPS, y, at(BASE, 4 * n as i32 * stride as i32 + k));
        }
        let (which, running) = (self.c.y(self.c.ent(which)), self.c.m(self.running()));
        let (index, mask) = (self.c.temp(), self.c.temp());
        let a = &mut self.c.a;
        let (most, stride, numbers) = (a.all(count - 1), a.all(stride), a.data(core::array::from_fn(|i| i as u32)));
        a.rvm(VPMINUD, mask, which, most);
        a.rvm(VPCMPEQD, mask, mask, which);
        a.rvm(VANDPS, mask, mask, running);
        a.rvm(VPMULLD, index, which, stride);
        a.rvm(VPADDD, index, index, numbers);
        a.load(Q, BASE, at(CALL, field(list)));
        let y = self.c.temp();
        self.c.word(y, 0);
        self.c.a.gather(y, at(BASE, k).lanes(index, 2), mask);
        self.c.name(e, y);
    }
}
