//! Pixel shaders that read textures and buffers. Views and samplers are the
//! heap's from 0 on.

use crate::code::Code;
use opos_shader::Interpolate::Smooth;
use opos_shader::*;

pub const ALL: &[(&str, Stage, fn(&mut Code))] = &[
    ("p_show", Stage::Pixel, |c| show(c, None)),
    ("p_show_u", Stage::Pixel, |c| show(c, Some(false))),
    ("p_show_s", Stage::Pixel, |c| show(c, Some(true))),
    ("p_show_sample", Stage::Pixel, show_sample),
    ("p_tex", Stage::Pixel, tex),
    ("p_lods", Stage::Pixel, lods),
    ("p_offset", Stage::Pixel, offset),
    ("p_less", Stage::Pixel, less),
    ("p_gather", Stage::Pixel, gather),
    ("p_gather_less", Stage::Pixel, gather_less),
    ("p_lod_of", Stage::Pixel, lod_of),
    ("p_cube", Stage::Pixel, cube),
    ("p_volume", Stage::Pixel, volume),
    ("p_line", Stage::Pixel, line),
    ("p_array", Stage::Pixel, array),
    ("p_sizes", Stage::Pixel, sizes),
    ("p_nothing", Stage::Pixel, nothing),
    ("p_texels", Stage::Pixel, |c| texels(c, None)),
    ("p_texels_u", Stage::Pixel, |c| texels(c, Some(false))),
    ("p_texels_s", Stage::Pixel, |c| texels(c, Some(true))),
    ("p_words", Stage::Pixel, words),
    ("p_varies", Stage::Pixel, varies),
    ("p_tables", Stage::Pixel, tables),
    ("p_writes", Stage::Pixel, writes),
];

/// A texel of layer `root[9]`, mip `root[6]`, for each square of
/// `1 << root[8]` pixels; times the number in the root word 7. `whole`:
/// signed whole numbers?
fn show(c: &mut Code, whole: Option<bool>) {
    let (zoom, mip, layer, zero) = (c.word(8), c.word(6), c.word(9), c.i(0));
    let [x, y] = c.pixel().map(|p| c.0.bin(Bin::Shr, p, zoom));
    let view = c.view(0);
    let at = [x, y, zero, layer];
    shown(c, whole, view, &at, mip);
}

/// One texel times the root word 7: floats, or whole numbers, signed or not.
fn shown(c: &mut Code, whole: Option<bool>, view: Bound, at: &[Value], mip: Value) {
    let v = match whole {
        None => c.fetch(Type::F32, view, at, mip),
        Some(signed) => c.fetch(Type::I32, view, at, mip).map(|v| if signed { c.to_f(v) } else { c.unsigned_to_f(v) }),
    };
    let by = c.real(7);
    let v = v.map(|v| c.mul(v, by));
    c.color(v);
}

/// One sample, `root[6]`, of a texture with several.
fn show_sample(c: &mut Code) {
    let [x, y] = c.pixel();
    let (sample, view, lod) = (c.word(6), c.view(0), c.i(0));
    let at = c.at(&[x, y], true);
    let v = c.0.op(4, Op::Fetch { view, at, lod, sample });
    c.color(v);
}

/// u and v, times the root words 4 and 5, plus 6 and 7.
fn place(c: &mut Code) -> [Value; 2] {
    let [u, v] = c.input2(1, Smooth);
    let [ku, kv, du, dv] = c.reals(4);
    let (u, v) = (c.mul(u, ku), c.mul(v, kv));
    [c.add(u, du), c.add(v, dv)]
}

fn tex(c: &mut Code) {
    let (at, view) = (place(c), c.view(0));
    let v = c.sample(view, &at, Lod::Auto);
    c.color(v);
}

/// The mip as the root word 8 says: 0 by itself, 1 with the bias in the root
/// word 9, 2 that one, 3 by the slopes in 10 and 11.
fn lods(c: &mut Code) {
    let at = place(c);
    let (how, lod, x, y, zero) = (c.word(8), c.real(9), c.real(10), c.real(11), c.f(0.0));
    let all = [Lod::Auto, Lod::Bias(lod), Lod::Exact(lod), Lod::Gradient([x, zero, zero], [zero, y, zero])];
    let all = all.map(|lod| {
        let view = c.view(0);
        c.sample(view, &at, lod)
    });
    let v = core::array::from_fn(|k| c.pick(how, &all.map(|a| a[k])));
    c.color(v);
}

