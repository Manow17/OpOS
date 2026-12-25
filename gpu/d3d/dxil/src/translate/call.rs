//! Calls: the `dx.op` functions, by their number.

use super::wave::{Join, Who};
use super::*;
use crate::op::{self, *};

impl<'a> Cx<'a> {
    /// The parts of each call's result that something reads.
    pub fn used(&self) -> BTreeMap<ValueId, u32> {
        let mut used = BTreeMap::new();
        for step in self.plan.body.blocks.iter().flatten() {
            if let Inst::ExtractValue { of, path } = &step.inst
                && let Some(&part) = path.first()
            {
                *used.entry(*of).or_insert(0) |= 1u32.checked_shl(part).unwrap_or(0);
            } else {
                step.inst.uses(&mut |v| {
                    used.insert(v, !0);
                });
            }
        }
        used
    }

    /// Whether a group's threads take their places in twos: from model 6.6 on a
    /// square is two threads of one row and those below them, if there is an
    /// even number of both, while the form's is always four lanes in a row.
    /// Without anything that asks for a square nobody sees it.
    pub fn folds(&self) -> bool {
        let square = |step: &Step| match &step.inst {
            Inst::Call { args, .. } => args.first().and_then(|&a| self.number(a)).is_some_and(|n| {
                matches!(n as u32, SAMPLE | SAMPLE_BIAS | SAMPLE_CMP | SAMPLE_CMP_BIAS | CALCULATE_LOD | COARSE_X..=FINE_Y | QUAD_READ | QUAD_OP | QUAD_VOTE)
            }),
            _ => false,
        };
        let [x, y, _] = self.e.shader.group;
        let even = x > 2 && x.is_multiple_of(2) && y.is_multiple_of(2);
        self.e.shader.stage == Stage::Compute && even && self.entry.facts.model >= [6, 6] && self.plan.body.blocks.iter().flatten().any(square)
    }

