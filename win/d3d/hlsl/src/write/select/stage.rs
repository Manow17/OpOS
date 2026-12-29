//! What comes from other stages and from the hardware, and what goes there.

use super::super::ins::{Arg, At, Reg, Src, To};
use super::super::signature::components;
use super::{Got, Select, Val};
use crate::Unit;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{File, Opcode};
use opos_gputypes::front::{Semantic, needs};
use opos_shader::{At as Taken, Inst, Op, Stage, SysValue, Value};

/// Registers that slots of the form stand for.
#[derive(Default)]
pub struct Slots {
    /// Slot, component; register, component there.
    inputs: Vec<(u32, u32, u32, u32)>,
    outputs: Vec<(u32, u32, u32, u32)>,
    points: Vec<(u32, u32, u32, u32)>,
    /// D3D_NAME's number of an input, its register and component.
    system: Vec<(u32, u32, u32)>,
}

/// Clip distances run on into the next slot.
fn lay(all: &[Semantic]) -> Vec<(u32, u32, u32, u32)> {
    let one = |s: &Semantic| components(s.mask).zip(s.slot * 4 + u32::from(s.at)..).map(|(c, at)| (at / 4, at % 4, s.register, c)).collect::<Vec<_>>();
    all.iter().filter(|s| s.slot != u32::MAX && s.register != u32::MAX).flat_map(one).collect()
}

fn find(all: &[(u32, u32, u32, u32)], slot: u32, component: u32) -> Got<(u32, u32)> {
    all.iter().find(|x| (x.0, x.1) == (slot, component)).map(|x| (x.2, x.3)).ok_or("a slot without a register")
}

impl Slots {
    pub fn of(u: &Unit, stage: Stage, patch: bool) -> Slots {
        let f = &u.facts;
        let (inputs, outputs, points) = match (stage, patch) {
            (Stage::Domain, _) => (&f.patch, &f.outputs, &f.inputs),
            (_, true) => (&f.inputs, &f.patch, &f.outputs),
            _ => (&f.inputs, &f.outputs, &f.inputs),
        };
        let system = f.inputs.iter().filter(|s| s.slot == u32::MAX && s.register != u32::MAX).flat_map(|s| components(s.mask).zip(0..).map(|(c, k)| (s.system * 4 + k, s.register, c))).collect();
        Slots { inputs: lay(inputs), outputs: lay(outputs), points: lay(points), system }
    }
}

