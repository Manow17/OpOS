//! Fewer words for writing a shader than the `Builder` needs.

use opos_shader::Builder;
use opos_shader::*;

pub type V = Value;

/// A shader being written. Every scene's shader follows these rules, which
/// `warp.cpp` relies on:
///
/// * views stand at `root[0] + n` in the heap, samplers at `root[1] + n`;
///   in HLSL that is `t<n>` or `u<n>`, and `s<n>`. A second table of views
///   begins at `root[3]`: `t<64 + n>`;
/// * an address in the root words w and w + 1 is `t<100 + w>` where it is
///   read, `u<40 + w>` where it is written;
/// * a vertex shader's slot 0 is the position; its input n is `I<n>`.
pub struct Code(pub Builder);

impl Code {
    pub fn f(&mut self, v: f32) -> V {
        self.0.f32(v)
    }

    pub fn i(&mut self, v: i32) -> V {
        self.0.i32(v)
    }

    // ------------------------------------------------- arithmetic ----

    pub fn add(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Add, a, b)
    }

    pub fn sub(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Sub, a, b)
    }

    pub fn mul(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Mul, a, b)
    }

    pub fn and(&mut self, a: V, mask: i32) -> V {
        let m = self.i(mask);
        self.0.bin(Bin::And, a, m)
    }

    pub fn shr(&mut self, a: V, by: i32) -> V {
        let n = self.i(by);
        self.0.bin(Bin::ShrU, a, n)
    }

    pub fn is(&mut self, a: V, n: i32) -> V {
        let n = self.i(n);
        self.0.cmp(Cmp::Eq, a, n)
    }

    /// `a * k + b` with constants.
    pub fn line(&mut self, a: V, k: f32, b: f32) -> V {
        let (k, b) = (self.f(k), self.f(b));
        let m = self.mul(a, k);
        self.add(m, b)
    }

    pub fn scaled(&mut self, a: V, k: f32) -> V {
        let k = self.f(k);
        self.mul(a, k)
    }

    pub fn to_f(&mut self, a: V) -> V {
        self.0.convert(Conv::IntToFloat, Type::F32, a)
    }

    pub fn unsigned_to_f(&mut self, a: V) -> V {
        self.0.convert(Conv::UintToFloat, Type::F32, a)
    }

    pub fn to_i(&mut self, a: V) -> V {
        self.0.convert(Conv::FloatToInt, Type::I32, a)
    }

    pub fn as_i(&mut self, a: V) -> V {
        self.0.convert(Conv::Bits, Type::I32, a)
    }

    /// The `n` lowest bits of `a` from bit `from` on, as 0 to 1.
    pub fn bits(&mut self, a: V, from: i32, n: i32) -> V {
        let s = self.shr(a, from);
        let m = self.and(s, (1 << n) - 1);
        let v = self.to_f(m);
        self.scaled(v, 1.0 / ((1 << n) - 1) as f32)
    }

    /// `cases[at]`, the last one past the end.
    pub fn pick(&mut self, at: V, cases: &[V]) -> V {
        let mut v = cases[cases.len() - 1];
        for (n, &c) in cases.iter().enumerate().rev().skip(1) {
            let on = self.is(at, n as i32);
            v = self.0.select(on, c, v);
        }
        v
    }

    // ------------------------------------------ what a shader is given ----

    pub fn word(&mut self, n: u32) -> V {
        self.0.one(Op::RootWord(n))
    }

    pub fn real(&mut self, n: u32) -> V {
        self.0.op_as(Type::F32, 1, Op::RootWord(n))[0]
    }

    pub fn reals(&mut self, n: u32) -> [V; 4] {
        core::array::from_fn(|k| self.real(n + k as u32))
    }

    pub fn sys(&mut self, v: SysValue) -> V {
        self.0.one(Op::System(v))
    }

    pub fn input4(&mut self, slot: u32, kind: Interpolate) -> [V; 4] {
        core::array::from_fn(|k| self.0.input(slot, k as u32, kind))
    }

    pub fn input2(&mut self, slot: u32, kind: Interpolate) -> [V; 2] {
        core::array::from_fn(|k| self.0.input(slot, k as u32, kind))
    }

    /// The same, whole numbers.
    pub fn input4_i(&mut self, slot: u32) -> [V; 4] {
        self.input4(slot, Interpolate::Flat).map(|v| self.as_i(v))
    }

    /// The pixel's whole coordinates, less the root words 4 and 5.
    pub fn pixel(&mut self) -> [V; 2] {
        [(SysValue::PositionX, 4), (SysValue::PositionY, 5)].map(|(s, word)| {
            let p = self.sys(s);
            let p = self.to_i(p);
            let o = self.word(word);
            self.sub(p, o)
        })
    }

    // ----------------------------------------------- what it gives ----

    pub fn position(&mut self, at: [V; 4]) {
        self.give(0, Some(Sys::Position), &at);
    }

    pub fn give(&mut self, slot: u32, system: Option<Sys>, values: &[V]) {
        for (k, &v) in values.iter().enumerate() {
            self.0.output(slot, k as u32, system, v);
        }
    }

    /// Target 0.
    pub fn color(&mut self, c: [V; 4]) {
        self.give(0, None, &c);
    }

    pub fn grey(&mut self, v: V) {
        let one = self.f(1.0);
        self.color([v, v, v, one]);
    }

    // ------------------------------------------ memory and textures ----

    pub fn view(&mut self, n: i32) -> Bound {
        Bound { table: 0, index: self.i(n), varies: false }
    }

    pub fn sampler(&mut self, n: i32) -> Bound {
        Bound { table: 1, index: self.i(n), varies: false }
    }

    /// Missing coordinates are 0.
    pub fn at(&mut self, some: &[V], whole: bool) -> [V; 4] {
        let zero = if whole { self.i(0) } else { self.f(0.0) };
        core::array::from_fn(|k| some.get(k).copied().unwrap_or(zero))
    }

    pub fn sample(&mut self, view: Bound, at: &[V], lod: Lod) -> [V; 4] {
        let (at, sampler) = (self.at(at, false), self.sampler(0));
        self.0.op(4, Op::Sample { view, sampler, at, lod, least: None, offset: [0; 3], compare: None })
    }

    pub fn fetch(&mut self, t: Type, view: Bound, at: &[V], lod: V) -> [V; 4] {
        let (at, sample) = (self.at(at, true), self.i(0));
        self.0.op_as(t, 4, Op::Fetch { view, at, lod, sample })
    }

    pub fn write(&mut self, view: Bound, at: &[V], values: [V; 4]) {
        let at = self.at(at, true);
        self.0.op(0, Op::Write { view, at, values });
    }

    pub fn load(&mut self, t: Type, from: Place, at: V) -> V {
        self.0.op_as(t, 1, Op::Load { from, at })[0]
    }

    pub fn store(&mut self, to: Place, at: V, value: V) {
        self.0.op(0, Op::Store { to, at, values: [value; 4], count: 1 });
    }

    /// A bundle of a group waits for the others.
    pub fn barrier(&mut self) {
        self.0.op(0, Op::Barrier { group: true, memory: true });
    }

    // -------------------------------------------------------- flow ----

    pub fn when(&mut self, on: V, then: Body, other: Option<Body>) {
        match other {
            Some(other) => self.0.when(on, &mut |b| within(b, then), Some(&mut |b| within(b, other))),
            None => self.0.when(on, &mut |b| within(b, then), None),
        }
    }

    pub fn repeat(&mut self, body: Body) {
        self.0.repeat(&mut |b| within(b, body));
    }

    /// Break, Continue or Return.
    pub fn end(&mut self, how: Op) {
        self.0.op(0, how);
    }
}

type Body<'a> = &'a mut dyn FnMut(&mut Code);

/// Writes a block with the words of `Code`.
fn within(b: &mut Builder, body: Body) {
    let mut c = Code(core::mem::replace(b, Builder::new(Stage::Compute)));
    body(&mut c);
    *b = c.0;
}
