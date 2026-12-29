//! The parser: goes through the tokens once and tells the checker what it
//! reads, in the order in which fxc does, so that the first error is the same.
//!
//! * here: tokens, and what stands outside of functions; `decl.rs`: names
//!   after a type, functions, structs; `types.rs`: types and the words before
//!   them; `stmt.rs`: statements; `expr.rs`: expressions; `skip.rs`: what only
//!   effects use, which is read and left out.
//!
//! **Depth.** Expressions, statements and what stands outside of functions
//! keep what is open in lists, not on the stack, and [`NEST`] bounds them.
//! Only types go into themselves (a struct in a struct, `Texture2D<vector<..>>`,
//! a struct in a method), at most [`TYPES`] deep.
//!
//! **Names.** `a::b` is one name here. What a namespace holds is known to the
//! checker by its whole name; the parser finds out which one a short name means.

mod decl;
mod expr;
mod skip;
mod stmt;
mod types;

use crate::check::Check;
use crate::names::{Name, kw};
use crate::pre::lex::{reach, write_punct};
use crate::pre::{PACK, Read, SAID, TREAT, treat};
use crate::report::{Got, Span, Stop};
use crate::token::{Punct, Tok, Token};
use crate::tree::Attribute;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Arguments;
use expr::How;

/// How deep statements and expressions nest.
const NEST: u32 = 128;
const TYPES: u32 = 16;
/// A prefix has at most so many characters, and so many `::`.
const PREFIX: (usize, usize) = (4096, 16);

/// Words that name nothing. Numbers' types (`float4`) are not among them:
/// a variable may have such a name.
const RESERVED: &str = "point line triangle lineadj triangleadj linear centroid nointerpolation noperspective \
    in out inout uniform extern static const volatile shared groupshared inline export row_major column_major snorm unorm unsigned signed \
    if else for while do switch case default break continue return discard true false NULL void string String vector matrix \
    struct class interface typedef cbuffer tbuffer namespace register packoffset \
    sampler_state stateblock stateblock_state pass Pass PASS technique Technique TECHNIQUE technique10 Technique10 technique11 Technique11 fxgroup \
    compile compile_fragment asm ASM asm_fragment decl pixelfragment vertexfragment \
    goto auto enum union template typename sizeof using virtual operator private protected public new delete try catch throw friend mutable explicit \
    reinterpret_cast static_cast const_cast dynamic_cast \
    Buffer Texture1D Texture1DArray Texture2D Texture2DArray Texture2DMS Texture2DMSArray Texture3D TextureCube TextureCubeArray \
    ByteAddressBuffer StructuredBuffer RWBuffer RWTexture1D RWTexture1DArray RWTexture2D RWTexture2DArray RWTexture3D RWByteAddressBuffer RWStructuredBuffer \
    AppendStructuredBuffer ConsumeStructuredBuffer RasterizerOrderedBuffer RasterizerOrderedTexture1D RasterizerOrderedTexture1DArray \
    RasterizerOrderedTexture2D RasterizerOrderedTexture2DArray RasterizerOrderedTexture3D RasterizerOrderedByteAddressBuffer RasterizerOrderedStructuredBuffer \
    SamplerState SamplerComparisonState sampler sampler1D sampler2D sampler3D samplerCUBE texture texture1D texture2D texture3D textureCUBE \
    PointStream LineStream TriangleStream InputPatch OutputPatch \
    BlendState DepthStencilState RasterizerState RenderTargetView DepthStencilView VertexShader PixelShader vertexshader pixelshader \
    GeometryShader HullShader DomainShader ComputeShader";

/// Types of effects: what is declared with them is left out.
const EFFECTS: &str = "BlendState DepthStencilState RasterizerState RenderTargetView DepthStencilView VertexShader PixelShader vertexshader pixelshader \
    VERTEXSHADER PIXELSHADER GeometryShader HullShader DomainShader ComputeShader stateblock pixelfragment vertexfragment";