    /// The scalars that a call gives. Those at the end may be missing: 0.
    pub fn call(&mut self, callee: ValueId, args: &'a [ValueId], v: Option<ValueId>) -> Result<Vec<Value>> {
        let m = self.m;
        let Some(Kind::Function(f)) = m.value(callee, None).map(|v| &v.kind) else { return broken("a call of what is no function") };
        let name = &m.functions[*f as usize].name;
        if !name.starts_with("dx.op.") {
            // Notes for a compiler's later steps.
            let note = ["llvm.lifetime.", "llvm.dbg.", "llvm.assume"].iter().any(|n| name.starts_with(n));
            return if note && v.is_none() { Ok(Vec::new()) } else { lacks("a call of a function that is not there") };
        }
        let number = args.first().and_then(|&a| self.number(a)).and_then(|n| u32::try_from(n).ok());
        let number = number.ok_or(Refused::Broken("an operation without a constant number"))?;
        if let Some(why) = op::refusal(number) {
            return lacks(why);
        }
        // What it gives, or else what it takes, says its type.
        let num = match v {
            Some(v) => {
                let of = self.leaves(self.type_id(v)?)?;
                of.first().and_then(|l| self.num(l.0))
            }
            None => None,
        };
        let one = |v: Value| Ok(vec![v]);
        let number_of = num.ok_or(Refused::Broken("an operation of the wrong type"));
        match number {
            TEMP_LOAD => {
                let var = self.temp(args, number_of?)?;
                one(self.e.get(var))
            }
            TEMP_STORE => {
                let value = self.arg(args, 2)?;
                let var = self.temp(args, self.num_of(value)?)?;
                let value = self.one(value)?;
                self.e.set(var, value);
                Ok(Vec::new())
            }
            MIN_TEMP_LOAD | MIN_TEMP_STORE => lacks("registers of minimum precision"),
            LOAD_INPUT => one(self.load_input(args, number_of?)?),
            LOAD_CONTROL_POINT => one(self.load_point(args, number_of?)?),
            LOAD_PATCH => one(self.load_patch(args, number_of?)?),
            STORE_OUTPUT | STORE_PATCH => self.store_output(args, number == STORE_PATCH).map(|()| Vec::new()),
            EVAL_SNAPPED => {
                let at = self.snapped(args)?;
                one(self.load_at(args, number_of?, at)?)
            }
            EVAL_SAMPLE => {
                let sample = self.typed(self.arg(args, 4)?, Num::Int(32))?;
                one(self.load_at(args, number_of?, At::Sample(sample))?)
            }
            EVAL_CENTROID => one(self.load_at(args, number_of?, At::Centroid)?),
            AT_VERTEX => one(self.at_vertex(args, number_of?)?),
            EMIT => self.stream(args, true, false).map(|()| Vec::new()),
            CUT => self.stream(args, false, true).map(|()| Vec::new()),
            EMIT_THEN_CUT => self.stream(args, true, true).map(|()| Vec::new()),
            FABS..=FIRST_HIGH_SIGNED | BITCAST_I16_F16..=F16_TO_F32 | DOUBLE_TO_FLOAT..=DOUBLE_TO_UINT => self.unary(number, args).and_then(one),
            FMAX..=DOT4 | DOT2_ADD_HALF..=DOT4_ADD_U8 | MAKE_DOUBLE => self.several(number, args),
            SPLIT_DOUBLE => {
                let v = self.typed(self.arg(args, 1)?, Num::Double)?;
                Ok(self.split(v).to_vec())
            }
            PACK_4X8 | UNPACK_4X8 => self.bytes(number, args, number_of?),
            CREATE_HANDLE | HANDLE_FROM_BINDING | HANDLE_FROM_HEAP | ANNOTATE_HANDLE => one(self.make_handle(args)?),
            CBUFFER_LOAD => one(self.cbuffer(args, number_of?)?[0]),
            CBUFFER_LOAD_LEGACY => self.cbuffer_row(args, number_of?),
            BUFFER_LOAD | RAW_LOAD => {
                let parts = v.and_then(|v| self.used.get(&v).copied()).unwrap_or(0);
                self.buffer_load(args, number_of?, parts)
            }
            BUFFER_STORE | RAW_STORE => self.buffer_store(args).map(|()| Vec::new()),
            TEXTURE_LOAD => self.texture_load(args, number_of?),
            TEXTURE_STORE => self.texture_store(args).map(|()| Vec::new()),
            UPDATE_COUNTER => one(self.counter(args)?),
            // Whatever is bound is mapped.
            ALL_MAPPED => one(self.e.bool(true)),
            GET_DIMENSIONS => self.dimensions(args),
            SAMPLE..=SAMPLE_CMP_ZERO | SAMPLE_CMP_LEVEL | SAMPLE_CMP_GRAD | SAMPLE_CMP_BIAS => self.sample(number, args, number_of?),
            GATHER | GATHER_CMP => self.gather(args, number_of?, number == GATHER_CMP),
            CALCULATE_LOD => one(self.level(args)?),
            TEXTURE_SAMPLE_POSITION => {
                let sample = self.typed(self.arg(args, 2)?, Num::Int(32))?;
                self.sample_position(Some(args[1]), sample)
            }
            TARGET_SAMPLE_POSITION => {
                let sample = self.typed(self.arg(args, 1)?, Num::Int(32))?;
                self.sample_position(None, sample)
            }
            TARGET_SAMPLE_COUNT => one(self.e.make(Type::I32, 1, Op::Samples { view: None })),
            ATOMIC => {
                const ALL: [AtomicOp; 9] = [AtomicOp::Add, AtomicOp::And, AtomicOp::Or, AtomicOp::Xor, AtomicOp::Min, AtomicOp::Max, AtomicOp::MinU, AtomicOp::MaxU, AtomicOp::Swap];
                let op = self.number(self.arg(args, 2)?).and_then(|n| ALL.get(n as usize).copied()).ok_or(Refused::Broken("no such atomic operation"))?;
                one(self.atomic_op(args, op, 3, self.arg(args, 6)?, None)?)
            }
            COMPARE_EXCHANGE => one(self.atomic_op(args, AtomicOp::CompareSwap, 2, self.arg(args, 6)?, Some(args[5]))?),
            BARRIER => {
                let mode = self.number(self.arg(args, 1)?).ok_or(Refused::Broken("a barrier that is not constant"))?;
                self.e.act(Op::Barrier { group: mode & 1 != 0, memory: mode & 14 != 0 });
                Ok(Vec::new())
            }
            DISCARD => {
                let on = self.typed(self.arg(args, 1)?, Num::Bool)?;
                self.e.act(Op::Discard(on));
                Ok(Vec::new())
            }
            COARSE_X..=FINE_Y => {
                let v = self.arg(args, 1)?;
                let num = self.num_of(v)?;
                if num.form() != Type::F32 {
                    return broken("an operation of the wrong type");
                }
                let value = self.one(v)?;
                let v = self.slope(matches!(number, COARSE_Y | FINE_Y), matches!(number, FINE_X | FINE_Y), value)?;
                one(self.round(num, v))
            }
            SAMPLE_INDEX => one(self.e.system(Type::I32, SysValue::SampleIndex)),
            COVERAGE => one(self.e.system(Type::I32, SysValue::Coverage)),
            GS_INSTANCE | CONTROL_POINT_ID => one(self.e.system(Type::I32, SysValue::InvocationId)),
            PRIMITIVE_ID => one(self.e.system(Type::I32, SysValue::PrimitiveId)),
            DOMAIN_LOCATION => one(self.domain(args)?),
            THREAD_ID => one(self.thread(args)?),
            GROUP_ID => one(self.group(args)?),
            LOCAL_ID => one(self.local(args)?),
            LOCAL_INDEX => one(self.local_index()),
            _ => self.wave(number, args),
        }
    }

