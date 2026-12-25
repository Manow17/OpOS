//! The triangles between a side of a frame and the same side of the next one
//! inside. Each triangle moves on by one piece, on the outer side or the inner.
//! Which corner comes first is WARP's habit.

use crate::Out;
use crate::factor::{MOST, split};
use crate::ring::Row;

/// The pieces of half a side in the order along it, each named by how many
/// pieces the half has once this one is there.
const HALF: [u8; MOST / 2] = {
    let mut order = [0; MOST / 2];
    let mut pieces = 0;
    while pieces < order.len() {
        let new = split(pieces as u32) as usize;
        let mut at = pieces;
        while at > new {
            order[at] = order[at - 1];
            at -= 1;
        }
        order[if pieces == 0 { 0 } else { new }] = pieces as u8 + 1;
        pieces += 1;
    }
    order
};

/// How far the triangles have come along both sides.
struct Walk<'a, 'b> {
    outer: Row,
    inner: Row,
    out: u32,
    in_: u32,
    to: &'a mut Out<'b>,
}

impl<'a, 'b> Walk<'a, 'b> {
    fn new(outer: Row, inner: Row, to: &'a mut Out<'b>) -> Self {
        Walk { outer, inner, out: 0, in_: 0, to }
    }

    /// Outer piece; the inner point is its last corner.
    fn outer(&mut self) {
        let [a, b, c] = self.outer_piece();
        self.to.triangle([a, b, c]);
    }

    /// Outer piece; the inner point is its first corner.
    fn outer_from_inner(&mut self) {
        let [a, b, c] = self.outer_piece();
        self.to.triangle([c, a, b]);
    }

    /// Inner piece; the outer point is its middle corner.
    fn inner(&mut self) {
        let [a, b, c] = self.inner_piece();
        self.to.triangle([a, b, c]);
    }

    /// Inner piece; the outer point is its first corner.
    fn inner_from_outer(&mut self) {
        let [a, b, c] = self.inner_piece();
        self.to.triangle([b, c, a]);
    }

    fn outer_piece(&mut self) -> [u32; 3] {
        self.out += 1;
        [self.outer.at(self.out - 1), self.outer.at(self.out), self.inner.at(self.in_)]
    }

    fn inner_piece(&mut self) -> [u32; 3] {
        self.in_ += 1;
        [self.inner.at(self.in_ - 1), self.outer.at(self.out), self.inner.at(self.in_)]
    }
}

/// The border: the two sides follow factors of their own. Halfway the triangles
/// turn round, so that a side looks the same from both ends. In each half both
/// sides' pieces are met in the order of `HALF`; the inner side is two shorter
/// than its factor, so it lacks the first piece of each half.
pub fn border(outer: Row, inner: Row, to: &mut Out) {
    let (outer_half, inner_half) = (outer.pieces() / 2, inner.pieces() / 2 + 1);
    let mut walk = Walk::new(outer, inner, to);
    let has = |half: u32, piece: u8| u32::from(piece) <= half;
    for piece in HALF {
        if piece != 1 && has(inner_half, piece) {
            walk.inner();
        }
        if has(outer_half, piece) {
            walk.outer();
        }
    }
    if inner.pieces() % 2 == 1 {
        walk.inner();
    }
    if outer.pieces() % 2 == 1 {
        walk.outer_from_inner();
    }
    for piece in HALF.into_iter().rev() {
        if has(outer_half, piece) {
            walk.outer();
        }
        if piece != 1 && has(inner_half, piece) {
            walk.inner();
        }
    }
}

/// Between two frames of the inside, where the inner side is two pieces
/// shorter: squares, whose diagonals turn halfway, between two corners.
pub fn even(outer: Row, inner: Row, to: &mut Out) {
    let squares = inner.pieces();
    let mut walk = Walk::new(outer, inner, to);
    walk.outer();
    for _ in 0..squares.div_ceil(2) {
        walk.inner_from_outer();
        walk.outer();
    }
    for _ in 0..squares / 2 {
        walk.outer_from_inner();
        walk.inner();
    }
    walk.outer();
}
