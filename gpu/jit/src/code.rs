//! Registers and places in memory while code is written.
//!
//! Every [`Ent`] is in a register, in its home in memory, or in both. A home
//! is a slot of the frame, or something that holds the lanes anyway: an input,
//! a system value, a constant. Registers are given out as the code is written;
//! when none is free, the ent whose next use is furthest away goes home.
//!
//! Where two ways meet, both must leave everything where the other does. The
//! state before a branch is kept ([`State`]) and brought back at its end.

use crate::asm::*;
use crate::plan::{Ent, Facts, NONE, Plan};
use alloc::vec::Vec;
use opos_shader::{Shader, Value};

// The frame, from rsp up.
pub const MXCSR_CALLER: i32 = 96; // below: 32 bytes for a callee, and its stack arguments
pub const MXCSR_F32: i32 = 100;
pub const MXCSR_F64: i32 = 104;
pub const LIVE: i32 = 128; // the lanes that run, as a mask
pub const WRITES: i32 = 160; // of those, the ones whose writes count
pub const SAVED: i32 = 192; // xmm6 to xmm15
pub const AREA: i32 = 352; // what lies in memory for a while: arguments, lanes one by one
pub const AREA_LANES: i32 = 17;
const SLOTS: i32 = AREA + 32 * AREA_LANES;
/// The largest frame. The software GPU runs each bundle of a group on a stack
/// of 64 KiB, which what is called from here needs too.
const FRAME: i32 = 32 << 10;

/// Denormals count as zero, going in and coming out; or they do not. The flags
/// of all exceptions are set: raising one takes the processor 100 cycles.
pub const FLUSH: u32 = 0x9fff;
pub const KEEP: u32 = 0x1fbf;

pub const CALL: R = RBX;
pub const INPUTS: R = RSI;
pub const OUTPUTS: R = RDI;
pub const ROOT: R = R12;
pub const SYSTEM: R = R13;
pub const VIEWS: R = R14;

const NO: u8 = u8::MAX;
const ALL: u16 = u16::MAX;

/// Where an ent lies when it is in no register.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Home {
    Slot(u32), // NONE: not given yet
    At(Mem),
    /// One word in memory, the same for all lanes.
    Spread(Mem),
    Word(u32),
    Pair(u64),
}

#[derive(Clone, Copy)]
struct Place {
    reg: u8,
    home: Home,
    valid: bool, // the home holds what the register does
    last: u32,   // use
    next: u32,   // index of the next use in the plan's list
    before: u8,  // the register it had
}

/// What was in the registers; `valid` by register.
#[derive(Clone, Copy)]
pub struct State {
    regs: [Ent; 16],
    valid: u16,
}

impl State {
    pub fn without(self, e: Ent) -> State {
        State { regs: self.regs.map(|r| if r == e { NONE } else { r }), ..self }
    }
    pub fn valid(&self) -> u16 {
        self.valid
    }
    pub fn with_valid(self, valid: u16) -> State {
        State { valid, ..self }
    }
}

pub struct Code<'a> {
    pub s: &'a Shader,
    pub plan: &'a Plan,
    pub a: Asm,
    pub at: u32, // the instruction being written
    places: Vec<Place>,
    ending: Vec<(u32, Ent)>, // by last use
    ended: usize,
    regs: [Ent; 16],
    pins: u16,  // what the instruction being written needs
    temps: u16, // registers it uses for itself
    used: u16,  // ever
    free: Vec<u32>,
    slots: u32,
    masks: Vec<Ent>, // ents to use again
    keeps: bool,     // mxcsr is KEEP
}

fn each(mut set: u16) -> impl Iterator<Item = u8> {
    core::iter::from_fn(move || {
        let i = set.trailing_zeros() as u8;
        set &= set.wrapping_sub(1);
        (i < 16).then_some(i)
    })
}

