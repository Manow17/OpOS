//! Two stages of Direct3D 10 to 12, joined.
//!
//! Their signatures were made to fit: a register is the same slot on either
//! side. So nothing is looked up by name here. What is left to do is what the
//! hardware lacks: outputs that nobody reads cost memory and time, one that is
//! read and was not given has to be 0, and the rasterizer has few slots.

use alloc::vec;
use alloc::vec::Vec;
use core::mem::take;
use opos_gputypes::shader::{Inst, Interpolate, Io, Op, Shader, Shape, Stage, Sys, SysValue, Type, Value};
use opos_gputypes::{StreamOut, front::slot};

mod cache;
pub use cache::{Joined, Links};

const NONE: Io = Io { mask: 0, kind: Interpolate::Flat, system: None };
/// What the shaders hand to each other; the slots behind have a meaning.
const VARYINGS: usize = 32;

/// For Direct3D 10 to 12. Drops outputs nobody reads, gives 0 for what is missing, packs the
/// rest into the rasterizer's 32 slots. `primitive`: where a geometry shader
/// writes SV_PrimitiveID (slot * 4 + component), which `to` then reads, flat.
///
/// What a pixel shader becomes depends on it alone (and on whether there is a
/// `primitive`), so that it is one for all that come before it. Slots are packed
/// for a pixel shader only. A hull shader is two, and each takes from the
/// vertices: they are linked with the first, then with the second.
pub fn link(from: &Shader, to: &Shader, primitive: Option<u32>) -> (Shader, Shader) {
    if to.stage == Stage::Pixel {
        let (read, to) = read(to, primitive.is_some());
        return (drawn(from, &read, primitive, None), to);
    }
    // Both parts of a hull shader read the vertices, and its points go to its
    // own second part too: there nothing is dropped.
    let (reads, all) = match (&from.shape, &to.shape) {
        (Shape::Hull { .. }, Shape::Patch { points, .. } | Shape::Domain { points, .. }) => (points, false),
        (_, Shape::Geometry { .. }) => (&to.inputs, true),
        _ => (&to.inputs, false),
    };
    let mut kept: Vec<Kept> = reads.iter().enumerate().map(|(n, io)| Kept { system: None, ..Kept::plain(n as u32, io.mask) }).collect();
    for (n, io) in from.outputs.iter().enumerate() {
        match kept.get_mut(n) {
            Some(k) => {
                k.system = io.system;
                k.mask |= if all { 0 } else { io.mask };
            }
            None if !all => kept.push(Kept { system: io.system, ..Kept::plain(n as u32, io.mask) }),
            None => {}
        }
    }
    (rewritten(from, &kept), to.clone())
}

/// The last stage before the rasterizer, where a pipeline has stream output or
/// no pixel shader. What is recorded is kept, and `out` told where it went:
/// `OutEntry::from` counts through all of a geometry shader's streams.
pub fn link_out(from: &Shader, to: Option<&Shader>, primitive: Option<u32>, out: Option<&mut StreamOut>) -> (Shader, Option<Shader>) {
    let (read, to) = to.map_or((Vec::new(), None), |to| {
        let (read, to) = read(to, primitive.is_some());
        (read, Some(to))
    });
    (drawn(from, &read, primitive, out), to)
}

/// An output that stays.
struct Kept {
    /// Where it is now, and where it was; none: nowhere.
    slot: u32,
    from: Option<u32>,
    /// The component that becomes the first.
    first: u32,
    mask: u8,
    system: Option<Sys>,
}

impl Kept {
    fn plain(slot: u32, mask: u8) -> Kept {
        Kept { slot, from: Some(slot), first: 0, mask, system: None }
    }
}

/// What a pixel shader takes from the vertices, in the order it has them now:
/// the slot it was in, and which components.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Read {
    pub what: What,
    pub mask: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum What {
    Slot(u32),
    /// The number of its primitive.
    Primitive,
    /// The rasterizer's own: the slot is taken, and no vertex has it.
    Weights,
}

/// A pixel shader with its slots packed, and what it reads in each of them.
pub fn read(pixel: &Shader, primitive: bool) -> (Vec<Read>, Shader) {
    let mut masks = vec![0_u8; pixel.inputs.len()];
    let mut numbered = false;
    for i in pixel.blocks.iter().flatten() {
        match i.op {
            Op::Input { slot, component } | Op::InputAt { slot, component, .. } => {
                if let Some(mask) = masks.get_mut(slot as usize) {
                    *mask |= 1 << component;
                }
            }
            Op::System(SysValue::PrimitiveId) => numbered = primitive,
            _ => {}
        }
    }
    let used = || masks.iter().enumerate().filter(|(_, mask)| **mask != 0).map(|(slot, mask)| (slot, *mask));
    let what = |n: usize| if pixel.inputs[n].system == Some(Sys::Barycentric) { What::Weights } else { What::Slot(n as u32) };
    let mut read: Vec<Read> = used().filter(|(n, _)| *n < VARYINGS).map(|(n, mask)| Read { what: what(n), mask }).collect();
    let number = read.len() as u32;
    if numbered {
        read.push(Read { what: What::Primitive, mask: 1 });
    }
    read.extend(used().filter(|(n, _)| *n >= VARYINGS).map(|(n, mask)| Read { what: what(n), mask }));

    let mut places = vec![0; pixel.inputs.len()];
    let mut inputs = vec![NONE; read.len()];
    let varyings = used().filter(|(n, _)| *n < VARYINGS).count();
    for (i, (old, mask)) in used().enumerate() {
        let new = if i < varyings { i } else { i + usize::from(numbered) };
        places[old] = new as u32;
        inputs[new] = Io { mask, ..pixel.inputs[old] };
    }
    if numbered {
        inputs[number as usize] = Io { mask: 1, ..NONE };
    }
    let mut to = Shader { inputs, ..pixel.clone() };
    for i in to.blocks.iter_mut().flatten() {
        match &mut i.op {
            Op::Input { slot, .. } | Op::InputAt { slot, .. } => *slot = places.get(*slot as usize).copied().unwrap_or(0),
            Op::System(SysValue::PrimitiveId) if numbered => i.op = Op::Input { slot: number, component: 0 },
            _ => {}
        }
    }
    (read, to)
}

