//! What the manual allows. Used by `encode`, and through it by `decode`.
//!
//! Tiger Lake's volume 2a gives each instruction's types and restrictions;
//! volume 9, "Register Region Restrictions", the regions; "Accumulator
//! Restrictions" the accumulator. A rule here is one the bits could break
//! without a sound: the hardware would compute something else.

use crate::make::{src2, width};
use crate::ops::{self, Op, Shape};
use crate::{math, sync, test, Depend, Desc, File, Instr, Message, Num, Opcode, Operand, Region, TokenUse, EARLY_OUT, REGISTERS, TOKENS};
use opos_gputypes::Error;

type Checked = Result<(), Error>;

fn need(holds: bool, rule: &'static str) -> Checked {
    if holds { Ok(()) } else { Err(Error::Invalid(rule)) }
}

pub fn check(i: &Instr) -> Result<&'static Op, Error> {
    let op = ops::of(i.op).ok_or(Error::Unsupported)?;
    lanes(i, op.shape)?;
    marks(i.depend, i.op)?;
    need(i.function == 0 || matches!(op.shape, Shape::Math | Shape::Sync), "function of an instruction without")?;
    need(i.message.is_some() == (op.shape == Shape::Send), "message")?;
    let jumps = matches!(op.shape, Shape::Jump { .. } | Shape::Call);
    need(jumps || i.jump == [0; 2], "jump of an instruction without")?;
    match op.shape {
        Shape::Bare => {
            need(i.dst == Operand::NOTHING && i.src == [None; 3], "operands of an instruction without")?;
            need(i.lanes == 1 && i.first_lane == 0 && !i.no_mask, "lanes of an instruction without")?;
            need(i.depend == Depend::default(), "dependency mark of an instruction without")?;
            plain(i, false)?;
        }
        Shape::Sync => synchronize(i)?,
        Shape::One | Shape::Two | Shape::Three | Shape::Math | Shape::Indexed => arithmetic(i, op.shape)?,
        Shape::Send => {
            plain(i, true)?;
            need(i.src[2].is_none(), "number of sources")?;
            if let Some(m) = &i.message {
                message(m, i)?;
            }
        }
        Shape::Jump { both, register } => {
            need(i.dst == Operand::NOTHING, "a jump writes nothing")?;
            plain(i, !matches!(i.op, Opcode::Else | Opcode::Endif))?;
            jump(i, both, register)?;
            need(i.op != Opcode::Jmpi || i.lanes == 1 && i.first_lane == 0 && i.no_mask, "jmpi is for one lane, without the mask")?;
            need(i.op != Opcode::Else || i.jump[0] == i.jump[1], "both of else's distances lead to endif")?;
        }
        Shape::Call | Shape::Return => {
            plain(i, true)?;
            if op.shape == Shape::Call {
                need(i.dst != Operand::NOTHING, "call without a register for the way back")?;
                pair(i.dst)?;
                jump(i, false, true)?;
            } else {
                need(i.dst == Operand::NOTHING && i.src[0].is_some(), "ret reads the way back and writes nothing")?;
                pair(i.src[0].unwrap_or(Operand::NOTHING))?;
                jump(i, false, true)?;
            }
        }
    }
    Ok(op)
}

fn lanes(i: &Instr, shape: Shape) -> Checked {
    need(i.lanes.is_power_of_two() && i.lanes <= 32, "number of lanes")?;
    need(i.first_lane.is_multiple_of(4) && i.first_lane.is_multiple_of(i.lanes) && i.first_lane < 32, "first lane")?;
    if let Some((flag, _, how)) = i.predicate {
        need(flag < 4 && (1..=13).contains(&how), "predicate")?;
    }
    if let Some((what, flag)) = i.condition {
        let known = if shape == Shape::Math { what == EARLY_OUT } else { (test::EQ..=test::LE).contains(&what) || matches!(what, test::OV | test::UN) };
        need(flag < 4 && known, "condition")?;
        need(i.predicate.is_none_or(|p| p.0 == flag), "predicate and condition share one flag")?;
    }
    Ok(())
}

