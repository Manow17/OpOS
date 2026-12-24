//! Every form: candidates of every kind, of which `encode` keeps the allowed.

use crate::make::region;
use crate::ops::{Op, Shape, OPS};
use crate::{encode, math, sync, test, Depend, Desc, File, Instr, Message, Num, Opcode, Operand, Region, TokenUse, EACH_LANE, EARLY_OUT, TOKENS};
use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;

/// One of every form: each Opcode with each Num and operand kind the manual allows; the compiler makes no other.
///
/// Registers, immediates and distances stand for all others. For each opcode
/// (and function of `Math`): every combination of number types with every
/// kind of source; on the first of these every condition, flag, predicate,
/// number of lanes, first lane and dependency mark; and on the first for each
/// type of the destination every region, stride, place and modifier.
pub fn forms() -> Vec<Instr> {
    let mut all = Forms::default();
    for op in OPS {
        let bases = match op.shape {
            Shape::Bare => vec![Instr::new(op.op, 1, Operand::NOTHING, &[])],
            Shape::Sync => synchronizing(),
            Shape::One | Shape::Two | Shape::Three => all.typed(op, 0),
            Shape::Math => (0..16).flat_map(|f| all.typed(op, f)).collect(),
            Shape::Indexed => indexed(op.op),
            Shape::Send => messages(op.op),
            Shape::Jump { .. } | Shape::Call | Shape::Return => jumps(op),
        };
        all.0.extend(bases.iter().filter(|i| encode(i).is_ok()));
        let mut varied = Vec::new();
        for base in bases.iter().filter(|i| encode(i).is_ok()) {
            let (function, num) = (base.function, base.dst.num());
            if !varied.iter().any(|(f, _)| *f == function) {
                all.vary(base);
            }
            if !varied.contains(&(function, num)) {
                all.operands(base);
                varied.push((function, num));
            }
        }
    }
    let mut seen = BTreeSet::new();
    all.0.retain(|i| encode(i).is_ok_and(|bytes| seen.insert(bytes)));
    all.0
}

#[derive(Default)]
struct Forms(Vec<Instr>);

const SMALL: [Num; 8] = [Num::F, Num::Hf, Num::D, Num::Ud, Num::W, Num::Uw, Num::B, Num::Ub];
const REGISTERS: [u8; 3] = [12, 14, 16];

/// How a source is given.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Every,
    One,
    Immediate,
}

fn immediate(num: Num) -> Operand {
    match num {
        Num::F => Operand::float(1.5),
        Num::Hf => Operand::int(num, 0x3e00),
        _ => Operand::int(num, 7),
    }
}

/// The step in elements that puts elements `bytes` apart, if there is one.
fn step(num: Num, bytes: u32) -> Option<u8> {
    let step = (bytes / num.size()) as u8;
    matches!(step, 1 | 2 | 4).then_some(step)
}

impl Forms {
    fn keep(&mut self, i: Instr) {
        if encode(&i).is_ok() {
            self.0.push(i);
        }
    }

    /// Every combination of types and kinds of sources, with 8 lanes. A
    /// source is spread as the widest type needs it.
    fn typed(&self, op: &Op, function: u8) -> Vec<Instr> {
        let count = match op.shape {
            Shape::One => 1,
            Shape::Two => 2,
            Shape::Three => 3,
            _ => 1 + usize::from(matches!(function, math::IDIV | math::IQOT | math::IREM | math::INVM)),
        };
        let mut made = Vec::new();
        for dst in SMALL {
            for types in 0..SMALL.len().pow(count as u32) {
                let num = |n: usize| SMALL[types / SMALL.len().pow(n as u32) % SMALL.len()];
                let widest = (0..count).map(|n| num(n).size()).fold(dst.size(), u32::max);
                for kinds in 0..3usize.pow(count as u32) {
                    let kind = |n: usize| [Kind::Every, Kind::One, Kind::Immediate][kinds / 3usize.pow(n as u32) % 3];
                    if let Some(i) = self.one(op, function, dst, widest, count, &num, &kind) {
                        made.push(i);
                    }
                }
            }
        }
        made
    }

