//! Patches with three edges.

use opos_gputypes::shader::Partition;

use crate::Out;
use crate::factor::{Factor, ONE, Places};
use crate::ring::{Row, around};
use crate::stitch;

pub fn cut(partition: Partition, edges: [f32; 3], inside: f32, out: &mut Out) {
    let edges = edges.map(|edge| Factor::new(partition, edge));
    let inside = Factor::new(partition, inside);
    if edges.iter().chain([&inside]).all(|&factor| factor == Factor::ONE) {
        [[0, ONE], [0, 0], [ONE, 0]].iter().for_each(|&[u, v]| out.point(u, v));
        return out.triangle([0, 1, 2]);
    }
    let edges = edges.map(|edge| Places::new(partition, edge));
    let inside = Places::new(partition, inside.with_middle(partition));

    let border = edges.each_ref().map(|edge| edge.pieces() as u32);
    let pieces = inside.pieces();
    let round: usize = edges.iter().map(Places::pieces).sum();
    out.reserve(round + pieces * pieces, round + 2 * pieces * pieces);

    let mut outer = around(out.count(), border);
    let [u, v, w] = edges.each_ref().map(Places::all);
    points(0, 0, [u, v, w], out);
    for depth in 1..=pieces / 2 {
        let first = out.count();
        // The frame is as far from its edge as two thirds of its corner's place
        // along the inside's line, by a constant that is cut off, not rounded.
        let away = (inside.all()[depth] * 0xAAAA + ONE / 2) / ONE;
        let left = away.div_ceil(2);
        let side = inside.within(depth);
        let long = side.len() as u32 - 1;
        let inner = if long == 0 {
            out.point(side[0] - left, away);
            [Row::dot(first); 3]
        } else {
            points(away, left, [side; 3], out);
            around(first, [long; 3])
        };
        let join = if depth == 1 { stitch::border } else { stitch::even };
        for (outer, inner) in outer.into_iter().zip(inner) {
            join(outer, inner, out);
        }
        outer = inner;
        if long == 1 {
            out.triangle([first, first + 1, first + 2]);
        }
    }
}

/// The points of a frame `away` from its edges: down the side where u is
/// least, along the one where v is, back along the one where w is.
fn points(away: u32, left: u32, [u, v, w]: [&[u32]; 3], out: &mut Out) {
    u[1..].iter().rev().for_each(|place| out.point(away, place - left));
    v[..v.len() - 1].iter().for_each(|place| out.point(place - left, away));
    w[1..].iter().rev().for_each(|place| out.point(place - left, ONE - away - (place - left)));
}
