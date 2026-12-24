//! From a shader's form to instructions: values, variables and flow. The other
//! files of selection add to [`Select`]: `arith.rs`, `wide.rs`, `memory.rs`,
//! `texture.rs`, `arrive.rs` (what a thread starts with), `leave.rs` (how it
//! ends).
//!
//! * A 32-bit value is a number for each lane, one for all, or a constant; a
//!   64-bit one is two of these. A Bool is all ones or zero.
//! * A variable has registers of its own, written under the mask of the lanes
//!   that run.
//! * **What is written for all lanes at once (`Step::all`) serves its own block
//!   only.** On these chips two threads run side by side, and one that has left a
//!   loop may still carry out the other's unmasked instructions.

use crate::arrive::Came;
use crate::code::{Arg, Code, GRF, Label, Line, Step, flag, test};
use crate::{Key, USES_KILL, USES_WRITES};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_shader::*;
use opos_xe_isa::{Num, Opcode};

/// What was worked out before and may be used again, while its block lasts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Known {
    Input(u32, u32),
    System(SysValue),
    Lane,
    Scratch,
    /// Of a table in the root, in one of the heaps.
    Table(u32, u32),
    Slot(u32, u32, Arg, bool),
    State(u32, Arg),
}

pub struct Select<'a> {
    pub s: &'a Shader,
    pub key: &'a Key,
    pub code: Code,
    pub lanes: u8,
    pub values: Vec<[Arg; 2]>,
    pub vars: Vec<[Arg; 2]>,
    /// Values that are whole multiples of 4.
    pub words: Vec<bool>,
    pub known: Vec<(Known, [Arg; 2])>,
    pub came: Came,
    pub outputs: Vec<Option<Arg>>, // slot * 4 + component
    pub uses: u32,
    /// What messages name comes from this thread's lanes: the thread beside it
    /// may name another view.
    pub alone: bool,
    /// The value the flag for tests holds.
    held: Option<Value>,
    ends: Vec<Label>, // of the blocks around, the innermost last
    loops: Vec<Turns>, // the loops around
    exit: (Label, bool), // where lanes wait that are through, and whether some do
    plan: Plan,
}

/// A loop: where its end is, and the lanes that have left it, all ones.
#[derive(Clone, Copy)]
struct Turns {
    end: Label,
    left: Arg,
}

/// Where things are used, in the order they are written.
#[derive(Default)]
struct Plan {
    made: Vec<u32>,
    last: Vec<u32>,
    sets: Vec<Vec<u32>>, // by variable
    /// The first of the shader's own instructions that touches a variable, and
    /// whether it does nothing but set it.
    first: Vec<Option<(usize, bool)>>,
    outputs: Vec<Option<(usize, bool)>>,
    returns: bool,
}

struct Walk<'a> {
    s: &'a Shader,
    plan: Plan,
    now: u32,
    loops: Vec<(u32, Vec<Value>)>,
    /// The value that one shares its registers with.
    same: Vec<Option<Value>>,
}

impl Walk<'_> {
    fn block(&mut self, b: Block, top: Option<usize>) {
        let s = self.s;
        for (i, inst) in s.blocks[b.0 as usize].iter().enumerate() {
            let at = top.unwrap_or(i);
            self.now += 1;
            uses(&inst.op, &mut |mut v| loop {
                self.plan.last[v.0 as usize] = self.now;
                self.loops.iter_mut().for_each(|l| l.1.push(v));
                let Some(of) = self.same[v.0 as usize] else { break };
                v = of;
            });
            if let Op::Convert(Conv::Bits | Conv::Narrow | Conv::Widen | Conv::WidenU | Conv::BoolToInt, _, v) = inst.op {
                self.same[inst.first.0 as usize] = Some(v);
            }
            for k in 0..u32::from(inst.count) {
                self.plan.made[(inst.first.0 + k) as usize] = self.now;
            }
            match &inst.op {
                Op::Get(v) => drop(self.plan.first[v.0 as usize].get_or_insert((at, false))),
                Op::Set(v, _) => {
                    self.plan.sets[v.0 as usize].push(self.now);
                    self.plan.first[v.0 as usize].get_or_insert((at, top.is_none()));
                }
                Op::Output { slot, component, .. } => drop(self.plan.outputs[(slot * 4 + component) as usize].get_or_insert((at, top.is_none()))),
                Op::Return => self.plan.returns |= top.is_some(),
                Op::Loop(body) => {
                    self.loops.push((self.now, Vec::new()));
                    self.block(*body, Some(at));
                    let (from, used) = self.loops.pop().expect("pushed above");
                    self.now += 1;
                    for v in used {
                        // Made before the loop: each turn reads it again.
                        if self.plan.made[v.0 as usize] < from {
                            self.plan.last[v.0 as usize] = self.now;
                        }
                    }
                }
                op => blocks(op).for_each(|b| self.block(b, Some(at))),
            }
        }
    }
}

