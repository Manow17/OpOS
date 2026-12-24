//! Compute shaders. What they write is drawn by `p_words` or `p_show`.

use crate::code::Code;
use opos_shader::SysValue::*;
use opos_shader::*;

pub const ALL: &[(&str, Stage, fn(&mut Code))] = &[
    ("c_fill", Stage::Compute, fill),
    ("c_fill_i", Stage::Compute, fill_i),
    ("c_fill_volume", Stage::Compute, fill_volume),
    ("c_fill_line", Stage::Compute, fill_line),
    ("c_texels", Stage::Compute, texels),
    ("c_numbers", Stage::Compute, numbers),
    ("c_mirror", Stage::Compute, mirror),
    ("c_atomics", Stage::Compute, |c| atomics(c, false)),
    ("c_atomics_shared", Stage::Compute, |c| atomics(c, true)),
    ("c_atomics_texel", Stage::Compute, atomics_texel),
    ("c_push", Stage::Compute, push),
    ("c_pop", Stage::Compute, pop),
    ("c_structures", Stage::Compute, structures),
    ("c_addresses", Stage::Compute, addresses),
    ("c_draws", Stage::Compute, draws),
    ("c_edges", Stage::Compute, edges),
    ("c_sample", Stage::Compute, sample),
];

/// Where a thread stands among all of the dispatch.
fn thread(c: &mut Code, size: [u32; 3]) -> [Value; 3] {
    c.0.group(size, 0);
    let all = [(GroupX, LocalX), (GroupY, LocalY), (GroupZ, LocalZ)];
    core::array::from_fn(|k| {
        let (g, l) = (c.sys(all[k].0), c.sys(all[k].1));
        let n = c.i(size[k] as i32);
        let g = c.mul(g, n);
        c.add(g, l)
    })
}

/// (x / 16, y / 16, 1 - x / 16, 1) between the root words 4 and 5; a layer
/// for each z.
fn fill(c: &mut Code) {
    let [x, y, z] = thread(c, [8, 8, 1]);
    let (fx, fy) = (c.to_f(x), c.to_f(y));
    let (r, g, b, one) = (c.line(fx, 0.0625, 0.0), c.line(fy, 0.0625, 0.0), c.line(fx, -0.0625, 1.0), c.f(1.0));
    let (low, high) = (c.real(4), c.real(5));
    let by = c.sub(high, low);
    let v = [r, g, b, one].map(|v| {
        let v = c.mul(v, by);
        c.add(v, low)
    });
    let (view, zero) = (c.view(0), c.i(0));
    c.write(view, &[x, y, zero, z], v);
}

/// Whole numbers, as `p_ramp_i` makes them.
fn fill_i(c: &mut Code) {
    let [x, y, z] = thread(c, [8, 8, 1]);
    let (first, step, zero) = (c.word(6), c.word(7), c.i(0));
    let (a, sum) = (c.mul(x, step), c.add(x, y));
    let r = c.add(a, first);
    let g = c.mul(y, step);
    let g = c.add(g, first);
    let b = c.mul(sum, step);
    let b = c.sub(first, b);
    let a = c.0.bin(Bin::Xor, x, y);
    let view = c.view(0);
    c.write(view, &[x, y, zero, z], [r, g, b, a]);
}

fn eighths(c: &mut Code, v: [Value; 3]) -> [Value; 4] {
    let [r, g, b] = v.map(|v| {
        let v = c.to_f(v);
        c.scaled(v, 0.125)
    });
    [r, g, b, c.f(1.0)]
}

fn fill_volume(c: &mut Code) {
    let at = thread(c, [4, 4, 4]);
    let v = eighths(c, at);
    let view = c.view(0);
    c.write(view, &at, v);
}

/// A line of layer z for each y.
fn fill_line(c: &mut Code) {
    let [x, y, z] = thread(c, [8, 1, 1]);
    let (v, view, zero) = (eighths(c, [x, y, z]), c.view(0), c.i(0));
    c.write(view, &[x, zero, zero, y], v);
}

/// A typed buffer, element by element.
fn texels(c: &mut Code) {
    let [x, ..] = thread(c, [16, 1, 1]);
    let f = c.to_f(x);
    let (low, r) = (c.and(x, 15), c.line(f, 1.0 / 256.0, 0.0));
    let low = c.to_f(low);
    let (g, b, one) = (c.scaled(low, 0.0625), c.line(f, -1.0 / 256.0, 1.0), c.f(1.0));
    let view = c.view(0);
    c.write(view, &[x], [r, g, b, one]);
}

