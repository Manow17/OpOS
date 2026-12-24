//! Folding, where it is dense: a few operations on each other, on edges and on
//! constants that are edges, of every type.

mod common;

use common::run;
use opos_shader::random::{Random, World};
use opos_shader::*;
use opos_shader_passes::optimize;
use std::sync::atomic::{AtomicU64, Ordering};

const UN: &[Un] = &[Un::Neg, Un::Abs, Un::Not, Un::Sqrt, Un::Rsqrt, Un::Rcp, Un::Exp2, Un::Log2, Un::Sin, Un::Cos, Un::Fract, Un::Floor, Un::Ceil, Un::Trunc, Un::RoundEven, Un::Saturate, Un::CountBits, Un::FirstLow, Un::FirstHigh, Un::FirstHighSigned, Un::ReverseBits];
const BIN: &[Bin] = &[Bin::Add, Bin::Sub, Bin::Mul, Bin::MulLegacy, Bin::MulHigh, Bin::MulHighU, Bin::Div, Bin::DivU, Bin::RemU, Bin::Rem, Bin::Min, Bin::Max, Bin::MinU, Bin::MaxU, Bin::And, Bin::Or, Bin::Xor, Bin::Shl, Bin::Shr, Bin::ShrU];
const TRI: &[Tri] = &[Tri::Mad, Tri::Fma, Tri::Bits, Tri::BitsU];
const CMP: &[Cmp] = &[Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::LtU, Cmp::LeU];
const CONV: &[Conv] = &[Conv::Bits, Conv::FloatToInt, Conv::FloatToUint, Conv::IntToFloat, Conv::UintToFloat, Conv::Widen, Conv::WidenU, Conv::Narrow, Conv::HalfToFloat, Conv::FloatToHalf, Conv::BoolToInt];
const TYPES: &[Type] = &[Type::F32, Type::F32, Type::I32, Type::I32, Type::Bool, Type::I64, Type::F64];

fn pick<T: Copy>(r: &mut Random, list: &[T]) -> T {
    list[r.below(list.len() as u64) as usize]
}

/// A constant that rules look for, or any.
fn constant(r: &mut Random, t: Type) -> u64 {
    let word = |r: &mut Random| u64::from(if r.below(3) == 0 { 1 << r.below(32) } else { r.int() });
    let float = |r: &mut Random| if r.below(2) == 0 { pick(r, &[0.0, -0.0, 1.0, -1.0, 2.0, 0.25, -8.0, 0.5, 3.0]) } else { r.float() };
    match t {
        Type::Bool => r.below(2),
        Type::I32 => word(r),
        Type::F32 => float(r).to_bits().into(),
        Type::I64 => if r.below(2) == 0 { word(r) as i32 as i64 as u64 } else { 1 << r.below(64) },
        Type::F64 => f64::from(float(r)).to_bits(),
    }
}

struct Writer {
    b: Builder,
    r: Random,
    pool: Vec<(Value, Type)>,
}

impl Writer {
    /// One of what is there, the later the likelier, or a constant.
    fn any(&mut self, t: Type) -> Value {
        let of: Vec<Value> = self.pool.iter().filter(|p| p.1 == t).map(|p| p.0).collect();
        if of.is_empty() || self.r.below(5) < 2 {
            let bits = constant(&mut self.r, t);
            return self.b.one(Op::Const(t, bits));
        }
        let back = self.r.below(of.len() as u64).min(self.r.below(of.len() as u64));
        of[of.len() - 1 - back as usize]
    }

    /// Any operation that the checker allows.
    fn step(&mut self) {
        loop {
            let t = pick(&mut self.r, TYPES);
            let [x, y, z] = [0; 3].map(|_| self.any(t));
            let on = self.any(Type::Bool);
            let (to, op) = match self.r.below(12) {
                0..2 => (t, Op::Unary(pick(&mut self.r, UN), x)),
                2..7 => (t, Op::Binary(pick(&mut self.r, BIN), x, y)),
                7 => (t, Op::Ternary(pick(&mut self.r, TRI), x, y, z)),
                8..10 => (Type::Bool, Op::Compare(pick(&mut self.r, CMP), x, y)),
                10 => (t, Op::Select(on, x, y)),
                _ => {
                    let to = pick(&mut self.r, TYPES);
                    (to, Op::Convert(pick(&mut self.r, CONV), to, x))
                }
            };
            // The bits of a NaN are nobody's promise.
            let looks = matches!(op, Op::Convert(Conv::Bits, ..)) && matches!(t, Type::F32 | Type::F64);
            if !looks && allowed(&op, t) {
                let v = self.b.one(op);
                self.pool.push((v, to));
                return;
            }
        }
    }

    /// Two words that tell a value's bits, a NaN's as one.
    fn tell(&mut self, v: Value, t: Type) -> [Value; 2] {
        let b = &mut self.b;
        let v = if matches!(t, Type::F32 | Type::F64) {
            let zero = b.one(Op::Const(t, 0x7700));
            let number = b.cmp(Cmp::Eq, v, v);
            b.select(number, v, zero)
        } else {
            v
        };
        let v = match t {
            Type::Bool => b.convert(Conv::BoolToInt, Type::I32, v),
            Type::F64 => b.convert(Conv::Bits, Type::I64, v),
            _ => v,
        };
        if !matches!(t, Type::I64 | Type::F64) {
            return [v; 2];
        }
        let by = b.one(Op::Const(Type::I64, 32));
        let high = b.bin(Bin::ShrU, v, by);
        [v, high].map(|v| b.convert(Conv::Narrow, Type::I32, v))
    }
}

