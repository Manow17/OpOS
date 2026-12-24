//! Pixel shaders of geometry, states and targets.

use crate::code::Code;
use opos_shader::Interpolate::{Centroid, Flat, Linear, LinearCentroid, LinearSample, Sample, Smooth};
use opos_shader::SysValue::*;
use opos_shader::*;

pub const ALL: &[(&str, Stage, fn(&mut Code))] = &[
    ("p_color", Stage::Pixel, |c| {
        let v = c.input4(1, Smooth);
        c.color(v);
    }),
    ("p_flat", Stage::Pixel, |c| {
        let v = c.input4(1, Flat);
        c.color(v);
    }),
    // The root words 4 to 7.
    ("p_const", Stage::Pixel, |c| {
        let v = c.reals(4);
        c.color(v);
    }),
    ("p_const_i", Stage::Pixel, |c| {
        let v = core::array::from_fn(|k| c.word(4 + k as u32));
        c.color(v);
    }),
    ("p_ramp", Stage::Pixel, ramp),
    ("p_ramp_i", Stage::Pixel, ramp_i),
    ("p_face", Stage::Pixel, face),
    ("p_primitive", Stage::Pixel, primitive),
    ("p_ways", Stage::Pixel, ways),
    ("p_position", Stage::Pixel, position),
    ("p_layer", Stage::Pixel, |c| told(c, Sys::Layer)),
    ("p_viewport", Stage::Pixel, |c| told(c, Sys::ViewportIndex)),
    ("p_depth", Stage::Pixel, depth),
    ("p_discard", Stage::Pixel, discard),
    ("p_count", Stage::Pixel, |c| count(c, false)),
    ("p_count_early", Stage::Pixel, |c| count(c, true)),
    ("p_two", Stage::Pixel, two),
    ("p_eight", Stage::Pixel, eight),
    ("p_each_sample", Stage::Pixel, each_sample),
    ("p_covered", Stage::Pixel, covered),
    ("p_covers", Stage::Pixel, covers),
    ("p_fades", Stage::Pixel, fades),
    ("p_slopes", Stage::Pixel, slopes),
    ("p_alive", Stage::Pixel, alive),
    ("p_flow", Stage::Pixel, flow),
    ("p_mandelbrot", Stage::Pixel, mandelbrot),
];

/// (u, v, 1 - u, u * v) between the root words 4 (at 0) and 5 (at 1).
fn ramp(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (one, low, high) = (c.f(1.0), c.real(4), c.real(5));
    let (back, both) = (c.sub(one, u), c.mul(u, v));
    let by = c.sub(high, low);
    let color = [u, v, back, both].map(|x| {
        let x = c.mul(x, by);
        c.add(x, low)
    });
    c.color(color);
}

/// Whole numbers that differ from pixel to pixel, from the root word 6 on.
fn ramp_i(c: &mut Code) {
    let [x, y] = c.pixel();
    let (first, step) = (c.word(6), c.word(7));
    let (a, sum) = (c.mul(x, step), c.add(x, y));
    let r = c.add(a, first);
    let g = c.mul(y, step);
    let g = c.add(g, first);
    let b = c.mul(sum, step);
    let b = c.sub(first, b);
    let a = c.0.bin(Bin::Xor, x, y);
    c.color([r, g, b, a]);
}

/// The front is lit, the back is dark.
fn face(c: &mut Code) {
    let v = c.input4(1, Smooth);
    let front = c.sys(FrontFace);
    let (one, quarter) = (c.f(1.0), c.f(0.25));
    let light = c.0.select(front, one, quarter);
    let [r, g, b] = [v[0], v[1], v[2]].map(|x| c.mul(x, light));
    c.color([r, g, b, one]);
}

fn primitive(c: &mut Code) {
    let id = c.sys(PrimitiveId);
    // Never black.
    let one = c.i(1);
    let id = c.add(id, one);
    let v = [c.bits(id, 0, 1), c.bits(id, 1, 2), c.bits(id, 3, 2), c.f(1.0)];
    c.color(v);
}

/// The slot the root word 4 names, 1 to 7: one for each way.
fn ways(c: &mut Code) {
    let all = [Flat, Smooth, Linear, Centroid, LinearCentroid, Sample, LinearSample];
    let read: [[Value; 2]; 7] = core::array::from_fn(|k| c.input2(k as u32 + 1, all[k]));
    let which = c.word(4);
    let (u, v) = (c.pick(which, &read.map(|r| r[0])), c.pick(which, &read.map(|r| r[1])));
    let (blue, one) = (c.f(0.25), c.f(1.0));
    c.color([u, v, blue, one]);
}

