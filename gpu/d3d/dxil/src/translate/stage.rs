//! What a stage takes in and gives out: slots, system values, the points of
//! patches and the vertices of primitives.

use super::*;
use crate::facts::{Element, semantic};
use opos_gputypes::front::needs;
use opos_shader::check::SLOTS;

/// Where an element is read.
#[derive(Clone, Copy)]
enum From {
    Slot,
    Vertex(Value),
    Point(Value),
    At(At),
}

/// Which slots of the shader.
#[derive(Clone, Copy)]
enum List {
    Inputs,
    Outputs,
    Points,
}

impl<'a> Cx<'a> {
    /// What the shader says of itself.
    pub fn header(&mut self) {
        let (entry, s) = (self.entry, &mut self.e.shader);
        s.shape = if self.patch { entry.patch_shape.clone() } else { entry.shape.clone() };
        s.group = entry.facts.group;
        if s.stage == Stage::Pixel {
            s.early = entry.facts.needs & needs::EARLY != 0;
            s.per_sample = entry.facts.needs & needs::SAMPLE_RATE != 0;
        }
    }

    fn declare(&mut self, list: List, slot: u32, component: u32, e: &Element) -> Result<()> {
        let s = &mut self.e.shader;
        let interpolated = s.stage == Stage::Pixel && matches!(list, List::Inputs);
        let slots = match list {
            List::Inputs => &mut s.inputs,
            List::Outputs => &mut s.outputs,
            List::Points => match &mut s.shape {
                Shape::Patch { points, .. } | Shape::Domain { points, .. } => points,
                _ => return broken("only a patch and a domain shader see control points"),
            },
        };
        let kind = match e.interpolation {
            _ if !interpolated => Interpolate::Smooth,
            1 => Interpolate::Flat,
            3 => Interpolate::Centroid,
            4 => Interpolate::Linear,
            5 => Interpolate::LinearCentroid,
            6 => Interpolate::Sample,
            7 => Interpolate::LinearSample,
            _ if matches!(e.component, 1..=7) => Interpolate::Flat,
            _ => Interpolate::Smooth,
        };
        if slot as usize >= SLOTS * 4 || component > 3 {
            return broken("no such register");
        }
        let none = Io { mask: 0, kind: Interpolate::Smooth, system: None };
        if slots.len() <= slot as usize {
            slots.resize(slot as usize + 1, none);
        }
        let io = &mut slots[slot as usize];
        if io.mask != 0 && (io.kind, io.system) != (kind, e.system()) {
            return lacks("two ways to interpolate one register");
        }
        *io = Io { mask: io.mask | 1 << component, kind, system: e.system() };
        Ok(())
    }

    /// The element that arguments 1 to 3 name, and its row and column.
    fn element(&mut self, list: &'a [Element], args: &[ValueId]) -> Result<(&'a Element, Value, u32)> {
        let id = self.number(self.arg(args, 1)?).ok_or(Refused::Broken("an element of a signature that is not constant"))?;
        let e = list.iter().find(|e| u64::from(e.id) == id).ok_or(Refused::Broken("no such element of a signature"))?;
        let row = self.typed(self.arg(args, 2)?, Num::Int(32))?;
        let column = self.number(self.arg(args, 3)?).filter(|&c| c < e.columns.into()).ok_or(Refused::Broken("no such column of an element"))? as u32;
        if self.e.known(row).is_some_and(|r| r >= e.rows.into()) {
            return broken("no such row of an element");
        }
        Ok((e, row, column))
    }

    /// Reads an element, a row that the shader chooses too.
    fn read(&mut self, e: &Element, row: Value, column: u32, from: From, num: Num) -> Result<Value> {
        if let Some(r) = self.e.known(row) {
            return self.read_row(e, r as u32, column, from, num);
        }
        let rows = (0..e.rows).map(|r| self.read_row(e, r, column, from, num)).collect::<Result<Vec<_>>>()?;
        let mut got = rows[0];
        for (r, &v) in rows.iter().enumerate().skip(1) {
            let is = self.is(Cmp::Eq, row, r as u32);
            got = self.e.select(is, v, got);
        }
        Ok(got)
    }

    fn read_row(&mut self, e: &Element, row: u32, column: u32, from: From, num: Num) -> Result<Value> {
        let Some((slot, component)) = e.place(row, column) else { return broken("an element without a register") };
        let float = num.float();
        let t = if float { Type::F32 } else { Type::I32 };
        if num.form() != t && num != Num::Bool {
            return lacks("a 64-bit value between stages");
        }
        let v = match from {
            From::Slot => {
                self.declare(List::Inputs, slot, component, e)?;
                self.e.input(t, slot, component)
            }
            From::Vertex(vertex) => {
                self.declare(List::Inputs, slot, component, e)?;
                self.e.make(t, 1, Op::InputOf { vertex, slot, component })
            }
            From::Point(point) => {
                self.declare(List::Points, slot, component, e)?;
                self.e.make(t, 1, Op::PointOf { point, slot, component })
            }
            From::At(at) => {
                self.declare(List::Inputs, slot, component, e)?;
                self.e.make(t, 1, Op::InputAt { slot, component, at })
            }
        };
        Ok(match num {
            Num::Half => self.round(num, v),
            Num::Float => v,
            _ => self.from_words(num, &[v]),
        })
    }