fn marks(d: Depend, op: Opcode) -> Checked {
    need(d.pipe == 0, "Xe-LP has one pipe")?;
    need(d.distance < 8, "distance of a dependency")?;
    let Some((token, how)) = d.token else { return Ok(()) };
    need(token < TOKENS, "token")?;
    let beside = ops::out_of_order(op);
    need(how != TokenUse::Set || beside, "only messages and math set tokens")?;
    let usual = if beside { TokenUse::Set } else { TokenUse::WaitWrite };
    need(d.distance == 0 || how == usual, "a distance goes with a token set by messages and math, or waited for (written) by others")
}

/// Neither a condition nor saturation; a predicate only where `predicate`.
fn plain(i: &Instr, predicate: bool) -> Checked {
    need(i.condition.is_none() && !i.saturate, "condition or saturation of an instruction without")?;
    need(predicate || i.predicate.is_none(), "predicate of an instruction without")
}

fn synchronize(i: &Instr) -> Checked {
    plain(i, false)?;
    need(i.dst == Operand::NOTHING && i.src[1..] == [None; 2], "operands of sync")?;
    need(i.lanes == 1 && i.first_lane == 0, "sync has no lanes")?;
    need(matches!(i.function, sync::NOP | sync::ALLRD | sync::ALLWR | sync::BAR | sync::HOST), "function of sync")?;
    match i.src[0] {
        None => Ok(()),
        Some(Operand::Imm { num: Num::Ud, bits: 1..=0xffff }) => need(matches!(i.function, sync::ALLRD | sync::ALLWR), "only allrd and allwr take tokens"),
        _ => Err(Error::Invalid("tokens of sync")),
    }
}

// Jumps.

fn jump(i: &Instr, both: bool, register: bool) -> Checked {
    need(i.src[1..] == [None; 2], "number of sources")?;
    if let Some(src) = i.src[0] {
        need(register && i.jump == [0; 2], "a jump by a distance and a register")?;
        let sub = whole(src)?;
        return need(!both || sub % 2 == 0, "both distances in a pair of registers");
    }
    need(i.jump.iter().all(|j| j % 16 == 0), "a jump leads to an instruction")?;
    need(both || i.jump[1] == 0, "second distance of a jump without")
}

/// `Operand::whole`, or another place in the register, which is given back.
fn whole(o: Operand) -> Result<u8, Error> {
    match o {
        Operand::Reg { file: File::Grf, reg, sub: sub @ 0..8, num: Num::Ud, region: Region::SCALAR, negate: false, abs: false } if u32::from(reg) < REGISTERS => Ok(sub),
        _ => Err(Error::Invalid("not as Operand::whole gives it")),
    }
}

/// Two 32-bit numbers, aligned to them.
fn pair(o: Operand) -> Checked {
    need(whole(o)? % 2 == 0, "call and ret use a pair of registers")
}

// Messages.

