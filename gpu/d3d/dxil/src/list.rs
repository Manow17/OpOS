//! A module as text, for tests and dumps: the assembly of LLVM 3.7, as `dxc`
//! prints it (`tests/listing.rs` compares the two).
//!
//! What the reader does not keep is missing: linkage, alignment, the flags of
//! arithmetic, `!dx.precise`, the order of atomics, names inside functions.

use crate::module::*;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::{Display, Formatter, Result, Write, from_fn};

/// A small file can hold constants that hold each other so often that no
/// memory is enough for their text: it ends here.
const LONGEST: usize = 16 << 20;
/// How deep types and constants are printed. Real ones hold each other a few
/// times; a pointer can name itself.
const DEEPEST: u32 = 48;

pub fn list(m: &Module) -> String {
    let mut o = Out(String::new());
    if Lister::new(m).module(&mut o).is_err() {
        o.0.push_str("\n; the rest is too long\n");
    }
    o.0
}

/// The name of one of DXIL's operations, the first argument of `dx.op.` calls.
pub fn op_name(number: u32) -> Option<&'static str> {
    OPS.get(number as usize).copied()
}

struct Out(String);

impl Write for Out {
    fn write_str(&mut self, s: &str) -> Result {
        if self.0.len() + s.len() > LONGEST {
            return Err(core::fmt::Error);
        }
        self.0.push_str(s);
        Ok(())
    }
}

struct Lister<'a> {
    m: &'a Module,
    body: Option<&'a Body>, // of the function being printed
    values: Vec<u32>, // the numbers of its values; constants have none that counts
    blocks: Vec<u32>, // of its blocks, which share one count with them
    nodes: Vec<Option<u32>>, // of metadata
}

/// The items, a comma between them.
fn commas<T, D: Display>(items: impl Iterator<Item = T> + Clone, show: impl Fn(T) -> D) -> impl Display {
    from_fn(move |f| {
        for (i, item) in items.clone().enumerate() {
            write!(f, "{}{}", if i > 0 { ", " } else { "" }, show(item))?;
        }
        Ok(())
    })
}

/// What LLVM does not print as it is, by its number.
fn escaped(s: &str) -> impl Display {
    from_fn(move |f| s.bytes().try_for_each(|b| byte(f, b)))
}

fn byte(f: &mut Formatter, b: u8) -> Result {
    match b {
        b' '..=b'~' if b != b'"' && b != b'\\' => f.write_char(b.into()),
        _ => write!(f, "\\{b:02X}"),
    }
}

