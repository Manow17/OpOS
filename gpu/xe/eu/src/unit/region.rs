//! Regions of registers: where the element of each lane lies, and which regions
//! the hardware takes.

use super::num;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_xe_isa::{File, Instr, Num, Operand};

pub const REGISTER: usize = 32; // bytes
pub const REGISTERS: usize = 128;

/// An operand's elements, in bytes from the start of its file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub base: usize,
    pub size: usize,
    v: usize,
    w: usize,
    h: usize,
}

impl Span {
    pub fn at(&self, lane: usize) -> usize {
        self.base + (lane / self.w * self.v + lane % self.w * self.h) * self.size
    }

    /// The bytes of all `lanes`, first to one past the last.
    pub fn bounds(&self, lanes: usize) -> (usize, usize) {
        let first = (0..lanes).map(|n| self.at(n)).min().unwrap_or(self.base);
        let last = (0..lanes).map(|n| self.at(n)).max().unwrap_or(self.base);
        (first, last + self.size)
    }

    pub fn is_scalar(&self) -> bool {
        self.v == 0 && self.h == 0
    }
}

fn check(ok: bool, why: &'static str) -> Result<(), Error> {
    if ok { Ok(()) } else { Err(Error::Invalid(why)) }
}

/// Where a source lies.
pub fn source(operand: &Operand, lanes: usize) -> Result<Span, Error> {
    let Operand::Reg { file, reg, sub, num, region, .. } = *operand else { return Err(Error::Invalid("an immediate has no region")) };
    let size = num::size(num);
    let (v, w, h) = (region.v as usize, region.w as usize, region.h as usize);
    check(matches!(w, 1 | 2 | 4 | 8 | 16 | 32) && matches!(h, 0 | 1 | 2 | 4) && matches!(v, 0 | 1 | 2 | 4 | 8 | 16 | 32), "no such region")?;
    let span = Span { base: reg as usize * REGISTER + sub as usize * size, size, v, w, h };
    check(lanes >= w, "a region wider than its instruction")?;
    check(lanes != w || h == 0 || v == w * h, "a region of one row whose rows are not one after another")?;
    check(w != 1 || h == 0, "a region of width 1 with a horizontal stride")?;
    check(w == 1 || v != 0 || h != 0, "a scalar region of a width other than 1")?;
    check((sub as usize + 1) * size <= REGISTER, "a subregister outside its register")?;
    if file == File::Grf {
        for row in (0..lanes).step_by(w) {
            let (first, last) = (span.at(row), span.at((row + w).min(lanes) - 1));
            check(first / REGISTER == last / REGISTER, "a row that crosses into the next register")?;
        }
        two_registers(&span, lanes)?;
    }
    Ok(span)
}

/// Where a destination lies. `work`: the size of the type the instruction computes in; `packed`:
/// a narrower result may lie without gaps.
pub fn destination(operand: &Operand, lanes: usize, work: usize, packed: bool) -> Result<Span, Error> {
    let Operand::Reg { file, reg, sub, num, region, negate, abs } = *operand else { return Err(Error::Invalid("an immediate as destination")) };
    let size = num::size(num);
    let h = region.h as usize;
    check(!negate && !abs, "a source's modifier on a destination")?;
    check(matches!(h, 1 | 2 | 4), "a destination's stride is 1, 2 or 4")?;
    check((sub as usize + 1) * size <= REGISTER, "a subregister outside its register")?;
    let span = Span { base: reg as usize * REGISTER + sub as usize * size, size, v: 0, w: lanes, h };
    if file == File::Grf {
        two_registers(&span, lanes)?;
        check(packed || lanes == 1 || size >= work || size * h == work || work == 2 && size * h == 4, "a narrower result needs a stride as wide as what computed it")?;
    }
    Ok(span)
}

fn two_registers(span: &Span, lanes: usize) -> Result<(), Error> {
    let (first, end) = span.bounds(lanes);
    check(end <= REGISTERS * REGISTER, "a register behind the last")?;
    check((end - 1) / REGISTER - first / REGISTER <= 1, "an operand of more than two registers")
}

/// The type an instruction computes in: the widest of its sources', bytes as words.
pub fn work(instr: &Instr) -> Result<Num, Error> {
    let nums: Vec<Num> = instr.src.iter().flatten().map(|s| match *s { Operand::Reg { num, .. } | Operand::Imm { num, .. } => num }).collect();
    let floats = nums.iter().filter(|n| num::is_float(**n)).count();
    check(floats == 0 || floats == nums.len(), "whole numbers and floats in one instruction")?;
    let widest = nums.into_iter().max_by_key(|n| (num::size(*n), num::is_signed(*n)));
    Ok(match widest {
        Some(Num::Ub | Num::B) => Num::W,
        Some(n) => n,
        None => Num::Ud,
    })
}