pub struct Parser<'c, 'a> {
    check: &'c mut Check<'a>,
    tokens: Vec<Token>,
    pos: usize,
    /// The token before.
    before: Span,
    /// What `#pragma pack_matrix` goes back to.
    pack_rows: bool,
    reserved: BTreeSet<Name>,
    effects: BTreeSet<Name>,
    depth: u32,
    types: u32,
    /// What the last type was called, see `Variable::called`.
    called: Option<Name>,
    /// Open loops (true) and switches (false).
    within: Vec<bool>,
    /// Open constant buffers.
    buffers: u32,
    /// The namespaces around, `a::b`, and a struct's name.
    prefix: String,
    /// What was declared outside of functions, with such a prefix.
    globals: BTreeSet<Name>,
    /// Names of the function's own: they come first.
    locals: BTreeSet<Name>,
    in_function: bool,
    /// Methods whose bodies wait for the end of their struct.
    later: Vec<decl::Later>,
    /// An error that comes now stands alone; after others, `return` has one more.
    only_error: bool,
    /// The last error was one of the grammar: what follows the next `;` can be read.
    syntax: bool,
    /// What the preprocessor said, and how much of it is written.
    said: Vec<String>,
    heard: usize,
    /// The tokens end where it stopped.
    stopped: bool,
}

/// What is open outside of functions.
enum Around {
    Buffer,
    /// A namespace; this was the prefix before.
    Space(String),
}

fn set(words: &str, check: &mut Check) -> BTreeSet<Name> {
    words.split_ascii_whitespace().map(|w| check.names.of(w)).collect()
}

pub fn parse(read: Read, check: &mut Check) -> Got<()> {
    let mut reserved = set(RESERVED, check);
    if check.model >= (5, 1) {
        reserved.extend(set("ConstantBuffer TextureBuffer", check));
    }
    let effects = set(EFFECTS, check);
    let tokens = whole_names(read.tokens, &reserved, check);
    let pack_rows = check.pack_rows;
    let mut p = Parser {
        check,
        tokens,
        pos: 0,
        before: Span::default(),
        pack_rows,
        reserved,
        effects,
        depth: 0,
        types: 0,
        called: None,
        within: Vec::new(),
        buffers: 0,
        prefix: String::new(),
        globals: BTreeSet::new(),
        locals: BTreeSet::new(),
        in_function: false,
        later: Vec::new(),
        only_error: false,
        syntax: false,
        said: read.said,
        heard: 0,
        stopped: read.stopped,
    };
    p.settle();
    let done = p.program();
    p.hear(usize::MAX);
    if p.stopped || p.check.report.failed() { Err(Stop) } else { done }
}

/// `a::b` and `::a` become one name.
fn whole_names(tokens: Vec<Token>, reserved: &BTreeSet<Name>, check: &mut Check) -> Vec<Token> {
    const COLONS: Tok = Tok::Punct(Punct::DoubleColon);
    if !tokens.iter().any(|t| t.tok == COLONS) {
        return tokens;
    }
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut from = tokens.into_iter().peekable();
    while let Some(t) = from.next() {
        let after = from.peek().map(|t| t.tok);
        let (mut text, mut at) = match (t.tok, after) {
            (Tok::Name(n), Some(COLONS)) if n != kw::EMPTY && !reserved.contains(&n) => (check.names.string(n), t.at),
            (COLONS, Some(Tok::Name(_))) => (String::from("::"), t.at),
            _ => {
                out.push(t);
                continue;
            }
        };
        while let Some(&next) = from.peek() {
            match next.tok {
                COLONS if !text.ends_with(':') => text.push_str("::"),
                Tok::Name(n) if text.ends_with(':') => text.push_str(check.names.str(n)),
                _ => break,
            }
            at = reach(at, next.at);
            from.next();
        }
        out.push(Token { at, tok: Tok::Name(check.names.of(&text)) });
    }
    out
}

impl Parser<'_, '_> {
    // ---- Tokens ----

    fn tok(&self) -> Tok {
        self.tokens.get(self.pos).map_or(Tok::End, |t| t.tok)
    }

    fn at(&self) -> Span {
        self.tokens.get(self.pos).or(self.tokens.last()).map_or_else(Span::default, |t| t.at)
    }

    /// How many tokens a `#pragma` takes at `pos`.
    fn mark(&self, pos: usize) -> usize {
        match self.tokens.get(pos).map(|t| t.tok) {
            Some(Tok::Punct(PACK | SAID)) => 2,
            Some(Tok::Punct(TREAT)) => 3,
            _ => 0,
        }
    }

    /// Carries out the `#pragma`s that stand here.
    fn settle(&mut self) {
        loop {
            let length = self.mark(self.pos);
            let tok = |k: usize| self.tokens.get(self.pos + k).map(|t| t.tok);
            match (length, tok(1), tok(2)) {
                (2, Some(Tok::Int(n, _)), _) => self.hear(n as usize + 1),
                (2, Some(Tok::Name(word)), _) => self.check.pack_rows = if word == kw::EMPTY { self.pack_rows } else { word == kw::ROW_MAJOR },
                (3, Some(Tok::Name(how)), Some(Tok::Int(number, _))) => treat(&mut self.check.report, how, number),
                _ => return,
            }
            self.pos += length;
        }
    }

