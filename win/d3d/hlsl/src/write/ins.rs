//! Instructions of DXBC before their registers have numbers: what they
//! calculate lies in as many scalar temporaries as they like.

use alloc::vec::Vec;
use opos_dxbc::{Dimension, File, Opcode, Return};

/// 32 bits that some instructions write and others read.
pub type Temp = u32;

/// A number, and what is added to it while the shader runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct At {
    pub base: u32,
    pub plus: Option<Temp>,
}

/// A register that is no temporary: `cb0[r + 3]`, `v2`, `t1`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reg {
    pub file: File,
    index: [At; 3],
    count: u8,
    /// Its index differs between threads that run together.
    pub varies: bool,
}

impl Reg {
    pub fn new(file: File, index: &[At]) -> Reg {
        let mut r = Reg { file, index: [At::default(); 3], count: index.len().min(3) as u8, varies: false };
        r.index.iter_mut().zip(index).for_each(|(to, from)| *to = *from);
        r
    }

    /// Register `n` of a file.
    pub fn of(file: File, n: u32) -> Reg {
        Reg::new(file, &[At { base: n, plus: None }])
    }

    pub fn index(&self) -> &[At] {
        &self.index[..usize::from(self.count)]
    }

    pub fn with(mut self, more: At) -> Reg {
        if let Some(to) = self.index.get_mut(usize::from(self.count)) {
            *to = more;
            self.count += 1;
        }
        self
    }

    fn temps(&self, f: &mut dyn FnMut(Temp)) {
        self.index().iter().filter_map(|a| a.plus).for_each(f);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Base {
    Temp(Temp),
    Word(u32),
    /// One of its four components.
    Reg(Reg, u8),
}

/// 32 bits as an instruction reads them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Src {
    pub base: Base,
    pub negate: bool,
    pub absolute: bool,
}

impl Src {
    fn of(base: Base) -> Src {
        Src { base, negate: false, absolute: false }
    }

    pub fn temp(t: Temp) -> Src {
        Src::of(Base::Temp(t))
    }

    pub fn word(w: u32) -> Src {
        Src::of(Base::Word(w))
    }

    pub fn reg(r: Reg, component: u32) -> Src {
        Src::of(Base::Reg(r, component as u8))
    }

    pub fn known(&self) -> Option<u32> {
        match self.base {
            Base::Word(w) if !self.changed() => Some(w),
            _ => None,
        }
    }

    /// Whether its sign is.
    pub fn changed(&self) -> bool {
        self.negate || self.absolute
    }

    /// For an instruction that takes whole numbers.
    pub fn minus(self) -> Src {
        match self.base {
            Base::Word(w) => Src::word(w.wrapping_neg()),
            _ => Src { negate: !self.negate, ..self },
        }
    }
}

/// What an instruction reads.
#[derive(Clone, PartialEq, Debug)]
pub enum Arg {
    /// One for each number the instruction makes, whatever component it gets.
    Each(Vec<Src>),
    /// The components x, y, z, w; the first stands for those that are missing.
    Four(Vec<Src>),
    One(Src),
    /// A register without components: a sampler, a buffer that is written.
    Whole(Reg),
    /// A sampler with the channel that is gathered.
    Channel(Reg, u8),
}

/// What an instruction writes.
#[derive(Clone, PartialEq, Debug)]
pub enum To {
    Nowhere,
    Temps(Vec<Temp>),
    /// Each number into this component.
    Reg(Reg, Vec<u8>),
    Whole(Reg),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ins {
    pub op: Opcode,
    pub controls: u32,
    pub offset: Option<[i8; 3]>,
    pub resource: Option<(Dimension, u32)>,
    pub returns: Option<[Return; 4]>,
    pub to: Vec<To>,
    pub from: Vec<Arg>,
}

/// Bits of `Ins::controls`.
pub const SATURATE: u32 = 1 << 13;
pub const NONZERO: u32 = 1 << 18;

impl Ins {
    pub fn new(op: Opcode, to: Vec<To>, from: Vec<Arg>) -> Ins {
        Ins { op, controls: 0, offset: None, resource: None, returns: None, to, from }
    }

