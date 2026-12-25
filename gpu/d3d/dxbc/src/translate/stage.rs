//! What each kind of shader is: its shape, its phases, its own instructions.

use super::value::{self, Four, Raw, Source, components};
use super::{Body, Half, Result, main_part};
use crate::Opcode;
use crate::declared::stream_of;
use crate::links::{Spot, Table};
use crate::program::Program;
use crate::token::{File, Inst, flags};
use crate::tree::Part;
use alloc::vec::Vec;
use opos_gputypes::Topology;
use opos_gputypes::front::Refused::{self, Broken, Large};
use opos_gputypes::front::{Front, Places, limit, needs};
use opos_gputypes::shader::{At, Domain, Interpolate, Io, Partition, Primitive, Shape, Stage, Tess, TessOutput};
use opos_shader::{Builder, Cmp, Op, Shader, SysValue, Tri, Type, Un};

/// What `finish` found wrong: a limit of the form, or a mistake in the bytes.
fn wrong(e: opos_gputypes::Error) -> Refused {
    match e {
        opos_gputypes::Error::Shader(what) if what.contains("too ") => Large(what),
        opos_gputypes::Error::Shader(what) => Broken(what),
        _ => Broken("the shader is not valid"),
    }
}

/// The slots of a table, as a shader that reads them by point declares them.
fn slots(t: &Table) -> Vec<Io> {
    let mut all = Vec::new();
    for (slot, component, kind, system) in t.slots() {
        let i = slot as usize;
        if all.len() <= i {
            all.resize(i + 1, Io { mask: 0, kind: Interpolate::Flat, system: None });
        }
        all[i] = Io { mask: all[i].mask | 1 << component, kind, system };
    }
    all
}

fn points(n: u32) -> Result<u8> {
    u8::try_from(n).ok().filter(|n| (1..=32).contains(n)).ok_or(Broken("a patch has 1 to 32 control points"))
}

fn domain(p: &Program) -> Result<Domain> {
    match p.declared.hull[2] {
        1 => Ok(Domain::Line),
        2 => Ok(Domain::Triangle),
        3 => Ok(Domain::Quad),
        _ => Err(Broken("no such tessellator domain")),
    }
}

fn tess(p: &Program) -> Result<Tess> {
    let [.., partition, output] = p.declared.hull;
    let partition = match partition {
        1 => Partition::Whole,
        2 => Partition::Pow2,
        3 => Partition::Odd,
        4 => Partition::Even,
        _ => return Err(Broken("no such partitioning")),
    };
    let output = match output {
        1 => TessOutput::Point,
        2 => TessOutput::Line,
        3 => TessOutput::Clockwise,
        4 => TessOutput::CounterClockwise,
        _ => return Err(Broken("no such tessellator output")),
    };
    let most = p.declared.greatest.map_or(64.0, f32::from_bits);
    let most = if most >= 1.0 { most.min(64.0) } else { 1.0 };
    Ok(Tess { domain: domain(p)?, partition, output, most })
}

fn geometry(p: &Program) -> Result<Shape> {
    let [input, output, most, instances] = p.declared.gs;
    let input = match input {
        1 => Primitive::Point,
        2 => Primitive::Line,
        3 => Primitive::Triangle,
        6 => Primitive::LineAdjacent,
        7 => Primitive::TriangleAdjacent,
        8..=39 => Primitive::Patch((input - 7) as u8),
        _ => return Err(Broken("no such input primitive")),
    };
    let output = match output {
        1 => Topology::Points,
        3 => Topology::LineStrip,
        5 => Topology::TriangleStrip,
        _ => return Err(Broken("no such output topology")),
    };
    Ok(Shape::Geometry { input, output, most, instances })
}

/// All that is not a hull shader.
pub fn single(p: &Program, places: &Places) -> Result<Front> {
    let stage = p.code().stage;
    let d = &p.declared;
    let mut b = Builder::new(stage);
    match stage {
        Stage::Pixel => {
            if d.flags & flags::EARLY_DEPTH != 0 {
                b.early();
            }
            if p.facts().needs & needs::SAMPLE_RATE != 0 {
                b.per_sample();
            }
        }
        Stage::Compute => b.group(d.group, d.shared_bytes),
        Stage::Geometry => b.shape(geometry(p)?),
        Stage::Domain => b.shape(Shape::Domain { domain: domain(p)?, count: points(d.hull[0])?, points: slots(&p.links.inputs) }),
        _ => {}
    }
    let mut body = Body::new(p, places, Half::Points);
    body.nodes(&mut b, main_part(p))?;
    let data = body.uses_data;
    Ok(Front { shader: end(body, b)?, patch: None, data: constants(p, data)? })
}

fn end(body: Body, mut b: Builder) -> Result<Shader> {
    b.scratch(body.scratch);
    b.finish().map_err(wrong)
}

fn constants(p: &Program, used: bool) -> Result<Vec<u32>> {
    match &p.declared.constants {
        words if used && words.len() > limit::DATA => Err(Large("too many constants")),
        words if used => Ok(words.clone()),
        _ => Ok(Vec::new()),
    }
}

