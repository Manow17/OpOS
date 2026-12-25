//! The words of a shader as instructions.
//!
//! Only their form is looked at here: numbers of instructions, registers,
//! modifiers, and lengths. `check.rs` says whether a shader may do it.

use crate::constants::{self, Table};
use crate::op::{Model, Op};
use crate::refused::Reason;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

/// Words at most: Direct3D 9 has 32768 instructions at most, in software.
pub const WORDS: usize = 1 << 18;
const END: u32 = 0x0000_ffff;

#[derive(Clone, PartialEq, Debug)]
pub struct Listing {
    pub stage: Stage,
    pub model: Model,
    pub code: Vec<Inst>,
    /// The names of the constants, where a compiler left them.
    pub table: Option<Table>,
    /// Comments: the place in `code` they stand before, and their words.
    pub comments: Vec<(u32, Vec<u32>)>,
    /// Words up to the end token, it included.
    pub length: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Inst {
    pub op: Op,
    /// Which comparison, or how a texture is read.
    pub control: u8,
    /// Runs together with the instruction before it.
    pub together: bool,
    pub predicate: Option<Src>,
    pub dst: Option<Dst>,
    pub src: Sources,
    pub extra: Extra,
}

/// Up to four operands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sources {
    list: [Src; 4],
    count: u8,
}

impl core::ops::Deref for Sources {
    type Target = [Src];
    fn deref(&self) -> &[Src] {
        &self.list[..usize::from(self.count)]
    }
}

/// What a declaration or definition says beside its register.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Extra {
    None,
    Semantic(Semantic),
    Texture(Shape),
    Floats([u32; 4]),
    Ints([i32; 4]),
    Bool(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Semantic {
    pub usage: Usage,
    pub index: u8,
}

macro_rules! numbered {
    ($(#[$doc:meta])* $name:ident { $($item:ident = $code:literal $text:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        #[repr(u8)]
        pub enum $name { $($item = $code,)* }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$item,)*];

            pub fn from_code(code: u32) -> Option<$name> {
                match code { $($code => Some($name::$item),)* _ => None }
            }

            pub fn name(self) -> &'static str {
                match self { $($name::$item => $text,)* }
            }
        }
    };
}

numbered! {
    /// Direct3D's D3DDECLUSAGE.
    Usage {
        Position = 0 "position", BlendWeight = 1 "blendweight", BlendIndices = 2 "blendindices", Normal = 3 "normal",
        PointSize = 4 "psize", TexCoord = 5 "texcoord", Tangent = 6 "tangent", Binormal = 7 "binormal",
        TessFactor = 8 "tessfactor", PositionT = 9 "positiont", Color = 10 "color", Fog = 11 "fog",
        Depth = 12 "depth", Sample = 13 "sample",
    }
}

numbered! {
    /// A texture, as its declaration names it.
    Shape { Flat = 2 "2d", Cube = 3 "cube", Volume = 4 "volume", }
}

numbered! {
    /// Kinds of registers. Number 3 is a texture register in pixel shaders,
    /// and the texture coordinates' outputs are all of model 3's.
    File {
        Temp = 0 "r", Input = 1 "v", Const = 2 "c", Address = 3 "a", RastOut = 4 "o", AttrOut = 5 "oD", Output = 6 "o",
        ConstInt = 7 "i", ColorOut = 8 "oC", DepthOut = 9 "oDepth", Sampler = 10 "s", Const2 = 11 "c", Const3 = 12 "c",
        Const4 = 13 "c", ConstBool = 14 "b", Loop = 15 "aL", Half = 16 "h", Misc = 17 "v", Label = 18 "l",
        Predicate = 19 "p",
        // Not a number of Direct3D's.
        Texture = 32 "t",
    }
}

numbered! {
    /// What is done to an operand before it is used.
    Modifier {
        None = 0 "", Neg = 1 "", Bias = 2 "_bias", BiasNeg = 3 "_bias", Sign = 4 "_bx2", SignNeg = 5 "_bx2",
        Comp = 6 "", X2 = 7 "_x2", X2Neg = 8 "_x2", Dz = 9 "_dz", Dw = 10 "_dw", Abs = 11 "_abs", AbsNeg = 12 "_abs",
        Not = 13 "",
    }
}

