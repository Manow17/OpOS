//! Readable names of MSVC-decorated types, as `type_info::name()` gives
//! them: Microsoft's runtime undecorates the name after its leading `.`
//! (`__unDName` with UNDNAME_32_BIT_DECODE | UNDNAME_TYPE_ONLY) and drops
//! trailing spaces. The host tests compare this with the host's
//! vcruntime140.dll.
//!
//! Understood: the built-in types; classes, structs, unions and enums with
//! their scopes (back-references to earlier names included, anonymous
//! namespaces); templates with type and integer arguments; pointers and
//! references (with `__ptr64` and their qualifiers), pointers to members,
//! arrays, functions and pointers to (member) functions. Anything else
//! (local classes and lambdas, whose names hold a function's decorated
//! name; templates with pointer or floating-point arguments; noexcept
//! function types) gives None: the caller shows the decorated name.
//!
//! Decorated types read left to right from the outside in (a pointer, then
//! what it points to), but a C declarator nests the other way (`int (*)[4]`),
//! so a type is parsed into a small tree first and then written out with
//! the declarator built from the outside layers.

use alloc::boxed::Box;
use alloc::vec::Vec;

/// The readable name of the decorated type `decorated` (without the
/// leading `.`), or None if it uses something not understood here.
pub fn type_name(decorated: &[u8]) -> Option<Vec<u8>> {
    let mut p = Parser { s: decorated, i: 0, names: Vec::new(), args: Vec::new(), depth: 0 };
    let t = if decorated.starts_with(b"?A") {
        p.i = 2;
        let t = p.ty()?;
        if !matches!(t, Ty::Class(..)) {
            return None;
        }
        t
    } else {
        p.ty()?
    };
    if p.i != decorated.len() {
        return None;
    }
    let mut out = Vec::new();
    render(&t, &[], &mut out);
    while out.last() == Some(&b' ') {
        out.pop();
    }
    Some(out)
}

/// Qualifier bits.
const CONST: u8 = 1;
const VOLATILE: u8 = 2;

fn cv_text(cv: u8) -> &'static [u8] {
    match cv & 3 {
        CONST => b"const",
        VOLATILE => b"volatile",
        3 => b"const volatile",
        _ => b"",
    }
}

/// A parsed type.
enum Ty {
    /// A built-in type, or text already written out (a back-reference).
    Simple(Vec<u8>),
    /// A class, struct, union or enum: "struct a::b".
    Class(Vec<u8>),
    /// A type with qualifiers of its own (`$$C`, a pointer's target).
    Cv(u8, Box<Ty>),
    /// A data pointer, reference or pointer to a data member.
    Ptr(Ptr),
    /// A pointer to a function (`P6`): no `__ptr64` is written.
    FnPtr { cv: u8, func: Box<Ty> },
    /// A function type.
    Func(Func),
    Array { dims: Vec<u64>, elem: Box<Ty> },
    /// An empty template parameter pack.
    Empty,
}

struct Ptr {
    /// `*`, `&` or `&&`.
    sym: &'static [u8],
    /// The pointer's own qualifiers.
    cv: u8,
    ptr64: bool,
    restrict: bool,
    /// The class of a pointer to member.
    member: Option<Vec<u8>>,
    to: Box<Ty>,
}

struct Func {
    cc: &'static [u8],
    ret: Box<Ty>,
    /// The parameter list as written: "int,char", "void", "int,...".
    args: Vec<u8>,
    /// For a pointer to member function: the class and the qualifiers of
    /// `this`.
    member: Option<(Vec<u8>, u8)>,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    /// Names seen so far, for back-references `0`-`9` in names.
    names: Vec<Vec<u8>>,
    /// Parameter types seen so far (those longer than one character), for
    /// back-references `0`-`9` in parameter and template argument lists.
    args: Vec<Vec<u8>>,
    /// How deep the types being parsed nest (bounded, so that no input
    /// exhausts the stack).
    depth: u32,
}