fn plan(s: &Shader) -> Plan {
    let plan = Plan {
        made: vec![0; s.values.len()],
        last: vec![0; s.values.len()],
        sets: vec![Vec::new(); s.vars.len()],
        first: vec![None; s.vars.len()],
        outputs: vec![None; s.outputs.len() * 4],
        returns: false,
    };
    let mut w = Walk { s, plan, now: 0, loops: Vec::new(), same: vec![None; s.values.len()] };
    w.block(Block(0), None);
    w.plan
}

/// Whether any instruction is one of these.
pub fn has(s: &Shader, what: impl Fn(&Op) -> bool) -> bool {
    s.blocks.iter().flatten().any(|i| what(&i.op))
}

/// It changes something that outlasts the thread.
pub fn writes(op: &Op) -> bool {
    match op {
        Op::Store { to, .. } => *to != Place::Scratch,
        Op::Atomic { .. } | Op::Write { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } => true,
        _ => false,
    }
}

impl<'a> Select<'a> {
    /// The whole shader for `lanes` lanes.
    pub fn run(s: &'a Shader, key: &'a Key, lanes: u8) -> Result<Select<'a>, Error> {
        let mut code = Code::default();
        let came = Came::new(s, key, lanes, &mut code)?;
        let exit = (code.label(), false);
        let none = Arg::ud(0);
        let mut c = Select {
            s,
            key,
            code,
            lanes,
            values: vec![[none; 2]; s.values.len()],
            vars: Vec::new(),
            words: vec![false; s.values.len()],
            known: Vec::new(),
            uses: came.uses,
            alone: false,
            came,
            outputs: vec![None; s.outputs.len().max(10) * 4],
            held: None,
            ends: vec![exit.0],
            loops: Vec::new(),
            exit,
            plan: plan(s),
        };
        if has(s, writes) {
            c.uses |= USES_WRITES;
        }
        if has(s, |op| matches!(op, Op::Discard(_))) {
            c.uses |= USES_KILL;
        }
        c.vars = s.vars.iter().map(|t| [c.new(Num::Ud), if wide(*t) { c.new(Num::Ud) } else { none }]).collect();
        if c.alive().is_some() {
            // The pixels that are covered; the others only help.
            let covered = c.came.covered;
            c.put(Step::new(Opcode::Mov, 1).all().to(Arg::flag(flag::ALIVE)).from(&[covered]).lasting());
        }
        if c.plan.returns {
            (0..c.plan.outputs.len()).for_each(|i| c.clear(i));
        }
        for i in 0..s.blocks[0].len() {
            c.before(i);
            c.one(&s.blocks[0][i])?;
        }
        c.code.lines.push(Line::Here(c.exit.0));
        if c.exit.1 {
            let after = c.code.label();
            c.put(Step::new(Opcode::Halt, lanes).jump(after, after).lasting());
            c.code.lines.push(Line::Here(after));
        }
        c.held = None;
        c.leave();
        Ok(c)
    }

    /// The flag of the lanes whose writes count, where not all do.
    pub fn alive(&self) -> Option<u8> {
        let asks = |op: &Op| writes(op) || matches!(op, Op::Discard(_) | Op::System(SysValue::LaneAlive));
        (self.s.stage == Stage::Pixel && has(self.s, asks)).then_some(flag::ALIVE)
    }

    /// Zeros what instruction `i` of the shader's own block may touch first.
    fn before(&mut self, i: usize) {
        for v in 0..self.vars.len() {
            if self.plan.first[v] == Some((i, false)) {
                let words = 1 + usize::from(wide(self.s.vars[v]));
                for k in 0..words {
                    let to = self.vars[v][k];
                    self.into(to, Opcode::Mov, &[Arg::ud(0)]);
                }
            }
        }
        for at in 0..self.plan.outputs.len() {
            if !self.plan.returns && self.plan.outputs[at] == Some((i, false)) {
                self.clear(at);
            }
        }
    }

    fn clear(&mut self, at: usize) {
        if self.plan.outputs[at].is_some() {
            let to = self.output(at);
            self.into(to, Opcode::Mov, &[Arg::ud(0)]);
        }
    }

    fn output(&mut self, at: usize) -> Arg {
        if let Some(a) = self.outputs[at] {
            return a;
        }
        let a = self.new(Num::Ud);
        self.outputs[at] = Some(a);
        a
    }

    // ------------------------------------------------------ writing ----

    pub fn put(&mut self, step: Step) {
        if step.flag() == Some(flag::TEST) {
            self.held = None;
        }
        self.code.put(if self.alone { step.alone() } else { step });
    }

    /// Registers for a number in each lane.
    pub fn new(&mut self, num: Num) -> Arg {
        Arg::each(self.code.group(self.lanes / 8), 0, num)
    }

    /// Registers for one number.
    pub fn new_one(&mut self, num: Num) -> Arg {
        Arg::one(self.code.group(1), 0, num)
    }

    /// `a` as something an instruction reads that takes no constant.
    pub fn reg(&mut self, a: Arg) -> Arg {
        let Arg::Fixed(opos_xe_isa::Operand::Imm { num, .. }) = a else { return a };
        let r = self.new_one(num);
        self.put(Step::new(Opcode::Mov, 1).all().to(r).from(&[a]));
        r
    }

    /// The operands as the instruction may have them: of two the second may be
    /// a constant, of three none.
    pub fn operands(&mut self, op: Opcode, src: &[Arg]) -> Vec<Arg> {
        let mut src = src.to_vec();
        let constants = match (op, src.len()) {
            (Opcode::Mov, _) => 1,
            (Opcode::Math, _) => 0,
            (_, 2) => 1,
            _ => 0,
        };
        let from = src.len() - constants.min(src.len());
        for (i, a) in src.iter_mut().enumerate() {
            if i < from {
                *a = self.reg(*a);
            }
        }
        src
    }

    pub fn into(&mut self, dst: Arg, op: Opcode, src: &[Arg]) {
        let src = self.operands(op, src);
        self.put(Step::new(op, self.lanes).to(dst).from(&src));
    }

    pub fn op(&mut self, op: Opcode, num: Num, src: &[Arg]) -> Arg {
        let dst = self.new(num);
        self.into(dst, op, src);
        dst
    }

    /// The same for the lanes of a flag only.
    pub fn into_when(&mut self, flag: u8, not: bool, dst: Arg, op: Opcode, src: &[Arg]) {
        let src = self.operands(op, src);
        self.put(Step::new(op, self.lanes).to(dst).from(&src).when(flag, not));
    }

    /// Compares into the flag for tests, and as all ones or zero.
    pub fn compare(&mut self, by: u8, num: Num, a: Arg, b: Arg) -> Arg {
        let dst = self.new(num);
        let src = self.operands(Opcode::Cmp, &[a.of(num), b.of(num)]);
        self.put(Step::new(Opcode::Cmp, self.lanes).to(dst).from(&src).test(by, flag::TEST));
        dst.of(Num::Ud)
    }

    /// Puts a mask into the flag for tests.
    pub fn check(&mut self, mask: Arg) {
        let src = self.operands(Opcode::Cmp, &[mask.of(Num::Ud), Arg::ud(0)]);
        self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(Num::Ud)).from(&src).test(test::UNEQUAL, flag::TEST));
    }

    /// Puts a Bool into the flag for tests.
    pub fn check_value(&mut self, v: Value) {
        if self.held != Some(v) {
            self.check(self.values[v.0 as usize][0]);
            self.held = Some(v);
        }
    }

    /// `a` where the flag for tests is set, else `b`; the bits as they are.
    pub fn choose(&mut self, a: Arg, b: Arg) -> Arg {
        let dst = self.new(Num::Ud);
        let (a, b) = (a.of(Num::Ud), b.of(Num::Ud));
        // Only the second may be a constant.
        let (a, b, not) = if a.imm().is_some() && b.imm().is_none() { (b, a, true) } else { (a, b, false) };
        self.into_when(flag::TEST, not, dst, Opcode::Sel, &[a, b]);
        dst
    }

    /// The flags do not hold what they held.
    pub fn forget(&mut self) {
        self.held = None;
    }

    pub fn known(&self, what: Known) -> Option<[Arg; 2]> {
        self.known.iter().find(|k| k.0 == what).map(|k| k.1)
    }

    /// A variable's own registers: what they hold changes.
    pub fn changes(&self, a: Arg) -> bool {
        let of = |a: Arg| if let Arg::Reg { reg, .. } = a { Some(reg) } else { None };
        self.vars.iter().flatten().any(|v| of(*v).is_some() && of(*v) == of(a))
    }

    pub fn get(&self, v: Value) -> Arg {
        self.values[v.0 as usize][0]
    }

    pub fn get2(&self, v: Value) -> [Arg; 2] {
        self.values[v.0 as usize]
    }

    pub fn of(&self, v: Value) -> Type {
        self.s.values[v.0 as usize]
    }

    /// A constant's bits.
    pub fn constant(&self, v: Value) -> Option<u32> {
        self.get(v).imm()
    }

    // --------------------------------------------------------- flow ----

    fn end(&self) -> Label {
        *self.ends.last().expect("the shader's own end is there")
    }

    fn block(&mut self, b: Block, end: Label) -> Result<(), Error> {
        let known = self.known.len();
        self.ends.push(end);
        self.held = None;
        for inst in &self.s.blocks[b.0 as usize] {
            self.one(inst)?;
        }
        self.held = None;
        self.ends.pop();
        self.known.truncate(known);
        Ok(())
    }

    fn one(&mut self, inst: &Inst) -> Result<(), Error> {
        let (lanes, first) = (self.lanes, inst.first.0 as usize);
        match &inst.op {
            Op::If { on, then, other: None } if let [only] = &self.s.blocks[then.0 as usize][..] && matches!(only.op, Op::Break | Op::Continue | Op::Return) => {
                self.check_value(*on);
                self.go(&only.op, Some(flag::TEST));
            }
            Op::If { on, then, other } => {
                self.check_value(*on);
                let end = self.code.label();
                let (middle, after) = if other.is_some() { (self.code.label(), self.code.label()) } else { (end, end) };
                self.put(Step::new(Opcode::If, lanes).when(flag::TEST, false).jump(after, end).lasting());
                self.block(*then, middle)?;
                if let Some(other) = other {
                    self.code.lines.push(Line::Here(middle));
                    self.put(Step::new(Opcode::Else, lanes).jump(end, end).lasting());
                    self.code.lines.push(Line::Here(after));
                    self.block(*other, end)?;
                }
                self.code.lines.push(Line::Here(end));
                let outer = self.end();
                self.put(Step::new(Opcode::Endif, lanes).jump(outer, outer).lasting());
            }
            Op::Loop(body) => {
                let left = self.op(Opcode::Mov, Num::Ud, &[Arg::ud(0)]);
                let (start, end) = (self.code.label(), self.code.label());
                self.code.lines.push(Line::Turn(start));
                self.loops.push(Turns { end, left });
                self.block(*body, end)?;
                self.loops.pop();
                self.code.lines.push(Line::Here(end));
                self.compare(test::EQUAL, Num::Ud, left, Arg::ud(0));
                self.put(Step::new(Opcode::While, lanes).when(flag::TEST, false).jump(start, start).lasting());
            }
            // At the end of the shader's own block there is nothing to skip.
            Op::Return if self.ends.len() == 1 => {}
            Op::Break | Op::Continue | Op::Return => self.go(&inst.op, None),
            Op::Const(t, v) => {
                let v = if *t == Type::Bool { v.wrapping_neg() } else { *v };
                self.values[first] = [Arg::ud(v as u32), Arg::ud((v >> 32) as u32)];
                self.words[first] = v % 4 == 0;
            }
            Op::Get(v) => {
                let from = self.vars[v.0 as usize];
                let (made, last) = (self.plan.made[first], self.plan.last[first]);
                let stays = !self.plan.sets[v.0 as usize].iter().any(|&at| at > made && at <= last);
                self.values[first] = if stays {
                    from
                } else if wide(self.s.vars[v.0 as usize]) {
                    from.map(|a| self.op(Opcode::Mov, Num::Ud, &[a]))
                } else {
                    [self.op(Opcode::Mov, Num::Ud, &[from[0]]), from[1]]
                };
            }
            Op::Set(v, a) => {
                let (to, from) = (self.vars[v.0 as usize], self.get2(*a));
                for k in 0..1 + usize::from(wide(self.s.vars[v.0 as usize])) {
                    self.into(to[k], Opcode::Mov, &[from[k].of(Num::Ud)]);
                }
            }
            Op::Output { slot, component, value } => {
                let to = self.output((slot * 4 + component) as usize);
                let from = self.get(*value).of(Num::Ud);
                self.into(to, Opcode::Mov, &[from]);
            }
            Op::Discard(on) => {
                let alive = self.alive().expect("it is asked for");
                let src = self.operands(Opcode::Cmp, &[self.get(*on), Arg::ud(0)]);
                // Clear stays clear: such a lane is not compared.
                self.put(Step::new(Opcode::Cmp, lanes).from(&src).test(test::EQUAL, alive).when(alive, false).lasting());
            }
            op => self.compute(inst, op)?,
        }
        Ok(())
    }

    /// Lanes leave a loop, one turn of it, or the shader.
    ///
    /// The manual sends `break` to the loop's `while` and `cont` too, and does not
    /// say how `while` tells them apart. So there is no `break`: a lane that is
    /// through says so, and `while` asks.
    fn go(&mut self, how: &Op, only: Option<u8>) {
        let near = self.end();
        let (op, far) = if *how == Op::Return {
            self.exit.1 = true;
            (Opcode::Halt, self.exit.0)
        } else {
            let turns = *self.loops.last().expect("the checker wants a loop");
            if *how == Op::Break {
                self.put(Step::new(Opcode::Mov, self.lanes).to(turns.left).from(&[Arg::ud(!0)]).within(only));
            }
            (Opcode::Cont, turns.end)
        };
        self.put(Step::new(op, self.lanes).within(only).jump(near, far).lasting());
    }

    fn compute(&mut self, inst: &Inst, op: &Op) -> Result<(), Error> {
        let first = inst.first.0 as usize;
        let one = |a: Arg| [a, Arg::ud(0)];
        match op {
            Op::Unary(op, a) => self.values[first] = self.unary(*op, *a)?,
            Op::Binary(op, a, b) => {
                let r = self.binary(*op, *a, *b)?;
                self.values[first] = r;
                let words = |v: Value| self.words[v.0 as usize];
                self.words[first] = match op {
                    Bin::Add | Bin::Sub | Bin::And => words(*a) && words(*b) || *op == Bin::And && (words(*a) || words(*b)),
                    Bin::Mul => words(*a) || words(*b),
                    Bin::Shl => words(*a) || self.constant(*b).is_some_and(|n| n & 31 >= 2),
                    _ => false,
                };
            }
            Op::Ternary(op, a, b, c) => self.values[first] = self.ternary(*op, *a, *b, *c)?,
            Op::Compare(op, a, b) => {
                self.values[first] = one(self.compares(*op, *a, *b)?);
                if !wide(self.of(*a)) {
                    self.held = Some(inst.first);
                }
            }
            Op::Select(on, a, b) => {
                self.check_value(*on);
                let (x, y) = (self.get2(*a), self.get2(*b));
                let low = self.choose(x[0], y[0]);
                self.values[first] = [low, if wide(self.of(*a)) { self.choose(x[1], y[1]) } else { Arg::ud(0) }];
            }
            Op::Convert(c, to, a) => self.values[first] = self.convert(*c, *to, *a)?,
            Op::Input { slot, component } => self.values[first] = one(self.input(*slot, *component)),
            Op::System(v) => self.values[first] = one(self.system(*v)),
            Op::RootWord(n) => self.values[first] = one(self.came.root(*n)),
            Op::Slope { y, fine, value } => {
                let v = self.get(*value).of(Num::F);
                self.values[first] = one(self.slope(*y, *fine, v));
            }
            _ => {
                let got = self.message(op, inst.count)?;
                for (k, a) in got.into_iter().enumerate().take(inst.count.into()) {
                    self.values[first + k] = one(a);
                }
            }
        }
        Ok(())
    }

    /// The differences within each quad.
    fn slope(&mut self, y: bool, fine: bool, v: Arg) -> Arg {
        let v = if v.is_each() { v } else { self.op(Opcode::Mov, Num::Ud, &[v.of(Num::Ud)]).of(Num::F) };
        let dst = self.new(Num::F);
        let across = if y { 2 } else { 1 };
        let all = self.lanes;
        let mut step = |lanes: u8, first: u8, region: (u8, u8, u8)| {
            let at = |lane: u16| v.skip(u16::from(first) * 4 + lane * 4).region(region.0, region.1, region.2);
            self.put(Step::new(Opcode::Add, lanes).first(first).to(dst.skip(u16::from(first) * 4)).from(&[at(across), at(0).neg()]));
        };
        match (y, fine) {
            (_, false) => step(all, 0, (4, 4, 0)),
            (false, true) => step(all, 0, (2, 2, 0)),
            // Both rows of a quad read the same two pairs.
            (true, true) => (0..all / 4).for_each(|q| step(4, q * 4, (0, 2, 1))),
        }
        dst
    }

    /// The numbers of the lanes, from 0 on.
    pub fn lane_numbers(&mut self) -> Arg {
        if let Some([a, _]) = self.known(Known::Lane) {
            return a;
        }
        let r = self.new(Num::Ud);
        let stride = |a: Arg, h: u8| a.region(h * 4, 4, h);
        self.put(Step::new(Opcode::Mov, 8).all().to(r).from(&[Arg::ud(0)]));
        self.put(Step::new(Opcode::Mov, 4).all().to(stride(r.skip(4), 2)).from(&[Arg::ud(1)]));
        for at in [8, 12] {
            let two = r.skip(at).region(4, 1, 0);
            self.put(Step::new(Opcode::Add, 2).all().to(r.skip(at).region(8, 2, 4)).from(&[two, Arg::ud(2)]));
        }
        self.put(Step::new(Opcode::Add, 4).all().to(r.skip(16)).from(&[r.skip(16).region(4, 4, 1), Arg::ud(4)]));
        if self.lanes == 16 {
            self.put(Step::new(Opcode::Add, 8).all().to(r.skip(GRF)).from(&[r, Arg::ud(8)]));
        }
        self.known.push((Known::Lane, [r, Arg::ud(0)]));
        r
    }
}

pub fn wide(t: Type) -> bool {
    matches!(t, Type::I64 | Type::F64)
}