fn position(c: &mut Code) {
    let (x, y, z, w) = (c.sys(PositionX), c.sys(PositionY), c.sys(PositionZ), c.sys(PositionW));
    let v = [c.scaled(x, 1.0 / 64.0), c.scaled(y, 1.0 / 64.0), z, c.scaled(w, 0.25)];
    c.color(v);
}

/// What the vertex shader told the rasterizer, as it arrives.
fn told(c: &mut Code, what: Sys) {
    let [u, v] = c.input2(1, Smooth);
    let n = c.0.input_of(2, 0, Flat, Some(what));
    let n = c.as_i(n);
    let (b, one) = (c.bits(n, 0, 2), c.f(1.0));
    c.color([u, v, b, one]);
}

/// Depth falls from left to right.
fn depth(c: &mut Code) {
    let [u, _] = c.input2(1, Smooth);
    let one = c.f(1.0);
    let z = c.sub(one, u);
    c.give(8, None, &[z]);
    let v = c.reals(4);
    c.color(v);
}

/// Every other square of two pixels stays, in the colour of the root.
fn discard(c: &mut Code) {
    let [x, y] = c.pixel();
    let n = c.0.bin(Bin::Xor, x, y);
    let n = c.and(n, 2);
    let out = c.is(n, 2);
    c.0.op(0, Op::Discard(out));
    let v = c.reals(4);
    c.color(v);
}

/// Counts the pixels it runs for behind the address in the root words 8, 9.
fn count(c: &mut Code, early: bool) {
    if early {
        c.0.early();
    }
    let (at, one) = (c.i(0), c.i(1));
    c.0.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(8), at, value: one, compare: None });
    let v = c.reals(4);
    c.color(v);
}

/// Two sources to blend with: the root words 4 to 7 and 8 to 11.
fn two(c: &mut Code) {
    let (a, b) = (c.reals(4), c.reals(8));
    c.give(0, None, &a);
    c.give(1, None, &b);
}

/// Eight targets: floats but 2 and 6, which are whole numbers; 3 is not given.
fn eight(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (zero, one) = (c.f(0.0), c.f(1.0));
    let (back, up) = (c.sub(one, u), c.sub(one, v));
    c.give(0, None, &[u, v, zero, one]);
    c.give(1, None, &[v, u, one, one]);
    let [x, y] = c.pixel();
    let n = c.mul(x, y);
    c.give(2, None, &[n]);
    c.give(4, None, &[back, zero, v, one]);
    let s = c.line(u, 2.0, -1.0);
    c.give(5, None, &[s]);
    let zero_i = c.i(0);
    let minus = c.sub(zero_i, x);
    c.give(6, None, &[minus, y, x, n]);
    c.give(7, None, &[up, back]);
}

/// Runs for each sample: its number as the colour.
fn each_sample(c: &mut Code) {
    c.0.per_sample();
    let s = c.sys(SampleIndex);
    let v = [c.bits(s, 0, 1), c.bits(s, 1, 1), c.bits(s, 2, 1), c.f(1.0)];
    c.color(v);
}

/// Which samples are covered, as the colour.
fn covered(c: &mut Code) {
    let s = c.sys(Coverage);
    let v = [c.bits(s, 0, 3), c.bits(s, 3, 3), c.bits(s, 6, 2), c.f(1.0)];
    c.color(v);
}

/// Covers the samples of the root word 8, each column one step further.
fn covers(c: &mut Code) {
    let [x, _] = c.pixel();
    let (mask, by) = (c.word(8), c.and(x, 7));
    let mask = c.0.bin(Bin::ShrU, mask, by);
    c.give(9, None, &[mask]);
    let v = c.reals(4);
    c.color(v);
}

/// Alpha grows from left to right.
fn fades(c: &mut Code) {
    let [u, _] = c.input2(1, Smooth);
    let v = c.reals(4);
    c.color([v[0], v[1], v[2], u]);
}

