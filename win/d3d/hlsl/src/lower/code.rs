//! Writes the shader form, and knows while it writes: what is constant is
//! worked out at once (as `opos_shader::arith` says), and of each variable
//! what it holds just now, so that most are never read.
//!
//! Where a block may not be opened, because pixels need their neighbours'
//! numbers inside (`flat`), everything runs for every lane: a `set` then
//! takes effect only where the mask holds, and what does something outside of
//! the lane goes into a block of its own.

use super::unset::Unset;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::check::{Gives, gives};
use opos_shader::{Bin, Block, Cmp, Conv, Inst, Op, Shader, Shape, Stage, Tri, Type, Un, Value, Var, arith};

/// What a variable holds now.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Now {
    Unknown,
    Known(u64),
    /// Made in the block that stands so deep in `open`, whose number is the third.
    Is(Value, u32, Block),
}

/// What a memo is about: see [`Code::recall`].
pub type Key = (u8, u32, u32, u8);

struct Level {
    block: Block,
    constants: BTreeMap<(u8, u64), Value>,
    memo: BTreeMap<Key, [Value; 4]>,
    log: usize, // where `Code::log` stood
    ended: bool,
    /// What lanes changed that then left the loop: known no more behind it.
    lost: Vec<Var>,
}

/// What a block changed, once it is closed.
pub struct Closed {
    changed: Vec<(Var, Now)>,
    ended: bool,
    lost: Vec<Var>,
}

impl Closed {
    fn nothing(ended: bool) -> Closed {
        Closed { changed: Vec::new(), ended, lost: Vec::new() }
    }

    /// The variables that were constants at its end.
    pub fn known(&self) -> Vec<(Var, u64)> {
        self.changed.iter().filter_map(|&(v, n)| if let Now::Known(bits) = n { Some((v, bits)) } else { None }).collect()
    }

    pub fn variables(&self) -> impl Iterator<Item = Var> + '_ {
        self.changed.iter().map(|x| x.0)
    }
}

/// To come back to: see [`Code::back`].
pub struct Mark {
    values: usize,
    vars: usize,
    blocks: usize,
    lengths: Vec<usize>,
    log: usize,
    kept: usize,
}

pub struct Code {
    pub shader: Shader,
    known: Vec<Option<u64>>,
    /// No whole number is larger, read without a sign.
    most: Vec<u32>,
    now: Vec<Now>,
    log: Vec<(Var, Now)>,
    open: Vec<Level>,
    /// Lanes that count, where all run.
    pub mask: Option<Value>,
    /// Values nobody set, and what was made from them.
    pub unset: Unset,
    /// Instructions so far that others see.
    pub effects: usize,
    /// Instructions written, those that were taken back too.
    pub work: usize,
    /// Those that stand.
    pub kept: usize,
    /// The first thing that went wrong: a fault of the compiler.
    pub wrong: Option<&'static str>,
}

fn number(t: Type) -> u8 {
    match t {
        Type::Bool => 0,
        Type::I32 => 1,
        Type::F32 => 2,
        Type::I64 => 3,
        Type::F64 => 4,
    }
}

/// Whether it does something that others see.
fn acts(op: &Op) -> bool {
    matches!(op, Op::Store { .. } | Op::Write { .. } | Op::Atomic { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } | Op::Emit(_) | Op::Cut(_) | Op::Break | Op::Continue | Op::Return)
}

impl Code {
    pub fn new(stage: Stage) -> Code {
        let shader = Shader { stage, values: Vec::new(), vars: Vec::new(), blocks: vec![Vec::new()], inputs: Vec::new(), outputs: Vec::new(), group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None };
        let first = Level { block: Block(0), constants: BTreeMap::new(), memo: BTreeMap::new(), log: 0, ended: false, lost: Vec::new() };
        Code { shader, known: Vec::new(), most: Vec::new(), now: Vec::new(), log: Vec::new(), open: vec![first], mask: None, unset: Unset::default(), effects: 0, work: 0, kept: 0, wrong: None }
    }

    // ---- Constants ----

