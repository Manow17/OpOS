//! Where a value stands: in variables of the form, in memory, in a texture,
//! among the inputs. A place is found step by step (`a.b[i].xy`) without
//! reading what lies beside it.

use super::layout::{self, Layout};
use super::{Home, Lower};
use crate::report::{Got, Span, Stop};
use crate::tree::{E, Known, Role, V, What};
use crate::types::{Kind, NO_END, Object, Scalar, Shape, Ty, Type};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::{Bin, Bound, Cmp, Conv, Op, Place as Memory, Type as Form, Value, Var};

/// Leaf by leaf.
pub type Vals = Vec<Value>;

/// More elements than these are not chosen among one by one: the variable
/// moves into memory.
const FEW: usize = 8;

#[derive(Clone, Debug)]
pub enum Root {
    /// A leaf's number is its variable's.
    Vars,
    /// Numbers count these.
    Values(Rc<[Value]>),
    Known(Known),
    /// Numbers are bytes behind `base`. `fetch`: a `tbuffer`, whose rows are texels.
    Memory { on: Memory, base: Value, layout: Layout, fetch: bool },
    /// Numbers are the components of an element.
    Texel { view: Bound, of: Object, at: [Value; 4], level: Value, sample: Value },
    /// Numbers count `Lower::lists[list]`, of one vertex or control point.
    Vertices { list: usize, vertex: Option<Value> },
    /// A texture, buffer or sampler from outside, or an array of them: numbers count them.
    Resource { resource: u32, more: Option<Value> },
    /// A constant with textures or samplers inside. Numbers count its leaves.
    Mixed(V),
}

/// Which leaves.
#[derive(Clone, Debug)]
enum Leaves {
    /// All of the type, from this on.
    From(u32),
    These(Rc<[u32]>),
}

/// Leaves of a root. With an index it is one of `options`, chosen while the shader runs.
#[derive(Clone, Debug)]
pub struct Place {
    pub ty: Ty,
    pub root: Root,
    index: Option<Value>,
    options: Vec<Leaves>,
    /// The variable, if it can move into memory.
    of: Option<V>,
}

impl Place {
    pub fn new(ty: Ty, root: Root, first: u32) -> Place {
        Place { ty, root, index: None, options: vec![Leaves::From(first)], of: None }
    }

    pub fn values(ty: Ty, v: Vals) -> Place {
        Place::new(ty, Root::Values(v.into()), 0)
    }

    fn layout(&self) -> Option<Layout> {
        if let Root::Memory { layout, .. } = self.root { Some(layout) } else { None }
    }
}