    /// The variable of a register that the compiler had left over.
    fn temp(&mut self, args: &[ValueId], num: Num) -> Result<Var> {
        let register = self.number(self.arg(args, 1)?).ok_or(Refused::Unsupported("registers chosen while the shader runs"))?;
        let key = (register as u32, num.form() as u8);
        if let Some(&var) = self.temps.get(&key) {
            return Ok(var);
        }
        let var = self.e.var(num.form());
        self.temps.insert(key, var);
        Ok(var)
    }

    /// Operand `i`, and its type.
    fn operand(&mut self, args: &[ValueId], i: usize) -> Result<(Num, Value)> {
        let v = self.arg(args, i)?;
        Ok((self.num_of(v)?, self.one(v)?))
    }

    fn unary(&mut self, number: u32, args: &[ValueId]) -> Result<Value> {
        const WRONG: Refused = Refused::Broken("an operation of the wrong type");
        let (num, v) = self.operand(args, 1)?;
        let bits = |cx: &mut Self, op: Un| match num {
            Num::Int(bits) => Ok(cx.bits(op, bits, v)),
            _ => Err(WRONG),
        };
        match number {
            BFREV => return bits(self, Un::ReverseBits),
            COUNT_BITS => return bits(self, Un::CountBits),
            FIRST_LOW => return bits(self, Un::FirstLow),
            FIRST_HIGH => return bits(self, Un::FirstHigh),
            FIRST_HIGH_SIGNED => return bits(self, Un::FirstHighSigned),
            _ => {}
        }
        // The one type that a conversion takes.
        let takes = |t: Num| if num == t { Ok(()) } else { Err(WRONG) };
        match number {
            BITCAST_I16_F16 => {
                takes(Num::Int(16))?;
                return Ok(self.e.convert(Conv::HalfToFloat, Type::F32, v));
            }
            BITCAST_F16_I16 => {
                takes(Num::Half)?;
                return Ok(self.half_bits(v));
            }
            BITCAST_I32_F32 | BITCAST_F32_I32 | BITCAST_I64_F64 | BITCAST_F64_I64 => {
                let (from, to) = match number {
                    BITCAST_I32_F32 => (Num::Int(32), Type::F32),
                    BITCAST_F32_I32 => (Num::Float, Type::I32),
                    BITCAST_I64_F64 => (Num::Int(64), Type::F64),
                    _ => (Num::Double, Type::I64),
                };
                takes(from)?;
                return Ok(self.e.convert(Conv::Bits, to, v));
            }
            F32_TO_F16 => {
                takes(Num::Float)?;
                return Ok(self.half_bits(v));
            }
            F16_TO_F32 => {
                takes(Num::Int(32))?;
                let v = self.with(Bin::And, v, 0xffff);
                return Ok(self.e.convert(Conv::HalfToFloat, Type::F32, v));
            }
            DOUBLE_TO_FLOAT | DOUBLE_TO_INT | DOUBLE_TO_UINT => {
                takes(Num::Double)?;
                return Ok(match number {
                    DOUBLE_TO_FLOAT => self.e.convert(Conv::Narrow, Type::F32, v),
                    DOUBLE_TO_INT => self.e.convert(Conv::FloatToInt, Type::I32, v),
                    _ => self.e.convert(Conv::FloatToUint, Type::I32, v),
                });
            }
            _ if !num.float() => return Err(WRONG),
            IS_NAN..=IS_NORMAL => return Ok(self.special(number, num, v)),
            FABS => return Ok(self.e.un(Un::Abs, v)),
            SATURATE => return Ok(self.saturate(num, v)),
            _ if num == Num::Double => return lacks("a function of doubles"),
            _ => {}
        }
        let v = match number {
            COS => self.e.un(Un::Cos, v),
            SIN => self.e.un(Un::Sin, v),
            TAN => self.tangent(v),
            ACOS => self.arc(v, true),
            ASIN => self.arc(v, false),
            ATAN => self.arc_tangent(v),
            HCOS => self.cosh(v),
            HSIN => self.sinh(v),
            HTAN => self.tanh(v),
            EXP => self.e.un(Un::Exp2, v),
            FRC => self.e.un(Un::Fract, v),
            LOG => self.e.un(Un::Log2, v),
            SQRT => self.e.un(Un::Sqrt, v),
            RSQRT => self.e.un(Un::Rsqrt, v),
            ROUND_NE => self.e.un(Un::RoundEven, v),
            ROUND_NI => self.e.un(Un::Floor, v),
            ROUND_PI => self.e.un(Un::Ceil, v),
            _ => self.e.un(Un::Trunc, v),
        };
        Ok(self.round(num, v))
    }

