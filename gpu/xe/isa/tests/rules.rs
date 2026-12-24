//! Every rule refuses what it is for: each case is one step from something
//! allowed, and must be refused by just that rule.

use opos_gputypes::Error;
use opos_xe_isa::Num::{B, D, F, Hf, Ud, Uw, W};
use opos_xe_isa::{Depend, Desc, File, Instr, Message, Num, Opcode as O, Operand, Region, TokenUse, encode, math, region, sync, test};
use std::collections::BTreeSet;

fn to(num: Num, step: u8) -> Operand {
    Operand::grf(10, 0, num, Region::to(step))
}

fn from(reg: u8, num: Num) -> Operand {
    Operand::grf(reg, 0, num, region(O::Add, 0, 8, num, 1).unwrap())
}

fn regioned(reg: u8, sub: u8, num: Num, v: u8, w: u8, h: u8) -> Operand {
    Operand::grf(reg, sub, num, Region { v, w, h })
}

fn new(op: O, num: Num, count: usize) -> Instr {
    let sources: Vec<Operand> = (0..count).map(|n| Operand::grf(12 + 2 * n as u8, 0, num, region(op, n, 8, num, 1).unwrap())).collect();
    Instr::new(op, 8, to(num, 1), &sources)
}

fn of(base: Instr, change: impl FnOnce(&mut Instr)) -> Instr {
    let mut i = base;
    change(&mut i);
    i
}

fn message(change: impl FnOnce(&mut Instr, &mut Message)) -> Instr {
    let mut m = Message { unit: 10, descriptor: Desc::Imm(1 << 25 | 1 << 20), extended: Desc::Imm(1 << 6), end: false, alone: false, length: [1, 1] };
    let mut i = Instr::new(O::Send, 8, Operand::whole(10), &[Operand::whole(12), Operand::whole(20)]);
    change(&mut i, &mut m);
    i.message = Some(m);
    i
}

