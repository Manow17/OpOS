//! Every operation at its edges against what WARP gave
//! (`windows/arith.cpp` prints the table).

use opos_shader::{arith, Bin, Cmp, Conv, Tri, Type, Un};
use std::collections::HashMap;

struct Table {
    lists: HashMap<String, Vec<u64>>,
    ops: Vec<(String, String, Vec<u64>)>,
}

fn table() -> Table {
    let mut t = Table { lists: HashMap::new(), ops: Vec::new() };
    let mut words = include_str!("warp.txt").split_ascii_whitespace();
    while let Some(kind) = words.next() {
        let name = words.next().unwrap().to_string();
        let types = if kind == "op" { words.next().unwrap().to_string() } else { String::new() };
        let n: usize = words.next().unwrap().parse().unwrap();
        let values = (0..n).map(|_| u64::from_str_radix(words.next().unwrap(), 16).unwrap()).collect();
        if kind == "op" { t.ops.push((name, types, values)) } else { t.lists.insert(name, values); }
    }
    t
}

impl Table {
    /// The inputs of each result, in the order the program tried them.
    fn rows(&self, types: &str) -> Vec<[u64; 3]> {
        let list = |t: u8, kind: &str| match t {
            b'f' => self.lists[&format!("f32.{kind}")].as_slice(),
            b'd' => self.lists[&format!("f64.{kind}")].as_slice(),
            b'h' => if kind == "edges" { self.lists["half.edges"].as_slice() } else { &[] },
            _ => self.lists[&format!("i32.{kind}")].as_slice(),
        };
        let t = &types.as_bytes()[1..];
        let mut rows = Vec::new();
        let random = |k: usize, i: usize| t.get(k).map_or(0, |&t| { let r = list(t, "random"); r[(i + k) % r.len()] });
        match t.len() {
            1 => rows.extend(list(t[0], "edges").iter().map(|&a| [a, 0, 0])),
            2 => for &a in list(t[0], "edges") { rows.extend(list(t[1], "edges").iter().map(|&b| [a, b, 0])) },
            _ => for &a in list(t[0], "few") { for &b in list(t[1], "few") { rows.extend(list(t[2], "few").iter().map(|&c| [a, b, c])) } },
        }
        rows.extend((0..list(t[0], "random").len()).map(|i| [random(0, i), random(1, i), random(2, i)]));
        rows
    }
}

fn kind(c: u8) -> Type {
    match c { b'f' => Type::F32, b'd' => Type::F64, b'b' => Type::Bool, _ => Type::I32 }
}

