//! Every operation by itself, at the edges and at random numbers: the bits of
//! `opos_shader::arith`, or within Direct3D's error for the inexact ones, though
//! the hardware's mathematics is off by as much as the manual allows.

mod common;

use common::thread::Runs;
use common::{eu, key, thread};
use opos_shader::random::{HELP, Random};
use opos_shader::run::{Call, Program};
use opos_shader::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How many operations of these types the form has.
const KINDS: usize = 111;
/// Xe-LP has no 64-bit floats.
const TYPES: [Type; 4] = [Type::Bool, Type::I32, Type::F32, Type::I64];
const UN: [Un; 21] = [Un::Neg, Un::Abs, Un::Not, Un::Sqrt, Un::Rsqrt, Un::Rcp, Un::Exp2, Un::Log2, Un::Sin, Un::Cos, Un::Fract, Un::Floor, Un::Ceil, Un::Trunc, Un::RoundEven, Un::Saturate, Un::CountBits, Un::FirstLow, Un::FirstHigh, Un::FirstHighSigned, Un::ReverseBits];
const BIN: [Bin; 20] = [Bin::Add, Bin::Sub, Bin::Mul, Bin::MulLegacy, Bin::MulHigh, Bin::MulHighU, Bin::Div, Bin::DivU, Bin::RemU, Bin::Rem, Bin::Min, Bin::Max, Bin::MinU, Bin::MaxU, Bin::And, Bin::Or, Bin::Xor, Bin::Shl, Bin::Shr, Bin::ShrU];
const TRI: [Tri; 4] = [Tri::Mad, Tri::Fma, Tri::BitsU, Tri::Bits];
const CMP: [Cmp; 6] = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::LtU, Cmp::LeU];
const CONV: [Conv; 11] = [Conv::Bits, Conv::FloatToInt, Conv::FloatToUint, Conv::IntToFloat, Conv::UintToFloat, Conv::Widen, Conv::WidenU, Conv::Narrow, Conv::HalfToFloat, Conv::FloatToHalf, Conv::BoolToInt];

// ------------------------------------------------------- one operation ----

/// Where an argument comes from.
#[derive(Clone, Copy, Debug)]
enum From {
    Input,
    Const(u64),
    First, // it is the first argument
}

fn input(b: &mut Builder, slot: u32, t: Type) -> Value {
    let mut word = |k| {
        let x = b.input(slot, k, Interpolate::Flat);
        b.convert(Conv::Bits, Type::I32, x)
    };
    let (low, high) = (word(0), word(1));
    match t {
        Type::I32 => low,
        Type::F32 => b.convert(Conv::Bits, t, low),
        Type::Bool => {
            let zero = b.i32(0);
            b.cmp(Cmp::Ne, low, zero)
        }
        _ => {
            let (low, high, by) = (b.convert(Conv::WidenU, Type::I64, low), b.convert(Conv::WidenU, Type::I64, high), b.one(Op::Const(Type::I64, 32)));
            let high = b.bin(Bin::Shl, high, by);
            b.bin(Bin::Or, low, high)
        }
    }
}

/// The words of `v`, as outputs.
fn output(b: &mut Builder, v: Value, t: Type) {
    let i32 = Type::I32;
    match t {
        Type::I32 => b.output(0, 0, None, v),
        Type::F32 | Type::Bool => {
            let v = b.convert(if t == Type::Bool { Conv::BoolToInt } else { Conv::Bits }, i32, v);
            b.output(0, 0, None, v);
        }
        _ => {
            let by = b.one(Op::Const(Type::I64, 32));
            let high = b.bin(Bin::ShrU, v, by);
            for (k, x) in [v, high].into_iter().enumerate() {
                let x = b.convert(Conv::Narrow, i32, x);
                b.output(0, k as u32, None, x);
            }
        }
    }
}

/// A program that does one thing; `None` if the form has no such operation.
fn one(types: &[Type], from: &[From], to: Type, op: impl Fn(&[Value]) -> Op, how: Runs) -> Option<thread::Compiled> {
    let mut b = Builder::new(Stage::Vertex);
    let mut args: Vec<Value> = Vec::new();
    for (i, (&t, from)) in types.iter().zip(from).enumerate() {
        let v = match *from {
            From::First => args[0],
            From::Const(x) => b.one(Op::Const(t, x)),
            From::Input => input(&mut b, i as u32, t),
        };
        args.push(v);
    }
    let v = match op(&args) {
        op @ Op::Convert(..) => b.op_as(to, 1, op)[0],
        op => b.one(op),
    };
    output(&mut b, v, to);
    let s = b.finish().ok()?;
    Some(thread::compile(&s, key(&s, 1), 8, how).unwrap())
}

