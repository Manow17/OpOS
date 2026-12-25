//! A signature: which registers a stage takes in or gives out, and what each
//! is called.

use crate::{Error, word};

/// How long the entries of a signature's table are.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Form {
    /// `ISGN`, `OSGN`, `PCSG`.
    #[default]
    Plain,
    /// `OSG5`: each with its stream before it.
    Streams,
    /// `ISG1`, `OSG1`, `PSG1`: with its minimum precision after it, too.
    Precise,
}

impl Form {
    pub(crate) fn stride(self) -> usize {
        match self {
            Form::Plain => 24,
            Form::Streams => 28,
            Form::Precise => 32,
        }
    }
}

/// The kind of number in a register.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Component {
    #[default]
    Unknown,
    U32,
    I32,
    F32,
    U16,
    I16,
    F16,
    U64,
    I64,
    F64,
}

impl Component {
    const ALL: [Component; 10] = [Self::Unknown, Self::U32, Self::I32, Self::F32, Self::U16, Self::I16, Self::F16, Self::U64, Self::I64, Self::F64];
}

/// The least precision the shader asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MinPrecision {
    #[default]
    Full,
    Float16,
    Float10,
    Sint16,
    Uint16,
    /// Whatever the type says, in either size.
    Any16,
    Any10,
}

/// What the hardware does with a register (`D3D_NAME`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SystemName {
    /// Nothing: only the next stage reads it.
    #[default]
    None,
    Position,
    ClipDistance,
    CullDistance,
    RenderTargetArrayIndex,
    ViewportArrayIndex,
    VertexId,
    PrimitiveId,
    InstanceId,
    IsFrontFace,
    SampleIndex,
    /// The factors of a patch's edges and its inside, by domain.
    QuadEdge,
    QuadInside,
    TriEdge,
    TriInside,
    LineDetail,
    LineDensity,
    Barycentrics,
    ShadingRate,
    CullPrimitive,
    /// Outputs of a pixel shader.
    Target,
    Depth,
    Coverage,
    DepthGreaterEqual,
    DepthLessEqual,
    StencilRef,
    InnerCoverage,
    Other(u32),
}

impl SystemName {
    pub fn from_number(n: u32) -> SystemName {
        use SystemName::*;
        match n {
            0 => None,
            1 => Position,
            2 => ClipDistance,
            3 => CullDistance,
            4 => RenderTargetArrayIndex,
            5 => ViewportArrayIndex,
            6 => VertexId,
            7 => PrimitiveId,
            8 => InstanceId,
            9 => IsFrontFace,
            10 => SampleIndex,
            11 => QuadEdge,
            12 => QuadInside,
            13 => TriEdge,
            14 => TriInside,
            15 => LineDetail,
            16 => LineDensity,
            23 => Barycentrics,
            24 => ShadingRate,
            25 => CullPrimitive,
            64 => Target,
            65 => Depth,
            66 => Coverage,
            67 => DepthGreaterEqual,
            68 => DepthLessEqual,
            69 => StencilRef,
            70 => InnerCoverage,
            n => Other(n),
        }
    }
}

/// One register, or some components of one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Element<'a> {
    /// The semantic, as written; compare it with [`Element::is`].
    pub name: &'a str,
    pub index: u32,
    /// As its number stands in the file. A pixel shader's outputs are 0 there in
    /// the older parts; their names tell.
    pub system: u32,
    pub component: Component,
    /// `NO_REGISTER` for outputs with a register of their own kind (depth).
    pub register: u32,
    /// Components it takes up, the lowest bit x.
    pub mask: u8,
    /// Of an input those always read, of an output those never written.
    pub used: u8,
    pub stream: u32,
    pub precision: MinPrecision,
}

pub const NO_REGISTER: u32 = u32::MAX;

impl Element<'_> {
    /// Semantics are the same whatever the case of their letters.
    pub fn is(&self, name: &str, index: u32) -> bool {
        self.index == index && self.name.eq_ignore_ascii_case(name)
    }

    pub fn system(&self) -> SystemName {
        SystemName::from_number(self.system)
    }

    pub fn has_register(&self) -> bool {
        self.register != NO_REGISTER
    }
}

/// A signature whose every element was read once and is sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Signature<'a> {
    data: &'a [u8],
    form: Form,
    table: usize,
    count: usize,
}

/// Elements at most: the 32 registers of 4 components, in each of 4 streams.
const MOST: usize = 512;
/// The longest name of a semantic.
const NAME: usize = 256;

impl<'a> Signature<'a> {
    pub fn read(data: &'a [u8], form: Form) -> Result<Signature<'a>, Error> {
        let field = |at| word(data, at).map(|w| w as usize).ok_or(Error::Signature("it has no header"));
        let (count, table) = (field(0)?, field(4)?);
        if count > MOST {
            return Err(Error::Signature("it has too many elements"));
        }
        let s = Signature { data, form, table, count };
        (0..count).try_for_each(|i| s.at(i).map(drop))?;
        Ok(s)
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn iter(&self) -> Elements<'a> {
        Elements { of: *self, next: 0 }
    }

    /// The element of a semantic; streams each have their own.
    pub fn find(&self, name: &str, index: u32) -> Option<Element<'a>> {
        self.iter().find(|e| e.is(name, index))
    }

    fn at(&self, i: usize) -> Result<Element<'a>, Error> {
        let bad = Error::Signature;
        let start = self.table.checked_add(i * self.form.stride()).ok_or(bad("its table lies outside"))?;
        let entry = self.data.get(start..).and_then(|d| d.get(..self.form.stride())).ok_or(bad("its table lies outside"))?;
        let (stream, entry) = if self.form == Form::Plain { (0, entry) } else { (word(entry, 0).unwrap_or(0), &entry[4..]) };
        let field = |k: usize| word(entry, 4 * k).unwrap_or(0);
        if stream > 3 {
            return Err(bad("there are four streams"));
        }
        let name = self.data.get(field(0) as usize..).ok_or(bad("a name lies outside"))?;
        let end = name.iter().take(NAME).position(|&b| b == 0).ok_or(bad("a name does not end"))?;
        let name = core::str::from_utf8(&name[..end]).map_err(|_| bad("a name is no text"))?;
        let component = *Component::ALL.get(field(3) as usize).ok_or(bad("no such type of component"))?;
        let precision = match if self.form == Form::Precise { field(6) } else { 0 } {
            0 => MinPrecision::Full,
            1 => MinPrecision::Float16,
            2 => MinPrecision::Float10,
            4 => MinPrecision::Sint16,
            5 => MinPrecision::Uint16,
            0xf0 => MinPrecision::Any16,
            0xf1 => MinPrecision::Any10,
            _ => return Err(bad("no such precision")),
        };
        let (mask, used) = (entry[20], entry[21]);
        if mask > 15 || used > 15 {
            return Err(bad("a register has four components"));
        }
        Ok(Element { name, index: field(1), system: field(2), component, register: field(4), mask, used, stream, precision })
    }
}

#[derive(Clone, Debug)]
pub struct Elements<'a> {
    of: Signature<'a>,
    next: usize,
}

impl<'a> Iterator for Elements<'a> {
    type Item = Element<'a>;

    fn next(&mut self) -> Option<Element<'a>> {
        if self.next >= self.of.count {
            return None;
        }
        self.next += 1;
        self.of.at(self.next - 1).ok()
    }
}