    /// Operations with two operands or more.
    fn several(&mut self, number: u32, args: &[ValueId]) -> Result<Vec<Value>> {
        const WRONG: Refused = Refused::Broken("an operation of the wrong type");
        let (num, a) = self.operand(args, 1)?;
        let mut like = |i: usize| self.typed(self.arg(args, i)?, num);
        let b = if number == DOT2_ADD_HALF { a } else { like(2)? };
        let c = if matches!(number, FMAD..=DOT4 | DOT4_ADD_I8 | DOT4_ADD_U8) { like(3)? } else { a };
        let bits = match num {
            Num::Int(bits) => Some(bits),
            Num::Bool => return Err(WRONG),
            _ => None,
        };
        // Which take floats, and which only words.
        let (float, word) = (matches!(number, FMAX | FMIN | FMAD | FMA | DOT2..=DOT4 | DOT2_ADD_HALF), matches!(number, IMUL..=USUBB | MSAD..=BFI | DOT4_ADD_I8 | DOT4_ADD_U8 | MAKE_DOUBLE));
        if float != bits.is_none() || word && bits != Some(32) {
            return Err(WRONG);
        }
        Ok(vec![match number {
            FMAX | FMIN => {
                let v = self.extreme(num, a, b, number == FMIN, false)?;
                return Ok(vec![self.round(num, v)]);
            }
            IMAX | IMIN => self.extreme(num, a, b, number == IMIN, false)?,
            UMAX | UMIN => self.extreme(num, a, b, number == UMIN, true)?,
            IMUL | UMUL => {
                let high = self.bin(if number == IMUL { Bin::MulHigh } else { Bin::MulHighU }, a, b);
                return Ok(vec![high, self.bin(Bin::Mul, a, b)]);
            }
            UDIV => return Ok(vec![self.bin(Bin::DivU, a, b), self.bin(Bin::RemU, a, b)]),
            UADDC => {
                let sum = self.bin(Bin::Add, a, b);
                return Ok(vec![sum, self.e.cmp(Cmp::LtU, sum, a)]);
            }
            USUBB => return Ok(vec![self.bin(Bin::Sub, a, b), self.e.cmp(Cmp::LtU, a, b)]),
            FMAD => {
                let v = self.mad(a, b, c);
                self.round(num, v)
            }
            FMA => self.e.tri(Tri::Fma, a, b, c),
            IMAD | UMAD => {
                let v = self.e.tri(Tri::Mad, a, b, c);
                self.cut(v, bits.unwrap_or(32))
            }
            MSAD => self.differences(a, b, c),
            IBFE | UBFE => self.e.tri(if number == IBFE { Tri::Bits } else { Tri::BitsU }, c, b, a),
            BFI => {
                let to = self.typed(self.arg(args, 4)?, num)?;
                self.insert_bits(a, b, c, to)
            }
            DOT2..=DOT4 => {
                let n = number as usize - DOT2 as usize + 2;
                let mut sum = None;
                for k in 1..=n {
                    let (x, y) = (self.typed(self.arg(args, k)?, num)?, self.typed(self.arg(args, k + n)?, num)?);
                    let v = match sum {
                        None => self.bin(Bin::Mul, x, y),
                        Some(sum) => self.mad(x, y, sum),
                    };
                    sum = Some(self.round(num, v));
                }
                sum.unwrap_or(a)
            }
            DOT2_ADD_HALF => {
                let mut half = |i: usize| self.typed(self.arg(args, i)?, Num::Half);
                let (x, y, z, w) = (half(2)?, half(3)?, half(4)?, half(5)?);
                let (first, second) = (self.bin(Bin::Mul, x, z), self.bin(Bin::Mul, y, w));
                let sum = self.bin(Bin::Add, first, second);
                self.bin(Bin::Add, a, sum)
            }
            DOT4_ADD_I8 | DOT4_ADD_U8 => {
                let mut sum = a;
                for k in 0..4 {
                    let signed = number == DOT4_ADD_I8;
                    let (x, y) = (self.byte_of(b, k, signed), self.byte_of(c, k, signed));
                    let v = self.bin(Bin::Mul, x, y);
                    sum = self.bin(Bin::Add, sum, v);
                }
                sum
            }
            _ => self.from_words(Num::Double, &[a, b]),
        }])
    }