/// Eight rows of arguments, and what came of them.
fn run(program: &dyn Program, rows: &[[u64; 3]]) -> [u64; 8] {
    let mut inputs = [[0; 8]; 12];
    for (i, row) in rows.iter().enumerate() {
        for (k, x) in row.iter().enumerate() {
            (inputs[4 * k][i], inputs[4 * k + 1][i]) = (*x as u32, (x >> 32) as u32);
        }
    }
    let mut outputs = [[0; 8]; 4];
    let none = core::ptr::null::<u8>();
    let (system, root) = ([[0u32; 8]; SysValue::LaneAlive as usize + 1], [0u32; opos_gputypes::ROOT_WORDS]);
    let mut call = Call { live: 0xff, helpers: 0, killed: 0, reserved: 0, inputs: inputs.as_ptr(), outputs: outputs.as_mut_ptr(), system: system.as_ptr(), root: root.as_ptr(), views: none, samplers: none, shared: none.cast_mut(), scratch: none.cast_mut(), ..Call::new(&HELP) };
    // SAFETY: the shader looks at its inputs and outputs alone.
    unsafe { program.run(&mut call) };
    core::array::from_fn(|i| u64::from(outputs[0][i]) | u64::from(outputs[1][i]) << 32)
}

// ------------------------------------------------------------- numbers ----

fn edges(t: Type) -> Vec<u64> {
    match t {
        Type::Bool => vec![0, 1],
        Type::I32 => [0, 1, 2, 3, 7, 31, 32, 33, 63, 0xff, 0xffff, 0x1_0000, 0x3c00, 0x3ff, 0x7c00, 0x7c01, 0xfc00, 0x8001, 0x7fff_ffff, 0x8000_0000, 0x8000_0001, 0xffff_fffe, 0xffff_ffff].to_vec(),
        Type::F32 => [0.0, 0.5, 1.0, 1.5, 2.5, 0.999_999_94, 1.000_000_1, 1e-39, 1.1e-38, f32::MIN_POSITIVE, 1.5e-38, 6e-8, 6.1e-5, 65504.0, 65519.0, 65520.0, 8_388_607.5, 16_777_216.0, 2_147_483_500.0, 2_147_483_648.0, 4_294_967_000.0, 4_294_967_296.0, 1e-19, 1e19, f32::MAX, f32::INFINITY, f32::NAN]
            .iter()
            .flat_map(|x| [u64::from(x.to_bits()), u64::from(x.to_bits() | 1 << 31)])
            .collect(),
        Type::I64 => [0, 1, 2, 31, 32, 63, 64, 65, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 1 << 32, 1 << 53, (1 << 53) + 1, i64::MAX as u64, 1 << 63, (1 << 63) + 1, u64::MAX - 1, u64::MAX].to_vec(),
        Type::F64 => unreachable!("Xe-LP has none"),
    }
}

fn random(r: &mut Random, t: Type) -> u64 {
    match t {
        Type::Bool => r.next() & 1,
        Type::I32 => r.int().into(),
        Type::F32 => r.float().to_bits().into(),
        Type::I64 => (r.next() as i64 >> r.below(64)) as u64,
        Type::F64 => unreachable!("Xe-LP has none"),
    }
}

/// Every pair of edges, then random ones.
fn rows(r: &mut Random, types: &[Type], many: usize) -> Vec<[u64; 3]> {
    let list = |i: usize| types.get(i).map_or(vec![0], |&t| edges(t));
    let mut rows = Vec::new();
    for &a in &list(0) {
        for &b in &list(1) {
            let c = if types.len() > 2 { random(r, types[2]) } else { 0 };
            rows.push([a, b, c]);
        }
    }
    rows.extend((0..many).map(|_| core::array::from_fn(|i| types.get(i).map_or(0, |&t| random(r, t)))));
    rows.resize(rows.len().next_multiple_of(8), [0; 3]);
    rows
}

/// NaNs are one, in a half too.
fn plain(name: &str, t: Type, v: u64) -> u64 {
    match t {
        Type::I32 if name.starts_with("FloatToHalf") && v & 0x7fff > 0x7c00 => 0x7e00,
        Type::F32 if f32::from_bits(v as u32).is_nan() => 0x7fc0_0000,
        _ => v,
    }
}

/// Everything in one way after another: all from inputs, then some constant.
fn ways(types: &[Type]) -> Vec<Vec<From>> {
    let mut ways = vec![vec![From::Input; types.len()]];
    if types.len() == 2 {
        ways.push(vec![From::Input, From::First]);
        for &x in edges(types[1]).iter().step_by(2) {
            ways.push(vec![From::Input, From::Const(x)]);
        }
        for &x in edges(types[0]).iter().step_by(3) {
            ways.push(vec![From::Const(x), From::Input]);
        }
    } else if types.len() == 3 {
        if types[0] == types[1] {
            ways.extend([vec![From::Input, From::First, From::Input], vec![From::Input, From::Input, From::First], vec![From::Input, From::First, From::First]]);
        }
        for &x in edges(types[1]).iter().step_by(2) {
            ways.extend(edges(types[2]).iter().step_by(3).map(|&y| vec![From::Input, From::Const(x), From::Const(y)]));
        }
    }
    ways
}

