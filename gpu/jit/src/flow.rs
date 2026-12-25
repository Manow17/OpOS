//! Blocks: which lanes run is a mask, and code that no lane needs is jumped
//! over. Break, Continue and Return take their lanes out of the masks of the
//! blocks they leave; what follows runs for those that are left.

use crate::asm::*;
use crate::code::*;
use crate::plan::{Ent, wide};
use alloc::vec::Vec;
use opos_shader::*;

/// Blocks with less in them run for no lane rather than being jumped over.
const FLAT: u32 = 6;
/// Loops with more in them get the registers to themselves.
const LARGE: u32 = 24;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Whole, // the shader
    Then,
    /// A loop's body. `alone`: no lane outside its mask comes back into it
    /// before the loop's end, which is instruction `end`.
    Turn { alone: bool, end: u32 },
}

/// A block being written.
#[derive(Clone, Copy)]
pub struct Scope {
    pub mask: Ent,
    pub kind: Kind,
}

/// Where a block's end is, and how everything lies there.
pub struct Exit {
    label: Label,
    state: Option<State>, // None: nothing is needed there
    valid: u16,
}

pub struct Flow<'a> {
    pub c: Code<'a>,
    pub scopes: Vec<Scope>,
    stays: Vec<Ent>, // of each loop: the lanes that have not left it
    exits: Vec<Exit>,
    pub returned: bool, // some lanes may have
    flat: bool, // this block has no end of its own: it runs even for no lane
}

/// Writes the shader's code. `None`: it needs too much stack.
pub fn write(code: Code) -> Option<Vec<u8>> {
    let mut f = Flow { c: code, scopes: Vec::new(), stays: Vec::new(), exits: Vec::new(), returned: false, flat: false };
    let end = f.c.a.label();
    f.enter(end);
    f.exits.push(Exit { label: end, state: None, valid: 0 });
    f.block(Block(0));
    f.c.flush(true);
    f.c.a.here(end);
    f.c.finish()
}

