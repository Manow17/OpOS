//! Writing shaders as expressions: [`E`] is a value of a shader being
//! written, and `+`, `-` and `*` on it write instructions.

use core::cell::RefCell;
use core::ops::{Add, Mul, Neg, Sub};
use opos_gputypes::Error;
use opos_shader::{Bin, Bound, Builder, Cmp, Conv, Op, Place, Shader, Stage, Sys, SysValue, Type, Un, Value};

pub struct Pen(RefCell<Builder>);

/// A number (f32 or i32) or a condition of the shader `pen` writes.
#[derive(Clone, Copy)]
pub struct E<'p> {
    pen: &'p Pen,
    value: Value,
}

impl Pen {
    pub fn new(stage: Stage) -> Pen {
        Pen(RefCell::new(Builder::new(stage)))
    }

    pub fn finish(self) -> Result<Shader, Error> {
        self.0.into_inner().finish()
    }

    fn of(&self, write: impl FnOnce(&mut Builder) -> Value) -> E<'_> {
        let value = write(&mut self.0.borrow_mut());
        E { pen: self, value }
    }

    pub fn f(&self, v: f32) -> E<'_> {
        self.of(|b| b.f32(v))
    }

    pub fn i(&self, v: i32) -> E<'_> {
        self.of(|b| b.i32(v))
    }

    /// A root word as a whole number.
    pub fn root(&self, word: u32) -> E<'_> {
        self.of(|b| b.one(Op::RootWord(word)))
    }

    /// A root word as an f32.
    pub fn root_f(&self, word: u32) -> E<'_> {
        self.root(word).convert(Conv::Bits, Type::F32)
    }

    pub fn vertex(&self) -> E<'_> {
        self.of(|b| b.one(Op::System(SysValue::VertexId)))
    }

    /// The pixel being drawn, in whole numbers.
    pub fn pixel(&self) -> [E<'_>; 2] {
        [SysValue::PositionX, SysValue::PositionY].map(|s| self.of(|b| b.one(Op::System(s))).int())
    }

    /// Number `at` of the f32s at the address in root words `word` and the
    /// next.
    pub fn table<'p>(&'p self, word: u32, at: E<'p>) -> E<'p> {
        self.whole(word, at).convert(Conv::Bits, Type::F32)
    }

    /// Number `at` of the whole numbers there.
    pub fn whole<'p>(&'p self, word: u32, at: E<'p>) -> E<'p> {
        let at = at.shl(2);
        self.of(|b| b.op_as(Type::I32, 1, Op::Load { from: Place::Root(word), at: at.value })[0])
    }

    /// Texel (x, y) of the picture whose view's number is in root word
    /// `word`: red, green, blue and alpha.
    pub fn texel<'p>(&'p self, word: u32, x: E<'p>, y: E<'p>) -> [E<'p>; 4] {
        let zero = self.i(0).value;
        let view = Bound { table: word, index: zero, varies: false };
        let rgba = self.0.borrow_mut().op(4, Op::Fetch { view, at: [x.value, y.value, zero, zero], lod: zero, sample: zero });
        rgba.map(|value| E { pen: self, value })
    }

    /// The vertex's position, in clip coordinates.
    pub fn position(&self, xyzw: [E<'_>; 4]) {
        self.output(xyzw, Some(Sys::Position));
    }

    /// The pixel's colour.
    pub fn color(&self, rgba: [E<'_>; 4]) {
        self.output(rgba, None);
    }

    fn output(&self, four: [E<'_>; 4], system: Option<Sys>) {
        let mut b = self.0.borrow_mut();
        (0..).zip(four).for_each(|(i, e)| b.output(0, i, system, e.value));
    }
}

impl<'p> E<'p> {
    fn un(self, op: Un) -> E<'p> {
        self.pen.of(|b| b.un(op, self.value))
    }

    fn bin(self, op: Bin, o: E<'p>) -> E<'p> {
        self.pen.of(|b| b.bin(op, self.value, o.value))
    }

    fn cmp(self, op: Cmp, o: E<'p>) -> E<'p> {
        self.pen.of(|b| b.cmp(op, self.value, o.value))
    }

    fn convert(self, how: Conv, to: Type) -> E<'p> {
        self.pen.of(|b| b.convert(how, to, self.value))
    }

    pub fn floor(self) -> E<'p> {
        self.un(Un::Floor)
    }

    /// The nearest whole number, still an f32.
    pub fn round(self) -> E<'p> {
        self.un(Un::RoundEven)
    }

    pub fn int(self) -> E<'p> {
        self.convert(Conv::FloatToInt, Type::I32)
    }

    pub fn float(self) -> E<'p> {
        self.convert(Conv::IntToFloat, Type::F32)
    }

    pub fn min(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::Min, o)
    }

    pub fn max(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::Max, o)
    }

    pub fn clamp(self, low: E<'p>, high: E<'p>) -> E<'p> {
        self.max(low).min(high)
    }

    pub fn shl(self, bits: i32) -> E<'p> {
        self.bin(Bin::Shl, self.pen.i(bits))
    }

    /// Shifted down, rounding towards minus infinity.
    pub fn shr(self, bits: i32) -> E<'p> {
        self.bin(Bin::Shr, self.pen.i(bits))
    }

    pub fn and(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::And, o)
    }

    /// The quotient and the rest of whole numbers without a sign.
    pub fn div_rem(self, by: E<'p>) -> [E<'p>; 2] {
        [self.bin(Bin::DivU, by), self.bin(Bin::RemU, by)]
    }

    pub fn lt(self, o: E<'p>) -> E<'p> {
        self.cmp(Cmp::Lt, o)
    }

    pub fn le(self, o: E<'p>) -> E<'p> {
        self.cmp(Cmp::Le, o)
    }

    pub fn eq(self, o: E<'p>) -> E<'p> {
        self.cmp(Cmp::Eq, o)
    }

    /// Where this condition holds `a`, elsewhere `b`.
    pub fn select(self, a: E<'p>, b: E<'p>) -> E<'p> {
        self.pen.of(|w| w.select(self.value, a.value, b.value))
    }
}

impl<'p> Add for E<'p> {
    type Output = E<'p>;
    fn add(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::Add, o)
    }
}

impl<'p> Sub for E<'p> {
    type Output = E<'p>;
    fn sub(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::Sub, o)
    }
}

impl<'p> Mul for E<'p> {
    type Output = E<'p>;
    fn mul(self, o: E<'p>) -> E<'p> {
        self.bin(Bin::Mul, o)
    }
}

impl<'p> Neg for E<'p> {
    type Output = E<'p>;
    fn neg(self) -> E<'p> {
        self.un(Un::Neg)
    }
}