/// The deepest nesting of types parsed.
const MAX_DEPTH: u32 = 64;

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }

    fn eat(&mut self, prefix: &[u8]) -> bool {
        if self.s[self.i..].starts_with(prefix) {
            self.i += prefix.len();
            true
        } else {
            false
        }
    }

    /// An identifier up to its `@`.
    fn ident(&mut self) -> Option<&[u8]> {
        let start = self.i;
        let len = self.s[start..].iter().position(|&c| c == b'@')?;
        self.i = start + len + 1;
        (len > 0).then(|| &self.s[start..start + len])
    }

    /// An encoded number: `0`-`9` for 1-10, else hexadecimal digits `A`-`P`
    /// up to `@`; `?` first makes it negative.
    fn number(&mut self) -> Option<(bool, u64)> {
        let negative = self.eat(b"?");
        let c = self.next()?;
        if c.is_ascii_digit() {
            return Some((negative, u64::from(c - b'0') + 1));
        }
        let mut v: u64 = 0;
        let mut c = c;
        loop {
            match c {
                b'A'..=b'P' => v = v.checked_mul(16)? | u64::from(c - b'A'),
                b'@' => return Some((negative, v)),
                _ => return None,
            }
            c = self.next()?;
        }
    }

    fn remember(list: &mut Vec<Vec<u8>>, text: &[u8]) {
        if list.len() < 10 {
            list.push(text.to_vec());
        }
    }

    /// A qualified name: its parts innermost first, each ending with `@`
    /// (or a back-reference digit), the whole ending with `@`. Written out
    /// outermost first, joined with `::`.
    fn qualified_name(&mut self) -> Option<Vec<u8>> {
        let mut parts: Vec<Vec<u8>> = Vec::new();
        loop {
            match self.peek()? {
                b'@' => {
                    self.i += 1;
                    break;
                }
                c @ b'0'..=b'9' => {
                    self.i += 1;
                    parts.push(self.names.get(usize::from(c - b'0'))?.clone());
                }
                b'?' => {
                    let part = if self.eat(b"?$") {
                        self.template()?
                    } else if self.eat(b"?A") {
                        // An anonymous namespace: `?A0x<hash>@`.
                        self.ident()?;
                        b"`anonymous namespace'".to_vec()
                    } else {
                        return None;
                    };
                    Self::remember(&mut self.names, &part);
                    parts.push(part);
                }
                _ => {
                    let part = self.ident()?.to_vec();
                    Self::remember(&mut self.names, &part);
                    parts.push(part);
                }
            }
        }
        if parts.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (k, part) in parts.iter().rev().enumerate() {
            if k > 0 {
                out.extend_from_slice(b"::");
            }
            out.extend_from_slice(part);
        }
        Some(out)
    }

    /// A template's name and arguments, after `?$`: `name@args@`. The
    /// arguments have back-reference lists of their own, the template's
    /// name being the first name.
    fn template(&mut self) -> Option<Vec<u8>> {
        let name = self.ident()?.to_vec();
        let names = core::mem::replace(&mut self.names, alloc::vec![name.clone()]);
        let args = core::mem::take(&mut self.args);
        let list = self.template_args();
        self.names = names;
        self.args = args;
        let list = list?;
        let mut out = name;
        out.push(b'<');
        out.extend_from_slice(&list);
        if out.last() == Some(&b'>') {
            out.push(b' ');
        }
        out.push(b'>');
        Some(out)
    }

    fn template_args(&mut self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut count = 0;
        loop {
            let text = match self.peek()? {
                b'@' => {
                    self.i += 1;
                    return Some(out);
                }
                c @ b'0'..=b'9' => {
                    self.i += 1;
                    self.args.get(usize::from(c - b'0'))?.clone()
                }
                b'$' if self.eat(b"$$V") => continue,
                b'$' if self.eat(b"$0") => {
                    let (negative, v) = self.number()?;
                    let mut t = Vec::new();
                    if negative {
                        t.push(b'-');
                    }
                    decimal(v, &mut t);
                    t
                }
                _ => self.arg_type()?,
            };
            if count > 0 {
                out.push(b',');
            }
            out.extend_from_slice(&text);
            count += 1;
        }
    }

    /// A parameter or template argument type, written out, and remembered
    /// if its decoration is longer than one character.
    fn arg_type(&mut self) -> Option<Vec<u8>> {
        let start = self.i;
        let t = self.ty()?;
        let mut text = Vec::new();
        render(&t, &[], &mut text);
        if self.i - start > 1 {
            Self::remember(&mut self.args, &text);
        }
        Some(text)
    }

    fn ty(&mut self) -> Option<Ty> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let t = self.ty_here();
        self.depth -= 1;
        t
    }

    fn ty_here(&mut self) -> Option<Ty> {
        let simple = |s: &[u8]| Some(Ty::Simple(s.to_vec()));
        match self.next()? {
            b'X' => simple(b"void"),
            b'C' => simple(b"signed char"),
            b'D' => simple(b"char"),
            b'E' => simple(b"unsigned char"),
            b'F' => simple(b"short"),
            b'G' => simple(b"unsigned short"),
            b'H' => simple(b"int"),
            b'I' => simple(b"unsigned int"),
            b'J' => simple(b"long"),
            b'K' => simple(b"unsigned long"),
            b'M' => simple(b"float"),
            b'N' => simple(b"double"),
            b'O' => simple(b"long double"),
            b'_' => match self.next()? {
                b'N' => simple(b"bool"),
                b'J' => simple(b"__int64"),
                b'K' => simple(b"unsigned __int64"),
                b'W' => simple(b"wchar_t"),
                b'Q' => simple(b"char8_t"),
                b'S' => simple(b"char16_t"),
                b'U' => simple(b"char32_t"),
                _ => None,
            },
            b'T' => self.class(b"union "),
            b'U' => self.class(b"struct "),
            b'V' => self.class(b"class "),
            b'W' => {
                if self.next()? != b'4' {
                    return None;
                }
                self.class(b"enum ")
            }
            c @ (b'P' | b'Q' | b'R' | b'S') => {
                // The pointer's own qualifiers.
                let cv = c - b'P';
                match self.peek()? {
                    b'6' => {
                        self.i += 1;
                        let func = self.function(None)?;
                        Some(Ty::FnPtr { cv, func: Box::new(func) })
                    }
                    b'8' => {
                        self.i += 1;
                        let class = self.qualified_name()?;
                        if !self.eat(b"E") {
                            return None;
                        }
                        let this = self.cv_letter()?;
                        let func = self.function(Some((class, this)))?;
                        Some(Ty::FnPtr { cv, func: Box::new(func) })
                    }
                    _ => self.pointer(b"*", cv),
                }
            }
            b'A' => self.pointer(b"&", 0),
            b'B' => self.pointer(b"&", VOLATILE),
            b'Y' => self.array(),
            b'$' => {
                if !self.eat(b"$") {
                    return None;
                }
                match self.next()? {
                    b'T' => simple(b"std::nullptr_t"),
                    b'V' => Some(Ty::Empty),
                    b'C' => {
                        let cv = self.cv_letter()?;
                        Some(Ty::Cv(cv, Box::new(self.ty()?)))
                    }
                    b'Q' => self.pointer(b"&&", 0),
                    b'R' => self.pointer(b"&&", VOLATILE),
                    b'A' => {
                        if !self.eat(b"6") {
                            return None;
                        }
                        self.function(None)
                    }
                    b'B' => {
                        if !self.eat(b"Y") {
                            return None;
                        }
                        self.array()
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `A`-`D`: no qualifier, const, volatile, both.
    fn cv_letter(&mut self) -> Option<u8> {
        match self.next()? {
            c @ b'A'..=b'D' => Some(c - b'A'),
            _ => None,
        }
    }

    fn class(&mut self, kind: &[u8]) -> Option<Ty> {
        let mut text = kind.to_vec();
        text.extend_from_slice(&self.qualified_name()?);
        Some(Ty::Class(text))
    }

    /// The rest of a data pointer or reference: `E` (`__ptr64`), `I`
    /// (`__restrict`), then the target's qualifiers (`A`-`D`), or `Q`-`T`
    /// and a class for a pointer to member, then the target.
    fn pointer(&mut self, sym: &'static [u8], cv: u8) -> Option<Ty> {
        let (mut ptr64, mut restrict) = (false, false);
        loop {
            match self.peek()? {
                b'E' => ptr64 = true,
                b'I' => restrict = true,
                _ => break,
            }
            self.i += 1;
        }
        let (target_cv, member) = match self.next()? {
            c @ b'A'..=b'D' => (c - b'A', None),
            c @ b'Q'..=b'T' => (c - b'Q', Some(self.qualified_name()?)),
            _ => return None,
        };
        let to = self.ty()?;
        // A target that is itself a pointer carries its qualifiers in its
        // own letter.
        let to = if target_cv != 0 && !matches!(to, Ty::Ptr(_) | Ty::FnPtr { .. } | Ty::Func(_)) { Ty::Cv(target_cv, Box::new(to)) } else { to };
        Some(Ty::Ptr(Ptr { sym, cv, ptr64, restrict, member, to: Box::new(to) }))
    }

    /// An array after `Y`: the number of dimensions, each, then the
    /// element type.
    fn array(&mut self) -> Option<Ty> {
        let (negative, n) = self.number()?;
        if negative || n == 0 || n > 32 {
            return None;
        }
        let mut dims = Vec::new();
        for _ in 0..n {
            let (negative, d) = self.number()?;
            if negative {
                return None;
            }
            dims.push(d);
        }
        Some(Ty::Array { dims, elem: Box::new(self.ty()?) })
    }

    /// A function type: calling convention, return type, parameters
    /// (`X` for none; ending with `@`, or `Z` for `...`), then `Z` (no
    /// exception specification).
    fn function(&mut self, member: Option<(Vec<u8>, u8)>) -> Option<Ty> {
        let cc: &'static [u8] = match self.next()? {
            b'A' | b'B' => b"__cdecl",
            b'C' | b'D' => b"__pascal",
            b'E' | b'F' => b"__thiscall",
            b'G' | b'H' => b"__stdcall",
            b'I' | b'J' => b"__fastcall",
            b'Q' => b"__vectorcall",
            _ => return None,
        };
        // A class returned const is marked `?B` (`?A`: not const).
        let ret = if self.eat(b"?A") {
            self.ty()?
        } else if self.eat(b"?B") {
            Ty::Cv(CONST, Box::new(self.ty()?))
        } else {
            self.ty()?
        };
        let mut args = Vec::new();
        if self.eat(b"X") {
            args.extend_from_slice(b"void");
        } else {
            let mut count = 0;
            loop {
                let text = match self.peek()? {
                    b'@' => {
                        self.i += 1;
                        break;
                    }
                    b'Z' => {
                        self.i += 1;
                        if count > 0 {
                            args.push(b',');
                        }
                        args.extend_from_slice(b"...");
                        break;
                    }
                    c @ b'0'..=b'9' => {
                        self.i += 1;
                        self.args.get(usize::from(c - b'0'))?.clone()
                    }
                    _ => self.arg_type()?,
                };
                if count > 0 {
                    args.push(b',');
                }
                args.extend_from_slice(&text);
                count += 1;
            }
        }
        if !self.eat(b"Z") {
            return None;
        }
        Some(Ty::Func(Func { cc, ret: Box::new(ret), args, member }))
    }
}

/// `v` in decimal.
fn decimal(v: u64, out: &mut Vec<u8>) {
    let mut digits = [0u8; 20];
    let mut n = digits.len();
    let mut v = v;
    loop {
        n -= 1;
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[n..]);
}

/// `a` then `b`, with a space between unless `a` ends with a pointer or
/// reference sign (`**`, `*(...)`).
fn join(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = a.to_vec();
    if !b.is_empty() {
        if !matches!(a.last(), Some(b'*' | b'&') | None) {
            out.push(b' ');
        }
        out.extend_from_slice(b);
    }
    out
}

/// Writes `t` with the declarator `decl` (what the outer layers made of
/// it: `* __ptr64`, `(* __ptr64)[4]`...) in its place.
fn render(t: &Ty, decl: &[u8], out: &mut Vec<u8>) {
    match t {
        Ty::Simple(name) | Ty::Class(name) => {
            out.extend_from_slice(name);
            if !decl.is_empty() {
                out.push(b' ');
                out.extend_from_slice(decl);
            }
        }
        Ty::Cv(cv, inner) => match &**inner {
            // The qualifiers follow the type, and a space always follows
            // them (`int const ,` in a template argument list).
            Ty::Simple(name) | Ty::Class(name) => {
                out.extend_from_slice(name);
                out.push(b' ');
                out.extend_from_slice(cv_text(*cv));
                out.push(b' ');
                out.extend_from_slice(decl);
            }
            other => render(other, decl, out),
        },
        Ty::Ptr(p) => {
            let mut d = Vec::new();
            if let Some(class) = &p.member {
                d.extend_from_slice(class);
                d.extend_from_slice(b"::");
            }
            d.extend_from_slice(p.sym);
            if p.ptr64 {
                d.extend_from_slice(b" __ptr64");
            }
            if p.restrict {
                d.extend_from_slice(b" __restrict");
            }
            if p.cv != 0 {
                d.push(b' ');
                d.extend_from_slice(cv_text(p.cv));
            }
            render(&p.to, &join(&d, decl), out);
        }
        Ty::FnPtr { cv, func } => {
            let mut d = Vec::new();
            if let Ty::Func(Func { member: Some((class, _)), .. }) = &**func {
                d.extend_from_slice(class);
                d.extend_from_slice(b"::");
            }
            d.push(b'*');
            d.extend_from_slice(cv_text(*cv));
            render(func, &join(&d, decl), out);
        }
        Ty::Func(f) => {
            let mut d = Vec::new();
            if decl.is_empty() {
                d.extend_from_slice(f.cc);
            } else {
                d.push(b'(');
                d.extend_from_slice(f.cc);
                if !matches!(decl.first(), Some(b'*' | b'&')) {
                    d.push(b' ');
                }
                d.extend_from_slice(decl);
                d.push(b')');
            }
            d.push(b'(');
            d.extend_from_slice(&f.args);
            d.push(b')');
            if let Some((_, this)) = &f.member {
                d.extend_from_slice(cv_text(*this));
                d.extend_from_slice(b" __ptr64");
            }
            render(&f.ret, &d, out);
        }
        Ty::Array { dims, elem } => {
            let mut d = Vec::new();
            if !decl.is_empty() {
                d.push(b'(');
                d.extend_from_slice(decl);
                d.push(b')');
            }
            for &n in dims {
                d.push(b'[');
                decimal(n, &mut d);
                d.push(b']');
            }
            render(elem, &d, out);
        }
        Ty::Empty => {}
    }
}

#[cfg(test)]
mod tests;