fn cases() -> Vec<(&'static str, Instr)> {
    let add = new(O::Add, F, 2);
    let ints = new(O::Add, D, 2);
    let mov = new(O::Mov, F, 1);
    let mad = new(O::Mad, F, 3);
    let inv = of(new(O::Math, F, 1), |i| i.function = math::INV);
    let div = of(new(O::Math, D, 2), |i| i.function = math::IDIV);
    let macros = of(new(O::Math, F, 2), |i| (i.function, i.condition) = (math::INVM, Some((0, 0))));
    let nop = Instr::new(O::Nop, 1, Operand::NOTHING, &[]);
    let wait = Instr { function: sync::ALLWR, ..Instr::new(O::Sync, 1, Operand::NOTHING, &[]) };
    let far = Instr { jump: [32, 64], ..Instr::new(O::If, 8, Operand::NOTHING, &[]) };
    let jmpi = Instr { jump: [32, 0], no_mask: true, ..Instr::new(O::Jmpi, 1, Operand::NOTHING, &[]) };
    let call = Instr { jump: [32, 0], ..Instr::new(O::Call, 8, Operand::whole(10), &[]) };
    let ret = Instr::new(O::Ret, 8, Operand::NOTHING, &[Operand::whole(12)]);
    let movi = Instr::new(O::Movi, 8, to(F, 1), &[Operand::reg(File::Address, 0, 0, F, Region { v: 1, w: 1, h: 0 })]);
    let acc = |reg, sub, num| Operand::reg(File::Accumulator, reg, sub, num, Region { v: 8, w: 8, h: 1 });
    let to_acc = |sub, num, h| Operand::reg(File::Accumulator, 0, sub, num, Region::to(h));
    let last = |change: fn(&mut Instr, &mut Message)| {
        message(|i, m| {
            (i.dst, i.src) = (Operand::NOTHING, [Some(Operand::whole(112)), Some(Operand::whole(120)), None]);
            (m.descriptor, m.end) = (Desc::Imm(1 << 25), true);
            change(i, m);
        })
    };
    let lt = Some((test::LT, 0));

    // What the cases change is itself allowed.
    for i in [add, ints, mov, mad, inv, div, macros, nop, wait, far, jmpi, call, ret, movi, message(|_, _| {}), last(|_, _| {})] {
        assert!(encode(&i).is_ok(), "{:?}: {i:?}", encode(&i));
    }
    vec![
        ("function of an instruction without", of(add, |i| i.function = 1)),
        ("message", of(add, |i| i.message = message(|_, _| {}).message)),
        ("message", of(message(|_, _| {}), |i| i.message = None)),
        ("jump of an instruction without", of(add, |i| i.jump = [16, 0])),
        ("operands of an instruction without", of(nop, |i| i.dst = to(F, 1))),
        ("lanes of an instruction without", of(nop, |i| i.lanes = 8)),
        ("dependency mark of an instruction without", of(nop, |i| i.depend = Depend::on(1))),
        ("number of sources", of(add, |i| i.src[1] = None)),
        ("number of sources", of(mov, |i| i.src[1] = i.src[0])),
        ("number of sources", message(|i, _| i.src[2] = i.src[1])),
        ("a jump writes nothing", of(far, |i| i.dst = to(F, 1))),
        ("jmpi is for one lane, without the mask", of(jmpi, |i| i.no_mask = false)),
        ("both of else's distances lead to endif", of(far, |i| i.op = O::Else)),
        ("call without a register for the way back", of(call, |i| i.dst = Operand::NOTHING)),
        ("ret reads the way back and writes nothing", of(ret, |i| i.src[0] = None)),
        ("number of lanes", of(add, |i| i.lanes = 3)),
        ("first lane", of(add, |i| i.first_lane = 4)),
        ("predicate", of(add, |i| i.predicate = Some((0, false, 14)))),
        ("condition", of(add, |i| i.condition = Some((7, 0)))),
        ("condition", of(add, |i| i.condition = Some((0, 0)))),
        ("predicate and condition share one flag", of(add, |i| (i.predicate, i.condition) = (Some((1, false, 1)), lt))),
        ("Xe-LP has one pipe", of(add, |i| i.depend.pipe = 1)),
        ("distance of a dependency", of(add, |i| i.depend = Depend::on(8))),
        ("token", of(add, |i| i.depend = Depend::token(16, TokenUse::WaitRead))),
        ("only messages and math set tokens", of(add, |i| i.depend = Depend::token(0, TokenUse::Set))),
        ("a distance goes with a token set by messages and math, or waited for (written) by others", of(add, |i| i.depend = Depend::token(0, TokenUse::WaitRead).and_on(1))),
        ("a distance goes with a token set by messages and math, or waited for (written) by others", of(inv, |i| i.depend = Depend::token(0, TokenUse::WaitWrite).and_on(1))),
        ("condition or saturation of an instruction without", of(far, |i| i.saturate = true)),
        ("predicate of an instruction without", of(wait, |i| i.predicate = Some((0, false, 1)))),
        ("operands of sync", of(wait, |i| i.dst = to(F, 1))),
        ("sync has no lanes", of(wait, |i| i.lanes = 8)),
        ("function of sync", of(wait, |i| i.function = 1)),
        ("only allrd and allwr take tokens", of(wait, |i| (i.function, i.src[0]) = (sync::BAR, Some(Operand::int(Ud, 1))))),
        ("tokens of sync", of(wait, |i| i.src[0] = Some(Operand::int(Ud, 0x10000)))),
        ("a jump by a distance and a register", of(jmpi, |i| i.src[0] = Some(Operand::whole(12)))),
        ("both distances in a pair of registers", Instr::new(O::Brc, 8, Operand::NOTHING, &[Operand::grf(12, 1, Ud, Region::SCALAR)])),
        ("a jump leads to an instruction", of(jmpi, |i| i.jump[0] = 8)),
        ("second distance of a jump without", of(jmpi, |i| i.jump[1] = 16)),
        ("not as Operand::whole gives it", of(call, |i| i.dst = to(Ud, 1))),
        ("not as Operand::whole gives it", message(|i, _| i.dst = to(F, 1))),
        ("call and ret use a pair of registers", of(ret, |i| i.src[0] = Some(Operand::grf(12, 1, Ud, Region::SCALAR)))),
        // Messages.
        ("unit of a message", message(|_, m| m.unit = 1)),
        ("registers of a message", message(|i, _| i.src[0] = Some(Operand::grf(12, 1, Ud, Region::SCALAR)))),
        ("registers of a message", message(|i, m| (i.src[1], m.length[1], m.extended) = (Some(Operand::whole(127)), 2, Desc::Imm(2 << 6)))),
        ("a message needs its first registers", message(|i, _| i.src[0] = None)),
        ("length of a message", message(|_, m| m.length[0] = 2)),
        ("length of an answer", message(|i, _| i.dst = Operand::NOTHING)),
        ("registers of an answer", message(|i, m| (i.dst, m.descriptor) = (Operand::whole(127), Desc::Imm(1 << 25 | 2 << 20)))),
        ("a descriptor is only in a0.0", message(|_, m| m.descriptor = Desc::Address(2))),
        ("low bits of the extended descriptor", message(|_, m| m.extended = Desc::Imm(1 << 6 | 1))),
        ("length of a message's second part", message(|_, m| m.length[1] = 2)),
        ("an extended descriptor is in a0.0 to a0.7", message(|_, m| m.extended = Desc::Address(8))),
        ("a message has at most 15 registers", message(|_, m| (m.descriptor, m.length[0]) = (Desc::Imm(15 << 25 | 1 << 20), 15))),
        ("the parts of a message overlap", message(|i, _| i.src[1] = i.src[0])),
        ("the last message has no answer, and goes to neither nobody nor the sampler", last(|_, m| m.unit = 2)),
        ("the last message lies in r112 to r127", last(|i, _| i.src[1] = Some(Operand::whole(20)))),
        // Types and modifiers.
        ("function of math", of(inv, |i| i.function = 9)),
        ("types", of(add, |i| i.src[1] = Some(from(14, D)))),
        ("types", new(O::Mul, D, 2)),
        ("types", of(new(O::Add, Num::Df, 2), |i| i.lanes = 4)),
        ("a math macro writes a flag", of(macros, |i| i.condition = None)),
        ("math has no condition", of(inv, |i| i.condition = Some((0, 0)))),
        ("lanes times bytes above 64", of(add, |i| i.lanes = 32)),
        ("a logic instruction has no absolute value", of(new(O::And, D, 2), |i| i.src[0] = i.src[0].map(Operand::absolute))),
        ("a logic instruction only tests for zero, and does not saturate", of(new(O::And, D, 2), |i| i.condition = lt)),
        ("addc and subb have no source modifiers or saturation", of(new(O::Addc, Ud, 2), |i| i.saturate = true)),
        ("a bit instruction has no modifiers", of(new(O::Bfrev, Ud, 1), |i| i.condition = lt)),
        ("a rotation has no source modifiers or saturation", of(new(O::Ror, Ud, 2), |i| i.saturate = true)),
        ("cmpn needs lt or ge and does not saturate", of(new(O::Cmpn, F, 2), |i| i.condition = Some((test::EQ, 0)))),
        ("a comparison needs a condition and does not saturate", new(O::Cmp, F, 2)),
        ("csel needs a condition and has no predicate", new(O::Csel, F, 3)),
        ("sel needs a condition or a predicate, not both", new(O::Sel, F, 2)),
        ("frc does not saturate", of(new(O::Frc, F, 1), |i| i.saturate = true)),
        ("lzd does not saturate", of(new(O::Lzd, Ud, 1), |i| i.saturate = true)),
        ("movi has no modifiers or condition", of(movi, |i| i.condition = lt)),
        ("mach has no condition or saturation", of(new(O::Mach, D, 2), |i| i.condition = lt)),
        ("mach's src1 has no modifiers", of(new(O::Mach, D, 2), |i| i.src[1] = i.src[1].map(Operand::negated))),
        ("mach to unsigned takes signed sources only as absolute values", of(new(O::Mach, Ud, 2), |i| i.src[0] = Some(from(12, D)))),
        ("a dword times fewer bits takes no source modifiers", of(new(O::Mul, D, 2), |i| i.src = [Some(from(12, D).negated()), Some(from(14, W)), None])),
        ("a dword's product has no condition or saturation", of(new(O::Mul, D, 2), |i| (i.src[1], i.saturate) = (Some(from(14, W)), true))),
        ("integer division has no source modifiers", of(div, |i| i.src[0] = i.src[0].map(Operand::negated))),
        // Destinations.
        ("a destination is a register", of(add, |i| i.dst = Operand::float(1.0))),
        ("a destination has no modifiers", of(add, |i| i.dst = i.dst.negated())),
        ("stride of a destination", of(add, |i| i.dst = to(F, 0))),
        ("stride of a destination", of(mad, |i| i.dst = to(F, 4))),
        ("register of a math macro", of(macros, |i| i.dst = Operand::grf(10, 9, F, Region::to(1)))),
        ("stride of a math macro", of(macros, |i| i.dst = to(F, 2))),
        ("register within its 32 bytes", of(add, |i| i.dst = Operand::grf(10, 8, F, Region::to(1)))),
        ("math works on general registers", of(inv, |i| i.dst = to_acc(0, F, 1))),
        ("a three-source destination is aligned to 64 bits", of(mad, |i| i.dst = Operand::grf(10, 1, F, Region::to(1)))),
        ("register file", of(new(O::Bfe, Ud, 3), |i| (i.lanes, i.dst, i.src) = (1, Operand::reg(File::Address, 0, 0, Ud, Region::to(1)), i.src.map(|_| Some(Operand::whole(12)))))),
        ("an operand spans more than two registers", of(add, |i| i.dst = to(F, 4))),
        ("register", of(of(add, |i| i.lanes = 16), |i| i.dst = Operand::grf(127, 0, F, Region::to(1)))),
        ("register", of(ints, |i| i.dst = Operand::reg(File::Accumulator, 1, 0, D, Region::to(1)))),
        // Sources.
        ("an immediate in this place", of(add, |i| i.src[0] = Some(Operand::float(1.0)))),
        ("an immediate in this place", of(mad, |i| i.src[2] = Some(Operand::float(1.0)))),
        ("an immediate has 16 or 32 bits", of(ints, |i| i.src[1] = Some(Operand::int(B, 1)))),
        ("an immediate's bits above its type", of(ints, |i| i.src[1] = Some(Operand::Imm { num: W, bits: 0x10000 }))),
        ("region", of(add, |i| i.src[0] = Some(regioned(12, 0, F, 3, 1, 0)))),
        ("a row longer than the lanes", of(add, |i| i.lanes = 4)),
        ("a row of one with a stride", of(add, |i| i.src[0] = Some(regioned(12, 0, F, 1, 1, 1)))),
        ("a region of one element with a stride", of(mov, |i| (i.lanes, i.src[0]) = (1, Some(regioned(12, 0, F, 1, 1, 0))))),
        ("a row without a stride", of(add, |i| i.src[0] = Some(regioned(12, 0, F, 0, 2, 0)))),
        ("rows that do not follow each other", of(add, |i| i.src[0] = Some(regioned(12, 0, F, 16, 8, 1)))),
        ("a region src2 of a three-source instruction cannot say", of(mad, |i| i.src[2] = Some(regioned(16, 0, F, 4, 4, 1)))),
        ("a region three-source instructions cannot say", of(mad, |i| i.src[0] = Some(regioned(12, 0, F, 2, 2, 1)))),
        ("a three-source operand is aligned to 16 bits", of(new(O::Mad, W, 3), |i| i.src[0] = Some(regioned(12, 1, B, 8, 8, 1)))),
        ("a source that is no register", of(add, |i| i.src[0] = Some(Operand::reg(File::Null, 0, 0, F, Region::SCALAR)))),
        ("only src0 is outside the general registers", of(add, |i| i.src[1] = Some(acc(0, 0, F)))),
        ("a math macro reads whole registers, 8 lanes", of(macros, |i| i.src[0] = Some(Operand::grf(12, 0, F, Region::SCALAR)))),
        ("a row crosses a register", of(add, |i| i.src[0] = Some(regioned(12, 4, F, 8, 8, 1)))),
        ("movi reads r[a0.0] or r[a0.8], region <1;1,0>", of(movi, |i| i.src[0] = Some(from(12, F)))),
        ("movi writes a general register", of(movi, |i| i.dst = Operand::null(F))),
        ("movi has 8 indices", of(movi, |i| (i.lanes, i.dst, i.src[0]) = (16, to(Hf, 1), Some(Operand::reg(File::Address, 0, 0, Hf, Region { v: 1, w: 1, h: 0 }))))),
        ("movi writes packed, aligned to 16 bytes", of(movi, |i| i.dst = to(F, 2))),
        ("movi writes one register", of(movi, |i| i.dst = Operand::grf(10, 4, F, Region::to(1)))),
        // Conversions.
        ("integers to half floats and back: aligned to 32 bits", of(mov, |i| (i.dst, i.src[0]) = (Operand::grf(10, 1, Hf, Region::to(2)), Some(from(12, W))))),
        ("integers to half floats and back: a stride of 32 bits", of(mov, |i| (i.dst, i.src[0]) = (to(Hf, 1), Some(from(12, W))))),
        ("packed half floats from floats: at most 8 lanes", of(mov, |i| (i.lanes, i.dst) = (16, to(Hf, 1)))),
        ("packed half floats from floats: at half the source's offset", of(mov, |i| (i.lanes, i.dst, i.src[0]) = (4, Operand::grf(10, 2, Hf, Region::to(1)), Some(regioned(12, 0, F, 4, 4, 1))))),
        ("packed half floats from floats: within 16 bytes", of(mov, |i| (i.dst, i.src[0]) = (Operand::grf(10, 4, Hf, Region::to(1)), Some(regioned(12, 0, F, 0, 1, 0))))),
        ("a narrower result needs a stride as wide as what is computed", of(ints, |i| i.dst = to(W, 1))),
        ("a narrower result lies in the lowest or second place of its lane", of(ints, |i| i.dst = Operand::grf(10, 2, B, Region::to(4)))),
        ("the first half writes what the second reads", of(add, |i| (i.lanes, i.dst) = (16, Operand::grf(13, 0, F, Region::to(1))))),
        // Accumulators.
        ("accumulator", of(mov, |i| (i.dst, i.src[0]) = (to_acc(0, F, 1), Some(acc(0, 0, F))))),
        ("accumulator", of(new(O::Mul, W, 2), |i| i.src[0] = Some(Operand::reg(File::Accumulator, 0, 0, W, Region { v: 8, w: 8, h: 1 })))),
        ("words to every second place of an accumulator, from an odd one", of(new(O::Add, W, 2), |i| i.dst = to_acc(1, W, 2))),
        ("packed half floats from floats to an accumulator", of(mov, |i| i.dst = to_acc(0, Hf, 1))),
        ("two accumulators", of(add, |i| (i.dst, i.src[0]) = (to_acc(0, F, 1), Some(acc(1, 0, F))))),
        ("packed half floats from within an accumulator", of(new(O::Add, Hf, 2), |i| i.src[0] = Some(acc(0, 8, Hf)))),
        ("an accumulator is read as the destination lies", of(add, |i| i.src[0] = Some(Operand::reg(File::Accumulator, 0, 0, F, Region::SCALAR)))),
        // Math and three sources.
        ("math on half floats: at most 8 lanes", of(inv, |i| (i.lanes, i.dst, i.src[0]) = (16, to(Hf, 1), Some(regioned(12, 0, Hf, 16, 16, 1))))),
        ("integer division: at most 8 lanes", of(div, |i| i.lanes = 16)),
        ("the remainder needs a register", of(div, |i| i.dst = Operand::grf(127, 0, D, Region::to(1)))),
        ("math reads evenly", of(inv, |i| i.src[0] = Some(regioned(12, 0, F, 8, 4, 1)))),
        ("math reads and writes with one stride", of(inv, |i| i.dst = to(F, 2))),
        ("math reads and writes the same places of registers", of(inv, |i| (i.lanes, i.dst, i.src[0]) = (4, Operand::grf(10, 4, F, Region::to(1)), Some(regioned(12, 0, F, 4, 4, 1))))),
        ("src1 and src2 have no bytes", of(new(O::Mad, W, 3), |i| i.src[1] = Some(Operand::grf(14, 0, B, Region::SCALAR)))),
        ("src2 is aligned to 64 bits", of(mad, |i| (i.lanes, i.src) = (4, [Some(Operand::grf(12, 0, F, Region::SCALAR)), Some(Operand::grf(14, 0, F, Region::SCALAR)), Some(regioned(16, 1, F, 4, 4, 1))]))),
        ("src2 lies as the destination does", of(mad, |i| i.dst = to(F, 2))),
        ("register within its 32 bytes", of(new(O::Add, Uw, 2), |i| i.src[0] = Some(Operand::grf(12, 16, Uw, Region::SCALAR)))),
    ]
}

#[test]
fn each_refuses_what_it_is_for() {
    let mut wrong = Vec::new();
    for (rule, i) in cases() {
        if encode(&i) != Err(Error::Invalid(rule)) {
            wrong.push(format!("{rule}\n    {:?} for {i:?}", encode(&i)));
        }
    }
    assert!(wrong.is_empty(), "{} cases:\n{}", wrong.len(), wrong.join("\n"));
}

/// The rules' texts are taken from their source, so none goes untested.
#[test]
fn every_rule_has_a_case() {
    let source = include_str!("../src/rules.rs");
    let code: String = source.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
    let texts: BTreeSet<&str> = code.split('"').skip(1).step_by(2).collect();
    let tried: BTreeSet<&str> = cases().iter().map(|c| c.0).collect();
    assert_eq!(texts.difference(&tried).collect::<Vec<_>>(), Vec::<&&str>::new(), "rules without a case");
}