/// A name behind its sign, in quotes if it has more than plain characters.
fn name(sign: char, s: &str) -> impl Display {
    let plain = !s.starts_with(|c: char| c.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    from_fn(move |f| if plain { write!(f, "{sign}{s}") } else { write!(f, "{sign}\"{}\"", escaped(s)) })
}

/// A number of a type that is one, by its bits.
fn number(t: &Type, bits: u64) -> impl Display {
    from_fn(move |f| match t {
        Type::Int(1) => write!(f, "{}", bits & 1 == 1),
        Type::Half => write!(f, "0xH{bits:04X}"),
        Type::Float => {
            let bits = bits as u32;
            let x = f32::from_bits(bits);
            // A NaN's bits by hand: converting it may change them.
            double(f, if x.is_nan() { u64::from(bits >> 31) << 63 | 0x7ff << 52 | u64::from(bits & 0x7f_ffff) << 29 } else { f64::from(x).to_bits() })
        }
        Type::Double => double(f, bits),
        _ => {
            let unused = if let Type::Int(n @ 1..64) = t { 64 - n } else { 0 };
            write!(f, "{}", (bits << unused) as i64 >> unused)
        }
    })
}

/// Seven digits if they say all of it, else the bits. A float is printed as
/// the double it is.
fn double(f: &mut Formatter, bits: u64) -> Result {
    let x = f64::from_bits(bits);
    if x.is_finite() {
        let mut short = Out(String::new());
        write!(short, "{x:.6e}")?;
        if short.0.parse() == Ok(x)
            && let Some((digits, power)) = short.0.split_once('e')
        {
            let (sign, power) = power.strip_prefix('-').map_or(('+', power), |p| ('-', p));
            return write!(f, "{digits}e{sign}{power:0>2}");
        }
    }
    write!(f, "0x{bits:X}")
}

/// Where a pointer points, if not to the usual memory.
fn space(n: u32, behind: &'static str) -> impl Display {
    from_fn(move |f| if n != 0 { write!(f, "addrspace({n}){behind}") } else { Ok(()) })
}

impl<'a> Lister<'a> {
    fn new(m: &'a Module) -> Self {
        // A node's number is smaller than those of what it names first.
        let mut nodes = vec![None; m.meta.len()];
        let mut next = 0;
        for &root in m.named.values().flatten() {
            let mut open = vec![root];
            while let Some(id) = open.pop() {
                if let (Some(Meta::Node(parts)), Some(number @ None)) = (m.meta.get(id as usize), nodes.get_mut(id as usize)) {
                    *number = Some(next);
                    next += 1;
                    open.extend(parts.iter().rev().flatten());
                }
            }
        }
        Lister { m, body: None, values: Vec::new(), blocks: Vec::new(), nodes }
    }

    fn module(&mut self, o: &mut Out) -> Result {
        let m = self.m;
        writeln!(o, "target datalayout = \"{}\"\n", escaped(&m.layout))?;
        for t in &m.types {
            match t {
                Type::Struct { parts, packed, name: n } if !n.is_empty() => writeln!(o, "{} = type {}", name('%', n), self.parts(parts, *packed, 0))?,
                _ => {}
            }
        }
        writeln!(o)?;
        for (v, value) in (0..).zip(&m.values) {
            let Kind::Global(g) = value.kind else { continue };
            let Some(g) = m.globals.get(g as usize) else { continue };
            write!(o, "{} = {}{}{} {}", self.value(v), if g.start.is_none() { "external " } else { "" }, space(g.space, " "), if g.constant { "constant" } else { "global" }, self.of(g.of))?;
            match g.start {
                Some(start) => writeln!(o, " {}", self.value(start))?,
                None => writeln!(o)?,
            }
        }
        for (v, value) in (0..).zip(&m.values) {
            let Kind::Function(function) = value.kind else { continue };
            let Some(function) = m.functions.get(function as usize) else { continue };
            let Type::Function { gives, takes } = m.of(function.of) else { continue };
            write!(o, "\n{} {} {}({})", if function.body.is_some() { "define" } else { "declare" }, self.of(*gives), self.value(v), commas(takes.iter(), |&t| self.of(t)))?;
            if self.attributes(function.attributes).is_some() {
                write!(o, " #{}", function.attributes)?;
            }
            match &function.body {
                Some(body) => {
                    writeln!(o, " {{")?;
                    self.body(o, body)?;
                    writeln!(o, "}}")?;
                }
                None => writeln!(o)?,
            }
        }
        if m.attributes.iter().any(|list| !list.is_empty()) {
            writeln!(o)?;
        }
        for i in 1..=m.attributes.len() as u32 {
            if let Some(list) = self.attributes(i) {
                write!(o, "attributes #{i} = {{")?;
                for (key, value) in list {
                    write!(o, " \"{}\"", escaped(key))?;
                    if !value.is_empty() {
                        write!(o, "=\"{}\"", escaped(value))?;
                    }
                }
                writeln!(o, " }}")?;
            }
        }
        writeln!(o)?;
        for (n, list) in &m.named {
            writeln!(o, "{} = !{{{}}}", name('!', n), commas(list.iter(), |&id| self.meta(Some(id))))?;
        }
        writeln!(o)?;
        let mut order: Vec<_> = self.nodes.iter().zip(&m.meta).filter_map(|(number, meta)| Some(((*number)?, meta))).collect();
        order.sort_unstable_by_key(|(number, _)| *number);
        for (number, meta) in order {
            if let Meta::Node(parts) = meta {
                writeln!(o, "!{number} = !{{{}}}", commas(parts.iter(), |&id| self.meta(id)))?;
            }
        }
        Ok(())
    }

    /// A function's attributes that were kept, if it has any.
    fn attributes(&self, list: u32) -> Option<&'a Vec<(String, String)>> {
        self.m.attributes.get((list as usize).checked_sub(1)?).filter(|l| !l.is_empty())
    }

    fn body(&mut self, o: &mut Out, body: &'a Body) -> Result {
        // Arguments, blocks and what instructions give, in the order they stand.
        let mut next = body.values.iter().take_while(|v| matches!(v.kind, Kind::Argument(_))).count() as u32;
        self.values = (0..body.values.len() as u32).collect();
        self.blocks.clear();
        for block in &body.blocks {
            self.blocks.push(next);
            next += 1;
            for v in block.iter().filter_map(|step| step.gives) {
                if let Some(number) = (v as usize).checked_sub(self.m.values.len()).and_then(|i| self.values.get_mut(i)) {
                    *number = next;
                    next += 1;
                }
            }
        }
        self.body = Some(body);
        for (i, block) in body.blocks.iter().enumerate() {
            if i > 0 {
                writeln!(o, "\n; <label>:{}", self.blocks[i])?;
            }
            for step in block {
                write!(o, "  ")?;
                if let Some(v) = step.gives {
                    write!(o, "{} = ", self.value(v))?;
                }
                write!(o, "{}", self.step(&step.inst, step.gives))?;
                if let Some(op) = self.op(&step.inst) {
                    write!(o, "  ; {op}")?;
                }
                writeln!(o)?;
            }
        }
        self.body = None;
        Ok(())
    }

    /// What a call does, if it is of one of DXIL's operations.
    fn op(&self, inst: &Inst) -> Option<&'static str> {
        let Inst::Call { callee, args } = inst else { return None };
        let Kind::Function(function) = self.m.value(*callee, self.body)?.kind else { return None };
        if !self.m.functions.get(function as usize)?.name.starts_with("dx.op.") {
            return None;
        }
        op_name(u32::try_from(self.m.number(*args.first()?, self.body)?).ok()?)
    }

    fn step<'s>(&'s self, inst: &'s Inst, gives: Option<ValueId>) -> impl Display + 's {
        let label = move |&b: &u32| from_fn(move |f| match self.blocks.get(b as usize) {
            Some(number) => write!(f, "label %{number}"),
            None => write!(f, "label ?"),
        });
        from_fn(move |f| match inst {
            Inst::Binary(op, a, b) => {
                let t = match self.m.of(self.type_of(*a)) {
                    Type::Vector { of, .. } => self.m.of(*of),
                    t => t,
                };
                write!(f, "{} {}, {}", binary(*op, matches!(t, Type::Half | Type::Float | Type::Double)), self.typed(*a), self.value(*b))
            }
            Inst::Cast(how, a) => write!(f, "{} {} to {}", cast(*how), self.typed(*a), self.given(gives)),
            Inst::Gep { of, base, indices } => write!(f, "getelementptr {}", self.moved(*of, *base, indices, 0)),
            Inst::Select { on, then, other } => write!(f, "select {}", self.all(&[*on, *then, *other])),
            Inst::Extract { of, at } => write!(f, "extractelement {}", self.all(&[*of, *at])),
            Inst::Insert { into, value, at } => write!(f, "insertelement {}", self.all(&[*into, *value, *at])),
            Inst::Shuffle { a, b, mask } => write!(f, "shufflevector {}", self.all(&[*a, *b, *mask])),
            Inst::Compare(p, a, b) => write!(f, "{} {}, {}", predicate(*p), self.typed(*a), self.value(*b)),
            Inst::Phi(from) => {
                write!(f, "phi {} ", self.given(gives))?;
                write!(f, "{}", commas(from.iter(), |(v, b)| from_fn(move |f| match self.blocks.get(*b as usize) {
                    Some(number) => write!(f, "[ {}, %{number} ]", self.value(*v)),
                    None => write!(f, "[ {}, ? ]", self.value(*v)),
                })))
            }
            Inst::Alloca { of, count } => {
                write!(f, "alloca {}", self.of(*of))?;
                if self.m.number(*count, self.body) != Some(1) { write!(f, ", {}", self.typed(*count)) } else { Ok(()) }
            }
            Inst::Load { from } => write!(f, "load {}, {}", self.given(gives), self.typed(*from)),
            Inst::Store { to, value } => write!(f, "store {}", self.all(&[*value, *to])),
            Inst::ExtractValue { of, path } => write!(f, "extractvalue {}, {}", self.typed(*of), commas(path.iter(), |p| p)),
            Inst::InsertValue { into, value, path } => write!(f, "insertvalue {}, {}", self.all(&[*into, *value]), commas(path.iter(), |p| p)),
            Inst::Call { callee, args } => write!(f, "call {} {}({})", self.given(gives), self.value(*callee), self.all(args)),
            Inst::CompareSwap { at, compare, value } => write!(f, "cmpxchg {}", self.all(&[*at, *compare, *value])),
            Inst::Rmw { op, at, value } => write!(f, "atomicrmw {} {}", rmw(*op), self.all(&[*at, *value])),
            Inst::Fence => write!(f, "fence"),
            Inst::Return(None) => write!(f, "ret void"),
            Inst::Return(Some(v)) => write!(f, "ret {}", self.typed(*v)),
            Inst::Jump(to) => write!(f, "br {}", label(to)),
            Inst::Branch { on, then, other } => write!(f, "br {}, {}, {}", self.typed(*on), label(then), label(other)),
            Inst::Switch { on, default, cases } => {
                writeln!(f, "switch {}, {} [", self.typed(*on), label(default))?;
                cases.iter().try_for_each(|(v, b)| writeln!(f, "    {}, {}", self.typed(*v), label(b)))?;
                write!(f, "  ]")
            }
            Inst::Unreachable => write!(f, "unreachable"),
        })
    }

    /// The values with their types.
    fn all<'s>(&'s self, list: &'s [ValueId]) -> impl Display + 's {
        self.each(list, 0)
    }

    fn each<'s>(&'s self, list: &'s [ValueId], deep: u32) -> impl Display + 's {
        from_fn(move |f| write!(f, "{}", commas(list.iter(), |&v| from_fn(move |f| self.write_typed(f, v, deep)))))
    }

    fn typed(&self, v: ValueId) -> impl Display {
        from_fn(move |f| self.write_typed(f, v, 0))
    }

    fn value(&self, v: ValueId) -> impl Display {
        from_fn(move |f| self.write_value(f, v, 0))
    }

    fn of(&self, t: TypeId) -> impl Display {
        from_fn(move |f| self.write_type(f, t, 0))
    }

    /// The type of what an instruction gives.
    fn given(&self, v: Option<ValueId>) -> impl Display {
        from_fn(move |f| if let Some(v) = v { self.write_type(f, self.type_of(v), 0) } else { f.write_str("void") })
    }

    fn type_of(&self, v: ValueId) -> TypeId {
        self.m.value(v, self.body).map_or(TypeId::MAX, |v| v.of)
    }

    fn write_typed(&self, f: &mut Formatter, v: ValueId, deep: u32) -> Result {
        self.write_type(f, self.type_of(v), 0)?;
        f.write_char(' ')?;
        self.write_value(f, v, deep)
    }

    fn write_value(&self, f: &mut Formatter, v: ValueId, deep: u32) -> Result {
        let Some(value) = self.m.value(v, self.body) else { return f.write_char('?') };
        let called = match value.kind {
            Kind::Global(g) => self.m.globals.get(g as usize).map(|g| &g.name),
            Kind::Function(g) => self.m.functions.get(g as usize).map(|g| &g.name),
            Kind::Constant(ref c) => return self.write_constant(f, c, value.of, deep + 1),
            Kind::Argument(_) | Kind::Made(_) => return match (v as usize).checked_sub(self.m.values.len()).and_then(|i| self.values.get(i)) {
                Some(number) => write!(f, "%{number}"),
                None => f.write_char('?'),
            },
        };
        match called {
            Some(n) if !n.is_empty() => write!(f, "{}", name('@', n)),
            _ => write!(f, "@{v}"),
        }
    }

    fn write_constant(&self, f: &mut Formatter, c: &Constant, of: TypeId, deep: u32) -> Result {
        if deep > DEEPEST {
            return f.write_str("...");
        }
        let t = self.m.of(of);
        let (open, close) = match t {
            Type::Array { .. } => ("[", "]"),
            Type::Vector { .. } => ("<", ">"),
            Type::Struct { packed: true, .. } => ("<{ ", " }>"),
            _ => ("{ ", " }"),
        };
        match c {
            Constant::Null => match t {
                Type::Int(_) | Type::Half | Type::Float | Type::Double => write!(f, "{}", number(t, 0)),
                Type::Pointer { .. } => f.write_str("null"),
                _ => f.write_str("zeroinitializer"),
            },
            Constant::Undef => f.write_str("undef"),
            Constant::Int(bits) | Constant::Float(bits) => write!(f, "{}", number(t, *bits)),
            Constant::Aggregate(list) => write!(f, "{open}{}{close}", self.each(list, deep)),
            Constant::Data(list) => {
                let element = match t {
                    Type::Array { of, .. } | Type::Vector { of, .. } => *of,
                    _ => of,
                };
                if let (Type::Array { .. }, Type::Int(8)) = (t, self.m.of(element)) {
                    f.write_str("c\"")?;
                    list.iter().try_for_each(|&b| byte(f, b as u8))?;
                    return f.write_char('"');
                }
                write!(f, "{open}{}{close}", commas(list.iter(), |&bits| from_fn(move |f| write!(f, "{} {}", self.of(element), number(self.m.of(element), bits)))))
            }
            Constant::Cast(how, v) => write!(f, "{} ({} to {})", cast(*how), self.each(&[*v], deep), self.of(of)),
            Constant::Gep { of, base, indices } => write!(f, "getelementptr ({})", self.moved(*of, *base, indices, deep)),
            Constant::Other => f.write_char('?'),
        }
    }

    /// The operands of a `getelementptr`.
    fn moved<'s>(&'s self, of: TypeId, base: ValueId, indices: &'s [ValueId], deep: u32) -> impl Display + 's {
        from_fn(move |f| {
            write!(f, "{}, ", self.of(of))?;
            self.write_typed(f, base, deep)?;
            if indices.is_empty() { Ok(()) } else { write!(f, ", {}", self.each(indices, deep)) }
        })
    }

    fn write_type(&self, f: &mut Formatter, t: TypeId, deep: u32) -> Result {
        if deep > DEEPEST {
            return f.write_str("...");
        }
        match self.m.of(t) {
            Type::Void => f.write_str("void"),
            Type::Half => f.write_str("half"),
            Type::Float => f.write_str("float"),
            Type::Double => f.write_str("double"),
            Type::Int(n) => write!(f, "i{n}"),
            Type::Label => f.write_str("label"),
            Type::Metadata => f.write_str("metadata"),
            Type::Opaque => f.write_str("opaque"),
            Type::Pointer { to, space: n } => {
                self.write_type(f, *to, deep + 1)?;
                write!(f, "{}{}*", if *n != 0 { " " } else { "" }, space(*n, ""))
            }
            Type::Array { of, count } | Type::Vector { of, count } => {
                let (open, close) = if let Type::Array { .. } = self.m.of(t) { ('[', ']') } else { ('<', '>') };
                write!(f, "{open}{count} x ")?;
                self.write_type(f, *of, deep + 1)?;
                f.write_char(close)
            }
            Type::Struct { name: n, .. } if !n.is_empty() => write!(f, "{}", name('%', n)),
            Type::Struct { parts, packed, .. } => write!(f, "{}", self.parts(parts, *packed, deep)),
            Type::Function { gives, takes } => {
                self.write_type(f, *gives, deep + 1)?;
                write!(f, " ({})", self.types(takes, deep))
            }
            Type::Other => f.write_char('?'),
        }
    }

    fn types<'s>(&'s self, list: &'s [TypeId], deep: u32) -> impl Display + 's {
        commas(list.iter(), move |&t| from_fn(move |f| self.write_type(f, t, deep + 1)))
    }

    /// A struct by what it holds.
    fn parts<'s>(&'s self, parts: &'s [TypeId], packed: bool, deep: u32) -> impl Display + 's {
        let (open, close) = if packed { ("<{", "}>") } else { ("{", "}") };
        let blank = if parts.is_empty() { "" } else { " " };
        from_fn(move |f| write!(f, "{open}{blank}{}{blank}{close}", self.types(parts, deep)))
    }

    /// An operand of metadata: nodes by their number, others as they are.
    fn meta(&self, id: Option<MetaId>) -> impl Display {
        from_fn(move |f| {
            let Some(id) = id else { return f.write_str("null") };
            match (self.m.meta.get(id as usize), self.nodes.get(id as usize)) {
                (Some(Meta::Text(s)), _) => write!(f, "!\"{}\"", escaped(s)),
                (Some(Meta::Value(v)), _) => write!(f, "{}", self.typed(*v)),
                (Some(Meta::Node(_)), Some(Some(number))) => write!(f, "!{number}"),
                _ => f.write_str("!?"),
            }
        })
    }
}

