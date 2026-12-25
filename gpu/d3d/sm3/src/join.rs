//! Puts the vertex shader's outputs where the pixel shader reads them.

use crate::{Linked, Usage};
use alloc::vec::Vec;
use core::mem::take;
use opos_gputypes::front::Semantic;
use opos_gputypes::shader::{Inst, Interpolate, Io, Op, Shader, Type, Value};

/// Slots of the form that hold varyings; those behind are the rasterizer's.
const VARYINGS: usize = 32;

/// Whether what a pixel shader reads and no vertex shader gave is 1, not 0.
/// Direct3D leaves it open; this is what the PC's GPU has.
fn one(s: &Semantic, component: u32) -> bool {
    s.name == Usage::Color.semantic() && (s.index == 0 || s.index == 1 && component == 3)
}

/// The vertex shader with every varying in the slot, and only there, where
/// the pixel shader has the same semantic. Where two semantics share a
/// register of the vertex shader each has all of it.
pub fn join(vertex: &Linked, pixel: &Linked) -> Shader {
    let mut s = vertex.front.shader.clone();
    // The slot that has component `c` of what the pixel shader calls `p`.
    let giver = |p: &Semantic, c: u32| {
        let mut same = vertex.links.iter().filter(|g| g.name == p.name && g.index == p.index);
        let first = same.clone().next();
        same.find(|g| g.mask >> c & 1 != 0).or(first).map(|g| g.slot)
    };
    let wanted = |slot: u32, c: u32| -> Vec<u32> { pixel.links.iter().filter(|p| p.mask >> c & 1 != 0 && giver(p, c) == Some(slot)).map(|p| p.slot).collect() };
    let mut done: Vec<(u32, u32)> = Vec::new();
    for block in &mut s.blocks {
        for i in take(block) {
            match i.op {
                Op::Output { slot, component, value } if (slot as usize) < VARYINGS => {
                    for slot in wanted(slot, component) {
                        done.push((slot, component));
                        block.push(Inst { op: Op::Output { slot, component, value }, ..i.clone() });
                    }
                }
                _ => block.push(i),
            }
        }
    }

    let reads = &pixel.front.shader.inputs;
    let none = Io { mask: 0, kind: Interpolate::Flat, system: None };
    s.outputs.resize(s.outputs.len().max(reads.len()), none);
    for (slot, io) in s.outputs.iter_mut().enumerate().take(VARYINGS) {
        *io = Io { mask: reads.get(slot).map_or(0, |r| r.mask), ..none };
    }
    // Two constants, and an output of one of them for all that is missing.
    let first = &mut s.blocks[0];
    let values = [0.0f32, 1.0].map(|v| {
        let value = Value(s.values.len() as u32);
        s.values.push(Type::F32);
        first.push(Inst { first: value, count: 1, op: Op::Const(Type::F32, v.to_bits().into()) });
        value
    });
    for p in &pixel.links {
        for component in (0..4).filter(|c| p.mask >> c & 1 != 0 && !done.contains(&(p.slot, *c))) {
            let op = Op::Output { slot: p.slot, component, value: if one(p, component) { values[1] } else { values[0] } };
            first.push(Inst { first: Value(0), count: 0, op });
        }
    }
    s
}