/// A hull shader: what makes the control points, and what runs once a patch.
pub fn hull(p: &Program, places: &Places) -> Result<Front> {
    let [input, output, ..] = p.declared.hull;
    let (input, output) = (points(input)?, points(output)?);

    let mut b = Builder::new(Stage::Hull);
    b.shape(Shape::Hull { input, output, tess: tess(p)? });
    let mut body = Body::new(p, places, Half::Points);
    match p.tree.part(Part::Main) {
        Some(nodes) => body.nodes(&mut b, nodes)?,
        None => body.pass(&mut b)?,
    }
    let mut data = body.uses_data;
    let shader = end(body, b)?;

    let mut b = Builder::new(Stage::Hull);
    b.shape(Shape::Patch { input, output, points: slots(&p.links.outputs[0]) });
    let mut body = Body::new(p, places, Half::Patch);
    for (part, nodes) in &p.tree.parts {
        let (Part::Fork(times) | Part::Join(times)) = *part else { continue };
        for instance in 0..times {
            body.instance = instance;
            body.leavable(&mut b, nodes)?;
        }
    }
    data |= body.uses_data;
    Ok(Front { shader, patch: Some(end(body, b)?), data: constants(p, data)? })
}

impl Body<'_> {
    /// Without a phase for them the control points go through as they are.
    fn pass(&mut self, b: &mut Builder) -> Result<()> {
        let point = b.one(Op::System(SysValue::InvocationId));
        for register in 0..32 {
            for c in 0..4 {
                if self.p.links.outputs[0].at(register, c).is_some() {
                    let v = self.input(b, File::Input, Some(point), register, c)?;
                    self.output(b, register, c, v)?;
                }
            }
        }
        Ok(())
    }

    /// One component of a pixel's input at another place; what is not
    /// interpolated is the same everywhere.
    fn interpolated(&mut self, b: &mut Builder, file: File, register: u32, c: usize, at: At) -> Result<Raw> {
        match self.p.links.inputs.at(register, c) {
            Some(Spot::Slot { slot, component, kind, system }) if file == File::Input && kind != Interpolate::Flat => {
                b.declare(slot, 1 << component, kind, system);
                Ok(Raw::Float(b.op_as(Type::F32, 1, Op::InputAt { slot, component, at })[0]))
            }
            _ => self.input(b, file, None, register, c),
        }
    }

    /// An input taken elsewhere than its declaration says.
    fn evaluate(&mut self, b: &mut Builder, i: &Inst, at: impl Fn(&mut Builder, Option<&Source>) -> At) -> Result<()> {
        let (to, from) = (&i.operands[0], &i.operands[1]);
        let by = i.operands.get(2).map(|o| self.source(b, o, 3)).transpose()?;
        let register = self.index_of(b, from, 0)?;
        let mut out: Four = [None; 4];
        for c in components(to.mask()) {
            let (taken, at) = (from.component(c), at(b, by.as_ref()));
            let v = match register {
                value::At::Known(r) => self.interpolated(b, from.file, r, taken, at)?,
                value::At::Found(v) => {
                    let (first, count) = self.reach(from.file, from.index[0].base);
                    self.room(b, count.saturating_mul(4))?;
                    let mut found = b.i32(0);
                    for r in first..first + count {
                        if self.p.links.inputs.at(r, taken).is_none() {
                            continue;
                        }
                        let x = self.interpolated(b, from.file, r, taken, at)?.int(b);
                        let n = b.i32(r as i32);
                        let here = b.cmp(Cmp::Eq, v, n);
                        found = b.select(here, x, found);
                    }
                    Raw::Int(found)
                }
            };
            out[c] = Some(if from.absolute || from.negate {
                let v = v.float(b);
                let v = if from.absolute { b.un(Un::Abs, v) } else { v };
                Raw::Float(if from.negate { b.un(Un::Neg, v) } else { v })
            } else {
                v
            });
        }
        self.finish(b, i, to, out)
    }

    /// Whether the instruction was one of these.
    pub fn special(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        use Opcode::*;
        match i.op {
            Discard => {
                let on = self.condition(b, i)?;
                b.op(0, Op::Discard(on));
            }
            Emit | Cut | EmitThenCut | EmitStream | CutStream | EmitThenCutStream => {
                let stream = i.operands.first().map_or(Ok(0), stream_of)?;
                if !matches!(i.op, Cut | CutStream) {
                    b.op(0, Op::Emit(stream));
                }
                if !matches!(i.op, Emit | EmitStream) {
                    b.op(0, Op::Cut(stream));
                }
            }
            EvalCentroid => self.evaluate(b, i, |_, _| At::Centroid)?,
            EvalSampleIndex => self.evaluate(b, i, |b, s| At::Sample(s.map_or(Raw::Word(0), |s| s.raw(0)).int(b)))?,
            EvalSnapped => self.evaluate(b, i, |b, s| {
                // Four bits of each count, one the sign.
                let (first, width) = (b.i32(0), b.i32(4));
                let [x, y] = [0, 1].map(|c| {
                    let v = s.map_or(first, |s| s.int(b, c));
                    b.tri(Tri::Bits, v, first, width)
                });
                At::Offset(x, y)
            })?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

