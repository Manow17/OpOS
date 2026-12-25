//! Loads, stores, atomics and counters, lane by lane as the interpreter does
//! them, where lanes meet and where memory ends.

mod common;

use common::empty_call;
use core::ffi::c_void;
use opos_jit::compile;
use opos_shader::random::Random;
use opos_shader::run::{Call, Lanes, Program, SoftView, interpret};
use opos_shader::*;
use std::sync::Arc;

const WORDS: usize = 24; // of each kind of memory
const VIEW: SoftView = SoftView { base: 0, layer: 0, width: 4 * WORDS as u32, height: 0, depth: 0, format: 0, dimension: 1, samples: 0, first_mip: 0, mips: 0, swizzle: 0, first_layer: 0, layers: 0, stride: 0, write: 1, texture_mips: 0, counter: 0 };
const OPS: [AtomicOp; 10] = [AtomicOp::Add, AtomicOp::And, AtomicOp::Or, AtomicOp::Xor, AtomicOp::Min, AtomicOp::Max, AtomicOp::MinU, AtomicOp::MaxU, AtomicOp::Swap, AtomicOp::CompareSwap];

/// One thing done to memory, all that it gave as outputs.
fn one(r: &mut Random) -> Shader {
    let pixel = r.below(2) == 0;
    let mut b = Builder::new(if pixel { Stage::Pixel } else { Stage::Compute });
    b.scratch(4 * WORDS as u32);
    if !pixel {
        b.group([8, 1, 1], 4 * WORDS as u32);
    }
    let lane = if pixel { SysValue::PrimitiveId } else { SysValue::LocalX };
    // Numbers of each lane, or one for all; from memory, for want of inputs.
    let number = |b: &mut Builder, k: i32, same: bool| {
        if same {
            return b.one(Op::RootWord(8 + k as u32));
        }
        let (lane, by, first) = (b.one(Op::System(lane)), b.i32(4), b.i32(32 * k));
        let at = b.tri(Tri::Mad, lane, by, first);
        b.op(1, Op::Load { from: Place::Root(2), at })[0]
    };
    let same: [bool; 7] = core::array::from_fn(|_| r.below(3) == 0);
    let at = number(&mut b, 0, same[0]);
    let varies = r.below(3) == 0;
    let index = if varies || same[1] { number(&mut b, 1, !varies) } else { b.i32(0) };
    let view = Bound { table: 0, index, varies };
    let place = |n: u64| match n {
        0..3 => Place::View(view),
        3 => Place::Root(4),
        4 if !pixel => Place::Shared,
        4 => Place::Root(4),
        _ => Place::Scratch,
    };
    let values: [Value; 4] = core::array::from_fn(|k| number(&mut b, 2 + k as i32, same[2 + k]));
    let count = 1 + r.below(4) as u8;
    let give = |b: &mut Builder, k: u32, v: Value| {
        if pixel {
            b.output(k / 4, k % 4, None, v);
        } else {
            let (lane, by, first) = (b.one(Op::System(lane)), b.i32(4), b.i32(32 * k as i32));
            let at = b.tri(Tri::Mad, lane, by, first);
            b.op(0, Op::Store { to: Place::Root(6), at, values: [v; 4], count: 1 });
        }
    };
    match r.below(4) {
        0 => {
            let to = place(r.below(6));
            b.op(0, Op::Store { to, at, values, count });
            // Scratch is not looked at from outside.
            let v = b.op(count, Op::Load { from: to, at });
            (0..count).for_each(|k| give(&mut b, k.into(), v[usize::from(k)]));
        }
        1 => {
            let v = b.op(count, Op::Load { from: place(r.below(6)), at });
            (0..count).for_each(|k| give(&mut b, k.into(), v[usize::from(k)]));
        }
        2 => {
            let op = OPS[r.below(10) as usize];
            let on = place(r.below(5));
            let v = b.one(Op::Atomic { op, on, at, value: values[0], compare: (op == AtomicOp::CompareSwap).then_some(values[1]) });
            give(&mut b, 0, v);
        }
        _ => {
            let v = b.one(Op::Counter { view, add: r.below(2) == 0 });
            give(&mut b, 0, v);
        }
    }
    b.finish().unwrap()
}