fn offset(c: &mut Code) {
    let (at, view, sampler) = (place(c), c.view(0), c.sampler(0));
    let at = c.at(&at, false);
    let v = c.0.op(4, Op::Sample { view, sampler, at, lod: Lod::Auto, least: None, offset: [3, -2, 0], compare: None });
    c.color(v);
}

/// Compared with the root word 8: mips by itself in red, the first in green.
fn less(c: &mut Code) {
    let (at, view, sampler) = (place(c), c.view(0), c.sampler(0));
    let (at, with, first) = (c.at(&at, false), c.real(8), c.f(0.0));
    let [r, g] = [Lod::Auto, Lod::Exact(first)].map(|lod| c.0.op(4, Op::Sample { view, sampler, at, lod, least: None, offset: [0; 3], compare: Some(with) })[0]);
    let (b, one) = (c.f(0.25), c.f(1.0));
    c.color([r, g, b, one]);
}

/// Four texels' channel `root[8]`.
fn gather(c: &mut Code) {
    let (at, view, sampler, which) = (place(c), c.view(0), c.sampler(0), c.word(8));
    let at = c.at(&at, false);
    let all: [_; 4] = core::array::from_fn(|k| c.0.op_as(Type::F32, 4, Op::Gather { view, sampler, at, channel: k as u8, offset: [1, -2, 0], compare: None }));
    let v = core::array::from_fn(|k| c.pick(which, &all.map(|a| a[k])));
    c.color(v);
}

fn gather_less(c: &mut Code) {
    let (at, view, sampler, with) = (place(c), c.view(0), c.sampler(0), c.real(8));
    let at = c.at(&at, false);
    let v = c.0.op_as(Type::F32, 4, Op::Gather { view, sampler, at, channel: 0, offset: [0; 3], compare: Some(with) });
    c.color(v);
}

/// Which mip would be read: clamped, and as it is.
fn lod_of(c: &mut Code) {
    let (at, view, sampler) = (place(c), c.view(0), c.sampler(0));
    let at = c.at(&at, false);
    let v = c.0.op(2, Op::LodOf { view, sampler, at, slopes: None });
    let (r, g) = (c.line(v[0], 0.125, 0.0), c.line(v[1], 0.125, 0.5));
    let (b, one) = (c.f(0.25), c.f(1.0));
    c.color([r, g, b, one]);
}

/// The side `root[8]` of cube `root[9]`, and half as much beyond its edges.
/// The root word 10 is the mip.
fn cube(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (s, t) = (c.line(u, 3.0, -1.5), c.line(v, 3.0, -1.5));
    let zero = c.f(0.0);
    let (ms, mt, one, minus) = (c.sub(zero, s), c.sub(zero, t), c.f(1.0), c.f(-1.0));
    let side = c.word(8);
    let x = c.pick(side, &[one, minus, s, s, s, ms]);
    let y = c.pick(side, &[mt, mt, one, minus, mt, mt]);
    let z = c.pick(side, &[ms, s, t, mt, one, minus]);
    let (n, lod, view) = (c.real(9), c.real(10), c.view(0));
    let v = c.sample(view, &[x, y, z, n], Lod::Exact(lod));
    c.color(v);
}

/// The depth is the root word 8, the mip the root word 9.
fn volume(c: &mut Code) {
    let [u, v] = place(c);
    let (w, lod, view) = (c.real(8), c.real(9), c.view(0));
    let v = c.sample(view, &[u, v, w], Lod::Exact(lod));
    c.color(v);
}

/// Lines below each other, `root[8]` of them.
fn line(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (count, half, view) = (c.real(8), c.f(0.5), c.view(0));
    let n = c.mul(v, count);
    let n = c.sub(n, half);
    let zero = c.f(0.0);
    let v = c.sample(view, &[u, zero, zero, n], Lod::Auto);
    c.color(v);
}