/// The last stage before the rasterizer, with what is read, what the
/// rasterizer is told and what is recorded.
pub fn drawn(from: &Shader, read: &[Read], primitive: Option<u32>, mut out: Option<&mut StreamOut>) -> Shader {
    let stream = out.as_ref().map_or(Some(0), |o| o.drawn).filter(|&s| s == 0 || from.stage == Stage::Geometry);
    let base = u32::from(stream.unwrap_or(0)) * slot::STREAM;
    let system = |n: u32| from.outputs.get(n as usize).and_then(|io| io.system);
    let mut kept: Vec<Kept> = Vec::new();
    if stream.is_some() {
        for r in read {
            let (was, first) = match r.what {
                What::Slot(n) => (Some(base + n), 0),
                What::Primitive => (primitive.map(|p| base + p / 4), primitive.unwrap_or(0) % 4),
                What::Weights => (None, 0),
            };
            let mask = if r.what == What::Weights { 0 } else { r.mask };
            kept.push(Kept { slot: base + kept.len() as u32, from: was, first, mask, system: was.and_then(system) });
        }
        // All of what tells the rasterizer something.
        for n in base..base + slot::STREAM {
            let Some(io) = from.outputs.get(n as usize).filter(|io| io.system.is_some() && io.mask != 0) else { continue };
            match kept.iter_mut().find(|k| k.from == Some(n)) {
                Some(k) => k.mask |= io.mask,
                None => kept.push(Kept { slot: base + kept.len() as u32, from: Some(n), first: 0, mask: io.mask, system: io.system }),
            }
        }
    }
    for entry in out.iter_mut().flat_map(|o| &mut o.entries) {
        let Some(n) = &mut entry.from else { continue };
        // Beyond the shader's slots nothing is written either way.
        let mask = (((1_u32 << entry.count.min(4)) - 1) << entry.first.min(4)) as u8 & 15;
        let here = stream.is_some() && *n / slot::STREAM == base / slot::STREAM;
        *n = match kept.iter_mut().find(|k| k.from == Some(*n) && k.first == 0) {
            Some(k) => {
                k.mask |= mask;
                k.slot
            }
            None => {
                let new = if here { base + kept.iter().filter(|k| k.slot / slot::STREAM == base / slot::STREAM).count() as u32 } else { *n };
                kept.push(Kept { slot: new, from: Some(*n), first: 0, mask, system: None });
                new
            }
        };
    }
    rewritten(from, &kept)
}

/// The shader with these outputs and no others; those it never had are 0.
fn rewritten(from: &Shader, kept: &[Kept]) -> Shader {
    let mut s = from.clone();
    let given = |k: &Kept, c: u32| k.from.is_some_and(|n| from.outputs.get(n as usize).is_some_and(|io| c + k.first < 4 && io.mask >> (c + k.first) & 1 != 0));
    let components = |k: &Kept| {
        let mask = k.mask;
        (0..4_u32).filter(move |c| mask >> c & 1 != 0)
    };
    s.outputs = vec![NONE; kept.iter().filter(|k| k.mask != 0).map(|k| k.slot as usize + 1).max().unwrap_or(0)];
    for k in kept.iter().filter(|k| k.mask != 0) {
        s.outputs[k.slot as usize] = Io { mask: k.mask, system: k.system, ..NONE };
    }
    let zero = Value(s.values.len() as u32);
    let missing: Vec<(u32, Inst)> = kept
        .iter()
        .flat_map(|k| components(k).filter(|&c| !given(k, c)).map(|component| (k.slot / slot::STREAM, Inst { first: Value(0), count: 0, op: Op::Output { slot: k.slot, component, value: zero } })))
        .collect();
    for block in &mut s.blocks {
        for i in take(block) {
            match i.op {
                Op::Output { slot, component, value } => {
                    for k in kept.iter().filter(|k| k.from == Some(slot) && component >= k.first && k.mask >> (component - k.first) & 1 != 0) {
                        block.push(Inst { op: Op::Output { slot: k.slot, component: component - k.first, value }, ..i.clone() });
                    }
                }
                Op::Emit(stream) => {
                    // After each vertex the outputs are anything.
                    block.extend(missing.iter().filter(|(of, _)| *of == u32::from(stream)).map(|(_, i)| i.clone()));
                    block.push(i);
                }
                _ => block.push(i),
            }
        }
    }
    if !missing.is_empty() {
        s.values.push(Type::F32);
        let mut first = vec![Inst { first: zero, count: 1, op: Op::Const(Type::F32, 0) }];
        if from.stage != Stage::Geometry {
            first.extend(missing.into_iter().map(|(_, i)| i));
        }
        s.blocks[0].splice(0..0, first);
    }
    s
}

#[cfg(test)]
mod tests;
