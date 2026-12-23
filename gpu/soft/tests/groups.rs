//! Compute groups and their barriers, against plain Rust.

mod common;

use common::*;
use opos_gpu::List;
use opos_gputypes::*;
use opos_shader::{AtomicOp, Bin, Bound, Builder, Cmp, Op, Place, Shader, SysValue, Type, Value};
use std::sync::Arc;

/// Runs `shader` once with the address of `out` in root words 0 and 1.
fn dispatch(rig: &Rig, shader: Shader, out: &Buffer, groups: [u32; 3]) {
    let pipeline = rig.device.compute(&ComputeDesc { shader: shader.into() }).unwrap();
    rig.run(|list| {
        list.push(Command::Pipeline(pipeline));
        list.root(true, 0, &halves(out));
        list.push(Command::Dispatch { groups });
    });
}

fn load(b: &mut Builder, from: Place, at: Value) -> Value {
    b.one(Op::Load { from, at })
}

fn store(b: &mut Builder, to: Place, at: Value, value: Value) {
    b.op(0, Op::Store { to, at, values: [value; 4], count: 1 });
}

fn wait(b: &mut Builder) {
    b.op(0, Op::Barrier { group: true, memory: true });
}

/// The group's number in a dispatch of `groups`.
fn group(b: &mut Builder, groups: [u32; 3]) -> Value {
    let [x, y, z] = [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ].map(|s| b.one(Op::System(s)));
    let (wide, high) = (b.i32(groups[0] as i32), b.i32(groups[1] as i32));
    let zy = b.bin(Bin::Mul, z, high);
    let zy = b.bin(Bin::Add, zy, y);
    let zyx = b.bin(Bin::Mul, zy, wide);
    b.bin(Bin::Add, zyx, x)
}

/// Rounds in a loop: each thread reads its neighbour's word, all wait, each
/// writes its own, all wait. A thread that went on too early would show.
fn rounds(size: [u32; 3], groups: [u32; 3], rounds: u32) -> Shader {
    let threads = size.iter().product::<u32>();
    let mut b = compute(size, threads * 4);
    let me = thread(&mut b, size);
    let which = group(&mut b, groups);
    let (one, four, all) = (b.i32(1), b.i32(4), b.i32(threads as i32));
    let at = b.bin(Bin::Mul, me, four);
    let next = b.bin(Bin::Add, me, one);
    let next = b.bin(Bin::RemU, next, all);
    let next = b.bin(Bin::Mul, next, four);
    let start = b.bin(Bin::Xor, me, which);
    store(&mut b, Place::Shared, at, start);
    wait(&mut b);
    let turn = b.var(Type::I32);
    let last = b.i32(rounds as i32);
    let three = b.i32(3);
    b.repeat(&mut |b| {
        let theirs = load(b, Place::Shared, next);
        wait(b);
        let mixed = b.bin(Bin::Mul, theirs, three);
        let mixed = b.bin(Bin::Add, mixed, me);
        store(b, Place::Shared, at, mixed);
        wait(b);
        let n = b.get(turn);
        let n = b.bin(Bin::Add, n, one);
        b.set(turn, n);
        let over = b.cmp(Cmp::Eq, n, last);
        b.when(over, &mut |b| _ = b.op(0, Op::Break), None);
    });
    let mine = load(&mut b, Place::Shared, at);
    let first = b.bin(Bin::Mul, which, all);
    let out = b.bin(Bin::Add, first, me);
    let out = b.bin(Bin::Mul, out, four);
    store(&mut b, Place::Root(0), out, mine);
    b.finish().unwrap()
}

#[test]
fn rounds_of_barriers() {
    let rig = Rig::new();
    let mut r = Random(1);
    let fixed = [([1024, 1, 1], [1, 1, 1]), ([32, 32, 1], [5, 3, 2]), ([1, 1, 1], [3, 3, 3]), ([8, 1, 1], [2, 2, 1]), ([3, 1, 1], [1, 7, 1]), ([9, 1, 1], [40, 1, 1])];
    let random = (0..30).map(|_| {
        let size = [r.from(1, 10), r.from(1, 10), r.from(1, 10)];
        (size, [r.from(1, 4), r.from(1, 4), r.from(1, 4)])
    });
    for (size, groups) in fixed.into_iter().chain(random) {
        let (threads, count) = (size.iter().product::<u32>(), groups.iter().product::<u32>());
        let out = rig.words(&vec![0; (threads * count) as usize]);
        dispatch(&rig, rounds(size, groups, 5), &out, groups);
        let mut want = Vec::new();
        for g in 0..count {
            let mut shared: Vec<u32> = (0..threads).map(|t| t ^ g).collect();
            for _ in 0..5 {
                shared = (0..threads).map(|t| shared[((t + 1) % threads) as usize].wrapping_mul(3).wrapping_add(t)).collect();
            }
            want.extend(shared);
        }
        assert!(read_words(&out) == want, "groups of {size:?}, {groups:?} of them");
    }
}