/// What came of it: the lanes that count, and all memory. `far`: some offsets
/// are out of all bounds.
fn run(program: &dyn Program, seed: u64, pixel: bool, far: bool) -> [Vec<u32>; 4] {
    let mut r = Random(!seed);
    let mut memory: Vec<u32> = (0..4 * WORDS).map(|_| r.below(5) as u32).collect();
    let start = memory.as_mut_ptr().expose_provenance() as u64;
    let of = |k: usize| start + (4 * k * WORDS) as u64;
    // Bytes near each other, some not whole words, some far away.
    let mut numbers: Vec<u32> = (0..64).map(|_| r.below(5) as u32).collect();
    numbers[..8].fill_with(|| if far && r.below(8) == 0 { r.next() as u32 } else { r.below(4 * WORDS as u64 - if far { 0 } else { 16 }) as u32 });
    if r.below(4) == 0 {
        // One vector after another.
        (0..8).for_each(|i| numbers[i as usize] = 4 * i + 4);
    }
    let mut out = vec![0u32; 32];
    let address = |a: u64| [a as u32, (a >> 32) as u32];
    let (root_at, numbers_at, out_at) = (address(of(3)), address(numbers.as_ptr().expose_provenance() as u64), address(out.as_mut_ptr().expose_provenance() as u64));
    let mut root = vec![0, 0, numbers_at[0], numbers_at[1], root_at[0], root_at[1], out_at[0], out_at[1]];
    root.extend((0..8).map(|k| numbers[8 * k]));
    root.resize(opos_gputypes::ROOT_WORDS, 0);
    let mut lanes = 0xff;
    if r.below(2) == 0 {
        lanes = if pixel { 0xf } else { r.next() as u32 & 0xff };
    }

    let views: Vec<SoftView> = (0..5).map(|k| match k {
        0 => SoftView { base: of(0), counter: of(2), ..VIEW },
        1 => SoftView { base: of(1), width: 50, counter: of(2) + 4, ..VIEW },
        2 => SoftView { base: of(1), write: 0, counter: of(2) + 8, ..VIEW },
        3 => SoftView { base: of(1), dimension: 3, counter: of(2) + 12, ..VIEW },
        _ => SoftView { base: 0, width: 0, dimension: 0, ..VIEW },
    }).collect();
    let system = vec![core::array::from_fn::<u32, 8, _>(|i| i as u32); opos_shader::SYSTEM_VALUES];
    let (mut shared, mut scratch) = (vec![1u32; WORDS], (0..8 * WORDS as u32).collect::<Vec<_>>());
    let mut outputs: Vec<Lanes> = vec![[0; 8]; 4];
    let helpers = if pixel { r.next() as u32 & r.next() as u32 & lanes } else { 0 };
    let mut call = Call { live: lanes, helpers, outputs: outputs.as_mut_ptr(), system: system.as_ptr(), root: root.as_ptr(), views: views.as_ptr().cast(), shared: shared.as_mut_ptr().cast(), scratch: scratch.as_mut_ptr().cast(), ..empty_call() };
    // SAFETY: all the shader looks at is there.
    unsafe { program.run(&mut call) };
    for o in &mut outputs {
        (0..8).filter(|i| lanes & !helpers & 1 << i == 0).for_each(|i| o[i] = 0);
    }
    out.extend(outputs.concat());
    [memory, shared, scratch, out]
}

#[test]
fn lanes_come_one_after_the_other() {
    for seed in 0..if cfg!(debug_assertions) { 20_000 } else { 60_000 } {
        let form = one(&mut Random(seed));
        // An address has no end: whatever is behind it must be there.
        let address = form.blocks[0].iter().any(|i| matches!(&i.op, Op::Load { from: Place::Root(4), .. } | Op::Store { to: Place::Root(4), .. } | Op::Atomic { on: Place::Root(4), .. }));
        let pixel = form.stage == Stage::Pixel;
        let ours = run(&*compile(&form).unwrap(), seed, pixel, !address);
        let text = write(&form);
        assert_eq!(ours, run(&*interpret(&Arc::new(form)), seed, pixel, !address), "seed {seed}\n{text}");
    }
}