impl Flow<'_> {
    /// What every run starts with.
    fn enter(&mut self, end: Label) {
        let a = &mut self.c.a;
        let fields: [(R, usize); 6] = [
            (INPUTS, core::mem::offset_of!(run::Call, inputs)),
            (OUTPUTS, core::mem::offset_of!(run::Call, outputs)),
            (ROOT, core::mem::offset_of!(run::Call, root)),
            (SYSTEM, core::mem::offset_of!(run::Call, system)),
            (VIEWS, core::mem::offset_of!(run::Call, views)),
            (RAX, LIVE_LANES),
        ];
        a.store_mxcsr(at(RSP, MXCSR_CALLER));
        a.load(Q, CALL, RCX);
        fields.iter().for_each(|&(r, field)| a.load(if r == RAX { D } else { Q }, r, at(CALL, field as i32)));
        a.store_imm(at(CALL, KILLED), 0);
        a.store_imm(at(RSP, MXCSR_F32), FLUSH);
        a.store_imm(at(RSP, MXCSR_F64), KEEP);
        a.load_mxcsr(at(RSP, MXCSR_F32));
        a.alu_imm(Alu::And, D, RAX, 0xff);
        a.jump_if(If::Zero, end);
        let bits = a.data(core::array::from_fn(|i| 1 << i));
        for (to, field, y) in [(LIVE, LIVE_LANES, Y(0)), (WRITES, core::mem::offset_of!(run::Call, helpers), Y(1))] {
            a.rm(VBROADCASTSS, y, at(CALL, field as i32));
            a.rvm(VPAND, y, y, bits);
            a.rvm(VPCMPEQD, y, y, bits);
            if to == WRITES {
                a.rvm(VANDNPS, y, y, Y(0));
            }
            a.mr(VMOVAPS_OUT, at(RSP, to), y);
        }

        let (s, plan) = (self.c.s, self.c.plan);
        for (i, &e) in plan.vars.iter().enumerate() {
            (0..=u32::from(wide(s.vars[i]))).for_each(|h| self.c.home(e + h, Home::Word(0)));
        }
        let live = self.c.mask();
        self.c.home(live, Home::At(at(RSP, LIVE)));
        let mask = if plan.blocks[0].returns { self.copy_mask(live) } else { live };
        self.scopes.push(Scope { mask, kind: Kind::Whole });
        self.c.next_instruction();
    }

    fn copy_mask(&mut self, e: Ent) -> Ent {
        let d = self.c.mask();
        let from = self.c.m(e);
        let y = self.c.fresh(d);
        self.c.a.rm(VMOVAPS, y, from);
        d
    }

    pub fn running(&self) -> Ent {
        self.scopes.last().expect("a block is being written").mask
    }

    /// Whether every lane that runs at all is here.
    pub fn all_here(&self) -> bool {
        self.scopes.len() == 1 && !self.returned
    }

    fn block(&mut self, b: Block) {
        let s = self.c.s;
        let list = &s.blocks[b.0 as usize];
        for (k, inst) in list.iter().enumerate() {
            match inst.op {
                Op::If { on, then, other } => {
                    self.branch(on, then, other);
                    let f = |b: Block| &self.c.plan.blocks[b.0 as usize];
                    let leaves = |b: Block| f(b).leaves || f(b).returns;
                    if (leaves(then) || other.is_some_and(leaves)) && k + 1 < list.len() {
                        self.stop_if_empty();
                    }
                }
                Op::Loop(body) => {
                    self.repeat(body);
                    if self.c.plan.blocks[body.0 as usize].returns && k + 1 < list.len() {
                        self.stop_if_empty();
                    }
                }
                Op::Break | Op::Continue | Op::Return => {
                    self.leave(&inst.op);
                    self.c.next_instruction();
                }
                _ => {
                    self.step(inst);
                    self.c.next_instruction();
                }
            }
        }
    }

    /// Jumps to the block's end if no lane is left in it.
    fn stop_if_empty(&mut self) {
        if self.flat {
            return;
        }
        self.c.flush(true);
        let running = self.running();
        self.c.any(running);
        let exit = self.exits.last_mut().expect("the shader's own");
        match exit.state {
            Some(state) if !self.c.is_as(&state) => {
                let on = self.c.a.label();
                self.c.a.jump_if(If::NotZero, on);
                exit.valid &= self.c.bring_back_aside(&state);
                self.c.a.jump(exit.label);
                self.c.a.here(on);
            }
            _ => {
                if exit.state.is_some() {
                    exit.valid &= self.c.state().valid();
                }
                self.c.a.jump_if(If::Zero, exit.label);
            }
        }
    }

    /// Takes the running lanes out of the blocks an instruction leaves.
    fn leave(&mut self, op: &Op) {
        let running = self.running();
        let mut out: Vec<Ent> = Vec::new();
        if *op == Op::Return {
            out.extend(self.scopes.iter().map(|s| s.mask).chain(self.stays.iter().copied()));
            self.returned = true;
        } else {
            let turn = self.scopes.iter().rposition(|s| matches!(s.kind, Kind::Turn { .. })).expect("a loop is around it");
            out.extend(self.scopes[turn..].iter().map(|s| s.mask));
            out.extend(self.stays.last().filter(|_| *op == Op::Break));
        }
        out.sort_unstable();
        out.dedup();
        let gone = self.c.y(running);
        for e in out.into_iter().filter(|&e| e != running) {
            let y = self.c.y(e);
            self.c.a.rvm(VANDNPS, y, gone, y);
            self.c.fresh(e);
            self.c.unpin(&[y]);
        }
        let y = self.c.fresh(running);
        self.c.word(y, 0);
    }

    /// Before code that may be jumped over or repeated: the variables and masks
    /// it writes to get places that every way can keep.
    fn settle(&mut self, inside: &[Block], again: bool) {
        let plan = self.c.plan;
        for &b in inside {
            for v in &plan.blocks[b.0 as usize].sets {
                for h in 0..=u32::from(wide(self.c.s.vars[v.0 as usize])) {
                    if self.c.lives(plan.vars[v.0 as usize] + h) {
                        self.c.own(plan.vars[v.0 as usize] + h, again);
                    }
                }
            }
        }
        if again {
            let masks: Vec<Ent> = self.scopes.iter().map(|s| s.mask).chain(self.stays.iter().copied()).collect();
            for e in masks {
                if !self.c.is_fixed(e) {
                    self.c.own(e, true);
                }
            }
        }
    }

    fn branch(&mut self, on: Value, then: Block, other: Option<Block>) {
        let plan = self.c.plan;
        let f = |b: Block| &plan.blocks[b.0 as usize];
        let light = |b: Block| f(b).weight <= FLAT && !f(b).heavy;
        let flat = self.flat || light(then) && other.is_none_or(light);
        let running = self.running();
        let on = self.c.ent(on);
        let (yes, no) = (self.c.mask(), other.map(|_| self.c.mask()));
        let (o, r) = (self.c.y(on), self.c.m(running));
        let y = self.c.fresh(yes);
        self.c.a.rvm(VANDPS, y, o, r);
        if let Some(no) = no {
            let y = self.c.fresh(no);
            self.c.a.rvm(VANDNPS, y, o, r);
        }
        self.c.flush(true);
        self.c.next_instruction();
        if flat {
            let around = core::mem::replace(&mut self.flat, true);
            self.inside(yes, then);
            if let (Some(no), Some(other)) = (no, other) {
                self.inside(no, other);
            }
            self.flat = around;
            return;
        }

        self.settle(&[&[then], other.as_slice()].concat(), false);
        // One after the other, each jumped over if it has no lane; the way
        // around a block leaves everything as it was before it.
        let mut state = self.c.state();
        for (mask, b) in [Some((yes, then)), no.zip(other)].into_iter().flatten() {
            let end = self.c.a.label();
            self.c.any(mask);
            self.c.a.jump_if(If::Zero, end);
            let back = state.without(mask);
            self.exits.push(Exit { label: end, state: Some(back), valid: back.valid() });
            self.inside(mask, b);
            let exit = self.exits.pop().expect("pushed above");
            let valid = exit.valid & self.c.bring_back(&back);
            self.c.a.here(end);
            state = back.with_valid(valid);
            self.c.assume(&state);
        }
    }

    fn inside(&mut self, mask: Ent, b: Block) {
        self.scopes.push(Scope { mask, kind: Kind::Then });
        self.block(b);
        self.scopes.pop();
        self.c.end_mask(mask);
    }

    fn repeat(&mut self, body: Block) {
        let f = &self.c.plan.blocks[body.0 as usize];
        self.c.flush(true);
        let stay = self.copy_mask(self.running());
        self.c.next_instruction();
        // Lanes that wait for the next turn are not in the body's mask.
        let turn = if f.continues { self.c.mask() } else { stay };
        self.stays.push(stay);
        if f.weight > LARGE {
            self.c.cold_home(f.end);
        }
        self.settle(&[body], true);
        let head = self.c.state();
        let again = self.c.a.label();
        self.c.a.here(again);
        if f.continues {
            let from = self.c.m(stay);
            let y = self.c.fresh(turn);
            self.c.a.rm(VMOVAPS, y, from);
            self.c.unpin(&[y]);
        }
        let label = self.c.a.label();
        self.exits.push(Exit { label, state: Some(head), valid: u16::MAX });
        self.scopes.push(Scope { mask: turn, kind: Kind::Turn { alone: !f.continues, end: f.end } });
        self.block(body);
        self.scopes.pop();
        if f.continues {
            self.c.end_mask(turn);
        }
        let exit = self.exits.pop().expect("pushed above");
        let valid = exit.valid & self.c.bring_back(&head);
        self.c.a.here(label);
        self.c.assume(&head.with_valid(valid & head.valid()));
        self.c.any(stay);
        let done = self.c.a.label();
        self.c.a.jump_if(If::Zero, done);
        self.c.a.load(Q, RAX, at(CALL, STOP));
        self.c.a.alu_imm(Alu::Cmp, D, at(RAX, 0), 0);
        self.c.a.jump_if(If::Zero, again);
        self.c.a.jump(self.exits[0].label);
        self.c.a.here(done);
        self.stays.pop();
        self.c.end_mask(stay);
        self.c.next_instruction();
    }
}

const LIVE_LANES: usize = core::mem::offset_of!(run::Call, live);
const STOP: i32 = core::mem::offset_of!(run::Call, stop) as i32;
pub const KILLED: i32 = core::mem::offset_of!(run::Call, killed) as i32;
