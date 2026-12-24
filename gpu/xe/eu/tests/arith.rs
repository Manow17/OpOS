//! Each arithmetic form against plain Rust, over numbers at the edges and at random.

mod common;
use common::*;
use opos_xe_isa::{Num::*, Opcode::*, *};

const WHOLE: [u32; 16] = [0, 1, 2, 3, 31, 32, 0x7f, 0x80, 0xff, 0x7fff, 0x8000, 0xffff, 0x7fff_ffff, 0x8000_0000, 0xffff_fffe, 0xffff_ffff];
const SINGLES: [u32; 16] = [
    0, 0x8000_0000, 0x3f80_0000, 0xbf80_0000, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 1, 0x807f_ffff, 0x0080_0000, 0x7f7f_ffff, 0x3f00_0000, 0xbfc0_0000, 0x4b00_0001, 0x3eaa_aaab, 0xc048_f5c3,
];

/// Three sources of 16 lanes, at the edges first.
fn sources(dice: &mut Dice, round: usize, float: bool) -> [[u32; 16]; 3] {
    let edges = if float { SINGLES } else { WHOLE };
    let mut any = |k: usize, lane: usize| match round {
        0..16 => edges[if k == 0 { lane } else { (lane + round * k) % 16 }],
        _ if float && round % 2 == 0 => (dice.next() as u32 & 0x07ff_ffff) + 0x3c00_0000 | (dice.next() as u32 & 1) << 31,
        _ => dice.next() as u32,
    };
    [0, 1, 2].map(|k| std::array::from_fn(|lane| any(k, lane)))
}

/// Runs one instruction of 16 lanes, r10 from r20, r30 and r40, and hands on what each lane gave.
fn each(num: Num, count: usize, make: impl Fn(&[Operand]) -> Vec<Instr>, right: impl Fn(u32, u32, u32) -> u32) {
    let mut dice = Dice(7);
    for round in 0..200 {
        let v = sources(&mut dice, round, num == F);
        let mut regs = fresh();
        for k in 0..3 {
            put(&mut regs, 20 + 10 * k, Ud, &v[k].map(u64::from));
        }
        let src: Vec<Operand> = [20, 30, 40][..count].iter().map(|n| row(*n, num)).collect();
        let program = make(&src);
        run(&program, 0xffff, &mut regs).unwrap();
        for (lane, got) in get(&regs, 10, Ud, 1, 16).into_iter().enumerate() {
            let want = right(v[0][lane], v[1][lane], v[2][lane]);
            let nan = |b: u32| num == F && f32::from_bits(b).is_nan();
            assert!(got as u32 == want || nan(got as u32) && nan(want), "{:?} of {:x?}: {got:x}, not {want:x}", program[0].op, v.map(|v| v[lane]));
        }
    }
}

fn whole(code: Opcode, num: Num, count: usize, right: impl Fn(u32, u32, u32) -> u32) {
    each(num, count, |src| vec![op(code, 16, to(10, num, 1), src)], right);
}

/// Denormals are zeros of their sign.
fn flushed(x: f32) -> f32 {
    if x.is_subnormal() { 0f32.copysign(x) } else { x }
}

fn single(code: Opcode, count: usize, right: impl Fn(f32, f32, f32) -> f32) {
    let f = |b: u32| flushed(f32::from_bits(b));
    each(F, count, |src| vec![op(code, 16, to(10, F, 1), src)], |a, b, c| flushed(right(f(a), f(b), f(c))).to_bits());
}

