//! Fewer words for writing the programs' shaders.

use alloc::sync::Arc;
use opos_gpu::Error;
use opos_shader::*;

pub type V = Value;

pub struct Write(pub Builder);

/// Writes a shader.
pub fn shader(stage: Stage, body: impl FnOnce(&mut Write)) -> Result<Arc<Shader>, Error> {
    let mut w = Write(Builder::new(stage));
    body(&mut w);
    w.0.finish().map(Arc::new)
}

impl Write {
    pub fn f(&mut self, v: f32) -> V {
        self.0.f32(v)
    }

    pub fn i(&mut self, v: i32) -> V {
        self.0.i32(v)
    }

    pub fn add(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Add, a, b)
    }

    pub fn sub(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Sub, a, b)
    }

    pub fn mul(&mut self, a: V, b: V) -> V {
        self.0.bin(Bin::Mul, a, b)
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

    /// Not below 0.
    pub fn positive(&mut self, a: V) -> V {
        let zero = self.f(0.0);
        self.0.bin(Bin::Max, a, zero)
    }

    pub fn dot(&mut self, a: &[V], b: &[V]) -> V {
        let first = self.mul(a[0], b[0]);
        a.iter().zip(b).skip(1).fold(first, |sum, (&a, &b)| {
            let m = self.mul(a, b);
            self.add(sum, m)
        })
    }

    pub fn unit(&mut self, a: [V; 3]) -> [V; 3] {
        let d = self.dot(&a, &a);
        let k = self.0.un(Un::Rsqrt, d);
        a.map(|v| self.mul(v, k))
    }

    /// The root words from `first` on, as floats.
    pub fn root<const N: usize>(&mut self, first: u32) -> [V; N] {
        core::array::from_fn(|k| self.0.op_as(Type::F32, 1, Op::RootWord(first + k as u32))[0])
    }

    /// `rows` of four root words each, times a point.
    pub fn moved<const N: usize>(&mut self, rows: u32, [x, y, z]: [V; 3]) -> [V; N] {
        let one = self.f(1.0);
        core::array::from_fn(|r| {
            let row: [V; 4] = self.root(rows + 4 * r as u32);
            self.dot(&[x, y, z, one], &row)
        })
    }

    pub fn system(&mut self, v: SysValue) -> V {
        self.0.one(Op::System(v))
    }

    pub fn real(&mut self, v: V) -> V {
        self.0.convert(Conv::IntToFloat, Type::F32, v)
    }

    pub fn input<const N: usize>(&mut self, slot: u32, kind: Interpolate) -> [V; N] {
        core::array::from_fn(|k| self.0.input(slot, k as u32, kind))
    }

    pub fn give(&mut self, slot: u32, system: Option<Sys>, values: &[V]) {
        for (k, &v) in values.iter().enumerate() {
            self.0.output(slot, k as u32, system, v);
        }
    }

    /// The view or sampler `n` of the table whose place is in root word `table`.
    pub fn bound(&mut self, table: u32, n: i32) -> Bound {
        Bound { table, index: self.i(n), varies: false }
    }
}
