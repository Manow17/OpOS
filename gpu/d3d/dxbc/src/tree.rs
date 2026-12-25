//! The instructions as nested blocks. Built without recursion, and no deeper
//! than the form's own limit.

use crate::Opcode;
use crate::token::{Code, Declare, Inst, Token};
use alloc::vec::Vec;
use opos_gputypes::front::Refused::{self, Broken, Large};
use opos_gputypes::shader::Stage;

/// Blocks within blocks at most: the form's limit.
pub const DEPTH: usize = opos_shader::check::DEPTH;

#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    /// Anything without blocks, also `call`, `break` and the like.
    Do(Inst),
    If { on: Inst, then: Vec<Node>, other: Vec<Node> },
    Loop(Vec<Node>),
    Switch { on: Inst, cases: Vec<Case> },
}

/// Labels that stand together, and what follows them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Case {
    pub values: Vec<u32>,
    pub default: bool,
    pub body: Vec<Node>,
}

/// What a list of instructions belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// The shader; of a hull shader what runs for each point.
    Main,
    Fork(u32), // how often it runs
    Join(u32),
    Function(u32), // its label
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Tree {
    pub parts: Vec<(Part, Vec<Node>)>,
}

impl Tree {
    pub fn part(&self, part: Part) -> Option<&[Node]> {
        self.parts.iter().find(|p| p.0 == part).map(|p| &p.1[..])
    }
}

enum Open {
    If { on: Inst, then: Option<Vec<Node>> }, // `then` once `else` was seen
    Loop,
    Switch { on: Inst, cases: Vec<Case> },
}

struct Growing {
    parts: Vec<(Part, Vec<Node>)>,
    part: Part,
    open: Vec<(Open, Vec<Node>)>, // with the nodes before it
    nodes: Vec<Node>,
}

const UNCLOSED: Refused = Broken("a block is not closed");

impl Growing {
    fn finish(&mut self, next: Part) -> Result<(), Refused> {
        if !self.open.is_empty() {
            return Err(UNCLOSED);
        }
        if self.parts.iter().any(|p| p.0 == self.part && matches!(p.0, Part::Function(_))) {
            return Err(Broken("two functions have one label"));
        }
        let nodes = core::mem::take(&mut self.nodes);
        // Declarations stand before the first part: nothing is lost there.
        if self.part != Part::Main || !nodes.is_empty() {
            self.parts.push((self.part, nodes));
        }
        self.part = next;
        Ok(())
    }

    fn open(&mut self, what: Open) -> Result<(), Refused> {
        if self.open.len() == DEPTH {
            return Err(Large("blocks nest too deep"));
        }
        self.open.push((what, core::mem::take(&mut self.nodes)));
        Ok(())
    }

    /// Closes the innermost block; `nodes` holds its content until then.
    fn close(&mut self) -> Result<(Open, Vec<Node>), Refused> {
        let (what, before) = self.open.pop().ok_or(Broken("a block ends that did not begin"))?;
        Ok((what, core::mem::replace(&mut self.nodes, before)))
    }

    fn case(&mut self, value: Option<u32>) -> Result<(), Refused> {
        let Some((Open::Switch { cases, .. }, _)) = self.open.last_mut() else { return Err(Broken("a case outside of a switch")) };
        let body = core::mem::take(&mut self.nodes);
        match cases.last_mut() {
            Some(last) => last.body = body,
            None if !body.is_empty() => return Err(Broken("instructions before the first case")),
            None => {}
        }
        // A label right behind another belongs to it.
        if cases.last().is_none_or(|c| !c.body.is_empty()) {
            cases.push(Case::default());
        }
        let Some(last) = cases.last_mut() else { return Ok(()) };
        match value {
            Some(v) => last.values.push(v),
            None => last.default = true,
        }
        Ok(())
    }