    pub fn load_input(&mut self, args: &[ValueId], num: Num) -> Result<Value> {
        let (e, row, column) = self.element(&self.entry.inputs, args)?;
        let vertex = |cx: &mut Self| cx.typed(cx.arg(args, 4)?, Num::Int(32));
        match self.e.shader.stage {
            Stage::Vertex => match e.kind {
                semantic::VERTEX_ID => return Ok(self.e.system(Type::I32, SysValue::VertexId)),
                semantic::INSTANCE_ID => return Ok(self.e.system(Type::I32, SysValue::InstanceId)),
                _ => {}
            },
            Stage::Pixel => {
                let position = [SysValue::PositionX, SysValue::PositionY, SysValue::PositionZ, SysValue::PositionW];
                let v = match e.kind {
                    semantic::POSITION => self.e.system(Type::F32, position[column as usize]),
                    semantic::PRIMITIVE_ID => self.e.system(Type::I32, SysValue::PrimitiveId),
                    semantic::SAMPLE_INDEX => self.e.system(Type::I32, SysValue::SampleIndex),
                    semantic::FRONT_FACE => {
                        let front = self.e.system(Type::Bool, SysValue::FrontFace);
                        self.e.convert(Conv::BoolToInt, Type::I32, front)
                    }
                    semantic::COVERAGE => self.e.system(Type::I32, SysValue::Coverage),
                    semantic::INNER_COVERAGE => return lacks("the inner coverage"),
                    semantic::SHADING_RATE => return lacks("variable rate shading"),
                    semantic::CULL_PRIMITIVE => return lacks("mesh shaders"),
                    _ => return self.read(e, row, column, From::Slot, num),
                };
                return Ok(if num == Num::Half { self.round(num, v) } else { v });
            }
            Stage::Geometry | Stage::Hull => {
                let vertex = vertex(self)?;
                return self.read(e, row, column, From::Vertex(vertex), num);
            }
            Stage::Domain => {
                let point = vertex(self)?;
                return self.read(e, row, column, From::Point(point), num);
            }
            Stage::Compute => return broken("a compute shader has no slots"),
        }
        self.read(e, row, column, From::Slot, num)
    }

    /// Of a point that the hull shader made, in the patch's part of it.
    pub fn load_point(&mut self, args: &[ValueId], num: Num) -> Result<Value> {
        let (e, row, column) = self.element(&self.entry.outputs, args)?;
        let point = self.typed(self.arg(args, 4)?, Num::Int(32))?;
        self.read(e, row, column, From::Point(point), num)
    }

    pub fn load_patch(&mut self, args: &[ValueId], num: Num) -> Result<Value> {
        if self.e.shader.stage != Stage::Domain {
            return lacks("a patch's constants read where they are made");
        }
        let (e, row, column) = self.element(&self.entry.constants, args)?;
        self.read(e, row, column, From::Slot, num)
    }

    /// An attribute interpolated elsewhere than the shader runs.
    pub fn load_at(&mut self, args: &[ValueId], num: Num, at: At) -> Result<Value> {
        if self.e.shader.stage != Stage::Pixel {
            return broken("only a pixel shader interpolates");
        }
        let (e, row, column) = self.element(&self.entry.inputs, args)?;
        if e.kind == semantic::POSITION {
            return lacks("the position at another place");
        }
        self.read(e, row, column, From::At(at), num)
    }

    /// An offset from the pixel's middle: sixteenths, in four bits.
    pub fn snapped(&mut self, args: &[ValueId]) -> Result<At> {
        let mut offset = [Value(0); 2];
        for (k, to) in offset.iter_mut().enumerate() {
            let v = self.typed(self.arg(args, 4 + k)?, Num::Int(32))?;
            let (first, width) = (self.e.int(0), self.e.int(4));
            *to = self.e.tri(Tri::Bits, v, first, width);
        }
        Ok(At::Offset(offset[0], offset[1]))
    }

    /// The attribute of one of a triangle's corners.
    pub fn at_vertex(&mut self, args: &[ValueId], num: Num) -> Result<Value> {
        let which = self.arg(args, 4)?;
        if let Some(n) = self.number(which) {
            return self.load_at(args, num, At::Vertex(n.min(3) as u8));
        }
        let which = self.one(which)?;
        let corners = [0, 1, 2].map(|n| self.load_at(args, num, At::Vertex(n)));
        let mut got = corners[0]?;
        for (n, corner) in corners.into_iter().enumerate().skip(1) {
            let is = self.is(Cmp::Eq, which, n as u32);
            got = self.e.select(is, corner?, got);
        }
        Ok(got)
    }