/// Ours, for a row of the table.
fn ours(name: &str, types: &str, [a, b, c]: [u64; 3]) -> u64 {
    let (to, from) = (kind(types.as_bytes()[0]), kind(types.as_bytes()[1]));
    let un = |op| arith::unary(op, from, a);
    let bin = |op| arith::binary(op, from, a, b);
    let tri = |op| arith::ternary(op, from, a, b, c);
    let cmp = |op| u64::from(arith::compare(op, from, a, b));
    let conv = |op| arith::convert(op, from, to, a);
    match name {
        "neg" => un(Un::Neg), "abs" => un(Un::Abs), "not" => un(Un::Not), "sqrt" => un(Un::Sqrt), "rsqrt" => un(Un::Rsqrt), "rcp" => un(Un::Rcp),
        "exp2" => un(Un::Exp2), "log2" => un(Un::Log2), "sin" => un(Un::Sin), "cos" => un(Un::Cos), "fract" => un(Un::Fract), "floor" => un(Un::Floor),
        "ceil" => un(Un::Ceil), "trunc" => un(Un::Trunc), "round_even" => un(Un::RoundEven), "saturate" => un(Un::Saturate), "count_bits" => un(Un::CountBits),
        "reverse_bits" => un(Un::ReverseBits), "first_low" => un(Un::FirstLow), "first_high" => un(Un::FirstHigh), "first_high_signed" => un(Un::FirstHighSigned),
        "add" => bin(Bin::Add), "sub" => bin(Bin::Sub), "mul" => bin(Bin::Mul), "div" => bin(Bin::Div), "min" => bin(Bin::Min), "max" => bin(Bin::Max),
        "div_u" => bin(Bin::DivU), "rem_u" => bin(Bin::RemU), "mul_high" => bin(Bin::MulHigh), "mul_high_u" => bin(Bin::MulHighU), "min_u" => bin(Bin::MinU), "max_u" => bin(Bin::MaxU),
        "and" => bin(Bin::And), "or" => bin(Bin::Or), "xor" => bin(Bin::Xor), "shl" => bin(Bin::Shl), "shr" => bin(Bin::Shr), "shr_u" => bin(Bin::ShrU),
        "mad" => tri(Tri::Mad), "fma" => tri(Tri::Fma), "bits" => tri(Tri::Bits), "bits_u" => tri(Tri::BitsU),
        "eq" => cmp(Cmp::Eq), "ne" => cmp(Cmp::Ne), "lt" => cmp(Cmp::Lt), "le" => cmp(Cmp::Le), "lt_u" => cmp(Cmp::LtU), "le_u" => cmp(Cmp::LeU),
        "widen" => conv(Conv::Widen), "narrow" => conv(Conv::Narrow), "float_to_int" => conv(Conv::FloatToInt), "float_to_uint" => conv(Conv::FloatToUint),
        "int_to_float" => conv(Conv::IntToFloat), "uint_to_float" => conv(Conv::UintToFloat), "half_to_float" => conv(Conv::HalfToFloat), "float_to_half" => conv(Conv::FloatToHalf),
        _ => panic!("{name}"),
    }
}

/// NaNs count as one, in a half too.
fn plain(name: &str, t: Type, v: u64) -> u64 {
    match t {
        Type::F32 if f32::from_bits(v as u32).is_nan() => 0x7fc0_0000,
        Type::F64 if f64::from_bits(v).is_nan() => 0x7ff8 << 48,
        Type::I32 if name == "float_to_half" && v & 0x7fff > 0x7c00 => 0x7e00,
        _ => v,
    }
}

const INEXACT: [&str; 8] = ["rcp", "div", "sqrt", "rsqrt", "exp2", "log2", "sin", "cos"];

/// Where WARP is wrong by the specification's own words, or free to choose.
fn excused(name: &str, types: &str, row: [u64; 3], ours: u64, warp: u64) -> bool {
    let f = f64::from_bits;
    match (name, types) {
        // Which of two zeros is open; so is flushing a denormal beside a NaN.
        ("min" | "max", "fff") => arith::float(ours) == 0.0 && arith::float(warp) == 0.0,
        ("min" | "max", "ddd") => f(ours) == 0.0 && f(warp) == 0.0,
        // "Round to nearest even is strongly recommended but not required."
        ("uint_to_float", "fu") => ours == u64::from((row[0] as u32 as f32).to_bits()) && ours.abs_diff(warp) == 1,
        // Its fused sum loses the carry into the exponent, five times in the table.
        ("fma", "dddd") => ours == f(row[0]).mul_add(f(row[1]), f(row[2])).to_bits() && [1.0, 2.0].contains(&f(warp).abs()),
        // It gives an end of the range for some numbers well inside (4.18, 0.09)
        // and for NaN, where the specification asks for the whole part and 0.
        ("float_to_int", "id") => ours as u32 == f(row[0]) as i32 as u32 && [0x7fff_ffff, 0x8000_0000].contains(&warp),
        _ => false,
    }
}