/// Compares an operation in all ways; how many ways there are.
fn same(name: &str, types: &[Type], to: Type, op: impl Fn(&[Value]) -> Op, right: impl Fn([u64; 3]) -> u64, how: Runs) -> usize {
    let mut r = Random(types.len() as u64);
    let mut count = 0;
    for way in ways(types) {
        let Some(program) = one(types, &way, to, &op, how) else {
            assert_eq!(count, 0, "{name} of {types:?} {way:?}");
            return 0;
        };
        count += 1;
        for rows in rows(&mut r, types, if count == 1 { 8_000 } else { 80 }).chunks(8) {
            let got = run(&program, rows);
            for (row, got) in rows.iter().zip(got) {
                let mut seen = *row;
                for (i, from) in way.iter().enumerate() {
                    match from {
                        From::Input => {}
                        From::First => seen[i] = seen[0],
                        From::Const(x) => seen[i] = *x,
                    }
                }
                let right = if to == Type::Bool { u64::from((right(seen) as u32).wrapping_neg()) } else { right(seen) };
                assert_eq!(plain(name, to, got), plain(name, to, right), "{name} of {types:?} {way:?} at {seen:x?}: {got:x}, not {right:x}");
            }
        }
    }
    count
}

fn inexact(op: Un) -> bool {
    matches!(op, Un::Sqrt | Un::Rsqrt | Un::Rcp | Un::Exp2 | Un::Log2 | Un::Sin | Un::Cos)
}

/// Does every number below `count`, a few at a time; the sum.
fn share(count: usize, one: impl Fn(usize) -> usize + Sync) -> usize {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| s.spawn(|| core::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)).filter(|&n| n < count)).map(&one).sum::<usize>()))
            .collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).sum()
    })
}

/// Compares one operation of one type; 0 if the form has no such.
type Case = Box<dyn Fn(Runs) -> usize + Sync>;

fn cases() -> Vec<Case> {
    let mut all: Vec<Case> = Vec::new();
    for t in TYPES {
        for op in UN.into_iter().filter(|&op| !inexact(op)) {
            all.push(Box::new(move |how| same(&format!("{op:?}"), &[t], t, |v| Op::Unary(op, v[0]), |[a, ..]| arith::unary(op, t, a), how)));
        }
        for op in BIN.into_iter().filter(|&op| op != Bin::Div || t != Type::F32) {
            all.push(Box::new(move |how| same(&format!("{op:?}"), &[t; 2], t, |v| Op::Binary(op, v[0], v[1]), |[a, b, _]| arith::binary(op, t, a, b), how)));
        }
        for op in TRI {
            all.push(Box::new(move |how| same(&format!("{op:?}"), &[t; 3], t, |v| Op::Ternary(op, v[0], v[1], v[2]), |[a, b, c]| arith::ternary(op, t, a, b, c), how)));
        }
        for op in CMP {
            all.push(Box::new(move |how| same(&format!("{op:?}"), &[t; 2], Type::Bool, |v| Op::Compare(op, v[0], v[1]), |[a, b, _]| arith::compare(op, t, a, b).into(), how)));
        }
        all.push(Box::new(move |how| same("Select", &[Type::Bool, t, t], t, |v| Op::Select(v[0], v[1], v[2]), |[on, a, b]| if on == 0 { b } else { a }, how)));
        for to in TYPES {
            for op in CONV {
                all.push(Box::new(move |how| same(&format!("{op:?} to {to:?}"), &[t], to, |v| Op::Convert(op, to, v[0]), |[a, ..]| arith::convert(op, t, to, a), how)));
            }
        }
    }
    all
}

fn exact(how: Runs) {
    let all = cases();
    let has = share(all.len(), |n| usize::from(all[n](how) > 0));
    assert_eq!(has, KINDS, "operations the form has");
}

#[test]
fn exact_operations_give_the_same_bits() {
    exact(eu::execute);
}

#[test]
#[ignore = "waits: 16, 24"]
fn exact_operations_give_the_same_bits_in_the_simulator() {
    exact(thread::simulator);
}

// ------------------------------------------------- the inexact operations ----