#[test]
fn whole_numbers() {
    whole(Add, D, 2, |a, b, _| a.wrapping_add(b));
    each(D, 2, |src| vec![op(Mul, 16, to(10, D, 1), &[src[0], r(30, 0, Uw, (16, 8, 2))])], |a, b, _| a.wrapping_mul(b & 0xffff));
    whole(Mad, D, 3, |a, b, c| a.wrapping_add(b.wrapping_mul(c)));
    whole(Avg, D, 2, |a, b, _| ((i64::from(a as i32) + i64::from(b as i32) + 1) >> 1) as u32);
    whole(Avg, Ud, 2, |a, b, _| ((u64::from(a) + u64::from(b) + 1) >> 1) as u32);
    whole(And, Ud, 2, |a, b, _| a & b);
    whole(Or, Ud, 2, |a, b, _| a | b);
    whole(Xor, D, 2, |a, b, _| a ^ b);
    whole(Not, D, 1, |a, _, _| !a);
    whole(Mov, D, 1, |a, _, _| a);
    whole(Shl, D, 2, |a, b, _| a << (b & 31));
    whole(Shr, Ud, 2, |a, b, _| a >> (b & 31));
    whole(Asr, D, 2, |a, b, _| ((a as i32) >> (b & 31)) as u32);
    whole(Asr, Ud, 2, |a, b, _| a >> (b & 31));
    whole(Rol, Ud, 2, |a, b, _| a.rotate_left(b & 31));
    whole(Ror, Ud, 2, |a, b, _| a.rotate_right(b & 31));
    whole(Bfrev, Ud, 1, |a, _, _| a.reverse_bits());
    whole(Cbit, Ud, 1, |a, _, _| a.count_ones());
    whole(Lzd, Ud, 1, |a, _, _| a.leading_zeros());
    whole(Fbl, Ud, 1, |a, _, _| if a == 0 { !0 } else { a.trailing_zeros() });
    whole(Fbh, Ud, 1, |a, _, _| if a == 0 { !0 } else { a.leading_zeros() });
    each(D, 1, |src| vec![op(Fbh, 16, to(10, Ud, 1), src)], |a, _, _| match a as i32 {
        0 | -1 => !0,
        i if i < 0 => (!i).leading_zeros(),
        i => i.leading_zeros(),
    });
}

#[test]
fn fields_of_bits() {
    let extract = |a: u32, b: u32, c: u32, signed: bool| {
        let (width, offset) = (a & 31, b & 31);
        let end = (offset + width).min(32);
        let up = 32 - end;
        match width {
            0 => 0,
            _ if signed => ((c << up) as i32 >> (up + offset)) as u32,
            _ => c << up >> (up + offset),
        }
    };
    whole(Bfe, Ud, 3, |a, b, c| extract(a, b, c, false));
    whole(Bfe, D, 3, |a, b, c| extract(a, b, c, true));
    whole(Bfi1, Ud, 2, |a, b, _| ((1 << (a & 31)) - 1) << (b & 31));
    // The macro: bfi1 makes the mask, bfi2 puts the field in.
    let insert = |src: &[Operand]| vec![op(Bfi1, 16, to(10, Ud, 1), &src[..2]), op(Bfi2, 16, to(10, Ud, 1), &[row(10, Ud), row(40, Ud), row(20, Ud)])];
    each(Ud, 2, insert, |a, b, c| {
        let (width, offset) = (a & 31, b & 31);
        (0..width).filter(|k| offset + k < 32).fold(a, |all, k| all & !(1 << (offset + k)) | (c >> k & 1) << (offset + k))
    });
}

/// The manual's own: mul, mach and mov for all 64 bits of a product, eight lanes at a time.
#[test]
fn long_products() {
    for num in [D, Ud] {
        let mut dice = Dice(11);
        for round in 0..200 {
            let v = sources(&mut dice, round, false);
            let mut regs = fresh();
            put(&mut regs, 2, Ud, &v[0][..8].iter().map(|x| u64::from(*x)).collect::<Vec<_>>());
            put(&mut regs, 3, Ud, &v[1][..8].iter().map(|x| u64::from(*x)).collect::<Vec<_>>());
            let program = [
                op(Mul, 8, acc(0, num), &[row(2, num), r(3, 0, Uw, (16, 8, 2))]),
                op(Mach, 8, to(5, num, 1), &[row(2, num), row(3, num)]),
                op(Mov, 8, to(6, num, 1), &[acc(0, num)]),
            ];
            run(&program, 0xff, &mut regs).unwrap();
            for lane in 0..8 {
                let (a, b) = (v[0][lane], v[1][lane]);
                let whole = if num == D { (i64::from(a as i32) * i64::from(b as i32)) as u64 } else { u64::from(a) * u64::from(b) };
                let got = get(&regs, 5, Ud, 1, 8)[lane] << 32 | get(&regs, 6, Ud, 1, 8)[lane];
                assert_eq!(got, whole, "{num:?} {a:x} * {b:x}");
            }
        }
    }
}

