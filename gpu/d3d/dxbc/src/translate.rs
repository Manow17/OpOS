//! A program into the form.
//!
//! * here: blocks, loops, switches and calls; `value.rs`: reading and writing
//!   operands; `arith.rs`: arithmetic; `memory.rs`: views, buffers, atomics;
//!   `texture.rs`: textures; `stage.rs`: what each kind of shader is.
//!
//! The form's `Break` and `Continue` belong to the innermost loop, Direct3D's
//! `break` also to a `switch`, and a `ret` leaves a subroutine. So a switch or a
//! subroutine that is left from its middle becomes a loop that runs once, and
//! who leaves more than one of them says how far in a variable.

mod arith;
mod memory;
mod stage;
mod texture;
mod value;

use crate::program::Program;
use crate::token::{File, Inst, Operand, Token};
use crate::tree::{Case, DEPTH, Node, Part, label};
use crate::{Opcode, tree};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::RefCell;
use opos_gputypes::front::Refused::{self, Broken, Large};
use opos_gputypes::front::{Front, Places};
use opos_gputypes::shader::Stage;
use opos_shader::{Bin, Builder, Cmp, Op, Type, Un, Value, Var};

type Result<T> = core::result::Result<T, Refused>;

/// Values made at most, counting those that calls and phases repeat and the
/// choices that an index makes many of. The rest is as long as the bytecode.
const MOST: u32 = 1 << 18;

/// Which of a hull shader's two programs is written; other shaders have one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    Points,
    Patch,
}

/// A loop of the form, and what it stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Loop,
    /// A switch or a subroutine: runs once.
    Switch,
    Call,
}

#[derive(Clone, Copy)]
enum Array {
    /// Each component a variable: every index is known.
    Variables,
    /// From this byte of the scratch on.
    Scratch(u32),
}

struct Body<'a> {
    p: &'a Program,
    places: &'a Places<'a>,
    half: Half,
    /// By file, register and component. A patch's constants are kept as they
    /// are written, for the phases that read them again.
    kept: BTreeMap<(File, u32, u32, u8), Var>,
    arrays: BTreeMap<u32, Array>,
    scratch: u32,
    reads_patch: bool,
    uses_data: bool,
    frames: Vec<Frame>,
    /// The way a lane is on: the number of a frame times two, plus one; one more
    /// if that loop goes on. 0: none.
    leaving: Option<Var>,
    /// Ways that were taken: a frame's number, and whether it goes on.
    ways: Vec<(usize, bool)>,
    depth: usize,
    calls: Vec<u32>,
    instance: u32,
    wrong: Option<Refused>,
}

/// Every operand, also those in indices.
fn operands(o: &Operand, f: &mut dyn FnMut(&Operand)) {
    f(o);
    o.index.iter().filter_map(|i| i.plus.as_deref()).for_each(|p| operands(p, f));
}

