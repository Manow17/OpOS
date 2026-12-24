//! Bytes read back. Whatever is read must encode to the same bytes, so bits
//! that must be zero and everything `rules` forbids are errors here too.

use crate::bits::{self, from_register, from_stride, Bits, Field};
use crate::encode::{encode, DESCRIPTOR, EXTENDED};
use crate::make::{src2, width};
use crate::ops::{self, Shape};
use crate::{Depend, Desc, File, Instr, Message, Num, Operand, Region, TokenUse, EARLY_OUT};
use opos_gputypes::Error;

pub fn decode(bytes: &[u8; 16]) -> Result<Instr, Error> {
    let instr = read(Bits(u128::from_le_bytes(*bytes)))?;
    if encode(&instr)? == *bytes { Ok(instr) } else { Err(Error::Invalid("bits that must be zero")) }
}

fn read(b: Bits) -> Result<Instr, Error> {
    let op = ops::from_code(b.get(bits::OPCODE)).ok_or(Error::Invalid("opcode"))?;
    let mut i = Instr::new(op.op, 1 << b.get(bits::LANES), Operand::NOTHING, &[]);
    i.first_lane = b.get(bits::FIRST) as u8 * 4;
    i.no_mask = b.get(bits::NO_MASK) == 1;
    i.saturate = op.shape != Shape::Send && b.get(bits::SATURATE) == 1; // a message's end stands there
    i.depend = mark(b.get(bits::MARK), ops::out_of_order(op.op))?;
    let flag = b.get(bits::FLAG) as u8;
    if b.get(bits::PREDICATE) != 0 {
        i.predicate = Some((flag, b.get(bits::INVERT) == 1, b.get(bits::PREDICATE) as u8));
    }
    let test = b.get(bits::TEST) as u8;
    match op.shape {
        Shape::Bare => {}
        Shape::Sync => {
            i.function = test;
            if b.get((46, 1)) == 1 {
                i.src[0] = Some(Operand::Imm { num: Num::Ud, bits: b.get((96, 32)).into() });
            }
        }
        Shape::One | Shape::Two | Shape::Indexed | Shape::Math => {
            let math = op.shape == Shape::Math;
            let special = math && test >= crate::math::INVM;
            if math {
                i.function = test;
            } else if test != 0 {
                i.condition = Some((test, flag));
            }
            if special {
                i.condition = Some((EARLY_OUT, flag));
            }
            i.dst = operand(b, (50, 14), number(b, (36, 4))?, Region::to(from_stride(b.get((48, 2)))), 0, special)?;
            let two = op.shape == Shape::Two || math && matches!(test, crate::math::IDIV | crate::math::IQOT | crate::math::IREM | crate::math::INVM);
            i.src[0] = Some(source(b, [40, 44, 46, 64], op.shape == Shape::Indexed, special)?);
            if two {
                i.src[1] = Some(source(b, [88, 120, 47, 96], false, special)?);
            }
        }
        Shape::Three => {
            if test != 0 {
                i.condition = Some((test, flag));
            }
            three(b, &mut i)?;
        }
        Shape::Send => {
            i.dst = whole(b, 50, 56)?.unwrap_or(Operand::NOTHING);
            i.src = [whole(b, 66, 72)?, whole(b, 98, 104)?, None];
            i.message = Some(message(b, test));
        }
        Shape::Jump { .. } | Shape::Call | Shape::Return => {
            if op.shape == Shape::Call {
                i.dst = operand(b, (50, 14), Num::Ud, Region::SCALAR, 0, false)?;
            }
            if b.get((46, 1)) == 1 {
                i.jump = [b.signed(96), 0];
                if b.get((47, 1)) == 1 {
                    i.jump[1] = b.signed(64);
                }
            } else {
                i.src[0] = Some(operand(b, (66, 14), Num::Ud, Region::SCALAR, 0, false)?);
            }
        }
    }
    Ok(i)
}

fn mark(m: u32, out_of_order: bool) -> Result<Depend, Error> {
    let (high, low) = (m >> 4 & 7, m as u8 & 15);
    let how = match (m >> 7, high) {
        (0, 0) => return Ok(Depend::on(low)),
        (0, 2) => TokenUse::WaitWrite,
        (0, 3) => TokenUse::WaitRead,
        (0, 4) => TokenUse::Set,
        (0, _) | (_, 0) => return Err(Error::Invalid("dependency mark")),
        _ if out_of_order => TokenUse::Set,
        _ => TokenUse::WaitWrite,
    };
    Ok(Depend::token(low, how).and_on(if m >> 7 == 1 { high as u8 } else { 0 }))
}

