//! A thread as the hardware starts it and as it answers its messages, laid
//! over a [`Call`]: compiled shaders run where the interpreter runs.
//!
//! Lanes of eight are the call's own; of sixteen its two quads are the middle
//! ones, so that both halves have work.

use super::eu::{Registers, Send};
use opos_gputypes::Error;
use opos_shader::run::{Call, Lanes, Program, SampleHow, SoftView};
use opos_shader::{AtomicOp, Interpolate, Shader, Stage, Sys, SysValue};
use opos_xe_compiler::*;
use opos_xe_isa::{Instr, Num, Operand};
use std::sync::Mutex;

/// What carries out a thread's instructions, for these lanes.
pub type Runs = fn(&[Instr], u32, &mut Registers, Send);

/// Where the threads' memory begins; the low bits of the header's word are
/// something else.
const MEMORY: u32 = 0x54_0000;
const JUNK: u32 = 0x2a5;
/// Where the bound heaps begin among all views and samplers.
const VIEWS_AT: u32 = 0x1_2340;
const SAMPLERS_AT: u32 = 0x5_6780;
/// What a thread takes for the address in root word `n`: always the same, and
/// adding to it soon carries into the upper half.
const fn told_address(n: usize) -> u64 {
    (0x207 + n as u64) << 32 | 0xffff_ff80
}
const PACKED: [u32; 4] = [0x1234, 0x5678, 0x9abc, 0xdef0]; // what stands for a texel's samples

pub struct Compiled {
    shader: Shader,
    key: Key,
    lanes: u8,
    pub program: opos_xe_compiler::Program,
    run: Runs,
    /// The root words of the addresses there are, and the bytes behind each.
    pub reach: Vec<(usize, u64)>,
}

/// Compiles, and has `run` carry it out.
pub fn compile(s: &Shader, key: Key, lanes: u8, run: Runs) -> Result<Compiled, Error> {
    let program = program(s, &key, lanes)?;
    if let Err(w) = check::check(&program.code) {
        panic!("{}: {}", w.at, w.what);
    }
    for i in &program.code {
        opos_xe_isa::encode(i).unwrap_or_else(|e| panic!("{e:?}: {i:?}"));
    }
    Ok(Compiled { shader: s.clone(), key, lanes, program, run, reach: Vec::new() })
}

/// Piece 24's simulator, which takes the bytes.
pub fn simulator(code: &[Instr], lanes: u32, regs: &mut Registers, send: Send) {
    let mut bytes: Vec<u8> = code.iter().flat_map(|i| opos_xe_isa::encode(i).expect("it has bytes")).collect();
    bytes.resize(bytes.len() + 512, 0);
    opos_xe_eu::execute(&bytes, 0, lanes, regs, send).unwrap_or_else(|e| panic!("{e:?}"));
}

/// Makes a call's numbers such as a real thread can have: inputs that lie in a
/// plane, one front, one primitive, one group.
pub fn tame(s: &Shader, inputs: &mut [Lanes], system: &mut [Lanes]) {
    for v in [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ, SysValue::FrontFace, SysValue::PrimitiveId] {
        system[v as usize] = [system[v as usize][0]; 8];
    }
    for v in [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ] {
        system[v as usize].iter_mut().for_each(|x| *x &= 0xffff);
    }
    system[SysValue::SampleIndex as usize] = [0; 8];
    if s.stage != Stage::Pixel {
        return;
    }
    let small = |x: u32| (x >> 8 & 0xff) as f32 / 16.0 - 8.0;
    for (k, v) in inputs.iter_mut().enumerate() {
        *v = match s.inputs[k / 4] {
            io if matches!(io.system, Some(Sys::Layer)) => [if k % 4 == 0 { v[0] & 0x7ff } else { 0 }; 8],
            io if matches!(io.system, Some(Sys::ViewportIndex)) => [if k % 4 == 0 { v[0] & 15 } else { 0 }; 8],
            io if io.kind == Interpolate::Flat => [v[0]; 8],
            _ => core::array::from_fn(|n| {
                let [x, y] = corner(system, n).map(|x| x as f32);
                (small(v[0]) + x * small(v[1]) + y * small(v[2])).to_bits()
            }),
        };
    }
}

/// The whole coordinates of a lane's pixel.
fn corner(system: &[Lanes], lane: usize) -> [u32; 2] {
    [SysValue::PositionX, SysValue::PositionY].map(|v| f32::from_bits(system[v as usize][lane]) as u32)
}

