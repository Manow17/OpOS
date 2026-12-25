//! `opos-tess`: the tessellator of Direct3D 11 and 12. ARCHITECTURE.md, "The
//! tessellator". Phase 9 piece 11; empty so far.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use opos_gputypes::shader::{Domain, Tess};

/// A patch cut up: points in the domain, and the primitives between them.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Cut {
    pub points: Vec<[f32; 2]>,
    pub indices: Vec<u32>, // 1, 2 or 3 a primitive
}

/// Factors as the hull shader gave them. The same points in the same order
/// as WARP. An *edge* of 0 or less, or no number, gives nothing; the inside of a
/// quad may be negative. Nobody holds factors to `maxtessfactor`. `into` keeps its memory.
/// (Until piece 11 every patch gives nothing.)
pub fn cut(_domain: Domain, _tess: &Tess, _edges: [f32; 4], _inside: [f32; 2], into: &mut Cut) {
    into.points.clear();
    into.indices.clear();
}