/// Group and local numbers in every direction: a square of 8 x 4 threads for
/// each z.
fn numbers(c: &mut Code) {
    let [x, y, z] = thread(c, [4, 2, 2]);
    let four = c.i(4);
    let down = c.mul(z, four);
    let row = c.add(y, down);
    let (gx, gy, gz) = (c.sys(GroupX), c.sys(GroupY), c.sys(GroupZ));
    let (lx, ly, lz) = (c.sys(LocalX), c.sys(LocalY), c.sys(LocalZ));
    let (r, g) = (c.bits(lx, 0, 2), c.bits(ly, 0, 1));
    let (b, all) = (c.bits(lz, 0, 1), [gx, gy, gz].map(|v| c.bits(v, 0, 1)));
    let half = |c: &mut Code, a, b| {
        let sum = c.add(a, b);
        c.scaled(sum, 0.5)
    };
    let v = [half(c, r, all[0]), half(c, g, all[1]), half(c, b, all[2]), c.f(1.0)];
    let (view, zero) = (c.view(0), c.i(0));
    c.write(view, &[x, row, zero, zero], v);
}

/// Each thread leaves a number for the group; behind the barrier each takes
/// that of the thread opposite.
fn mirror(c: &mut Code) {
    let [x, y, _] = thread(c, [8, 8, 1]);
    c.0.group([8, 8, 1], 256);
    let (lx, ly, eight, four) = (c.sys(LocalX), c.sys(LocalY), c.i(8), c.i(4));
    let n = c.mul(ly, eight);
    let n = c.add(n, lx);
    let at = c.mul(n, four);
    let square = c.mul(n, n);
    let (gx, gy) = (c.sys(GroupX), c.sys(GroupY));
    let group = c.mul(gy, four);
    let group = c.add(group, gx);
    let number = c.add(square, group);
    c.store(Place::Shared, at, number);
    c.barrier();
    let last = c.i(252);
    let other = c.sub(last, at);
    let v = c.load(Type::I32, Place::Shared, other);
    let v = [c.bits(v, 0, 4), c.bits(v, 4, 4), c.bits(v, 8, 4), c.f(1.0)];
    let (view, zero) = (c.view(0), c.i(0));
    c.write(view, &[x, y, zero, zero], v);
}

const ATOMICS: [AtomicOp; 10] =
    [AtomicOp::Add, AtomicOp::And, AtomicOp::Or, AtomicOp::Xor, AtomicOp::Min, AtomicOp::Max, AtomicOp::MinU, AtomicOp::MaxU, AtomicOp::Swap, AtomicOp::CompareSwap];

/// What a thread gives operation `k`, so that the order does not matter.
fn operand(c: &mut Code, k: usize, id: Value) -> (Value, Option<Value>) {
    let k = ATOMICS[k];
    let odd = c.i(0x01010101);
    let n = c.mul(id, odd);
    match k {
        AtomicOp::And => (c.0.un(Un::Not, n), None),
        AtomicOp::Min | AtomicOp::Max => {
            let half = c.i(32);
            (c.sub(id, half), None)
        }
        AtomicOp::Swap => (c.i(0x00C0FFEE), None),
        AtomicOp::CompareSwap => (c.i(0x12345678), Some(c.i(0))),
        _ => (n, None),
    }
}

/// Each of 64 threads works on the same ten words of view 0, and on ten
/// behind the address in the root words 8 and 9; or on shared ones, which
/// one thread then stores. All start with zeros, but the second and the
/// seventh with ones.
fn atomics(c: &mut Code, shared: bool) {
    c.0.group([8, 8, 1], if shared { 40 } else { 0 });
    let (lx, ly) = (c.sys(LocalX), c.sys(LocalY));
    let eight = c.i(8);
    let id = c.mul(ly, eight);
    let id = c.add(id, lx);
    let view = c.view(0);
    if shared {
        // What shared memory starts with is nobody's promise.
        let (ten, four, all) = (c.i(10), c.i(4), c.i(-1));
        let (inside, at) = (c.0.cmp(Cmp::LtU, id, ten), c.mul(id, four));
        let (and, least, none) = (c.is(id, 1), c.is(id, 6), c.i(0));
        let full = c.0.bin(Bin::Or, and, least);
        let start = c.0.select(full, all, none);
        c.when(inside, &mut |c| c.store(Place::Shared, at, start), None);
        c.barrier();
    }
    for (k, &op) in ATOMICS.iter().enumerate() {
        let (value, compare) = operand(c, k, id);
        let at = c.i(4 * k as i32);
        let places: &[Place] = if shared { &[Place::Shared] } else { &[Place::View(view), Place::Root(8)] };
        for &on in places {
            c.0.op(1, Op::Atomic { op, on, at, value, compare });
        }
    }
    if !shared {
        return;
    }
    c.barrier();
    let first = c.is(id, 0);
    c.when(
        first,
        &mut |c| {
            for k in 0..10 {
                let at = c.i(4 * k);
                let v = c.load(Type::I32, Place::Shared, at);
                c.store(Place::View(view), at, v);
            }
        },
        None,
    );
}

/// The same on ten texels of view 0.
fn atomics_texel(c: &mut Code) {
    c.0.group([64, 1, 1], 0);
    let (id, view, y) = (c.sys(LocalX), c.view(0), c.word(4));
    for (k, &op) in ATOMICS.iter().enumerate() {
        let (value, compare) = operand(c, k, id);
        let x = c.i(k as i32);
        let at = c.at(&[x, y], true);
        c.0.op(1, Op::AtomicTexel { op, view, at, value, compare });
    }
}