fn binary(op: Binary, float: bool) -> &'static str {
    use Binary::*;
    match (op, float) {
        (Add, true) => "fadd",
        (Sub, true) => "fsub",
        (Mul, true) => "fmul",
        (SDiv, true) => "fdiv",
        (SRem, true) => "frem",
        (Add, _) => "add",
        (Sub, _) => "sub",
        (Mul, _) => "mul",
        (UDiv, _) => "udiv",
        (SDiv, _) => "sdiv",
        (URem, _) => "urem",
        (SRem, _) => "srem",
        (Shl, _) => "shl",
        (LShr, _) => "lshr",
        (AShr, _) => "ashr",
        (And, _) => "and",
        (Or, _) => "or",
        (Xor, _) => "xor",
    }
}

fn cast(how: Cast) -> &'static str {
    match how {
        Cast::Trunc => "trunc",
        Cast::ZExt => "zext",
        Cast::SExt => "sext",
        Cast::FpToUi => "fptoui",
        Cast::FpToSi => "fptosi",
        Cast::UiToFp => "uitofp",
        Cast::SiToFp => "sitofp",
        Cast::FpTrunc => "fptrunc",
        Cast::FpExt => "fpext",
        Cast::PtrToInt => "ptrtoint",
        Cast::IntToPtr => "inttoptr",
        Cast::Bitcast => "bitcast",
        Cast::AddressSpace => "addrspacecast",
    }
}