unsafe fn copy<T: Copy>(from: *const T, count: usize) -> Vec<T> {
    // SAFETY: the caller's.
    (0..count).map(|i| unsafe { from.add(i).read_unaligned() }).collect()
}

fn put(regs: &mut Registers, reg: usize, word: usize, x: u32) {
    regs[reg + word / 8][word % 8 * 4..][..4].copy_from_slice(&x.to_le_bytes());
}

fn word(regs: &Registers, reg: usize, word: usize) -> u32 {
    u32::from_le_bytes(regs[reg + word / 8][word % 8 * 4..][..4].try_into().unwrap())
}

impl Program for Compiled {
    unsafe fn run(&self, call: &mut Call) {
        let s = &self.shader;
        // SAFETY: a call has what the shader declares.
        let inputs = unsafe { copy(call.inputs, 4 * s.inputs.len()) };
        let system = unsafe { copy(call.system, SysValue::LaneAlive as usize + 1) };
        let root = unsafe { copy(call.root, opos_gputypes::ROOT_WORDS) };
        let from = if self.lanes == 8 { 0 } else { 4 };
        let mut regs: Registers = core::array::from_fn(|r| core::array::from_fn(|b| (r * 7 + b * 13) as u8 | 0x80));
        self.payload(&mut regs, call, from, &inputs, &system, &root);
        let outputs = unsafe { core::slice::from_raw_parts_mut(call.outputs, 4 * s.outputs.len()) };
        let memory = self.program.kernel.scratch.next_multiple_of(1024) as usize;
        let state = Mutex::new(State { own: vec![0; memory], vertex: vec![vec![0; 512]; 8], ended: 0, targets: 0, counters: Vec::new() });
        let live = call.live << from;
        let call = &mut *call;
        (self.run)(&self.program.code, live, &mut regs, &mut |i, d, regs, lanes| {
            let mut state = state.lock().unwrap();
            let mut m = Message { c: self, call, state: &mut state, from, i, descriptor: d[0], extended: d[1], regs, lanes, outputs };
            // SAFETY: the same.
            unsafe { m.answer() };
        });
        let state = state.into_inner().unwrap();
        if s.stage == Stage::Vertex {
            self.vertices(&state.vertex, outputs);
        }
        if s.stage == Stage::Pixel {
            let messages = if self.key.dual { self.lanes / 8 } else { self.key.targets.max(1) };
            assert_eq!(state.targets, messages.into(), "messages to targets");
            call.killed = call.live & !call.helpers & !state.ended;
        }
    }
}