/// The slopes of u * u and v * v: coarse to the left, fine to the right.
fn slopes(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (uu, vv) = (c.mul(u, u), c.mul(v, v));
    let sum = c.add(uu, vv);
    let mut slope = |y, fine| c.0.one(Op::Slope { y, fine, value: sum });
    let all = [slope(false, false), slope(true, false), slope(false, true), slope(true, true)];
    let half = c.f(0.5);
    let left = c.0.cmp(Cmp::Lt, u, half);
    let (x, y) = (c.0.select(left, all[0], all[2]), c.0.select(left, all[1], all[3]));
    let (x, y) = (c.scaled(x, 16.0), c.scaled(y, 16.0));
    let (zero, one) = (c.f(0.0), c.f(1.0));
    c.color([x, y, zero, one]);
}

/// White where the lane counts: where a pixel is drawn, it does.
fn alive(c: &mut Code) {
    let on = c.sys(LaneAlive);
    let (zero, one) = (c.f(0.0), c.f(1.0));
    let v = c.0.select(on, one, zero);
    let [u, _] = c.input2(1, Smooth);
    c.color([v, u, zero, one]);
}

/// Loops, breaks, continues and returns: how many steps a number needs until
/// it is 1 (halved when even, else three times as much and one more).
fn flow(c: &mut Code) {
    let [x, y] = c.pixel();
    let width = c.i(32);
    let n = c.mul(y, width);
    let n = c.add(n, x);
    let (number, steps, odd) = (c.0.var(Type::I32), c.0.var(Type::I32), c.0.var(Type::I32));
    c.0.set(number, n);
    let nothing = c.is(n, 0);
    c.when(
        nothing,
        &mut |c| {
            let v = [1.0, 0.0, 1.0, 1.0].map(|v| c.f(v));
            c.color(v);
            c.end(Op::Return);
        },
        None,
    );
    c.repeat(&mut |c| {
        let n = c.0.get(number);
        let over = c.is(n, 1);
        c.when(over, &mut |c| c.end(Op::Break), None);
        let s = c.0.get(steps);
        let one = c.i(1);
        let s = c.add(s, one);
        c.0.set(steps, s);
        let low = c.and(n, 1);
        let even = c.is(low, 0);
        let half = c.shr(n, 1);
        c.when(
            even,
            &mut |c| {
                c.0.set(number, half);
                c.end(Op::Continue);
            },
            None,
        );
        let three = c.i(3);
        let up = c.mul(n, three);
        let up = c.add(up, one);
        c.0.set(number, up);
        let o = c.0.get(odd);
        let o = c.add(o, one);
        c.0.set(odd, o);
    });
    let (s, o) = (c.0.get(steps), c.0.get(odd));
    // What both branches write.
    let blue = c.0.var(Type::F32);
    let many = c.i(64);
    let few = c.0.cmp(Cmp::LtU, s, many);
    c.when(
        few,
        &mut |c| {
            let v = c.f(0.25);
            c.0.set(blue, v);
        },
        Some(&mut |c| {
            let v = c.f(0.75);
            c.0.set(blue, v);
        }),
    );
    let (r, g, b, one) = (c.bits(s, 0, 7), c.bits(o, 0, 6), c.0.get(blue), c.f(1.0));
    c.color([r, g, b, one]);
}

/// Exact operations only, so that every step ends at the same pixel.
fn mandelbrot(c: &mut Code) {
    let [px, py] = c.pixel();
    let (px, py) = (c.to_f(px), c.to_f(py));
    let (cx, cy) = (c.line(px, 0.0390625, -2.0), c.line(py, 0.0390625, -1.25));
    let (x, y, n) = (c.0.var(Type::F32), c.0.var(Type::F32), c.0.var(Type::I32));
    c.repeat(&mut |c| {
        let (a, b_, i) = (c.0.get(x), c.0.get(y), c.0.get(n));
        let (aa, bb, ab) = (c.mul(a, a), c.mul(b_, b_), c.mul(a, b_));
        let (far, four) = (c.add(aa, bb), c.f(4.0));
        let out = c.0.cmp(Cmp::Lt, four, far);
        let most = c.is(i, 31);
        let over = c.0.bin(Bin::Or, out, most);
        c.when(over, &mut |c| c.end(Op::Break), None);
        let (d, two) = (c.sub(aa, bb), c.add(ab, ab));
        let (a, b_, one) = (c.add(d, cx), c.add(two, cy), c.i(1));
        let i = c.add(i, one);
        c.0.set(x, a);
        c.0.set(y, b_);
        c.0.set(n, i);
    });
    let n = c.0.get(n);
    let (r, g, b, one) = (c.bits(n, 0, 5), c.bits(n, 0, 3), c.bits(n, 2, 3), c.f(1.0));
    c.color([r, g, b, one]);
}