    pub fn constant(&mut self, t: Type, bits: u64) -> Value {
        if let Some(&v) = self.open.iter().find_map(|l| l.constants.get(&(number(t), bits))) {
            return v;
        }
        let v = self.write(1, Op::Const(t, bits), t);
        self.known[v.0 as usize] = Some(bits);
        if let Some(l) = self.open.last_mut() {
            l.constants.insert((number(t), bits), v);
        }
        v
    }

    pub fn f32(&mut self, v: f32) -> Value {
        self.constant(Type::F32, v.to_bits().into())
    }

    pub fn i32(&mut self, v: i32) -> Value {
        self.constant(Type::I32, (v as u32).into())
    }

    pub fn u32(&mut self, v: u32) -> Value {
        self.constant(Type::I32, v.into())
    }

    pub fn bool(&mut self, v: bool) -> Value {
        self.constant(Type::Bool, v.into())
    }

    /// 0 of a type, which stands for number `n` of what is not set.
    pub fn nothing(&mut self, t: Type, n: usize) -> Value {
        self.unknown_as(t, 0, n, false)
    }

    /// A constant of its own, made from something that is not set.
    fn unknown_as(&mut self, t: Type, bits: u64, n: usize, worked: bool) -> Value {
        let v = self.write(1, Op::Const(t, bits), t);
        self.known[v.0 as usize] = Some(bits);
        self.unset.mark(v, n, worked);
        v
    }

    /// What was worked out at once, from these.
    fn worked(&mut self, t: Type, bits: u64, from: &[Value]) -> Value {
        match from.iter().find_map(|&v| self.unset.of(v)) {
            Some(n) => self.unknown_as(t, bits, n, true),
            None => self.constant(t, bits),
        }
    }

    /// The same number, as if somebody had set it.
    pub fn plain(&mut self, v: Value) -> Value {
        match (self.unset.of(v), self.known(v)) {
            (Some(_), Some(bits)) => self.constant(self.ty(v), bits),
            _ => v,
        }
    }

    /// Whether all lanes that are left are here.
    pub fn everybody(&self) -> bool {
        self.open.len() == 1 && self.mask.is_none()
    }

    /// 0 of a type.
    pub fn zero(&mut self, t: Type) -> Value {
        self.constant(t, 0)
    }

    /// A whole number that is decided at the end: a register's.
    pub fn later(&mut self) -> Value {
        self.write(1, Op::Const(Type::I32, 0), Type::I32)
    }

    /// Values made before, here or around here, that are the same whenever
    /// they are made: inputs, rows of constant buffers.
    pub fn recall(&self, key: Key) -> Option<[Value; 4]> {
        self.open.iter().find_map(|l| l.memo.get(&key).copied())
    }

    pub fn remember(&mut self, key: Key, values: [Value; 4]) {
        if let Some(l) = self.open.last_mut() {
            l.memo.insert(key, values);
        }
    }

    /// The bits of a value that is known now.
    pub fn known(&self, v: Value) -> Option<u64> {
        self.known.get(v.0 as usize).copied().flatten()
    }

    pub fn ty(&self, v: Value) -> Type {
        self.shader.values.get(v.0 as usize).copied().unwrap_or(Type::I32)
    }

    // ---- Operations ----

    fn push(&mut self, first: Value, count: u8, op: Op) {
        let ends = matches!(op, Op::Break | Op::Continue | Op::Return);
        let Some(l) = self.open.last_mut() else { return };
        if l.ended {
            return; // nobody comes here
        }
        l.ended = ends;
        self.work += 1;
        self.kept += 1;
        self.shader.blocks[l.block.0 as usize].push(Inst { first, count, op });
    }

    fn write(&mut self, count: u8, op: Op, t: Type) -> Value {
        let first = Value(self.shader.values.len() as u32);
        self.shader.values.extend((0..count).map(|_| t));
        self.known.extend((0..count).map(|_| None));
        self.most.extend((0..count).map(|_| u32::MAX));
        self.push(first, count, op);
        first
    }

    fn fault(&mut self, what: &'static str) {
        self.wrong.get_or_insert(what);
    }

