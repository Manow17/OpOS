//! Vertex shaders. `v_screen` makes its four vertices itself, a strip that
//! fills the viewport, with `u` and `v` from 0 to 1 in slot 1; most scenes
//! draw their cells with it.

use crate::code::Code;
use opos_shader::Interpolate::Flat;
use opos_shader::SysValue::{InstanceId, VertexId};
use opos_shader::*;

pub const ALL: &[(&str, Stage, fn(&mut Code))] = &[
    ("v_screen", Stage::Vertex, screen),
    ("v_color", Stage::Vertex, color),
    ("v_instances", Stage::Vertex, instances),
    ("v_numbers", Stage::Vertex, numbers),
    ("v_format_f", Stage::Vertex, |c| format(c, None)),
    ("v_format_u", Stage::Vertex, |c| format(c, Some(false))),
    ("v_format_s", Stage::Vertex, |c| format(c, Some(true))),
    ("v_layers", Stage::Vertex, |c| told(c, Sys::Layer)),
    ("v_viewports", Stage::Vertex, |c| told(c, Sys::ViewportIndex)),
    ("v_clip", Stage::Vertex, |c| distances(c, Sys::ClipDistance)),
    ("v_cull", Stage::Vertex, |c| distances(c, Sys::CullDistance)),
    ("v_points", Stage::Vertex, points),
    ("v_ways", Stage::Vertex, ways),
    ("v_pull", Stage::Vertex, pull),
    ("v_height", Stage::Vertex, height),
];

/// A corner of the viewport and its u and v.
fn corner(c: &mut Code) -> ([Value; 2], [Value; 2]) {
    let id = c.0.one(Op::System(VertexId));
    let (x, y) = (c.and(id, 1), c.shr(id, 1));
    let (u, v) = (c.to_f(x), c.to_f(y));
    ([c.line(u, 2.0, -1.0), c.line(v, -2.0, 1.0)], [u, v])
}

/// Depth is the root word 2.
fn screen(c: &mut Code) {
    let ([x, y], uv) = corner(c);
    let (z, one) = (c.real(2), c.f(1.0));
    c.position([x, y, z, one]);
    c.give(1, None, &uv);
}

fn color(c: &mut Code) {
    let (at, color) = (c.input4(0, Flat), c.input4(1, Flat));
    c.position(at);
    c.give(1, None, &color);
}

/// Input 2 moves an instance, input 3 tints it; blue is its number.
fn instances(c: &mut Code) {
    let (at, color) = (c.input4(0, Flat), c.input4(1, Flat));
    let (by, tint) = (c.input2(2, Flat), c.input4(3, Flat));
    let (x, y) = (c.add(at[0], by[0]), c.add(at[1], by[1]));
    c.position([x, y, at[2], at[3]]);
    let (r, g) = (c.mul(color[0], tint[0]), c.mul(color[1], tint[1]));
    let n = c.sys(InstanceId);
    let b = c.bits(n, 0, 3);
    c.give(1, None, &[r, g, b, color[3]]);
}

/// The vertex's and the instance's number as a colour.
fn numbers(c: &mut Code) {
    let at = c.input4(0, Flat);
    let (v, i) = (c.sys(VertexId), c.sys(InstanceId));
    let (r, g, b) = (c.bits(v, 0, 2), c.bits(v, 2, 2), c.bits(i, 0, 2));
    // Instances stand below each other.
    let down = c.to_f(i);
    let down = c.scaled(down, -0.5);
    let y = c.add(at[1], down);
    c.position([at[0], y, at[2], at[3]]);
    let one = c.f(1.0);
    c.give(1, None, &[r, g, b, one]);
}

/// Input 1 in any format, as it arrives. `whole`: signed whole numbers?
fn format(c: &mut Code, whole: Option<bool>) {
    let at = c.input4(0, Flat);
    c.position(at);
    let v = match whole {
        None => c.input4(1, Flat),
        Some(signed) => c.input4_i(1).map(|v| if signed { c.to_f(v) } else { c.unsigned_to_f(v) }),
    };
    c.give(1, None, &v);
}

/// Each instance fills a layer or a viewport: its number and the root word 8.
fn told(c: &mut Code, what: Sys) {
    let ([x, y], uv) = corner(c);
    let (z, one) = (c.real(2), c.f(1.0));
    c.position([x, y, z, one]);
    c.give(1, None, &uv);
    let (n, first) = (c.sys(InstanceId), c.word(8));
    let n = c.add(n, first);
    c.give(2, Some(what), &[n]);
}

/// Input 2 has two distances.
fn distances(c: &mut Code, what: Sys) {
    color(c);
    let d = c.input2(2, Flat);
    c.give(2, Some(what), &d);
}

/// Input 2 is the point's size.
fn points(c: &mut Code) {
    color(c);
    let size = c.0.input(2, 0, Flat);
    c.give(2, Some(Sys::PointSize), &[size]);
}

/// Slots 1 to 7 have the same, for each way to interpolate.
fn ways(c: &mut Code) {
    let (at, v) = (c.input4(0, Flat), c.input2(1, Flat));
    c.position(at);
    for slot in 1..8 {
        c.give(slot, None, &v);
    }
}

/// Fetches its vertices itself: places through the address in the root
/// words 8 and 9, colours from a structured view, 24 bytes each.
fn pull(c: &mut Code) {
    let id = c.sys(VertexId);
    let eight = c.i(8);
    let at = c.mul(id, eight);
    let xy = c.0.op_as(Type::F32, 2, Op::Load { from: Place::Root(8), at });
    let (zero, one) = (c.f(0.0), c.f(1.0));
    c.position([xy[0], xy[1], zero, one]);
    let (stride, eight) = (c.i(24), c.i(8));
    let at = c.mul(id, stride);
    let at = c.add(at, eight);
    let view = c.view(0);
    let color = c.0.op_as(Type::F32, 4, Op::Load { from: Place::View(view), at });
    c.give(1, None, &color);
}

/// Four columns, as high as a texture says.
fn height(c: &mut Code) {
    let at = c.input4(0, Flat);
    let (id, view, lod) = (c.sys(InstanceId), c.view(0), c.f(0.0));
    let (n, half) = (c.to_f(id), c.f(0.5));
    let u = c.line(n, 0.25, 0.125);
    let h = c.sample(view, &[u, half], Lod::Exact(lod));
    let right = c.scaled(n, 0.5);
    let (x, y) = (c.add(at[0], right), c.mul(at[1], h[0]));
    let y = c.line(y, 2.0, -1.0);
    c.position([x, y, at[2], at[3]]);
    let one = c.f(1.0);
    c.give(1, None, &[h[0], h[1], h[2], one]);
}