#[test]
fn carries_and_borrows() {
    for code in [Addc, Subb] {
        let program = |src: &[Operand]| vec![op(code, 8, to(12, Ud, 1), src), op(Mov, 8, to(10, Ud, 1), &[acc(0, Ud)]), op(Mov, 8, to(11, Ud, 1), &[row(12, Ud)])];
        let mut regs = fresh();
        put(&mut regs, 20, Ud, &[0, 1, 0xffff_ffff, 0xffff_ffff, 5, 7, 0x8000_0000, 0]);
        put(&mut regs, 30, Ud, &[0, 2, 1, 0xffff_ffff, 5, 6, 0x8000_0000, 1]);
        run(&program(&[row(20, Ud), row(30, Ud)]), 0xff, &mut regs).unwrap();
        let (carry, sum) = (get(&regs, 10, Ud, 1, 8), get(&regs, 11, Ud, 1, 8));
        if code == Addc {
            assert_eq!(carry, [0, 0, 1, 1, 0, 0, 1, 0]);
            assert_eq!(sum, [0, 3, 0, 0xffff_fffe, 10, 13, 0, 1]);
        } else {
            assert_eq!(carry, [0, 1, 0, 0, 0, 0, 0, 1]);
            assert_eq!(sum, [0, 0xffff_ffff, 0xffff_fffe, 0, 0, 1, 0, 0xffff_ffff]);
        }
    }
}

#[test]
fn floats_of_32_bits() {
    single(Add, 2, |a, b, _| a + b);
    single(Mul, 2, |a, b, _| a * b);
    single(Mad, 3, |a, b, c| b.mul_add(c, a));
    single(Frc, 1, |a, _, _| a - a.floor());
    single(Rndd, 1, |a, _, _| a.floor());
    single(Rndu, 1, |a, _, _| a.ceil());
    single(Rnde, 1, |a, _, _| a.round_ties_even());
    single(Rndz, 1, |a, _, _| a.trunc());
}

#[test]
fn multiply_and_accumulate() {
    let sum = |src: &[Operand]| {
        let half = |first: u8| {
            let o = |o: Operand| match o { Operand::Reg { reg, num, .. } => row(reg + first / 8, num), o => o };
            [
                Instr { first_lane: first, ..op(Mov, 8, reg(File::Accumulator, first / 8, 0, F, (0, 0, 1)), &[o(src[2])]) },
                Instr { first_lane: first, ..op(Mac, 8, to(10 + first / 8, F, 1), &[o(src[0]), o(src[1])]) },
            ]
        };
        [half(0), half(8)].concat()
    };
    let f = |b: u32| flushed(f32::from_bits(b));
    each(F, 3, sum, |a, b, c| flushed(f(a).mul_add(f(b), f(c))).to_bits());
}

/// What the manual's tables promise, and how near the functions come.
#[test]
fn math_functions() {
    let near = |function: u8, right: fn(f64) -> f64, slack: f64, from: f64, to_: f64| {
        let mut dice = Dice(3);
        for _ in 0..200 {
            let values: Vec<f32> = (0..16).map(|_| (from + (to_ - from) * (dice.next() >> 32) as f64 / 4_294_967_296.0) as f32).collect();
            let mut regs = fresh();
            put(&mut regs, 20, F, &values.iter().map(|v| v.to_bits().into()).collect::<Vec<_>>());
            run(&math(function, 16, to(10, F, 1), &[row(20, F)]), 0xffff, &mut regs).unwrap();
            for (got, x) in floats(get(&regs, 10, F, 1, 16)).into_iter().zip(values) {
                let want = right(x.into());
                assert!((f64::from(got) - want).abs() <= slack * want.abs().max(1e-3), "{function} of {x}: {got}, not {want}");
            }
        }
    };
    near(1, |x| 1.0 / x, 1e-7, 0.01, 1000.0);
    near(2, f64::log2, 1e-6, 0.01, 1000.0);
    near(3, f64::exp2, 1e-6, -20.0, 20.0);
    near(4, f64::sqrt, 1e-7, 0.0, 1000.0);
    near(5, |x| 1.0 / x.sqrt(), 1e-7, 0.01, 1000.0);
    near(6, f64::sin, 1e-3, -100.0, 100.0);
    near(7, f64::cos, 1e-3, -100.0, 100.0);
}

