//! Which instructions there are: the types each takes, as its page in the
//! manual lists them, and what else that page asks for.

use super::num::{is_float, size};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_xe_isa::{File, Instr, Num, Opcode, Operand};

pub mod function {
    pub const INVERSE: u8 = 1;
    pub const LOG: u8 = 2;
    pub const EXP: u8 = 3;
    pub const ROOT: u8 = 4;
    pub const INVERSE_ROOT: u8 = 5;
    pub const SIN: u8 = 6;
    pub const COS: u8 = 7;
    pub const DIVIDE: u8 = 11; // the quotient, and the remainder in the next register
    pub const QUOTIENT: u8 = 12;
    pub const REMAINDER: u8 = 13;
}

/// The tests of a condition.
pub mod test {
    pub const ZERO: u8 = 1; // equal
    pub const NOT_ZERO: u8 = 2;
    pub const GREATER: u8 = 3;
    pub const GREATER_EQUAL: u8 = 4;
    pub const LESS: u8 = 5;
    pub const LESS_EQUAL: u8 = 6;
    pub const OVERFLOW: u8 = 8;
    pub const UNORDERED: u8 = 9;
}

fn num_of(operand: &Operand) -> Num {
    match *operand {
        Operand::Reg { num, .. } | Operand::Imm { num, .. } => num,
    }
}

fn modified(operand: &Operand) -> bool {
    matches!(operand, Operand::Reg { negate, abs, .. } if *negate || *abs)
}

pub fn is_accumulator(operand: &Operand) -> bool {
    matches!(operand, Operand::Reg { file: File::Accumulator, .. })
}

pub fn is_flow(op: Opcode) -> bool {
    use Opcode::*;
    matches!(op, Jmpi | Brd | If | Brc | Else | Endif | While | Break | Cont | Halt | Call | Ret)
}

/// How many sources an instruction that computes has.
fn sources(i: &Instr) -> usize {
    use Opcode::*;
    match i.op {
        Mov | Not | Bfrev | Frc | Rndu | Rndd | Rnde | Rndz | Lzd | Fbh | Fbl | Cbit => 1,
        Csel | Bfe | Bfi2 | Mad => 3,
        Math if i.function < function::DIVIDE => 1,
        _ => 2,
    }
}

/// Whether the manual lists these types for an instruction that computes.
fn typed(i: &Instr, dst: Num, src: &[Num]) -> bool {
    use Num::*;
    use Opcode::*;
    let whole = |n: Num| !is_float(n) && size(n) <= 4;
    let half_or_float = |n: Num| matches!(n, Hf | F);
    let unsigned = |n: Num| matches!(n, Ub | Uw | Ud);
    let all = |f: &dyn Fn(Num) -> bool| f(dst) && src.iter().all(|n| f(*n));
    let same = |of: &[Num]| of.contains(&dst) && src.iter().all(|n| *n == dst);
    let wide = src.iter().map(|n| size(*n)).max().unwrap_or(0);
    match i.op {
        Mov => all(&|n| whole(n) || half_or_float(n)),
        Add => all(&whole) || all(&half_or_float) || src.iter().all(|n| whole(*n)) && half_or_float(dst),
        Cmp | Cmpn | Sel => all(&whole) || all(&half_or_float),
        Asr | Avg | And | Or | Xor | Not | Shl => all(&whole),
        Shr => all(&unsigned),
        Rol | Ror => all(&|n| matches!(n, Uw | Ud)),
        Addc | Subb | Bfrev | Fbl => same(&[Ud]),
        Fbh => dst == Ud && matches!(src[0], Ud | D),
        Lzd => dst == Ud && whole(src[0]),
        Cbit => dst == Ud && unsigned(src[0]),
        Bfi1 => same(&[Ud, D]),
        // An immediate of three sources has 16 bits.
        Bfe | Bfi2 => matches!(dst, Ud | D) && i.src.iter().flatten().all(|s| num_of(s) == dst || matches!(s, Operand::Imm { num: Uw | W, .. })),
        Mach => dst == D && same(&[D]) || dst == Ud && src.iter().all(|n| matches!(n, Ud | D)),
        Csel => same(&[F, Hf, D, W]),
        // Of 32 bits by 32 there is no product: 16 at a time, and `mach`.
        Mul => all(&whole) && src.iter().filter(|n| size(**n) == 4).count() < 2 || all(&half_or_float),
        Mac => all(&|n| n == F) || all(&half_or_float) || all(&whole) && wide <= 2,
        Mad => all(&half_or_float) || all(&whole) && size(dst) >= 2,
        Frc | Rndu | Rndd | Rnde | Rndz => same(&[F]),
        Math if i.function < function::DIVIDE => all(&half_or_float),
        Math => same(&[Ud, D]),
        _ => false,
    }
}

