//! An instruction's bytes. What `rules` lets through fits its fields.

use crate::bits::{self, register, stride, Bits, Field};
use crate::ops::{self, Shape};
use crate::{rules, Depend, Desc, File, Instr, Message, Num, Opcode, Operand, Region, TokenUse};
use opos_gputypes::Error;

pub fn encode(instr: &Instr) -> Result<[u8; 16], Error> {
    let op = rules::check(instr)?;
    let mut b = Bits::default();
    b.put(bits::OPCODE, op.code);
    b.put(bits::MARK, mark(instr.depend));
    b.put(bits::LANES, instr.lanes.trailing_zeros());
    b.put(bits::FIRST, u32::from(instr.first_lane / 4));
    b.put(bits::NO_MASK, instr.no_mask.into());
    b.put(bits::SATURATE, instr.saturate.into());
    b.put(bits::WRITE_ACC, ops::writes_accumulator(instr.op).into());
    if let Some((flag, invert, how)) = instr.predicate {
        b.put(bits::PREDICATE, how.into());
        b.put(bits::INVERT, invert.into());
        b.put(bits::FLAG, flag_bits(flag));
    }
    if let Some((test, flag)) = instr.condition {
        b.put(bits::TEST, test.into());
        if instr.predicate.is_none() {
            b.put(bits::FLAG, flag_bits(flag));
        }
    }
    let [src0, src1, src2] = instr.src;
    match op.shape {
        Shape::Bare => {}
        Shape::Sync => {
            b.put(bits::TEST, instr.function.into());
            b.put((48, 2), 1);
            if let Some(Operand::Imm { bits, .. }) = src0 {
                b.put((40, 4), Num::Ud.code());
                b.put((46, 1), 1);
                b.put((96, 32), bits as u32);
            }
        }
        Shape::One | Shape::Two | Shape::Indexed | Shape::Math => {
            let math = op.shape == Shape::Math;
            if math {
                b.put(bits::TEST, instr.function.into());
            }
            let special = math && instr.function >= crate::math::INVM;
            destination(&mut b, instr.dst, special);
            source(&mut b, src0, &SRC0, op.shape == Shape::Indexed, special);
            source(&mut b, src1, &SRC1, false, special);
        }
        Shape::Three => three(&mut b, instr.dst, [src0, src1, src2]),
        Shape::Send => {
            if let Some(m) = instr.message {
                message(&mut b, &m, instr.dst, src0, src1);
            }
        }
        Shape::Jump { both, .. } => jump(&mut b, instr, both),
        Shape::Call => {
            b.put((50, 14), place(instr.dst, false));
            jump(&mut b, instr, false);
        }
        Shape::Return => jump(&mut b, instr, false),
    }
    Ok(b.0.to_le_bytes())
}

/// f0.0, f0.1, f1.0, f1.1 are 0 to 3: the register's bit above the half's.
fn flag_bits(flag: u8) -> u32 {
    flag.into()
}

fn mark(d: Depend) -> u32 {
    let distance = u32::from(d.distance);
    match d.token {
        None => distance,
        Some((token, _)) if distance > 0 => 0x80 | distance << 4 | u32::from(token),
        Some((token, how)) => {
            let kind = match how {
                TokenUse::WaitWrite => 2,
                TokenUse::WaitRead => 3,
                TokenUse::Set => 4,
            };
            kind << 4 | u32::from(token)
        }
    }
}

/// Register, place in it and file: 14 bits. `special`: `sub` is an accumulator.
fn place(operand: Operand, special: bool) -> u32 {
    let Operand::Reg { file, reg, sub, num, .. } = operand else { return 0 };
    let (general, number) = register(file, reg);
    let byte = if special { u32::from(sub) } else { u32::from(sub) * num.size() };
    number << 6 | byte << 1 | general
}

fn modifier(operand: Operand) -> u32 {
    let Operand::Reg { negate, abs, .. } = operand else { return 0 };
    u32::from(negate) << 1 | u32::from(abs)
}

/// An immediate of 32 bits; 16 bits are written twice.
fn immediate(num: Num, bits: u64) -> u32 {
    if num.size() == 2 { (bits as u32) << 16 | bits as u32 } else { bits as u32 }
}

fn destination(b: &mut Bits, dst: Operand, special: bool) {
    if let Operand::Reg { num, region, .. } = dst {
        b.put((36, 4), num.code());
        b.put((48, 2), stride(region.h));
        b.put((50, 14), place(dst, special));
    }
}

/// Where a source of one- and two-source instructions has its fields.
struct Places {
    num: Field,
    modifier: Field,
    immediate: Field,
    /// `h`; the register follows.
    start: u32,
}
const SRC0: Places = Places { num: (40, 4), modifier: (44, 2), immediate: (46, 1), start: 64 };
const SRC1: Places = Places { num: (88, 4), modifier: (120, 2), immediate: (47, 1), start: 96 };

