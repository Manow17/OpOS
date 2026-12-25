//! Whether a shader may do what it says, and what is known of all of it
//! before a word is translated ([`Facts`]). The translation relies on it.
//!
//! Direct3D's own validator refuses more: how many instructions a model has,
//! how many constants one of them reads, registers read that nothing wrote.
//! Those are let through; they do no harm.

use crate::decode::*;
use crate::op::{Model, Op};
use crate::refused::Reason;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

type Done = Result<(), Reason>;

/// How deep blocks nest at most, those of callers included.
const DEPTH: usize = 40;
/// How deep calls nest at most (Direct3D allows four).
const CALLS: usize = 4;

/// Registers of a kind, for the tables below.
const TEMPS: usize = 32;
pub const INPUTS: usize = 16;
pub const OUTPUTS: usize = 16;

#[derive(Clone, PartialEq, Debug)]
pub struct Facts {
    pub floats: Vec<(u16, [u32; 4])>,
    pub ints: [Option<[i32; 4]>; 16],
    pub bools: [Option<bool>; 16],
    /// v# of a vertex shader or of a pixel shader 3.0, o# of a vertex shader 3.0.
    pub inputs: Vec<Declared>,
    pub outputs: Vec<Declared>,
    /// Components read of v#, and of t#.
    pub reads: [[u8; INPUTS]; 2],
    /// Components written of o#, and of oC#.
    pub writes: [u8; OUTPUTS],
    pub textures: [Option<Shape>; 16],
    /// Samplers used.
    pub samples: u16,
    /// v# or o# are addressed by a register.
    pub relative: [bool; 2],
    /// c# are.
    pub addressed: bool,
    pub depth: bool,
    pub size: bool,
    pub fog: bool,
    /// Labels, and the instruction after each.
    pub labels: Vec<(u16, usize)>,
    /// Instructions of the main program.
    pub main: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Declared {
    pub register: u16,
    pub mask: u8,
    pub semantic: Semantic,
    pub centroid: bool,
}

impl Facts {
    /// What component `c` of an input or output register was declared as.
    pub fn declared(list: &[Declared], register: usize, c: usize) -> Option<Declared> {
        list.iter().find(|d| usize::from(d.register) == register && d.mask >> c & 1 != 0).copied()
    }

    pub fn float(&self, register: usize) -> Option<[u32; 4]> {
        self.floats.iter().rev().find(|f| usize::from(f.0) == register).map(|f| f.1)
    }

    pub fn label(&self, number: u16) -> Option<usize> {
        self.labels.iter().find(|l| l.0 == number).map(|l| l.1)
    }
}

fn need(ok: bool, or: Reason) -> Done {
    if ok { Ok(()) } else { Err(or) }
}

/// How many registers of a kind a model has.
fn registers(pixel: bool, model: Model, file: File) -> usize {
    let two = model >= 0x20;
    let more = model >= 0x21;
    let three = model >= 0x30;
    match (file, pixel) {
        (File::Temp, false) => if three { TEMPS } else { 12 },
        (File::Temp, true) => match model {
            0x11..=0x13 => 2,
            0x14 => 6,
            // 2.0 has 12, but nothing says so before the count of 2.x.
            _ => TEMPS,
        },
        (File::Input, false) => INPUTS,
        (File::Input, true) => if three { 10 } else { 2 },
        (File::Const, false) => 256,
        (File::Const, true) => match model {
            0x11..=0x14 => 8,
            _ => if three { 224 } else { 32 },
        },
        (File::Address, false) => 1,
        (File::RastOut, false) if !three => 3,
        (File::AttrOut, false) if !three => 2,
        (File::Output, false) => if three { 12 } else { 8 },
        (File::ConstInt | File::ConstBool, _) if if pixel { more } else { two } => 16,
        (File::ColorOut, true) if two => 4,
        (File::DepthOut, true) if two => 1,
        (File::Sampler, true) if two => 16,
        (File::Sampler, false) if three => 4,
        (File::Loop, _) if if pixel { three } else { two } => 1,
        (File::Misc, true) if three => 2,
        (File::Label, _) if if pixel { more } else { two } => 2048,
        (File::Predicate, _) if more => 1,
        (File::Texture, true) if !three => match model {
            0x11..=0x13 => 4,
            0x14 => 6,
            _ => 8,
        },
        _ => 0,
    }
}

struct Check<'a> {
    program: &'a Listing,
    pixel: bool,
    facts: Facts,
}