/// A barrier under as many blocks as the form allows: the stacks are deep
/// enough, in debug builds too.
#[test]
fn a_barrier_deep_inside() {
    fn deeper(b: &mut Builder, on: Value, left: u32, at: Value, value: Value) {
        if left == 0 {
            store(b, Place::Shared, at, value);
            wait(b);
            let last = b.i32(4092);
            let other = b.bin(Bin::Xor, at, last);
            let theirs = load(b, Place::Shared, other);
            return store(b, Place::Root(0), at, theirs);
        }
        b.when(on, &mut |b| deeper(b, on, left - 1, at, value), None);
    }
    let rig = Rig::new();
    let out = rig.words(&[0; 1024]);
    let mut b = compute([1024, 1, 1], 4096);
    let me = thread(&mut b, [1024, 1, 1]);
    let four = b.i32(4);
    let at = b.bin(Bin::Mul, me, four);
    let on = b.bool(true);
    deeper(&mut b, on, 62, at, me);
    dispatch(&rig, b.finish().unwrap(), &out, [1; 3]);
    assert_eq!(read_words(&out), (0..1024).rev().collect::<Vec<u32>>());
}

/// Lanes that end before the others reach the barrier are not waited for.
#[test]
fn threads_that_end_early() {
    let rig = Rig::new();
    let out = rig.words(&[0; 100]);
    let mut b = compute([100, 1, 1], 4);
    let me = thread(&mut b, [100, 1, 1]);
    let (zero, one, four, half) = (b.i32(0), b.i32(1), b.i32(4), b.i32(48));
    let early = b.cmp(Cmp::LtU, me, half);
    b.when(early, &mut |b| _ = b.op(0, Op::Return), None);
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Shared, at: zero, value: one, compare: None });
    wait(&mut b);
    let sum = load(&mut b, Place::Shared, zero);
    let at = b.bin(Bin::Mul, me, four);
    store(&mut b, Place::Root(0), at, sum);
    dispatch(&rig, b.finish().unwrap(), &out, [1; 3]);
    assert_eq!(read_words(&out), (0..100).map(|i| if i < 48 { 0 } else { 52 }).collect::<Vec<u32>>());
}

/// Groups on several threads count in one word; a counter gives each thread a
/// number of its own.
#[test]
fn groups_count_together() {
    const THREADS: usize = 60 * 200;
    let rig = Rig::new();
    let (sum, seen, counter) = (rig.words(&[0]), rig.words(&vec![0; THREADS]), rig.words(&[0]));
    let views = rig.device.views(1).unwrap();
    views.set(0, &ViewDesc::Buffer { buffer: seen.clone(), stride: 4, format: Format::Unknown, write: true, counter: Some(counter.clone()) }).unwrap();
    let mut b = compute([5, 4, 3], 0);
    let (zero, one, four) = (b.i32(0), b.i32(1), b.i32(4));
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let view = Bound { table: 5, index: zero, varies: false };
    let ticket = b.one(Op::Counter { view, add: true });
    let at = b.bin(Bin::Mul, ticket, four);
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::View(view), at, value: one, compare: None });
    let pipeline = rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap();
    let results = rig.words(&[0; 22]);
    let query = |list: &mut List, begin| {
        let (kind, to) = (QueryKind::Statistics, results.clone());
        list.push(if begin { Command::QueryBegin { kind, to } } else { Command::QueryEnd { kind, to } });
    };
    rig.run(|list| {
        list.push(Command::Heaps { views: views.address(), samplers: 0 });
        list.push(Command::Pipeline(pipeline));
        list.root(true, 0, &halves(&sum));
        query(list, true);
        list.push(Command::Dispatch { groups: [10, 5, 4] });
        query(list, false);
    });
    assert_eq!(read_words(&sum), [THREADS as u32]);
    assert_eq!(read_words(&counter), [THREADS as u32]);
    assert!(read_words(&seen).iter().all(|&n| n == 1));
    let mut want = [0; 11];
    want[10] = THREADS as u64;
    assert_eq!(read_longs(&results), want);
}