/// What can be said of an instruction that computes before it runs.
pub fn check(i: &Instr) -> Result<(), Error> {
    use Opcode::*;
    let ensure = |ok: bool, why: &'static str| if ok { Ok(()) } else { Err(Error::Invalid(why)) };
    let src: Vec<Operand> = i.src.iter().flatten().copied().collect();
    let nums: Vec<Num> = src.iter().map(num_of).collect();
    let dst = num_of(&i.dst);
    if i.op == Math && i.function > function::REMAINDER {
        return Err(Error::Unsupported); // the macros for exact division: they need `madm`, which Xe-LP lacks
    }
    ensure(src.len() == sources(i) && i.src[..src.len()].iter().all(Option::is_some), "a wrong number of sources")?;
    if matches!(i.op, Lrp | Madm) || !typed(i, dst, &nums) {
        return Err(Error::Unsupported);
    }
    ensure(src.iter().all(|s| !matches!(s, Operand::Reg { file: File::Null, .. })), "a source of nothing")?;
    ensure(!matches!(i.op, Bfe | Bfi1 | Bfi2 | Bfrev | Cbit | Fbh | Fbl | Math) || !src.iter().any(is_accumulator) && !is_accumulator(&i.dst), "an accumulator where there may be none")?;
    ensure(!matches!(i.op, Addc | Subb | Mach) || !src.iter().any(is_accumulator) && !is_accumulator(&i.dst), "an accumulator that is written anyway")?;
    ensure(src.len() < 3 || !is_accumulator(&src[2]), "an accumulator as third source")?;
    ensure(i.op != Sel || i.predicate.is_none() || i.condition.is_none(), "a choice by two things")?;
    ensure(i.op != Sel || i.predicate.is_some() || i.condition.is_some(), "a choice by nothing")?;
    ensure(!matches!(i.op, Csel) || i.predicate.is_none() && i.condition.is_some(), "a choice by the third source needs its test and no predicate")?;
    ensure(!matches!(i.op, Cmp | Cmpn) || i.condition.is_some(), "a comparison without its test")?;
    ensure(i.op != Cmpn || matches!(i.condition, Some((test::LESS | test::GREATER_EQUAL, _))), "cmpn knows less and not less alone")?;
    // What overflows where nothing is computed, the manual does not say.
    ensure(!matches!(i.op, Cmp | Cmpn | Sel | Csel) || !matches!(i.condition, Some((test::OVERFLOW, _))), "a comparison has no overflow")?;
    let narrow = nums.iter().map(|n| size(*n)).min() != nums.iter().map(|n| size(*n)).max();
    if i.op == Mul && !is_float(nums[0]) && size(nums[0]).max(size(nums[1])) == 4 {
        ensure(size(nums[0]) == 4, "the wider factor comes first")?;
        ensure(!narrow || !src.iter().any(modified), "a modifier where the factors differ in width")?;
        ensure(i.condition.is_none() && !i.saturate, "a product of 32 bits knows no test and no clamping")?;
    }
    if i.op == Math {
        ensure(i.lanes <= 8 || nums.iter().all(|n| *n == Num::F) && dst == Num::F, "math of 16 lanes takes floats alone")?;
        ensure(i.function < function::DIVIDE || !src.iter().any(modified), "a division has no modifiers")?;
        ensure(matches!(i.dst, Operand::Reg { file: File::Grf, .. }), "math writes registers alone")?;
        ensure(i.condition.is_none(), "math has no test")?;
    }
    Ok(())
}