impl Check<'_> {
    fn register(&self, file: File, number: u16) -> Done {
        need(usize::from(number) < registers(self.pixel, self.program.model, file), Reason::Register)
    }

    /// That a register is there. Where it is worked out as the shader runs, the
    /// number may be any.
    fn place(&mut self, file: File, number: u16, relative: Option<Relative>) -> Done {
        let Some(r) = relative else { return self.register(file, number) };
        let model = self.program.model;
        self.register(r.file, 0)?;
        match file {
            File::Const if !self.pixel => {
                self.facts.addressed = true;
                Ok(())
            }
            File::Input if model >= 0x30 => {
                self.facts.relative[0] = true;
                Ok(())
            }
            File::Output if model >= 0x30 => {
                self.facts.relative[1] = true;
                Ok(())
            }
            _ => Err(Reason::Relative),
        }
    }

    /// An operand that is a vector of floats. `mask`: the components the
    /// instruction looks at.
    fn vector(&mut self, s: &Src, mask: u8) -> Done {
        self.place(s.file, s.number, s.relative)?;
        match s.file {
            File::Temp | File::Const | File::Misc => {}
            File::Input | File::Texture => {
                let t = usize::from(s.file == File::Texture);
                // With what it is divided by.
                let by = match s.modifier {
                    Modifier::Dz => 4,
                    Modifier::Dw => 8,
                    _ => 0,
                };
                let read = by | (0..4).filter(|i| mask >> i & 1 != 0).fold(0, |m, i| m | 1 << s.component(i));
                if let Some(reads) = self.facts.reads[t].get_mut(usize::from(s.number)) {
                    *reads |= read;
                }
                if !self.pixel || self.program.model >= 0x30 {
                    let known = s.relative.is_some() || self.facts.inputs.iter().any(|d| d.register == s.number);
                    need(known, Reason::Undeclared)?;
                }
            }
            _ => return Err(Reason::WriteOnly),
        }
        need(s.modifier != Modifier::Not, Reason::Modifier)
    }

    fn is(&self, s: &Src, file: File) -> Done {
        need(s.file == file && s.relative.is_none(), Reason::Constant)?;
        self.register(file, s.number)
    }

    /// Something that is true or not: a constant or the predicate.
    fn truth(&self, s: &Src) -> Done {
        need(matches!(s.modifier, Modifier::None | Modifier::Not), Reason::Modifier)?;
        if s.file == File::Predicate { self.is(s, File::Predicate) } else { self.is(s, File::ConstBool) }
    }

    fn sampler(&mut self, s: &Src) -> Done {
        self.is(s, File::Sampler)?;
        self.facts.samples |= 1 << s.number;
        need(self.facts.textures[usize::from(s.number)].is_some(), Reason::Undeclared)
    }

    fn write(&mut self, op: Op, d: &Dst) -> Done {
        self.place(d.file, d.number, d.relative)?;
        need(d.mask != 0, Reason::Mask)?;
        let n = usize::from(d.number);
        let model = self.program.model;
        match d.file {
            File::Temp => {}
            File::Texture if model < 0x14 || op == Op::TexKill => {}
            File::Address => {
                need(op == Op::MovA || op == Op::Mov && model < 0x20, Reason::ReadOnly)?;
                need(model >= 0x20 || d.mask == 1, Reason::Mask)?;
            }
            File::Predicate => need(op == Op::SetP, Reason::ReadOnly)?,
            // All of them, where it is worked out.
            File::Output if d.relative.is_some() => {}
            File::Output | File::ColorOut => self.facts.writes[n] |= d.mask,
            // Behind the texture coordinates.
            File::AttrOut => self.facts.writes[8 + n] |= d.mask,
            File::RastOut => match n {
                0 => {}
                1 => self.facts.fog = true,
                _ => self.facts.size = true,
            },
            File::DepthOut => self.facts.depth = true,
            _ => return Err(Reason::ReadOnly),
        }
        // Before model 2 a texture has the number of what it is read into.
        if op.reads_stage() || op == Op::Tex && model < 0x20 {
            self.facts.samples |= 1 << n;
        }
        // And coordinates of its own.
        if op.reads_coordinates() && d.file == File::Texture {
            self.facts.reads[1][n] = 15;
        }
        need(op != Op::MovA || d.file == File::Address, Reason::Register)?;
        need(op != Op::SetP || d.file == File::Predicate, Reason::Register)
    }

    /// Definitions and declarations. They hold for the whole shader, so they
    /// are read first.
    fn declare(&mut self, i: &Inst) -> Done {
        let Some(d) = &i.dst else { return Ok(()) };
        let n = usize::from(d.number);
        if d.relative.is_some() {
            return Err(Reason::Relative);
        }
        match i.extra {
            Extra::Floats(v) => {
                need(d.file == File::Const, Reason::Constant)?;
                // A vertex shader may define what a device has not: none reads it.
                match self.register(d.file, d.number) {
                    Ok(()) => self.facts.floats.push((d.number, v)),
                    Err(e) => need(!self.pixel, e)?,
                }
            }
            Extra::Ints(v) => {
                need(d.file == File::ConstInt, Reason::Constant)?;
                self.register(d.file, d.number)?;
                self.facts.ints[n] = Some(v);
            }
            Extra::Bool(v) => {
                need(d.file == File::ConstBool, Reason::Constant)?;
                self.register(d.file, d.number)?;
                self.facts.bools[n] = Some(v);
            }
            Extra::Texture(t) => {
                self.register(d.file, d.number)?;
                need(self.facts.textures[n].replace(t).is_none(), Reason::Twice)?;
            }
            Extra::Semantic(semantic) => {
                self.register(d.file, d.number)?;
                need(d.mask != 0, Reason::Mask)?;
                let list = match d.file {
                    File::Input => &mut self.facts.inputs,
                    File::Output if self.program.model >= 0x30 => &mut self.facts.outputs,
                    _ => return Err(Reason::Register),
                };
                need(list.iter().all(|o| o.register != d.number || o.mask & d.mask == 0), Reason::Twice)?;
                list.push(Declared { register: d.number, mask: d.mask, semantic, centroid: d.centroid });
            }
            Extra::None => {
                self.register(d.file, d.number)?;
                need(matches!(d.file, File::Input | File::Texture | File::Misc), Reason::Register)?;
                if d.file != File::Misc {
                    // Only whether it is centroid counts.
                    let usage = if d.file == File::Input { Usage::Color } else { Usage::TexCoord };
                    self.facts.inputs.push(Declared { register: d.number, mask: d.mask, semantic: Semantic { usage, index: d.number as u8 }, centroid: d.centroid });
                }
            }
        }
        Ok(())
    }

    fn inst(&mut self, i: &Inst) -> Done {
        if let Some(p) = &i.predicate {
            self.is(p, File::Predicate)?;
            need(matches!(p.modifier, Modifier::None | Modifier::Not), Reason::Modifier)?;
        }
        if let Some(d) = &i.dst {
            self.write(i.op, d)?;
        }
        let s = &*i.src;
        let model = self.program.model;
        match i.op {
            Op::Call => self.is(&s[0], File::Label),
            Op::CallNz => self.is(&s[0], File::Label).and_then(|()| self.truth(&s[1])),
            Op::Label => self.is(&s[0], File::Label),
            Op::Loop => {
                need(s[0].file == File::Loop, Reason::Constant)?;
                self.is(&s[1], File::ConstInt)
            }
            Op::Rep => self.is(&s[0], File::ConstInt),
            Op::If => self.truth(&s[0]),
            Op::BreakP => {
                need(s[0].file == File::Predicate, Reason::Constant)?;
                self.truth(&s[0])
            }
            Op::Tex if model >= 0x20 => {
                self.vector(&s[0], if i.control == 0 { 7 } else { 15 })?;
                self.sampler(&s[1])
            }
            Op::TexLdl => self.vector(&s[0], 15).and_then(|()| self.sampler(&s[1])),
            Op::TexLdd => {
                [&s[0], &s[2], &s[3]].into_iter().try_for_each(|s| self.vector(s, 7))?;
                self.sampler(&s[1])
            }
            Op::M4x4 | Op::M4x3 | Op::M3x4 | Op::M3x3 | Op::M3x2 => {
                let (columns, rows) = size(i.op);
                self.vector(&s[0], if columns == 4 { 15 } else { 7 })?;
                need(i.dst.is_some_and(|d| d.mask >> rows == 0), Reason::Mask)?;
                (0..rows as u16).try_for_each(|r| {
                    let row = Src { number: s[1].number + r, ..s[1] };
                    self.vector(&row, 15).map_err(|e| if e == Reason::Register { Reason::Matrix } else { e })
                })
            }
            // The others are coefficients of its series, which nobody needs.
            Op::SinCos => self.vector(&s[0], 1),
            _ => {
                let written = i.dst.map_or(15, |d| d.mask);
                s.iter().enumerate().try_for_each(|(n, s)| self.vector(s, looks(i.op, n, written)))
            }
        }
    }

    /// Blocks nest, subroutines come after the main program, and nothing
    /// calls itself.
    fn flow(&mut self) -> Done {
        let code = &self.program.code;
        let mut open: Vec<Op> = Vec::new();
        let mut inside = true; // the main program or a subroutine
        self.facts.main = code.len();
        for (n, i) in code.iter().enumerate() {
            if !inside {
                need(matches!(i.op, Op::Label | Op::Nop), Reason::Label)?;
            }
            match i.op {
                Op::If | Op::IfC | Op::Loop | Op::Rep => {
                    open.push(i.op);
                    need(open.len() <= DEPTH / 2, Reason::Deep)?;
                }
                Op::Else => {
                    need(matches!(open.last(), Some(Op::If | Op::IfC)), Reason::Nesting)?;
                    open.pop();
                    open.push(Op::Else);
                }
                Op::EndIf => need(matches!(open.pop(), Some(Op::If | Op::IfC | Op::Else)), Reason::Nesting)?,
                Op::EndLoop => need(open.pop() == Some(Op::Loop), Reason::Nesting)?,
                Op::EndRep => need(open.pop() == Some(Op::Rep), Reason::Nesting)?,
                Op::Break | Op::BreakC | Op::BreakP => need(open.iter().any(|o| matches!(o, Op::Loop | Op::Rep)), Reason::Nesting)?,
                Op::Ret => {
                    need(open.is_empty(), Reason::Return)?;
                    inside = false;
                    self.facts.main = self.facts.main.min(n);
                }
                Op::Label => {
                    // A subroutine begins only where the code before it has returned.
                    need(open.is_empty() && !inside, Reason::Label)?;
                    let number = i.src[0].number;
                    need(self.facts.label(number).is_none(), Reason::Label)?;
                    self.facts.labels.push((number, n + 1));
                    inside = true;
                }
                _ => {}
            }
        }
        need(open.is_empty(), Reason::Nesting)?;
        need(self.facts.labels.is_empty() || !inside, Reason::Label)?;
        self.calls(0, 0, &mut Vec::new()).map(drop)
    }

    /// How deep calls nest from an instruction on, `depth` calls deep itself.
    /// `known`: the subroutines looked at already.
    fn calls(&self, from: usize, depth: usize, known: &mut Vec<(u16, usize)>) -> Result<usize, Reason> {
        need(depth <= CALLS, Reason::Recursion)?;
        let mut most = 0;
        for i in self.program.code[from..].iter().take_while(|i| i.op != Op::Ret) {
            if !matches!(i.op, Op::Call | Op::CallNz) {
                continue;
            }
            let number = i.src[0].number;
            let below = match known.iter().find(|k| k.0 == number) {
                Some(k) => k.1,
                None => {
                    let below = self.calls(self.facts.label(number).ok_or(Reason::Label)?, depth + 1, known)?;
                    known.push((number, below));
                    below
                }
            };
            most = most.max(below + 1);
        }
        need(depth + most <= CALLS, Reason::Recursion)?;
        Ok(most)
    }

    /// Instructions that run together, phases, and the rows of matrices, all
    /// of pixel shaders 1.
    fn old(&self) -> Done {
        let code = &self.program.code;
        need(code.iter().filter(|i| i.op == Op::Phase).count() <= 1, Reason::Phase)?;
        for (n, i) in code.iter().enumerate() {
            if i.together {
                let before = n.checked_sub(1).map(|n| &code[n]);
                let paired = before.is_some_and(|b| !b.together && b.dst.is_some() && b.op != Op::Def) && i.dst.is_some() && i.op != Op::Def;
                need(self.program.model < 0x20 && paired, Reason::Pair)?;
            }
        }
        let mut pads: Vec<(Op, u16)> = Vec::new();
        for i in code {
            let Some(d) = i.dst else { continue };
            let (rows, pad) = match i.op {
                Op::TexM3x2Pad | Op::TexM3x3Pad => {
                    need(pads.last().is_none_or(|p| p.0 == i.op && p.1 + 1 == d.number) && pads.len() < 2, Reason::Pads)?;
                    pads.push((i.op, d.number));
                    continue;
                }
                Op::TexM3x2Tex | Op::TexM3x2Depth => (1, Op::TexM3x2Pad),
                Op::TexM3x3Tex | Op::TexM3x3 | Op::TexM3x3Spec | Op::TexM3x3VSpec => (2, Op::TexM3x3Pad),
                _ => (0, Op::Nop),
            };
            if rows > 0 {
                need(pads.len() == rows && pads.iter().all(|p| p.0 == pad) && pads[rows - 1].1 + 1 == d.number, Reason::Pads)?;
                pads.clear();
            }
        }
        need(pads.is_empty(), Reason::Pads)
    }
}

