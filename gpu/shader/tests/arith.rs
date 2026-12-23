//! Operations no table of WARP's covers, against plain Rust, and the rounding
//! of the others over many random numbers.

use opos_shader::{Bin, Cmp, Conv, Tri, Type, Un, arith};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

fn f(x: f32) -> u64 {
    x.to_bits().into()
}

/// What x86 gives with denormals flushed on both sides, by its own rounding:
/// the hardware judges what is too small.
fn sse(op: Bin, a: f32, b: f32) -> f32 {
    let r: f32;
    let (mut old, mxcsr) = (0u32, 0x9fc0u32); // flush, denormals are zeros, no exceptions
    // SAFETY: the control word is put back at once.
    unsafe {
        macro_rules! run {
            ($i:literal) => {
                std::arch::asm!("stmxcsr [{o}]", "ldmxcsr [{n}]", concat!($i, " {r}, {b}"), "ldmxcsr [{o}]", o = in(reg) &mut old, n = in(reg) &mxcsr, r = inout(xmm_reg) a => r, b = in(xmm_reg) b)
            };
        }
        match op {
            Bin::Add => run!("addss"),
            Bin::Sub => run!("subss"),
            _ => run!("mulss"),
        }
    }
    r
}

#[test]
fn sums_and_products_are_the_processors() {
    let mut r = Random(1);
    for i in 0..3_000_000u32 {
        let (a, mut b) = (r.next() as u32, r.next() as u32);
        if i % 2 == 0 {
            // A product about the smallest normal number.
            let e = (a >> 23 & 255).clamp(1, 126);
            b = b & 0x807f_ffff | (126 - e + (b >> 23 & 3)) << 23;
        }
        let (a, b) = (f32::from_bits(a), f32::from_bits(b));
        for op in [Bin::Add, Bin::Sub, Bin::Mul] {
            let (o, w) = (arith::binary(op, Type::F32, f(a), f(b)) as u32, sse(op, a, b));
            assert!(o == w.to_bits() || w.is_nan() && f32::from_bits(o).is_nan(), "{op:?} {a:e} {b:e}: {o:x}, {:x}", w.to_bits());
        }
    }
}

#[test]
fn fused_rounds_once() {
    let mut r = Random(2);
    let mut near = 0;
    for i in 0..3_000_000u32 {
        let (a, b, mut c) = (f32::from_bits(r.next() as u32), f32::from_bits(r.next() as u32), f32::from_bits(r.next() as u32));
        if i % 2 == 0 {
            // A sum that nearly cancels, or lies about half a unit away.
            let p = a * b;
            c = f32::from_bits((-p).to_bits() ^ r.next() as u32 % 4 ^ (r.next() as u32 % 26) << 23);
            near += 1;
        }
        let got = f32::from_bits(arith::ternary(Tri::Fma, Type::F32, f(a), f(b), f(c)) as u32);
        let (a, b, c) = (arith::float(f(a)), arith::float(f(b)), arith::float(f(c)));
        let want = a.mul_add(b, c);
        // Where the result is about to be denormal the specification leaves no
        // choice but its size: it is flushed, or the smallest normal number.
        if want.abs() <= f32::MIN_POSITIVE {
            assert!(got == 0.0 || got.abs() == f32::MIN_POSITIVE, "{a:e} {b:e} {c:e}");
            assert!(want.abs() == f32::MIN_POSITIVE || got == 0.0);
        } else {
            assert!(got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(), "{a:e} * {b:e} + {c:e}: {got:e}, {want:e}");
        }
    }
    assert!(near > 0);
}

#[test]
fn nothing_times_anything_is_nothing() {
    for x in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 3.0, -0.0] {
        for zero in [0.0, -0.0, 1e-40, -1e-40] {
            assert_eq!(arith::binary(Bin::MulLegacy, Type::F32, f(x), f(zero)), 0);
            assert_eq!(arith::binary(Bin::MulLegacy, Type::F32, f(zero), f(x)), 0);
        }
    }
    assert_eq!(arith::binary(Bin::MulLegacy, Type::F32, f(3.0), f(-2.0)), f(-6.0));
}