impl Select<'_> {
    fn system(&self, v: SysValue) -> Got<Src> {
        use SysValue::*;
        let file = |f: File, c: u32| Ok(Src::reg(Reg::new(f, &[]), c));
        let register = |system: u32, c: u32| {
            let found = self.slots.system.iter().find(|s| s.0 == system * 4 + c).ok_or("a system value without a register")?;
            Ok(Src::reg(Reg::of(File::Input, found.1), found.2))
        };
        match v {
            GroupX | GroupY | GroupZ => file(File::ThreadGroupId, v as u32 - GroupX as u32),
            LocalX | LocalY | LocalZ => file(File::ThreadIdInGroup, v as u32 - LocalX as u32),
            DomainX | DomainY | DomainZ => file(File::DomainPoint, v as u32 - DomainX as u32),
            PositionX | PositionY | PositionZ | PositionW => register(1, v as u32 - PositionX as u32),
            VertexId => register(6, 0),
            InstanceId => register(8, 0),
            FrontFace => register(9, 0),
            SampleIndex => register(10, 0),
            PrimitiveId if self.shader.stage == Stage::Pixel => register(7, 0),
            PrimitiveId => file(File::PrimitiveId, 0),
            Coverage if self.unit.facts.inputs.iter().any(|s| s.name.eq_ignore_ascii_case("SV_InnerCoverage")) => file(File::InnerCoverage, 0),
            Coverage => file(File::InputCoverage, 0),
            InvocationId if self.shader.stage == Stage::Geometry => file(File::GsInstanceId, 0),
            InvocationId => file(File::OutputControlPointId, 0),
            LaneAlive | LaneIndex | LaneCount => Err("a system value that DXBC does not have"),
        }
    }

    /// One of a primitive's vertices.
    fn vertex(&mut self, to: Value, file: File, vertex: Value, (register, component): (u32, u32)) -> Got<()> {
        let at = self.index(vertex)?;
        let s = Src::reg(Reg::new(file, &[at, At { base: register, plus: None }]), component);
        // Where the vertex is looked up, its number may change later.
        let s = if at.plus.is_some() { self.moved(s) } else { s };
        self.put_one(to, s);
        Ok(())
    }

    fn output(&mut self, slot: u32, component: u32, value: Value) -> Got<()> {
        let s = self.signed(value)?;
        let (reg, c) = if self.shader.stage == Stage::Pixel && slot >= 8 {
            let file = match slot {
                8 if self.unit.facts.needs & needs::DEPTH_MORE != 0 => File::OutputDepthGe,
                8 if self.unit.facts.needs & needs::DEPTH_LESS != 0 => File::OutputDepthLe,
                8 => File::OutputDepth,
                9 => File::OutputCoverage,
                10 => File::OutputStencil,
                _ => return Err("an output that a pixel shader does not have"),
            };
            (Reg::new(file, &[]), 0)
        } else {
            let (register, c) = find(&self.slots.outputs, slot, component)?;
            (Reg::of(File::Output, register), c)
        };
        self.ins(Opcode::Mov, vec![To::Reg(reg, vec![c as u8])], vec![Arg::Each(vec![s])]);
        Ok(())
    }

    fn stream(&mut self, n: u8, [plain, named]: [Opcode; 2]) {
        self.halves_end();
        if self.model().0 < 5 {
            self.ins(plain, vec![], vec![]);
        } else {
            self.ins(named, vec![], vec![Arg::Whole(Reg::of(File::Stream, n.into()))]);
        }
    }

    /// Whether the operation was one of these.
    pub fn stage(&mut self, i: &Inst) -> Got<bool> {
        let to = i.first;
        match i.op {
            Op::System(v) => {
                let s = self.system(v)?;
                self.put_one(to, s);
            }
            Op::Input { slot, component } => {
                let (register, c) = find(&self.slots.inputs, slot, component)?;
                let file = if self.shader.stage == Stage::Domain { File::PatchConstant } else { File::Input };
                self.put(to, Val::One(Src::reg(Reg::of(file, register), c)), &[]);
            }
            Op::InputOf { vertex, slot, component } => {
                let from = find(&self.slots.inputs, slot, component)?;
                self.vertex(to, if self.patch { File::InputControlPoint } else { File::Input }, vertex, from)?;
            }
            Op::PointOf { point, slot, component } => {
                let from = find(&self.slots.points, slot, component)?;
                self.vertex(to, if self.patch { File::OutputControlPoint } else { File::InputControlPoint }, point, from)?;
            }
            Op::InputAt { slot, component, at } => {
                let (register, c) = find(&self.slots.inputs, slot, component)?;
                let mut from = vec![Arg::Each(vec![Src::reg(Reg::of(File::Input, register), c)])];
                let op = match at {
                    Taken::Centroid => Opcode::EvalCentroid,
                    Taken::Sample(n) => {
                        from.push(Arg::One(self.src(n)?));
                        Opcode::EvalSampleIndex
                    }
                    Taken::Offset(x, y) => {
                        from.push(Arg::Four(self.srcs(&[x, y])?));
                        Opcode::EvalSnapped
                    }
                    Taken::Vertex(_) => return Err("an input of one corner"),
                };
                let t = self.new();
                self.ins(op, vec![To::Temps(vec![t])], from);
                self.put_one(to, Src::temp(t));
            }
            Op::Output { slot, component, value } => self.output(slot, component, value)?,
            Op::Emit(n) => self.stream(n, [Opcode::Emit, Opcode::EmitStream]),
            Op::Cut(n) => self.stream(n, [Opcode::Cut, Opcode::CutStream]),
            Op::Slope { y, fine, value } => {
                use Opcode::*;
                let op = match (self.model().0 >= 5, y, fine) {
                    (true, false, false) => DerivRtxCoarse,
                    (true, false, true) => DerivRtxFine,
                    (true, true, false) => DerivRtyCoarse,
                    (true, true, true) => DerivRtyFine,
                    (false, false, _) => DerivRtx,
                    (false, true, _) => DerivRty,
                };
                let s = self.signed(value)?;
                let s = self.one(op, &[s]);
                self.put_one(to, s);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
