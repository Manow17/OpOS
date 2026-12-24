//! One thread: its registers, the lanes that run, and its instructions one after another.

use super::arith::{self, Given};
use super::legal::{self, function, is_accumulator, is_flow, test};
use super::num::{self, Value, is_float, size};
use super::region::{self, REGISTER, Span};
use super::waits::Waits;
use Value::{Float, Int};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_xe_isa::{Desc, File, Instr, Num, Opcode, Operand};

pub type Registers = [[u8; REGISTER]; region::REGISTERS];

/// Who a thread's messages go to: the instruction, its descriptors, the registers, the lanes that run.
pub type Send<'a> = dyn FnMut(&Instr, [u32; 2], &mut Registers, u32) -> Result<(), Error> + 'a;

/// Bytes of one instruction; the short form is not taken.
pub const INSTRUCTION: u32 = 16;

const LANES: usize = 32;
/// A thread that runs longer never ends.
const LIMIT: u32 = 1 << 20;

/// Why a thread stands still.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    End,
    Barrier,
}

/// What an accumulator's channel holds: numbers of 32 bits and less lie each in its own way.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Kept {
    kind: Kind,
    value: Value,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Word,
    Whole,
    Half,
    Single,
}

fn kind(num: Num) -> Result<Kind, Error> {
    Ok(match num {
        Num::Uw | Num::W => Kind::Word,
        Num::Ud | Num::D => Kind::Whole,
        Num::Hf => Kind::Half,
        Num::F => Kind::Single,
        _ => return Err(Error::Unsupported),
    })
}

/// How many channels the accumulators have for these: whole numbers acc0's alone, floats both's.
fn channels(kind: Kind) -> usize {
    match kind {
        Kind::Whole => 8,
        Kind::Word | Kind::Single => 16,
        Kind::Half => CHANNELS,
    }
}

const CHANNELS: usize = 32;

pub struct Thread {
    pub at: u32, // bytes from the start of the code
    started: u32,
    place: [u32; LANES], // where each lane goes on
    broke: u32,          // lanes on their way out of a loop
    called: u32,
    flags: [u16; 4],
    address: [u8; REGISTER],
    kept: [Option<Kept>; CHANNELS],
    waits: Waits,
    pub left: u32, // instructions it may still run
}

impl Thread {
    pub fn new(start: u32, lanes: u32) -> Thread {
        Thread { at: start, started: lanes, place: [start; LANES], broke: 0, called: 0, flags: [0; 4], address: [0; REGISTER], kept: [None; CHANNELS], waits: Waits::new(), left: LIMIT }
    }

    /// Runs until the thread ends or waits at a barrier.
    pub fn run(&mut self, code: &dyn Fn(u32) -> Result<Instr, Error>, registers: &mut Registers, send: &mut Send) -> Result<Stop, Error> {
        loop {
            self.left = self.left.checked_sub(1).ok_or(Error::Invalid("a thread that does not end"))?;
            if self.at % INSTRUCTION != 0 {
                return Err(Error::Invalid("a jump into an instruction"));
            }
            let i = code(self.at)?;
            if let Some(stop) = self.step(&i, registers, send)? {
                return Ok(stop);
            }
        }
    }

    fn step(&mut self, i: &Instr, grf: &mut Registers, send: &mut Send) -> Result<Option<Stop>, Error> {
        let (lanes, first) = (i.lanes as usize, i.first_lane as usize);
        if !lanes.is_power_of_two() || first % 4 != 0 || first + lanes > LANES {
            return Err(Error::Invalid("lanes no instruction has"));
        }
        self.waits.wait(&i.depend)?;
        if is_flow(i.op) {
            self.flow(i, grf)?;
            return Ok(None);
        }
        let mut stop = None;
        match i.op {
            Opcode::Illegal => return Err(Error::Invalid("the illegal instruction")),
            Opcode::Nop => {}
            Opcode::Sync => stop = self.sync(i)?,
            Opcode::Send | Opcode::Sendc => stop = self.send(i, grf, send)?,
            Opcode::Movi => self.indexed(i, grf)?,
            _ => self.compute(i, grf)?,
        }
        let here = self.here();
        self.broke &= !here;
        self.go(here, self.at + INSTRUCTION);
        if stop != Some(Stop::End) {
            self.at += INSTRUCTION;
        }
        Ok(stop)
    }