#[test]
fn math_at_the_edges() {
    let of = |function: u8, x: f32| {
        let mut regs = fresh();
        run(&math(function, 8, to(10, F, 1), &[float(x)]), 1, &mut regs).unwrap();
        floats(get(&regs, 10, F, 1, 1))[0]
    };
    let inf = f32::INFINITY;
    assert_eq!([of(1, 0.0), of(1, -0.0), of(1, inf)], [inf, -inf, 0.0]);
    assert_eq!([of(2, 0.0), of(2, 1.0), of(2, inf)], [-inf, 0.0, inf]);
    assert!(of(2, -1.0).is_nan() && of(4, -1.0).is_nan() && of(5, -1.0).is_nan() && of(6, inf).is_nan() && of(7, -inf).is_nan());
    assert_eq!([of(3, -inf), of(3, 0.0), of(3, 1000.0)], [0.0, 1.0, inf]);
    assert_eq!([of(5, 0.0), of(5, -0.0), of(5, inf)], [inf, -inf, 0.0]);
    assert_eq!([of(6, 0.0), of(7, 0.0)], [0.0, 1.0]);
}

#[test]
fn divisions() {
    for num in [D, Ud] {
        let mut dice = Dice(5);
        for round in 0..200 {
            let mut v = sources(&mut dice, round, false);
            v[1].iter_mut().filter(|b| **b == 0).for_each(|b| *b = 3);
            let mut regs = fresh();
            put(&mut regs, 20, Ud, &v[0][..8].iter().map(|x| u64::from(*x)).collect::<Vec<_>>());
            put(&mut regs, 30, Ud, &v[1][..8].iter().map(|x| u64::from(*x)).collect::<Vec<_>>());
            let src = [row(20, num), row(30, num)];
            let program = [math(11, 8, to(10, num, 1), &src), math(12, 8, to(14, num, 1), &src), math(13, 8, to(15, num, 1), &src)].concat();
            run(&program, 0xff, &mut regs).unwrap();
            for lane in 0..8 {
                let (a, b) = (v[0][lane], v[1][lane]);
                let (i, j) = (a as i32, b as i32);
                let want = if num == D { [i.wrapping_div(j) as u32, i.wrapping_rem(j) as u32] } else { [a / b, a % b] };
                let got = [10, 11, 14, 15].map(|n| get(&regs, n, Ud, 1, 8)[lane] as u32);
                assert_eq!(got, [want[0], want[1], want[0], want[1]], "{num:?} {a:x} / {b:x}");
            }
        }
    }
}

const TESTS: [u8; 6] = [1, 2, 3, 4, 5, 6];

fn holds<T: PartialOrd>(test: u8, a: T, b: T) -> bool {
    [a == b, a != b, a > b, a >= b, a < b, a <= b][test as usize - 1]
}

#[test]
fn comparisons() {
    for test in TESTS {
        // The destination is all ones or zero, and the flag's bits say the same.
        let make = |src: &[Operand]| {
            let num = match src[0] { Operand::Reg { num, .. } => num, _ => D };
            let compare = Instr { condition: Some((test, 1)), ..op(Cmp, 16, to(10, num, 1), src) };
            let by_flag = Instr { predicate: Some((1, true, 1)), ..op(Mov, 16, to(10, num, 1), &[imm(num, 0)]) };
            vec![compare, by_flag]
        };
        let ones = |yes: bool| if yes { !0 } else { 0 };
        each(D, 2, make, |a, b, _| ones(holds(test, a as i32, b as i32)));
        each(Ud, 2, make, |a, b, _| ones(holds(test, a, b)));
        let f = |b: u32| flushed(f32::from_bits(b));
        // All ones are a NaN, which `each` takes for any other: whole numbers then.
        let mut dice = Dice(9);
        for round in 0..100 {
            let v = sources(&mut dice, round, true);
            let mut regs = fresh();
            put(&mut regs, 20, Ud, &v[0].map(u64::from));
            put(&mut regs, 30, Ud, &v[1].map(u64::from));
            run(&make(&[row(20, F), row(30, F)]), 0xffff, &mut regs).unwrap();
            for (lane, got) in get(&regs, 10, Ud, 1, 16).into_iter().enumerate() {
                assert_eq!(got as u32, ones(holds(test, f(v[0][lane]), f(v[1][lane]))), "{test} {:x} {:x}", v[0][lane], v[1][lane]);
            }
        }
    }
}