// ---------------------------------------------------- memory's last word ----

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
}

/// A page with nothing behind it (which stays until the test ends).
fn page() -> *mut u8 {
    // SAFETY: new memory; the second page is only reserved.
    unsafe {
        let two = VirtualAlloc(core::ptr::null_mut(), 8192, 0x2000, 1);
        VirtualAlloc(two, 4096, 0x1000, 4).cast()
    }
}

/// Loads, stores and atomics around a buffer's end, and lanes that do not run
/// with addresses nobody has.
#[test]
fn nothing_behind_the_end_is_touched() {
    let start = page();
    const BYTES: usize = 94; // the last word is cut off
    let base = start.wrapping_add(4096 - BYTES / 4 * 4);
    let view = SoftView { base: base.expose_provenance() as u64, width: BYTES as u32, ..VIEW };
    let last = view.base + (BYTES as u64 / 4 - 4) * 4;
    let root = [0, last as u32, (last >> 32) as u32, 0];
    for uniform in [false, true] {
        let mut b = Builder::new(Stage::Vertex);
        let zero = b.i32(0);
        let place = Place::View(Bound { table: 0, index: zero, varies: false });
        let x = b.input(0, 0, Interpolate::Flat);
        let varied = b.convert(Conv::Bits, Type::I32, x);
        let at = if uniform { b.one(Op::RootWord(3)) } else { varied };
        let v = b.op(4, Op::Load { from: place, at });
        (0..4).for_each(|k| b.output(0, k, None, v[k as usize]));
        let old = b.one(Op::Atomic { op: AtomicOp::Or, on: place, at, value: zero, compare: None });
        b.output(1, 0, None, old);
        b.op(0, Op::Store { to: place, at, values: v, count: 4 });
        // The lanes that run read the last four words; the others, nothing.
        let (y, k) = (b.input(0, 1, Interpolate::Flat), b.i32(0));
        let far = b.convert(Conv::Bits, Type::I32, y);
        let near = b.cmp(Cmp::Eq, far, k);
        let result = b.var(Type::I32);
        b.when(near, &mut |b| {
            let w = b.op(4, Op::Load { from: Place::Root(1), at: far });
            b.set(result, w[3]);
        }, None);
        let w = b.get(result);
        b.output(1, 1, None, w);
        let form = b.finish().unwrap();
        let (program, right) = (compile(&form).unwrap(), interpret(&Arc::new(form)));
        for offset in (0..200).chain([1 << 20, 0x7fff_ffff, 0x8000_0000, 0xffff_fff0, 0xffff_ffff]) {
            // SAFETY: the page.
            unsafe { (0..4096).for_each(|i| *start.add(i) = i as u8) };
            let inputs: [Lanes; 4] = [core::array::from_fn(|i| 4u32.wrapping_mul(i as u32).wrapping_add(offset)), core::array::from_fn(|i| if i & 1 == 0 { 0 } else { 0x4000_0000u32.wrapping_add(offset) }), [0; 8], [0; 8]];
            let root = [root[0], root[1], root[2], offset];
            let run = |program: &dyn Program| {
                let mut out = [[0; 8]; 8];
                let mut call = Call { live: 0xdf, inputs: inputs.as_ptr(), outputs: out.as_mut_ptr(), root: root.as_ptr(), views: core::ptr::from_ref(&view).cast(), ..empty_call() };
                // SAFETY: all the shader looks at is there, or it faults.
                unsafe { program.run(&mut call) };
                out.map(|o| core::array::from_fn::<_, 8, _>(|i| if 0xdf >> i & 1 == 1 { o[i] } else { 0 }))
            };
            let ours = run(&*program);
            // SAFETY: the page.
            assert!(unsafe { (0..4096).all(|i| *start.add(i) == i as u8) }, "a store gave other bytes at {offset}");
            assert_eq!(ours, run(&*right), "{offset}, uniform: {uniform}");
        }
    }
}