/// Memory of each thread's own starts as zeros in every group, and shared
/// memory too.
#[test]
fn memory_starts_empty() {
    let rig = Rig::new();
    let out = rig.words(&[0]);
    let mut b = compute([20, 1, 1], 16);
    b.scratch(12);
    let me = thread(&mut b, [20, 1, 1]);
    let (zero, eight, dirt) = (b.i32(0), b.i32(8), b.i32(77));
    for from in [Place::Scratch, Place::Shared] {
        let old = load(&mut b, from, eight);
        b.op(1, Op::Atomic { op: AtomicOp::Or, on: Place::Root(0), at: zero, value: old, compare: None });
    }
    wait(&mut b);
    let mine = b.bin(Bin::Add, me, dirt);
    store(&mut b, Place::Scratch, eight, mine);
    wait(&mut b);
    // Nobody else's.
    let back = load(&mut b, Place::Scratch, eight);
    let wrong = b.bin(Bin::Xor, back, mine);
    b.op(1, Op::Atomic { op: AtomicOp::Or, on: Place::Root(0), at: zero, value: wrong, compare: None });
    store(&mut b, Place::Shared, eight, dirt);
    dispatch(&rig, b.finish().unwrap(), &out, [50, 2, 1]);
    assert_eq!(read_words(&out), [0]);
}

#[test]
fn indirect_dispatches() {
    let rig = Rig::new();
    let sum = rig.words(&[0]);
    let mut b = compute([4, 1, 1], 0);
    let zero = b.i32(0);
    let add = b.one(Op::RootWord(9));
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: add, compare: None });
    let pipeline = rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap();
    // The word to add, then the groups; the third is too large, the fourth empty.
    let args = rig.words(&[1, 2, 3, 4, 100, 1, 1, 1, 3, 65536, 1, 1, 1 << 20, 5, 0, 5]);
    let layout: Arc<[IndirectArg]> = [IndirectArg::Root { compute: true, first: 9, count: 1 }, IndirectArg::Dispatch].into();
    let zeros = rig.words(&[0; 2]);
    rig.run(|list| {
        list.push(Command::Pipeline(pipeline));
        list.root(true, 0, &halves(&sum));
        let command = Command::Indirect { layout, args, stride: 16, most: 4, counter: None };
        list.push(command.clone());
        // Predicates leave out dispatches of both kinds.
        list.push(Command::Predicate { from: Some(zeros), equal_zero: true });
        list.root(true, 9, &[1]);
        list.push(Command::Dispatch { groups: [1; 3] });
        list.push(command);
    });
    assert_eq!(read_words(&sum), [4 * 24 + 4 * 100]);
}

/// Every format that can be written, written by a shader: what a clear with
/// the same colour leaves.
#[test]
fn every_format_written() {
    let rig = Rig::new();
    let mut formats = 0;
    for format in every_format() {
        let Ok(written) = rig.device.texture(&flat(format, 10, 6, usage::STORAGE | usage::TARGET)) else { continue };
        formats += 1;
        let cleared = rig.texture(written.desc);
        let views = rig.device.views(1).unwrap();
        views.set(0, &ViewDesc::Texture { texture: written.clone(), format, dimension: Dimension::D2, mip: 0, mips: 1, layer: 0, layers: 1, plane: 0, swizzle: [0, 1, 2, 3], write: true }).unwrap();
        let mut b = compute([5, 3, 1], 0);
        let at = [(SysValue::GroupX, SysValue::LocalX, 5), (SysValue::GroupY, SysValue::LocalY, 3)].map(|(g, l, size)| {
            let (g, l, size) = (b.one(Op::System(g)), b.one(Op::System(l)), b.i32(size));
            let g = b.bin(Bin::Mul, g, size);
            b.bin(Bin::Add, g, l)
        });
        let whole = opos_texture::kind(format) != opos_texture::Kind::Float;
        let color = [3.0, 2.0, 1.0, 1.0].map(|c| if whole { c } else { c / 4.0 });
        let values = color.map(|c| if whole { b.i32(c as i32) } else { b.f32(c) });
        let zero = b.i32(0);
        b.op(0, Op::Write { view: Bound { table: 0, index: zero, varies: false }, at: [at[0], at[1], zero, zero], values });
        let pipeline = rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap();
        rig.run(|list| {
            list.push(Command::Heaps { views: views.address(), samplers: 0 });
            list.push(Command::Pipeline(pipeline));
            list.push(Command::Dispatch { groups: [2, 2, 1] });
            list.push(Command::ClearColor { target: attach(&cleared), color, areas: vec![] });
        });
        for (x, y) in (0..6).flat_map(|y| (0..10).map(move |x| (x, y))) {
            assert_eq!(texel(&written, x, y), texel(&cleared, x, y), "{format:?} at {x}, {y}");
        }
    }
    assert!(formats >= 35, "only {formats} formats can be written");
}