fn message(m: &Message, i: &Instr) -> Checked {
    need(m.unit < 14 && m.unit != 1, "unit of a message")?;
    let start = |o: Operand| match o {
        Operand::Reg { reg, .. } if whole(o)? == 0 => Ok(u32::from(reg)),
        _ => Err(Error::Invalid("registers of a message")),
    };
    let dst = if i.dst == Operand::NOTHING { None } else { Some(start(i.dst)?) };
    let (src0, src1) = (i.src[0].map(start).transpose()?, i.src[1].map(start).transpose()?);
    let src0 = src0.ok_or(Error::Invalid("a message needs its first registers"))?;
    let fits = |start: u32, count: u32| start + count.max(1) <= REGISTERS;
    let mut lengths = [m.length[0].into(), m.length[1].into()];
    match m.descriptor {
        Desc::Imm(value) => {
            let answer = value >> 20 & 31;
            lengths[0] = value >> 25 & 15;
            need(lengths[0] == u32::from(m.length[0]) && lengths[0] > 0, "length of a message")?;
            need(answer <= 16 && dst.is_some() == (answer > 0), "length of an answer")?;
            need(dst.is_none_or(|d| fits(d, answer)), "registers of an answer")?;
        }
        Desc::Address(n) => need(n == 0, "a descriptor is only in a0.0")?,
    }
    match m.extended {
        Desc::Imm(value) => {
            lengths[1] = value >> 6 & 31;
            need(value & 63 == 0, "low bits of the extended descriptor")?;
            need(lengths[1] == u32::from(m.length[1]) && src1.is_some() == (lengths[1] > 0), "length of a message's second part")?;
        }
        Desc::Address(n) => need(n < 8, "an extended descriptor is in a0.0 to a0.7")?,
    }
    need(lengths[0] + lengths[1] <= 15, "a message has at most 15 registers")?;
    need(fits(src0, lengths[0]) && src1.is_none_or(|s| fits(s, lengths[1])), "registers of a message")?;
    need(src1.is_none_or(|s| src0 + lengths[0].max(1) <= s || s + lengths[1].max(1) <= src0), "the parts of a message overlap")?;
    if m.end {
        need(dst.is_none() && !matches!(m.unit, 0 | 2), "the last message has no answer, and goes to neither nobody nor the sampler")?;
        need(src0 >= 112 && src1.is_none_or(|s| s >= 112), "the last message lies in r112 to r127")?;
    }
    Ok(())
}

// Arithmetic.

/// How many sources, and whether the math function is a macro.
fn sources(i: &Instr, shape: Shape) -> Result<usize, Error> {
    Ok(match shape {
        Shape::Two => 2,
        Shape::Three => 3,
        Shape::Math => match i.function {
            math::INV..=math::COS | math::RSQTM => 1,
            math::IDIV | math::IQOT | math::IREM | math::INVM => 2,
            _ => return Err(Error::Invalid("function of math")),
        },
        _ => 1,
    })
}

fn arithmetic(i: &Instr, shape: Shape) -> Checked {
    let count = sources(i, shape)?;
    need(i.src.iter().take_while(|s| s.is_some()).count() == count && i.src[count..].iter().all(Option::is_none), "number of sources")?;
    let mut src = [Operand::NOTHING; 3];
    for (to, from) in src.iter_mut().zip(i.src.iter().flatten()) {
        *to = *from;
    }
    let src = &src[..count];
    need(types(i, src), "types")?;
    modifiers(i, src)?;
    let special = shape == Shape::Math && i.function >= math::INVM;
    if special {
        need(i.condition.is_some(), "a math macro writes a flag")?;
    } else {
        need(shape != Shape::Math || i.condition.is_none(), "math has no condition")?;
    }
    let most = src.iter().map(|s| s.num().size()).fold(i.dst.num().size(), u32::max);
    need(u32::from(i.lanes) * most <= 64, "lanes times bytes above 64")?;
    destination(i, shape, special)?;
    for (n, s) in src.iter().enumerate() {
        source(i, shape, n, *s, special)?;
    }
    if shape == Shape::Indexed {
        return indexed(i);
    }
    conversion(i, src)?;
    accumulators(i, src)?;
    if !special {
        overlap(i, src)?;
    }
    match shape {
        Shape::Math => math_rules(i, src),
        Shape::Three => three(i, src),
        _ => Ok(()),
    }
}

fn is_int(n: Num) -> bool {
    n.size() <= 4 && !n.float()
}

fn byte(n: Num) -> bool {
    n.size() == 1
}