/// Every thread takes a place of its own, whichever, and leaves the same.
fn push(c: &mut Code) {
    c.0.group([8, 1, 1], 0);
    let view = c.view(0);
    let n = c.0.one(Op::Counter { view, add: true });
    let four = c.i(4);
    let at = c.mul(n, four);
    let v = c.word(4);
    c.store(Place::View(view), at, v);
}

/// Every thread gives one back, from the last on.
fn pop(c: &mut Code) {
    c.0.group([8, 1, 1], 0);
    let view = c.view(0);
    let n = c.0.one(Op::Counter { view, add: false });
    let four = c.i(4);
    let at = c.mul(n, four);
    let v = c.word(4);
    c.store(Place::View(view), at, v);
}

/// Structures of six words from view 0, turned round in the lane's scratch,
/// into the raw view 1.
fn structures(c: &mut Code) {
    c.0.scratch(24);
    let [x, ..] = thread(c, [8, 1, 1]);
    let (stride, from, to) = (c.i(24), c.view(0), c.view(1));
    let base = c.mul(x, stride);
    let sixteen = c.i(16);
    let rest = c.add(base, sixteen);
    let a = c.0.op(4, Op::Load { from: Place::View(from), at: base });
    let b = c.0.op(2, Op::Load { from: Place::View(from), at: rest });
    for (k, v) in [a[0], a[1], a[2], a[3], b[0], b[1]].into_iter().enumerate() {
        let at = c.i(20 - 4 * k as i32);
        c.store(Place::Scratch, at, v);
    }
    let zero = c.i(0);
    let a = c.0.op(4, Op::Load { from: Place::Scratch, at: zero });
    c.0.op(0, Op::Store { to: Place::View(to), at: base, values: a, count: 4 });
    let b = c.0.op(2, Op::Load { from: Place::Scratch, at: sixteen });
    c.0.op(0, Op::Store { to: Place::View(to), at: rest, values: b, count: 2 });
}

/// Words behind the address in the root words 8 and 9, each with its number
/// added, to the one in 10 and 11.
fn addresses(c: &mut Code) {
    c.0.group([64, 1, 1], 0);
    let (x, four) = (c.sys(LocalX), c.i(4));
    let at = c.mul(x, four);
    let v = c.load(Type::I32, Place::Root(8), at);
    let v = c.add(v, x);
    c.store(Place::Root(10), at, v);
    // Nobody waits: what is written is only seen in order.
    c.0.op(0, Op::Barrier { group: false, memory: true });
}

/// Writes the numbers of `root[4]` draws, and how many, for an indirect
/// command: a strip of four vertices, one instance, whose number is its own.
fn draws(c: &mut Code) {
    c.0.group([16, 1, 1], 0);
    let (x, count, view) = (c.sys(LocalX), c.word(4), c.view(0));
    let on = c.0.cmp(Cmp::LtU, x, count);
    c.when(
        on,
        &mut |c| {
            let (stride, four, one, zero) = (c.i(16), c.i(4), c.i(1), c.i(0));
            let at = c.mul(x, stride);
            c.0.op(0, Op::Store { to: Place::View(view), at, values: [four, one, zero, x], count: 4 });
        },
        None,
    );
    let first = c.is(x, 0);
    c.when(
        first,
        &mut |c| {
            let at = c.i(256);
            c.store(Place::View(view), at, count);
        },
        None,
    );
}

/// Outside its view a load gives 0 and a store does nothing. View 0 is 64
/// words of a buffer, view 1 all of the one written.
fn edges(c: &mut Code) {
    c.0.group([64, 1, 1], 0);
    let (x, four) = (c.sys(LocalX), c.i(4));
    let (from, to, at) = (c.view(0), c.view(1), c.mul(x, four));
    // Half of these lie outside.
    let far = c.i(128);
    let beyond = c.add(at, far);
    let v = c.load(Type::I32, Place::View(from), beyond);
    let one = c.i(0x00010101);
    let v = c.add(v, one);
    c.store(Place::View(to), at, v);
    // And all of these.
    let far = c.i(256);
    let beyond = c.add(at, far);
    c.store(Place::View(from), beyond, one);
}

/// View 0 through a sampler, half as large, into view 1.
fn sample(c: &mut Code) {
    let [x, y, _] = thread(c, [8, 8, 1]);
    let (fx, fy) = (c.to_f(x), c.to_f(y));
    let (u, v) = (c.line(fx, 1.0 / 32.0, 1.0 / 64.0), c.line(fy, 1.0 / 32.0, 1.0 / 64.0));
    let (from, to, lod) = (c.view(0), c.view(1), c.real(4));
    let v = c.sample(from, &[u, v], Lod::Exact(lod));
    let zero = c.i(0);
    c.write(to, &[x, y, zero, zero], v);
}
