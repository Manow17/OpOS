//! Arithmetic as pictures: a column for each number, a row for each
//! operation. `tests/` of opos-shader looks at the edges; here every
//! compiler and GPU runs every operation once more, as part of a draw.

use crate::code::{Code, V};
use alloc::vec::Vec;
use opos_shader::*;

pub const ALL: &[(&str, Stage, fn(&mut Code))] = &[("p_floats", Stage::Pixel, floats), ("p_whole", Stage::Pixel, whole), ("p_wide", Stage::Pixel, wide)];

/// The rows of `p_floats`; of `p_whole` and `p_wide`, which show four
/// operations in a row's channels.
pub const FLOATS: u32 = 28;
pub const WHOLE: u32 = 11;
pub const WIDE: u32 = 9;

fn floats(c: &mut Code) {
    let [x, y] = c.pixel();
    let f = c.to_f(x);
    // a: -2.25 to 3.375, b: -3.5 to 4 with 0 and halves, p: above 0.
    let (a, b, p) = (c.line(f, 0.375, -2.25), c.line(f, 0.5, -3.5), c.line(f, 0.375, 0.25));
    let far = c.f(f32::INFINITY);
    let eight = c.i(8);
    let signed = c.sub(x, eight);
    let bits = c.i(0x0911);
    let bits = c.mul(x, bits);
    use Un::*;
    let mut all: Vec<V> = Vec::new();
    all.extend([(Neg, a), (Abs, a), (Sqrt, p), (Rsqrt, p), (Rcp, b), (Exp2, a), (Log2, p), (Sin, a), (Cos, a), (Fract, a)].map(|(op, v)| c.0.un(op, v)));
    all.extend([(Floor, a), (Ceil, a), (Trunc, a), (RoundEven, b), (Saturate, a)].map(|(op, v)| c.0.un(op, v)));
    all.extend([(Bin::Add, b), (Bin::Sub, b), (Bin::Mul, b)].map(|(op, v)| c.0.bin(op, a, v)));
    all.push(c.0.bin(Bin::MulLegacy, b, far));
    all.extend([(Bin::Div, p), (Bin::Min, b), (Bin::Max, b)].map(|(op, v)| c.0.bin(op, a, v)));
    all.extend([Tri::Mad, Tri::Fma].map(|op| c.0.tri(op, a, b, p)));
    all.push(c.0.convert(Conv::HalfToFloat, Type::F32, bits));
    all.push(c.to_f(signed));
    all.push(c.unsigned_to_f(signed));
    let less = c.0.cmp(Cmp::Lt, a, b);
    all.push(c.0.select(less, a, p));
    debug_assert_eq!(all.len(), FLOATS as usize);
    let v = c.pick(y, &all);
    let (zero, one) = (c.f(0.0), c.f(1.0));
    c.color([v, zero, zero, one]);
}

/// Four results in each pixel.
fn show(c: &mut Code, y: V, all: &[V], rows: u32) {
    debug_assert_eq!(all.len(), 4 * rows as usize);
    let v = core::array::from_fn(|k| {
        let column: Vec<V> = all.iter().copied().skip(k).step_by(4).collect();
        c.pick(y, &column)
    });
    c.color(v);
}

fn whole(c: &mut Code) {
    let [x, y] = c.pixel();
    let (big, three, twenty, top) = (c.i(0x01234567), c.i(3), c.i(20), c.i(29));
    let a = c.mul(x, big);
    let high = c.0.bin(Bin::Shl, x, top);
    let a = c.add(a, high);
    let b = c.mul(x, three);
    let b = c.sub(b, twenty); // -20 to 25, never 0
    let f = c.to_f(x);
    let (fa, fb) = (c.line(f, 0.75, -4.5), c.line(f, 0.5, -3.0));
    let far = c.line(f, 6.0e8, -4.5e9);
    use Bin::*;
    let mut all: Vec<V> = Vec::new();
    all.extend([Un::Not, Un::CountBits, Un::FirstLow, Un::FirstHigh, Un::FirstHighSigned, Un::ReverseBits, Un::Neg, Un::Abs].map(|op| c.0.un(op, a)));
    all.extend([Add, Sub, Mul, MulHigh, MulHighU, DivU, RemU, Div, Rem, Min, Max, MinU, MaxU, And, Or, Xor, Shl, Shr, ShrU].map(|op| c.0.bin(op, a, b)));
    let zero = c.i(0);
    all.push(c.0.bin(DivU, a, zero));
    let (first, width) = (c.and(x, 15), c.i(9));
    all.extend([Tri::BitsU, Tri::Bits].map(|op| c.0.tri(op, a, first, width)));
    all.push(c.0.tri(Tri::Mad, a, b, x));
    // Six comparisons in one number: of floats, then of whole ones.
    let mut both = |a, b, ops: &[Cmp]| {
        let mut sum = zero;
        for (k, &op) in ops.iter().enumerate() {
            let on = c.0.cmp(op, a, b);
            let (bit, zero) = (c.i(1 << k), c.i(0));
            let v = c.0.select(on, bit, zero);
            sum = c.0.bin(Or, sum, v);
        }
        sum
    };
    all.push(both(fa, fb, &[Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le]));
    all.push(both(x, b, &[Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::LtU, Cmp::LeU]));
    all.extend([(Conv::FloatToInt, fa), (Conv::FloatToUint, fa), (Conv::FloatToInt, far), (Conv::FloatToUint, far), (Conv::FloatToHalf, fa), (Conv::Bits, fa)].map(|(how, v)| c.0.convert(how, Type::I32, v)));
    let on = c.0.cmp(Cmp::Lt, fa, fb);
    all.push(c.0.convert(Conv::BoolToInt, Type::I32, on));
    let less = c.0.cmp(Cmp::Lt, b, x);
    let both = c.0.bin(Xor, on, less);
    let not = c.0.un(Un::Not, both);
    all.push(c.0.select(not, x, a));
    all.extend([x, y, b]);
    show(c, y, &all, WHOLE);
}