/// The layer is the root word 8.
fn array(c: &mut Code) {
    let [u, v] = place(c);
    let (n, zero, view) = (c.real(8), c.f(0.0), c.view(0));
    let v = c.sample(view, &[u, v, zero, n], Lod::Auto);
    c.color(v);
}

/// What view `root[8]` says of its size at mip `root[9]`, in 64ths.
fn sizes(c: &mut Code) {
    let (which, lod) = (c.word(8), c.word(9));
    let all: [_; 6] = core::array::from_fn(|n| {
        let view = c.view(n as i32);
        c.0.op(4, Op::Size { view, lod })
    });
    let v = core::array::from_fn(|k| {
        let n = c.pick(which, &all.map(|a| a[k]));
        let f = c.unsigned_to_f(n);
        c.scaled(f, 1.0 / 64.0)
    });
    c.color(v);
}

/// Views of nothing give zeros, however they are read.
fn nothing(c: &mut Code) {
    let [u, v] = c.input2(1, Smooth);
    let (zero, lod, first) = (c.f(0.0), c.i(0), c.f(0.0));
    let mut sum = [c.f(0.25), u, v, c.f(1.0)];
    for n in 0..4 {
        let view = c.view(n);
        let read = c.sample(view, &[u, v, zero, zero], Lod::Exact(first));
        sum = core::array::from_fn(|k| c.add(sum[k], read[k]));
        if n < 3 {
            let read = c.fetch(Type::F32, view, &[], lod);
            sum = core::array::from_fn(|k| c.add(sum[k], read[k]));
        }
    }
    c.color(sum);
}

/// The element of a buffer for this pixel, in rows of `root[6]`.
fn element(c: &mut Code) -> Value {
    let [x, y] = c.pixel();
    let row = c.word(6);
    let n = c.mul(y, row);
    c.add(n, x)
}

/// A typed buffer, times the number in the root word 7.
fn texels(c: &mut Code, whole: Option<bool>) {
    let (n, view, lod) = (element(c), c.view(0), c.i(0));
    shown(c, whole, view, &[n], lod);
}

/// A word of a raw buffer, its four bytes as the colour. How scenes show
/// what shaders wrote.
fn words(c: &mut Code) {
    let (n, four, view) = (element(c), c.i(4), c.view(0));
    let at = c.mul(n, four);
    let w = c.load(Type::I32, Place::View(view), at);
    let v = core::array::from_fn(|k| c.bits(w, 8 * k as i32, 8));
    c.color(v);
}

/// Every four pixels another of four textures, through another of two
/// samplers.
fn varies(c: &mut Code) {
    let [x, y] = c.pixel();
    let (a, b) = (c.shr(x, 2), c.shr(y, 2));
    let n = c.add(a, b);
    let (n, s) = (c.and(n, 3), c.and(b, 1));
    let [u, v] = c.input2(1, Smooth);
    let (zero, u) = (c.f(0.0), c.scaled(u, 3.0));
    let (view, sampler) = (Bound { table: 0, index: n, varies: true }, Bound { table: 1, index: s, varies: true });
    let v = c.0.op(4, Op::Sample { view, sampler, at: [u, v, zero, zero], lod: Lod::Exact(zero), least: None, offset: [0; 3], compare: None });
    c.color(v);
}

/// Two textures from two tables, half of each.
fn tables(c: &mut Code) {
    let [x, y] = c.pixel();
    let (lod, first, index) = (c.i(0), c.view(0), c.i(0));
    let second = Bound { table: 3, index, varies: false };
    let (a, b) = (c.fetch(Type::F32, first, &[x, y], lod), c.fetch(Type::F32, second, &[x, y], lod));
    let v = core::array::from_fn(|k| {
        let sum = c.add(a[k], b[k]);
        c.scaled(sum, 0.5)
    });
    c.color(v);
}

/// Writes into view 1, turned by its diagonal, what it draws.
fn writes(c: &mut Code) {
    let [x, y] = c.pixel();
    let [u, v] = c.input2(1, Smooth);
    let (view, blue, one) = (c.view(1), c.f(0.5), c.f(1.0));
    c.write(view, &[y, x], [u, v, blue, one]);
    c.color([v, blue, u, one]);
}