    fn bytes(&mut self, number: u32, args: &[ValueId], num: Num) -> Result<Vec<Value>> {
        let mode = self.number(self.arg(args, 1)?).ok_or(Refused::Broken("bytes packed by what is not constant"))?;
        if number == UNPACK_4X8 {
            let (Num::Int(bits), v) = (num, self.typed(self.arg(args, 2)?, Num::Int(32))?) else { return broken("an operation of the wrong type") };
            return Ok((0..4)
                .map(|k| {
                    let v = self.byte_of(v, k, mode == 1);
                    self.cut(v, bits)
                })
                .collect());
        }
        let mut word = self.e.int(0);
        for k in 0..4 {
            let (from, mut v) = self.operand(args, 2 + k)?;
            let Num::Int(bits @ (16 | 32)) = from else { return broken("an operation of the wrong type") };
            // 1: to 0..255, 2: to -128..127; else the lowest bits.
            if let 1 | 2 = mode {
                v = self.signed(v, bits);
                let (low, high) = if mode == 1 { (0, 255) } else { (128u32.wrapping_neg(), 127) };
                v = self.with(Bin::Max, v, low);
                v = self.with(Bin::Min, v, high);
            }
            let v = self.with(Bin::And, v, 0xff);
            let v = self.with(Bin::Shl, v, 8 * k as u32);
            word = self.bin(Bin::Or, word, v);
        }
        Ok(vec![word])
    }

