//! What the lanes of a wave do together, made of the form's `Ballot` and
//! `ReadLane`. A pixel shader's helper lanes do not take part.
//!
//! A loop over the lanes keeps all of them in step: the form knows a lane's
//! value only while that lane runs too.

use super::*;

/// How lanes' values are joined.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Join {
    Sum,
    Product,
    Min { unsigned: bool },
    Max { unsigned: bool },
    And,
    Or,
    Xor,
}

/// Which lanes.
#[derive(Clone, Copy)]
pub enum Who {
    All,
    /// Those before this one.
    Before,
    /// Those before this one that the mask names.
    BeforeOf(Value),
}

impl<'a> Cx<'a> {
    fn alive(&mut self) -> Value {
        // Asked anew each time: a lane that was discarded is a helper.
        if self.e.shader.stage == Stage::Pixel { self.e.make(Type::Bool, 1, Op::System(SysValue::LaneAlive)) } else { self.e.bool(true) }
    }

    pub fn helper(&mut self) -> Value {
        let alive = self.alive();
        self.e.un(Un::Not, alive)
    }

    /// A bit for each lane where it holds.
    pub fn ballot(&mut self, on: Value) -> Value {
        let alive = self.alive();
        let on = if self.e.known(alive).is_some() { on } else { self.bin(Bin::And, on, alive) };
        self.e.make(Type::I32, 1, Op::Ballot(on))
    }

    pub fn lanes(&mut self) -> Value {
        let on = self.e.bool(true);
        self.ballot(on)
    }

    pub fn lane(&mut self) -> Value {
        self.e.system(Type::I32, SysValue::LaneIndex)
    }

    /// Bits of the lanes before this one.
    pub fn before(&mut self) -> Value {
        let (one, lane) = (self.e.int(1), self.lane());
        let bit = self.bin(Bin::Shl, one, lane);
        self.sum(bit, !0)
    }

    pub fn first_lane(&mut self) -> Value {
        let lanes = self.lanes();
        self.e.un(Un::FirstLow, lanes)
    }

    pub fn is_first(&mut self) -> Value {
        let (first, lane) = (self.first_lane(), self.lane());
        self.e.cmp(Cmp::Eq, first, lane)
    }

    pub fn read_lane(&mut self, value: Value, lane: Value) -> Value {
        let t = self.e.type_of(value);
        self.e.make(t, 1, Op::ReadLane { value, lane })
    }

    pub fn any(&mut self, on: Value) -> Value {
        let ballot = self.ballot(on);
        self.is(Cmp::Ne, ballot, 0)
    }

    pub fn all(&mut self, on: Value) -> Value {
        let off = self.e.un(Un::Not, on);
        let any = self.any(off);
        self.e.un(Un::Not, any)
    }

    pub fn all_equal(&mut self, value: Value) -> Value {
        let first = self.first_lane();
        let first = self.read_lane(value, first);
        let same = self.e.cmp(Cmp::Eq, value, first);
        self.all(same)
    }

    pub fn count_before(&mut self, on: Value, of: Option<Value>) -> Value {
        let (ballot, before) = (self.ballot(on), self.before());
        let mut mask = self.bin(Bin::And, ballot, before);
        if let Some(of) = of {
            mask = self.bin(Bin::And, mask, of);
        }
        self.e.un(Un::CountBits, mask)
    }

    /// Does something for each lane that takes part: all lanes do it together.
    fn for_lanes(&mut self, each: impl FnOnce(&mut Self, Value) -> Result<()>) -> Result<()> {
        let left = self.e.var(Type::I32);
        let lanes = self.lanes();
        self.e.set(left, lanes);
        self.e.open();
        let now = self.e.get(left);
        let done = self.is(Cmp::Eq, now, 0);
        self.e.open();
        self.e.act(Op::Break);
        self.e.when(done);
        let lane = self.e.un(Un::FirstLow, now);
        each(self, lane)?;
        let less = self.sum(now, !0);
        let rest = self.bin(Bin::And, now, less);
        self.e.set(left, rest);
        self.e.repeat();
        Ok(())
    }

    /// What nothing joined gives.
    fn nothing(&mut self, join: Join, num: Num) -> Value {
        let ones = match num {
            Num::Bool => 1,
            Num::Int(64) => u64::MAX,
            Num::Int(bits) => (1 << bits) - 1,
            _ => 0,
        };
        let one = match num {
            Num::Double => 1f64.to_bits(),
            Num::Half | Num::Float => 1f32.to_bits().into(),
            _ => 1,
        };
        let infinity = if num == Num::Double { f64::INFINITY.to_bits() } else { f32::INFINITY.to_bits().into() };
        let sign = if num == Num::Double { 1 << 63 } else { 1 << 31 };
        let bits = match join {
            Join::Sum | Join::Or | Join::Xor | Join::Max { unsigned: true } => 0,
            Join::Product => one,
            Join::Min { .. } if num.float() => infinity,
            Join::Max { .. } if num.float() => infinity | sign,
            Join::And | Join::Min { unsigned: true } => ones,
            Join::Min { unsigned: false } => ones >> 1,
            Join::Max { unsigned: false } => (ones >> 1) + 1,
        };
        self.e.constant(num.form(), bits)
    }

