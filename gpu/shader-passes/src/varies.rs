//! What differs between lanes.
//!
//! A value does if it comes from something that does. A variable does where
//! lanes meet that came different ways and wrote to it on them: behind an If
//! whose condition differs, behind a loop that they left in different turns, and
//! at the start of a turn that some began by a Continue of their own. As long
//! as they stay together, so that they count the same turns, a loop's counter is
//! one for all. Lanes that run an instruction together get one answer from a
//! Ballot, and from a ReadLane that asks the same lane, however many are
//! elsewhere; where that is kept in a variable, they part and meet as above.
//!
//! What a variable is at the start of a loop's turn depends on the turn before;
//! the shader is walked until no such start learns more.

use crate::kind::{Bits, effects, made};
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

/// What is found out of a loop, in all walks together.
struct Turn {
    /// By variable set in it, in their order. The others are what they were.
    start: Vec<bool>,
    /// Lanes leave it in different turns.
    apart: bool,
    /// Its later turns may run without some of the lanes that began it.
    thin: bool,
}

/// A loop being walked.
struct Inside {
    body: Block,
    out: Option<Bits>,
    torn: bool, // before it
}

struct Walk<'a> {
    s: &'a Shader,
    sets: Vec<(Vec<Var>, u8)>,
    varies: Vec<bool>,
    vars: Bits,
    turns: Vec<Option<Turn>>, // by body
    inside: Vec<Inside>,
    /// Lanes that began this turn may be in another block, or done with it.
    split: bool,
    left: bool,
    /// Lanes may have returned.
    gone: bool,
    more: bool,
}

impl Walk<'_> {
    fn is(&self, v: Value) -> bool {
        self.varies[v.0 as usize]
    }

    /// Whether lanes of the shader may be elsewhere: no quad is surely whole.
    fn torn(&self) -> bool {
        self.split || self.left || self.gone || self.inside.last().is_some_and(|l| l.torn || self.turns[l.body.0 as usize].as_ref().is_some_and(|t| t.thin))
    }

    /// All that is set in a block differs.
    fn mix(&mut self, b: Block) {
        self.sets[b.0 as usize].0.iter().for_each(|v| self.vars.put(v.0, true));
    }

    /// Whether what an instruction makes differs, if its operands do or not.
    fn gives(&self, op: &Op, operands: bool) -> bool {
        match op {
            Op::Get(v) => self.vars.has(v.0),
            Op::System(v) => !matches!(v, SysValue::GroupX | SysValue::GroupY | SysValue::GroupZ | SysValue::LaneCount),
            Op::Ballot(_) => false,
            // Which lanes are here is the same for all who ask, so what is read of one
            // lane is too, be it 0; `value` may differ.
            Op::ReadLane { lane, .. } => self.is(*lane),
            Op::Input { .. } | Op::InputOf { .. } | Op::PointOf { .. } | Op::InputAt { .. } | Op::Atomic { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } | Op::Load { from: Place::Scratch, .. } => true,
            // These look at the lanes beside, which must be there.
            Op::Slope { .. } | Op::LodOf { slopes: None, .. } | Op::Sample { lod: Lod::Auto | Lod::Bias(_), .. } => operands || self.torn(),
            _ => operands,
        }
    }

    /// Whether lanes come out at the end.
    fn block(&mut self, b: Block) -> bool {
        let s = self.s;
        s.blocks[b.0 as usize].iter().all(|i| self.inst(i))
    }

    fn inst(&mut self, i: &Inst) -> bool {
        match i.op {
            Op::If { on, then, other } => return self.branch(self.is(on), then, other),
            Op::Loop(body) => return self.turn(body),
            Op::Set(v, a) => self.vars.put(v.0, self.is(a)),
            Op::Break => {
                self.leave(true);
                return false;
            }
            Op::Continue => {
                if let Some(&Inside { body, .. }) = self.inside.last() {
                    if self.split || self.left {
                        self.mix(body);
                    }
                    self.again(body);
                    self.leave(false);
                }
                return false;
            }
            Op::Return => {
                if self.torn() {
                    self.gone = true;
                    for l in &self.inside {
                        if let Some(t) = &mut self.turns[l.body.0 as usize] {
                            self.more |= !t.thin;
                            t.thin = true;
                        }
                    }
                }
                return false;
            }
            _ => {
                let mut operands = false;
                uses(&i.op, &mut |v| operands |= self.is(v));
                let varies = self.gives(&i.op, operands);
                made(i).for_each(|v| self.varies[v.0 as usize] = varies);
            }
        }
        true
    }

    /// Lanes are done with this turn, and with the loop if `out`.
    fn leave(&mut self, out: bool) {
        let some = self.split || self.left;
        if out && let Some(l) = self.inside.last_mut() {
            match &mut l.out {
                Some(out) => _ = out.join(&self.vars),
                None => l.out = Some(self.vars.clone()),
            }
            if some && let Some(t) = &mut self.turns[l.body.0 as usize] {
                self.more |= !(t.apart && t.thin);
                (t.apart, t.thin) = (true, true);
            }
        }
        self.left = some;
    }

    /// Lanes go to the start of the loop's next turn.
    fn again(&mut self, body: Block) {
        if let Some(t) = &mut self.turns[body.0 as usize] {
            for (start, v) in t.start.iter_mut().zip(&self.sets[body.0 as usize].0) {
                self.more |= self.vars.has(v.0) && !*start;
                *start |= self.vars.has(v.0);
            }
        }
    }

    fn branch(&mut self, on: bool, then: Block, other: Option<Block>) -> bool {
        let (split, before) = (self.split, self.vars.clone());
        self.split |= on;
        let a = self.block(then);
        let after = core::mem::replace(&mut self.vars, before);
        let b = other.is_none_or(|b| self.block(b));
        self.split = split;
        match (a, b) {
            (true, true) => {
                self.vars.join(&after);
                if on {
                    self.mix(then);
                    other.into_iter().for_each(|b| self.mix(b));
                }
            }
            (true, false) => self.vars = after,
            _ => {}
        }
        a || b
    }

    fn turn(&mut self, body: Block) -> bool {
        let torn = self.torn();
        let sets = &self.sets[body.0 as usize].0;
        let t = self.turns[body.0 as usize].get_or_insert_with(|| Turn { start: vec![false; sets.len()], apart: false, thin: false });
        for (start, v) in t.start.iter_mut().zip(sets) {
            *start |= self.vars.has(v.0);
            self.vars.put(v.0, *start);
        }
        let (split, left) = (self.split, self.left);
        (self.split, self.left) = (false, false);
        self.inside.push(Inside { body, out: None, torn });
        if self.block(body) {
            self.again(body);
        }
        let out = self.inside.pop().and_then(|l| l.out);
        // Those who left it are together again.
        (self.split, self.left) = (split, left);
        let Some(out) = out else { return false };
        self.vars = out;
        if self.turns[body.0 as usize].as_ref().is_some_and(|t| t.apart) {
            self.mix(body);
        }
        true
    }
}

/// See [`facts`](crate::facts).
pub fn varies(s: &Shader) -> Vec<bool> {
    let mut w = Walk {
        s,
        sets: effects(s),
        varies: vec![true; s.values.len()],
        vars: Bits::default(),
        turns: s.blocks.iter().map(|_| None).collect(),
        inside: Vec::new(),
        split: false,
        left: false,
        gone: false,
        more: true,
    };
    while w.more {
        (w.more, w.gone, w.vars) = (false, false, Bits::new(s.vars.len()));
        w.block(Block(0));
    }
    w.varies
}