#[test]
fn exact_operations_give_warps_bits() {
    let t = table();
    let (mut wrong, mut excuses, mut ops) = (0, 0, 0);
    for (name, types, results) in t.ops.iter().filter(|o| !(INEXACT.contains(&o.0.as_str()))) {
        let rows = t.rows(types);
        assert_eq!(rows.len(), results.len(), "{name} {types}");
        let to = kind(types.as_bytes()[0]);
        ops += 1;
        for (&row, &w) in rows.iter().zip(results) {
            let o = ours(name, types, row);
            if plain(name, to, o) == plain(name, to, w) {
                continue;
            }
            if excused(name, types, row, o, w) {
                excuses += 1;
                continue;
            }
            println!("{name} {types} {:x?}: ours {o:x}, WARP {w:x}", &row[..types.len() - 1]);
            wrong += 1;
        }
    }
    println!("{ops} operations, {excuses} results excused");
    assert_eq!((wrong, excuses), (0, 97));
}

/// The specification's error for each (22.10, 3.1.3); `true_value` in 64 bits.
fn within(name: &str, x: f64, true_value: f64, got: f32) -> bool {
    let (t, g) = (true_value, f64::from(got));
    // A result about to overflow or to be flushed may do so.
    let small = f64::from(f32::MIN_POSITIVE);
    if t.is_nan() || got.is_nan() {
        return t.is_nan() && got.is_nan();
    }
    if t.abs() < small * 1.000001 && g.abs() <= small * 1.000001 || t == g {
        return name.starts_with("sin") || name.starts_with("cos") || t == 0.0 || t.is_sign_negative() == g.is_sign_negative();
    }
    if t.is_infinite() || g.is_infinite() {
        return t.abs() >= f64::from(f32::MAX) * (1.0 - 1e-6) && (t.is_infinite() == g.is_infinite() || g.abs() > 3.4e38) && t.signum() == g.signum();
    }
    let ulp = f64::from(f32::from_bits((t.abs() as f32).to_bits() + 1)) - f64::from(t.abs() as f32);
    let e = (g - t).abs();
    let relative = 1.0 / 2_097_152.0;
    match name {
        "rcp" | "rsqrt" | "exp2" => e <= t.abs() * relative,
        "log2" if (0.5..=2.0).contains(&x) => e <= relative,
        "log2" => e <= t.abs() * relative,
        "sqrt" => e <= ulp,
        // By way of the reciprocal: one unit there, half of one in the product.
        "div" => e <= 2.5 * ulp,
        "sin" | "cos" if x.abs() <= 100.0 * std::f64::consts::PI => e <= 0.0008,
        _ => g.abs() <= 1.0,
    }
}

fn truth(name: &str, x: f64, y: f64) -> f64 {
    match name {
        "rcp" => 1.0 / x,
        "div" => x / y,
        "sqrt" => x.sqrt(),
        "rsqrt" => 1.0 / x.sqrt(),
        "exp2" => x.exp2(),
        "log2" => x.log2(),
        "sin" => x.sin(),
        "cos" => x.cos(),
        _ => panic!("{name}"),
    }
}

#[test]
fn inexact_operations_are_within_the_specifications_error() {
    let t = table();
    let mut wrong = 0;
    for (name, types, results) in t.ops.iter().filter(|o| INEXACT.contains(&o.0.as_str())) {
        for (&row, &w) in t.rows(types).iter().zip(results) {
            let o = ours(name, types, row);
            let good = if types.starts_with('d') {
                // Ours is IEEE's; WARP's may be one unit off for Rcp.
                let right = truth(name, f64::from_bits(row[0]), f64::from_bits(row[1])).to_bits();
                let same = |v| plain(name, Type::F64, v) == plain(name, Type::F64, right);
                [same(o), same(w) || name == "rcp" && right.abs_diff(w) == 1]
            } else {
                let (x, y) = (f64::from(arith::float(row[0])), f64::from(arith::float(row[1])));
                [o, w].map(|v| within(name, x, truth(name, x, y), arith::float(v)))
            };
            if good != [true; 2] {
                println!("{name} {types} {:x?}: ours {o:x} {}, WARP {w:x} {}", &row[..types.len() - 1], good[0], good[1]);
                wrong += 1;
            }
        }
    }
    assert_eq!(wrong, 0);
}