    // Lanes.

    /// The lanes whose next instruction this is.
    fn here(&self) -> u32 {
        (0..LANES).filter(|n| self.started >> n & 1 == 1 && self.place[*n] == self.at).fold(0, |m, n| m | 1 << n)
    }

    fn go(&mut self, lanes: u32, to: u32) {
        (0..LANES).filter(|n| lanes >> n & 1 == 1).for_each(|n| self.place[n] = to);
    }

    /// Of an instruction's channels: which a predicate lets through.
    fn predicate(&self, i: &Instr) -> Result<u32, Error> {
        let (lanes, first) = (i.lanes as usize, i.first_lane as usize);
        let Some((flag, inverted, how)) = i.predicate else { return Ok(ones(lanes)) };
        if flag > 3 {
            return Err(Error::Invalid("a flag register there is not"));
        }
        let shift = usize::from(flag & 1) * 16 + first;
        if shift + lanes > LANES {
            return Err(Error::Invalid("more lanes than the flag has bits"));
        }
        let whole = |r: usize| u32::from(self.flags[2 * r]) | u32::from(self.flags[2 * r + 1]) << 16;
        let bits = whole(usize::from(flag / 2));
        let group = |n: usize, of: usize, all: bool| {
            let bits = bits >> (n / of * of) & ones(of);
            if all { bits == ones(of) } else { bits != 0 }
        };
        let one = |n: usize| match how {
            0 | 1 => Ok(bits >> n & 1 == 1),
            2 => Ok((whole(0) | whole(1)) >> n & 1 == 1),
            3 => Ok((whole(0) & whole(1)) >> n & 1 == 1),
            4..=13 => Ok(group(n, 2 << ((how - 4) / 2), how % 2 == 1)),
            _ => Err(Error::Invalid("no such predicate")),
        };
        (0..lanes).try_fold(0, |m, n| Ok(m | u32::from(one(shift + n)? != inverted) << n))
    }

    /// The channels an instruction writes, not yet its predicate's part.
    fn enabled(&self, i: &Instr) -> u32 {
        if i.no_mask { ones(i.lanes.into()) } else { self.here() >> i.first_lane & ones(i.lanes.into()) }
    }

    // Operands.

    /// The bits of a register's element; not of an accumulator's.
    fn bits(&self, grf: &Registers, file: File, at: usize, size: usize) -> Result<u64, Error> {
        let flags = self.flags.map(u16::to_le_bytes);
        let ip = self.at.to_le_bytes();
        let bytes: &[u8] = match file {
            File::Grf => grf.as_flattened(),
            File::Address => &self.address,
            File::Flag => flags.as_flattened(),
            File::Ip => &ip,
            _ => return Err(Error::Invalid("a source of a file that has none")),
        };
        let at = if file == File::Flag { flag_byte(at) } else { at };
        let from = bytes.get(at..at + size).ok_or(Error::Invalid("a register there is not"))?;
        Ok(from.iter().rev().fold(0, |all, b| all << 8 | u64::from(*b)))
    }

    fn set_bits(&mut self, grf: &mut Registers, file: File, at: usize, size: usize, bits: u64) -> Result<(), Error> {
        let new = &bits.to_le_bytes()[..size];
        let place = match file {
            File::Null => return Ok(()),
            File::Grf => grf.as_flattened_mut().get_mut(at..at + size),
            File::Address => self.address.get_mut(at..at + size),
            File::Flag if flag_byte(at) + size <= 8 && size >= 2 => {
                for (k, half) in new.chunks(2).enumerate() {
                    self.flags[flag_byte(at) / 2 + k] = u16::from_le_bytes([half[0], half[1]]);
                }
                return Ok(());
            }
            _ => None,
        };
        place.ok_or(Error::Invalid("a destination there is not"))?.copy_from_slice(new);
        Ok(())
    }