#[test]
fn smaller_and_larger() {
    let choose = |test: u8| move |src: &[Operand]| vec![Instr { condition: Some((test, 0)), ..op(Sel, 16, match src[0] { Operand::Reg { num, .. } => to(10, num, 1), o => o }, src) }];
    each(D, 2, choose(5), |a, b, _| (a as i32).min(b as i32) as u32);
    each(D, 2, choose(4), |a, b, _| (a as i32).max(b as i32) as u32);
    each(Ud, 2, choose(5), |a, b, _| a.min(b));
    each(Ud, 2, choose(4), |a, b, _| a.max(b));
    let f = |b: u32| flushed(f32::from_bits(b));
    // Of two equal ones the smaller is the second, the larger the first: +0 and -0 show it.
    // -0 is less than +0 here (9:442).
    let less = |a: u32, b: u32| f(a) < f(b) || (f(a), f(b)) == (0.0, 0.0) && a > b;
    each(F, 2, choose(5), |a, b, _| if f(b).is_nan() || less(a, b) { f(a) } else { f(b) }.to_bits());
    each(F, 2, choose(4), |a, b, _| if f(b).is_nan() || f(a) >= f(b) && !less(a, b) { f(a) } else { f(b) }.to_bits());
}

#[test]
fn choices_by_the_third() {
    for test in TESTS {
        let make = |src: &[Operand]| vec![Instr { condition: Some((test, 0)), ..op(Csel, 16, match src[0] { Operand::Reg { num, .. } => to(10, num, 1), o => o }, src) }];
        each(D, 3, make, |a, b, c| if holds(test, c as i32, 0) { a } else { b });
        let f = |b: u32| flushed(f32::from_bits(b));
        each(F, 3, make, |a, b, c| if holds(test, f(c), 0.0) { f(a) } else { f(b) }.to_bits());
    }
}

#[test]
fn between_kinds_of_numbers() {
    let change = |from: Num, into: Num| move |src: &[Operand]| {
        let Operand::Reg { reg, .. } = src[0] else { panic!() };
        vec![op(Mov, 16, to(10, into, 1), &[row(reg, from)])]
    };
    each(D, 1, change(D, F), |a, _, _| (a as i32 as f32).to_bits());
    each(Ud, 1, change(Ud, F), |a, _, _| (a as f32).to_bits());
    // `each` gives floats at the edges only where it is told F; their results are whole here.
    for (into, right) in [(D, (|x| x as i32 as u32) as fn(f32) -> u32), (Ud, |x| x as u32)] {
        let mut dice = Dice(13);
        for round in 0..200 {
            let v = sources(&mut dice, round, true)[0];
            let mut regs = fresh();
            put(&mut regs, 20, Ud, &v.map(u64::from));
            run(&change(F, into)(&[row(20, F)]), 0xffff, &mut regs).unwrap();
            for (got, x) in get(&regs, 10, Ud, 1, 16).into_iter().zip(v) {
                assert_eq!(got as u32, right(f32::from_bits(x)), "{x:x}");
            }
        }
    }
}

/// All halves there are, there and back.
#[test]
fn halves() {
    for first in (0..=0xffffu64).step_by(8) {
        let halves: Vec<u64> = (first..first + 8).collect();
        let mut regs = fresh();
        put(&mut regs, 20, Hf, &halves);
        let program = [op(Mov, 8, to(10, F, 1), &[row(20, Hf)]), op(Mov, 8, to(11, Hf, 1), &[row(10, F)]), op(Mov, 8, to(12, Hf, 2), &[row(10, F)])];
        run(&program, 0xff, &mut regs).unwrap();
        for (lane, h) in halves.into_iter().enumerate() {
            let (exponent, mantissa) = (h >> 10 & 31, (h & 0x3ff) as f32);
            let size = match exponent {
                31 if mantissa != 0.0 => f32::NAN,
                31 => f32::INFINITY,
                0 => mantissa * 2f32.powi(-24),
                e => (1024.0 + mantissa) * 2f32.powi(e as i32 - 25),
            };
            let want = if h >> 15 == 1 { -size } else { size };
            let got = floats(get(&regs, 10, F, 1, 8))[lane];
            assert!(got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(), "{h:x}");
            for back in [get(&regs, 11, Hf, 1, 8)[lane], get(&regs, 12, Hf, 2, 8)[lane]] {
                assert!(back == h || want.is_nan() && back & 0x7fff > 0x7c00, "{h:x} came back as {back:x}");
            }
        }
    }
}

/// To the nearest half, and of two as near to the even one.
#[test]
fn halves_round_to_even() {
    let of = |x: f32| {
        let mut regs = fresh();
        run(&[op(Mov, 1, to(10, Hf, 1), &[float(x)])], 1, &mut regs).unwrap();
        get(&regs, 10, Hf, 1, 1)[0]
    };
    let ulp = 1.0 / 1024.0;
    assert_eq!([of(1.0 + ulp / 2.0), of(1.0 + ulp * 0.51), of(1.0 + ulp * 1.5), of(65519.0), of(65520.0)], [0x3c00, 0x3c01, 0x3c02, 0x7bff, 0x7c00]);
    assert_eq!([of(2f32.powi(-25)), of(2f32.powi(-25) * 1.01), of(2f32.powi(-24) * 1.5)], [0, 1, 2]);
}