    pub fn join_two(&mut self, join: Join, num: Num, a: Value, b: Value) -> Result<Value> {
        let number = match join {
            Join::Sum => Binary::Add,
            Join::Product => Binary::Mul,
            Join::And => Binary::And,
            Join::Or => Binary::Or,
            Join::Xor => Binary::Xor,
            Join::Min { unsigned } | Join::Max { unsigned } => {
                let least = matches!(join, Join::Min { .. });
                return self.extreme(num, a, b, least, unsigned);
            }
        };
        self.binary(number, num, a, b)
    }

    /// The smaller or the larger.
    pub fn extreme(&mut self, num: Num, a: Value, b: Value, least: bool, unsigned: bool) -> Result<Value> {
        let op = if least { Bin::Min } else { Bin::Max };
        Ok(match num {
            Num::Bool => return broken("the operation does not take this type"),
            Num::Int(_) if unsigned => self.bin(if least { Bin::MinU } else { Bin::MaxU }, a, b),
            Num::Int(bits) if bits < 32 => {
                let (a, b) = (self.signed(a, bits), self.signed(b, bits));
                let v = self.bin(op, a, b);
                self.cut(v, bits)
            }
            _ => self.bin(op, a, b),
        })
    }

    pub fn join(&mut self, join: Join, num: Num, value: Value, who: Who) -> Result<Value> {
        if num.float() && matches!(join, Join::And | Join::Or | Join::Xor) {
            return broken("the operation does not take this type");
        }
        let all = self.e.var(num.form());
        let nothing = self.nothing(join, num);
        self.e.set(all, nothing);
        let mask = match who {
            Who::All => None,
            Who::Before => Some(self.before()),
            Who::BeforeOf(mask) => {
                let before = self.before();
                Some(self.bin(Bin::And, mask, before))
            }
        };
        self.for_lanes(|cx, lane| {
            let (new, old) = (cx.read_lane(value, lane), cx.e.get(all));
            let mut both = cx.join_two(join, num, old, new)?;
            if let Some(mask) = mask {
                let bit = cx.bin(Bin::ShrU, mask, lane);
                let bit = cx.with(Bin::And, bit, 1);
                let is = cx.is(Cmp::Ne, bit, 0);
                both = cx.e.select(is, both, old);
            }
            cx.e.set(all, both);
            Ok(())
        })?;
        Ok(self.e.get(all))
    }

    /// Bits of the lanes with the same value.
    pub fn equal_lanes(&mut self, value: Value) -> Result<Value> {
        // By their bits, so that a NaN is equal to itself.
        let value = match self.e.type_of(value) {
            Type::F32 => self.e.convert(Conv::Bits, Type::I32, value),
            Type::F64 => self.e.convert(Conv::Bits, Type::I64, value),
            _ => value,
        };
        let same = self.e.var(Type::I32);
        let zero = self.e.int(0);
        self.e.set(same, zero);
        self.for_lanes(|cx, lane| {
            let other = cx.read_lane(value, lane);
            let is = cx.e.cmp(Cmp::Eq, value, other);
            let bit = cx.bit(is);
            let bit = cx.bin(Bin::Shl, bit, lane);
            let old = cx.e.get(same);
            let new = cx.bin(Bin::Or, old, bit);
            cx.e.set(same, new);
            Ok(())
        })?;
        Ok(self.e.get(same))
    }

    /// The lane of this one's square that `change` leads to.
    pub fn quad_across(&mut self, value: Value, change: u32) -> Value {
        let lane = self.lane();
        let lane = self.with(Bin::Xor, lane, change);
        self.read_lane(value, lane)
    }

    pub fn quad_lane(&mut self, value: Value, which: Value) -> Value {
        let (lane, which) = (self.lane(), self.with(Bin::And, which, 3));
        let first = self.with(Bin::And, lane, !3);
        let lane = self.bin(Bin::Or, first, which);
        self.read_lane(value, lane)
    }

    /// How a float changes from pixel to pixel, or from thread to thread of a
    /// compute shader's square.
    pub fn slope(&mut self, y: bool, fine: bool, value: Value) -> Result<Value> {
        match self.e.shader.stage {
            Stage::Pixel => return Ok(self.e.make(Type::F32, 1, Op::Slope { y, fine, value })),
            Stage::Compute => {}
            _ => return lacks("slopes in a shader without squares"),
        }
        let (lane, bit) = (self.lane(), if y { 2 } else { 1 });
        let first = self.with(Bin::And, lane, !if fine { bit } else { 3 });
        let next = self.with(Bin::Or, first, bit);
        let (a, b) = (self.read_lane(value, first), self.read_lane(value, next));
        Ok(self.bin(Bin::Sub, b, a))
    }

    /// Whether it holds in any lane of the square, or in all.
    pub fn quad_vote(&mut self, on: Value, all: bool) -> Value {
        let on = if all { self.e.un(Un::Not, on) } else { on };
        let ballot = self.e.make(Type::I32, 1, Op::Ballot(on));
        let lane = self.lane();
        let first = self.with(Bin::And, lane, !3);
        let bits = self.bin(Bin::ShrU, ballot, first);
        let bits = self.with(Bin::And, bits, 15);
        self.is(if all { Cmp::Eq } else { Cmp::Ne }, bits, 0)
    }
}