impl<'a> Body<'a> {
    fn new(p: &'a Program, places: &'a Places<'a>, half: Half) -> Body<'a> {
        let mut by_index = Vec::new();
        let mut reads_patch = false;
        for t in &p.code().tokens {
            if let Token::Do(i) = t {
                i.operands.iter().for_each(|o| {
                    operands(o, &mut |o| match (o.file, &o.index[..]) {
                        (File::IndexableTemp, [id, at]) if at.plus.is_some() => by_index.push(id.base),
                        (File::PatchConstant, _) => reads_patch = true,
                        _ => {}
                    })
                });
            }
        }
        let mut scratch = 0;
        let arrays = p.declared.arrays.iter().map(|(&id, &size)| {
            let at = scratch;
            if !by_index.contains(&id) {
                return (id, Array::Variables);
            }
            scratch += size * 16;
            (id, Array::Scratch(at))
        });
        let arrays = arrays.collect();
        Body { p, places, half, kept: BTreeMap::new(), arrays, scratch, reads_patch, uses_data: false, frames: Vec::new(), leaving: None, ways: Vec::new(), depth: 0, calls: Vec::new(), instance: 0, wrong: None }
    }

    fn stage(&self) -> Stage {
        self.p.code().stage
    }

    fn keep(&mut self, b: &mut Builder, file: File, id: u32, register: u32, component: usize) -> Var {
        *self.kept.entry((file, id, register, component as u8)).or_insert_with(|| b.var(Type::I32))
    }

    /// Whether there may be `n` more values. They are numbered, so a new one
    /// tells how many there are.
    fn room(&self, b: &mut Builder, n: u32) -> Result<()> {
        let made = b.i32(0).0;
        if made.saturating_add(n) > MOST { Err(Large("too many instructions")) } else { Ok(()) }
    }

    /// Runs `f` in a new block; its mistake is kept for whoever opened it.
    fn inner(&mut self, b: &mut Builder, f: impl FnOnce(&mut Self, &mut Builder) -> Result<()>) {
        if self.wrong.is_some() {
            return;
        }
        self.depth += 1;
        let done = if self.depth > DEPTH { Err(Large("blocks nest too deep")) } else { f(self, b) };
        self.depth -= 1;
        self.wrong = done.err();
    }

    fn done(&mut self) -> Result<()> {
        self.wrong.take().map_or(Ok(()), Err)
    }

    fn when(&mut self, b: &mut Builder, on: Value, f: impl Fn(&mut Self, &mut Builder) -> Result<()>) -> Result<()> {
        b.when(on, &mut |b| self.inner(b, &f), None);
        self.done()
    }

    fn repeat(&mut self, b: &mut Builder, frame: Frame, f: impl Fn(&mut Self, &mut Builder) -> Result<()>) -> Result<()> {
        self.frames.push(frame);
        b.repeat(&mut |b| self.inner(b, &f));
        self.frames.pop();
        self.done()?;
        self.arrive(b)
    }

    /// Leaves the frames down to number `to`; `again`: that loop goes on.
    fn leave(&mut self, b: &mut Builder, to: usize, again: bool) {
        if to + 1 < self.frames.len() {
            let v = *self.leaving.get_or_insert_with(|| b.var(Type::I32));
            let way = b.i32((to * 2 + 1 + usize::from(again)) as i32);
            b.set(v, way);
            if !self.ways.contains(&(to, again)) {
                self.ways.push((to, again));
            }
        }
        b.op(0, if again && to + 1 == self.frames.len() { Op::Continue } else { Op::Break });
    }

    /// Behind a frame that closed: who only came through goes on from here.
    fn arrive(&mut self, b: &mut Builder) -> Result<()> {
        let Some(v) = self.leaving else { return Ok(()) };
        // Ways to a frame that is closed have ended there.
        let open = self.frames.len();
        self.ways.retain(|w| w.0 < open);
        for (to, again) in self.ways.clone() {
            let at = b.get(v);
            let way = b.i32((to * 2 + 1 + usize::from(again)) as i32);
            let on = b.cmp(Cmp::Eq, at, way);
            let here = to + 1 == open;
            self.when(b, on, |_, b| {
                if here {
                    let none = b.i32(0);
                    b.set(v, none);
                }
                b.op(0, if here && again { Op::Continue } else { Op::Break });
                Ok(())
            })?;
        }
        Ok(())
    }

    /// `break`, `continue` or `ret`.
    fn jump(&mut self, b: &mut Builder, op: Opcode) -> Result<()> {
        let found = match op {
            Opcode::Ret | Opcode::RetC => {
                let Some(call) = self.frames.iter().rposition(|f| *f == Frame::Call) else {
                    b.op(0, Op::Return);
                    return Ok(());
                };
                Some(call)
            }
            Opcode::Continue | Opcode::ContinueC => self.frames.iter().rposition(|f| *f == Frame::Loop),
            _ => self.frames.len().checked_sub(1).filter(|&k| self.frames[k] != Frame::Call),
        };
        let to = found.ok_or(Broken("a break or continue outside of a loop"))?;
        self.leave(b, to, matches!(op, Opcode::Continue | Opcode::ContinueC));
        Ok(())
    }

    /// Whether an instruction's condition holds.
    fn condition(&mut self, b: &mut Builder, i: &Inst) -> Result<Value> {
        let v = self.source(b, &i.operands[0], 1)?.int(b, 0);
        let zero = b.i32(0);
        Ok(b.cmp(if i.nonzero() { Cmp::Ne } else { Cmp::Eq }, v, zero))
    }

    fn nodes(&mut self, b: &mut Builder, nodes: &[Node]) -> Result<()> {
        self.room(b, 0)?;
        for n in nodes {
            match n {
                Node::Do(i) => match i.op {
                    Opcode::Break | Opcode::Continue | Opcode::Ret => return self.jump(b, i.op), // nothing behind it runs
                    Opcode::BreakC | Opcode::ContinueC | Opcode::RetC => {
                        let on = self.condition(b, i)?;
                        self.when(b, on, |t, b| t.jump(b, i.op))?;
                    }
                    Opcode::Call => self.call(b, label(i)?)?,
                    Opcode::CallC => {
                        let on = self.condition(b, i)?;
                        let to = label(i)?;
                        self.when(b, on, |t, b| t.call(b, to))?;
                    }
                    _ => self.inst(b, i)?,
                },
                Node::If { on, then, other } => {
                    let on = self.condition(b, on)?;
                    let t = RefCell::new(&mut *self);
                    let mut other_block = |b: &mut Builder| t.borrow_mut().inner(b, |t, b| t.nodes(b, other));
                    let other_block: Option<&mut dyn FnMut(&mut Builder)> = if other.is_empty() { None } else { Some(&mut other_block) };
                    b.when(on, &mut |b| t.borrow_mut().inner(b, |t, b| t.nodes(b, then)), other_block);
                    self.done()?;
                }
                Node::Loop(body) => self.repeat(b, Frame::Loop, |t, b| t.nodes(b, body))?,
                Node::Switch { on, cases } => self.switch(b, on, cases)?,
            }
        }
        Ok(())
    }

    /// Writes a subroutine where it is called.
    fn call(&mut self, b: &mut Builder, label: u32) -> Result<()> {
        if self.calls.contains(&label) {
            return Err(Broken("a subroutine calls itself"));
        }
        let p = self.p;
        let nodes = p.tree.part(Part::Function(label)).ok_or(Broken("a call of a label that is not there"))?;
        self.calls.push(label);
        self.leavable(b, nodes)?;
        self.calls.pop();
        Ok(())
    }

    /// Instructions that a `ret` ends without ending the shader.
    fn leavable(&mut self, b: &mut Builder, nodes: &[Node]) -> Result<()> {
        let nodes = without_last(nodes, Opcode::Ret);
        if !any(nodes, &|n| matches!(n, Node::Do(i) if matches!(i.op, Opcode::Ret | Opcode::RetC)), true) {
            // What is around it is out of its reach.
            return self.nodes(b, nodes);
        }
        self.repeat(b, Frame::Call, |t, b| {
            t.nodes(b, nodes)?;
            t.end(b, nodes);
            Ok(())
        })
    }

    /// Ends a loop that runs once, unless its last instruction did.
    fn end(&mut self, b: &mut Builder, nodes: &[Node]) {
        if !ends(nodes) {
            b.op(0, Op::Break);
        }
    }

    /// Groups with instructions do not fall into the next: Microsoft's compiler
    /// refuses that, and WARP ends them at the next label.
    fn switch(&mut self, b: &mut Builder, on: &Inst, cases: &[Case]) -> Result<()> {
        let value = self.source(b, &on.operands[0], 1)?.int(b, 0);
        // Whether each group is entered from the top.
        let mut enter = Vec::with_capacity(cases.len());
        let mut some = None;
        for c in cases {
            let mut any = None;
            for &v in &c.values {
                let v = b.i32(v as i32);
                let same = b.cmp(Cmp::Eq, value, v);
                any = Some(any.map_or(same, |a| b.bin(Bin::Or, a, same)));
            }
            some = match (some, any) {
                (Some(a), Some(c)) => Some(b.bin(Bin::Or, a, c)),
                (a, c) => a.or(c),
            };
            enter.push(any);
        }
        for (e, c) in enter.iter_mut().zip(cases) {
            if c.default {
                *e = Some(match some {
                    Some(s) => {
                        let none = b.un(Un::Not, s);
                        e.map_or(none, |e| b.bin(Bin::Or, e, none))
                    }
                    None => b.bool(true),
                });
            }
        }
        let own_break = |n: &Node| matches!(n, Node::Do(i) if matches!(i.op, Opcode::Break | Opcode::BreakC));
        let bodies = cases.iter().map(|c| without_last(&c.body, Opcode::Break));
        let groups: Vec<(Value, &[Node])> = enter.into_iter().zip(bodies).filter_map(|(on, body)| Some((on?, body))).collect();
        if !groups.iter().any(|(_, body)| any(body, &own_break, false)) {
            return groups.iter().try_for_each(|&(on, body)| self.when(b, on, |t, b| t.nodes(b, body)));
        }
        self.repeat(b, Frame::Switch, |t, b| {
            groups.iter().try_for_each(|&(on, body)| t.when(b, on, |t, b| t.nodes(b, body)))?;
            b.op(0, Op::Break);
            Ok(())
        })
    }

    fn inst(&mut self, b: &mut Builder, i: &Inst) -> Result<()> {
        if self.arith(b, i)? || self.memory(b, i)? || self.texture(b, i)? || self.special(b, i)? {
            return Ok(());
        }
        Err(Refused::Unsupported(match i.op {
            Opcode::InterfaceCall => "class linkage",
            Opcode::Abort => "abort",
            _ => i.op.name(),
        }))
    }
}

/// Without an instruction at the end that only says that this is the end.
fn without_last(nodes: &[Node], op: Opcode) -> &[Node] {
    match nodes {
        [rest @ .., Node::Do(i)] if i.op == op => rest,
        _ => nodes,
    }
}

/// Whether nothing runs on behind these.
fn ends(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| matches!(n, Node::Do(i) if matches!(i.op, Opcode::Break | Opcode::Continue | Opcode::Ret)))
}

/// Whether there is such a node, also in ifs, and if `deep` also in loops and
/// switches.
fn any(nodes: &[Node], f: &dyn Fn(&Node) -> bool, deep: bool) -> bool {
    nodes.iter().any(|n| {
        f(n) || match n {
            Node::Do(_) => false,
            Node::If { then, other, .. } => any(then, f, deep) || any(other, f, deep),
            Node::Loop(body) => deep && any(body, f, deep),
            Node::Switch { cases, .. } => deep && cases.iter().any(|c| any(&c.body, f, deep)),
        }
    })
}

pub fn translate(p: &Program, places: &Places) -> Result<Front> {
    if p.code().stage == Stage::Hull { stage::hull(p, places) } else { stage::single(p, places) }
}

/// The whole of a shader without phases.
fn main_part(p: &Program) -> &[tree::Node] {
    p.tree.part(Part::Main).unwrap_or(&[])
}