    /// Writes the preprocessor's messages up to the n-th.
    fn hear(&mut self, n: usize) {
        for text in self.said.get(self.heard..n.min(self.said.len())).unwrap_or(&[]) {
            self.check.report.text.push_str(text);
            self.heard += 1;
        }
    }

    /// The token after this one.
    fn peek(&self) -> Tok {
        let mut pos = self.pos + 1;
        loop {
            match self.mark(pos) {
                0 => return self.tokens.get(pos).map_or(Tok::End, |t| t.tok),
                length => pos += length,
            }
        }
    }

    fn bump(&mut self) {
        self.before = self.at();
        if self.tok() != Tok::End {
            self.pos += 1;
            self.settle();
        }
    }

    fn is(&self, p: Punct) -> bool {
        self.tok() == Tok::Punct(p)
    }

    fn eat(&mut self, p: Punct) -> bool {
        let there = self.is(p);
        if there {
            self.bump();
        }
        there
    }

    fn expect(&mut self, p: Punct) -> Got<Span> {
        let at = self.at();
        if self.eat(p) { Ok(at) } else { Err(self.unexpected()) }
    }

    fn word(&self) -> Option<Name> {
        match self.tok() {
            Tok::Name(n) => Some(n),
            _ => None,
        }
    }

    /// A name that is free to be given.
    fn new_name(&mut self) -> Got<(Name, Span)> {
        match self.word() {
            Some(n) if !self.reserved.contains(&n) => {
                let at = self.at();
                self.bump();
                Ok((n, at))
            }
            _ => Err(self.unexpected()),
        }
    }

    // ---- Errors ----

    fn error(&mut self, at: Span, number: u32, words: Arguments) -> Stop {
        self.only_error = true;
        self.syntax = false;
        self.check.report.error(at, number, words)
    }

    /// The token that is there cannot be there.
    fn unexpected(&mut self) -> Stop {
        if self.stopped && self.tok() == Tok::End {
            self.only_error = true;
            return Stop;
        }
        let (at, mut text) = (self.at(), String::new());
        let what = match self.tok() {
            Tok::End => "end of file",
            Tok::Int(..) => "integer constant",
            Tok::Float(..) => "float constant",
            Tok::Text(_) => "string constant",
            Tok::Name(n) => {
                text = self.check.names.string(n);
                "token"
            }
            Tok::Punct(p) => {
                write_punct(p, &mut text);
                "token"
            }
        };
        let stop = if text.starts_with(|c| c >= '\u{80}') {
            self.error(at, 3000, format_args!("Illegal character in shader file"))
        } else if what == "token" {
            self.error(at, 3000, format_args!("syntax error: unexpected token '{text}'"))
        } else {
            self.error(at, 3000, format_args!("syntax error: unexpected {what}"))
        };
        self.syntax = true;
        stop
    }

    /// Goes on behind the next `to`, if there is one and the error was one of
    /// the grammar.
    fn recover(&mut self, to: Punct) -> bool {
        if !core::mem::take(&mut self.syntax) {
            return false;
        }
        while self.tok() != Tok::End && !self.is(to) {
            self.bump();
        }
        self.eat(to)
    }

    fn unrecognized(&mut self, at: Span, name: Name) -> Stop {
        let text = self.check.names.text(name);
        self.error(at, 3000, format_args!("unrecognized identifier '{text}'"))
    }

    /// One level more that is open.
    fn deeper(&mut self) -> Got<()> {
        self.depth += 1;
        if self.depth <= NEST {
            return Ok(());
        }
        let at = self.at();
        Err(self.error(at, 3000, format_args!("syntax error: nesting is too deep")))
    }

    // ---- Names with `::` ----

    /// A name that is declared here, as the checker knows it.
    fn full_name(&mut self, name: Name) -> Name {
        if self.in_function {
            return name;
        }
        let mut whole = name;
        if !self.prefix.is_empty() {
            let text = format!("{}::{}", self.prefix, self.check.names.str(name));
            whole = self.check.names.of(&text);
        }
        self.globals.insert(whole);
        whole
    }