fn rmw(op: Rmw) -> &'static str {
    match op {
        Rmw::Swap => "xchg",
        Rmw::Add => "add",
        Rmw::Sub => "sub",
        Rmw::And => "and",
        Rmw::Nand => "nand",
        Rmw::Or => "or",
        Rmw::Xor => "xor",
        Rmw::Max => "max",
        Rmw::Min => "min",
        Rmw::UMax => "umax",
        Rmw::UMin => "umin",
    }
}

fn predicate(p: Predicate) -> &'static str {
    match p {
        Predicate::Float(bits) => ["fcmp false", "fcmp oeq", "fcmp ogt", "fcmp oge", "fcmp olt", "fcmp ole", "fcmp one", "fcmp ord", "fcmp uno", "fcmp ueq", "fcmp ugt", "fcmp uge", "fcmp ult", "fcmp ule", "fcmp une", "fcmp true"][usize::from(bits & 15)],
        Predicate::Eq => "icmp eq",
        Predicate::Ne => "icmp ne",
        Predicate::Ugt => "icmp ugt",
        Predicate::Uge => "icmp uge",
        Predicate::Ult => "icmp ult",
        Predicate::Ule => "icmp ule",
        Predicate::Sgt => "icmp sgt",
        Predicate::Sge => "icmp sge",
        Predicate::Slt => "icmp slt",
        Predicate::Sle => "icmp sle",
    }
}