    fn channel(&self, num: Num, channel: usize) -> Result<Value, Error> {
        let kind = kind(num)?;
        match self.kept.get(channel).copied().flatten() {
            Some(k) if channel < channels(kind) && k.kind == kind => Ok(k.value),
            _ => Err(Error::Invalid("an accumulator read otherwise than it was written")),
        }
    }

    fn keep(&mut self, num: Num, channel: usize, value: Value) -> Result<(), Error> {
        let kind = kind(num)?;
        if channel >= channels(kind) {
            return Err(Error::Invalid("an accumulator's channel there is not"));
        }
        self.kept[channel] = Some(Kept { kind, value });
        Ok(())
    }

    /// The accumulator an instruction reads or writes without naming it.
    fn implied(num: Num, i: &Instr, lane: usize) -> usize {
        let all = i.first_lane as usize + lane;
        all % kind(num).map_or(CHANNELS, channels)
    }

    /// One lane of a source, its modifiers applied. `logic`: "negated" means inverted.
    fn source(&self, grf: &Registers, s: &Operand, span: Option<&Span>, lane: usize, logic: bool, flush: bool) -> Result<(u64, Value), Error> {
        let (num, bits, negate, abs) = match (*s, span) {
            (Operand::Imm { num, bits }, _) => (num, bits & num::ones(size(num)), false, false),
            (Operand::Reg { file: File::Accumulator, num, negate, abs, .. }, Some(span)) => {
                let value = match self.channel(num, span.at(lane) / span.size)? {
                    Float(x) => Float(if flush { num::flush(num, x) } else { x }).signed(abs, negate),
                    Int(_) if logic && (negate || abs) => return Err(Error::Invalid("a modifier on an accumulator")),
                    whole => whole.signed(abs, negate),
                };
                return Ok((num::store(num, value, false), value));
            }
            (Operand::Reg { file, num, negate, abs, .. }, Some(span)) => (num, self.bits(grf, file, span.at(lane), span.size)?, negate, abs),
            _ => return Err(Error::Invalid("a source without a region")),
        };
        if is_float(num) {
            let sign = 1 << (8 * size(num) - 1);
            let bits = (if abs { bits & !sign } else { bits }) ^ if negate { sign } else { 0 };
            let Float(x) = num::load(num, bits) else { return Err(Error::Unsupported) };
            return Ok((bits, Float(if flush { num::flush(num, x) } else { x })));
        }
        let Int(v) = num::load(num, bits) else { return Err(Error::Unsupported) };
        let v = match (logic, abs, negate) {
            (true, true, _) => return Err(Error::Invalid("the size of a pattern of bits")),
            (true, _, true) => Int(!v),
            _ => Int(v).signed(abs, negate),
        };
        Ok((num::store(num, v, false), v))
    }

    // Instructions that compute.