    #[allow(clippy::too_many_arguments)]
    fn one(&self, op: &Op, function: u8, dst: Num, widest: u32, count: usize, num: &dyn Fn(usize) -> Num, kind: &dyn Fn(usize) -> Kind) -> Option<Instr> {
        let special = op.shape == Shape::Math && function >= math::INVM;
        let mut sources = Vec::new();
        for (n, reg) in REGISTERS.iter().enumerate().take(count) {
            let num = num(n);
            sources.push(match kind(n) {
                Kind::Immediate => immediate(num),
                Kind::One => Operand::grf(*reg, 0, num, Region::SCALAR),
                Kind::Every if special => Operand::grf(*reg, n as u8 + 1, num, Region { v: 8, w: 8, h: 1 }),
                // Spread like the widest, else packed.
                Kind::Every => {
                    let spread = [step(num, widest), Some(1)].into_iter().flatten();
                    let mut fitting = spread.filter_map(|s| region(op.op, n, 8, num, s));
                    Operand::grf(*reg, 0, num, fitting.next()?)
                }
            });
        }
        // Unsigned from signed: `mach` wants the absolute value.
        if op.op == Opcode::Mach && dst == Num::Ud && sources[0].num() == Num::D {
            sources[0] = sources[0].absolute();
        }
        [step(dst, widest), step(dst, 4), Some(1), Some(2)].into_iter().flatten().find_map(|s| {
            let mut i = Instr::new(op.op, 8, Operand::grf(10, 0, dst, Region::to(s)), &sources);
            i.function = function;
            if special {
                i.condition = Some((EARLY_OUT, 0));
            } else if matches!(op.op, Opcode::Cmp | Opcode::Cmpn | Opcode::Csel) {
                i.condition = Some((test::LT, 0));
            } else if op.op == Opcode::Sel {
                i.predicate = Some((0, false, EACH_LANE));
            }
            encode(&i).is_ok().then_some(i)
        })
    }

    /// Everything about `base` but its operands.
    fn vary(&mut self, base: &Instr) {
        self.lanes(base);
        for depend in marks() {
            self.keep(Instr { depend, ..*base });
        }
        for flag in 0..4 {
            for how in 1..=13 {
                for invert in [false, true] {
                    let predicate = Some((flag, invert, how));
                    self.keep(Instr { predicate, condition: base.condition.map(|c| (c.0, flag)), ..*base });
                    // `sel` with a condition is another form than with a predicate.
                    self.keep(Instr { predicate, condition: Some((test::NE, flag)), ..*base });
                }
            }
            for what in EARLY_OUT..=test::UN {
                self.keep(Instr { predicate: None, condition: Some((what, flag)), ..*base });
            }
        }
        self.keep(Instr { no_mask: true, ..*base });
    }

    fn operands(&mut self, base: &Instr) {
        self.keep(Instr { saturate: true, ..*base });
        self.places(base);
        for n in 0..3 {
            self.source(base, n);
        }
    }

    fn lanes(&mut self, base: &Instr) {
        for lanes in [1, 2, 4, 8, 16, 32] {
            for first_lane in (0..32).step_by(4) {
                let mut i = Instr { lanes, first_lane, ..*base };
                // The same types over so many lanes: whatever regions they need.
                for n in 0..3 {
                    if let Some(Operand::Reg { file: File::Grf, reg, sub, num, region: r, .. }) = base.src[n]
                        && base.message.is_none()
                    {
                        let small = if lanes == 32 { Num::Hf } else { num };
                        let steps = if r.w > 1 { r.h } else { r.v };
                        i.src[n] = region(base.op, n, lanes, small, steps).map(|r| Operand::grf(reg, sub, small, r));
                    }
                }
                if let (32, Operand::Reg { file: File::Grf, reg, sub, region, .. }) = (lanes, base.dst)
                    && base.message.is_none()
                {
                    i.dst = Operand::grf(reg, sub, Num::Hf, region);
                }
                self.keep(i);
                self.keep(Instr { lanes, first_lane, ..*base });
            }
        }
    }