impl Lower<'_> {
    /// The numbers of all leaves of one option.
    fn numbers(&self, p: &Place, option: &Leaves) -> Vec<u32> {
        match option {
            Leaves::These(all) => all.to_vec(),
            Leaves::From(first) => match p.layout() {
                Some(layout) => {
                    let mut all = Vec::new();
                    layout::leaves(&self.p.types, layout, p.ty, *first, &mut all);
                    all
                }
                None => (*first..first.saturating_add(self.p.types.leaves(p.ty))).collect(),
            },
        }
    }

    // ---- Step by step ----

    /// Where an expression stands; what stands nowhere is worked out.
    pub fn path(&mut self, e: E) -> Got<Place> {
        // From the outermost step to the root.
        let (mut steps, mut at) = (Vec::new(), e);
        let mut place = loop {
            let x = self.p.expr(at);
            if let Some(k) = &x.known {
                if !matches!(x.kind, What::Convert(_)) || steps.is_empty() {
                    break Place::new(x.ty, Root::Known(k.clone()), 0);
                }
            }
            match &x.kind {
                What::Member(of, _) | What::Front(of) | What::Pick(of, _) | What::Index(of, _) => {
                    steps.push(at);
                    at = *of;
                }
                What::Variable(v) => break self.variable(*v)?,
                What::Mips { of, level, at: place } => {
                    let (of, level, place) = (*of, *level, *place);
                    let h = self.handle(of)?;
                    let level = self.value(level)?[0];
                    let (at, zero) = (self.coordinates(h.object, place)?, self.c.i32(0));
                    let (level, sample) = if h.object.kind.is_multisampled() { (zero, level) } else { (level, zero) };
                    break Place::new(h.object.of, Root::Texel { view: h.bound, of: h.object, at, level, sample }, 0);
                }
                _ => {
                    let ty = x.ty;
                    let v = self.value(at)?;
                    break Place::values(ty, v);
                }
            }
        };
        for &e in steps.iter().rev() {
            place = self.step(place, e)?;
        }
        Ok(place)
    }

    /// Where something is written.
    pub fn target(&mut self, e: E) -> Got<Place> {
        let before = core::mem::replace(&mut self.writing, true);
        let place = self.path(e);
        self.writing = before;
        place
    }

    /// Registers have no component that is known only while the shader runs:
    /// a loop around has to be unrolled, or it is an error.
    fn component(&mut self, at: Span, known: bool) -> Got<()> {
        let what = "array reference cannot be used as an l-value; not natively addressable";
        if known {
            return Ok(());
        }
        if self.trying || self.loops > 0 {
            if !self.trying {
                self.report.warning(at, 3550, format_args!("{what}, forcing loop to unroll"))?;
            }
            self.wants_literal = true;
            return Err(Stop);
        }
        Err(self.report.error(at, 3500, format_args!("{what}")))
    }

    /// What has no textures inside is numbers in a constant buffer.
    fn unmix(&mut self, p: Place) -> Place {
        let (Root::Mixed(v), [Leaves::From(leaf)]) = (&p.root, &p.options[..]) else { return p };
        let (var, leaf) = (self.p.var(*v), *leaf);
        let Role::Constant { buffer, offset } = var.role else { return p };
        if self.p.types.has_objects(p.ty) {
            return p;
        }
        let at = offset + layout::byte(&self.p.types, var.ty, leaf);
        Place::new(p.ty, self.constants_of(buffer), at)
    }

    /// The numbers of a constant buffer.
    fn constants_of(&mut self, buffer: u32) -> Root {
        let bound = self.buffer(buffer, 0, None);
        Root::Memory { on: Memory::View(bound), base: self.c.i32(0), layout: Layout::Constant, fetch: self.p.buffers[buffer as usize].texture }
    }

    /// The leaves of a constant with textures inside: numbers and handles.
    fn read_mixed(&mut self, v: V, numbers: &[u32]) -> Vals {
        let (types, p) = (&self.p.types, self.p);
        let resources: Vec<u32> = (0..p.resources.len() as u32).filter(|&r| p.resources[r as usize].var == v).collect();
        let ty = p.var(v).ty;
        let scalars = self.scalars(ty);
        let mut all = Vals::with_capacity(numbers.len());
        for &n in numbers {
            let handle = resources.iter().find_map(|&r| Some((r, p.resources[r as usize].parts.binary_search_by_key(&n, |o| o.0).ok()?)));
            all.push(match (handle, p.var(v).role) {
                (Some((r, element)), _) => self.new_handle(r, element as u32, None),
                (None, Role::Constant { buffer, offset }) => {
                    let root = self.constants_of(buffer);
                    self.read(&root, &[offset + layout::byte(types, ty, n)], &scalars[n as usize..=n as usize])[0]
                }
                _ => self.c.u32(0),
            });
        }
        all
    }

    fn step(&mut self, mut p: Place, e: E) -> Got<Place> {
        let (x, at) = (self.p.expr(e), self.p.expr(e).at);
        match &x.kind {
            What::Member(_, k) => {
                let k = *k;
                if let Type::Object(o) = self.p.types.get(p.ty) {
                    p = self.whole_buffer(&p, o)?;
                }
                self.narrow_member(&mut p, k);
            }
            What::Front(_) => {}
            What::Pick(_, picks) => {
                let options = p.options.iter().map(|o| {
                    let all = self.numbers(&p, o);
                    Leaves::These(picks.iter().map(|&k| all[usize::from(k)]).collect())
                });
                p.options = options.collect();
            }
            What::Index(of, i) => {
                let (of, i) = (*of, *i);
                if let Type::Object(o) = self.p.types.get(p.ty) {
                    let mut to = self.element(&p, o, i)?;
                    to.ty = x.ty;
                    return Ok(to);
                }
                let writing = core::mem::replace(&mut self.writing, false);
                let v = self.value(i)?[0];
                self.writing = writing;
                let register = match p.root {
                    Root::Vars => true,
                    Root::Memory { on, .. } => on == Memory::Scratch,
                    _ => false,
                };
                // Rows of matrices in an array are rows of memory.
                let whole = match self.p.types.get(p.ty) {
                    Type::Number(_, Shape::Matrix { .. }) => !matches!(self.p.expr(of).kind, What::Index(array, _) if matches!(self.p.types.get(self.p.expr(array).ty), Type::Array(..))),
                    Type::Number(..) => true,
                    _ => false,
                };
                if writing && register && whole && self.p.expr(i).known.is_none() {
                    self.component(at, self.c.known(v).is_some())?;
                }
                p = self.indexed(p, v, at)?;
            }
            _ => {}
        }
        p.ty = x.ty;
        Ok(self.unmix(p))
    }

    fn narrow_member(&mut self, p: &mut Place, k: u32) {
        let types = &self.p.types;
        let first = match p.layout() {
            Some(layout) => layout::members(types, layout, p.ty)[k as usize],
            None => types.members(p.ty)[..k as usize].iter().map(|m| types.leaves(m.ty)).sum(),
        };
        self.shift(p, first);
    }

    /// The same leaves, so much further on. (A struct is never `These`.)
    fn shift(&self, p: &mut Place, by: u32) {
        for o in &mut p.options {
            *o = match o {
                Leaves::From(first) => Leaves::From(*first + by),
                Leaves::These(all) => Leaves::These(all.iter().map(|n| n + by).collect()),
            };
        }
    }

    /// Element `v` of an array, vector or matrix.
    pub fn indexed(&mut self, mut p: Place, v: Value, at: Span) -> Got<Place> {
        let types = &self.p.types;
        let (count, of) = match types.get(p.ty) {
            Type::Array(of, n) => (n, Some(of)),
            Type::Number(_, Shape::Vector(n)) => (n.into(), None),
            Type::Number(_, Shape::Matrix { rows, .. }) => (rows.into(), None),
            _ => (1, None),
        };
        let known = self.c.known(v).map(|k| k as u32);
        let mixed = matches!(p.root, Root::Mixed(_));
        match (&mut p.root, of) {
            (Root::Vertices { vertex: vertex @ None, .. }, Some(of)) => {
                *vertex = Some(v);
                p.ty = of;
                return Ok(p);
            }
            (Root::Resource { .. } | Root::Mixed(_), Some(_)) if known.is_none() && (mixed || self.model < (5, 1)) => {
                return Err(match self.literal(at, v, "sampler array index must be a literal expression") {
                    Ok(_) => Stop,
                    Err(stop) => stop,
                });
            }
            (Root::Resource { more, .. }, Some(of)) if known.is_none() => {
                let each = self.p.types.leaves(of);
                let each = self.c.u32(each);
                let by = self.c.bin(Bin::Mul, v, each);
                *more = Some(more.map_or(by, |m| self.c.bin(Bin::Add, m, by)));
                p.ty = of;
                return Ok(p);
            }
            _ => {}
        }
        if let Some(k) = known {
            if count != NO_END && k >= count {
                return Err(match self.unrolled.last() {
                    None => self.report.error(at, 3504, format_args!("array index out of bounds")),
                    Some(true) => {
                        self.beyond = true;
                        self.report.error(at, 3504, format_args!("literal loop terminated early due to out of bounds array access"))
                    }
                    Some(false) => {
                        self.beyond = true;
                        Stop
                    }
                });
            }
            self.narrow(&mut p, k, count, of);
            return Ok(p);
        }
        // Memory: the byte is worked out.
        if let Root::Memory { base, layout, .. } = &mut p.root {
            let step = match (of, types.get(p.ty)) {
                (Some(of), _) => Some(layout::stride(types, *layout, of)),
                (_, Type::Number(s, shape @ Shape::Matrix { .. })) => layout::steps(*layout, s, shape).0,
                (_, Type::Number(s, _)) if *layout == Layout::Tight && matches!(p.options[..], [Leaves::From(_)]) => Some(s.bytes()),
                _ => None,
            };
            if let Some(step) = step {
                let step = self.c.u32(step);
                let by = self.c.bin(Bin::Mul, v, step);
                *base = self.c.bin(Bin::Add, *base, by);
                self.narrow(&mut p, 0, count, of);
                return Ok(p);
            }
        }
        let leaves = count as usize * of.map_or(1, |of| self.p.types.leaves(of) as usize);
        match (&p.root, p.of) {
            (Root::Vars, Some(v)) if p.options.len() * count as usize > FEW.max(count as usize) || of.is_some() && (count as usize > FEW || leaves > 4 * FEW) => {
                // From the start again, with the variable in memory; this time it no longer matters.
                self.moved.insert(v);
                self.again = true;
            }
            (Root::Known(k), _) if of.is_some() && p.index.is_none() && leaves > FEW => {
                let k = k.clone();
                return self.table(p, &k, v, at);
            }
            _ => {}
        }
        // One of several.
        let mut options = Vec::with_capacity(p.options.len() * count as usize);
        for o in &p.options {
            for k in 0..count {
                let mut one = Place { ty: p.ty, root: p.root.clone(), index: None, options: vec![o.clone()], of: None };
                self.narrow(&mut one, k, count, of);
                options.append(&mut one.options);
            }
        }
        if options.len() > 1 << 12 {
            return Err(self.report.error(at, 3511, format_args!("an array is too large to be indexed here")));
        }
        p.index = Some(match p.index {
            Some(i) => {
                let n = self.c.u32(count);
                let i = self.c.bin(Bin::Mul, i, n);
                self.c.bin(Bin::Add, i, v)
            }
            None => v,
        });
        p.options = options;
        Ok(p)
    }

    /// Element `k` of `count`.
    fn narrow(&mut self, p: &mut Place, k: u32, count: u32, of: Option<Ty>) {
        let types = &self.p.types;
        match (of, p.layout()) {
            (Some(of), layout) => {
                let step = layout.map_or(types.leaves(of), |l| layout::stride(types, l, of));
                self.shift(p, k.wrapping_mul(step));
            }
            (None, _) => {
                let each = (types.leaves(p.ty) / count) as usize;
                let options = p.options.iter().map(|o| {
                    let all = self.numbers(p, o);
                    Leaves::These(all[k as usize * each..(k as usize + 1) * each].into())
                });
                p.options = options.collect();
            }
        }
        // What is left of a matrix or vector: `step` knows its type.
        p.ty = of.unwrap_or(p.ty);
    }

    /// A table of numbers known now, indexed by one that is not: it goes into
    /// memory that the shader reads.
    fn table(&mut self, p: Place, k: &Known, v: Value, at: Span) -> Got<Place> {
        let Leaves::From(first) = p.options[0] else { return Ok(p) };
        let first = self.data_of(k, first, p.ty, at)?;
        let base = self.c.u32(first);
        let place = Place { ty: p.ty, root: Root::Memory { on: Memory::Root(crate::DATA), base, layout: Layout::Rows, fetch: false }, index: None, options: vec![Leaves::From(0)], of: None };
        self.indexed(place, v, at)
    }

    // ---- Variables ----

    pub fn variable(&mut self, v: V) -> Got<Place> {
        let var = self.p.var(v);
        let ty = var.ty;
        if let Some(home) = self.homes.get(&v) {
            return Ok(match home {
                Home::Vars(first) => Place { of: Some(v), ..Place::new(ty, Root::Vars, *first) },
                Home::Place(p) => p.clone(),
                &Home::Memory(on, at) => Place::new(ty, Root::Memory { on, base: self.c.u32(at), layout: if on == Memory::Shared { Layout::Tight } else { Layout::Rows }, fetch: false }, 0),
            });
        }
        match var.role {
            Role::Constant { buffer, offset } => {
                let b = &self.p.buffers[buffer as usize];
                if b.whole.is_some() {
                    return Ok(Place::new(ty, Root::Resource { resource: self.p.resources.len() as u32 + buffer, more: None }, 0));
                }
                if self.p.types.has_objects(ty) {
                    return Ok(Place::new(ty, Root::Mixed(v), 0));
                }
                Ok(Place::new(ty, self.constants_of(buffer), offset))
            }
            Role::Resource(n) => Ok(Place::new(ty, Root::Resource { resource: n, more: None }, 0)),
            Role::Static if let Some(k) = &var.known => Ok(Place::new(ty, Root::Known(k.clone()), 0)),
            _ => {
                // Never declared where it is seen: it holds 0.
                self.declare(v);
                self.variable_home(v)
            }
        }
    }

    fn variable_home(&mut self, v: V) -> Got<Place> {
        let ty = self.p.var(v).ty;
        match self.homes.get(&v) {
            Some(_) => self.variable(v),
            None => Ok(Place::values(ty, Vec::new())),
        }
    }

    // ---- Reading ----

    pub fn load_place(&mut self, p: &Place) -> Vals {
        let scalars = self.scalars(p.ty);
        let Some(index) = p.index else {
            let all = self.numbers(p, &p.options[0]);
            return self.read(&p.root, &all, &scalars);
        };
        let mut got: Option<Vals> = None;
        for (k, o) in p.options.iter().enumerate().rev() {
            let all = self.numbers(p, o);
            let here: Vals = self.read(&p.root, &all, &scalars).into_iter().map(|v| self.c.plain(v)).collect();
            got = Some(match got {
                None => here,
                Some(other) => {
                    let k = self.c.u32(k as u32);
                    let on = self.c.cmp(Cmp::Eq, index, k);
                    here.into_iter().zip(other).map(|(a, b)| self.c.select(on, a, b)).collect()
                }
            });
        }
        got.unwrap_or_default()
    }

    fn read(&mut self, root: &Root, numbers: &[u32], scalars: &[Scalar]) -> Vals {
        match root {
            Root::Vars => numbers.iter().map(|&n| self.c.get(Var(n))).collect(),
            Root::Values(all) => numbers.iter().map(|&n| all[n as usize]).collect(),
            Root::Known(k) => numbers.iter().zip(scalars).map(|(&n, &s)| self.c.constant(crate::check::known::form(s), k[n as usize])).collect(),
            Root::Memory { on, base, layout, fetch } => {
                if let (true, Memory::View(b)) = (*fetch, on) {
                    return self.read_texels(*b, *base, numbers, scalars);
                }
                self.read_memory(*on, *base, *layout, numbers, scalars)
            }
            Root::Texel { view, of, at, level, sample } => {
                let got = self.c.op_as(Some(Form::I32), 4, Op::Fetch { view: *view, at: *at, lod: *level, sample: *sample });
                let all = self.from_texel(got, of.of);
                numbers.iter().map(|&n| all[n as usize]).collect()
            }
            Root::Vertices { list, vertex } => {
                let zero = self.c.i32(0);
                let vertex = vertex.unwrap_or(zero);
                numbers.iter().zip(scalars).map(|(&n, &s)| self.vertex(*list, vertex, n, s)).collect()
            }
            &Root::Mixed(v) => self.read_mixed(v, numbers),
            Root::Resource { resource, more } => numbers.iter().map(|&n| self.new_handle(*resource, n, *more)).collect(),
        }
    }

    /// The numbers whose words lie at these bytes, read in as few pieces as go.
    fn read_memory(&mut self, on: Memory, base: Value, layout: Layout, numbers: &[u32], scalars: &[Scalar]) -> Vals {
        let words = words_of(numbers, scalars);
        let rows = layout != Layout::Tight;
        let mut got: Vec<Value> = vec![Value(0); words.len()];
        let mut k = 0;
        while k < words.len() {
            let first = words[k].0;
            // Up to the end of the row, or as long as they lie side by side.
            let fits = |n: usize| if rows { words[n].0 / 16 == first / 16 } else { words[n].0 < first + 16 && words[n].0 - words[n - 1].0 <= 4 };
            let mut end = k + 1;
            while end < words.len() && fits(end) {
                end += 1;
            }
            let float = words[k..end].iter().all(|w| w.1);
            let t = if float { Form::F32 } else { Form::I32 };
            let still = self.c.known(base).filter(|_| rows);
            let (from, count, piece) = match (still, on) {
                // A row of constants is read once.
                (Some(b), Memory::View(bound)) => {
                    let row = (b as u32 + first) / 16 * 16;
                    let key = (float as u8, bound.table, self.slot_key(bound), 0);
                    let key = (key.0, key.1 << 24 | key.2, row, 0);
                    let piece = self.c.recall(key).unwrap_or_else(|| {
                        let at = self.c.u32(row);
                        let piece = self.c.op_as(Some(t), 4, Op::Load { from: on, at });
                        self.reads.insert(piece[0].0, row);
                        self.c.remember(key, piece);
                        piece
                    });
                    (row - b as u32, 4, piece)
                }
                _ => {
                    let count = (words[end - 1].0 - first) / 4 + 1;
                    let by = self.c.u32(first);
                    let at = self.c.bin(Bin::Add, base, by);
                    let piece = self.c.op_as(Some(t), count as u8, Op::Load { from: on, at });
                    self.reads.insert(piece[0].0, first);
                    (first, count, piece)
                }
            };
            debug_assert!(count <= 4);
            for w in k..end {
                got[w] = piece[((words[w].0 - from) / 4) as usize];
            }
            k = end;
        }
        let all = self.gather_words(numbers, scalars, &words, &got);
        if layout == Layout::Tight && matches!(on, Memory::View(_)) {
            for (v, at) in all.iter().zip(numbers).zip(scalars).filter(|x| *x.1 == Scalar::Bool).map(|x| x.0) {
                let word = got[words.binary_search_by_key(at, |w| w.0).unwrap_or(0)];
                let word = self.c.bits(Form::I32, word);
                self.masks.insert(v.0, word);
            }
        }
        all
    }

    /// The same of a `tbuffer`: a row is a texel.
    fn read_texels(&mut self, view: Bound, base: Value, numbers: &[u32], scalars: &[Scalar]) -> Vals {
        let words = words_of(numbers, scalars);
        let (mut got, mut row): (Vec<Value>, Option<(u32, [Value; 4])>) = (Vec::new(), None);
        for &(at, _) in &words {
            let piece = match row {
                Some((r, piece)) if r == at / 16 => piece,
                _ => {
                    let (by, four, zero) = (self.c.u32(at / 16 * 16), self.c.i32(4), self.c.i32(0));
                    let byte = self.c.bin(Bin::Add, base, by);
                    let texel = self.c.bin(Bin::ShrU, byte, four);
                    let piece = self.c.op_as(Some(Form::I32), 4, Op::Fetch { view, at: [texel, zero, zero, zero], lod: zero, sample: zero });
                    self.reads.insert(piece[0].0, at / 16 * 16);
                    piece
                }
            };
            row = Some((at / 16, piece));
            got.push(piece[(at % 16 / 4) as usize]);
        }
        self.gather_words(numbers, scalars, &words, &got)
    }

    fn gather_words(&mut self, numbers: &[u32], scalars: &[Scalar], words: &[(u32, bool)], got: &[Value]) -> Vals {
        let find = |at: u32| words.binary_search_by_key(&at, |w| w.0).map_or(Value(0), |k| got[k]);
        numbers.iter().zip(scalars).map(|(&at, &s)| self.from_words(find(at), if s == Scalar::Double { Some(find(at + 4)) } else { None }, s)).collect()
    }

    /// A number from its word, or two, in memory.
    pub fn from_words(&mut self, low: Value, high: Option<Value>, s: Scalar) -> Value {
        match (s, high) {
            (Scalar::Bool, _) => {
                let low = self.c.bits(Form::I32, low);
                self.c.truth(low)
            }
            (Scalar::Double, Some(high)) => {
                let (low, high) = (self.c.bits(Form::I32, low), self.c.bits(Form::I32, high));
                let low = self.c.convert(Conv::WidenU, Form::I64, low);
                let high = self.c.convert(Conv::WidenU, Form::I64, high);
                let by = self.c.constant(Form::I64, 32);
                let high = self.c.bin(Bin::Shl, high, by);
                let all = self.c.bin(Bin::Or, high, low);
                self.c.convert(Conv::Bits, Form::F64, all)
            }
            _ => self.c.bits(crate::check::known::form(s), low),
        }
    }

    /// The word or two of a number in memory.
    pub fn to_words(&mut self, v: Value) -> (Value, Option<Value>) {
        match self.c.ty(v) {
            Form::Bool => {
                let (all, none) = (self.c.i32(-1), self.c.i32(0));
                (self.c.select(v, all, none), None)
            }
            Form::F64 => {
                let bits = self.c.convert(Conv::Bits, Form::I64, v);
                let by = self.c.constant(Form::I64, 32);
                let high = self.c.bin(Bin::ShrU, bits, by);
                (self.c.convert(Conv::Narrow, Form::I32, bits), Some(self.c.convert(Conv::Narrow, Form::I32, high)))
            }
            _ => (v, None),
        }
    }

    /// The number of a place that is one leaf, not one of several.
    pub fn only(&self, p: &Place) -> Option<u32> {
        match (p.index, &self.numbers(p, &p.options[0])[..]) {
            (None, &[n]) => Some(n),
            _ => None,
        }
    }

    // ---- Writing ----

    pub fn store(&mut self, p: &Place, v: &[Value]) {
        let Some(index) = p.index else {
            let all = self.numbers(p, &p.options[0]);
            return self.write(&p.root, &all, v);
        };
        for (k, o) in p.options.iter().enumerate() {
            let all = self.numbers(p, o);
            let k = self.c.u32(k as u32);
            let on = self.c.cmp(Cmp::Eq, index, k);
            if let Root::Vars = p.root {
                for (&n, &v) in all.iter().zip(v) {
                    let old = self.c.get(Var(n));
                    let old = self.c.plain(old);
                    let new = self.c.select(on, v, old);
                    self.c.set(Var(n), new);
                }
            } else {
                let mask = self.c.mask;
                let both = mask.map_or(on, |m| self.c.bin(Bin::And, m, on));
                self.c.mask = Some(both);
                self.write(&p.root, &all, v);
                self.c.mask = mask;
            }
        }
    }

    fn write(&mut self, root: &Root, numbers: &[u32], v: &[Value]) {
        match root {
            Root::Vars => numbers.iter().zip(v).for_each(|(&n, &v)| self.c.set(Var(n), v)),
            Root::Memory { on, base, layout, fetch: false } => self.write_memory(*on, *base, *layout, numbers, v),
            Root::Texel { view, of, at, .. } => {
                // The leaves in their order: the checker sees to it that all are there.
                let mut all: Vals = v.to_vec();
                for (&n, &v) in numbers.iter().zip(v) {
                    if let Some(to) = all.get_mut(n as usize) {
                        *to = v;
                    }
                }
                let values = self.to_texel(&all, of.of);
                self.c.act(Op::Write { view: *view, at: *at, values });
            }
            _ => {}
        }
    }

    fn write_memory(&mut self, on: Memory, base: Value, layout: Layout, numbers: &[u32], v: &[Value]) {
        let mut words: Vec<(u32, Value)> = Vec::with_capacity(v.len());
        for (&at, &v) in numbers.iter().zip(v) {
            let (low, high) = self.to_words(v);
            words.push((at, low));
            words.extend(high.map(|h| (at + 4, h)));
        }
        words.sort_by_key(|w| w.0);
        let mut k = 0;
        while k < words.len() {
            let first = words[k].0;
            let mut end = k + 1;
            while end < words.len() && end - k < 4 && words[end].0 == first + 4 * (end - k) as u32 && (layout == Layout::Tight || words[end].0 / 16 == first / 16) {
                end += 1;
            }
            let by = self.c.u32(first);
            let at = self.c.bin(Bin::Add, base, by);
            let values = core::array::from_fn(|n| words[k + n.min(end - k - 1)].1);
            self.c.act(Op::Store { to: on, at, values, count: (end - k) as u8 });
            k = end;
        }
    }

    // ---- Elements of buffers and textures ----

    /// Whole coordinates of a texture's element: x, y, z, layer.
    pub fn coordinates(&mut self, o: Object, e: E) -> Got<[Value; 4]> {
        let v = self.value(e)?;
        Ok(self.spread(o.kind, &v))
    }

    /// A place's numbers as the form has them: x, y, z, layer.
    pub fn spread(&mut self, kind: Kind, v: &[Value]) -> [Value; 4] {
        let (n, zero) = (kind.coordinates(), self.c.zero(v.first().map_or(Form::I32, |&v| self.c.ty(v))));
        core::array::from_fn(|k| match k {
            3 if kind.is_array() => v.get(n).copied().unwrap_or(zero),
            0..=2 if k < n => v.get(k).copied().unwrap_or(zero),
            _ => zero,
        })
    }

    /// `object[i]`.
    fn element(&mut self, p: &Place, o: Object, i: E) -> Got<Place> {
        if let (Root::Vertices { list, .. }, true) = (&p.root, o.kind.is_patch()) {
            let list = *list;
            let v = self.value(i)?[0];
            return Ok(Place::new(o.of, Root::Vertices { list, vertex: Some(v) }, 0));
        }
        let h = self.handle_of(p, i)?;
        if o.kind.is_structured() {
            let v = self.value(i)?[0];
            let stride = layout::stride(&self.p.types, Layout::Tight, o.of);
            let stride = self.c.u32(stride);
            let base = self.c.bin(Bin::Mul, v, stride);
            return Ok(Place::new(o.of, Root::Memory { on: Memory::View(h.bound), base, layout: Layout::Tight, fetch: false }, 0));
        }
        let at = self.coordinates(o, i)?;
        let zero = self.c.i32(0);
        Ok(Place::new(o.of, Root::Texel { view: h.bound, of: o, at, level: zero, sample: zero }, 0))
    }

    /// The contents of a `ConstantBuffer<T>`.
    fn whole_buffer(&mut self, p: &Place, o: Object) -> Got<Place> {
        let Root::Resource { resource, more } = p.root else {
            return Err(self.report.plain(3000, format_args!("a ConstantBuffer has to be known when the shader is compiled")));
        };
        let buffer = resource - self.p.resources.len() as u32;
        let element = self.numbers(p, &p.options[0])[0];
        let bound = self.buffer(buffer, element, more);
        let zero = self.c.i32(0);
        let fetch = o.kind == Kind::TextureBuffer;
        Ok(Place::new(o.of, Root::Memory { on: Memory::View(bound), base: zero, layout: Layout::Constant, fetch }, 0))
    }
}

/// The words of these numbers, sorted; whether each is a float.
fn words_of(numbers: &[u32], scalars: &[Scalar]) -> Vec<(u32, bool)> {
    let mut words = Vec::with_capacity(numbers.len());
    for (&at, &s) in numbers.iter().zip(scalars) {
        words.push((at, crate::check::known::form(s) == Form::F32));
        if s == Scalar::Double {
            words.push((at + 4, false));
        }
    }
    words.sort_unstable_by_key(|w| w.0);
    words.dedup_by_key(|w| w.0);
    words
}