fn source(b: &mut Bits, src: Option<Operand>, at: &Places, indexed: bool, special: bool) {
    let Some(src) = src else { return };
    b.put(at.num, src.num().code());
    match src {
        Operand::Imm { num, bits } => {
            b.put(at.immediate, 1);
            b.put((96, 32), immediate(num, bits));
        }
        Operand::Reg { sub, .. } if indexed => {
            // r[a0.sub]<1,0>: an address register for each element, no offset.
            b.put((at.start + 12, 4), sub.into());
            b.put((at.start + 16, 1), 1);
            b.put((at.start + 20, 4), 15);
        }
        Operand::Reg { region: Region { v, w, h }, .. } => {
            b.put(at.modifier, modifier(src));
            b.put((at.start, 2), stride(h));
            b.put((at.start + 2, 14), place(src, special));
            b.put((at.start + 17, 3), w.trailing_zeros());
            b.put((at.start + 20, 4), stride(v));
        }
    }
}

/// Two bits for the size, one for signed; float is said once for all.
fn short(num: Num) -> u32 {
    num.code() & 7
}

fn three(b: &mut Bits, dst: Operand, src: [Option<Operand>; 3]) {
    b.put((39, 1), dst.num().float().into());
    b.put((36, 3), short(dst.num()));
    if let Operand::Reg { region, .. } = dst {
        b.put((48, 1), u32::from(region.h / 2));
        b.put((50, 14), place(dst, false));
    }
    let [Some(src0), Some(src1), Some(src2)] = src else { return };
    b.put((40, 3), short(src0.num()));
    b.put((88, 3), short(src1.num()));
    b.put((80, 3), short(src2.num()));
    b.put((44, 2), modifier(src0));
    b.put((86, 2), modifier(src1));
    b.put((84, 2), modifier(src2));
    // v is 0, 1, 4 or 8, in two bits that stand apart.
    let row = |v: u8| if v < 4 { u32::from(v) } else { u32::from(v / 4 + 1) };
    match src0 {
        Operand::Imm { bits, .. } => {
            b.put((46, 1), 1);
            b.put((64, 16), bits as u32);
        }
        Operand::Reg { region, .. } => {
            b.put((35, 1), row(region.v) & 1);
            b.put((43, 1), row(region.v) >> 1);
            b.put((64, 2), stride(region.h));
            b.put((66, 14), place(src0, false));
        }
    }
    if let Operand::Reg { region, .. } = src1 {
        b.put((83, 1), row(region.v) & 1);
        b.put((91, 1), row(region.v) >> 1);
        b.put((96, 2), stride(region.h));
        b.put((98, 14), place(src1, false));
    }
    match src2 {
        Operand::Imm { bits, .. } => {
            b.put((47, 1), 1);
            b.put((112, 16), bits as u32);
        }
        Operand::Reg { region, .. } => {
            b.put((112, 2), stride(region.h));
            b.put((114, 14), place(src2, false));
        }
    }
}

/// The parts of the descriptor and the extended one that stand in the
/// instruction: where each begins in the descriptor, and its field.
pub const DESCRIPTOR: &[(u32, Field)] = &[(0, (81, 11)), (11, (113, 9)), (20, (51, 5)), (25, (67, 4)), (29, (71, 1)), (30, (122, 2))];
pub const EXTENDED: &[(u32, Field)] = &[(6, (99, 5)), (11, (35, 13)), (24, (64, 2)), (26, (96, 2)), (28, (124, 4))];

fn message(b: &mut Bits, m: &Message, dst: Operand, src0: Option<Operand>, src1: Option<Operand>) {
    let mut whole = |operand: Option<Operand>, file: u32, number: u32| {
        if let Some(Operand::Reg { file: File::Grf, reg, .. }) = operand {
            b.put((file, 1), 1);
            b.put((number, 8), reg.into());
        }
    };
    whole(Some(dst), 50, 56);
    whole(src0, 66, 72);
    whole(src1, 98, 104);
    b.put(bits::TEST, m.unit.into());
    b.put((34, 1), m.end.into());
    b.put((33, 1), m.alone.into());
    match m.descriptor {
        Desc::Imm(value) => scatter(b, DESCRIPTOR, value),
        Desc::Address(_) => b.put((48, 1), 1),
    }
    match m.extended {
        Desc::Imm(value) => scatter(b, EXTENDED, value),
        Desc::Address(n) => {
            b.put((49, 1), 1);
            b.put((40, 3), n.into());
        }
    }
}

fn scatter(b: &mut Bits, parts: &[(u32, Field)], value: u32) {
    for &(from, field) in parts {
        b.put(field, value >> from & ((1 << field.1) - 1));
    }
}

fn jump(b: &mut Bits, instr: &Instr, both: bool) {
    if let Some(src) = instr.src[0] {
        b.put((66, 14), place(src, false));
        return;
    }
    if instr.op == Opcode::Ret {
        return;
    }
    b.put((46, 1), 1);
    b.put((96, 32), instr.jump[0] as u32);
    if both {
        b.put((47, 1), 1);
        b.put((64, 32), instr.jump[1] as u32);
    }
}