/// The table "Src Types, Dst Types" of each instruction, and the mixing of
/// both floats that volume 9 allows.
fn types(i: &Instr, src: &[Operand]) -> bool {
    use Num::{Hf, D, F, Ud, Uw, W};
    let dst = i.dst.num();
    let all = |f: &dyn Fn(Num) -> bool| src.iter().all(|s| f(s.num()));
    let float = |n: Num| matches!(n, F | Hf);
    let signless = |n: Num| matches!(n, Num::Ub | Uw | Ud);
    let same = all(&|n| n == dst);
    // One float for all, or the half ones where they may stand among others.
    let floats = |mixed: usize| float(dst) && all(&float) && (same || src.iter().skip(mixed).all(|s| s.num() == F));
    let dwords = src.iter().filter(|s| s.num().size() == 4).count();
    match i.op {
        Opcode::Mov => (is_int(dst) || float(dst)) && all(&|n| is_int(n) || float(n)),
        Opcode::Movi => same && (is_int(dst) || float(dst)),
        Opcode::Sel => is_int(dst) && all(&is_int) || float(dst) && same,
        Opcode::Cmp => is_int(dst) && all(&is_int) || floats(2),
        Opcode::Cmpn => is_int(dst) && all(&is_int) || float(dst) && same,
        Opcode::Add => (is_int(dst) || float(dst)) && all(&is_int) || floats(2),
        Opcode::And | Opcode::Or | Opcode::Xor | Opcode::Not | Opcode::Shl | Opcode::Asr | Opcode::Avg => is_int(dst) && all(&is_int),
        Opcode::Shr => signless(dst) && all(&signless),
        Opcode::Ror | Opcode::Rol => matches!(dst, Uw | Ud) && all(&|n| matches!(n, Uw | Ud)),
        // A dword only as src0, times fewer bits; bytes with words are words.
        Opcode::Mul => {
            let narrow = match src.iter().map(|s| s.num().size()).max() {
                Some(1) => is_int(dst),
                Some(2) => is_int(dst) && !byte(dst),
                _ => !byte(dst) && dwords == 1 && src[0].num().size() == 4,
            };
            all(&is_int) && !float(dst) && narrow || floats(1)
        }
        Opcode::Mac => is_int(dst) && all(&|n| is_int(n) && n.size() < 4) || floats(1),
        Opcode::Mach => dst == D && same || dst == Ud && all(&|n| matches!(n, D | Ud)),
        Opcode::Addc | Opcode::Subb | Opcode::Bfrev => dst == Ud && same,
        Opcode::Frc | Opcode::Rndu | Opcode::Rndd | Opcode::Rnde | Opcode::Rndz => dst == F && same,
        Opcode::Lzd => dst == Ud && all(&is_int),
        Opcode::Fbh => dst == Ud && all(&|n| matches!(n, D | Ud)),
        Opcode::Fbl => dst == Ud && all(&|n| n == Ud),
        Opcode::Cbit => dst == Ud && all(&signless),
        // Their immediates have 16 bits.
        Opcode::Bfe | Opcode::Bfi2 => matches!(dst, D | Ud) && src.iter().all(|s| s.num() == dst || matches!(s, Operand::Imm { num: Uw | W, .. })),
        Opcode::Bfi1 => matches!(dst, D | Ud) && same,
        Opcode::Csel => matches!(dst, F | Hf | D | W) && same,
        Opcode::Mad => {
            let whole = is_int(dst) && !byte(dst) && all(&is_int);
            let product = src.iter().skip(1).filter(|s| s.num().size() == 4).count();
            whole && product < 2 && (product == 0 || dst.size() == 4) || floats(2)
        }
        Opcode::Math => match i.function {
            math::IDIV | math::IQOT | math::IREM => matches!(dst, D | Ud) && same,
            _ => floats(2),
        },
        _ => false,
    }
}

