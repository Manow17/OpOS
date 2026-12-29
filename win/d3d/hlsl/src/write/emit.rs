//! The writer's instructions, with registers, as those of DXBC.

use super::ins::{Arg, At, Base, Ins, Reg, Src, Temp, To};
use super::place::Places;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{File, Index, Inst, Operand, Select};

/// Files whose registers are read by all four components, whoever asks.
fn is_view(f: File) -> bool {
    matches!(f, File::Resource | File::Storage | File::Shared | File::Rasterizer)
}

/// Files whose registers are one number.
pub fn is_one(f: File) -> bool {
    matches!(f, File::PrimitiveId | File::OutputControlPointId | File::OutputDepth | File::OutputDepthGe | File::OutputDepthLe | File::OutputCoverage | File::OutputStencil)
}

/// Four numbers of which some count: the first of those stands for the others.
fn filled(parts: &[(usize, u8)]) -> [u8; 4] {
    let mut all = [parts.first().map_or(0, |p| p.1); 4];
    parts.iter().for_each(|&(at, c)| all[at & 3] = c);
    all
}

pub struct Emit<'a> {
    pub places: &'a Places,
}

impl Emit<'_> {
    fn temp(&self, t: Temp, select: impl FnOnce(u8) -> Select) -> Operand {
        let (register, c) = self.places.of[t as usize];
        Operand::new(File::Temp, select(c), vec![Index::at(register)])
    }

    fn index(&self, a: &At) -> Index {
        match a.plus {
            None => Index::at(a.base),
            Some(t) => Index::by(a.base, self.temp(t, Select::Of)),
        }
    }

    fn register(&self, r: &Reg, select: Select) -> Operand {
        let mut o = Operand::new(r.file, if is_one(r.file) { Select::One } else { select }, r.index().iter().map(|a| self.index(a)).collect());
        o.non_uniform = r.varies;
        o
    }

    /// Numbers that an instruction takes at these of its components.
    fn source(&self, all: &[Src], at: &[usize]) -> Operand {
        let Some(first) = all.first() else { return Operand::new(File::Null, Select::None, Vec::new()) };
        let component = |s: &Src| match s.base {
            Base::Temp(t) => self.places.of[t as usize].1,
            Base::Reg(_, c) => c,
            Base::Word(_) => 0,
        };
        let parts: Vec<(usize, u8)> = at.iter().copied().zip(all.iter().map(component)).collect();
        let view = matches!(&first.base, Base::Reg(r, _) if is_view(r.file));
        let select = if all.len() == 1 && !view { Select::Of(parts[0].1) } else { Select::Swizzle(filled(&parts)) };
        let mut o = match &first.base {
            Base::Temp(t) => self.temp(*t, |_| select),
            Base::Reg(r, _) => self.register(r, select),
            Base::Word(w) if all.len() == 1 => Operand { words: vec![*w], ..Operand::new(File::Immediate32, Select::One, Vec::new()) },
            Base::Word(_) => {
                let mut words = vec![0; 4];
                at.iter().zip(all).for_each(|(&c, s)| words[c & 3] = s.known().unwrap_or(0));
                Operand { words, ..Operand::new(File::Immediate32, Select::Swizzle([0, 1, 2, 3]), Vec::new()) }
            }
        };
        (o.negate, o.absolute) = (first.negate, first.absolute);
        o
    }

    /// The components a result goes to, one for each number.
    fn target(&self, t: &To) -> (Operand, Vec<usize>) {
        let mask = |all: &[usize]| Select::Mask(all.iter().fold(0, |m, c| m | 1 << c));
        match t {
            To::Nowhere => (Operand::new(File::Null, Select::None, Vec::new()), Vec::new()),
            To::Temps(all) => {
                let parts: Vec<usize> = all.iter().map(|&t| self.places.of[t as usize].1.into()).collect();
                (self.temp(all[0], |_| mask(&parts)), parts)
            }
            To::Reg(r, all) => {
                let parts: Vec<usize> = all.iter().map(|&c| c.into()).collect();
                (self.register(r, mask(&parts)), parts)
            }
            To::Whole(r) => (self.register(r, Select::None), Vec::new()),
        }
    }

    pub fn inst(&self, i: &Ins) -> Inst {
        let to: Vec<(Operand, Vec<usize>)> = i.to.iter().map(|t| self.target(t)).collect();
        let parts = to.iter().map(|t| &t.1).find(|p| !p.is_empty()).cloned().unwrap_or_default();
        let mut operands: Vec<Operand> = to.into_iter().map(|t| t.0).collect();
        for a in &i.from {
            operands.push(match a {
                Arg::Each(all) => self.source(all, &parts),
                Arg::Four(all) => {
                    let mut o = self.source(all, &[0, 1, 2, 3][..all.len().min(4)]);
                    if i.reads_doubles() && o.file == File::Immediate32 {
                        o.file = File::Immediate64;
                    }
                    o
                }
                Arg::One(s) => self.source(&[*s], &[0]),
                Arg::Whole(r) => self.register(r, Select::None),
                Arg::Channel(r, c) => self.register(r, Select::Of(*c)),
            });
        }
        Inst { controls: i.controls, offset: i.offset, resource: i.resource, returns: i.returns, ..Inst::new(i.op, operands) }
    }
}
