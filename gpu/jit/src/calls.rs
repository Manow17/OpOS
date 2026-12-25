//! Calls out of the code: textures, barriers and the like through [`Help`], and 64-bit
//! operations that no instruction does, which are done lane by lane as the
//! interpreter does them.
//!
//! What is called keeps only the lower halves of ten vector registers, so
//! everything that is needed later goes home first. It finds mxcsr as the
//! program's caller left it.

use crate::asm::*;
use crate::code::*;
use crate::flow::Flow;
use crate::memory::area;
use crate::plan::wide;
use core::mem::offset_of;
use opos_shader::run::{Call, Help};
use opos_shader::*;

// The area, by Lanes.
const VIEW: i32 = 0;
const SAMPLER: i32 = 1;
const AT: i32 = 2;
const LOD: i32 = 6;
const LEAST: i32 = LOD + 6;
const COMPARE: i32 = 13;
const SAMPLE: i32 = 13;
const VALUES: i32 = 6;
const EXPECTED: i32 = 8; // by a compare_swap
const OUT: i32 = 14;
const _: () = assert!(OUT + 4 == AREA_LANES);

/// An argument of a function of [`Help`].
#[derive(Clone, Copy)]
enum Arg {
    Call,
    Area(i32),
    /// Four Lanes and more are behind the code.
    Data(Mem),
    Number(u32),
    Bits, // the lanes that run, in rax
    Null,
}

type Slow = unsafe extern "C" fn(code: u32, a: *const [u64; 8], b: *const [u64; 8], out: *mut [u64; 8]);

const BINARY: [Bin; 6] = [Bin::MulHigh, Bin::MulHighU, Bin::Div, Bin::DivU, Bin::Rem, Bin::RemU];
const CONVERT: [Conv; 4] = [Conv::FloatToInt, Conv::FloatToUint, Conv::IntToFloat, Conv::UintToFloat];
const TYPES: [Type; 4] = [Type::I32, Type::F32, Type::I64, Type::F64];

/// # Safety
/// `a`, `b` and `out` are eight lanes of 64 bits.
pub unsafe extern "C" fn binary(code: u32, a: *const [u64; 8], b: *const [u64; 8], out: *mut [u64; 8]) {
    let op = BINARY.into_iter().find(|&x| x as u32 == code).expect("one of the list");
    // SAFETY: the caller's promise.
    unsafe { *out = core::array::from_fn(|i| arith::binary(op, Type::I64, (*a)[i], (*b)[i])) };
}

/// # Safety
/// As [`binary`]'s; `b` is not looked at.
pub unsafe extern "C" fn convert(code: u32, a: *const [u64; 8], _: *const [u64; 8], out: *mut [u64; 8]) {
    let op = CONVERT.into_iter().find(|&x| x as u32 == code & 0xff).expect("one of the list");
    let [from, to] = [8, 16].map(|at| TYPES.into_iter().find(|&t| t as u32 == code >> at & 0xff).expect("one of the list"));
    // SAFETY: the caller's promise.
    unsafe { *out = core::array::from_fn(|i| arith::convert(op, from, to, (*a)[i])) };
}