fn modifiers(i: &Instr, src: &[Operand]) -> Checked {
    let any = |f: &dyn Fn(bool, bool) -> bool| src.iter().any(|s| matches!(*s, Operand::Reg { negate, abs, .. } if f(negate, abs)));
    let used = any(&|n, a| n || a);
    let integers = src.iter().all(|s| is_int(s.num()));
    let wide = src.iter().any(|s| s.num().size() == 4);
    let equality = |i: &Instr| i.condition.is_none_or(|c| matches!(c.0, test::EQ | test::NE));
    use Opcode as O;
    match i.op {
        O::And | O::Or | O::Xor | O::Not => {
            need(!any(&|_, a| a), "a logic instruction has no absolute value")?;
            need(!i.saturate && equality(i), "a logic instruction only tests for zero, and does not saturate")
        }
        O::Addc | O::Subb => need(!used && !i.saturate, "addc and subb have no source modifiers or saturation"),
        O::Bfe | O::Bfi1 | O::Bfi2 | O::Bfrev | O::Cbit | O::Fbh | O::Fbl => need(!used && !i.saturate && i.condition.is_none(), "a bit instruction has no modifiers"),
        O::Ror | O::Rol => need(!used && !i.saturate, "a rotation has no source modifiers or saturation"),
        O::Cmpn => need(matches!(i.condition, Some((test::LT | test::GE, _))) && !i.saturate, "cmpn needs lt or ge and does not saturate"),
        O::Cmp => need(i.condition.is_some() && !i.saturate, "a comparison needs a condition and does not saturate"),
        O::Csel => need(i.condition.is_some() && i.predicate.is_none(), "csel needs a condition and has no predicate"),
        O::Sel => need(i.condition.is_some() != i.predicate.is_some(), "sel needs a condition or a predicate, not both"),
        O::Frc => need(!i.saturate, "frc does not saturate"),
        O::Lzd => need(!i.saturate, "lzd does not saturate"),
        O::Movi => need(!used && i.condition.is_none(), "movi has no modifiers or condition"),
        O::Mach => {
            need(!i.saturate && i.condition.is_none(), "mach has no condition or saturation")?;
            need(!matches!(i.src[1], Some(Operand::Reg { negate, abs, .. }) if negate || abs), "mach's src1 has no modifiers")?;
            let made = src.iter().all(|s| i.dst.num() == Num::D || s.num() == Num::Ud || matches!(s, Operand::Reg { abs: true, negate: false, .. }));
            need(made, "mach to unsigned takes signed sources only as absolute values")
        }
        O::Mul | O::Mac | O::Mad if integers => {
            let factors = if i.op == O::Mad { &src[1..] } else { src };
            let mixed = factors.iter().any(|s| s.num().size() == 4);
            need(!mixed || !used, "a dword times fewer bits takes no source modifiers")?;
            need(!(if i.op == O::Mad { mixed } else { wide }) || !i.saturate && i.condition.is_none(), "a dword's product has no condition or saturation")
        }
        O::Math if i.function >= math::IDIV && i.function <= math::IREM => need(!used, "integer division has no source modifiers"),
        _ => Ok(()),
    }
}

/// The bytes from an operand's register to the end of what `lanes` lanes
/// touch, if no row crosses a register.
fn extent(sub: u32, size: u32, lanes: u32, r: Region) -> Option<u32> {
    let (v, w, h) = (u32::from(r.v), u32::from(r.w), u32::from(r.h));
    let row = |n: u32| (sub + n * v) * size;
    let long = ((w - 1) * h + 1) * size;
    let rows = lanes / w;
    let whole = (0..rows).all(|n| row(n) / 32 == (row(n) + long - 1) / 32);
    whole.then(|| row(rows - 1) + long)
}

fn destination(i: &Instr, shape: Shape, special: bool) -> Checked {
    let Operand::Reg { file, reg, sub, num, region, negate, abs } = i.dst else { return Err(Error::Invalid("a destination is a register")) };
    need(!negate && !abs, "a destination has no modifiers")?;
    let strides: &[u8] = if shape == Shape::Three { &[1, 2] } else { &[1, 2, 4] };
    need(strides.contains(&region.h), "stride of a destination")?;
    if special {
        need(file == File::Grf && u32::from(reg) < REGISTERS && sub <= 8, "register of a math macro")?;
        return need(region.h == 1, "stride of a math macro");
    }
    need(u32::from(sub) * num.size() < 32, "register within its 32 bytes")?;
    let bytes = (u32::from(sub) + u32::from(i.lanes - 1) * u32::from(region.h) + 1) * num.size();
    placed(file, reg, sub, num, bytes)?;
    match (shape, file) {
        (Shape::Math, File::Grf) => Ok(()),
        (Shape::Math, _) => Err(Error::Invalid("math works on general registers")),
        (Shape::Three, File::Grf) => need(u32::from(sub) * num.size() % 8 == 0, "a three-source destination is aligned to 64 bits"),
        (Shape::Three, File::Null | File::Accumulator) => need(sub == 0, "a three-source destination is aligned to 64 bits"),
        (Shape::Three, _) => Err(Error::Invalid("register file")),
        _ => Ok(()),
    }
}