/// The specification's error for each (22.10, 3.1.3).
fn within(op: &str, x: f64, right: f64, got: f32) -> bool {
    let g = f64::from(got);
    let small = f64::from(f32::MIN_POSITIVE) * 1.000_001;
    let wave = matches!(op, "Sin" | "Cos");
    if right.is_nan() || got.is_nan() {
        return right.is_nan() && got.is_nan();
    }
    // What is about to be flushed, or to overflow, may do so.
    if right.abs() < small && g.abs() <= small || right == g {
        return wave || right == 0.0 || right.is_sign_negative() == g.is_sign_negative();
    }
    if right.is_infinite() || g.is_infinite() {
        return right.abs() >= f64::from(f32::MAX) * (1.0 - 1e-6) && (right.is_infinite() == g.is_infinite() || g.abs() > 3.4e38) && right.signum() == g.signum();
    }
    // Of the numbers around it, or of the largest there are.
    let size = (right.abs() as f32).min(f32::MAX.next_down());
    let ulp = f64::from(size.next_up()) - f64::from(size);
    let relative = 1.0 / 2_097_152.0;
    let e = (g - right).abs();
    match op {
        "Rcp" | "Rsqrt" | "Exp2" => e <= right.abs() * relative,
        "Log2" if (0.5..=2.0).contains(&x) => e <= relative,
        "Log2" => e <= right.abs() * relative,
        "Sqrt" => e <= ulp,
        "Div" => e <= 2.5 * ulp,
        _ if x.abs() <= 100.0 * std::f64::consts::PI => e <= 0.0008,
        _ => g.abs() <= 1.0,
    }
}

/// How the processor sees it.
fn flushed(x: u64) -> f64 {
    let x = f32::from_bits(x as u32);
    f64::from(if x.is_subnormal() { 0f32.copysign(x) } else { x })
}

fn near(name: &str, program: &dyn Program, rows: impl Iterator<Item = [u64; 3]>, right: impl Fn(f64, f64) -> f64) {
    let rows: Vec<_> = rows.collect();
    for rows in rows.chunks(8) {
        for (&[a, b, _], got) in rows.iter().zip(run(program, rows)) {
            let (x, y, got) = (flushed(a), flushed(b), f32::from_bits(got as u32));
            assert!(within(name, x, right(x, y), got), "{name} of {x:e} {y:e} ({a:#x}, {b:#x}): {got:e}, not {:e}", right(x, y));
            assert!(!got.is_subnormal(), "{name} of {x:e} {y:e} gives a denormal");
        }
    }
}

fn within_the_error(how: Runs) {
    type Right = fn(f64) -> f64;
    let list: [(Un, Right); 7] = [(Un::Rcp, |x| 1.0 / x), (Un::Sqrt, f64::sqrt), (Un::Rsqrt, |x| 1.0 / x.sqrt()), (Un::Exp2, f64::exp2), (Un::Log2, f64::log2), (Un::Sin, f64::sin), (Un::Cos, f64::cos)];
    let f32 = Type::F32;
    // From one end of all floats to the other.
    let step = if cfg!(debug_assertions) { 200_003 } else { 10_007 };
    std::thread::scope(|s| {
        for (op, right) in list {
            s.spawn(move || {
                let name = format!("{op:?}");
                let program = one(&[f32], &[From::Input], f32, |v| Op::Unary(op, v[0]), how).unwrap();
                let bits = (0..=u32::MAX).step_by(step).map(u64::from);
                // Where the shapes are: small numbers, and close to 1.
                let dense = (0..40_000).map(|i| u64::from((i as f32 / 60.0 - 330.0).to_bits())).chain((0x3f7f_8000..0x3f80_8000).step_by(7));
                let rows = edges(f32).into_iter().chain(dense).chain(bits).map(|x| [x, 0, 0]);
                near(&name, &program, rows, |x, _| right(x));
            });
        }
        s.spawn(|| {
            for way in ways(&[f32; 2]) {
                let program = one(&[f32; 2], &way, f32, |v| Op::Binary(Bin::Div, v[0], v[1]), how).unwrap();
                let rows = rows(&mut Random(5), &[f32; 2], if matches!(way[..], [From::Input, From::Input]) { 80_000 } else { 80 }).into_iter().map(|[a, b, _]| match way[..] {
                    [From::Const(a), _] => [a, b, 0],
                    [_, From::Const(b)] => [a, b, 0],
                    [_, From::First] => [a, a, 0],
                    _ => [a, b, 0],
                });
                near("Div", &program, rows, |x, y| x / y);
            }
        });
    });
}

#[test]
fn inexact_operations_are_within_the_specifications_error() {
    within_the_error(eu::execute);
}

#[test]
#[ignore = "waits: 16, 24"]
fn inexact_operations_are_within_the_specifications_error_in_the_simulator() {
    within_the_error(thread::simulator);
}