numbered! {
    /// The comparisons of `setp`, `if` and `break`.
    Comparison { Gt = 1 "_gt", Eq = 2 "_eq", Ge = 3 "_ge", Lt = 4 "_lt", Ne = 5 "_ne", Le = 6 "_le", }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dst {
    pub file: File,
    pub number: u16,
    pub mask: u8,
    pub saturate: bool,
    pub partial: bool,
    pub centroid: bool,
    /// Times two to this power.
    pub shift: i8,
    pub relative: Option<Relative>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Src {
    pub file: File,
    pub number: u16,
    /// Two bits for each component.
    pub swizzle: u8,
    pub modifier: Modifier,
    pub relative: Option<Relative>,
}

impl Src {
    /// A register read as it is.
    pub fn plain(file: File, number: u16) -> Src {
        Src { file, number, swizzle: 0b11_10_01_00, modifier: Modifier::None, relative: None }
    }

    pub fn component(&self, i: usize) -> usize {
        usize::from(self.swizzle >> (2 * i) & 3)
    }
}

/// The register and component that is added to a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Relative {
    pub file: File,
    pub component: u8,
}

struct Words<'a> {
    words: &'a [u32],
    at: usize,
    pixel: bool,
    model: Model,
}

impl Words<'_> {
    fn next(&mut self) -> Result<u32, Reason> {
        let w = *self.words.get(self.at).ok_or(Reason::NoEnd)?;
        self.at += 1;
        Ok(w)
    }

    fn operand(&mut self) -> Result<(u32, File, u16), Reason> {
        let w = self.next()?;
        if w >> 31 == 0 {
            return Err(Reason::Operand);
        }
        self.register(w)
    }

    fn register(&self, w: u32) -> Result<(u32, File, u16), Reason> {
        let file = File::from_code(w >> 28 & 7 | w >> 8 & 0x18).ok_or(Reason::File)?;
        let file = if file == File::Address && self.pixel { File::Texture } else { file };
        Ok((w, file, (w & 0x7ff) as u16))
    }

    /// Before model 2 it is always a0.x, without a word of its own.
    fn relative(&mut self, word: u32) -> Result<Option<Relative>, Reason> {
        if word >> 13 & 1 == 0 {
            return Ok(None);
        }
        if self.model < 0x20 {
            return Ok(Some(Relative { file: File::Address, component: 0 }));
        }
        let (w, file, number) = self.operand()?;
        let known = number == 0 && matches!(file, File::Address | File::Loop);
        known.then_some(Some(Relative { file, component: (w >> 16 & 3) as u8 })).ok_or(Reason::Relative)
    }

    fn dst(&mut self) -> Result<Dst, Reason> {
        let (w, file, number) = self.operand()?;
        let relative = self.relative(w)?;
        if w >> 20 & 8 != 0 {
            return Err(Reason::Modifier);
        }
        let shift = ((w >> 24 & 15) as i8) << 4 >> 4;
        if !(-3..=3).contains(&shift) {
            return Err(Reason::Modifier);
        }
        Ok(Dst { file, number, mask: (w >> 16 & 15) as u8, saturate: w >> 20 & 1 != 0, partial: w >> 21 & 1 != 0, centroid: w >> 22 & 1 != 0, shift, relative })
    }

    fn src(&mut self) -> Result<Src, Reason> {
        let (w, file, number) = self.operand()?;
        self.source(w, file, number)
    }

    /// Of a predicate Windows does not ask whether its word is an operand's.
    fn predicate(&mut self) -> Result<Src, Reason> {
        let w = self.next()?;
        let (w, file, number) = self.register(w)?;
        self.source(w, file, number)
    }

    fn source(&mut self, w: u32, file: File, number: u16) -> Result<Src, Reason> {
        let modifier = Modifier::from_code(w >> 24 & 15).ok_or(Reason::Modifier)?;
        let relative = self.relative(w)?;
        Ok(Src { file, number, swizzle: (w >> 16) as u8, modifier, relative })
    }

    fn dcl(&mut self) -> Result<Inst, Reason> {
        let w = self.next()?;
        if w >> 31 == 0 {
            return Err(Reason::Operand);
        }
        // Windows looks at no other bit of what is declared.
        let (d, file, number) = self.operand()?;
        let dst = Dst { file, number, mask: (d >> 16 & 15) as u8, saturate: false, partial: d >> 21 & 1 != 0, centroid: d >> 22 & 1 != 0, shift: 0, relative: None };
        let extra = match dst.file {
            File::Sampler => Extra::Texture(Shape::from_code(w >> 27 & 15).ok_or(Reason::Shape)?),
            // Models 2's pixel shaders and vPos have none.
            File::Misc => Extra::None,
            _ if self.pixel && self.model < 0x30 => Extra::None,
            _ => Extra::Semantic(Semantic { usage: Usage::from_code(w & 31).ok_or(Reason::Usage)?, index: (w >> 16 & 15) as u8 }),
        };
        Ok(Inst { op: Op::Dcl, control: 0, together: false, predicate: None, dst: Some(dst), src: NONE, extra })
    }

    fn inst(&mut self, w: u32) -> Result<Inst, Reason> {
        let op = Op::from_code(w & 0xffff).ok_or(Reason::Operation)?;
        if !op.exists(self.pixel, self.model) {
            return Err(Reason::NotHere);
        }
        let start = self.at;
        let mut inst = match op {
            Op::Dcl => self.dcl()?,
            Op::Def | Op::DefI | Op::DefB => {
                let dst = self.dst()?;
                let extra = match op {
                    Op::Def => Extra::Floats([self.next()?, self.next()?, self.next()?, self.next()?]),
                    Op::DefI => Extra::Ints([self.next()? as i32, self.next()? as i32, self.next()? as i32, self.next()? as i32]),
                    _ => Extra::Bool(self.next()? != 0),
                };
                Inst { op, control: 0, together: false, predicate: None, dst: Some(dst), src: NONE, extra }
            }
            _ => {
                let (writes, reads) = op.form(self.model);
                let dst = if writes { Some(self.dst()?) } else { None };
                let predicate = if w >> 28 & 1 != 0 { Some(self.predicate()?) } else { None };
                let mut src = Sources { count: reads as u8, ..NONE };
                for s in &mut src.list[..reads] {
                    *s = self.src()?;
                }
                // The bits that Windows looks at; it lets all others pass.
                let control = match op {
                    Op::Tex if w >> 16 & 1 != 0 => 1,
                    Op::Tex => w >> 16 & 2,
                    Op::IfC | Op::BreakC | Op::SetP => w >> 16 & 7,
                    _ => 0,
                };
                Inst { op, control: control as u8, together: false, predicate, dst, src, extra: Extra::None }
            }
        };
        inst.together = w >> 30 & 1 != 0;
        // Models 1 say nothing about their lengths.
        if self.model >= 0x20 && (w >> 24 & 15) as usize != self.at - start {
            return Err(Reason::Length);
        }
        Ok(inst)
    }
}