/// Whether the file has such a register and holds `bytes` from its start on.
fn placed(file: File, reg: u8, sub: u8, num: Num, bytes: u32) -> Checked {
    let reg = u32::from(reg);
    need(bytes <= 64, "an operand spans more than two registers")?;
    let holds = match file {
        File::Null => reg == 0 && sub == 0,
        File::Grf => reg * 32 + bytes <= REGISTERS * 32,
        File::Address => reg == 0 && bytes <= 32 && matches!(num, Num::Uw | Num::W | Num::Ud | Num::D),
        // acc1 is for floats; integers have more bits than registers in acc0.
        File::Accumulator => !byte(num) && if num.float() { reg * 32 + bytes <= 64 } else { reg == 0 && bytes <= 32 },
        File::Flag => reg * 4 + bytes <= 8 && matches!(num, Num::Uw | Num::W | Num::Ud | Num::D),
        File::Ip => reg == 0 && sub == 0 && bytes == 4 && matches!(num, Num::Ud | Num::D),
    };
    need(holds, "register")
}

fn source(i: &Instr, shape: Shape, place: usize, s: Operand, special: bool) -> Checked {
    let (file, reg, sub, num, region) = match s {
        Operand::Imm { num, bits } => {
            let where_ = match shape {
                Shape::Two => place == 1,
                Shape::Three => place != 1 && i.op != Opcode::Csel && num.size() == 2,
                Shape::Math => !special && (place == 1 || i.src[1].is_none()),
                _ => shape == Shape::One,
            };
            need(where_, "an immediate in this place")?;
            need(!byte(num), "an immediate has 16 or 32 bits")?;
            return need(bits >> (num.size() * 8) == 0, "an immediate's bits above its type");
        }
        Operand::Reg { file, reg, sub, num, region, .. } => (file, reg, sub, num, region),
    };
    if shape == Shape::Indexed {
        return Ok(());
    }
    let Region { v, w, h } = region;
    need((v == 0 || v.is_power_of_two() && v <= 32) && w.is_power_of_two() && w <= 16 && matches!(h, 0 | 1 | 2 | 4), "region")?;
    need(w <= i.lanes, "a row longer than the lanes")?;
    need(w > 1 || h == 0, "a row of one with a stride")?;
    need(i.lanes > 1 || v == 0, "a region of one element with a stride")?;
    need(v > 0 || h > 0 || w == 1, "a row without a stride")?;
    need(w != i.lanes || h == 0 || v == w * h, "rows that do not follow each other")?;
    if shape == Shape::Three {
        if place == 2 {
            need(region == src2(i.lanes, num, h), "a region src2 of a three-source instruction cannot say")?;
        } else {
            need(matches!(v, 0 | 1 | 4 | 8) && w == width(v, h), "a region three-source instructions cannot say")?;
            need(u32::from(sub) * num.size() % 2 == 0, "a three-source operand is aligned to 16 bits")?;
        }
    }
    need(file != File::Null, "a source that is no register")?;
    let general = match (shape, place) {
        (Shape::Math, _) => file == File::Grf,
        (Shape::Three, 0) => matches!(file, File::Grf | File::Accumulator),
        (_, 0) => true,
        _ => file == File::Grf,
    };
    need(general, "only src0 is outside the general registers")?;
    if special {
        return need(u32::from(reg) < REGISTERS && sub <= 8 && region == (Region { v: 8, w: 8, h: 1 }) && i.lanes == 8, "a math macro reads whole registers, 8 lanes");
    }
    need(u32::from(sub) * num.size() < 32, "register within its 32 bytes")?;
    let bytes = extent(sub.into(), num.size(), i.lanes.into(), region).ok_or(Error::Invalid("a row crosses a register"))?;
    placed(file, reg, sub, num, bytes)
}