    fn wave(&mut self, number: u32, args: &[ValueId]) -> Result<Vec<Value>> {
        let constant = |cx: &Self, i: usize| cx.number(cx.arg(args, i)?).ok_or(Refused::Broken("an operation chosen by what is not constant"));
        match number {
            IS_FIRST_LANE => return Ok(vec![self.is_first()]),
            LANE_INDEX => return Ok(vec![self.lane()]),
            LANE_COUNT => return Ok(vec![self.e.system(Type::I32, SysValue::LaneCount)]),
            IS_HELPER_LANE => return Ok(vec![self.helper()]),
            _ => {}
        }
        let (num, v) = self.operand(args, 1)?;
        if matches!(number, ANY_TRUE | ALL_TRUE | BALLOT | ALL_BIT_COUNT | PREFIX_BIT_COUNT | MULTI_PREFIX_COUNT | QUAD_VOTE) && num != Num::Bool {
            return broken("an operation of the wrong type");
        }
        let got = match number {
            ANY_TRUE => self.any(v),
            ALL_TRUE => self.all(v),
            ALL_EQUAL => self.all_equal(v),
            BALLOT => self.ballot(v),
            READ_LANE => {
                let lane = self.typed(self.arg(args, 2)?, Num::Int(32))?;
                self.read_lane(v, lane)
            }
            READ_FIRST => {
                let first = self.first_lane();
                self.read_lane(v, first)
            }
            WAVE_OP | PREFIX_OP | WAVE_BIT | MULTI_PREFIX_OP => {
                let multi = number == MULTI_PREFIX_OP;
                let which = constant(self, if multi { 6 } else { 2 })?;
                let unsigned = number != WAVE_BIT && constant(self, if multi { 7 } else { 3 })? == 1;
                let join = match (number, which) {
                    (WAVE_OP | PREFIX_OP | MULTI_PREFIX_OP, 0) => Join::Sum,
                    (WAVE_OP | PREFIX_OP, 1) | (MULTI_PREFIX_OP, 4) => Join::Product,
                    (WAVE_OP, 2) => Join::Min { unsigned },
                    (WAVE_OP, 3) => Join::Max { unsigned },
                    (WAVE_BIT, 0) | (MULTI_PREFIX_OP, 1) => Join::And,
                    (WAVE_BIT, 1) | (MULTI_PREFIX_OP, 2) => Join::Or,
                    (WAVE_BIT, 2) | (MULTI_PREFIX_OP, 3) => Join::Xor,
                    _ => return broken("no such operation of a wave"),
                };
                let who = match number {
                    PREFIX_OP => Who::Before,
                    // A wave has at most 32 lanes here: the first word is all.
                    MULTI_PREFIX_OP => Who::BeforeOf(self.typed(self.arg(args, 2)?, Num::Int(32))?),
                    _ => Who::All,
                };
                self.join(join, num, v, who)?
            }
            ALL_BIT_COUNT => {
                let ballot = self.ballot(v);
                self.e.un(Un::CountBits, ballot)
            }
            PREFIX_BIT_COUNT => self.count_before(v, None),
            MULTI_PREFIX_COUNT => {
                let mask = self.typed(self.arg(args, 2)?, Num::Int(32))?;
                self.count_before(v, Some(mask))
            }
            WAVE_MATCH => self.equal_lanes(v)?,
            QUAD_READ => {
                let lane = self.typed(self.arg(args, 2)?, Num::Int(32))?;
                self.quad_lane(v, lane)
            }
            QUAD_OP => match constant(self, 2)? {
                n @ 0..3 => self.quad_across(v, n as u32 + 1),
                _ => return broken("no such operation of a square"),
            },
            QUAD_VOTE => {
                let all = constant(self, 2)? == 1;
                self.quad_vote(v, all)
            }
            _ => return lacks("an operation that is not known"),
        };
        Ok(vec![got])
    }
}