fn number(b: Bits, field: Field) -> Result<Num, Error> {
    Num::from_code(b.get(field)).ok_or(Error::Invalid("number type"))
}

fn operand(b: Bits, (at, _): Field, num: Num, region: Region, modifier: u32, special: bool) -> Result<Operand, Error> {
    let (file, reg) = from_register(b.get((at, 1)), b.get((at + 6, 8))).ok_or(Error::Invalid("register file"))?;
    let byte = b.get((at + 1, 5));
    let unit = if special { 1 } else { num.size() };
    if !byte.is_multiple_of(unit) {
        return Err(Error::Invalid("register not aligned"));
    }
    Ok(Operand::Reg { file, reg, sub: (byte / unit) as u8, num, region, negate: modifier & 2 != 0, abs: modifier & 1 != 0 })
}

/// `at`: number, modifier, the immediate's bit, `h`.
fn source(b: Bits, [num, modifier, immediate, start]: [u32; 4], indexed: bool, special: bool) -> Result<Operand, Error> {
    let num = number(b, (num, 4))?;
    if b.get((immediate, 1)) == 1 {
        // The codes of bytes are those of packed vectors here.
        let bits = match num.size() {
            1 => return Err(Error::Invalid("packed vector")),
            2 => b.get((96, 16)),
            _ => b.get((96, 32)),
        };
        return Ok(Operand::Imm { num, bits: bits.into() });
    }
    if indexed {
        return Ok(Operand::reg(File::Address, 0, b.get((start + 12, 4)) as u8, num, Region { v: 1, w: 1, h: 0 }));
    }
    let region = Region { v: from_stride(b.get((start + 20, 4))), w: 1 << b.get((start + 17, 3)), h: from_stride(b.get((start, 2))) };
    operand(b, (start + 2, 14), num, region, b.get((modifier, 2)), special)
}

fn three(b: Bits, i: &mut Instr) -> Result<(), Error> {
    let float = b.get((39, 1)) << 3;
    let num = |at: u32| Num::from_code(b.get((at, 3)) | float).ok_or(Error::Invalid("number type"));
    i.dst = operand(b, (50, 14), num(36)?, Region::to(1 << b.get((48, 1))), 0, false)?;
    let row = |low: u32, high: u32, h: u32| {
        let v = [0, 1, 4, 8][(b.get((high, 1)) << 1 | b.get((low, 1))) as usize];
        let h = from_stride(b.get((h, 2)));
        Region { v, w: width(v, h), h }
    };
    i.src[0] = Some(if b.get((46, 1)) == 1 {
        Operand::Imm { num: num(40)?, bits: b.get((64, 16)).into() }
    } else {
        operand(b, (66, 14), num(40)?, row(35, 43, 64), b.get((44, 2)), false)?
    });
    i.src[1] = Some(operand(b, (98, 14), num(88)?, row(83, 91, 96), b.get((86, 2)), false)?);
    i.src[2] = Some(if b.get((47, 1)) == 1 {
        Operand::Imm { num: num(80)?, bits: b.get((112, 16)).into() }
    } else {
        let region = src2(i.lanes.min(32), num(80)?, from_stride(b.get((112, 2))));
        operand(b, (114, 14), num(80)?, region, b.get((84, 2)), false)?
    });
    Ok(())
}

fn whole(b: Bits, file: u32, number: u32) -> Result<Option<Operand>, Error> {
    match (b.get((file, 1)), b.get((number, 8))) {
        (1, reg) => Ok(Some(Operand::whole(reg as u8))),
        (_, 0) => Ok(None),
        _ => Err(Error::Invalid("register file")),
    }
}

fn message(b: Bits, unit: u8) -> Message {
    let gather = |parts: &[(u32, Field)]| parts.iter().fold(0, |all, &(from, field)| all | b.get(field) << from);
    let mut length = [0; 2];
    let descriptor = if b.get((48, 1)) == 1 {
        Desc::Address(0)
    } else {
        let value = gather(DESCRIPTOR);
        length[0] = (value >> 25 & 15) as u8;
        Desc::Imm(value)
    };
    let extended = if b.get((49, 1)) == 1 {
        Desc::Address(b.get((40, 3)) as u8)
    } else {
        let value = gather(EXTENDED);
        length[1] = (value >> 6 & 31) as u8;
        Desc::Imm(value)
    };
    Message { unit, descriptor, extended, end: b.get((34, 1)) == 1, alone: b.get((33, 1)) == 1, length }
}
