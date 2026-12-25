//! Patches with four edges.

use opos_gputypes::shader::Partition;

use crate::Out;
use crate::factor::{Factor, ONE, Places};
use crate::ring::{Row, around};
use crate::stitch;

pub fn cut(partition: Partition, edges: [f32; 4], inside: [f32; 2], out: &mut Out) {
    let edges = edges.map(|edge| Factor::new(partition, edge));
    let inside = inside.map(|inside| Factor::new(partition, inside));
    if edges.iter().chain(&inside).all(|&factor| factor == Factor::ONE) {
        [[0, 0], [ONE, 0], [ONE, ONE], [0, ONE]].iter().for_each(|&[u, v]| out.point(u, v));
        out.triangle([0, 1, 3]);
        return out.triangle([1, 2, 3]);
    }
    let edges = edges.map(|edge| Places::new(partition, edge));
    let [across, down] = inside.map(|inside| Places::new(partition, inside.with_middle(partition)));

    let border = edges.each_ref().map(|edge| edge.pieces() as u32);
    let round: usize = edges.iter().map(Places::pieces).sum();
    let squares = across.pieces() * down.pieces();
    out.reserve(round + squares, round + 2 * squares);

    let mut outer = around(out.count(), border);
    let [left, top, right, bottom] = edges.each_ref().map(Places::all);
    points([0, ONE], [0, ONE], [left, top, right, bottom], out);
    for depth in 1..=across.pieces().min(down.pieces()) / 2 {
        let first = out.count();
        let (u, v) = (across.within(depth), down.within(depth));
        let (wide, high) = (u.len() as u32 - 1, v.len() as u32 - 1);
        let inner = if wide == 0 {
            v.iter().rev().for_each(|&v| out.point(u[0], v));
            let row = Row::up(first, high);
            [row, Row::dot(first + high), row.back(), Row::dot(first)]
        } else if high == 0 {
            u.iter().for_each(|&u| out.point(u, v[0]));
            let row = Row::up(first, wide);
            [Row::dot(first), row, Row::dot(first + wide), row.back()]
        } else {
            points([u[0], u[wide as usize]], [v[0], v[high as usize]], [v, u, v, u], out);
            around(first, [high, wide, high, wide])
        };
        let join = if depth == 1 { stitch::border } else { stitch::even };
        for (outer, inner) in outer.into_iter().zip(inner) {
            join(outer, inner, out);
        }
        outer = inner;
        if wide.min(high) == 1 {
            middle(inner, out);
        }
    }
}

/// The points of a frame between `u` and `v`: down the side where u is least,
/// along the one where v is, up again, and back.
fn points(u: [u32; 2], v: [u32; 2], [left, top, right, bottom]: [&[u32]; 4], out: &mut Out) {
    left[1..].iter().rev().for_each(|&at| out.point(u[0], at));
    top[..top.len() - 1].iter().for_each(|&at| out.point(at, v[0]));
    right[..right.len() - 1].iter().for_each(|&at| out.point(u[1], at));
    bottom[1..].iter().rev().for_each(|&at| out.point(at, v[1]));
}

/// The innermost frame, when it is one square wide or high.
fn middle([left, top, right, bottom]: [Row; 4], out: &mut Out) {
    let (wide, high) = (top.pieces(), left.pieces());
    if wide > 1 {
        let bottom = bottom.back();
        for at in 0..wide {
            let [a, b, c, d] = [bottom.at(at), top.at(at), top.at(at + 1), bottom.at(at + 1)];
            out.triangle([a, b, c]);
            out.triangle([a, c, d]);
        }
        return;
    }
    let right = right.back();
    for at in 0..high {
        let [a, b, c, d] = [left.at(at), left.at(at + 1), right.at(at + 1), right.at(at)];
        if high % 2 == 0 {
            out.triangle([d, a, b]);
            out.triangle([d, b, c]);
        } else if at == high / 2 {
            out.triangle([a, c, d]);
            out.triangle([a, b, c]);
        } else {
            out.triangle([a, b, d]);
            out.triangle([d, b, c]);
        }
    }
}
