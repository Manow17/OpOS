//! Buffers, addresses, the memory a group shares and each lane's own.
//!
//! A view's surface looks after its bounds itself, word by word. The memory a
//! group shares would wrap around instead, and a lane's own lies beside the next
//! lane's, so these two are checked here.

use crate::STATE_COUNTER;
use crate::code::{Arg, Step, flag, test};
use crate::message::{BINDLESS, DATA1, SHARED, STATELESS};
use crate::select::{Known, Select};
use alloc::vec::Vec;
use opos_shader::*;
use opos_xe_isa::{Desc, Num, Opcode};

const U: Num = Num::Ud;

/// The numbers of atomics. Of a comparing one the first operand is what to
/// compare with.
pub fn number(op: AtomicOp) -> u32 {
    match op {
        AtomicOp::And => 1,
        AtomicOp::Or => 2,
        AtomicOp::Xor => 3,
        AtomicOp::Swap => 4,
        AtomicOp::Add => 7,
        AtomicOp::Max => 0xa,
        AtomicOp::Min => 0xb,
        AtomicOp::MaxU => 0xc,
        AtomicOp::MinU => 0xd,
        AtomicOp::CompareSwap => 0xe,
    }
}

/// A bit for each of four words a message leaves out.
fn without(count: u8) -> u32 {
    0xf << count & 0xf
}