impl Flow<'_> {
    /// Calls a function with everything home. Registers hold nothing after it.
    fn call(&mut self, to: Rm, args: &[Arg]) {
        self.c.all_home();
        let a = &mut self.c.a;
        // Those on the stack first: they go through a register of the others.
        for (k, arg) in args.iter().enumerate().rev() {
            let r = [RCX, RDX, R8, R9].get(k).copied().unwrap_or(RCX);
            match *arg {
                Arg::Call => a.load(Q, r, CALL),
                Arg::Area(k) => a.lea(r, area(k)),
                Arg::Data(m) => a.lea(r, m),
                Arg::Number(n) => a.imm(r, n.into()),
                Arg::Bits => a.load(D, r, RAX),
                Arg::Null => a.imm(r, 0),
            }
            if k > 3 {
                a.store(Q, at(RSP, 8 * k as i32), r);
            }
        }
        a.clear_uppers();
        a.load_mxcsr(at(RSP, MXCSR_CALLER));
        a.call(to);
        a.load_mxcsr(at(RSP, MXCSR_F32));
        self.c.called();
    }

    fn help(&mut self, function: usize, args: &[Arg]) {
        self.c.a.load(Q, R10, at(CALL, offset_of!(Call, help) as i32));
        self.call(at(R10, function as i32).into(), args);
    }

    /// Where a lane finds its view or sampler in the heap.
    fn put_index(&mut self, b: &Bound, k: i32) {
        let y = self.c.y(self.c.ent(b.index));
        let t = self.c.temp();
        self.c.a.rm(VBROADCASTSS, t, at(ROOT, 4 * b.table as i32));
        self.c.a.rvm(VPADDD, t, t, y);
        self.c.a.mr(VMOVAPS_OUT, area(k), t);
        self.c.drop_temp(t);
        self.c.unpin(&[y]);
    }

    fn put_all(&mut self, values: &[Value], k: i32) {
        values.iter().zip(k..).for_each(|(&v, k)| self.put(v, k));
    }

    fn results(&mut self, i: &Inst) {
        for k in 0..i.count {
            self.result(Value(i.first.0 + u32::from(k)), OUT + i32::from(k));
        }
    }

    pub fn texture(&mut self, i: &Inst) {
        match &i.op {
            Op::Sample { view, sampler, at, lod, least, offset, compare } => self.sample(i, 0, view, sampler, at, lod, *least, 0, *offset, *compare),
            Op::Gather { view, sampler, at, channel, offset, compare } => self.sample(i, 1, view, sampler, at, &Lod::Auto, None, *channel, *offset, *compare),
            Op::LodOf { view, sampler, at, slopes } => self.sample(i, 2, view, sampler, at, &slopes.map_or(Lod::Auto, |[x, y]| Lod::Gradient(x, y)), None, 0, [0; 3], None),
            Op::Fetch { view, at, lod, sample } => {
                self.put_index(view, VIEW);
                self.put_all(at, AT);
                self.put(*lod, LOD);
                self.put(*sample, SAMPLE);
                self.lanes(RAX, false);
                self.help(offset_of!(Help, fetch), &[Arg::Call, Arg::Area(VIEW), Arg::Area(AT), Arg::Area(LOD), Arg::Area(SAMPLE), Arg::Bits, Arg::Area(OUT)]);
                self.results(i);
            }
            Op::Size { view, lod } => {
                self.put_index(view, VIEW);
                self.put(*lod, LOD);
                self.lanes(RAX, false);
                self.help(offset_of!(Help, size), &[Arg::Call, Arg::Area(VIEW), Arg::Area(LOD), Arg::Bits, Arg::Area(OUT)]);
                self.results(i);
            }
            Op::Write { view, at, values } => {
                self.put_index(view, VIEW);
                self.put_all(at, AT);
                self.put_all(values, VALUES);
                self.if_any_writes(|f| f.help(offset_of!(Help, write), &[Arg::Call, Arg::Area(VIEW), Arg::Area(AT), Arg::Area(VALUES), Arg::Bits]));
            }
            Op::AtomicTexel { op, view, at, value, compare } => {
                self.put_index(view, VIEW);
                self.put_all(at, AT);
                self.put(*value, VALUES);
                let zero = self.c.temp();
                self.c.word(zero, 0);
                // Lanes whose writes do not count get 0.
                let long = wide(self.of(*value));
                for h in 0..=i32::from(long) {
                    self.c.a.mr(VMOVAPS_OUT, area(OUT + h), zero);
                    self.c.a.mr(VMOVAPS_OUT, area(EXPECTED + h), zero);
                }
                compare.iter().for_each(|&v| self.put(v, EXPECTED));
                let op = Arg::Number(*op as u32 | u32::from(long) << 8);
                self.if_any_writes(|f| f.help(offset_of!(Help, atomic), &[Arg::Call, Arg::Area(VIEW), op, Arg::Area(AT), Arg::Area(VALUES), Arg::Area(EXPECTED), Arg::Bits, Arg::Area(OUT)]));
                self.results(i);
            }
            _ => unreachable!("step() does the others"),
        }
    }

    /// Runs `body` with the lanes whose writes count in rax, if there is one.
    fn if_any_writes(&mut self, body: impl FnOnce(&mut Self)) {
        self.lanes(RAX, true);
        // As the call leaves it: both ways meet behind it.
        self.c.flush(true);
        self.c.all_home();
        let end = self.c.a.label();
        self.c.a.test(D, RAX, RAX);
        self.c.a.jump_if(If::Zero, end);
        body(self);
        self.c.a.here(end);
    }

    #[allow(clippy::too_many_arguments)]
    fn sample(&mut self, i: &Inst, kind: u32, view: &Bound, sampler: &Bound, at: &[Value; 4], lod: &Lod, least: Option<Value>, channel: u8, offset: [i8; 3], compare: Option<Value>) {
        self.put_index(view, VIEW);
        self.put_index(sampler, SAMPLER);
        self.put_all(at, AT);
        let how = match lod {
            Lod::Auto => 0,
            Lod::Bias(v) => {
                self.put(*v, LOD);
                1
            }
            Lod::Exact(v) => {
                self.put(*v, LOD);
                2
            }
            Lod::Gradient(x, y) => {
                self.put_all(x, LOD);
                self.put_all(y, LOD + 3);
                3
            }
        };
        least.into_iter().for_each(|v| self.put(v, LEAST));
        compare.into_iter().for_each(|v| self.put(v, COMPARE));
        let [x, y, z] = offset.map(|o| i32::from(o) as u32);
        // A SampleHow.
        let how = self.c.a.data([kind | how << 8 | u32::from(least.is_some()) << 10, channel.into(), x, y, z, 0, 0, 0]);
        self.lanes(RAX, false);
        let compare = compare.map_or(Arg::Null, |_| Arg::Area(COMPARE));
        self.help(offset_of!(Help, sample), &[Arg::Call, Arg::Area(VIEW), Arg::Area(SAMPLER), Arg::Data(how), Arg::Area(AT), Arg::Area(LOD), compare, Arg::Bits, Arg::Area(OUT)]);
        self.results(i);
    }

    pub fn barrier(&mut self, group: bool, memory: bool) {
        if memory {
            // An exchange orders all that is around it, and is faster than mfence.
            self.c.a.exchange(D, area(0), RAX);
        }
        if group {
            self.help(offset_of!(Help, barrier), &[Arg::Call]);
        }
    }

    /// Interpolates an input again, somewhere else.
    pub fn input_at(&mut self, i: &Inst, slot: u32, component: u32, place: At) {
        let how = match place {
            At::Centroid => 0,
            At::Sample(n) => {
                self.put(n, AT);
                1
            }
            At::Offset(x, y) => {
                self.put_all(&[x, y], AT);
                2
            }
            At::Vertex(n) => {
                let y = self.filled(n.into());
                self.c.a.mr(VMOVAPS_OUT, area(AT), y);
                3
            }
        };
        self.lanes(RAX, false);
        self.help(offset_of!(Help, at), &[Arg::Call, Arg::Number(slot), Arg::Number(component), Arg::Number(how), Arg::Area(AT), Arg::Area(AT + 1), Arg::Bits, Arg::Area(OUT)]);
        self.results(i);
    }

    pub fn samples(&mut self, i: &Inst, view: Option<&Bound>) {
        let which = view.map_or(Arg::Null, |view| {
            self.put_index(view, VIEW);
            Arg::Area(VIEW)
        });
        self.lanes(RAX, false);
        self.help(offset_of!(Help, samples), &[Arg::Call, which, Arg::Bits, Arg::Area(OUT)]);
        self.results(i);
    }

    pub fn emit(&mut self, stream: u8, cut: bool) {
        self.if_any_writes(|f| f.help(offset_of!(Help, emit), &[Arg::Call, Arg::Number(stream.into()), Arg::Number(cut.into()), Arg::Bits]));
    }

    /// `d = f(code, args)`, a lane at a time.
    pub fn slowly(&mut self, f: Slow, code: u32, args: &[Value], d: Value) {
        const RESULT: i32 = 4;
        for (k, &v) in args.iter().enumerate() {
            let (e, k) = (self.c.ent(v), 2 * k as i32);
            if wide(self.of(v)) {
                self.put(v, k);
            } else {
                let y = self.c.y(e);
                let t = self.c.temp();
                self.c.a.mri(VEXTRACTF128, t, y, 1);
                self.c.a.rm(VPMOVZXDQ, t, t);
                self.c.a.mr(VMOVAPS_OUT, area(k + 1), t);
                self.c.a.rm(VPMOVZXDQ, t, y);
                self.c.a.mr(VMOVAPS_OUT, area(k), t);
            }
        }
        self.c.a.imm(R10, f as usize as u64);
        self.call(R10.into(), &[Arg::Number(code), Arg::Area(0), Arg::Area(2), Arg::Area(RESULT)]);
        if wide(self.of(d)) {
            self.result(d, RESULT);
        } else {
            let y = self.c.fresh(self.c.ent(d));
            self.c.a.rm(VMOVAPS, y, area(RESULT));
            self.pack(y, y, area(RESULT + 1));
        }
    }
}