/// By number, from the table "CoreOps" of the DXIL specification.
const OPS: [&str; 258] = [
    "TempRegLoad", "TempRegStore", "MinPrecXRegLoad", "MinPrecXRegStore", "LoadInput", "StoreOutput", "FAbs", "Saturate", "IsNaN", "IsInf",
    "IsFinite", "IsNormal", "Cos", "Sin", "Tan", "Acos", "Asin", "Atan", "Hcos", "Hsin",
    "Htan", "Exp", "Frc", "Log", "Sqrt", "Rsqrt", "Round_ne", "Round_ni", "Round_pi", "Round_z",
    "Bfrev", "Countbits", "FirstbitLo", "FirstbitHi", "FirstbitSHi", "FMax", "FMin", "IMax", "IMin", "UMax",
    "UMin", "IMul", "UMul", "UDiv", "UAddc", "USubb", "FMad", "Fma", "IMad", "UMad",
    "Msad", "Ibfe", "Ubfe", "Bfi", "Dot2", "Dot3", "Dot4", "CreateHandle", "CBufferLoad", "CBufferLoadLegacy",
    "Sample", "SampleBias", "SampleLevel", "SampleGrad", "SampleCmp", "SampleCmpLevelZero", "TextureLoad", "TextureStore", "BufferLoad", "BufferStore",
    "BufferUpdateCounter", "CheckAccessFullyMapped", "GetDimensions", "TextureGather", "TextureGatherCmp", "Texture2DMSGetSamplePosition", "RenderTargetGetSamplePosition", "RenderTargetGetSampleCount", "AtomicBinOp", "AtomicCompareExchange",
    "Barrier", "CalculateLOD", "Discard", "DerivCoarseX", "DerivCoarseY", "DerivFineX", "DerivFineY", "EvalSnapped", "EvalSampleIndex", "EvalCentroid",
    "SampleIndex", "Coverage", "InnerCoverage", "ThreadId", "GroupId", "ThreadIdInGroup", "FlattenedThreadIdInGroup", "EmitStream", "CutStream", "EmitThenCutStream",
    "GSInstanceID", "MakeDouble", "SplitDouble", "LoadOutputControlPoint", "LoadPatchConstant", "DomainLocation", "StorePatchConstant", "OutputControlPointID", "PrimitiveID", "CycleCounterLegacy",
    "WaveIsFirstLane", "WaveGetLaneIndex", "WaveGetLaneCount", "WaveAnyTrue", "WaveAllTrue", "WaveActiveAllEqual", "WaveActiveBallot", "WaveReadLaneAt", "WaveReadLaneFirst", "WaveActiveOp",
    "WaveActiveBit", "WavePrefixOp", "QuadReadLaneAt", "QuadOp", "BitcastI16toF16", "BitcastF16toI16", "BitcastI32toF32", "BitcastF32toI32", "BitcastI64toF64", "BitcastF64toI64",
    "LegacyF32ToF16", "LegacyF16ToF32", "LegacyDoubleToFloat", "LegacyDoubleToSInt32", "LegacyDoubleToUInt32", "WaveAllBitCount", "WavePrefixBitCount", "AttributeAtVertex", "ViewID", "RawBufferLoad",
    "RawBufferStore", "InstanceID", "InstanceIndex", "HitKind", "RayFlags", "DispatchRaysIndex", "DispatchRaysDimensions", "WorldRayOrigin", "WorldRayDirection", "ObjectRayOrigin",
    "ObjectRayDirection", "ObjectToWorld", "WorldToObject", "RayTMin", "RayTCurrent", "IgnoreHit", "AcceptHitAndEndSearch", "TraceRay", "ReportHit", "CallShader",
    "CreateHandleForLib", "PrimitiveIndex", "Dot2AddHalf", "Dot4AddI8Packed", "Dot4AddU8Packed", "WaveMatch", "WaveMultiPrefixOp", "WaveMultiPrefixBitCount", "SetMeshOutputCounts", "EmitIndices",
    "GetMeshPayload", "StoreVertexOutput", "StorePrimitiveOutput", "DispatchMesh", "WriteSamplerFeedback", "WriteSamplerFeedbackBias", "WriteSamplerFeedbackLevel", "WriteSamplerFeedbackGrad", "AllocateRayQuery", "RayQuery_TraceRayInline",
    "RayQuery_Proceed", "RayQuery_Abort", "RayQuery_CommitNonOpaqueTriangleHit", "RayQuery_CommitProceduralPrimitiveHit", "RayQuery_CommittedStatus", "RayQuery_CandidateType", "RayQuery_CandidateObjectToWorld3x4", "RayQuery_CandidateWorldToObject3x4", "RayQuery_CommittedObjectToWorld3x4", "RayQuery_CommittedWorldToObject3x4",
    "RayQuery_CandidateProceduralPrimitiveNonOpaque", "RayQuery_CandidateTriangleFrontFace", "RayQuery_CommittedTriangleFrontFace", "RayQuery_CandidateTriangleBarycentrics", "RayQuery_CommittedTriangleBarycentrics", "RayQuery_RayFlags", "RayQuery_WorldRayOrigin", "RayQuery_WorldRayDirection", "RayQuery_RayTMin", "RayQuery_CandidateTriangleRayT",
    "RayQuery_CommittedRayT", "RayQuery_CandidateInstanceIndex", "RayQuery_CandidateInstanceID", "RayQuery_CandidateGeometryIndex", "RayQuery_CandidatePrimitiveIndex", "RayQuery_CandidateObjectRayOrigin", "RayQuery_CandidateObjectRayDirection", "RayQuery_CommittedInstanceIndex", "RayQuery_CommittedInstanceID", "RayQuery_CommittedGeometryIndex",
    "RayQuery_CommittedPrimitiveIndex", "RayQuery_CommittedObjectRayOrigin", "RayQuery_CommittedObjectRayDirection", "GeometryIndex", "RayQuery_CandidateInstanceContributionToHitGroupIndex", "RayQuery_CommittedInstanceContributionToHitGroupIndex", "AnnotateHandle", "CreateHandleFromBinding", "CreateHandleFromHeap", "Unpack4x8",
    "Pack4x8", "IsHelperLane", "QuadVote", "TextureGatherRaw", "SampleCmpLevel", "TextureStoreSample", "Reserved0", "Reserved1", "Reserved2", "Reserved3",
    "Reserved4", "Reserved5", "Reserved6", "Reserved7", "Reserved8", "Reserved9", "Reserved10", "Reserved11", "AllocateNodeOutputRecords", "GetNodeRecordPtr",
    "IncrementOutputCount", "OutputComplete", "GetInputRecordCount", "FinishedCrossGroupSharing", "BarrierByMemoryType", "BarrierByMemoryHandle", "BarrierByNodeRecordHandle", "CreateNodeOutputHandle", "IndexNodeHandle", "AnnotateNodeHandle",
    "CreateNodeInputRecordHandle", "AnnotateNodeRecordHandle", "NodeOutputIsValid", "GetRemainingRecursionLevels", "SampleCmpGrad", "SampleCmpBias", "StartVertexLocation", "StartInstanceLocation",
];