impl Select<'_> {
    /// A byte offset without its two lowest bits.
    fn whole_words(&mut self, at: Value) -> Arg {
        let a = self.get(at).of(U);
        match a.imm() {
            Some(n) => Arg::ud(n & !3),
            None if self.words[at.0 as usize] => a,
            None => self.op(Opcode::And, U, &[a, Arg::ud(!3)]),
        }
    }

    pub fn load(&mut self, from: &Place, at: Value, count: u8) -> Vec<Arg> {
        let at = self.whole_words(at);
        let (to, words) = self.room(count);
        match from {
            Place::View(b) => {
                let slot = self.view(b);
                self.for_each_slot(&[slot], &words, &mut |c, view, some| c.untyped(1, BINDLESS, Some(view[0]), at, &[], without(count), count, Some(to), some));
            }
            Place::Root(n) => {
                let (low, high, there) = self.address(*n, at);
                self.empty(&words);
                self.long(0x11, low, high, &[], count, Some(to), Some(there));
            }
            Place::Shared | Place::Scratch => self.own(from, at, &words, false),
        }
        words
    }

    pub fn store(&mut self, to: &Place, at: Value, values: &[Value]) {
        let at = self.whole_words(at);
        let words: Vec<Arg> = values.iter().map(|&v| self.get(v).of(U)).collect();
        let (count, alive) = (words.len() as u8, self.alive());
        match to {
            Place::View(b) => {
                let slot = self.view(b);
                self.for_each_slot(&[slot], &[], &mut |c, view, some| {
                    let some = c.also(some, alive);
                    c.untyped(9, BINDLESS, Some(view[0]), at, &words, without(count), 0, None, some);
                });
            }
            Place::Root(n) => {
                let (low, high, there) = self.address(*n, at);
                let some = self.also(Some(there), alive);
                self.long(0x19, low, high, &words, 0, None, some);
            }
            Place::Shared | Place::Scratch => self.own(to, at, &words, true),
        }
    }

    pub fn atomic(&mut self, op: AtomicOp, on: &Place, at: Value, value: Value, compare: Option<Value>) -> Vec<Arg> {
        let at = self.whole_words(at);
        let data: Vec<Arg> = compare.into_iter().chain([value]).map(|v| self.get(v).of(U)).collect();
        let (to, words) = self.room(1);
        let (alive, op) = (self.alive(), number(op));
        self.empty(&words);
        match on {
            Place::View(b) => {
                let slot = self.view(b);
                self.for_each_slot(&[slot], &words, &mut |c, view, some| {
                    let some = c.also(some, alive);
                    c.untyped(2, BINDLESS, Some(view[0]), at, &data, op, 1, Some(to), some);
                });
            }
            Place::Root(n) => {
                let (low, high, there) = self.address(*n, at);
                let some = self.also(Some(there), alive);
                self.eights(|c, first| c.long_eight(0x12, op, first, 8, low, high, &data, 1, Some(to), some));
            }
            Place::Shared | Place::Scratch => {
                if let Some((at, some)) = self.inside(at, 0, self.s.shared) {
                    let some = self.also(some, alive);
                    self.untyped(2, SHARED, None, at, &data, op, 1, Some(to), some);
                }
            }
        }
        words
    }

    /// One up gives the old number, one down the new.
    pub fn counter(&mut self, view: &Bound, add: bool) -> Vec<Arg> {
        let (to, words) = self.room(1);
        self.empty(&words);
        let slot = self.view(view);
        let state = self.states(STATE_COUNTER, 3, slot);
        let any = self.op(Opcode::Or, U, &state[..2]);
        self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(U)).from(&[any, Arg::ud(0)]).test(test::UNEQUAL, flag::SOME));
        let word = self.op(Opcode::Shr, U, &[state[2], Arg::ud(18)]);
        let byte = self.op(Opcode::Shl, U, &[word, Arg::ud(2)]);
        let low = self.op(Opcode::Or, U, &[state[0], byte]);
        let some = self.also(Some(flag::SOME), self.alive());
        let by = Arg::ud(if add { 1 } else { u32::MAX });
        self.eights(|c, first| c.long_eight(0x12, number(AtomicOp::Add), first, 8, low, state[1], &[by], 1, Some(to), some));
        if let Some(f) = some.filter(|_| !add) {
            self.into_when(f, false, words[0], Opcode::Add, &[words[0], by]);
        }
        words
    }

    /// A message to memory by bytes: 1 reads, 9 writes, 2 is an atomic. `how`:
    /// the words left out, or the atomic's number.
    #[allow(clippy::too_many_arguments)]
    fn untyped(&mut self, kind: u32, table: u32, view: Option<Arg>, at: Arg, data: &[Arg], how: u32, count: u8, to: Option<Arg>, some: Option<u8>) {
        let lanes = self.lanes;
        let (address, first) = self.pack(&[at], lanes, 0);
        let mut src = Vec::from([address]);
        let mut second = 0;
        if !data.is_empty() {
            let (data, size) = self.pack(data, lanes, 0);
            src.push(data);
            second = size;
        }
        let extended = view.map_or(Desc::Imm(0), |v| self.bindless(v, DATA1, second));
        let width = match (kind, lanes) {
            (2, 16) => 0,
            (2, _) => 1,
            (_, 16) => 1,
            _ => 2,
        };
        let back = if kind == 2 { 1 << 13 } else { 0 };
        let descriptor = kind << 14 | back | width << 12 | how << 8 | table;
        let step = Step::send(DATA1, lanes, descriptor, extended, [first, second], count * (lanes / 8)).from(&src).within(some);
        let step = if let Some(to) = to { step.to(to) } else { step };
        self.put(if kind == 1 { step } else { step.lasting() });
    }

    /// Where an address in the root and an offset lead, and the flag of the lanes
    /// that may go there: none if the address is 0.
    fn address(&mut self, n: u32, at: Arg) -> (Arg, Arg, u8) {
        let base = [self.came.root(n), self.came.root(n + 1)];
        let any = self.new_one(U);
        self.put(Step::new(Opcode::Or, 1).all().to(any).from(&base));
        self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(U)).from(&[any, Arg::ud(0)]).test(test::UNEQUAL, flag::SOME));
        let low = self.sum(U, base[0], at);
        let carry = self.compare(test::LESS, U, low, base[0]);
        let high = self.sum(U, carry.neg(), base[1]);
        (low, high, flag::SOME)
    }

    /// Reads (0x11) or writes (0x19) words at addresses of 64 bits.
    #[allow(clippy::too_many_arguments)]
    pub fn long(&mut self, kind: u32, low: Arg, high: Arg, data: &[Arg], count: u8, to: Option<Arg>, some: Option<u8>) {
        let words = if data.is_empty() { count } else { data.len() as u8 };
        self.long_eight(kind, without(words), 0, self.lanes, low, high, data, count, to, some);
    }

    #[allow(clippy::too_many_arguments)]
    fn long_eight(&mut self, kind: u32, how: u32, first: u8, width: u8, low: Arg, high: Arg, data: &[Arg], count: u8, to: Option<Arg>, some: Option<u8>) {
        let size = width / 4;
        let address = Arg::each(self.code.group(size), 0, U);
        for quad in 0..width / 4 {
            let lane = first + quad * 4;
            for (k, half) in [low, high].into_iter().enumerate() {
                let to = address.skip(u16::from(quad) * 32 + k as u16 * 4).region(8, 4, 2);
                let from = if half.is_each() { half.from_lane(lane).region(4, 4, 1) } else { half };
                self.put(Step::new(Opcode::Mov, 4).first(lane).to(to).from(&[from]));
            }
        }
        let mut src = Vec::from([address]);
        let mut second = 0;
        if !data.is_empty() {
            let (data, size) = self.pack(data, width, first);
            src.push(data);
            second = size;
        }
        let how = match (kind, width) {
            (0x12, _) => 1 << 13 | how << 8,
            (_, 16) => 1 << 12 | how << 8,
            _ => 2 << 12 | how << 8,
        };
        let step = Step::send(DATA1, width, kind << 14 | how | STATELESS, Desc::Imm(0), [size, second], count * (width / 8)).first(first).from(&src).within(some);
        let step = if let Some(to) = to { step.to(to.from_lane(first)) } else { step };
        self.put(if kind == 0x11 { step } else { step.lasting() });
    }

    /// Word `k` from `at` on of `size` bytes: its offset and the lanes for which
    /// it is inside, if it can be.
    fn inside(&mut self, at: Arg, k: u32, size: u32) -> Option<(Arg, Option<u8>)> {
        let room = size.checked_sub(4 * k).filter(|&r| r >= 4)?;
        if let Some(n) = at.imm() {
            return (n < room).then(|| (Arg::ud(n + 4 * k), None));
        }
        self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(U)).from(&[at, Arg::ud(room)]).test(test::LESS, flag::SOME));
        Some((if k == 0 { at } else { self.op(Opcode::Add, U, &[at, Arg::ud(4 * k)]) }, Some(flag::SOME)))
    }

    /// Reads or writes shared memory or a lane's own.
    fn own(&mut self, place: &Place, at: Arg, words: &[Arg], write: bool) {
        let shared = *place == Place::Shared;
        let (size, table) = if shared { (self.s.shared, SHARED) } else { (self.s.scratch, STATELESS) };
        let kind = if write { 9 } else { 1 };
        for (k, &w) in words.iter().enumerate() {
            let inside = self.inside(at, k as u32, size);
            if !write && !matches!(inside, Some((_, None))) {
                self.empty(&[w]);
            }
            let Some((mut at, some)) = inside else { continue };
            if !shared {
                let base = self.lane_memory();
                at = self.sum(U, base, at);
            }
            let (data, to, count): (&[Arg], _, _) = if write { (&[w], None, 0) } else { (&[], Some(w), 1) };
            self.untyped(kind, table, None, at, data, without(1), count, to, some);
        }
    }

    /// Where each lane's own memory begins: the thread's, then lane by lane.
    fn lane_memory(&mut self) -> Arg {
        if let Some([a, _]) = self.known(Known::Scratch) {
            return a;
        }
        let lane = self.lane_numbers();
        let start = self.new_one(U);
        let header = Arg::one(self.came.header, 20, U);
        self.put(Step::new(Opcode::And, 1).all().to(start).from(&[header, Arg::ud(!1023)]));
        let r = self.binary_int(Bin::Mul, lane, Arg::ud(self.s.scratch));
        let r = self.op(Opcode::Add, U, &[r.of(U), start]);
        self.known.push((Known::Scratch, [r, Arg::ud(0)]));
        r
    }
}
