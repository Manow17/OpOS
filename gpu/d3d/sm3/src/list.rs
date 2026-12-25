//! A shader as text, written as Microsoft's assembler reads it.

use crate::constants::Set;
use crate::decode::{Comparison, Dst, Extra, File, Inst, Modifier, Listing, Relative, Src};
use crate::op::Op;
use core::fmt::{Display, Formatter, Result, Write};
use opos_gputypes::shader::Stage;

const XYZW: [char; 4] = ['x', 'y', 'z', 'w'];

struct Line<'a, 'b> {
    f: &'a mut Formatter<'b>,
    program: &'a Listing,
}

impl Line<'_, '_> {
    fn register(&mut self, file: File, number: u16, relative: Option<Relative>) -> Result {
        let old = self.program.stage == Stage::Vertex && self.program.model < 0x30;
        match (file, number) {
            (File::RastOut, 0) => return self.f.write_str("oPos"),
            (File::RastOut, 1) => return self.f.write_str("oFog"),
            (File::RastOut, 2) => return self.f.write_str("oPts"),
            (File::Misc, 0) => return self.f.write_str("vPos"),
            (File::Misc, 1) => return self.f.write_str("vFace"),
            (File::DepthOut | File::Loop, 0) => return self.f.write_str(file.name()),
            (File::Output, _) if old => self.f.write_str("oT")?,
            _ => self.f.write_str(file.name())?,
        }
        let number = u32::from(number)
            + match file {
                File::Const2 => 2048,
                File::Const3 => 4096,
                File::Const4 => 6144,
                _ => 0,
            };
        match relative {
            None => write!(self.f, "{number}"),
            Some(r) => {
                self.f.write_char('[')?;
                match r.file {
                    File::Loop => self.f.write_str("aL")?,
                    _ => write!(self.f, "a0.{}", XYZW[usize::from(r.component)])?,
                }
                if number > 0 {
                    write!(self.f, " + {number}")?;
                }
                self.f.write_char(']')
            }
        }
    }

    fn dst(&mut self, d: &Dst) -> Result {
        self.register(d.file, d.number, d.relative)?;
        if d.mask != 15 && d.file != File::Sampler {
            self.f.write_char('.')?;
            (0..4).filter(|i| d.mask >> i & 1 == 1).try_for_each(|i| self.f.write_char(XYZW[i]))?;
        }
        Ok(())
    }

    fn src(&mut self, s: &Src) -> Result {
        use Modifier::*;
        self.f.write_str(match s.modifier {
            Neg | BiasNeg | SignNeg | X2Neg | AbsNeg => "-",
            Comp => "1-",
            Not => "!",
            _ => "",
        })?;
        self.register(s.file, s.number, s.relative)?;
        self.f.write_str(s.modifier.name())?;
        let parts: [usize; 4] = core::array::from_fn(|i| s.component(i));
        // A sampler or a label is there as a whole; the last letter counts on.
        if parts == [0, 1, 2, 3] || matches!(s.file, File::Sampler | File::Label | File::ConstBool) {
            return Ok(());
        }
        let last = (0..3).rev().take_while(|&i| parts[i] == parts[i + 1]).last().unwrap_or(3);
        self.f.write_char('.')?;
        parts[..=last].iter().try_for_each(|&c| self.f.write_char(XYZW[c]))
    }

    fn name(&mut self, i: &Inst) -> Result {
        let model = self.program.model;
        self.f.write_str(match i.op {
            Op::TexCoord if model == 0x14 => "texcrd",
            Op::Tex if model < 0x14 => "tex",
            Op::Tex if model >= 0x20 && i.control == 1 => "texldp",
            Op::Tex if model >= 0x20 && i.control == 2 => "texldb",
            Op::Tex => "texld",
            Op::BreakP => "breakp",
            op => op.name(),
        })?;
        if matches!(i.op, Op::SetP | Op::IfC | Op::BreakC) {
            self.f.write_str(Comparison::from_code(i.control.into()).map_or("_?", Comparison::name))?;
        }
        match i.extra {
            Extra::Semantic(s) if s.index > 0 => write!(self.f, "_{}{}", s.usage.name(), s.index)?,
            Extra::Semantic(s) => write!(self.f, "_{}", s.usage.name())?,
            Extra::Texture(t) => write!(self.f, "_{}", t.name())?,
            _ => {}
        }
        if let Some(d) = &i.dst {
            match d.shift {
                1.. => write!(self.f, "_x{}", 1 << d.shift)?,
                ..=-1 => write!(self.f, "_d{}", 1 << -d.shift)?,
                0 => {}
            }
            for (on, text) in [(d.partial, "_pp"), (d.centroid, "_centroid"), (d.saturate, "_sat")] {
                self.f.write_str(if on { text } else { "" })?;
            }
        }
        Ok(())
    }

    fn inst(&mut self, i: &Inst) -> Result {
        if i.together {
            self.f.write_str("+ ")?;
        }
        if let Some(p) = &i.predicate {
            self.f.write_char('(')?;
            self.src(p)?;
            self.f.write_str(") ")?;
        }
        self.name(i)?;
        let mut comma = " ";
        if let Some(d) = &i.dst {
            self.f.write_str(core::mem::replace(&mut comma, ", "))?;
            self.dst(d)?;
        }
        for s in i.src.iter() {
            self.f.write_str(core::mem::replace(&mut comma, ", "))?;
            self.src(s)?;
        }
        match i.extra {
            Extra::Floats(v) => v.iter().try_for_each(|&v| write!(self.f, ", {:?}", f32::from_bits(v))),
            Extra::Ints(v) => v.iter().try_for_each(|v| write!(self.f, ", {v}")),
            Extra::Bool(v) => write!(self.f, ", {v}"),
            _ => Ok(()),
        }
    }
}

impl Display for Listing {
    fn fmt(&self, f: &mut Formatter) -> Result {
        if let Some(t) = &self.table {
            writeln!(f, "// {} ({})", t.creator, t.target)?;
            for c in &t.constants {
                let letter = match c.set {
                    Set::Bool => 'b',
                    Set::Int => 'i',
                    Set::Float => 'c',
                    Set::Sampler => 's',
                };
                writeln!(f, "//   {letter}{:<4} {:>3}  {}", c.first, c.count, c.name)?;
            }
        }
        let stage = if self.stage == Stage::Vertex { "vs" } else { "ps" };
        writeln!(f, "{stage}_{}_{}", self.model >> 4, self.model & 15)?;
        let mut comments = self.comments.iter().peekable();
        let mut depth = 1;
        for (n, i) in self.code.iter().enumerate() {
            while let Some((_, words)) = comments.next_if(|c| c.0 as usize <= n) {
                writeln!(f, "    // a comment of {} words", words.len())?;
            }
            if matches!(i.op, Op::Else | Op::EndIf | Op::EndLoop | Op::EndRep) {
                depth = usize::max(depth, 2) - 1;
            }
            write!(f, "{:1$}", "", 4 * usize::min(depth, 16))?;
            Line { f, program: self }.inst(i)?;
            writeln!(f)?;
            depth += usize::from(i.op.opens() || i.op == Op::Else);
        }
        Ok(())
    }
}