impl<'a> Code<'a> {
    pub fn new(s: &'a Shader, plan: &'a Plan) -> Code<'a> {
        let places: Vec<_> = (0..plan.count).map(|e| Place { reg: NO, home: Home::Slot(NONE), valid: false, last: plan.last(e), next: 0, before: NO }).collect();
        let mut ending: Vec<_> = places.iter().enumerate().map(|(e, p)| (p.last, e as Ent)).collect();
        ending.sort_unstable();
        Code { s, plan, a: Asm::default(), at: 0, places, ending, ended: 0, regs: [NONE; 16], pins: 0, temps: 0, used: 0, free: Vec::new(), slots: 0, masks: Vec::new(), keeps: false }
    }

    pub fn ent(&self, v: Value) -> Ent {
        self.plan.ents[v.0 as usize]
    }
    pub fn facts(&self, v: Value) -> Facts {
        self.plan.facts[v.0 as usize]
    }
    fn p(&mut self, e: Ent) -> &mut Place {
        &mut self.places[e as usize]
    }

    /// Whether somebody still needs it after this instruction.
    pub fn lives(&self, e: Ent) -> bool {
        self.places[e as usize].last > self.at
    }

    /// Gives an ent a home that holds it from the start.
    pub fn home(&mut self, e: Ent, home: Home) {
        let p = self.p(e);
        (p.home, p.valid) = (home, true);
    }

    fn slot_at(slot: u32) -> Mem {
        at(RSP, SLOTS + 32 * slot as i32)
    }

    // ----------------------------------------------------------- registers ----

    fn occupied(&self) -> u16 {
        (0..16).fold(0, |m, r| m | u16::from(self.regs[r] != NONE) << r)
    }

    /// When it is used next; a mask, always soon.
    fn next(&mut self, e: Ent) -> u32 {
        let (now, plan) = (self.at, self.plan);
        if e >= plan.count {
            return now + 3;
        }
        let uses = plan.uses(e);
        let p = self.p(e);
        while uses.get(p.next as usize).is_some_and(|&u| u < now) {
            p.next += 1;
        }
        uses.get(p.next as usize).copied().unwrap_or(NONE)
    }

    /// A register that is free, or made so.
    fn room(&mut self, wish: u8) -> u8 {
        let busy = self.occupied() | self.temps | self.pins;
        let r = if wish != NO && busy >> wish & 1 == 0 {
            wish
        } else if busy != ALL {
            busy.trailing_ones() as u8
        } else {
            let held = self.occupied() & !self.temps & !self.pins;
            // Every instruction needs fewer registers than there are.
            let r = each(held).max_by_key(|&r| self.next(self.regs[usize::from(r)])).expect("a register to give up");
            self.evict(r);
            r
        };
        self.used |= 1 << r;
        r
    }

    fn give(&mut self, r: u8, e: Ent) {
        self.regs[usize::from(r)] = e;
        self.pins |= 1 << r;
        let p = self.p(e);
        (p.reg, p.before) = (r, r);
    }

    /// Writes a register home if that is not there yet.
    fn save(&mut self, e: Ent) {
        let p = self.places[e as usize];
        if p.valid || p.reg == NO {
            return;
        }
        let slot = match p.home {
            Home::Slot(NONE) => self.free.pop().unwrap_or_else(|| {
                self.slots += 1;
                self.slots - 1
            }),
            Home::Slot(n) => n,
            _ => unreachable!("other homes always hold what they should"),
        };
        self.home(e, Home::Slot(slot));
        self.a.mr(VMOVAPS_OUT, Self::slot_at(slot), Y(p.reg));
    }

    fn leave(&mut self, r: u8) {
        let e = core::mem::replace(&mut self.regs[usize::from(r)], NONE);
        if e != NONE {
            self.p(e).reg = NO;
        }
    }

    fn evict(&mut self, r: u8) {
        self.save(self.regs[usize::from(r)]);
        self.leave(r);
    }

    /// Loads what an ent's home holds into a register.
    fn fetch(&mut self, d: Y, e: Ent) {
        match self.places[e as usize].home {
            Home::Slot(n) => self.a.rm(VMOVAPS, d, Self::slot_at(n)),
            Home::At(m) => self.a.rm(VMOVUPS, d, m),
            Home::Spread(m) => self.a.rm(VBROADCASTSS, d, m),
            Home::Word(x) => self.word(d, x),
            Home::Pair(x) => {
                let m = self.pair(x);
                self.a.rm(VMOVUPS, d, m);
            }
        }
    }

    /// The same word in every lane of a register.
    pub fn word(&mut self, d: Y, x: u32) {
        match x {
            0 => self.a.rvm(VXORPS, d, d, d),
            u32::MAX => self.a.rvm(VPCMPEQD, d, d, d),
            _ => {
                let m = self.a.all(x);
                self.a.rm(VMOVUPS, d, m);
            }
        }
    }

    pub fn pair(&mut self, x: u64) -> Mem {
        let (low, high) = (x as u32, (x >> 32) as u32);
        self.a.data([low, high, low, high, low, high, low, high])
    }

    /// The register that holds an ent, for this instruction.
    pub fn y(&mut self, e: Ent) -> Y {
        let p = self.places[e as usize];
        let r = if p.reg != NO {
            p.reg
        } else {
            let r = self.room(p.before);
            self.fetch(Y(r), e);
            r
        };
        self.give(r, e);
        Y(r)
    }

    /// Its register, or its home if an instruction can read it there.
    pub fn m(&mut self, e: Ent) -> Rm {
        let p = self.places[e as usize];
        if p.reg == NO {
            match p.home {
                Home::Word(x) => return self.a.all(x).into(),
                Home::Pair(x) => return self.pair(x).into(),
                Home::Slot(n) => {
                    // Worth a register if it is used again and there is one.
                    if !self.lives(e) || self.occupied() | self.temps | self.pins == ALL {
                        return Self::slot_at(n).into();
                    }
                }
                Home::At(m) => {
                    if !self.lives(e) || self.occupied() | self.temps | self.pins == ALL {
                        return m.into();
                    }
                }
                Home::Spread(_) => {}
            }
        }
        self.y(e).into()
    }

    /// Whether an instruction would better read it from memory.
    pub fn outside(&self, e: Ent) -> bool {
        self.places[e as usize].reg == NO
    }

    /// This instruction has read it: if nobody else will, its register may
    /// be the result's. Not its slot, which may be read yet.
    pub fn done(&mut self, e: Ent) {
        let r = self.places[e as usize].reg;
        if r != NO && !self.lives(e) {
            self.leave(r);
            self.pins &= !(1 << r);
        }
    }

    /// A register to write a new ent into.
    pub fn fresh(&mut self, e: Ent) -> Y {
        let r = self.places[e as usize].reg;
        let r = if r != NO { r } else { self.room(NO) };
        self.give(r, e);
        self.changed(e);
        Y(r)
    }

    /// A register for this instruction alone.
    pub fn temp(&mut self) -> Y {
        let r = self.room(NO);
        self.temps |= 1 << r;
        Y(r)
    }

    /// A temporary that is no longer needed.
    pub fn drop_temp(&mut self, y: Y) {
        self.temps &= !(1 << y.0);
    }

    /// A temporary becomes a new ent's register.
    pub fn name(&mut self, e: Ent, y: Y) {
        self.drop_temp(y);
        self.leave(y.0);
        if self.places[e as usize].reg != NO {
            self.leave(self.places[e as usize].reg);
        }
        self.give(y.0, e);
        self.changed(e);
    }

    /// Only the register holds it now.
    fn changed(&mut self, e: Ent) {
        let p = self.p(e);
        p.valid = false;
        if !matches!(p.home, Home::Slot(_)) {
            p.home = Home::Slot(NONE);
        }
    }

    /// The register of an ent nobody needs after this instruction, which may
    /// write to it.
    pub fn take(&mut self, e: Ent) -> Option<Y> {
        let r = self.places[e as usize].reg;
        (r != NO && !self.lives(e)).then_some(Y(r))
    }

    /// A temporary that holds an ent and may be changed: its own register if
    /// nobody needs it any more, `others` of this instruction neither.
    pub fn copy(&mut self, e: Ent, others: &[Ent]) -> Y {
        if let Some(y) = self.take(e).filter(|_| !others.contains(&e)) {
            self.leave(y.0);
            self.pins &= !(1 << y.0);
            self.temps |= 1 << y.0;
            return y;
        }
        let from = self.places[e as usize];
        if from.reg != NO {
            self.pins |= 1 << from.reg;
        }
        let y = self.temp();
        if from.reg != NO { self.a.rm(VMOVAPS, y, Y(from.reg)) } else { self.fetch(y, e) }
        y
    }

    /// Ends an instruction: what nobody needs any more is given up.
    pub fn next_instruction(&mut self) {
        (self.pins, self.temps) = (0, 0);
        while let Some(&(_, e)) = self.ending.get(self.ended).filter(|x| x.0 <= self.at) {
            self.forget(e);
            self.ended += 1;
        }
        self.at += 1;
    }

    fn forget(&mut self, e: Ent) {
        let p = self.places[e as usize];
        if p.reg != NO {
            self.leave(p.reg);
        }
        if let Home::Slot(n) = p.home && n != NONE {
            self.free.push(n);
            self.p(e).home = Home::Slot(NONE);
        }
        self.p(e).valid = false;
    }

    // --------------------------------------------------------------- masks ----

    /// A mask of lanes: an ent of the flow's own, until [`Code::end_mask`].
    pub fn mask(&mut self) -> Ent {
        let place = Place { reg: NO, home: Home::Slot(NONE), valid: false, last: NONE, next: 0, before: NO };
        let e = self.masks.pop().unwrap_or(self.places.len() as Ent);
        if e as usize == self.places.len() {
            self.places.push(place);
        }
        self.places[e as usize] = place;
        e
    }

    pub fn end_mask(&mut self, e: Ent) {
        self.forget(e);
        self.p(e).last = 0;
        self.masks.push(e);
    }

    /// Sets the zero flag if a mask has no lane. Changes no register that holds
    /// an ent.
    pub fn any(&mut self, e: Ent) {
        let p = self.places[e as usize];
        if p.reg != NO {
            self.a.bits(RAX, Y(p.reg));
            return self.a.test(D, RAX, RAX);
        }
        let m = match p.home {
            Home::Slot(n) => Self::slot_at(n),
            Home::At(m) => m,
            _ => unreachable!("a mask is no constant"),
        };
        self.a.load(Q, RAX, m);
        (1..4).for_each(|k| self.a.alu(Alu::Or, Q, RAX, m.plus(8 * k)));
    }

    // ----------------------------------------------------- where ways meet ----

    /// Before a branch or loop that writes to `e`: it gets a place of its own,
    /// which both ways can keep. `again`: the code after this runs more than
    /// once, so the home counts for nothing while there is a register.
    pub fn own(&mut self, e: Ent, again: bool) {
        if !matches!(self.places[e as usize].home, Home::Slot(_)) {
            self.y(e);
            self.changed(e);
        }
        self.pins = 0;
        if again && self.places[e as usize].reg != NO {
            self.p(e).valid = false;
        }
    }

    /// Whether it lies where nothing may be written.
    pub fn is_fixed(&self, e: Ent) -> bool {
        matches!(self.places[e as usize].home, Home::At(_))
    }

    /// The instruction needs these registers no longer.
    pub fn unpin(&mut self, ys: &[Y]) {
        ys.iter().for_each(|y| self.pins &= !(1 << y.0));
    }

    pub fn state(&self) -> State {
        let valid = |r: usize| self.regs[r] != NONE && self.places[self.regs[r] as usize].valid;
        State { regs: self.regs, valid: (0..16).fold(0, |m, r| m | u16::from(valid(r)) << r) }
    }

    /// Goes on as if everything were as in `s`, but for what has ended.
    pub fn assume(&mut self, s: &State) {
        (0..16).for_each(|r| self.leave(r));
        for r in 0..16 {
            let e = s.regs[usize::from(r)];
            if e != NONE && self.places[e as usize].last >= self.at {
                self.regs[usize::from(r)] = e;
                let p = self.p(e);
                (p.reg, p.valid) = (r, s.valid >> r & 1 == 1);
            }
        }
    }

    /// Writes the code that makes everything as in `s`, and gives the registers
    /// whose homes hold the same.
    pub fn bring_back(&mut self, s: &State) -> u16 {
        self.flush(true);
        let at = |c: &Self, e: Ent| c.places[e as usize].last >= c.at;
        let wanted: [Ent; 16] = core::array::from_fn(|r| if s.regs[r] != NONE && at(self, s.regs[r]) { s.regs[r] } else { NONE });
        for r in 0..16 {
            let e = self.regs[r];
            if e != NONE && at(self, e) && !wanted.contains(&e) {
                self.save(e);
            }
        }
        // Registers first, from one whose place nobody needs any more.
        let mut from: [u8; 16] = core::array::from_fn(|r| if wanted[r] == NONE { NO } else { self.places[wanted[r] as usize].reg });
        loop {
            let moves = |r: &usize| from[*r] != NO && from[*r] != *r as u8;
            let Some(first) = (0..16).find(moves) else { break };
            match (0..16).filter(moves).find(|&r| !(0..16).any(|q| q != r && from[q] == r as u8)) {
                Some(r) => {
                    self.a.rm(VMOVAPS, Y(r as u8), Y(from[r]));
                    from[r] = r as u8;
                }
                None => {
                    // A ring: two of them change places.
                    let (x, y) = (Y(first as u8), Y(from[first]));
                    self.a.rvm(VXORPS, x, x, y);
                    self.a.rvm(VXORPS, y, x, y);
                    self.a.rvm(VXORPS, x, x, y);
                    from[first] = first as u8;
                    from.iter_mut().enumerate().filter(|(q, f)| *q != first && **f == x.0).for_each(|(_, f)| *f = y.0);
                }
            }
        }
        for r in 0..16u8 {
            let e = wanted[usize::from(r)];
            if e != NONE && self.places[e as usize].reg == NO {
                self.fetch(Y(r), e);
            }
            self.used |= u16::from(e != NONE) << r;
        }
        (0..16).fold(0, |m, r| m | u16::from(wanted[r] != NONE && self.places[wanted[r] as usize].valid) << r)
    }

    /// Whether [`Code::bring_back`] would write nothing.
    pub fn is_as(&self, s: &State) -> bool {
        let at = |e: Ent| e != NONE && self.places[e as usize].last >= self.at;
        !self.keeps && (0..16).all(|r| (!at(s.regs[r]) || self.regs[r] == s.regs[r]) && (!at(self.regs[r]) || self.regs[r] == s.regs[r] || self.places[self.regs[r] as usize].valid))
    }

    /// The code of [`Code::bring_back`] on a way that leaves here: what follows
    /// goes on as if it had not been written.
    pub fn bring_back_aside(&mut self, s: &State) -> u16 {
        let held: Vec<_> = self.regs.iter().filter(|&&e| e != NONE).map(|&e| (e, self.places[e as usize].valid)).collect();
        let valid = self.bring_back(s);
        held.into_iter().for_each(|(e, valid)| self.p(e).valid = valid);
        valid
    }

    /// Everything that is needed later goes home, and no register is held:
    /// before a call.
    pub fn all_home(&mut self) {
        for r in 0..16 {
            let e = self.regs[usize::from(r)];
            if e == NONE {
                continue;
            }
            if self.lives(e) {
                self.save(e);
            }
            self.leave(r);
        }
        (self.pins, self.temps) = (0, 0);
    }

    /// Before a loop: what it does not use goes home.
    pub fn cold_home(&mut self, end: u32) {
        for r in 0..16 {
            let e = self.regs[usize::from(r)];
            if e != NONE && e < self.plan.count && self.next(e) >= end {
                if self.lives(e) {
                    self.save(e);
                }
                self.leave(r);
            }
        }
    }

    // --------------------------------------------------------------- frame ----

    /// Whether denormals count as zero from here on.
    pub fn flush(&mut self, on: bool) {
        if self.keeps == on {
            self.a.load_mxcsr(at(RSP, if on { MXCSR_F32 } else { MXCSR_F64 }));
            self.keeps = !on;
        }
    }

    /// After a call, which leaves mxcsr as `flush(true)` does.
    pub fn called(&mut self) {
        self.keeps = false;
    }

    /// The program's code: `None` if it needs too much stack.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        let frame = SLOTS + 32 * self.slots as i32;
        if frame > FRAME {
            return None;
        }
        const PUSHED: [R; 7] = [RBX, RSI, RDI, R12, R13, R14, R15];
        let used = self.used;
        let saved = || each(used >> 6).map(|k| (Y(k + 6), at(RSP, SAVED + 16 * i32::from(k))));
        let mut start = Asm::default();
        start.push(RBP);
        start.lea(RBP, at(RSP, 0));
        PUSHED.iter().for_each(|&r| start.push(r));
        // A stack grows a page at a time.
        (1..=(frame + 4095) >> 12).for_each(|k| start.load(D, RAX, at(RSP, -k << 12)));
        start.alu_imm(Alu::Sub, Q, RSP, frame);
        start.alu_imm(Alu::And, Q, RSP, -32);
        saved().for_each(|(y, m)| start.mr(XMM_STORE, m, y));

        self.flush(true);
        self.a.load_mxcsr(at(RSP, MXCSR_CALLER));
        saved().for_each(|(y, m)| self.a.rm(XMM_LOAD, y, m));
        self.a.clear_uppers();
        self.a.lea(RSP, at(RBP, -8 * PUSHED.len() as i32));
        PUSHED.iter().rev().for_each(|&r| self.a.pop(r));
        self.a.pop(RBP);
        self.a.ret();
        Some(self.a.finish(start))
    }
}