    /// An operation as it is, the last result repeated up to four.
    /// `t`: the type of 32-bit results that the form leaves open.
    pub fn op_as(&mut self, t: Option<Type>, count: u8, op: Op) -> [Value; 4] {
        if self.mask.is_some() && acts(&op) {
            return self.masked(t, count, op);
        }
        self.effects += usize::from(matches!(op, Op::Store { to: opos_shader::Place::View(_), .. } | Op::Write { .. } | Op::Atomic { .. } | Op::AtomicTexel { .. } | Op::Counter { .. }));
        let asks = if self.unset.is_empty() || !self.everybody() { None } else { self.unset.asked_by(&op) };
        let (n, t) = match gives(&self.shader, &op) {
            Ok(Gives::Nothing) => (0, Type::I32),
            Ok(Gives::Of(n, own)) => (n, own),
            Ok(Gives::Words(n, own)) => (n, t.unwrap_or(own)),
            Ok(Gives::Some(own)) => (count.clamp(1, 4), t.unwrap_or(own)),
            Err(e) => {
                self.fault(e);
                (count, t.unwrap_or(Type::F32))
            }
        };
        if n == 0 {
            self.push(Value(0), 0, op);
            self.unset.used(asks, None);
            return [Value(0); 4];
        }
        let first = self.write(n, op, t);
        self.unset.used(asks, Some(first));
        core::array::from_fn(|k| Value(first.0 + (k as u32).min(u32::from(n) - 1)))
    }

    /// Floats of a texture, whole numbers of memory.
    pub fn op(&mut self, count: u8, op: Op) -> [Value; 4] {
        self.op_as(None, count, op)
    }

    pub fn one(&mut self, op: Op) -> Value {
        self.op(1, op)[0]
    }

    /// An operation without a result.
    pub fn act(&mut self, op: Op) {
        self.op(0, op);
    }

    /// Only for the lanes of the mask.
    fn masked(&mut self, t: Option<Type>, count: u8, op: Op) -> [Value; 4] {
        let Some(mask) = self.mask.take() else { return [Value(0); 4] };
        self.enter();
        let got = self.op_as(t, count, op);
        let mut vars = Vec::new();
        for &v in &got[..usize::from(count)] {
            let var = self.shader.vars.len() as u32;
            self.shader.vars.push(self.ty(v));
            self.now.push(Now::Unknown);
            self.set(Var(var), v);
            vars.push(Var(var));
        }
        let closed = self.leave();
        self.finish_if(mask, closed, None);
        self.mask = Some(mask);
        if count == 0 {
            return got;
        }
        let vals: Vec<Value> = vars.into_iter().map(|v| self.get(v)).collect();
        core::array::from_fn(|k| vals[k.min(vals.len() - 1)])
    }

    pub fn un(&mut self, op: Un, a: Value) -> Value {
        let t = self.ty(a);
        match self.known(a) {
            Some(x) => self.worked(t, arith::unary(op, t, x), &[a]),
            None => self.one(Op::Unary(op, a)),
        }
    }