fn wide(c: &mut Code) {
    let [x, y] = c.pixel();
    let (big, top, seven) = (c.i(0x01234567), c.i(28), c.i(7));
    let a = c.mul(x, big);
    let high = c.0.bin(Bin::Shl, x, top);
    let a = c.add(a, high);
    let b = c.sub(x, seven);
    let f = c.to_f(x);
    let (fa, fb) = (c.line(f, 0.375, -2.25), c.line(f, 0.25, 0.25));
    let mut all: Vec<V> = Vec::new();
    // 64-bit floats, shown as the bits of 32-bit ones.
    let (da, db) = (c.0.convert(Conv::Widen, Type::F64, fa), c.0.convert(Conv::Widen, Type::F64, fb));
    let third = c.0.one(Op::Const(Type::F64, (1.0f64 / 3.0).to_bits()));
    let doubles = [
        c.0.bin(Bin::Add, da, third),
        c.0.bin(Bin::Sub, da, db),
        c.0.bin(Bin::Mul, da, third),
        c.0.bin(Bin::Div, da, db),
        c.0.bin(Bin::Min, da, db),
        c.0.bin(Bin::Max, da, db),
        c.0.un(Un::Neg, da),
        c.0.un(Un::Abs, da),
        c.0.un(Un::Rcp, db),
        c.0.tri(Tri::Fma, da, db, third),
        c.0.convert(Conv::IntToFloat, Type::F64, b),
        c.0.convert(Conv::UintToFloat, Type::F64, a),
    ];
    for d in doubles {
        let f = c.0.convert(Conv::Narrow, Type::F32, d);
        all.push(c.as_i(f));
    }
    all.push(c.0.convert(Conv::FloatToInt, Type::I32, da));
    all.push(c.0.convert(Conv::FloatToUint, Type::I32, da));
    let on = c.0.cmp(Cmp::Lt, da, db);
    all.push(c.0.convert(Conv::BoolToInt, Type::I32, on));
    let on = c.0.cmp(Cmp::Eq, da, db);
    all.push(c.0.convert(Conv::BoolToInt, Type::I32, on));
    // 64-bit whole numbers, each in two channels.
    let (la, lb) = (c.0.convert(Conv::Widen, Type::I64, a), c.0.convert(Conv::Widen, Type::I64, b));
    let (ua, by) = (c.0.convert(Conv::WidenU, Type::I64, a), c.0.one(Op::Const(Type::I64, 37)));
    let shifted = c.0.bin(Bin::Shl, ua, by);
    let sum = c.0.bin(Bin::Add, la, shifted);
    let on = c.0.cmp(Cmp::Lt, la, lb);
    let longs = [
        sum,
        c.0.bin(Bin::Sub, lb, ua),
        c.0.bin(Bin::Mul, la, lb),
        c.0.bin(Bin::Mul, ua, ua),
        c.0.bin(Bin::Shr, sum, by),
        c.0.bin(Bin::ShrU, sum, by),
        c.0.bin(Bin::Xor, sum, ua),
        c.0.select(on, la, lb),
        c.0.un(Un::Not, ua),
        c.0.un(Un::Neg, lb),
    ];
    let up = c.0.one(Op::Const(Type::I64, 32));
    for l in longs {
        all.push(c.0.convert(Conv::Narrow, Type::I32, l));
        let high = c.0.bin(Bin::ShrU, l, up);
        all.push(c.0.convert(Conv::Narrow, Type::I32, high));
    }
    show(c, y, &all, WIDE);
}
