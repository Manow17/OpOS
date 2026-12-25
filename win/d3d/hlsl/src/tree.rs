//! What the source says, once every name is resolved and every conversion is
//! written out: the checker (`check/`) builds it while the parser reads, the
//! lowering (`lower/`) makes the shader form of it.
//!
//! Expressions, statements and variables lie in lists and name each other by
//! number, so nothing here is dropped or walked as deep as the source nests.

use crate::names::Name;
use crate::report::Span;
use crate::types::{Interpolation, Object, SemanticName, Ty, Types};
use alloc::rc::Rc;
use alloc::vec::Vec;

/// An expression, a statement, a variable, a function.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)] pub struct E(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)] pub struct S(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)] pub struct V(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)] pub struct F(pub u32);

/// A value known now, leaf by leaf (`Types::leaves`). Each holds the bits of
/// the form's type: a Bool 0 or 1, whole numbers 32 bits (literals too: they
/// wrap), floats f32's bits, doubles and float literals f64's.
pub type Known = Rc<[u64]>;

#[derive(Clone, PartialEq, Debug)]
pub struct Expr {
    pub at: Span,
    pub ty: Ty,
    pub known: Option<Known>,
    /// It can stand left of `=`.
    pub place: bool,
    pub kind: What,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unary { Neg, Not, Flip } // -a, !a, ~a

/// On numbers of one type, component by component.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binary { Add, Sub, Mul, Div, Rem, Shl, Shr, And, Or, Xor, Less, LessEqual, Greater, GreaterEqual, Equal, NotEqual, Both, Either } // the two last: && and ||, which work out both sides

impl Binary {
    pub fn compares(self) -> bool {
        matches!(self, Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual | Binary::Equal | Binary::NotEqual)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    /// `Expr::known` is all of it.
    Constant,
    Variable(V),
    Unary(Unary, E),
    /// Both sides have the same type; of a comparison and of && and || the result is bool.
    Binary(Binary, E, E),
    /// `on` is bool, one or as many as the two have; both are worked out.
    Choose { on: E, yes: E, no: E },
    /// To the expression's own type: another kind of number, one spread out over a vector,
    /// the rest cut off, a scalar over a struct (`(S)0`), or leaf by leaf.
    Convert(E),
    /// The leaves of all, one after the other, each as the leaf of the type it
    /// becomes: `float4(a, b)`, `{ a, b }`.
    Make(Vec<E>),
    /// Leaves of a vector, scalar or matrix.
    Pick(E, Vec<u8>),
    Member(E, u32),
    /// The first leaves of a struct, as the one it was made from: a base's method is called.
    Front(E),
    /// Of an array, vector, matrix, buffer, texture, patch or resource array; the number is uint or int, for textures a vector.
    Index(E, E),
    /// `Texture.mips[level][at]`, `Texture.sample[n][at]`.
    Mips { of: E, level: E, at: E },
    Assign(E, E),
    /// `to = (type of to)(((type of by) to) op by)`, `to` worked out once.
    Change(Binary, E, E),
    /// ++ and --.
    Step { of: E, down: bool, after: bool },
    Comma(E, E),
    /// An argument for `out` and `inout` is a place of just the parameter's
    /// type, or a `Convert` of a place, which the lowering turns around.
    Call(F, Vec<E>),
    Intrinsic(crate::check::intrinsics::Intrinsic, Vec<E>),
    Method(crate::check::methods::Method, E, Vec<E>),
    /// `{ ... }` that has met no type yet; never reaches the lowering.
    List(Vec<E>),
}

impl What {
    /// Every expression right inside.
    pub fn parts(&self, each: &mut dyn FnMut(E)) {
        match self {
            What::Constant | What::Variable(_) => {}
            What::Unary(_, a) | What::Convert(a) | What::Pick(a, _) | What::Member(a, _) | What::Front(a) | What::Step { of: a, .. } => each(*a),
            What::Binary(_, a, b) | What::Index(a, b) | What::Assign(a, b) | What::Change(_, a, b) | What::Comma(a, b) => [*a, *b].into_iter().for_each(each),
            What::Choose { on: a, yes: b, no: c } | What::Mips { of: a, level: b, at: c } => [*a, *b, *c].into_iter().for_each(each),
            What::Make(all) | What::List(all) | What::Call(_, all) | What::Intrinsic(_, all) => all.iter().copied().for_each(each),
            What::Method(_, of, all) => {
                each(*of);
                all.iter().copied().for_each(each);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Hint { #[default] None, Branch, Flatten, Loop, Unroll(u32), FastOpt, ForceCase, Call, AllowAccess } // Unroll(0): as often as it takes

#[derive(Clone, PartialEq, Debug)]
pub struct Stmt { pub at: Span, pub kind: Do, pub slopes: bool } // slopes: as `Inside`

#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    Nothing,
    Expr(E),
    /// Makes the variable anew; without a value it holds anything (0).
    Declare(V, Option<E>),
    Block(Vec<S>),
    If { on: E, then: S, other: Option<S>, hint: Hint, inside: Inside },
    /// `first` runs once; then, until `on` fails, `body` and `step`.
    /// `late`: `do ... while`, which asks after the body.
    Loop { first: Vec<S>, on: Option<E>, step: Option<E>, body: S, late: bool, hint: Hint, inside: Inside },
    Switch { on: E, cases: Vec<Case>, hint: Hint, inside: Inside },
    Break,
    Continue,
    Return(Option<E>),
    Discard,
}

/// `None`: default. Without statements it goes on with the next one's.
#[derive(Clone, PartialEq, Debug)]
pub struct Case { pub labels: Vec<Option<u32>>, pub body: Vec<S> }

/// What a statement does with those inside, and with the functions called there.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Inside {
    /// Variables from outside that are written, sorted.
    pub writes: Vec<V>,
    /// Slopes between pixels are asked for (`ddx`, `Sample`).
    pub slopes: bool,
    /// Something must be known when compiled: an offset, a register's number.
    pub literal: bool,
    /// It has more than sums: ways that part, arrays, calls that write.
    pub busy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Local,
    Parameter { takes: bool, gives: bool },
    /// Outside of functions and `static`, or `static` in one: lives as long as the shader runs.
    Static,
    /// `groupshared`.
    Shared,
    /// In a constant buffer (of `Program::buffers`), at a byte of it.
    Constant { buffer: u32, offset: u32 },
    /// Of `Program::resources`.
    Resource(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Variable {
    pub name: Name,
    pub at: Span,
    pub ty: Ty,
    /// What the source calls the type, or its element, where that is not the type's own name.
    pub called: Option<Name>,
    pub role: Role,
    pub constant: bool, // `const`, or a constant buffer's
    pub precise: bool,
    pub semantic: Option<SemanticName>,
    pub how: Interpolation,
    /// What a `const` or an unchanged `static` begins with, when that is known; a constant's default.
    pub known: Option<Known>,
    /// A constant that compatibility mode lets the shader write: it works on a copy.
    pub written: bool,
    /// Something writes it after its first value.
    pub changed: bool,
    pub uniform: bool,
    /// A static's first value.
    pub first: Option<E>,
}

/// `cbuffer`, `tbuffer`, `ConstantBuffer<T>`, `$Globals`, `$Params`.
#[derive(Clone, PartialEq, Debug)]
pub struct Buffer {
    pub name: Name,
    pub at: Span,
    pub texture: bool, // tbuffer
    pub register: Option<(u32, u32)>, // number, space
    pub members: Vec<V>,
    pub bytes: u32,
    pub count: u32, // more than one: an array of ConstantBuffer<T>
    /// `ConstantBuffer<T>`: T, whose members are the buffer's own.
    pub whole: Option<Ty>,
}

/// A texture, buffer, sampler.
#[derive(Clone, PartialEq, Debug)]
pub struct Resource {
    pub var: V,
    pub register: Option<(u32, u32)>, // number, space
    /// Direct3D 9's samplers have a texture's register too.
    pub texture: Option<(u32, u32)>,
    pub coherent: bool,
    /// Which leaves of a struct, or of an array of them, these are: all of one
    /// class. None: the variable is nothing else.
    pub parts: Vec<(u32, Object)>,
    /// A register of another class that the variable was given.
    pub other: Option<Name>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Function {
    pub name: Name,
    pub at: Span,
    pub ty: Ty,
    pub params: Vec<V>,
    pub defaults: Vec<Option<E>>,
    pub semantic: Option<SemanticName>,
    pub precise: bool,
    pub attributes: Vec<Attribute>,
    /// None: only announced so far.
    pub body: Option<Vec<S>>,
    pub inside: Inside,
    /// Of a method: the object, `inout`, the first of `params`.
    pub this: Option<V>,
    /// The struct whose method it is.
    pub owner: Option<Ty>,
    /// `triangle`, `line` and so on, of a geometry shader's input: the word.
    pub primitive: Option<Name>,
}

/// `[name(values)]`.
#[derive(Clone, PartialEq, Debug)]
pub struct Attribute { pub name: Name, pub at: Span, pub values: Vec<E> }

pub struct Program {
    pub types: Types,
    pub exprs: Vec<Expr>,
    pub stmts: Vec<Stmt>,
    pub vars: Vec<Variable>,
    pub functions: Vec<Function>,
    pub buffers: Vec<Buffer>, // the first is `$Globals`
    pub resources: Vec<Resource>,
}

impl Program {
    pub fn new() -> Program {
        Program { types: Types::new(), exprs: Vec::new(), stmts: Vec::new(), vars: Vec::new(), functions: Vec::new(), buffers: Vec::new(), resources: Vec::new() }
    }
    pub fn expr(&self, e: E) -> &Expr {
        &self.exprs[e.0 as usize]
    }
    pub fn stmt(&self, s: S) -> &Stmt {
        &self.stmts[s.0 as usize]
    }
    pub fn var(&self, v: V) -> &Variable {
        &self.vars[v.0 as usize]
    }
    /// What one element of a resource is.
    pub fn object(&self, resource: u32, element: u32) -> Option<Object> {
        let r = self.resources.get(resource as usize)?;
        match r.parts.get(element as usize) {
            Some(part) => Some(part.1),
            None => self.types.object_in(self.var(r.var).ty),
        }
    }
    pub fn function(&self, f: F) -> &Function {
        &self.functions[f.0 as usize]
    }
}
