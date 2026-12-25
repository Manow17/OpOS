//! Writing vectors with the [`Builder`], with Direct3D 9's arithmetic.

use opos_gputypes::shader::*;
use opos_shader::Builder;

pub type Four = [Value; 4];

pub trait Code {
    /// Zero times anything is zero.
    fn mul(&mut self, a: Value, b: Value) -> Value;
    fn add(&mut self, a: Value, b: Value) -> Value;
    fn sub(&mut self, a: Value, b: Value) -> Value;
    fn mad(&mut self, a: Value, b: Value, c: Value) -> Value;
    /// a where t is 1, b where it is 0.
    fn mix(&mut self, t: Value, a: Value, b: Value) -> Value;
    fn dot(&mut self, a: &[Value], b: &[Value]) -> Value;
    fn saturate(&mut self, a: Value) -> Value;
    /// a held to 0 and above.
    fn positive(&mut self, a: Value) -> Value;
    fn times(&mut self, a: Value, by: f32) -> Value;
    fn plus(&mut self, a: Value, b: f32) -> Value;
    /// 1 - a
    fn rest(&mut self, a: Value) -> Value;
    fn zero(&mut self) -> Value;
    /// a to the power of b, both not negative; 0 to the power of 0 is 1.
    fn power(&mut self, a: Value, b: Value) -> Value;
    /// Of length 1; of length 0 it stays.
    fn unit(&mut self, a: [Value; 3]) -> [Value; 3];
}

impl Code for Builder {
    fn mul(&mut self, a: Value, b: Value) -> Value {
        self.bin(Bin::MulLegacy, a, b)
    }

    fn add(&mut self, a: Value, b: Value) -> Value {
        self.bin(Bin::Add, a, b)
    }

    fn sub(&mut self, a: Value, b: Value) -> Value {
        self.bin(Bin::Sub, a, b)
    }

    fn mad(&mut self, a: Value, b: Value, c: Value) -> Value {
        let p = self.mul(a, b);
        self.add(p, c)
    }

    fn mix(&mut self, t: Value, a: Value, b: Value) -> Value {
        let apart = self.sub(a, b);
        self.mad(t, apart, b)
    }

    fn dot(&mut self, a: &[Value], b: &[Value]) -> Value {
        let mut sum = None;
        for (&a, &b) in a.iter().zip(b) {
            let p = self.mul(a, b);
            sum = Some(sum.map_or(p, |s| self.add(s, p)));
        }
        sum.unwrap_or_else(|| self.zero())
    }

    fn saturate(&mut self, a: Value) -> Value {
        self.un(Un::Saturate, a)
    }

    fn positive(&mut self, a: Value) -> Value {
        let zero = self.zero();
        self.bin(Bin::Max, a, zero)
    }

    fn times(&mut self, a: Value, by: f32) -> Value {
        let by = self.f32(by);
        self.bin(Bin::Mul, a, by)
    }

    fn plus(&mut self, a: Value, b: f32) -> Value {
        let b = self.f32(b);
        self.add(a, b)
    }

    fn rest(&mut self, a: Value) -> Value {
        let one = self.f32(1.0);
        self.sub(one, a)
    }

    fn zero(&mut self) -> Value {
        self.f32(0.0)
    }

    fn power(&mut self, a: Value, b: Value) -> Value {
        let log = self.un(Un::Log2, a);
        let up = self.mul(log, b);
        self.un(Un::Exp2, up)
    }

    fn unit(&mut self, a: [Value; 3]) -> [Value; 3] {
        let square = self.dot(&a, &a);
        let by = self.un(Un::Rsqrt, square);
        a.map(|v| self.mul(v, by))
    }
}