    pub fn reads(&self, f: &mut dyn FnMut(Temp)) {
        for a in &self.from {
            match a {
                Arg::Each(all) | Arg::Four(all) => all.iter().for_each(|s| s.temps(f)),
                Arg::One(s) => s.temps(f),
                Arg::Whole(r) | Arg::Channel(r, _) => r.temps(f),
            }
        }
        for t in &self.to {
            if let To::Reg(r, _) | To::Whole(r) = t {
                r.temps(f);
            }
        }
    }

    pub fn writes(&self, f: &mut dyn FnMut(Temp)) {
        for t in &self.to {
            if let To::Temps(all) = t {
                all.iter().for_each(|&t| f(t));
            }
        }
    }

    /// Where blocks begin and end, or lanes leave: nothing moves across.
    pub fn is_wall(&self) -> bool {
        use Opcode::*;
        matches!(self.op, If | Else | EndIf | Loop | EndLoop | Break | BreakC | Continue | ContinueC | Ret | RetC | Emit | Cut | EmitStream | CutStream)
    }

    /// It does more than to write its results.
    pub fn acts(&self) -> bool {
        use Opcode::*;
        self.is_wall() || matches!(self.op, Discard | Sync | StoreRaw | StoreStructured | StoreUavTyped) || self.to.iter().any(|t| matches!(t, To::Reg(..) | To::Whole(_))) || self.changes_memory()
    }

    /// It makes doubles: two numbers that belong together.
    pub fn is_double(&self) -> bool {
        use Opcode::*;
        matches!(self.op, DAdd | DMax | DMin | DMul | DMov | DMovC | FtoD | DDiv | DFma | DRcp | ItoD | UtoD)
    }

    pub fn reads_doubles(&self) -> bool {
        self.op.reads() == opos_dxbc::Reads::Double
    }

    fn changes_memory(&self) -> bool {
        (Opcode::AtomicAnd as u16..=Opcode::ImmAtomicUMin as u16).contains(&(self.op as u16))
    }

    /// Whether each number it makes comes from numbers of its own, so that
    /// several of these may be one: no part of memory that changes is read.
    pub fn is_each(&self) -> bool {
        let still = |r: &Reg| r.file != File::IndexableTemp;
        let from = self.from.iter().all(|a| matches!(a, Arg::Each(all) if all.iter().all(|s| !matches!(&s.base, Base::Reg(r, _) if !still(r)))));
        let to = self.to.iter().all(|t| match t {
            To::Nowhere | To::Temps(_) => true,
            To::Reg(r, _) => r.file == File::Output,
            To::Whole(_) => false,
        });
        from && to && self.resource.is_none() && !self.reads_views() && !self.to.is_empty()
    }

    fn reads_views(&self) -> bool {
        use Opcode::*;
        matches!(self.op, LdRaw | LdStructured | LdUavTyped | Ld | LdMs | BufInfo | ResInfo | SampleInfo | EvalCentroid)
    }

    /// How many numbers it makes.
    pub fn lanes(&self) -> usize {
        let count = |t: &To| match t {
            To::Temps(all) => all.len(),
            To::Reg(_, all) => all.len(),
            _ => 0,
        };
        self.to.iter().map(count).max().unwrap_or(0)
    }

    /// Leaves out number `lane`.
    pub fn drop_lane(&mut self, lane: usize) {
        for t in &mut self.to {
            match t {
                To::Temps(all) => drop(all.remove(lane)),
                To::Reg(_, all) => drop(all.remove(lane)),
                _ => {}
            }
        }
        for a in &mut self.from {
            if let Arg::Each(all) = a {
                all.remove(lane);
            }
        }
    }
}

impl Src {
    fn temps(&self, f: &mut dyn FnMut(Temp)) {
        match &self.base {
            Base::Temp(t) => f(*t),
            Base::Reg(r, _) => r.temps(f),
            Base::Word(_) => {}
        }
    }
}