    fn inst(&mut self, i: &Inst) -> Result<(), Refused> {
        match i.op {
            Opcode::Nop | Opcode::DebugBreak => {}
            Opcode::HsDecls | Opcode::HsControlPointPhase => self.finish(Part::Main)?,
            Opcode::HsForkPhase => self.finish(Part::Fork(1))?,
            Opcode::HsJoinPhase => self.finish(Part::Join(1))?,
            Opcode::Label => self.finish(Part::Function(label(i)?))?,
            Opcode::If => self.open(Open::If { on: i.clone(), then: None })?,
            Opcode::Loop => self.open(Open::Loop)?,
            Opcode::Switch => self.open(Open::Switch { on: i.clone(), cases: Vec::new() })?,
            Opcode::Else => match self.open.last_mut() {
                Some((Open::If { then: then @ None, .. }, _)) => *then = Some(core::mem::take(&mut self.nodes)),
                _ => return Err(Broken("an else without its if")),
            },
            Opcode::Case => {
                let [value] = i.operands[0].words[..] else { return Err(Broken("a case without a number")) };
                self.case(Some(value))?;
            }
            Opcode::Default => self.case(None)?,
            Opcode::EndIf => {
                let (Open::If { on, then }, last) = self.close()? else { return Err(UNCLOSED) };
                let (then, other) = match then {
                    Some(then) => (then, last),
                    None => (last, Vec::new()),
                };
                self.nodes.push(Node::If { on, then, other });
            }
            Opcode::EndLoop => {
                let (Open::Loop, body) = self.close()? else { return Err(UNCLOSED) };
                self.nodes.push(Node::Loop(body));
            }
            Opcode::EndSwitch => {
                let (Open::Switch { on, mut cases }, body) = self.close()? else { return Err(UNCLOSED) };
                match cases.last_mut() {
                    Some(last) => last.body = body,
                    None if !body.is_empty() => return Err(Broken("instructions before the first case")),
                    None => {}
                }
                self.nodes.push(Node::Switch { on, cases });
            }
            _ => {
                self.inside(i.op)?;
                self.nodes.push(Node::Do(i.clone()));
            }
        }
        Ok(())
    }

    /// `break` and `continue` need something to leave.
    fn inside(&self, op: Opcode) -> Result<(), Refused> {
        let any = |f: fn(&Open) -> bool| self.open.iter().any(|(o, _)| f(o));
        let fits = match op {
            Opcode::Break | Opcode::BreakC => any(|o| !matches!(o, Open::If { .. })),
            Opcode::Continue | Opcode::ContinueC => any(|o| matches!(o, Open::Loop)),
            _ => true,
        };
        if fits { Ok(()) } else { Err(Broken("a break or continue outside of a loop")) }
    }
}

/// Which function a `label` or a `call` names.
pub fn label(i: &Inst) -> Result<u32, Refused> {
    match i.operands.last().map(|o| (o.file, &o.index[..])) {
        Some((crate::File::Label, [n])) if n.plus.is_none() => Ok(n.base),
        _ => Err(Broken("a label without a number")),
    }
}

pub fn grow(code: &Code) -> Result<Tree, Refused> {
    let mut g = Growing { parts: Vec::new(), part: Part::Main, open: Vec::new(), nodes: Vec::new() };
    for t in &code.tokens {
        match t {
            Token::Do(i) => g.inst(i)?,
            Token::Declare(Declare::ForkInstances(n)) if g.nodes.is_empty() && matches!(g.part, Part::Fork(_)) => g.part = Part::Fork(*n),
            Token::Declare(Declare::JoinInstances(n)) if g.nodes.is_empty() && matches!(g.part, Part::Join(_)) => g.part = Part::Join(*n),
            _ => {}
        }
    }
    g.finish(Part::Main)?;
    if code.stage != Stage::Hull && g.parts.iter().any(|p| matches!(p.0, Part::Fork(_) | Part::Join(_))) {
        return Err(Broken("only a hull shader has phases"));
    }
    Ok(Tree { parts: g.parts })
}