    /// The prefix within `name`, which is a namespace or struct here.
    fn inside(&mut self, name: &str) -> Got<String> {
        let whole = if self.prefix.is_empty() { name.into() } else { format!("{}::{name}", self.prefix) };
        if whole.len() > PREFIX.0 || whole.matches("::").count() > PREFIX.1 {
            let at = self.before;
            return Err(self.error(at, 3000, format_args!("syntax error: nesting is too deep")));
        }
        Ok(whole)
    }

    /// Which name a short one means: the innermost namespace's that has it.
    fn meant(&mut self, name: Name) -> Name {
        if let Some(short) = self.check.names.text(name).strip_prefix("::") {
            let short = self.check.names.of(short);
            return if self.globals.contains(&short) { short } else { name };
        }
        if self.prefix.is_empty() || self.locals.contains(&name) {
            return name;
        }
        let mut around = self.prefix.as_str();
        loop {
            let whole = format!("{around}::{}", self.check.names.str(name));
            let whole = self.check.names.of(&whole);
            if self.globals.contains(&whole) {
                return whole;
            }
            match around.rfind("::") {
                Some(n) => around = around.get(..n).unwrap_or(""),
                None => return name,
            }
        }
    }

    // ---- Outside of functions ----

    fn program(&mut self) -> Got<()> {
        let mut around: Vec<Around> = Vec::new();
        loop {
            if around.is_empty() && self.tok() == Tok::End {
                return Ok(());
            }
            if !around.is_empty() && self.eat(Punct::CloseBrace) {
                self.depth -= 1;
                match around.pop() {
                    Some(Around::Buffer) => {
                        self.buffers -= 1;
                        self.check.close_buffer();
                    }
                    Some(Around::Space(before)) => self.prefix = before,
                    None => {}
                }
                continue;
            }
            if let Some(more) = self.item()? {
                self.deeper()?;
                around.push(more);
            }
        }
    }

    /// One declaration, or the head of what holds others.
    fn item(&mut self) -> Got<Option<Around>> {
        if self.eat(Punct::Semicolon) {
            return Ok(None);
        }
        let attributes = self.attributes()?;
        let free = attributes.is_empty();
        match self.word() {
            Some(kw::TYPEDEF) if free => self.typedef()?,
            Some(n @ (kw::CBUFFER | kw::TBUFFER)) if free => {
                self.buffer(n == kw::TBUFFER)?;
                return Ok(Some(Around::Buffer));
            }
            Some(kw::NAMESPACE) if free => {
                self.bump();
                let (name, _) = self.new_name()?;
                self.expect(Punct::OpenBrace)?;
                let name = self.check.names.text(name);
                let inner = self.inside(&name)?;
                return Ok(Some(Around::Space(core::mem::replace(&mut self.prefix, inner))));
            }
            Some(kw::INTERFACE) if free => {
                self.structure(true)?;
                self.expect(Punct::Semicolon)?;
            }
            Some(n) if free && self.is_technique(n) => self.technique()?,
            Some(n) if free && self.effects.contains(&n) => self.effect()?,
            _ => self.declaration(attributes)?,
        }
        Ok(None)
    }

    /// `cbuffer Name : register(b0) {`.
    fn buffer(&mut self, texture: bool) -> Got<()> {
        self.bump();
        let (name, at) = self.new_name()?;
        let mut binds = self.binds(false)?;
        if let Some(s) = binds.semantic.take() {
            self.check.report.warning(s.at, 3202, format_args!("usage semantics do not apply to cbuffers"))?;
        }
        self.annotations()?;
        self.expect(Punct::OpenBrace)?;
        self.buffers += 1;
        self.check.open_buffer(at, texture, name, binds)
    }

    /// `[numthreads(8, 8, 1)]`, any number of them.
    fn attributes(&mut self) -> Got<Vec<Attribute>> {
        let mut all = Vec::new();
        while self.is(Punct::OpenSquare) {
            let start = self.at();
            self.bump();
            if self.eat(Punct::CloseSquare) {
                continue;
            }
            let (name, _) = self.new_name()?;
            let mut values = Vec::new();
            if self.eat(Punct::OpenParen) {
                loop {
                    values.push(self.expr(How::Item)?.0);
                    if !self.eat(Punct::Comma) {
                        break;
                    }
                }
                self.expect(Punct::CloseParen)?;
            }
            let end = self.expect(Punct::CloseSquare)?;
            all.push(Attribute { name, at: reach(start, end), values });
        }
        Ok(all)
    }
}
