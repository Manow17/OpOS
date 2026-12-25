//! Between which numbers a float surely lies, as far as the last operations
//! say: so that `pow` warns of negative numbers only where there may be some.

use crate::lower::code::Code;
use opos_shader::{Bin, Conv, Op, Un, Value};

type Range = (f32, f32);
const ANY: Range = (f32::NEG_INFINITY, f32::INFINITY);
const POSITIVE: Range = (0.0, f32::INFINITY);

/// The operation that made a value; None if it does not lie in the last
/// `most` ones, which it counts down.
pub fn made<'a>(c: &'a Code, v: Value, most: &mut usize) -> Option<&'a Op> {
    for block in c.shader.blocks.iter().rev() {
        for i in block.iter().rev() {
            *most = most.checked_sub(1)?;
            // Values are numbered in the order in which they are made.
            if i.count > 0 && i.first.0 <= v.0 {
                if v.0 - i.first.0 < u32::from(i.count) {
                    return Some(&i.op);
                }
                break;
            }
        }
    }
    None
}

pub fn of(c: &Code, v: Value) -> Range {
    walk(c, v, 6, &mut 4096)
}

fn walk(c: &Code, v: Value, depth: u32, most: &mut usize) -> Range {
    if let Some(bits) = c.known(v) {
        let x = f32::from_bits(bits as u32);
        return if x.is_nan() { ANY } else { (x, x) };
    }
    let Some(below) = depth.checked_sub(1) else { return ANY };
    let Some(op) = made(c, v, most) else { return ANY };
    // The sum or product of two ends may be none: then nothing is known.
    let ends = |x: f32, y: f32| if x.is_nan() || y.is_nan() { ANY } else { (x, y) };
    match *op {
        Op::Unary(Un::Saturate | Un::Fract, _) => (0.0, 1.0),
        Op::Unary(Un::Sqrt | Un::Exp2, _) | Op::Convert(Conv::UintToFloat, ..) => POSITIVE,
        Op::Unary(Un::Abs, a) => match walk(c, a, below, most) {
            (x, y) if x >= 0.0 => (x, y),
            (x, y) => (0.0, y.max(-x)),
        },
        Op::Unary(Un::Neg, a) => {
            let (x, y) = walk(c, a, below, most);
            (-y, -x)
        }
        Op::Unary(Un::Floor | Un::Ceil | Un::Trunc | Un::RoundEven | Un::Rcp, a) if walk(c, a, below, most).0 >= 0.0 => POSITIVE,
        Op::Unary(Un::Sin | Un::Cos, _) => (-1.0, 1.0),
        Op::Binary(op, a, b) => {
            let ((x, y), (z, w)) = (walk(c, a, below, most), walk(c, b, below, most));
            match op {
                Bin::Mul if a == b => POSITIVE,
                Bin::Mul if x >= 0.0 && z >= 0.0 => (x * z, if (y * w).is_nan() { f32::INFINITY } else { y * w }),
                Bin::Mul => {
                    let all = [x * z, x * w, y * z, y * w];
                    if all.iter().any(|p| p.is_nan()) { ANY } else { all.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), &p| (l.min(p), h.max(p))) }
                }
                Bin::Div if x >= 0.0 && z >= 0.0 => POSITIVE,
                Bin::Add => ends(x + z, y + w),
                Bin::Sub => ends(x - w, y - z),
                Bin::Min => (x.min(z), y.min(w)),
                Bin::Max => (x.max(z), y.max(w)),
                _ => ANY,
            }
        }
        Op::Select(_, a, b) => {
            let ((x, y), (z, w)) = (walk(c, a, below, most), walk(c, b, below, most));
            (x.min(z), y.max(w))
        }
        _ => ANY,
    }
}