const NONE: Sources = Sources { list: [Src { file: File::Temp, number: 0, swizzle: 0, modifier: Modifier::None, relative: None }; 4], count: 0 };

/// Reads the words of a shader up to its end token.
pub fn decode(words: &[u32]) -> Result<Listing, Reason> {
    let version = *words.first().ok_or(Reason::NoVersion)?;
    let pixel = match version >> 16 {
        0xfffe => false,
        0xffff => true,
        _ => return Err(Reason::NoVersion),
    };
    let model = match (version >> 8 & 0xff, version & 0xff) {
        (2 | 3, 0xff) => return Err(Reason::Software),
        (1, minor @ 1..=4) if pixel || minor == 1 => 0x10 | minor as u8,
        (2, minor @ 0..=1) => 0x20 | minor as u8,
        (3, 0) => 0x30,
        _ => return Err(Reason::Version),
    };
    let mut listing = Listing { stage: if pixel { Stage::Pixel } else { Stage::Vertex }, model, code: Vec::new(), table: None, comments: Vec::new(), length: 0 };
    let mut r = Words { words, at: 1, pixel, model };
    loop {
        let w = r.next()?;
        if r.at > WORDS {
            return Err(Reason::TooLong);
        }
        if w == END {
            listing.length = r.at;
            return Ok(listing);
        }
        if w & 0x8000_ffff == 0xfffe {
            let count = (w >> 16) as usize;
            let body = words.get(r.at..r.at + count).ok_or(Reason::NoEnd)?;
            r.at += count;
            match constants::read(body) {
                Some(table) if listing.table.is_none() => listing.table = Some(table),
                _ => listing.comments.push((listing.code.len() as u32, body.to_vec())),
            }
            continue;
        }
        if w >> 31 != 0 || w >> 29 & 1 != 0 {
            return Err(Reason::Operation);
        }
        listing.code.push(r.inst(w)?);
    }
}
