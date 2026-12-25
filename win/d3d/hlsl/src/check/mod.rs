//! What the source means. The parser calls it for every type, declaration,
//! expression and statement it has read, in the order of the source, so
//! errors come where fxc has them; what it answers with lies in
//! [`Check::p`], the tree.
//!
//! * here: names in scope, building nodes; `kinds.rs`: what a name says as a
//!   type; `decl.rs`: variables, structs, buffers, functions; `bind.rs`:
//!   registers, and where constants lie; `call.rs`: which function.
//! * `ops.rs`: operators and subscripts; `convert.rs`: conversions;
//!   `known.rs`: constants.
//! * `intrinsics.rs`, `methods.rs`: the functions of the language and of its objects.
//! * `entry.rs`: what the shader's own function says of the shader.

pub mod bind;
mod call;
mod convert;
mod decl;
pub mod entry;
pub mod intrinsics;
mod kinds;
pub mod known;
pub mod methods;
mod ops;

pub use decl::{Binds, Mods, Param, Register};
pub use entry::Entry;
pub use ops::Mark;

use crate::names::{Name, Names};
use crate::report::{Report, Span};
use crate::tree::{Buffer, E, Expr, F, Program, V, What};
use crate::types::{Scalar, Shape, Ty};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

/// `D3DCOMPILE_ENABLE_BACKWARDS_COMPATIBILITY`, `D3DCOMPILE_WARNINGS_ARE_ERRORS`,
/// `D3DCOMPILE_PACK_MATRIX_ROW_MAJOR`.
pub const COMPATIBLE: u32 = 1 << 12;
const STRICT: u32 = 1 << 18;
const PACK_ROWS: u32 = 1 << 3;

/// What a name stands for.
#[derive(Clone, PartialEq, Debug)]
pub enum Meaning {
    Var(V),
    Type(Ty),
    /// All of that name, the latest last.
    Functions(Vec<F>),
    /// In a struct's method: one of its members.
    Member(u32),
}

pub struct Check<'a> {
    pub names: Names,
    pub report: Report,
    pub p: Program,
    pub stage: Stage,
    pub model: (u8, u8),
    pub flags: u32,
    /// Matrices lie row by row unless they say otherwise.
    pub pack_rows: bool,
    entry: &'a str,
    /// The profile as written.
    profile: &'a str,
    scopes: Vec<BTreeMap<Name, Meaning>>,
    built: BTreeMap<Name, Option<Ty>>,
    /// Structs whose braces are open, functions likewise.
    structs: Vec<decl::Body>,
    pub interfaces: BTreeSet<Ty>,
    open: Vec<decl::Open>,
    /// The constant buffers whose braces are open.
    inside: Vec<u32>,
    /// What a typedef's name calls a type; an array's: its element's name.
    pub typedefs: BTreeMap<Name, Option<Name>>,
    written: Vec<V>,
    slopes: u32,
    slopes_before: u32,
    literals: u32,
    busy: u32,
    /// Where the first attribute of the shader's function stands.
    first_attribute: Option<Span>,
    /// A constant declared `const` outside of functions, until its value comes.
    fixed: Option<V>,
    /// Members of constant buffers with a register of another class.
    placed: BTreeSet<V>,
    /// Registers of parameters: they count for the entry's.
    params: Vec<(V, Binds)>,
}

impl<'a> Check<'a> {
    pub fn new(entry: &'a str, profile: &'a str, flags: u32) -> Check<'a> {
        let (mut names, mut p) = (Names::new(), Program::new());
        p.buffers.push(Buffer { name: names.of("$Globals"), at: Span::default(), texture: false, register: None, members: Vec::new(), bytes: 0, count: 1, whole: None });
        Check {
            names,
            report: Report::new(flags & STRICT != 0),
            p,
            stage: Stage::Pixel,
            model: (5, 0),
            flags,
            pack_rows: flags & PACK_ROWS != 0,
            entry,
            profile,
            scopes: vec![BTreeMap::new()],
            built: BTreeMap::new(),
            structs: Vec::new(),
            interfaces: BTreeSet::new(),
            open: Vec::new(),
            inside: Vec::new(),
            typedefs: BTreeMap::new(),
            written: Vec::new(),
            slopes: 0,
            slopes_before: 0,
            literals: 0,
            busy: 0,
            first_attribute: None,
            fixed: None,
            placed: BTreeSet::new(),
            params: Vec::new(),
        }
    }

    // ---- Names ----

    pub fn open(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    pub fn close(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    /// How many are open.
    pub fn scopes(&self) -> usize {
        self.scopes.len()
    }

    /// Closes those that a faulty statement left open.
    pub fn close_to(&mut self, open: usize) {
        self.scopes.truncate(open.max(1));
    }

    fn find(&self, name: Name) -> Option<&Meaning> {
        self.scopes.iter().rev().find_map(|s| s.get(&name))
    }

    /// In the scope that is open now.
    fn put(&mut self, name: Name, what: Meaning) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name, what);
        }
    }

    fn here(&self, name: Name) -> Option<&Meaning> {
        self.scopes.last().and_then(|s| s.get(&name))
    }

    /// The object whose method is being read.
    fn this(&self) -> Option<V> {
        self.open.last().and_then(|o| self.p.function(o.function).this)
    }

    // ---- Nodes ----

    pub fn ty(&self, e: E) -> Ty {
        self.p.expr(e).ty
    }

    pub fn at(&self, e: E) -> Span {
        self.p.expr(e).at
    }

    pub fn numeric(&self, e: E) -> Option<(Scalar, Shape)> {
        self.p.types.numeric(self.ty(e))
    }

    pub fn type_name(&self, t: Ty) -> String {
        self.p.types.name(t, &self.names)
    }

    pub fn expr(&mut self, at: Span, ty: Ty, kind: What) -> E {
        self.p.exprs.push(Expr { at, ty, known: None, place: false, kind });
        E(self.p.exprs.len() as u32 - 1)
    }
}
