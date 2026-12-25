//! Types: each once in [`Types`], a [`Ty`] is its number.

use crate::names::{Name, Names};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use opos_gputypes::front::Class;

/// What a number is. The two last are numbers written in the source without
/// a suffix: they take the type of what they meet.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Scalar { Bool, Int, Uint, Min12Int, Min16Int, Min16Uint, Half, Min10Float, Min16Float, Float, Double, LitInt, LitFloat }

impl Scalar {
    pub const NAMED: [Scalar; 11] = [Scalar::Bool, Scalar::Int, Scalar::Uint, Scalar::Min12Int, Scalar::Min16Int, Scalar::Min16Uint, Scalar::Half, Scalar::Min10Float, Scalar::Min16Float, Scalar::Float, Scalar::Double];

    pub fn name(self) -> &'static str {
        match self {
            Scalar::Bool => "bool",
            Scalar::Int | Scalar::LitInt => "int",
            Scalar::Uint => "uint",
            Scalar::Min12Int => "min12int",
            Scalar::Min16Int => "min16int",
            Scalar::Min16Uint => "min16uint",
            Scalar::Half => "half",
            Scalar::Min10Float => "min10float",
            Scalar::Min16Float => "min16float",
            Scalar::Float | Scalar::LitFloat => "float",
            Scalar::Double => "double",
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Scalar::Half | Scalar::Min10Float | Scalar::Min16Float | Scalar::Float | Scalar::Double | Scalar::LitFloat)
    }

    pub fn is_whole(self) -> bool {
        !self.is_float() && self != Scalar::Bool
    }

    pub fn is_unsigned(self) -> bool {
        matches!(self, Scalar::Uint | Scalar::Min16Uint)
    }

    pub fn is_literal(self) -> bool {
        matches!(self, Scalar::LitInt | Scalar::LitFloat)
    }

    /// What it is once it is stored.
    pub fn settled(self) -> Scalar {
        match self {
            Scalar::LitInt => Scalar::Int,
            Scalar::LitFloat => Scalar::Float,
            s => s,
        }
    }

    /// In memory.
    pub fn bytes(self) -> u32 {
        if self == Scalar::Double { 8 } else { 4 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Shape {
    One,
    Vector(u8), // 1 to 4: float1 is not float
    /// `row`: it lies in memory row by row (`row_major`).
    Matrix { rows: u8, columns: u8, row: bool },
}

impl Shape {
    pub fn count(self) -> usize {
        match self {
            Shape::One => 1,
            Shape::Vector(n) => n.into(),
            Shape::Matrix { rows, columns, .. } => usize::from(rows) * usize::from(columns),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Ty(pub u32);

impl Ty {
    pub const VOID: Ty = Ty(0);
    pub const BOOL: Ty = Ty(1);
    pub const INT: Ty = Ty(2);
    pub const UINT: Ty = Ty(3);
    pub const FLOAT: Ty = Ty(4);
    pub const LIT_INT: Ty = Ty(5);
    pub const LIT_FLOAT: Ty = Ty(6);
    pub const TEXT: Ty = Ty(7);
    pub const DOUBLE: Ty = Ty(8);
    /// `{ 1, 2 }`, before it meets a type.
    pub const LIST: Ty = Ty(9);
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Type {
    Void,
    Text,
    List,
    Number(Scalar, Shape),
    Array(Ty, u32), // `NO_END`: of resources, in 5.1
    Struct(u32),    // of `Types::structs`
    Object(Object),
}
pub const NO_END: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind {
    Buffer, Texture1D, Texture1DArray, Texture2D, Texture2DArray, Texture2DMS, Texture2DMSArray, Texture3D, TextureCube, TextureCubeArray,
    ByteAddressBuffer, StructuredBuffer,
    RWBuffer, RWTexture1D, RWTexture1DArray, RWTexture2D, RWTexture2DArray, RWTexture3D,
    RWByteAddressBuffer, RWStructuredBuffer, AppendStructuredBuffer, ConsumeStructuredBuffer,
    SamplerState, SamplerComparisonState,
    /// Direct3D 9's: `sampler2D` and the like, `sampler` alone, and `texture`.
    Sampler, Sampler1D, Sampler2D, Sampler3D, SamplerCube, OldTexture,
    ConstantBuffer, TextureBuffer,
    PointStream, LineStream, TriangleStream, InputPatch, OutputPatch,
}

/// A resource, a sampler, a stream or a patch.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Object {
    pub kind: Kind,
    pub of: Ty,        // what stands in < >; `VOID`: nothing can
    pub count: u32,    // samples (0: not said), or control points
    pub norm: Norm,
    pub ordered: bool, // RasterizerOrdered...
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Norm { None, Snorm, Unorm }

impl Kind {
    pub fn name(self) -> String {
        match self {
            Kind::OldTexture => "texture".into(),
            Kind::Sampler => "sampler".into(),
            Kind::Sampler1D | Kind::Sampler2D | Kind::Sampler3D | Kind::SamplerCube => format!("{self:?}").replace("Sampler", "sampler"),
            k => format!("{k:?}"),
        }
    }

    pub fn is_texture(self) -> bool {
        (Kind::Texture1D..=Kind::TextureCubeArray).contains(&self) || (Kind::RWTexture1D..=Kind::RWTexture3D).contains(&self)
    }

    /// u registers.
    pub fn is_access(self) -> bool {
        (Kind::RWBuffer..=Kind::ConsumeStructuredBuffer).contains(&self)
    }

    pub fn is_sampler(self) -> bool {
        (Kind::SamplerState..=Kind::SamplerCube).contains(&self)
    }

    /// Whose registers it takes.
    pub fn class(self) -> Class {
        if self.is_sampler() { Class::Sampler } else if self.is_access() { Class::Access } else { Class::View }
    }

    pub fn is_old_sampler(self) -> bool {
        (Kind::Sampler..=Kind::SamplerCube).contains(&self)
    }

    pub fn is_stream(self) -> bool {
        (Kind::PointStream..=Kind::TriangleStream).contains(&self)
    }

    pub fn is_patch(self) -> bool {
        matches!(self, Kind::InputPatch | Kind::OutputPatch)
    }

    pub fn is_structured(self) -> bool {
        matches!(self, Kind::StructuredBuffer | Kind::RWStructuredBuffer | Kind::AppendStructuredBuffer | Kind::ConsumeStructuredBuffer)
    }

    /// How many numbers a place in it has, without the layer.
    pub fn coordinates(self) -> usize {
        match self {
            Kind::Texture3D | Kind::TextureCube | Kind::TextureCubeArray | Kind::RWTexture3D | Kind::Sampler3D | Kind::SamplerCube => 3,
            Kind::Texture2D | Kind::Texture2DArray | Kind::Texture2DMS | Kind::Texture2DMSArray | Kind::RWTexture2D | Kind::RWTexture2DArray | Kind::Sampler2D | Kind::Sampler => 2,
            _ => 1,
        }
    }

    pub fn is_array(self) -> bool {
        matches!(self, Kind::Texture1DArray | Kind::Texture2DArray | Kind::Texture2DMSArray | Kind::TextureCubeArray | Kind::RWTexture1DArray | Kind::RWTexture2DArray)
    }

    pub fn is_multisampled(self) -> bool {
        matches!(self, Kind::Texture2DMS | Kind::Texture2DMSArray)
    }
}

/// How a pixel shader's input is interpolated.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Interpolation { pub flat: bool, pub linear: bool, pub centroid: bool, pub sample: bool } // linear: without perspective

/// `: NAME3`; the number is cut off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SemanticName { pub name: Name, pub index: u32, pub at: crate::report::Span }

#[derive(Clone, PartialEq, Debug)]
pub struct Member { pub name: Name, pub ty: Ty, pub called: Option<Name>, pub semantic: Option<SemanticName>, pub how: Interpolation, pub precise: bool }
/// `base`: the struct it extends, whose members are its first.
#[derive(Clone, PartialEq, Debug)]
pub struct Struct { pub name: Name, pub base: Option<(Ty, usize)>, pub members: Vec<Member>, pub methods: Vec<(Name, crate::tree::F)> }

pub struct Types {
    list: Vec<Type>,
    map: BTreeMap<Type, Ty>,
    leaves: Vec<u32>, // by type, see `leaves`
    depth: Vec<u32>,  // by type: how deep arrays and structs stand in each other
    pub structs: Vec<Struct>,
}

/// The numbers a value of one type has at most.
pub const LEAVES: u32 = 1 << 18;
pub const DEEPEST: u32 = 32;

impl Types {
    pub fn new() -> Types {
        let mut t = Types { list: Vec::new(), map: BTreeMap::new(), leaves: Vec::new(), depth: Vec::new(), structs: Vec::new() };
        let one = |s| Type::Number(s, Shape::One);
        for first in [Type::Void, one(Scalar::Bool), one(Scalar::Int), one(Scalar::Uint), one(Scalar::Float), one(Scalar::LitInt), one(Scalar::LitFloat), Type::Text, one(Scalar::Double), Type::List] {
            t.of(first);
        }
        t
    }

    /// The number of a type. A struct's members stand in `structs` before.
    pub fn of(&mut self, t: Type) -> Ty {
        if let Some(&n) = self.map.get(&t) {
            return n;
        }
        let (leaves, depth) = self.extent(t);
        let n = Ty(self.list.len() as u32);
        self.list.push(t);
        self.depth.push(depth);
        self.leaves.push(leaves);
        self.map.insert(t, n);
        n
    }

    pub fn get(&self, t: Ty) -> Type {
        self.list[t.0 as usize]
    }

    /// How many numbers a value has: a vector's components, a matrix row by
    /// row, elements and members one after the other. An object is one.
    /// `u32::MAX`: more than 32 bits can say.
    pub fn leaves(&self, t: Ty) -> u32 {
        self.leaves[t.0 as usize]
    }

    fn extent(&self, t: Type) -> (u32, u32) {
        let leaves = match t {
            Type::Void | Type::Text | Type::List => 0,
            Type::Number(_, s) => s.count() as u32,
            Type::Array(of, NO_END) => self.leaves(of),
            Type::Array(of, n) => self.leaves(of).saturating_mul(n),
            Type::Struct(n) => self.structs[n as usize].members.iter().fold(0, |sum, m| self.leaves(m.ty).saturating_add(sum)),
            Type::Object(_) => 1,
        };
        let depth = match t {
            Type::Array(of, _) => 1 + self.depth(of),
            Type::Struct(n) => 1 + self.structs[n as usize].members.iter().map(|m| self.depth(m.ty)).max().unwrap_or(0),
            _ => 0,
        };
        (leaves, depth)
    }

    /// A struct got another member.
    pub fn grow(&mut self, t: Ty, member: Member) {
        if let Type::Struct(n) = self.get(t) {
            self.structs[n as usize].members.push(member);
            (self.leaves[t.0 as usize], self.depth[t.0 as usize]) = self.extent(Type::Struct(n));
        }
    }

    /// A struct is complete: what was made of it before is measured again.
    pub fn settle(&mut self, t: Ty) {
        for k in t.0 as usize..self.list.len() {
            (self.leaves[k], self.depth[k]) = self.extent(self.list[k]);
        }
    }

    /// How deep arrays and structs stand in each other: at most [`DEEPEST`],
    /// as the checker sees to, so that types can be walked.
    pub fn depth(&self, t: Ty) -> u32 {
        self.depth[t.0 as usize]
    }

    /// The kind of number each leaf is; an object counts as a uint.
    pub fn scalars(&self, t: Ty, to: &mut Vec<Scalar>) {
        match self.get(t) {
            Type::Void | Type::Text | Type::List => {}
            Type::Number(s, shape) => to.extend((0..shape.count()).map(|_| s)),
            Type::Object(_) => to.push(Scalar::Uint),
            Type::Struct(n) => self.structs[n as usize].members.iter().for_each(|m| self.scalars(m.ty, to)),
            Type::Array(of, n) => {
                let first = to.len();
                self.scalars(of, to);
                let one = to[first..].to_vec();
                (1..if n == NO_END { 1 } else { n }).for_each(|_| to.extend_from_slice(&one));
            }
        }
    }

    /// The numbers of which the leaves are the components.
    pub fn shapes(&self, t: Ty, to: &mut Vec<Shape>) {
        match self.get(t) {
            Type::Void | Type::Text | Type::List => {}
            Type::Number(_, shape) => to.push(shape),
            Type::Object(_) => to.push(Shape::One),
            Type::Struct(n) => self.structs[n as usize].members.iter().for_each(|m| self.shapes(m.ty, to)),
            Type::Array(of, n) => (0..if n == NO_END { 1 } else { n }).for_each(|_| self.shapes(of, to)),
        }
    }

    /// The same but for how matrices lie in memory.
    pub fn same(&self, a: Ty, b: Ty) -> bool {
        a == b
            || match (self.get(a), self.get(b)) {
                (Type::Number(s, Shape::Matrix { rows, columns, .. }), Type::Number(t, Shape::Matrix { rows: r, columns: c, .. })) => (s, rows, columns) == (t, r, c),
                (Type::Array(a, n), Type::Array(b, m)) => n == m && self.same(a, b),
                _ => false,
            }
    }

    pub fn number(&mut self, s: Scalar, shape: Shape) -> Ty {
        self.of(Type::Number(s, shape))
    }

    pub fn vector(&mut self, s: Scalar, n: u8) -> Ty {
        self.of(Type::Number(s, if n == 1 { Shape::One } else { Shape::Vector(n) }))
    }

    /// Scalar and shape, of numbers.
    pub fn numeric(&self, t: Ty) -> Option<(Scalar, Shape)> {
        match self.get(t) {
            Type::Number(s, shape) => Some((s, shape)),
            _ => None,
        }
    }

    pub fn object(&self, t: Ty) -> Option<Object> {
        match self.get(t) {
            Type::Object(o) => Some(o),
            _ => None,
        }
    }

    /// The object behind arrays of it.
    pub fn object_in(&self, mut t: Ty) -> Option<Object> {
        while let Type::Array(of, _) = self.get(t) {
            t = of;
        }
        self.object(t)
    }

    pub fn members(&self, t: Ty) -> &[Member] {
        match self.get(t) {
            Type::Struct(n) => &self.structs[n as usize].members,
            _ => &[],
        }
    }

    /// The leaves that are objects, counted from `at`.
    pub fn objects(&self, t: Ty, at: u32, to: &mut Vec<(u32, Object)>) {
        match self.get(t) {
            Type::Object(o) => to.push((at, o)),
            Type::Array(of, n) if self.has_objects(of) => (0..if n == NO_END { 1 } else { n }).for_each(|k| self.objects(of, at + k * self.leaves(of), to)),
            Type::Struct(_) => {
                let mut at = at;
                for m in self.members(t) {
                    self.objects(m.ty, at, to);
                    at += self.leaves(m.ty);
                }
            }
            _ => {}
        }
    }

    /// Whether an object stands anywhere in it.
    pub fn has_objects(&self, t: Ty) -> bool {
        match self.get(t) {
            Type::Object(_) => true,
            Type::Array(of, _) => self.has_objects(of),
            Type::Struct(_) => self.members(t).iter().any(|m| self.has_objects(m.ty)),
            _ => false,
        }
    }

    /// As fxc's messages write it.
    pub fn name(&self, t: Ty, names: &Names) -> String {
        match self.get(t) {
            Type::Void => "void".into(),
            Type::Text => "string".into(),
            Type::List => "initializer list".into(),
            Type::Number(s, Shape::One) => s.name().into(),
            Type::Number(s, Shape::Vector(n)) => format!("{}{n}", s.name()),
            Type::Number(s, Shape::Matrix { rows, columns, row }) => format!("{}{}{rows}x{columns}", if row { "row_major " } else { "" }, s.name()),
            Type::Array(of, n) => {
                // The outer count stands first.
                let (mut of, mut counts) = (of, format!("[{}]", if n == NO_END { String::new() } else { n.to_string() }));
                while let Type::Array(more, n) = self.get(of) {
                    counts += &format!("[{n}]");
                    of = more;
                }
                self.name(of, names) + &counts
            }
            Type::Struct(n) => format!("struct {}", names.str(self.structs[n as usize].name)),
            Type::Object(o) if o.of == Ty::VOID => o.kind.name(),
            Type::Object(o) if o.count != 0 => format!("{}<{},{}>", o.kind.name(), self.name(o.of, names), o.count),
            Type::Object(o) => format!("{}<{}>", o.kind.name(), self.name(o.of, names)),
        }
    }
}