fn indexed(i: &Instr) -> Checked {
    let Some(Operand::Reg { file: File::Address, reg: 0, sub: 0 | 8, region: Region { v: 1, w: 1, h: 0 }, .. }) = i.src[0] else {
        return Err(Error::Invalid("movi reads r[a0.0] or r[a0.8], region <1;1,0>"));
    };
    let Operand::Reg { file: File::Grf, sub, num, region, .. } = i.dst else { return Err(Error::Invalid("movi writes a general register")) };
    need(i.lanes <= 8, "movi has 8 indices")?;
    need(region.h == 1 && u32::from(sub) * num.size() % 16 == 0, "movi writes packed, aligned to 16 bytes")?;
    need((u32::from(sub) + u32::from(i.lanes)) * num.size() <= 32, "movi writes one register")
}

/// Results narrower than what is computed, and integers with half floats.
fn conversion(i: &Instr, src: &[Operand]) -> Checked {
    let Operand::Reg { file, sub, num, region, .. } = i.dst else { return Ok(()) };
    if file == File::Null || i.op == Opcode::Math {
        return Ok(());
    }
    let (size, offset, stride) = (num.size(), u32::from(sub) * num.size(), u32::from(region.h) * num.size());
    let raw = i.op == Opcode::Mov && !i.saturate && src.iter().all(|s| matches!(s, Operand::Reg { num: n, negate: false, abs: false, .. } if *n == num));
    let execution = src.iter().map(|s| s.num().size()).fold(2, u32::max);
    let half = |n: Num| n == Num::Hf;
    if src.iter().any(|s| half(s.num()) && is_int(num) || half(num) && is_int(s.num())) {
        need(offset.is_multiple_of(4), "integers to half floats and back: aligned to 32 bits")?;
        return need(i.lanes == 1 || stride == 4, "integers to half floats and back: a stride of 32 bits");
    }
    if half(num) && src.iter().any(|s| s.num() == Num::F) && region.h == 1 {
        need(i.lanes <= 8, "packed half floats from floats: at most 8 lanes")?;
        let halved = |s: &Operand| match *s {
            Operand::Reg { sub: from, num: Num::F, region, .. } if region != Region::SCALAR => u32::from(from) * 2 % 16 == offset % 16,
            _ => true,
        };
        need(src.iter().all(halved), "packed half floats from floats: at half the source's offset")?;
        return need(offset % 16 + u32::from(i.lanes) * 2 <= 16, "packed half floats from floats: within 16 bytes");
    }
    if execution <= size || raw || i.lanes == 1 {
        return Ok(());
    }
    need(stride == execution, "a narrower result needs a stride as wide as what is computed")?;
    need(offset % execution <= size, "a narrower result lies in the lowest or second place of its lane")
}

fn accumulators(i: &Instr, src: &[Operand]) -> Checked {
    let is = |o: &Operand| matches!(o, Operand::Reg { file: File::Accumulator, .. });
    let (writes, reads) = (is(&i.dst), src.iter().any(is));
    if !writes && !reads {
        return Ok(());
    }
    let integer = src.iter().any(|s| is_int(s.num()));
    use Opcode as O;
    let allowed = match i.op {
        O::Addc | O::Subb | O::Mach => false,
        O::Bfe | O::Bfi1 | O::Bfi2 | O::Bfrev | O::Cbit | O::Fbh | O::Fbl => false,
        O::Lzd => !reads,
        O::Shl => !writes,
        O::Mul | O::Mac => !reads || !integer,
        O::And | O::Or | O::Xor | O::Not => !src.iter().any(|s| is(s) && matches!(s, Operand::Reg { negate: true, .. })),
        O::Mov => !(writes && reads),
        _ => true,
    };
    need(allowed, "accumulator")?;
    let Operand::Reg { file, reg: into, sub: to, num, region: Region { h, .. }, .. } = i.dst else { return Ok(()) };
    if writes {
        need(num.size() != 2 || h != 2 || to % 2 == 0, "words to every second place of an accumulator, from an odd one")?;
        let mixed = num == Num::Hf && src.iter().any(|s| s.num() == Num::F);
        need(!mixed || h > 1, "packed half floats from floats to an accumulator")?;
    }
    for s in src.iter().filter(|s| is(s)) {
        let Operand::Reg { reg, sub, num: n, region, .. } = *s else { continue };
        need(!writes || reg == into, "two accumulators")?;
        let packed = num == Num::Hf && n.float() && h == 1;
        need(!packed || sub == 0, "packed half floats from within an accumulator")?;
        let offset = |sub: u8, num: Num| u32::from(sub) * num.size();
        let there = file == File::Null || packed || offset(sub, n) == offset(to, num);
        let along = i.lanes == 1 || file == File::Null || packed || even(region).is_some_and(|step| step * n.size() == u32::from(h) * num.size());
        need(there && along, "an accumulator is read as the destination lies")?;
    }
    Ok(())
}