impl Compiled {
    fn payload(&self, regs: &mut Registers, call: &Call, from: usize, inputs: &[Lanes], system: &[Lanes], root: &[u32]) {
        let (s, k) = (&self.shader, &self.program.kernel);
        let each = usize::from(self.lanes / 8);
        let of = |v: SysValue| &system[v as usize];
        put(regs, 0, 5, MEMORY | JUNK);
        let mut next = 1;
        let lanes = |regs: &mut Registers, reg: usize, v: &Lanes| (0..8).for_each(|n| put(regs, reg, from + n, v[n]));
        match s.stage {
            Stage::Vertex => {
                (0..8).for_each(|n| put(regs, 1, n, 0x100 + n as u32));
                next = 2;
            }
            Stage::Pixel => {
                next = 2;
                put(regs, 1, 0, 0);
                let of_io = |sys| s.inputs.iter().position(|io| io.system == Some(sys)).map_or(0, |i| inputs[4 * i][0]);
                let back = u32::from(of(SysValue::FrontFace)[0] == 0) << 15;
                put(regs, 1, 1, of_io(Sys::ViewportIndex) << 27 | of_io(Sys::Layer) << 16 | back | 0x155);
                let counted = (call.live & !call.helpers) << from;
                put(regs, 1, 7, counted << 16 | 0x5a5a);
                for quad in 0..2 {
                    let [x, y] = corner(system, 4 * quad);
                    put(regs, 1, 2 + from / 4 + quad, y << 16 | x);
                }
                for _ in 0..k.barycentrics.count_ones() {
                    for n in 0..8 {
                        let at = from + n;
                        for (which, x) in corner(system, n).into_iter().enumerate() {
                            put(regs, next + at / 8 * 2 + which, at % 8, (x as f32).to_bits());
                        }
                    }
                    next += 2 * each;
                }
                for (bit, v) in [(USES_DEPTH_IN, SysValue::PositionZ), (USES_W_IN, SysValue::PositionW), (USES_COVERAGE_IN, SysValue::Coverage)] {
                    if k.uses & bit != 0 {
                        lanes(regs, next, of(v));
                        next += each;
                    }
                }
            }
            _ => {
                for (at, v) in [(1, SysValue::GroupX), (6, SysValue::GroupY), (7, SysValue::GroupZ)] {
                    put(regs, 0, at, of(v)[0]);
                }
            }
        }
        assert_eq!(next, usize::from(self.program.payload));
        let of_root = |n| match n {
            ROOT_VIEWS => VIEWS_AT,
            ROOT_SAMPLERS => SAMPLERS_AT,
            n => self.reach.iter().find_map(|&(word, _)| match (n as usize).checked_sub(word) {
                Some(half @ (0 | 1)) => Some((told_address(word) >> (32 * half)) as u32),
                _ => None,
            }).unwrap_or(root[n as usize]),
        };
        k.root.iter().enumerate().for_each(|(i, &n)| put(regs, next, i, of_root(n)));
        next += k.root.len().div_ceil(8);
        for &slot in &k.inputs {
            let v = &inputs[4 * slot as usize..][..4];
            if s.stage == Stage::Vertex {
                (0..4).for_each(|c| lanes(regs, next + c, &v[c]));
                next += 4;
                continue;
            }
            for (c, v) in v.iter().enumerate() {
                let [a, b, c2] = [v[0], v[1], v[2]];
                let grows = |x: u32| if s.inputs[slot as usize].kind == Interpolate::Flat { 0 } else { (f32::from_bits(x) - f32::from_bits(a)).to_bits() };
                // The first quad's corner need not be at 0.
                let [x, y] = corner(system, 0).map(|x| x as f32);
                let (d1, d2) = (grows(b), grows(c2));
                let start = if d1 | d2 == 0 { a } else { (f32::from_bits(a) - x * f32::from_bits(d1) - y * f32::from_bits(d2)).to_bits() };
                for (n, x) in [d1, d2, 0x7fc0_dead, start].into_iter().enumerate() {
                    put(regs, next + c / 2, c % 2 * 4 + n, x);
                }
            }
            next += 2;
        }
        if s.stage == Stage::Vertex && k.uses & (USES_VERTEX_ID | USES_INSTANCE_ID) != 0 {
            lanes(regs, next, of(SysValue::VertexId));
            lanes(regs, next + 1, of(SysValue::InstanceId));
        }
        if k.uses & USES_PRIMITIVE_ID != 0 {
            put(regs, next, 3, of(SysValue::PrimitiveId)[0]);
        }
        if k.local_ids {
            for (c, v) in [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ].into_iter().enumerate() {
                for n in 0..8 {
                    regs[next + c][2 * (from + n)..][..2].copy_from_slice(&(of(v)[n] as u16).to_le_bytes());
                }
            }
        }
    }

    /// From the vertices' memory to the shader's outputs.
    fn vertices(&self, vertex: &[Vec<u32>], outputs: &mut [Lanes]) {
        let s = &self.shader;
        let mut distances = 8;
        let list = |what: Sys| s.outputs.iter().enumerate().filter(move |(_, io)| io.system == Some(what)).map(|(i, _)| i);
        let mut place: Vec<(usize, usize, usize)> = Vec::new(); // slot, component, word
        for (what, at) in [(Sys::Layer, 1), (Sys::ViewportIndex, 2), (Sys::PointSize, 3)] {
            place.extend(list(what).map(|slot| (slot, 0, at)));
        }
        place.extend(list(Sys::Position).flat_map(|slot| (0..4).map(move |c| (slot, c, 4 + c))));
        for slot in list(Sys::ClipDistance).chain(list(Sys::CullDistance)).collect::<Vec<_>>() {
            for c in (0..4).filter(|c| s.outputs[slot].mask >> c & 1 != 0) {
                place.push((slot, c, distances));
                distances += 1;
            }
        }
        let start = if distances > 8 { 16 } else { 8 };
        for (i, &slot) in self.program.kernel.outputs.iter().enumerate() {
            place.extend((0..4).map(|c| (slot as usize, c, start + 4 * i + c)));
        }
        for (slot, c, at) in place {
            outputs[4 * slot + c] = core::array::from_fn(|n| vertex[n][at]);
        }
    }
}