#[test]
fn whole_numbers() {
    let min = i32::MIN as u32 as u64;
    let div = |a: i32, b: i32| (arith::binary(Bin::Div, Type::I32, a as u32 as u64, b as u32 as u64) as i32, arith::binary(Bin::Rem, Type::I32, a as u32 as u64, b as u32 as u64) as i32);
    assert_eq!(div(-7, 2), (-3, -1));
    assert_eq!(div(7, -2), (-3, 1));
    assert_eq!(div(5, 0), (-1, -1));
    assert_eq!(div(i32::MIN, -1), (i32::MIN, 0));
    assert_eq!(arith::unary(Un::Abs, Type::I32, min), min);
    assert_eq!(arith::convert(Conv::BoolToInt, Type::Bool, Type::I32, 1), 0xffff_ffff);
    let mut r = Random(3);
    for _ in 0..200_000 {
        let (a, b) = (r.next() >> (r.next() & 63), r.next() >> (r.next() & 63));
        let (i, j) = (a as i64, b as i64);
        let l = |op| arith::binary(op, Type::I64, a, b);
        assert_eq!(l(Bin::Add), (a as u128 + b as u128) as u64);
        assert_eq!(l(Bin::Sub), (a as i128 - b as i128) as u64);
        assert_eq!(l(Bin::Mul), (a as u128 * b as u128) as u64);
        assert_eq!(l(Bin::MulHighU), (a as u128 * b as u128 >> 64) as u64);
        assert_eq!(l(Bin::MulHigh), (i as i128 * j as i128 >> 64) as u64);
        assert_eq!(l(Bin::DivU), if b == 0 { u64::MAX } else { a / b });
        assert_eq!(l(Bin::RemU), if b == 0 { u64::MAX } else { a % b });
        assert_eq!(l(Bin::Div), if b == 0 { u64::MAX } else { (i as i128 / j as i128) as u64 });
        assert_eq!(l(Bin::Rem), if b == 0 { u64::MAX } else { (i as i128 % j as i128) as u64 });
        assert_eq!((l(Bin::Min), l(Bin::MaxU)), (if i < j { a } else { b }, if a > b { a } else { b }));
        assert_eq!(l(Bin::Shl), a << (b % 64));
        assert_eq!(l(Bin::Shr), (i >> (b % 64)) as u64);
        assert_eq!(l(Bin::ShrU), a >> (b % 64));
        assert_eq!(arith::compare(Cmp::Lt, Type::I64, a, b), i < j);
        assert_eq!(arith::compare(Cmp::LtU, Type::I64, a, b), a < b);
        assert_eq!(arith::ternary(Tri::Mad, Type::I64, a, b, 5), a.wrapping_mul(b).wrapping_add(5));
        assert_eq!(arith::convert(Conv::Narrow, Type::I64, Type::I32, a), a & 0xffff_ffff);
        assert_eq!(arith::convert(Conv::Widen, Type::I32, Type::I64, a & 0xffff_ffff), a as i32 as i64 as u64);
        assert_eq!(arith::convert(Conv::IntToFloat, Type::I64, Type::F32, a), f(i as f32));
        assert_eq!(arith::convert(Conv::UintToFloat, Type::I64, Type::F64, a), (a as f64).to_bits());
        assert_eq!(arith::convert(Conv::FloatToInt, Type::F64, Type::I64, a), f64::from_bits(a) as i64 as u64);
        assert_eq!(arith::convert(Conv::FloatToUint, Type::F32, Type::I64, a & 0xffff_ffff), f32::from_bits(a as u32) as u64);
    }
}

#[test]
fn halves() {
    for h in 0..=0xffffu32 {
        let x = f32::from_bits(arith::convert(Conv::HalfToFloat, Type::I32, Type::F32, h.into()) as u32);
        let (e, m) = (h >> 10 & 31, f64::from(h & 0x3ff));
        let size = if e == 31 && m == 0.0 { f64::INFINITY } else if e == 31 { f64::NAN } else if e == 0 { m / 16_777_216.0 } else { (1.0 + m / 1024.0) * 2f64.powi(e as i32 - 15) };
        let want = if h & 0x8000 != 0 { -size } else { size };
        assert!(f64::from(x).to_bits() == want.to_bits() || x.is_nan() && want.is_nan(), "{h:x}: {x}");
        let back = arith::convert(Conv::FloatToHalf, Type::F32, Type::I32, f(x)) as u32;
        assert_eq!(back, if x.is_nan() { 0x7e00 } else { h });
        if x.is_finite() && h & 0x7fff != 0x7bff {
            // Anything on the way to the next is cut off.
            let next = f32::from_bits(arith::convert(Conv::HalfToFloat, Type::I32, Type::F32, (h + 1).into()) as u32);
            assert_eq!(arith::convert(Conv::FloatToHalf, Type::F32, Type::I32, u64::from(next.to_bits() - 1)) as u32, h);
        }
    }
}

/// The inexact ones, over their whole range: nearly the closest float, far
/// inside what the specification allows.
#[test]
fn inexact_ones_are_nearly_exact() {
    let mut r = Random(4);
    let funcs: [(Un, fn(f64) -> f64); 7] = [(Un::Rcp, |x| 1.0 / x), (Un::Sqrt, f64::sqrt), (Un::Rsqrt, |x| 1.0 / x.sqrt()), (Un::Exp2, f64::exp2), (Un::Log2, f64::log2), (Un::Sin, f64::sin), (Un::Cos, f64::cos)];
    for i in 0..200_000 {
        let x = arith::float(r.next() >> 32);
        let x = if i % 2 == 0 { x } else { (r.next() as i32 >> (r.next() % 24)) as f32 / 65536.0 };
        for (op, truth) in funcs {
            let got = f32::from_bits(arith::unary(op, Type::F32, f(x)) as u32);
            let want = truth(x.into()) as f32;
            let same = got == want || got.is_nan() && want.is_nan() || want.abs() <= f32::MIN_POSITIVE && got.abs() <= f32::MIN_POSITIVE;
            assert!(same || got.to_bits().abs_diff(want.to_bits()) == 1, "{op:?} {x:e}: {got:e}, {want:e}");
        }
    }
}