/// How many elements lie from each one to the next, if always as many.
fn even(r: Region) -> Option<u32> {
    let step = if r.w == 1 { r.v } else { r.h };
    (r.v == r.w * step).then_some(step.into())
}

/// An instruction on two registers runs in halves: the first may not write
/// what the second reads.
fn overlap(i: &Instr, src: &[Operand]) -> Checked {
    let Operand::Reg { file: File::Grf, reg: into, sub, num, region: Region { h, .. }, .. } = i.dst else { return Ok(()) };
    if (u32::from(sub) + u32::from(i.lanes - 1) * u32::from(h) + 1) * num.size() <= 32 {
        return Ok(());
    }
    let clear = src.iter().all(|s| match *s {
        Operand::Reg { file: File::Grf, reg, sub, num, region, .. } => reg + 1 != into || extent(sub.into(), num.size(), i.lanes.into(), region).is_none_or(|bytes| bytes <= 32),
        _ => true,
    });
    need(clear, "the first half writes what the second reads")
}

fn math_rules(i: &Instr, src: &[Operand]) -> Checked {
    let Operand::Reg { sub: to, num, region: into, .. } = i.dst else { return Ok(()) };
    let halves = num == Num::Hf || src.iter().any(|s| s.num() == Num::Hf);
    need(i.lanes <= 8 || !halves, "math on half floats: at most 8 lanes")?;
    let whole = matches!(i.function, math::IDIV | math::IQOT | math::IREM);
    need(i.lanes <= 8 || !whole, "integer division: at most 8 lanes")?;
    if let Operand::Reg { reg, .. } = i.dst {
        need(i.function != math::IDIV || u32::from(reg) + 1 < REGISTERS, "the remainder needs a register")?;
    }
    if i.function >= math::INVM {
        return Ok(());
    }
    for s in src {
        let Operand::Reg { sub, num: n, region, .. } = *s else { continue };
        if region == Region::SCALAR {
            continue;
        }
        let steps = if region.w == 1 { region.v } else { region.h };
        need(region.v == region.w * steps, "math reads evenly")?;
        need(u32::from(steps) * n.size() == u32::from(into.h) * num.size(), "math reads and writes with one stride")?;
        let line = |sub: u8, n: Num| u32::from(sub) * n.size() / 4;
        need(n == Num::Hf && num == Num::Hf || line(sub, n) == line(to, num), "math reads and writes the same places of registers")?;
    }
    Ok(())
}

/// `src2` cannot move data between lanes' places, and has no bytes; nor `src1`.
fn three(i: &Instr, src: &[Operand]) -> Checked {
    need(src[1..].iter().all(|s| !byte(s.num())), "src1 and src2 have no bytes")?;
    let (Operand::Reg { file, sub: to, num, region: into, .. }, Operand::Reg { sub, num: n, region, .. }) = (i.dst, src[2]) else { return Ok(()) };
    if region.h == 0 {
        return Ok(());
    }
    let offset = u32::from(sub) * n.size();
    need(offset.is_multiple_of(8), "src2 is aligned to 64 bits")?;
    let packed = num == Num::Hf && n == Num::F;
    let same = u32::from(region.h) * n.size() == u32::from(into.h) * num.size() && (file != File::Grf || offset == u32::from(to) * num.size());
    need(packed || file == File::Null || same, "src2 lies as the destination does")
}