struct State {
    own: Vec<u32>,
    vertex: Vec<Vec<u32>>,
    ended: u32, // the call's lanes whose colours came
    targets: u32,
    counters: Vec<u64>, // addresses that states told
}

struct Message<'a> {
    c: &'a Compiled,
    call: &'a mut Call,
    state: &'a mut State,
    from: usize,
    i: &'a Instr,
    descriptor: u32,
    extended: u32,
    regs: &'a mut Registers,
    lanes: u32,
    outputs: &'a mut [Lanes],
}

fn reg(o: Operand) -> usize {
    let Operand::Reg { reg, num: Num::Ud, .. } = o else { panic!("a message's register") };
    reg.into()
}

impl Message<'_> {
    fn bits(&self, high: u32, low: u32) -> u32 {
        self.descriptor >> low & ((1 << (high - low + 1)) - 1)
    }

    fn first(&self) -> usize {
        reg(self.i.src[0].expect("a first part"))
    }

    fn second(&self) -> usize {
        reg(self.i.src[1].expect("a second part"))
    }

    fn width(&self) -> usize {
        self.i.lanes.into()
    }

    /// Lanes from 0 on as the message counts them, that it is for.
    fn active(&self) -> Vec<usize> {
        (0..self.width()).filter(|n| self.lanes >> (n + usize::from(self.i.first_lane)) & 1 == 1).collect()
    }

    /// Number `k` of lane `n` in registers from `reg` on.
    fn get(&self, reg: usize, k: usize, n: usize) -> u32 {
        word(self.regs, reg, k * self.width() + n)
    }

    fn answer_one(&mut self, k: usize, n: usize, x: u32) {
        let at = k * self.width() + n;
        put(self.regs, reg(self.i.dst), at, x);
    }

    /// A call's lane.
    fn lane(&self, n: usize) -> usize {
        n + usize::from(self.i.first_lane) - self.from
    }

    fn length(&self, wanted: [u32; 3]) {
        let second = if self.i.src[1].is_some() { self.extended >> 6 & 31 } else { 0 };
        assert_eq!([self.bits(28, 25), second, self.bits(24, 20)], wanted, "lengths of {:?}", self.i);
    }

    /// The view that the extended descriptor names.
    fn named(&self) -> u32 {
        (self.extended >> 12).checked_sub(VIEWS_AT).unwrap_or_else(|| panic!("no view of the heap: {:#x} for lanes {:#x}: {}", self.extended, self.lanes, opos_xe_isa::show(self.i)))
    }

    unsafe fn view(&self, slot: u32) -> SoftView {
        // SAFETY: the caller's.
        unsafe { self.call.views.cast::<SoftView>().add(slot as usize).read_unaligned() }
    }

    unsafe fn answer(&mut self) {
        let unit = self.i.message.expect("it is one").unit;
        // SAFETY: the caller's.
        unsafe {
            match unit {
                2 => self.sampler(),
                3 => assert_eq!((self.bits(2, 0), self.c.shader.stage), (4, Stage::Compute)),
                5 => self.target(),
                6 => self.vertex(),
                7 => assert!(self.i.message.is_some_and(|m| m.end) && self.c.shader.stage == Stage::Compute),
                0xa => self.thread(),
                0xc => self.data(),
                _ => panic!("unit {unit}"),
            }
        }
    }

    // ------------------------------------------------------------ ends ----

    fn vertex(&mut self) {
        let (at, size) = (self.bits(14, 4) as usize * 4, self.extended as usize >> 6 & 15);
        assert_eq!((self.bits(3, 0), self.bits(19, 19), self.bits(28, 25)), (7, 1, 1));
        for n in 0..8 {
            assert_eq!(word(self.regs, self.first(), n), 0x100 + n as u32, "the place to write to");
        }
        for n in self.active() {
            for k in 0..size {
                self.state.vertex[n][at + k] = self.get(self.second(), k, n);
            }
        }
    }

    fn target(&mut self) {
        let (key, uses) = (&self.c.key, self.c.program.kernel.uses);
        assert_eq!(self.bits(17, 14), 0xc);
        let kind = if key.dual { 2 + u32::from(self.i.first_lane / 8) } else if self.width() == 16 { 0 } else { 4 };
        assert_eq!((self.bits(10, 8), self.width() == 8 || !key.dual), (kind, true), "a kind of write");
        let colors = if key.dual { 8 } else { 4 };
        let target = self.bits(7, 0) as usize;
        let last = self.bits(12, 12) == 1;
        assert_eq!(last, self.i.message.is_some_and(|m| m.end));
        assert_eq!(self.extended >> 20 & 1 == 1, key.targets == 0);
        self.state.targets += 1;
        let each = self.width() / 8;
        let mut at = self.first();
        if self.extended >> 15 & 1 == 1 {
            at += each;
        }
        let coverage = (uses & USES_COVERAGE_OUT != 0).then_some(at);
        at += usize::from(coverage.is_some());
        let depth = at + colors * each;
        for n in self.active() {
            let lane = self.lane(n);
            if key.targets > 0 && target * 4 + colors <= self.outputs.len() {
                (0..colors).for_each(|k| self.outputs[4 * target + k][lane] = self.get(at, k, n));
            }
            if uses & USES_DEPTH_OUT != 0 {
                self.outputs[32][lane] = self.get(depth, 0, n);
            }
            if let Some(r) = coverage {
                self.outputs[36][lane] = u16::from_le_bytes(self.regs[r][2 * n..][..2].try_into().unwrap()).into();
            }
            if last || key.dual {
                self.state.ended |= 1 << lane;
            }
        }
        let size = colors * each + usize::from(uses & USES_DEPTH_OUT != 0) * each + at - self.first();
        self.length([size as u32, 0, 0]);
    }

    // ---------------------------------------------------------- memory ----

    /// Fences, and the thread's own memory by registers.
    fn thread(&mut self) {
        if self.bits(18, 18) == 0 {
            assert_eq!((self.bits(17, 14), self.bits(13, 13)), (7, 1), "a fence");
            return self.length([1, 0, 1]);
        }
        let (at, count, write) = (self.bits(11, 0) as usize, 1 << self.bits(13, 12), self.bits(17, 17) == 1);
        assert_eq!(word(self.regs, self.first(), 5), MEMORY | JUNK, "the thread's header");
        self.length(if write { [1, count, 0] } else { [1, 0, count] });
        for n in 0..8 * count as usize {
            if write {
                self.state.own[8 * at + n] = word(self.regs, self.second(), n);
            } else {
                let x = self.state.own[8 * at + n];
                put(self.regs, reg(self.i.dst), n, x);
            }
        }
    }

    unsafe fn data(&mut self) {
        let kind = self.bits(18, 14);
        let table = self.bits(7, 0);
        let each = self.width() as u32 / 8;
        // SAFETY: the caller's, for all of this.
        unsafe {
            match kind {
                1 | 9 | 0x11 | 0x19 => {
                    assert_eq!(self.bits(13, 12), if self.width() == 16 { 1 } else { 2 });
                    let count = self.bits(11, 8).trailing_zeros().min(4);
                    assert_eq!(self.bits(11, 8), 0xf << count & 0xf);
                    let (long, write) = (kind & 0x10 != 0, kind & 8 != 0);
                    let size = if long { 2 * each } else { each };
                    self.length(if write { [size, count * each, 0] } else { [size, 0, count * each] });
                    for n in self.active() {
                        for k in 0..count as usize {
                            let at = self.word_at(table, long, n, k, write);
                            if write {
                                let x = self.get(self.second(), k, n);
                                if let Ok(Some(p)) = at { p.write_unaligned(x) }
                            } else {
                                let x = at.map_or_else(|x| x, |p| p.map_or(0, |p| p.read_unaligned()));
                                self.answer_one(k, n, x);
                            }
                        }
                    }
                }
                2 | 0x12 => {
                    let long = kind == 0x12;
                    assert!(self.bits(13, 13) == 1 && (long && self.width() == 8 || !long && self.bits(12, 12) == u32::from(self.width() == 8)));
                    for n in self.active() {
                        if let Ok(Some(p)) = self.word_at(table, long, n, 0, true) {
                            let old = p.read_unaligned();
                            let (a, b) = (self.get(self.second(), 0, n), if self.bits(11, 8) == 0xe { self.get(self.second(), 1, n) } else { 0 });
                            p.write_unaligned(changed(self.bits(11, 8), old, a, b));
                            self.answer_one(0, n, old);
                        } else {
                            self.answer_one(0, n, 0);
                        }
                    }
                    let two = if self.bits(11, 8) == 0xe { 2 } else { 1 };
                    self.length([if long { 2 } else { each }, two * each, each]);
                }
                5 | 6 | 0xd => self.texels(kind),
                _ => panic!("message {kind:#x}"),
            }
        }
    }

    /// Where word `k` of a lane lies: nowhere for `None`, a state's word for an
    /// error.
    unsafe fn word_at(&mut self, table: u32, long: bool, n: usize, k: usize, write: bool) -> Result<Option<*mut u32>, u32> {
        let r = self.first();
        if long {
            assert_eq!(table, 253);
            let word = |half: usize| u64::from(word(self.regs, r + n / 4, n % 4 * 2 + half));
            let at = word(0) | word(1) << 32;
            if at >> 32 == HEAPS >> 32 {
                assert!(!write);
                let at = at as u32;
                // SAFETY: the caller's, as for the views themselves.
                let view = unsafe { self.view((at / 64).checked_sub(VIEWS_AT).expect("a view of the heap")) };
                self.state.counters.push(view.counter);
                return Err(state(&view, at % 64 / 4 + k as u32));
            }
            if self.state.counters.contains(&at) {
                assert!(at != 0 && k == 0 && self.descriptor >> 14 & 31 == 0x12);
                return Ok(Some(at as *mut u32));
            }
            let near = |&(word, bytes): &(usize, u64)| {
                let from = at.checked_sub(told_address(word))? + 4 * k as u64;
                // SAFETY: the root words are there.
                let start = unsafe { u64::from(*self.call.root.add(word)) | u64::from(*self.call.root.add(word + 1)) << 32 };
                (from + 4 <= bytes).then_some(start + from)
            };
            let at = self.c.reach.iter().find_map(near).unwrap_or_else(|| panic!("{at:#x} is out of reach, lane {n}"));
            return Ok(Some(at as *mut u32));
        }
        let at = self.get(r, 0, n).wrapping_add(4 * k as u32);
        assert_eq!(at % 4, 0, "a word's place");
        match table {
            252 => {
                // SAFETY: the same.
                let v = unsafe { self.view(self.named()) };
                let there = v.dimension == 1 && u64::from(at) + 4 <= u64::from(v.width) && self.get(r, 0, n) <= at && (!write || v.write != 0);
                Ok(there.then(|| (v.base + u64::from(at)) as *mut u32))
            }
            253 => {
                let at = (at - MEMORY) / 4;
                assert!(at < self.state.own.len() as u32, "beyond the thread's memory");
                Ok(Some(&raw mut self.state.own[at as usize]))
            }
            254 => {
                assert!(at + 4 <= self.c.shader.shared, "beyond the group's memory");
                Ok(Some(self.call.shared.wrapping_add(at as usize).cast()))
            }
            _ => panic!("table {table}"),
        }
    }

    // -------------------------------------------------------- textures ----

    /// Coordinates of whole texels as the interpreter's helpers take them.
    fn texel(v: &SoftView, [x, y, r]: [u32; 3]) -> [u32; 4] {
        match v.dimension {
            2 => [x, 0, 0, y],
            3 => [x, y, 0, r],
            4 => [x, y, r, 0],
            5 => [x, y, r % 6, r / 6],
            _ => [x, 0, 0, 0],
        }
    }

    unsafe fn texels(&mut self, kind: u32) {
        assert!(self.width() == 8 && self.bits(7, 0) == 252);
        let slot = self.named();
        let half = if self.i.first_lane == 0 { 1 } else { 2 };
        assert_eq!(half, if kind == 6 { 1 + self.bits(12, 12) } else { self.bits(13, 12) }, "the half of the lanes");
        // SAFETY: the caller's.
        let v = unsafe { self.view(slot) };
        let mut at = [[0; 8]; 4];
        let mut values = [[0; 8]; 4];
        let mut live = 0;
        let count = if kind != 6 { 4 } else if self.bits(11, 8) == 0xe { 2 } else { 1 };
        for n in self.active() {
            let lane = self.lane(n);
            live |= 1 << lane;
            let place = Self::texel(&v, [0, 1, 2].map(|k| self.get(self.first(), k, n)));
            (0..4).for_each(|k| at[k][lane] = place[k]);
            (0..count).for_each(|k| values[k][lane] = self.get(self.second(), k, n));
        }
        let view = [slot; 8];
        let mut out = [[0; 8]; 4];
        let how = self.bits(11, 8);
        // SAFETY: four Lanes each.
        unsafe {
            let help = &*self.call.help;
            if kind == 0xd {
                self.length([3, 4, 0]);
                return (help.write)(self.call, &view, at.as_ptr(), values.as_ptr(), live);
            }
            assert!(kind == 6 && self.bits(13, 13) == 1);
            self.length([3, count as u32, 1]);
            let op = OPS.iter().find(|o| o.1 == how).expect("an atomic").0;
            let (compare, value) = if how == 0xe { (&values[0], &values[1]) } else { (&values[0], &values[0]) };
            (help.atomic)(self.call, &view, op as u32, at.as_ptr(), value, compare, live, out.as_mut_ptr());
        }
        for n in self.active() {
            self.answer_one(0, n, out[0][self.lane(n)]);
        }
    }

    unsafe fn sampler(&mut self) {
        let kind = self.bits(16, 12);
        assert_eq!((self.bits(18, 17), self.bits(7, 0)), (if self.width() == 16 { 2 } else { 1 }, 252));
        let each = self.width() / 8;
        let (view, header) = (self.named(), self.bits(19, 19) == 1);
        let sampled = !matches!(kind, 7 | 0xa | 0x1c | 0x1d);
        assert_eq!(header, sampled, "a sampler for those that sample");
        let (data, size) = if header { (self.second(), self.extended as usize >> 6 & 31) } else { (self.first(), self.bits(28, 25) as usize) };
        assert!(self.width() == 8 || size / each <= 5 && !matches!(kind, 4 | 0x14 | 0x1c), "too long for 16 lanes");
        let mut bits = 0;
        let mut sampler = 0;
        if header {
            assert_eq!(word(self.regs, self.first(), 5), MEMORY | JUNK, "the thread's header");
            bits = word(self.regs, self.first(), 2);
            sampler = word(self.regs, self.first(), 3);
            assert_eq!(sampler & 15, 1);
            sampler = (sampler >> 4).checked_sub(SAMPLERS_AT).expect("a sampler of the heap");
        }
        // SAFETY: the caller's.
        let v = unsafe { self.view(view) };
        let count = self.bits(24, 20) as usize / each;
        let mut at = [[0; 8]; 4];
        let mut lods = [[0; 8]; 6];
        let mut compare = [0; 8];
        let mut sample = [0; 8];
        let mut live = 0;
        let compared = matches!(kind, 3 | 5 | 6 | 0x10 | 0x14);
        let how = match kind {
            0 | 3 => 0,
            1 | 5 => 1 << 8,
            2 | 6 => 2 << 8,
            4 | 0x14 => 3 << 8,
            8 | 0x10 => 1,
            9 => 2,
            _ => 0,
        };
        for n in self.active() {
            let lane = self.lane(n);
            live |= 1 << lane;
            let mut k = 0;
            let mut next = || {
                k += 1;
                if k <= size / each { self.get(data, k - 1, n) } else { 0 }
            };
            if compared {
                compare[lane] = next();
            }
            let place = match kind {
                4 | 0x14 => {
                    let list: [u32; 10] = core::array::from_fn(|_| next());
                    (0..3).for_each(|c| (lods[c][lane], lods[3 + c][lane]) = (list[3 * c + 1], list[3 * c + 2]));
                    sampled_at(&v, [list[0], list[3], list[6], list[9]])
                }
                7 | 0x1d => {
                    let [x, y, lod, r] = if kind == 7 { [(); 4].map(|()| next()) } else {
                        let [x, y, r, lod] = [(); 4].map(|()| next());
                        [x, y, lod, r]
                    };
                    // A shader that names a sample has a texture with several.
                    assert!(kind == 0x1d || v.samples <= 1, "a texture of several samples");
                    lods[0][lane] = lod;
                    Self::texel(&v, [x, y, r])
                }
                0xa => {
                    lods[0][lane] = next();
                    [0; 4]
                }
                0x1c => {
                    let [s, low, high, x, y, r, lod] = [(); 7].map(|()| next());
                    assert_eq!([low, high], [PACKED[0], PACKED[1]]);
                    (sample[lane], lods[0][lane]) = (s, lod);
                    Self::texel(&v, [x, y, r])
                }
                _ => {
                    if matches!(kind, 1 | 2 | 5 | 6) {
                        lods[0][lane] = next();
                    }
                    let list = [(); 4].map(|()| next());
                    sampled_at(&v, list)
                }
            };
            (0..4).for_each(|c| at[c][lane] = place[c]);
        }
        let mut out = [PACKED.map(|p| [p; 8]), [[0; 8]; 4]][usize::from(kind != 0x1d)];
        let four = |x: u32| (x as i32) << 28 >> 28;
        let how = SampleHow { kind: how, channel: bits >> 16 & 3, offset: [four(bits >> 8), four(bits >> 4), four(bits)], reserved: 0 };
        let (view, sampler) = ([view; 8], [sampler; 8]);
        // SAFETY: four Lanes each, and six of the slopes.
        unsafe {
            let help = &*self.call.help;
            match kind {
                0x1d => {}
                7 | 0x1c => (help.fetch)(self.call, &view, at.as_ptr(), lods.as_ptr(), &sample, live, out.as_mut_ptr()),
                0xa => {
                    // The chip's answers are wrong where two of four lanes
                    // side by side ask for different mips (14H:24).
                    for four in [0, 4] {
                        let mut asked = (four..four + 4).filter(|l| live >> l & 1 != 0).map(|l| lods[0][l]);
                        let first = asked.next();
                        assert!(asked.all(|l| Some(l) == first), "sizes of several mips in four lanes");
                    }
                    (help.size)(self.call, &view, lods.as_ptr(), live, out.as_mut_ptr());
                    match v.dimension {
                        1 => out = [out[0].map(|x| x.wrapping_mul(ELEMENT)), [7; 8], [8; 8], [9; 8]],
                        2 => out = [out[0], out[2], [0; 8], out[3]],
                        _ => {}
                    }
                }
                _ => {
                    let compare = if compared { &raw const compare } else { core::ptr::null() };
                    (help.sample)(self.call, &view, &sampler, &how, at.as_ptr(), lods.as_ptr(), compare, live, out.as_mut_ptr());
                }
            }
        }
        let wanted = if header { bits >> 12 & 15 } else { 0xf << count & 0xf };
        assert_eq!(wanted, 0xf << count & 0xf, "channels");
        for n in self.active() {
            (0..count).for_each(|k| self.answer_one(k, n, out[k][self.lane(n)]));
        }
    }
}