    fn compute(&mut self, i: &Instr, grf: &mut Registers) -> Result<(), Error> {
        use Opcode::*;
        legal::check(i)?;
        let lanes = i.lanes as usize;
        let src: Vec<Operand> = i.src.iter().flatten().copied().collect();
        let nums: Vec<Num> = src.iter().map(num_of).collect();
        let work = region::work(i)?;
        let to = num_of(&i.dst);
        let raw = nums.iter().all(|n| *n == to) && matches!(i.op, Mov) && !i.saturate;
        let plain = raw && !matches!(src[0], Operand::Reg { negate, abs, .. } if negate || abs);
        let spans: Vec<Option<Span>> = src
            .iter()
            .map(|s| match s {
                Operand::Reg { .. } => region::source(s, lanes).map(Some),
                Operand::Imm { .. } => Ok(None),
            })
            .collect::<Result<_, _>>()?;
        let dst_file = file_of(&i.dst)?;
        if dst_file == File::Ip {
            return Err(Error::Unsupported); // a jump that no lane would know of
        }
        let dst = region::destination(&i.dst, lanes, size(work), plain || to == Num::Hf && is_float(work))?;
        self.shapes(i, &nums, work, &spans, &dst)?;

        // Every byte of every lane, whether the lane runs or not: another time it does.
        let mut read = Vec::new();
        for (s, span) in src.iter().zip(&spans) {
            if let (Operand::Reg { file: File::Grf, .. }, Some(span)) = (s, span) {
                for n in 0..if span.is_scalar() { 1 } else { lanes } {
                    let part = (span.at(n), span.at(n) + span.size);
                    self.waits.reads(part.0, part.1)?;
                    read.push(part);
                }
            }
        }
        let math = i.op == Math;
        let mut wrote: Vec<(usize, usize)> = Vec::new();
        if dst_file == File::Grf {
            for n in 0..lanes {
                let at = dst.at(n);
                wrote.push((at, at + dst.size));
                if math && i.function == function::DIVIDE {
                    wrote.push((at + REGISTER, at + REGISTER + dst.size));
                }
            }
            if wrote.iter().any(|w| w.1 > region::REGISTERS * REGISTER) {
                return Err(Error::Invalid("a register behind the last"));
            }
            wrote.iter().try_for_each(|w| self.waits.writes(w.0, w.1, !math))?;
        }

        let chosen = self.predicate(i)?;
        let run = if i.op == Sel { self.enabled(i) } else { self.enabled(i) & chosen };
        let logic = matches!(i.op, And | Or | Xor | Not);
        // Moves keep denormals, and so does a choice by a predicate; the rest takes them as zeros.
        let keeps = i.op == Mov || i.op == Sel && i.condition.is_none();
        let mut results: Vec<(usize, u64, Value, Option<i128>, bool)> = Vec::new();
        for n in (0..lanes).filter(|n| run >> n & 1 == 1) {
            let mut v = [Int(0); 3];
            let mut bits = [0; 3];
            for (k, s) in src.iter().enumerate() {
                let flush = !keeps && !(math && num_of(s) == Num::Hf);
                (bits[k], v[k]) = self.source(grf, s, spans[k].as_ref(), n, logic, flush)?;
            }
            let how = i.condition.map(|c| c.0);
            let (given, passes) = match i.op {
                Mov if raw && !is_accumulator(&src[0]) && dst_file != File::Accumulator => (Given { value: v[0], second: None }, Some(bits[0])),
                Not => (Given { value: v[0].inverted(), second: None }, None),
                Cmp | Cmpn => {
                    let how = how.unwrap_or(0);
                    let yes = if i.op == Cmp { arith::compare(how, v[0], v[1])? } else { arith::compare_numbers(how, v[0], v[1])? };
                    results.push((n, if yes { num::ones(size(to)) } else { 0 }, Int(yes.into()), None, yes));
                    continue;
                }
                Sel | Csel => {
                    let first = match (i.op, how) {
                        (Csel, Some(how)) => arith::compare(how, v[2], v[2].zero())?,
                        (_, Some(how)) => arith::chooses(how, v[0], v[1])?,
                        _ => chosen >> n & 1 == 1,
                    };
                    let k = usize::from(!first);
                    let whole = nums[k] == to && keeps && !i.saturate && !is_accumulator(&src[k]);
                    (Given { value: v[k], second: None }, whole.then_some(bits[k]))
                }
                _ => {
                    let kept = match i.op {
                        Mac => match self.channel(work, Self::implied(work, i, n))? {
                            Float(x) => Float(num::flush(work, x)),
                            whole => whole,
                        },
                        Mach => self.channel(to, Self::implied(to, i, n))?,
                        _ => Int(0),
                    };
                    (arith::compute(i.op, i.function, &nums, &v, kept)?, None)
                }
            };
            if let Some(bits) = passes {
                results.push((n, bits, given.value, None, false));
                continue;
            }
            let value = match given.value {
                Float(x) => {
                    // First as the type it was computed in has it, then as the destination's.
                    let x = num::round(work, if keeps { x } else { num::flush(work, x) });
                    let x = if i.saturate && is_float(to) { if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) } } else { x };
                    Float(if keeps || math || !is_float(to) { x } else { num::flush(to, x) })
                }
                whole if i.saturate && is_float(to) => Float(num::as_float(whole).clamp(0.0, 1.0)),
                whole => whole,
            };
            let overflow = match value {
                Int(v) => !is_float(to) && !num::holds(to, v),
                Float(x) => x.is_infinite(),
            };
            results.push((n, num::store(to, value, i.saturate), if i.saturate { num::load(to, num::store(to, value, true)) } else { value }, given.second, overflow));
        }

        let tested = !matches!(i.op, Sel | Csel);
        for (n, bits, value, second, mark) in results {
            if let Some((how, flag)) = i.condition.filter(|_| tested) {
                let yes = match (i.op, how) {
                    (Cmp | Cmpn, _) => mark,
                    (_, test::OVERFLOW) => mark,
                    (_, test::UNORDERED) => matches!(value, Float(x) if x.is_nan()),
                    _ => {
                        let seen = if dst_file == File::Accumulator { value } else { num::load(to, bits) };
                        arith::compare(how, seen, seen.zero())?
                    }
                };
                self.flag(i, flag, n, yes)?;
            }
            match dst_file {
                File::Accumulator => self.keep(to, dst.at(n) / dst.size, value)?,
                _ => self.set_bits(grf, dst_file, dst.at(n), dst.size, bits)?,
            }
            match (i.op, second) {
                (Math, Some(remainder)) => self.set_bits(grf, File::Grf, dst.at(n) + REGISTER, dst.size, num::store(to, Int(remainder), false))?,
                // These write the accumulator beside their destination: the manual demands AccWrEn on them.
                (_, Some(kept)) => self.keep(to, Self::implied(to, i, n), Int(kept))?,
                _ => {}
            }
        }
        if math {
            self.waits.begin(&i.depend, &read, &wrote);
        } else {
            self.waits.ordered(wrote.into_iter());
        }
        Ok(())
    }

    /// `movi`: each lane has an address register of its own, which counts bytes; all of them name one register.
    fn indexed(&mut self, i: &Instr, grf: &mut Registers) -> Result<(), Error> {
        let (Some(Operand::Reg { file: File::Address, sub, num, .. }), Operand::Reg { file: File::Grf, num: to, .. }) = (i.src[0], i.dst) else {
            return Err(Error::Invalid("movi reads by address registers, into registers"));
        };
        let (lanes, size) = (i.lanes as usize, size(num));
        if num != to || size > 4 || lanes > 8 {
            return Err(Error::Unsupported);
        }
        let dst = region::destination(&i.dst, lanes, size, true)?;
        let (from, end) = dst.bounds(lanes);
        if from % 16 != 0 || (end - 1) / REGISTER != from / REGISTER || end - from != lanes * size {
            return Err(Error::Invalid("movi writes one register, packed, from its start or its middle"));
        }
        self.waits.writes(from, end, true)?;
        let shared = self.bits(grf, File::Address, sub as usize * 2, 2)? as usize / REGISTER;
        let run = self.enabled(i) & self.predicate(i)?;
        let mut results = Vec::new();
        for n in (0..lanes).filter(|n| run >> n & 1 == 1) {
            let at = self.bits(grf, File::Address, (sub as usize + n) * 2, 2)? as usize;
            if at % size != 0 || at / REGISTER != shared || shared >= region::REGISTERS {
                return Err(Error::Invalid("an address outside the one register movi reads"));
            }
            self.waits.reads(at, at + size)?;
            results.push((n, self.bits(grf, File::Grf, at, size)?));
        }
        results.into_iter().try_for_each(|(n, bits)| self.set_bits(grf, File::Grf, dst.at(n), size, bits))?;
        self.waits.ordered((0..lanes).map(|n| (dst.at(n), dst.at(n) + size)));
        Ok(())
    }

    /// What the manual asks of the operands' places together.
    fn shapes(&self, i: &Instr, nums: &[Num], work: Num, spans: &[Option<Span>], dst: &Span) -> Result<(), Error> {
        let lanes = i.lanes as usize;
        let to = num_of(&i.dst);
        let whole = |n: &Num| !is_float(*n);
        let mixed = is_float(work) && is_float(to) && nums.iter().chain([&to]).any(|n| *n == Num::Hf) && nums.iter().chain([&to]).any(|n| *n == Num::F);
        let stride = if lanes == 1 { 4 } else { dst.at(1) - dst.at(0) };
        let in_registers = file_of(&i.dst)? == File::Grf;
        if in_registers && (to == Num::Hf && nums.iter().any(whole) || whole(&to) && nums.contains(&Num::Hf)) && (stride % 4 != 0 || dst.base % 4 != 0) {
            return Err(Error::Invalid("half floats and whole numbers change into each other 32 bits apart"));
        }
        if mixed && to == Num::Hf && stride == 2 && lanes > 8 {
            return Err(Error::Invalid("16 lanes of floats into packed halves"));
        }
        if spans.len() == 3 && in_registers && (dst.base % 8 != 0 || lanes > 1 && stride > 2 * dst.size) {
            return Err(Error::Invalid("a place the result of three sources cannot have"));
        }
        if i.op == Opcode::Math {
            for (span, num) in spans.iter().zip(nums).filter_map(|(s, n)| Some((s.as_ref()?, n))).filter(|(s, _)| !s.is_scalar()) {
                let step = if lanes == 1 { stride } else { span.at(1) - span.at(0) };
                let halves = |n: Num| n == Num::Hf;
                if lanes > 1 && step != stride || halves(*num) == halves(to) && span.base % REGISTER != dst.base % REGISTER {
                    return Err(Error::Invalid("math reads each lane where it writes it"));
                }
            }
        }
        // An instruction of two registers runs as two halves: the second must not read what the first wrote.
        let (from, end) = dst.bounds(lanes);
        if in_registers && end - 1 - from >= REGISTER {
            let written = from / REGISTER;
            for (span, s) in spans.iter().zip(i.src.iter().flatten()).filter_map(|(s, o)| Some((s.as_ref()?, o))) {
                if file_of(s)? == File::Grf && (lanes / 2..lanes).any(|n| span.at(n) / REGISTER == written) {
                    return Err(Error::Invalid("a second half that reads what the first one wrote"));
                }
            }
        }
        Ok(())
    }

    fn flag(&mut self, i: &Instr, flag: u8, lane: usize, yes: bool) -> Result<(), Error> {
        let bit = usize::from(flag & 1) * 16 + i.first_lane as usize + lane;
        if flag > 3 || bit >= LANES {
            return Err(Error::Invalid("a flag's bit there is not"));
        }
        let half = &mut self.flags[usize::from(flag & 2) + bit / 16];
        *half = *half & !(1 << (bit % 16)) | u16::from(yes) << (bit % 16);
        Ok(())
    }

    // The rest.

    fn sync(&mut self, i: &Instr) -> Result<Option<Stop>, Error> {
        let tokens = match i.src[0] {
            Some(Operand::Imm { bits, .. }) => bits as u16,
            _ => u16::MAX,
        };
        match i.function {
            0 => {}
            2 => self.waits.finish(tokens, false),
            3 => self.waits.finish(tokens, true),
            14 => return Ok(Some(Stop::Barrier)),
            15 => return Err(Error::Unsupported), // nobody would notify it
            _ => return Err(Error::Invalid("no such wait")),
        }
        Ok(None)
    }

    fn send(&mut self, i: &Instr, grf: &mut Registers, send: &mut Send) -> Result<Option<Stop>, Error> {
        let ensure = |ok: bool, why: &'static str| if ok { Ok(()) } else { Err(Error::Invalid(why)) };
        let m = i.message.ok_or(Error::Invalid("a message without a word on it"))?;
        let word = |d: Desc| match d {
            Desc::Imm(bits) => Ok(bits),
            Desc::Address(sub) => self.bits(grf, File::Address, sub as usize * 4, 4).map(|b| b as u32),
        };
        let words = [word(m.descriptor)?, word(m.extended)?];
        ensure(matches!(m.descriptor, Desc::Imm(_) | Desc::Address(0)), "a descriptor is an immediate or in a0.0")?;
        let length = [(words[0] >> 25 & 15) as u8, (words[1] >> 6 & 31) as u8];
        // An instruction whose descriptor lies in a0 does not know its length.
        let told = |d: Desc, k: usize| length[k] == m.length[k] || matches!(d, Desc::Address(_)) && m.length[k] == 0;
        ensure(told(m.descriptor, 0) && told(m.extended, 1), "a descriptor that tells another length than the instruction")?;
        ensure(length[0] >= 1 && length[0] + length[1] <= 15, "a message of no length or too long")?;
        let answer = (words[0] >> 20 & 31) as usize;
        ensure(answer <= 16, "an answer too long")?;

        let block = |o: Option<Operand>, length: usize| match o {
            Some(Operand::Reg { file: File::Grf, reg, sub: 0, .. }) if reg as usize + length <= region::REGISTERS => Ok((reg as usize * REGISTER, (reg as usize + length) * REGISTER)),
            Some(Operand::Reg { file: File::Null, .. }) | None if length == 0 => Ok((0, 0)),
            _ => Err(Error::Invalid("a message from where there is none")),
        };
        let reads = [block(i.src[0], length[0].into())?, block(i.src[1], length[1].into())?];
        let apart = |a: (usize, usize), b: (usize, usize)| a.1 <= b.0 || b.1 <= a.0;
        ensure(reads[1].1 == 0 || apart(reads[0], reads[1]), "a message's two halves overlap")?;
        let writes = match i.dst {
            Operand::Reg { file: File::Null, .. } => {
                ensure(answer == 0, "an answer that goes nowhere")?;
                (0, 0)
            }
            to => block(Some(to), answer)?,
        };
        if m.end {
            ensure(answer == 0, "an answer to a thread that ends")?;
            ensure(reads.iter().all(|r| r.1 == 0 || r.0 >= 112 * REGISTER), "a last message lies in r112 to r127")?;
            ensure(matches!(m.descriptor, Desc::Imm(_)), "a last message has its descriptor in the instruction")?;
        }
        for r in reads {
            self.waits.reads(r.0, r.1)?;
        }
        self.waits.writes(writes.0, writes.1, false)?;

        let run = (self.enabled(i) & self.predicate(i)?) << i.first_lane;
        send(i, words, grf, run)?;
        self.waits.begin(&i.depend, &reads, &[writes]);
        if !m.end {
            return Ok(None);
        }
        // Whoever still waits elsewhere would never go on.
        let lost = (0..LANES).any(|n| self.started >> n & 1 == 1 && self.place[n] != self.at);
        ensure(!lost, "a thread that ends without all its lanes")?;
        Ok(Some(Stop::End))
    }

    // Flow. Each lane has a place where it goes on; the thread jumps when nobody goes on here.

    fn flow(&mut self, i: &Instr, grf: &mut Registers) -> Result<(), Error> {
        use Opcode::*;
        let next = self.at + INSTRUCTION;
        let to = |by: i32| self.at.checked_add_signed(by).ok_or(Error::Invalid("a jump out of the code"));
        let given = match i.src[0] {
            Some(s @ Operand::Reg { .. }) if matches!(i.op, Jmpi | Brd | Brc | Ret) => {
                let span = region::source(&s, 1)?;
                let words = if matches!(i.op, Brc | Ret) { 2 } else { 1 };
                let mut read = [0; 2];
                for (k, word) in read.iter_mut().enumerate().take(words) {
                    let at = span.base + 4 * k;
                    if file_of(&s)? == File::Grf {
                        self.waits.reads(at, at + 4)?;
                    }
                    *word = self.bits(grf, file_of(&s)?, at, 4)? as i32;
                }
                Some(read)
            }
            _ => None,
        };
        let jump = if i.op == Ret { [0; 2] } else { given.unwrap_or(i.jump) };
        let (near, far) = (to(jump[0])?, to(jump[1])?);
        let here = self.here();
        let run = (self.enabled(i) & self.predicate(i)?) << i.first_lane & if i.op == Jmpi { !0 } else { here };
        let rest = here & !run;
        let broke = here & self.broke;
        self.broke &= !here;
        self.at = match i.op {
            Jmpi => {
                if i.lanes != 1 || !i.no_mask {
                    return Err(Error::Invalid("a jump of all lanes at once is NoMask, of one lane"));
                }
                let to = if run != 0 { near } else { next };
                self.go(here, to);
                to
            }
            If => {
                self.go(run, next);
                self.go(rest, near);
                if run != 0 { next } else { near }
            }
            Else => {
                if i.predicate.is_some() {
                    return Err(Error::Invalid("an else with a predicate"));
                }
                // The lanes whose turn it is wait at their own place already.
                self.go(here, far);
                if self.place.iter().enumerate().any(|(n, p)| self.started >> n & 1 == 1 && *p == next) { next } else { near }
            }
            Endif => {
                self.go(here, next);
                if here != 0 { next } else { near }
            }
            Break | Cont | Halt => {
                self.go(run, far);
                self.go(rest, next);
                if i.op == Break {
                    self.broke |= run;
                }
                if rest != 0 { next } else { near }
            }
            While => {
                // A lane that broke waits here, and its loop is over.
                let again = run & !broke;
                self.go(again, near);
                self.go(here & !again, next);
                if again != 0 { near } else { next }
            }
            Brd => {
                self.go(run, near);
                self.go(rest, next);
                if run != 0 { near } else { next }
            }
            Brc => {
                self.go(run, far);
                self.go(rest, next);
                if rest != 0 { next } else { near }
            }
            Call => {
                self.go(run, near);
                self.go(rest, next);
                if run != 0 {
                    self.called = run;
                    let dst = region::destination(&i.dst, 2, 4, false)?;
                    self.waits.writes(dst.base, dst.base + 8, true)?;
                    self.set_bits(grf, file_of(&i.dst)?, dst.base, 4, next.into())?;
                    self.set_bits(grf, file_of(&i.dst)?, dst.base + 4, 4, run.into())?;
                    self.waits.ordered([(dst.base, dst.base + 8)].into_iter());
                }
                if run != 0 { near } else { next }
            }
            Ret => {
                let [back, before] = given.ok_or(Error::Invalid("a return to nowhere"))?;
                self.go(run, back as u32);
                self.go(rest, next);
                self.called &= !run;
                if self.called == 0 {
                    self.called = before as u32;
                    back as u32
                } else {
                    next
                }
            }
            _ => return Err(Error::Unsupported),
        };
        Ok(())
    }
}

/// The lowest `n` bits.
fn ones(n: usize) -> u32 {
    if n >= LANES { !0 } else { (1 << n) - 1 }
}

/// f0 and f1 lie one after the other: f0.2 is f1.0.
fn flag_byte(at: usize) -> usize {
    at / REGISTER * 4 + at % REGISTER
}

fn num_of(operand: &Operand) -> Num {
    match *operand {
        Operand::Reg { num, .. } | Operand::Imm { num, .. } => num,
    }
}

fn file_of(operand: &Operand) -> Result<File, Error> {
    match *operand {
        Operand::Reg { file, .. } => Ok(file),
        Operand::Imm { .. } => Err(Error::Invalid("an immediate where a register belongs")),
    }
}