#[test]
fn clamping() {
    let clamp = |i: Instr| Instr { saturate: true, ..i };
    let mut regs = fresh();
    put(&mut regs, 20, F, &[2.0f32, -1.0, 0.25, f32::NAN, f32::INFINITY, -0.0, 1.0, 0.75].map(|x| x.to_bits().into()));
    put(&mut regs, 21, D, &[70000, -70000i32 as u32 as u64, 5, 0x7fff_ffff, 0x8000_0000, 0, 255, 256]);
    let program = [
        clamp(op(Mov, 8, to(10, F, 1), &[row(20, F)])),
        clamp(op(Mov, 8, to(11, W, 2), &[row(21, D)])),
        clamp(op(Mov, 8, to(12, Ub, 4), &[row(21, D)])),
        clamp(op(Add, 8, to(13, D, 1), &[row(21, D), row(21, D)])),
    ];
    run(&program, 0xff, &mut regs).unwrap();
    assert_eq!(floats(get(&regs, 10, F, 1, 8)), [1.0, 0.0, 0.25, 0.0, 1.0, 0.0, 1.0, 0.75]);
    assert_eq!(get(&regs, 11, W, 2, 8), [0x7fff, 0x8000, 5, 0x7fff, 0x8000, 0, 255, 256]);
    assert_eq!(get(&regs, 12, Ub, 4, 8), [255, 0, 5, 255, 0, 0, 255, 255]);
    assert_eq!(get(&regs, 13, D, 1, 5), [140000, -140000i32 as u32 as u64, 10, 0x7fff_ffff, 0x8000_0000]);
}

#[test]
fn modifiers() {
    let mut regs = fresh();
    put(&mut regs, 20, F, &[1.0f32, -2.0, 0.0, -0.0].map(|x| x.to_bits().into()));
    put(&mut regs, 21, D, &[1, 0xffff_fffe, 0, 0x8000_0000]);
    let program = [
        op(Mov, 4, to(10, F, 1), &[minus(r(20, 0, F, (4, 4, 1)))]),
        op(Mov, 4, to(11, F, 1), &[abs(r(20, 0, F, (4, 4, 1)))]),
        op(Mov, 4, to(12, D, 1), &[minus(abs(r(21, 0, D, (4, 4, 1))))]),
        // On a pattern of bits the minus turns every bit over.
        op(And, 4, to(13, Ud, 1), &[minus(r(21, 0, Ud, (4, 4, 1))), imm(Ud, 0xff)]),
    ];
    run(&program, 0xf, &mut regs).unwrap();
    assert_eq!(get(&regs, 10, F, 1, 4), [0xbf80_0000, 0x4000_0000, 0x8000_0000, 0]);
    assert_eq!(get(&regs, 11, F, 1, 4), [0x3f80_0000, 0x4000_0000, 0, 0]);
    assert_eq!(get(&regs, 12, D, 1, 4), [0xffff_ffff, 2, 0, 0x8000_0000].map(|x: u64| if x == 2 { 0xffff_fffe } else { x }));
    assert_eq!(get(&regs, 13, Ud, 1, 4), [0xfe, 1, 0xff, 0xff]);
}

/// The chip has no arithmetic of 64 bits, and the manual lists no type for it.
#[test]
fn nothing_of_64_bits() {
    for num in [Q, Uq, Df] {
        for code in [Mov, Not, Rndd] {
            assert_eq!(run(&[op(code, 4, to(10, num, 1), &[r(20, 0, num, (4, 4, 1))])], 0xf, &mut fresh()), Err(opos_gputypes::Error::Unsupported));
        }
        assert_eq!(run(&[op(Mul, 8, to(10, D, 1), &[row(20, D), row(30, D)])], 0xff, &mut fresh()), Err(opos_gputypes::Error::Unsupported));
        for code in [Add, Mul, Shl, And] {
            assert_eq!(run(&[op(code, 4, to(10, num, 1), &[r(20, 0, num, (4, 4, 1)); 2])], 0xf, &mut fresh()), Err(opos_gputypes::Error::Unsupported));
        }
    }
}