    /// Destinations: every file, place and stride.
    fn places(&mut self, base: &Instr) {
        let Operand::Reg { num, .. } = base.dst else { return };
        for (file, last) in FILES {
            for reg in 0..=last {
                for num in [num, Num::Ud, Num::Uw] {
                    for sub in 0..16 {
                        for h in [1, 2, 4] {
                            for lanes in [1, 8] {
                                let mut i = Instr { lanes, dst: Operand::reg(file, reg, sub, num, Region::to(h)), ..*base };
                                if lanes == 1 {
                                    for s in &mut i.src {
                                        *s = s.map(scalar);
                                    }
                                }
                                self.keep(i);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Source `n`: its modifiers, regions, places and files.
    fn source(&mut self, base: &Instr, n: usize) {
        let Some(Operand::Reg { file: File::Grf, reg, num, region, .. }) = base.src[n] else { return };
        let mut put = |lanes: u8, operand: Operand| {
            let mut i = Instr { lanes, ..*base };
            i.src[n] = Some(operand);
            if lanes == 1 {
                for s in &mut i.src {
                    *s = s.map(scalar);
                }
                i.src[n] = Some(operand);
            }
            self.keep(i);
        };
        for (negate, abs) in [(false, true), (true, false), (true, true)] {
            put(base.lanes, Operand::Reg { file: File::Grf, reg, sub: 0, num, region, negate, abs });
        }
        for sub in 0..32 {
            put(base.lanes, Operand::grf(reg, sub, num, region));
            put(1, Operand::grf(reg, sub, num, Region::SCALAR));
        }
        for v in [0, 1, 2, 4, 8, 16, 32] {
            for w in [1, 2, 4, 8, 16] {
                for h in [0, 1, 2, 4] {
                    put(base.lanes, Operand::grf(reg, 0, num, Region { v, w, h }));
                }
            }
        }
        for (file, last) in FILES {
            for reg in 0..=last {
                for num in [num, Num::Ud, Num::D, Num::Uw, Num::W] {
                    for sub in 0..16 {
                        put(base.lanes, Operand::reg(file, reg, sub, num, region));
                        put(1, Operand::reg(file, reg, sub, num, Region::SCALAR));
                    }
                }
            }
        }
    }
}

/// The files outside the general registers, with their last register.
const FILES: [(File, u8); 6] = [(File::Null, 0), (File::Address, 0), (File::Accumulator, 1), (File::Flag, 1), (File::Ip, 0), (File::Grf, 0)];

fn scalar(o: Operand) -> Operand {
    match o {
        Operand::Reg { file, reg, sub, num, .. } => Operand::reg(file, reg, sub, num, Region::SCALAR),
        Operand::Imm { .. } => o,
    }
}

fn marks() -> impl Iterator<Item = Depend> {
    let tokens = (0..TOKENS).flat_map(|t| [TokenUse::Set, TokenUse::WaitWrite, TokenUse::WaitRead].map(|how| Depend::token(t, how)));
    let alone = tokens.clone().chain([Depend::default()]);
    alone.flat_map(|d| (0..8).map(move |distance| d.and_on(distance))).filter(|d| *d != Depend::default())
}

fn synchronizing() -> Vec<Instr> {
    let mut all = Vec::new();
    for function in [sync::NOP, sync::ALLRD, sync::ALLWR, sync::BAR, sync::HOST] {
        for tokens in [None, Some(1), Some(5), Some(0x8000), Some(0xffff)] {
            let sources: Vec<Operand> = tokens.iter().map(|t| Operand::int(Num::Ud, *t)).collect();
            all.push(Instr { function, ..Instr::new(Opcode::Sync, 1, Operand::NOTHING, &sources) });
        }
    }
    all
}

fn indexed(op: Opcode) -> Vec<Instr> {
    let mut all = Vec::new();
    for num in SMALL {
        for sub in [0, 8] {
            let from = Operand::reg(File::Address, 0, sub, num, Region { v: 1, w: 1, h: 0 });
            all.push(Instr::new(op, 8, Operand::grf(10, 0, num, Region::to(1)), &[from]));
        }
    }
    all
}

/// A descriptor of `parts` registers and an answer of `answer`.
fn descriptor(parts: u8, answer: u32, function: u32) -> Desc {
    Desc::Imm(u32::from(parts) << 25 | answer << 20 | function)
}

fn messages(op: Opcode) -> Vec<Instr> {
    let mut all = Vec::new();
    let mut put = |unit: u8, dst: Option<u8>, src: [Option<u8>; 2], length: [u8; 2], descriptor: Desc, extended: Desc, end: bool| {
        let whole = |r: Option<u8>| r.map_or(Operand::NOTHING, Operand::whole);
        let mut i = Instr::new(op, 8, whole(dst), &[]);
        i.src = [src[0].map(Operand::whole), src[1].map(Operand::whole), None];
        i.message = Some(Message { unit, descriptor, extended, end, alone: false, length });
        all.push(i);
    };
    for unit in 0..16 {
        put(unit, Some(10), [Some(12), None], [2, 0], descriptor(2, 4, 0x0002_a001), Desc::Imm(0), false);
        put(unit, None, [Some(12), Some(16)], [1, 4], descriptor(1, 0, 0x0000_5e07), Desc::Imm(4 << 6), false);
        put(unit, None, [Some(120), Some(112)], [7, 8], descriptor(7, 0, 0x0003_1000), Desc::Imm(8 << 6), true);
        put(unit, None, [Some(127), None], [1, 0], descriptor(1, 0, 0), Desc::Imm(0), true);
    }
    // Each bit of both descriptors, and each way to give them by register.
    for bit in 0..32 {
        put(10, Some(10), [Some(12), None], [1, 0], Desc::Imm(1 << 25 | 1 << 20 | 1 << bit), Desc::Imm(0), false);
        put(10, Some(10), [Some(12), Some(20)], [1, 1], descriptor(1, 1, 0), Desc::Imm(1 << 6 | 1 << bit), false);
    }
    for (parts, second, answer) in (1..=15).flat_map(|p| (0..=15).map(move |s| (p, s, u32::from(p + s) + 1))) {
        put(12, Some(10), [Some(40), (second > 0).then_some(60)], [parts, second], descriptor(parts, answer, 0), Desc::Imm(u32::from(second) << 6), false);
    }
    for n in 0..8 {
        put(5, Some(10), [Some(12), Some(20)], [1, 0], descriptor(1, 1, 0), Desc::Address(n), false);
        put(5, Some(10), [Some(12), Some(20)], [0, 0], Desc::Address(0), Desc::Address(n), false);
        put(5, Some(10), [Some(12), Some(20)], [0, 1], Desc::Address(n), Desc::Imm(1 << 6), false);
    }
    all
}

fn jumps(op: &Op) -> Vec<Instr> {
    let mut all = Vec::new();
    let dst = if op.shape == Shape::Call { Operand::whole(10) } else { Operand::NOTHING };
    let lanes = if op.op == Opcode::Jmpi { 1 } else { 8 };
    let base = Instr { no_mask: op.op == Opcode::Jmpi, ..Instr::new(op.op, lanes, dst, &[]) };
    for jump in [[32, 0], [-64, 0], [32, 64], [64, 64], [0, 0], [16, 16], [-32, 48]] {
        all.push(Instr { jump, ..base });
    }
    for sub in 0..8 {
        let mut i = base;
        i.src[0] = Some(Operand::grf(12, sub, Num::Ud, Region::SCALAR));
        all.push(i);
    }
    all
}