/// Asks the checker, with a shader of this one operation.
fn allowed(op: &Op, t: Type) -> bool {
    let mut s = Shader { values: vec![t, t, t, Type::Bool], ..Builder::new(Stage::Vertex).finish().unwrap() };
    let mut op = op.clone();
    let select = matches!(op, Op::Select(..));
    let mut k = 0;
    uses_mut(&mut op, &mut |v| {
        *v = Value(if select { [3, 0, 1][k] } else { k as u32 });
        k += 1;
    });
    s.blocks = vec![Vec::new()];
    check::gives(&s, &op).is_ok()
}

fn shader(seed: u64) -> Shader {
    let mut w = Writer { b: Builder::new(Stage::Vertex), r: Random(seed), pool: Vec::new() };
    for component in 0..2 {
        let v = w.b.input(0, component, Interpolate::Flat);
        w.pool.push((v, Type::F32));
    }
    for n in 0..2 {
        let v = w.b.one(Op::System([SysValue::VertexId, SysValue::InstanceId][n]));
        w.pool.push((v, Type::I32));
        let long = w.b.convert([Conv::Widen, Conv::WidenU][n], Type::I64, v);
        let up = w.b.one(Op::Const(Type::I64, 29));
        let long = if n == 0 { w.b.bin(Bin::Shl, long, up) } else { long };
        w.pool.push((long, Type::I64));
    }
    let f = w.pool[0].0;
    let double = w.b.convert(Conv::Widen, Type::F64, f);
    w.pool.push((double, Type::F64));
    let y = w.pool[1].0;
    let less = w.b.cmp(Cmp::Lt, f, y);
    w.pool.push((less, Type::Bool));
    let steps = 1 + w.r.below(4);
    for _ in 0..steps {
        w.step();
    }
    for (k, (v, t)) in w.pool.clone().into_iter().rev().take(2).enumerate() {
        let words = w.tell(v, t);
        for (c, v) in words.into_iter().enumerate() {
            w.b.output(0, (2 * k + c) as u32, None, v);
        }
    }
    w.b.finish().unwrap()
}

/// `OPOS_SHADERS` of them, each in some worlds of edges.
#[test]
fn a_few_operations() {
    let from = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (count, threads) = (from("OPOS_SHADERS", 100_000), from("OPOS_THREADS", 8));
    let next = AtomicU64::new(from("OPOS_FIRST", 0));
    let end = next.load(Ordering::Relaxed) + count;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= end {
                    break;
                }
                let s = shader(seed);
                let mut after = s.clone();
                optimize(&mut after);
                for k in 0..4 {
                    let mut w = World::new(seed ^ k << 40, &s);
                    w.live = 0xff;
                    let mut r = Random(seed ^ k << 41);
                    w.system[SysValue::VertexId as usize] = [0; 8].map(|_| constant(&mut r, Type::I32) as u32);
                    w.inputs[0] = [0; 8].map(|_| constant(&mut r, Type::F32) as u32);
                    if r.below(2) == 0 {
                        w.inputs[1] = w.inputs[0];
                    }
                    let (right, ours) = (run(&mut w, &s), run(&mut w, &after));
                    if right != ours {
                        next.store(end, Ordering::Relaxed);
                        panic!("seed {seed}\n{}after:\n{}{:x?}\nnot {:x?}\nof {:x?}, {:x?}", write(&s), write(&after), ours.outputs, right.outputs, &w.inputs[..2], &w.system[..2]);
                    }
                }
            });
        }
    });
}

/// Sets how this thread rounds; how it did before.
fn round(new: u32) -> u32 {
    let mut old = 0u32;
    // SAFETY: only reads and sets the control word, all exceptions masked.
    unsafe { std::arch::asm!("stmxcsr [{}]", "ldmxcsr [{}]", in(reg) &mut old, in(reg) &new) };
    old
}

/// Programs that make pipelines may flush denormals and round as they like.
#[test]
fn the_callers_rounding_does_not_matter() {
    let form = read("shader compute group 1 1 1 shared 16\n0 {
        v0 f32 = const 0x000116c2 v1 f64 = convert widen v0 v2 f64 = const 0x4c00000000000000 v3 f64 = mul v1 v2 v7 f32 = convert narrow v3
        v4 f64 = const 0x3ff0000000000000 v5 f64 = const 0x3c00000000000000 v6 f64 = add v4 v5
        v10 i64 = convert bits v6 v8 i32 = convert narrow v10 v9 i32 = const 0
        store shared v9 2 v7 v8 v7 v7
    }").unwrap();
    let mut right = form.clone();
    optimize(&mut right);
    // Flushed, and rounded up.
    let old = round(0xDFC0);
    let mut ours = form;
    optimize(&mut ours);
    round(old);
    assert_eq!(write(&ours), write(&right));
    assert!(!write(&right).contains("widen"), "it was not folded: {}", write(&right));
}
