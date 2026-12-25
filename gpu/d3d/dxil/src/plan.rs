//! One function made ready to be written: its calls written into it, its
//! blocks nested, and which of its values must outlive their block.

use crate::flow::{self, Node, Source, Structure};
use crate::inline;
use crate::module::{Body, Inst, Module, ValueId};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::front::Refused;

pub struct Plan {
    pub body: Body,
    pub shape: Structure,
    /// By the function's own values: read where the form does not see it, so a
    /// variable carries it.
    pub kept: Vec<bool>,
}

impl Plan {
    pub fn new(m: &Module, function: u32) -> Result<Plan, Refused> {
        let body = inline::flat(m, function)?;
        let targets: Vec<Vec<u32>> = body.blocks.iter().map(|b| b.last().map_or(Vec::new(), |s| s.inst.targets())).collect();
        let bare: Vec<bool> = body.blocks.iter().map(|b| matches!(&b[..], [s] if matches!(s.inst, Inst::Return(_) | Inst::Unreachable))).collect();
        let shape = flow::structure(&targets, &bare).map_err(|_| Refused::Large("blocks inside blocks"))?;
        let own = body.values.len();
        let mut walk = Walk { body: &body, base: m.values.len() as u32, seen: vec![false; own], kept: vec![false; own], log: Vec::new(), left: 1 << 26 };
        walk.nodes(&shape.nodes)?;
        let kept = walk.kept;
        Ok(Plan { body, shape, kept })
    }
}

/// Goes through the nodes as the translation will, and sees the same values.
struct Walk<'a> {
    body: &'a Body,
    base: u32,
    seen: Vec<bool>,
    kept: Vec<bool>,
    log: Vec<usize>, // what was seen, to be forgotten when its block ends
    left: u32,
}

impl Walk<'_> {
    fn uses(&mut self, v: ValueId) {
        if let Some(own) = v.checked_sub(self.base)
            && !self.seen[own as usize]
        {
            self.kept[own as usize] = true;
        }
    }

    fn nodes(&mut self, nodes: &[Node]) -> Result<(), Refused> {
        for n in nodes {
            match n {
                Node::Block(b) => {
                    for step in &self.body.blocks[*b as usize] {
                        step.inst.uses(&mut |v| self.uses(v));
                        if let Some(v) = step.gives {
                            let own = (v - self.base) as usize;
                            self.seen[own] = true;
                            self.log.push(own);
                        }
                    }
                }
                Node::Enter { from, to } => {
                    for v in entering(&self.body, *from, *to, &mut self.left)? {
                        self.uses(v.1);
                    }
                }
                Node::Choose(source, arms) => {
                    if let Source::Block(b) = source
                        && let Some(s) = self.body.blocks[*b as usize].last()
                    {
                        s.inst.uses(&mut |v| self.uses(v));
                    }
                    arms.iter().try_for_each(|a| self.scope(a))?;
                }
                Node::Loop(body) | Node::When(_, body) => self.scope(body)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn scope(&mut self, nodes: &[Node]) -> Result<(), Refused> {
        let mark = self.log.len();
        self.nodes(nodes)?;
        for own in self.log.drain(mark..) {
            self.seen[own] = false;
        }
        Ok(())
    }
}

/// The phis of `to`, and what each is when it follows `from`. `left`: how much
/// may still be searched.
pub fn entering(body: &Body, from: u32, to: u32, left: &mut u32) -> Result<Vec<(ValueId, ValueId)>, Refused> {
    let mut out = Vec::new();
    for step in &body.blocks[to as usize] {
        let Inst::Phi(list) = &step.inst else { break };
        *left = left.checked_sub(list.len() as u32 + 1).ok_or(Refused::Large("too many ways between blocks"))?;
        if let (Some(phi), Some(&(v, _))) = (step.gives, list.iter().find(|e| e.1 == from)) {
            out.push((phi, v));
        }
    }
    Ok(out)
}
