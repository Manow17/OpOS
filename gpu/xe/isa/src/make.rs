//! What makes writing instructions short.

use crate::ops::{self, Shape};
use crate::{Depend, File, Instr, Num, Opcode, Operand, Region, TokenUse};

impl Region {
    /// One element for all lanes.
    pub const SCALAR: Region = Region { v: 0, w: 1, h: 0 };

    /// A destination that writes every `step`-th element.
    pub const fn to(step: u8) -> Region {
        Region { v: 0, w: 0, h: step }
    }
}

/// The region with which source `place` of `op` reads every `step`-th element
/// of `num` for `lanes` lanes (step 0: one element for all). `None`: there is
/// none, or three-source instructions cannot say it.
///
/// Those have less room: `src0` and `src1` have a `v` of 0, 1, 4 or 8, and no
/// `w` (it is `v / h`, or `v` where `h` is 0); `src2` has only `h`, and its
/// rows are as long as the lanes and a register allow.
pub fn region(op: Opcode, place: usize, lanes: u8, num: Num, step: u8) -> Option<Region> {
    if step == 0 || lanes == 1 {
        return Some(Region::SCALAR);
    }
    let row = (32 / num.size() as u8).checked_div(step).unwrap_or(0).min(lanes).min(16);
    let three = ops::of(op).is_some_and(|o| o.shape == Shape::Three);
    let plain = |w: u8| Region { v: w * step, w, h: if w == 1 { 0 } else { step } };
    if row == 0 || !step.is_power_of_two() || step > 4 && row > 1 {
        return None;
    }
    if !three {
        return Some(plain(row));
    }
    if place == 2 {
        return Some(src2(lanes, num, step));
    }
    [8, 4, 1].into_iter().filter(|v| v % step == 0 && v / step <= row).map(|v| plain(v / step)).find(|r| r.w > 1 || r.v == 1)
}

/// The `w` of `src0` and `src1` of three-source instructions.
pub(crate) fn width(v: u8, h: u8) -> u8 {
    v.checked_div(h).unwrap_or(v).max(1)
}

/// The region that `src2`'s stride means.
pub(crate) fn src2(lanes: u8, num: Num, step: u8) -> Region {
    let w = lanes.min(32 / num.size() as u8);
    if step == 0 { Region::SCALAR } else { Region { v: w * step, w, h: step } }
}

impl Operand {
    /// No operand: the destination of what writes nothing.
    pub const NOTHING: Operand = Operand::Reg { file: File::Null, reg: 0, sub: 0, num: Num::Ud, region: Region { v: 0, w: 0, h: 1 }, negate: false, abs: false };

    pub const fn reg(file: File, reg: u8, sub: u8, num: Num, region: Region) -> Operand {
        Operand::Reg { file, reg, sub, num, region, negate: false, abs: false }
    }

    /// Of the general registers.
    pub const fn grf(reg: u8, sub: u8, num: Num, region: Region) -> Operand {
        Operand::reg(File::Grf, reg, sub, num, region)
    }

    /// Whole registers from `reg` on, as messages, `call` and `ret` use them.
    pub const fn whole(reg: u8) -> Operand {
        Operand::grf(reg, 0, Num::Ud, Region::SCALAR)
    }

    /// Writes nothing, but gives a comparison its type.
    pub const fn null(num: Num) -> Operand {
        Operand::reg(File::Null, 0, 0, num, Region::to(1))
    }

    pub const fn float(value: f32) -> Operand {
        Operand::Imm { num: Num::F, bits: value.to_bits() as u64 }
    }

    /// `value`'s low bits as `num`.
    pub const fn int(num: Num, value: i64) -> Operand {
        let bits = match num {
            Num::Ub | Num::B => value as u8 as u64,
            Num::Uw | Num::W | Num::Hf => value as u16 as u64,
            Num::Ud | Num::D | Num::F => value as u32 as u64,
            Num::Uq | Num::Q | Num::Df => value as u64,
        };
        Operand::Imm { num, bits }
    }

    pub const fn negated(self) -> Operand {
        match self {
            Operand::Reg { file, reg, sub, num, region, negate, abs } => Operand::Reg { file, reg, sub, num, region, negate: !negate, abs },
            Operand::Imm { .. } => self,
        }
    }

    pub const fn absolute(self) -> Operand {
        match self {
            Operand::Reg { file, reg, sub, num, region, .. } => Operand::Reg { file, reg, sub, num, region, negate: false, abs: true },
            Operand::Imm { .. } => self,
        }
    }

    pub const fn num(self) -> Num {
        match self {
            Operand::Reg { num, .. } | Operand::Imm { num, .. } => num,
        }
    }
}

impl Instr {
    /// With nothing but its operands.
    pub fn new(op: Opcode, lanes: u8, dst: Operand, sources: &[Operand]) -> Instr {
        let mut src = [None; 3];
        for (to, from) in src.iter_mut().zip(sources) {
            *to = Some(*from);
        }
        Instr { op, lanes, first_lane: 0, no_mask: false, predicate: None, condition: None, saturate: false, function: 0, dst, src, message: None, jump: [0; 2], depend: Depend::default() }
    }
}

impl Depend {
    /// Wait for the instruction `distance` before this one.
    pub const fn on(distance: u8) -> Depend {
        Depend { distance, pipe: 0, token: None }
    }

    pub const fn token(token: u8, how: TokenUse) -> Depend {
        Depend { distance: 0, pipe: 0, token: Some((token, how)) }
    }

    /// Wait for an instruction before this one too.
    pub const fn and_on(self, distance: u8) -> Depend {
        Depend { distance, ..self }
    }
}