    pub fn store_output(&mut self, args: &[ValueId], patch: bool) -> Result<()> {
        if patch != self.patch {
            return broken("a hull shader's parts give out each other's values");
        }
        let (e, row, column) = self.element(if patch { &self.entry.constants } else { &self.entry.outputs }, args)?;
        let v = self.arg(args, 4)?;
        if self.undefined(v) {
            return Ok(());
        }
        let num = self.num_of(v)?;
        let v = self.one(v)?;
        let value = match num {
            Num::Half | Num::Float | Num::Int(32) => v,
            Num::Bool => self.e.convert(Conv::BoolToInt, Type::I32, v),
            // As wide as the register: the element says how.
            Num::Int(bits @ (8 | 16)) => if e.component == 2 { self.signed(v, bits) } else { v },
            _ => return lacks("a 64-bit value between stages"),
        };
        match e.kind {
            semantic::SHADING_RATE => return lacks("variable rate shading"),
            semantic::CULL_PRIMITIVE => return lacks("mesh shaders"),
            _ => {}
        }
        let rows = match self.e.known(row) {
            Some(r) => r as u32..r as u32 + 1,
            None => 0..e.rows,
        };
        for r in rows {
            let Some((slot, component)) = e.place(r, column) else { return broken("an element without a register") };
            self.declare(List::Outputs, slot, component, e)?;
            let op = Op::Output { slot, component, value };
            if self.e.known(row).is_some() {
                self.e.act(op);
            } else {
                let is = self.is(Cmp::Eq, row, r);
                self.e.open();
                self.e.act(op);
                self.e.when(is);
            }
        }
        Ok(())
    }

    pub fn stream(&mut self, args: &[ValueId], emit: bool, cut: bool) -> Result<()> {
        let stream = self.number(self.arg(args, 1)?).filter(|&s| s < 4).ok_or(Refused::Broken("no such stream"))? as u8;
        if emit {
            self.e.act(Op::Emit(stream));
        }
        if cut {
            self.e.act(Op::Cut(stream));
        }
        Ok(())
    }

    /// One of three numbers, by a constant.
    fn axis(&self, args: &[ValueId], of: [SysValue; 3]) -> Result<SysValue> {
        self.number(self.arg(args, 1)?).and_then(|n| of.get(n as usize).copied()).ok_or(Refused::Broken("no such axis"))
    }

    /// A thread's place in its group.
    fn place(&mut self) -> [Value; 3] {
        let [x, y, z] = [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ].map(|v| self.e.system(Type::I32, v));
        if !self.folded {
            return [x, y, z];
        }
        // Four lanes in a row become a square, and these lie side by side.
        let width = self.e.shader.group[0];
        let rows = self.times(y, width);
        let lane = self.bin(Bin::Add, rows, x);
        let square = self.with(Bin::ShrU, lane, 2);
        let (over, across) = (self.with(Bin::DivU, square, width / 2), self.with(Bin::RemU, square, width / 2));
        let (right, down) = (self.with(Bin::And, lane, 1), self.with(Bin::ShrU, lane, 1));
        let down = self.with(Bin::And, down, 1);
        let (x, y) = (self.times(across, 2), self.times(over, 2));
        [self.bin(Bin::Or, x, right), self.bin(Bin::Or, y, down), z]
    }

    pub fn local(&mut self, args: &[ValueId]) -> Result<Value> {
        let axis = self.number(self.arg(args, 1)?).filter(|&n| n < 3).ok_or(Refused::Broken("no such axis"))?;
        Ok(self.place()[axis as usize])
    }

    pub fn group(&mut self, args: &[ValueId]) -> Result<Value> {
        let v = self.axis(args, [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ])?;
        Ok(self.e.system(Type::I32, v))
    }

    pub fn thread(&mut self, args: &[ValueId]) -> Result<Value> {
        let axis = self.number(self.arg(args, 1)?).unwrap_or(0) as usize % 3;
        let (group, local) = (self.group(args)?, self.local(args)?);
        let first = self.times(group, self.e.shader.group[axis]);
        Ok(self.bin(Bin::Add, first, local))
    }

    /// A thread's number in its group.
    pub fn local_index(&mut self) -> Value {
        let [x, y, _] = self.e.shader.group;
        let [a, b, c] = self.place();
        let rows = self.times(c, y);
        let rows = self.bin(Bin::Add, rows, b);
        let index = self.times(rows, x);
        self.bin(Bin::Add, index, a)
    }

    pub fn domain(&mut self, args: &[ValueId]) -> Result<Value> {
        let v = self.axis(args, [SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ])?;
        Ok(self.e.system(Type::F32, v))
    }
}