/// Which components of its operand `n` an instruction looks at that writes
/// those of `mask`.
fn looks(op: Op, n: usize, mask: u8) -> u8 {
    match op {
        Op::Mov | Op::MovA | Op::Add | Op::Sub | Op::Mad | Op::Mul | Op::Min | Op::Max | Op::Slt | Op::Sge | Op::Lrp | Op::Frc => mask,
        Op::Sgn | Op::Abs | Op::Cnd | Op::Cmp | Op::Dsx | Op::Dsy | Op::SetP | Op::TexCoord => mask,
        Op::Rcp | Op::Rsq | Op::Exp | Op::Log | Op::ExpP | Op::LogP | Op::Pow => 8,
        Op::IfC | Op::BreakC => 1,
        Op::Dp3 | Op::Crs => 7,
        Op::Nrm => 7 | mask,
        Op::Lit => 0b1011,
        Op::Dst => 0b1110,
        Op::Dp2Add => if n < 2 { 3 } else { 1 },
        Op::Bem => 3,
        _ => 15,
    }
}

/// Columns and rows of the matrix.
pub fn size(op: Op) -> (usize, usize) {
    match op {
        Op::M4x4 => (4, 4),
        Op::M4x3 => (4, 3),
        Op::M3x4 => (3, 4),
        Op::M3x3 => (3, 3),
        _ => (3, 2),
    }
}

pub fn check(program: &Listing) -> Result<Facts, Reason> {
    let facts = Facts {
        floats: Vec::new(),
        ints: [None; 16],
        bools: [None; 16],
        inputs: Vec::new(),
        outputs: Vec::new(),
        reads: [[0; INPUTS]; 2],
        writes: [0; OUTPUTS],
        textures: [None; 16],
        samples: 0,
        relative: [false; 2],
        addressed: false,
        depth: false,
        size: false,
        fog: false,
        labels: Vec::new(),
        main: 0,
    };
    let mut c = Check { program, pixel: program.stage == Stage::Pixel, facts };
    let declares = |i: &&Inst| matches!(i.op, Op::Dcl | Op::Def | Op::DefI | Op::DefB);
    program.code.iter().filter(declares).try_for_each(|i| c.declare(i))?;
    program.code.iter().filter(|i| !declares(i)).try_for_each(|i| c.inst(i))?;
    c.flow()?;
    c.old()?;
    Ok(c.facts)
}