    pub fn bin(&mut self, op: Bin, a: Value, b: Value) -> Value {
        let t = self.ty(a);
        let (x, y) = (self.known(a), self.known(b));
        if let (Some(x), Some(y)) = (x, y) {
            return self.worked(t, arith::binary(op, t, x, y), &[a, b]);
        }
        // What changes nothing, of whole numbers and truths.
        match (t, op, x, y) {
            _ if self.unset.of(a).or(self.unset.of(b)).is_some() => {}
            (Type::I32, Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => return b,
            (Type::I32, Bin::Add | Bin::Or | Bin::Xor | Bin::Sub | Bin::Shl | Bin::Shr | Bin::ShrU, _, Some(0)) => return a,
            (Type::I32, Bin::Mul, Some(1), _) => return b,
            (Type::I32, Bin::Mul | Bin::Div | Bin::DivU, _, Some(1)) => return a,
            (Type::Bool, Bin::And, Some(1), _) | (Type::Bool, Bin::Or | Bin::Xor, Some(0), _) => return b,
            (Type::Bool, Bin::And, _, Some(1)) | (Type::Bool, Bin::Or | Bin::Xor, _, Some(0)) => return a,
            (Type::Bool | Type::I32, Bin::And, Some(0), _) | (Type::I32, Bin::Mul, Some(0), _) => return a,
            (Type::Bool | Type::I32, Bin::And, _, Some(0)) | (Type::I32, Bin::Mul, _, Some(0)) => return b,
            (Type::Bool, Bin::Or, Some(1), _) => return a,
            (Type::Bool, Bin::Or, _, Some(1)) => return b,
            _ => {}
        }
        let v = self.one(Op::Binary(op, a, b));
        if t == Type::I32 {
            let (x, y) = (self.most(a), self.most(b));
            self.most[v.0 as usize] = match (op, self.known(b)) {
                (Bin::And, _) => x.min(y),
                (Bin::RemU, Some(n @ 1..)) => x.min(n as u32 - 1),
                (Bin::ShrU, Some(n @ 0..=31)) => x >> n,
                _ => u32::MAX,
            };
        }
        v
    }

    fn most(&self, v: Value) -> u32 {
        self.known(v).map_or(self.most.get(v.0 as usize).copied().unwrap_or(u32::MAX), |k| k as u32)
    }

    /// Whether a comparison of whole numbers holds for all they can be.
    fn sure(&self, op: Cmp, a: Value, b: Value) -> Option<bool> {
        let (x, y) = (self.known(a).map(|k| k as u32), self.known(b).map(|k| k as u32));
        let (most_a, most_b) = (self.most(a), self.most(b));
        let positive = most_a.max(most_b) <= i32::MAX as u32;
        match op {
            Cmp::LtU if x.is_some_and(|x| x >= most_b) || y == Some(0) => Some(false),
            Cmp::LtU if y.is_some_and(|y| most_a < y) => Some(true),
            Cmp::LeU if x.is_some_and(|x| x > most_b) => Some(false),
            Cmp::LeU if y.is_some_and(|y| most_a <= y) || x == Some(0) => Some(true),
            Cmp::Lt if positive => self.sure(Cmp::LtU, a, b),
            Cmp::Le if positive => self.sure(Cmp::LeU, a, b),
            _ => None,
        }
    }

    pub fn tri(&mut self, op: Tri, a: Value, b: Value, c: Value) -> Value {
        let t = self.ty(a);
        match (self.known(a), self.known(b), self.known(c)) {
            (Some(x), Some(y), Some(z)) => self.worked(t, arith::ternary(op, t, x, y, z), &[a, b, c]),
            _ => self.one(Op::Ternary(op, a, b, c)),
        }
    }

    pub fn cmp(&mut self, op: Cmp, a: Value, b: Value) -> Value {
        let t = self.ty(a);
        match (self.known(a), self.known(b)) {
            (Some(x), Some(y)) => self.worked(Type::Bool, arith::compare(op, t, x, y).into(), &[a, b]),
            _ => match self.sure(op, a, b) {
                Some(yes) if t == Type::I32 => self.bool(yes),
                _ => self.one(Op::Compare(op, a, b)),
            },
        }
    }

    pub fn select(&mut self, on: Value, a: Value, b: Value) -> Value {
        match self.known(on) {
            Some(0) => b,
            Some(_) => a,
            None if a == b => a,
            None => self.one(Op::Select(on, a, b)),
        }
    }

    pub fn convert(&mut self, c: Conv, to: Type, a: Value) -> Value {
        match self.known(a) {
            Some(x) => {
                let bits = arith::convert(c, self.ty(a), to, x);
                match self.unset.of(a) {
                    // The same thing in another form.
                    Some(n) => self.unknown_as(to, bits, n, self.unset.worked(a)),
                    None => self.constant(to, bits),
                }
            }
            None => self.one(Op::Convert(c, to, a)),
        }
    }

    pub fn not(&mut self, a: Value) -> Value {
        self.un(Un::Not, a)
    }

    /// The same 32 bits as another type.
    pub fn bits(&mut self, to: Type, a: Value) -> Value {
        if self.ty(a) == to { a } else { self.convert(Conv::Bits, to, a) }
    }

    /// The bool a word of memory is.
    pub fn truth(&mut self, a: Value) -> Value {
        let zero = self.zero(self.ty(a));
        self.cmp(Cmp::Ne, a, zero)
    }

    /// 1 or 0.
    pub fn digit(&mut self, a: Value) -> Value {
        let one = self.i32(1);
        let zero = self.i32(0);
        self.select(a, one, zero)
    }

    // ---- Variables ----

    pub fn var(&mut self, t: Type) -> Var {
        self.shader.vars.push(t);
        self.now.push(Now::Unknown);
        Var(self.shader.vars.len() as u32 - 1)
    }

    fn learn(&mut self, v: Var, new: Now) {
        let old = core::mem::replace(&mut self.now[v.0 as usize], new);
        self.log.push((v, old));
    }

    fn sees(&self, depth: u32, block: Block) -> bool {
        self.open.get(depth as usize).is_some_and(|l| l.block == block)
    }

    pub fn get(&mut self, v: Var) -> Value {
        let t = self.shader.vars[v.0 as usize];
        match self.now[v.0 as usize] {
            Now::Known(bits) => self.constant(t, bits),
            Now::Is(value, depth, block) if self.sees(depth, block) => value,
            _ => {
                let got = self.one(Op::Get(v));
                self.learn_value(v, got);
                got
            }
        }
    }

    fn learn_value(&mut self, v: Var, a: Value) {
        let depth = self.open.len() as u32 - 1;
        let block = self.open[depth as usize].block;
        let new = self.known(a).filter(|_| self.unset.of(a).is_none()).map_or(Now::Is(a, depth, block), Now::Known);
        self.learn(v, new);
    }

    pub fn set(&mut self, v: Var, a: Value) {
        let a = match self.mask {
            Some(mask) => {
                let old = self.get(v);
                self.select(mask, a, old)
            }
            None => a,
        };
        self.fill(v, a);
    }

    /// Whatever the mask says: a variable's first value, which nobody saw before.
    pub fn fill(&mut self, v: Var, a: Value) {
        if self.ty(a) != self.shader.vars[v.0 as usize] {
            self.fault("a variable gets a value of another type");
        }
        self.push(Value(0), 0, Op::Set(v, a));
        self.learn_value(v, a);
    }

    /// A new variable that holds 0; where a loop comes back to it, it is made 0 again.
    pub fn fresh(&mut self, zero: Value, again: bool) -> Var {
        let v = self.var(self.ty(zero));
        if again {
            self.fill(v, zero);
        } else {
            self.learn_value(v, zero);
        }
        v
    }

    /// What is known here of variables, because it was at the end of a block
    /// that every lane comes from.
    pub fn assume(&mut self, known: &[(Var, u64)]) {
        for &(v, bits) in known {
            self.learn(v, Now::Known(bits));
        }
    }

    /// Nothing is known of them from here on.
    pub fn forget(&mut self, vars: impl IntoIterator<Item = Var>) {
        for v in vars {
            if self.now[v.0 as usize] != Now::Unknown {
                self.learn(v, Now::Unknown);
            }
        }
    }

    // ---- Blocks ----

    /// Whether nothing that follows here is ever reached.
    pub fn ended(&self) -> bool {
        self.open.last().is_some_and(|l| l.ended)
    }

    pub fn enter(&mut self) {
        self.shader.blocks.push(Vec::new());
        let block = Block(self.shader.blocks.len() as u32 - 1);
        self.open.push(Level { block, constants: BTreeMap::new(), memo: BTreeMap::new(), log: self.log.len(), ended: false, lost: Vec::new() });
    }

    fn leave_as(&mut self) -> (Block, Closed) {
        let Some(l) = self.open.pop() else { return (Block(0), Closed::nothing(true)) };
        let mut changed: Vec<(Var, Now)> = Vec::new();
        // Back to what was known before; the last word on each variable stays.
        let mut seen = BTreeMap::new();
        for &(v, _) in &self.log[l.log..] {
            seen.insert(v.0, self.now[v.0 as usize]);
        }
        while self.log.len() > l.log {
            if let Some((v, old)) = self.log.pop() {
                self.now[v.0 as usize] = old;
            }
        }
        changed.extend(seen.into_iter().map(|(v, n)| (Var(v), n)));
        let mut lost = l.lost;
        if l.ended {
            lost.extend(changed.iter().map(|c| c.0));
        }
        (l.block, Closed { changed, ended: l.ended, lost })
    }

    /// The number a variable holds for sure.
    pub fn constant_in(&self, v: Var) -> Option<u64> {
        if let Now::Known(bits) = self.now[v.0 as usize] { Some(bits) } else { None }
    }

    /// Whether anything is known of a variable.
    pub fn knows(&self, v: Var) -> bool {
        self.now[v.0 as usize] != Now::Unknown
    }

    /// Closes the block; what it changed is not known outside until
    /// `finish_if` or `finish_loop` takes it.
    pub fn leave(&mut self) -> (Block, Closed) {
        self.leave_as()
    }

    /// Writes the If of one or two closed blocks, and joins what they changed.
    pub fn finish_if(&mut self, on: Value, then: (Block, Closed), other: Option<(Block, Closed)>) {
        let (then, a) = then;
        let (other, b) = other.map_or((None, Closed::nothing(false)), |(b, c)| (Some(b), c));
        self.push(Value(0), 0, Op::If { on, then, other });
        if let Some(l) = self.open.last_mut() {
            l.lost.extend(a.lost.iter().chain(&b.lost));
        }
        if a.ended && b.ended {
            if let Some(l) = self.open.last_mut() {
                // All lanes went elsewhere: the form wants nothing more here.
                l.ended = other.is_some();
            }
        }
        let find = |c: &Closed, v: Var| c.changed.binary_search_by_key(&v.0, |x| x.0.0).ok().map(|k| c.changed[k].1);
        let mut vars: Vec<Var> = a.changed.iter().chain(&b.changed).map(|x| x.0).collect();
        vars.sort_unstable_by_key(|v| v.0);
        vars.dedup();
        for v in vars {
            let before = self.now[v.0 as usize];
            let x = find(&a, v).unwrap_or(before);
            let y = find(&b, v).unwrap_or(before);
            let new = match (a.ended, b.ended) {
                (true, false) => y,
                (false, true) => x,
                _ if x == y => x,
                _ => Now::Unknown,
            };
            let new = match new {
                Now::Is(_, depth, block) if !self.sees(depth, block) => Now::Unknown,
                n => n,
            };
            if new != before {
                self.learn(v, new);
            }
        }
    }

    /// Writes the Loop of a closed block. What it changed is unknown after it;
    /// `forget` before it what it changes.
    pub fn finish_loop(&mut self, body: (Block, Closed)) {
        self.push(Value(0), 0, Op::Loop(body.0));
        self.forget(body.1.changed.into_iter().map(|x| x.0).chain(body.1.lost));
    }

    // ---- Taking back ----

    pub fn mark(&self) -> Mark {
        let lengths = self.open.iter().map(|l| self.shader.blocks[l.block.0 as usize].len()).collect();
        Mark { values: self.shader.values.len(), vars: self.shader.vars.len(), blocks: self.shader.blocks.len(), lengths, log: self.log.len(), kept: self.kept }
    }

    /// Everything as it was at the mark, of which the blocks are still open.
    pub fn back(&mut self, m: Mark) {
        while self.open.len() > m.lengths.len() {
            self.open.pop();
        }
        while self.log.len() > m.log {
            if let Some((v, old)) = self.log.pop() {
                self.now[v.0 as usize] = old;
            }
        }
        for (l, &n) in self.open.iter_mut().zip(&m.lengths) {
            let list = &mut self.shader.blocks[l.block.0 as usize];
            if list.len() > n {
                list.truncate(n);
                l.ended = false;
            }
            l.constants.retain(|_, v| (v.0 as usize) < m.values);
            l.memo.retain(|_, v| (v[0].0 as usize) < m.values);
        }
        self.unset.back(m.values);
        self.kept = m.kept;
        self.shader.values.truncate(m.values);
        self.known.truncate(m.values);
        self.most.truncate(m.values);
        self.shader.vars.truncate(m.vars);
        self.now.truncate(m.vars);
        self.shader.blocks.truncate(m.blocks);
    }
}