/// The interpreter's coordinates of a sample from the sampler's four.
fn sampled_at(v: &SoftView, [a, b, c, d]: [u32; 4]) -> [u32; 4] {
    match v.dimension {
        2 => [a, 0, 0, b],
        3 => [a, b, 0, c],
        4 => [a, b, c, 0],
        5 => {
            super::textures::on_cube([a, b, c].map(f32::from_bits));
            [a, b, c, d]
        }
        _ => [a, 0, 0, 0],
    }
}

/// Bytes of an element of the buffers here.
const ELEMENT: u32 = 12;

/// A word of a view's state, as the back end has to fill it.
fn state(v: &SoftView, word: u32) -> u32 {
    match word {
        0 => [7, 4, 0, 1, 2, 3][usize::from(v.dimension)] << 29 | 0x155_5555,
        4 => u32::from(v.samples.max(1)).trailing_zeros() << 3 | 0xffff_ffc7,
        STATE_COUNTER => v.counter as u32 & !0xfff,
        11 => (v.counter >> 32) as u32,
        STATE_ELEMENT => ELEMENT << 6 | (v.counter as u32 & 0xfff) << 16,
        _ => panic!("word {word} of a state"),
    }
}

const OPS: [(AtomicOp, u32); 10] = [
    (AtomicOp::And, 1),
    (AtomicOp::Or, 2),
    (AtomicOp::Xor, 3),
    (AtomicOp::Swap, 4),
    (AtomicOp::Add, 7),
    (AtomicOp::Max, 0xa),
    (AtomicOp::Min, 0xb),
    (AtomicOp::MaxU, 0xc),
    (AtomicOp::MinU, 0xd),
    (AtomicOp::CompareSwap, 0xe),
];

fn changed(how: u32, old: u32, a: u32, b: u32) -> u32 {
    match how {
        1 => old & a,
        2 => old | a,
        3 => old ^ a,
        4 => a,
        7 => old.wrapping_add(a),
        0xa => (old as i32).max(a as i32) as u32,
        0xb => (old as i32).min(a as i32) as u32,
        0xc => old.max(a),
        0xd => old.min(a),
        0xe => if old == a { b } else { old },
        _ => panic!("atomic {how}"),
    }
}
