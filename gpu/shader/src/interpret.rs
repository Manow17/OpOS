//! The interpreter: plain and slow, and what is right by definition. One
//! instruction after another, each for all lanes that run before the next.
//!
//! What the form leaves to it, and the compilers follow:
//!
//! * Lanes write in their order: of two that write to one place, the higher
//!   wins; atomics give the lower lane the older value.
//! * Bytes are addressed by words: the two low bits of an offset count as 0.
//!   A word that does not lie wholly inside reads as 0 and is not written,
//!   each word for itself. Offsets do not wrap around.
//! * Discard turns a lane into a helper: it goes on and its slopes count, but it
//!   writes only its own scratch. A helper's atomics give 0. What `outputs` holds
//!   for helpers and lanes that do not run is nobody's promise.
//! * Coarse slopes are those of a quad's first lane (right minus left, below
//!   minus above), as on WARP; fine ones those of the lane's own row or column.
//! * Ballot and ReadLane see the lanes that run them, helpers and discarded ones
//!   too. A lane that is none, or is elsewhere, reads as 0.
//! * A vertex or control point the primitive does not have reads as 0.
//! * 64 bits change at once at offsets whose three low bits count as 0, where the
//!   address is a multiple of 8; elsewhere nothing changes, and 0 comes back.
//! * Before each new turn of a loop `Call::stop` is read. Once it is not 0, the
//!   shader ends there for all lanes.

use crate::arith;
use crate::run::{Call, LANES, Lanes, Program, SampleHow, SoftView};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::array::from_fn;
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};
use opos_gputypes::VIEW_BYTES;
use opos_gputypes::shader::*;

type Wide = [u64; LANES]; // as `arith` has them: a Bool is 0 or 1
const DIMENSION_BUFFER: u8 = 1;

pub struct Interpreter {
    pub shader: Arc<Shader>,
}

impl Program for Interpreter {
    unsafe fn run(&self, call: &mut Call) {
        let s = &*self.shader;
        call.killed = 0;
        let live = call.live & ((1 << LANES) - 1);
        let mut m = Machine { s, call, values: vec![[0; LANES]; s.values.len()], vars: vec![[0; LANES]; s.vars.len()], broke: 0, again: 0, stopped: false };
        // SAFETY: the caller's promise about the pointers of `call`.
        unsafe { m.block(Block(0), live) };
    }
}

struct Machine<'a> {
    s: &'a Shader,
    call: &'a mut Call,
    values: Vec<Wide>,
    vars: Vec<Wide>,
    broke: u32, // lanes that left the loop
    again: u32, // lanes that wait for its next turn
    stopped: bool,
}

fn lanes(mask: u32) -> impl Iterator<Item = usize> {
    (0..LANES).filter(move |i| mask >> i & 1 == 1)
}

/// Memory of `size` bytes from `base` on.
#[derive(Clone, Copy)]
struct Area {
    base: *mut u8,
    size: u64,
}

impl Area {
    const NONE: Area = Area { base: ptr::null_mut(), size: 0 };

    /// Word `k` from byte `at` on, where there is one.
    fn word(&self, at: u64, k: usize) -> Option<&AtomicU32> {
        let at = (at & 0xffff_fffc) + 4 * k as u64;
        // SAFETY: inside the area, which the caller of `run` vouches for; other
        // threads may use the same words, therefore atomics.
        (at + 4 <= self.size).then(|| unsafe { AtomicU32::from_ptr(self.base.add(at as usize).cast()) })
    }

    /// The 64 bits at byte `at`, where they lie as an atomic operation needs them.
    fn long(&self, at: u64) -> Option<&AtomicU64> {
        let at = at & 0xffff_fff8;
        let place = self.base.wrapping_add(at as usize).cast::<u64>();
        // SAFETY: as for a word.
        (at + 8 <= self.size && place.is_aligned()).then(|| unsafe { AtomicU64::from_ptr(place) })
    }
}

/// An atomic operation; gives the old value.
macro_rules! change {
    ($name:ident, $word:ty, $u:ty, $i:ty) => {
        fn $name(op: AtomicOp, word: &$word, v: $u, compare: $u) -> $u {
            const O: Ordering = Ordering::Relaxed;
            let signed = |f: fn($i, $i) -> $i| word.try_update(O, O, |old| Some(f(old as $i, v as $i) as $u)).unwrap_or_else(|old| old);
            match op {
                AtomicOp::Add => word.fetch_add(v, O),
                AtomicOp::And => word.fetch_and(v, O),
                AtomicOp::Or => word.fetch_or(v, O),
                AtomicOp::Xor => word.fetch_xor(v, O),
                AtomicOp::Min => signed(<$i>::min),
                AtomicOp::Max => signed(<$i>::max),
                AtomicOp::MinU => word.fetch_min(v, O),
                AtomicOp::MaxU => word.fetch_max(v, O),
                AtomicOp::Swap => word.swap(v, O),
                AtomicOp::CompareSwap => word.compare_exchange(compare, v, O, O).unwrap_or_else(|old| old),
            }
        }
    };
}
change!(change, AtomicU32, u32, i32);
change!(change_long, AtomicU64, u64, i64);

/// How many vertices or control points a shader of this shape gets for
/// InputOf, and how many for PointOf.
pub fn reach(shape: &Shape) -> [u32; 2] {
    match *shape {
        Shape::None => [0, 0],
        Shape::Geometry { input, .. } => {
            let n = match input {
                Primitive::Point => 1,
                Primitive::Line => 2,
                Primitive::Triangle => 3,
                Primitive::LineAdjacent => 4,
                Primitive::TriangleAdjacent => 6,
                Primitive::Patch(n) => n.into(),
            };
            [n, 0]
        }
        Shape::Hull { input, .. } => [input.into(), 0],
        Shape::Patch { input, output, .. } => [input.into(), output.into()],
        Shape::Domain { count, .. } => [0, count.into()],
    }
}

impl Machine<'_> {
    fn get(&self, v: Value) -> &Wide {
        &self.values[v.0 as usize]
    }

    /// The 32-bit form that `Call` and `Help` have.
    fn thin(&self, v: Value) -> Lanes {
        self.get(v).map(|x| x as u32)
    }

    fn thin4(&self, v: &[Value; 4]) -> [Lanes; 4] {
        from_fn(|k| self.thin(v[k]))
    }

    /// Lanes whose writes do not count.
    fn helpers(&self) -> u32 {
        self.call.helpers | self.call.killed
    }

    fn put(&mut self, v: Value, live: u32, f: impl Fn(usize) -> u64) {
        let new: Wide = from_fn(|i| if live >> i & 1 == 1 { f(i) } else { 0 });
        let old = &mut self.values[v.0 as usize];
        lanes(live).for_each(|i| old[i] = new[i]);
    }

    fn mask(&self, v: Value) -> u32 {
        self.get(v).iter().enumerate().fold(0, |m, (i, &x)| m | (x as u32 & 1) << i)
    }

    /// Runs a block for `live` and tells which lanes come out at its end.
    unsafe fn block(&mut self, b: Block, mut live: u32) -> u32 {
        let s = self.s;
        // SAFETY (all of the function's): as `run`'s.
        for inst in &s.blocks[b.0 as usize] {
            match inst.op {
                Op::If { on, then, other } => {
                    let on = self.mask(on);
                    let (a, b) = (live & on, live & !on);
                    let a = if a != 0 { unsafe { self.block(then, a) } } else { 0 };
                    let b = match other {
                        Some(other) if b != 0 && !self.stopped => unsafe { self.block(other, b) },
                        _ => b,
                    };
                    live = a | b;
                }
                Op::Loop(body) => {
                    let outer = (self.broke, self.again);
                    self.broke = 0;
                    while live != 0 {
                        self.again = 0;
                        live = unsafe { self.block(body, live) } | self.again;
                        // SAFETY: `stop` is never null.
                        self.stopped |= live != 0 && unsafe { (*self.call.stop).load(Ordering::Relaxed) } != 0;
                        if self.stopped {
                            return 0;
                        }
                    }
                    live = self.broke;
                    (self.broke, self.again) = outer;
                }
                Op::Break => {
                    self.broke |= live;
                    return 0;
                }
                Op::Continue => {
                    self.again |= live;
                    return 0;
                }
                Op::Return => return 0,
                _ => unsafe { self.step(inst, live) },
            }
            if live == 0 || self.stopped {
                return 0;
            }
        }
        live
    }

    unsafe fn root(&self, n: u32) -> u32 {
        // SAFETY: ROOT_WORDS words, by `run`'s promise.
        unsafe { self.call.root.add(n as usize).read() }
    }

    /// Where in its heap each lane finds a view or sampler.
    unsafe fn slots(&self, b: &Bound) -> Lanes {
        let table = unsafe { self.root(b.table) };
        self.thin(b.index).map(|i| table.wrapping_add(i))
    }

    unsafe fn view(&self, slot: u32) -> SoftView {
        // SAFETY: the shader's views are in the heap, by `run`'s promise.
        unsafe { self.call.views.add(slot as usize * VIEW_BYTES).cast::<SoftView>().read_unaligned() }
    }

    /// The memory each lane sees at a place.
    unsafe fn areas(&self, p: &Place, live: u32, write: bool) -> [Area; LANES] {
        match p {
            Place::View(b) => {
                let slots = unsafe { self.slots(b) };
                from_fn(|i| {
                    if live >> i & 1 == 0 {
                        return Area::NONE;
                    }
                    let v = unsafe { self.view(slots[i]) };
                    if v.dimension != DIMENSION_BUFFER || write && v.write == 0 { Area::NONE } else { Area { base: v.base as *mut u8, size: v.width.into() } }
                })
            }
            Place::Root(n) => {
                let (low, high) = unsafe { (self.root(*n), self.root(n + 1)) };
                let base = u64::from(high) << 32 | u64::from(low);
                [if base == 0 { Area::NONE } else { Area { base: base as *mut u8, size: u64::MAX } }; LANES]
            }
            Place::Shared => [Area { base: self.call.shared, size: self.s.shared.into() }; LANES],
            Place::Scratch => {
                let size = self.s.scratch;
                from_fn(|i| Area { base: self.call.scratch.wrapping_add(i * size as usize), size: size.into() })
            }
        }
    }

    /// Calls `Help::sample`: 0 a sample, 1 a gather, 2 its mips.
    #[allow(clippy::too_many_arguments)]
    unsafe fn sample(&mut self, inst: &Inst, live: u32, kind: u32, b: (&Bound, &Bound), at: &[Value; 4], lod: &Lod, least: Option<Value>, channel: u8, offset: [i8; 3], compare: Option<Value>) {
        let mut mips = [[0; LANES]; 7];
        let how = match lod {
            Lod::Auto => 0,
            Lod::Bias(v) => {
                mips[0] = self.thin(*v);
                1
            }
            Lod::Exact(v) => {
                mips[0] = self.thin(*v);
                2
            }
            Lod::Gradient(x, y) => {
                x.iter().chain(y).zip(&mut mips).for_each(|(v, m)| *m = self.thin(*v));
                3
            }
        };
        if let Some(v) = least {
            mips[6] = self.thin(v);
        }
        let how = SampleHow { kind: kind | how << 8 | u32::from(least.is_some()) << 10, channel: channel.into(), offset: offset.map(i32::from), reserved: 0 };
        let (view, sampler) = unsafe { (self.slots(b.0), self.slots(b.1)) };
        let (at, compare) = (self.thin4(at), compare.map(|c| self.thin(c)));
        let mut out = [[0; LANES]; 4];
        let compare = compare.as_ref().map_or(ptr::null(), ptr::from_ref);
        // SAFETY: `help` is there, by `run`'s promise; the rest is ours.
        unsafe { ((*self.call.help).sample)(self.call, &view, &sampler, &how, at.as_ptr(), mips.as_ptr(), compare, live, out.as_mut_ptr()) };
        self.four(inst, live, &out);
    }

    /// A component of the vertex or point each lane names, of `count` there are.
    unsafe fn corner(from: *const Lanes, which: Lanes, live: u32, count: u32, slots: usize, slot: u32, component: u32) -> Lanes {
        // SAFETY: `from` has `count` times `slots` slots, by `run`'s promise.
        from_fn(|i| if live >> i & 1 == 1 && which[i] < count { unsafe { (*from.add((which[i] as usize * slots + slot as usize) * 4 + component as usize))[i] } } else { 0 })
    }

    fn four(&mut self, inst: &Inst, live: u32, out: &[Lanes; 4]) {
        for k in 0..inst.count {
            self.put(Value(inst.first.0 + u32::from(k)), live, |i| out[usize::from(k)][i].into());
        }
    }

    unsafe fn step(&mut self, inst: &Inst, live: u32) {
        let s = self.s;
        let of = |v: Value| s.values[v.0 as usize];
        let to = inst.first;
        let writes = live & !self.helpers();
        match &inst.op {
            Op::Const(_, v) => self.put(to, live, |_| *v),
            Op::Unary(op, a) => {
                let (t, a) = (of(*a), *self.get(*a));
                self.put(to, live, |i| arith::unary(*op, t, a[i]));
            }
            Op::Binary(op, a, b) => {
                let (t, a, b) = (of(*a), *self.get(*a), *self.get(*b));
                self.put(to, live, |i| arith::binary(*op, t, a[i], b[i]));
            }
            Op::Ternary(op, a, b, c) => {
                let (t, a, b, c) = (of(*a), *self.get(*a), *self.get(*b), *self.get(*c));
                self.put(to, live, |i| arith::ternary(*op, t, a[i], b[i], c[i]));
            }
            Op::Compare(op, a, b) => {
                let (t, a, b) = (of(*a), *self.get(*a), *self.get(*b));
                self.put(to, live, |i| arith::compare(*op, t, a[i], b[i]).into());
            }
            Op::Select(on, a, b) => {
                let (on, a, b) = (*self.get(*on), *self.get(*a), *self.get(*b));
                self.put(to, live, |i| if on[i] != 0 { a[i] } else { b[i] });
            }
            Op::Convert(c, t, a) => {
                let (from, a) = (of(*a), *self.get(*a));
                self.put(to, live, |i| arith::convert(*c, from, *t, a[i]));
            }
            Op::Input { slot, component } => {
                let v = unsafe { self.call.inputs.add((slot * 4 + component) as usize).read() };
                self.put(to, live, |i| v[i].into());
            }
            Op::Output { slot, component, value } => {
                let v = self.thin(*value);
                let out = unsafe { &mut *self.call.outputs.add((slot * 4 + component) as usize) };
                lanes(writes).for_each(|i| out[i] = v[i]);
            }
            Op::System(SysValue::LaneIndex) => self.put(to, live, |i| i as u64),
            Op::System(SysValue::LaneCount) => self.put(to, live, |_| LANES as u64),
            Op::System(SysValue::LaneAlive) => self.put(to, live, |i| (writes >> i & 1).into()),
            Op::System(v) => {
                let x = unsafe { self.call.system.add(*v as usize).read() };
                let bool = of(to) == Type::Bool;
                self.put(to, live, |i| if bool { (x[i] != 0).into() } else { x[i].into() });
            }
            Op::InputOf { vertex, slot, component } => {
                let v = unsafe { Self::corner(self.call.vertices, self.thin(*vertex), live, reach(&s.shape)[0], s.inputs.len(), *slot, *component) };
                self.put(to, live, |i| v[i].into());
            }
            Op::PointOf { point, slot, component } => {
                let (Shape::Patch { points, .. } | Shape::Domain { points, .. }) = &s.shape else { unreachable!("check() refuses it") };
                let v = unsafe { Self::corner(self.call.points, self.thin(*point), live, reach(&s.shape)[1], points.len(), *slot, *component) };
                self.put(to, live, |i| v[i].into());
            }
            Op::InputAt { slot, component, at } => {
                let (how, x, y) = match *at {
                    At::Centroid => (0, [0; LANES], [0; LANES]),
                    At::Sample(n) => (1, self.thin(n), [0; LANES]),
                    At::Offset(x, y) => (2, self.thin(x), self.thin(y)),
                    At::Vertex(n) => (3, [n.into(); LANES], [0; LANES]),
                };
                let mut out = [0; LANES];
                unsafe { ((*self.call.help).at)(self.call, *slot, *component, how, &x, &y, live, &mut out) };
                self.put(to, live, |i| out[i].into());
            }
            Op::Emit(n) | Op::Cut(n) => {
                if writes != 0 {
                    let cut = matches!(inst.op, Op::Cut(_)).into();
                    unsafe { ((*self.call.help).emit)(self.call, (*n).into(), cut, writes) };
                }
            }
            Op::Samples { view } => {
                let view = view.map(|b| unsafe { self.slots(&b) });
                let mut out = [0; LANES];
                unsafe { ((*self.call.help).samples)(self.call, view.as_ref().map_or(ptr::null(), ptr::from_ref), live, &mut out) };
                self.put(to, live, |i| out[i].into());
            }
            Op::Ballot(on) => {
                let votes = live & self.mask(*on);
                self.put(to, live, |_| votes.into());
            }
            Op::ReadLane { value, lane } => {
                let (v, lane) = (*self.get(*value), self.thin(*lane));
                self.put(to, live, |i| if lane[i] < LANES as u32 && live >> lane[i] & 1 == 1 { v[lane[i] as usize] } else { 0 });
            }
            Op::RootWord(n) => {
                let v = unsafe { self.root(*n) };
                self.put(to, live, |_| v.into());
            }
            Op::Get(v) => {
                let v = self.vars[v.0 as usize];
                self.put(to, live, |i| v[i]);
            }
            Op::Set(v, a) => {
                let a = *self.get(*a);
                lanes(live).for_each(|i| self.vars[v.0 as usize][i] = a[i]);
            }
            Op::Load { from, at } => {
                let (areas, at) = (unsafe { self.areas(from, live, false) }, *self.get(*at));
                let out = from_fn(|k| from_fn(|i| if live >> i & 1 == 1 && k < inst.count.into() { areas[i].word(at[i], k).map_or(0, |w| w.load(Ordering::Relaxed)) } else { 0 }));
                self.four(inst, live, &out);
            }
            Op::Store { to, at, values, count } => {
                let writes = if *to == Place::Scratch { live } else { writes };
                let (areas, at) = (unsafe { self.areas(to, writes, true) }, *self.get(*at));
                for i in lanes(writes) {
                    for (k, v) in values.iter().take((*count).into()).enumerate() {
                        if let Some(w) = areas[i].word(at[i], k) {
                            w.store(self.get(*v)[i] as u32, Ordering::Relaxed);
                        }
                    }
                }
            }
            Op::Atomic { op, on, at, value, compare } if of(*value) == Type::I64 => {
                let (areas, at, v) = (unsafe { self.areas(on, writes, true) }, *self.get(*at), *self.get(*value));
                let c = compare.map_or([0; LANES], |c| *self.get(c));
                let mut old = [0; LANES];
                lanes(writes).for_each(|i| old[i] = areas[i].long(at[i]).map_or(0, |w| change_long(*op, w, v[i], c[i])));
                self.put(to, live, |i| old[i]);
            }
            Op::Atomic { op, on, at, value, compare } => {
                let (areas, at, v) = (unsafe { self.areas(on, writes, true) }, *self.get(*at), self.thin(*value));
                let c = compare.map_or([0; LANES], |c| self.thin(c));
                let mut old = [0; LANES];
                lanes(writes).for_each(|i| old[i] = areas[i].word(at[i], 0).map_or(0, |w| change(*op, w, v[i], c[i])));
                self.put(to, live, |i| old[i].into());
            }
            Op::Sample { view, sampler, at, lod, least, offset, compare } => unsafe { self.sample(inst, live, 0, (view, sampler), at, lod, *least, 0, *offset, *compare) },
            Op::Gather { view, sampler, at, channel, offset, compare } => unsafe { self.sample(inst, live, 1, (view, sampler), at, &Lod::Auto, None, *channel, *offset, *compare) },
            Op::LodOf { view, sampler, at, slopes } => {
                let lod = slopes.map_or(Lod::Auto, |[x, y]| Lod::Gradient(x, y));
                unsafe { self.sample(inst, live, 2, (view, sampler), at, &lod, None, 0, [0; 3], None) }
            }
            Op::Fetch { view, at, lod, sample } => {
                let (view, at, lod, sample) = (unsafe { self.slots(view) }, self.thin4(at), self.thin(*lod), self.thin(*sample));
                let mut out = [[0; LANES]; 4];
                unsafe { ((*self.call.help).fetch)(self.call, &view, at.as_ptr(), &lod, &sample, live, out.as_mut_ptr()) };
                self.four(inst, live, &out);
            }
            Op::Write { view, at, values } => {
                if writes != 0 {
                    let (view, at, values) = (unsafe { self.slots(view) }, self.thin4(at), self.thin4(values));
                    unsafe { ((*self.call.help).write)(self.call, &view, at.as_ptr(), values.as_ptr(), writes) };
                }
            }
            Op::AtomicTexel { op, view, at, value, compare } if of(*value) == Type::I64 => {
                let mut out = [0; LANES];
                if writes != 0 {
                    let (view, at, value) = (unsafe { self.slots(view) }, self.thin4(at), self.get(*value));
                    let compare = compare.map_or([0; LANES], |c| *self.get(c));
                    let wide = |v: &Wide| ptr::from_ref(v).cast::<Lanes>();
                    unsafe { ((*self.call.help).atomic)(self.call, &view, *op as u32 | 256, at.as_ptr(), wide(value), wide(&compare), writes, (&raw mut out).cast()) };
                }
                self.put(to, live, |i| if writes >> i & 1 == 1 { out[i] } else { 0 });
            }
            Op::AtomicTexel { op, view, at, value, compare } => {
                let mut out = [[0; LANES]; 4];
                if writes != 0 {
                    let (view, at, value) = (unsafe { self.slots(view) }, self.thin4(at), self.thin(*value));
                    let compare = compare.map_or([0; LANES], |c| self.thin(c));
                    unsafe { ((*self.call.help).atomic)(self.call, &view, *op as u32, at.as_ptr(), &value, &compare, writes, out.as_mut_ptr()) };
                }
                self.put(to, live, |i| if writes >> i & 1 == 1 { out[0][i].into() } else { 0 });
            }
            Op::Counter { view, add } => {
                let slots = unsafe { self.slots(view) };
                let mut got = [0; LANES];
                for i in lanes(writes) {
                    let v = unsafe { self.view(slots[i]) };
                    if v.dimension != DIMENSION_BUFFER || v.write == 0 || v.counter == 0 {
                        continue;
                    }
                    // SAFETY: the counter is a word of memory the view names.
                    let w = unsafe { AtomicU32::from_ptr(v.counter as *mut u32) };
                    got[i] = if *add { w.fetch_add(1, Ordering::Relaxed) } else { w.fetch_sub(1, Ordering::Relaxed).wrapping_sub(1) };
                }
                self.put(to, live, |i| got[i].into());
            }
            Op::Size { view, lod } => {
                let (view, lod) = (unsafe { self.slots(view) }, self.thin(*lod));
                let mut out = [[0; LANES]; 4];
                unsafe { ((*self.call.help).size)(self.call, &view, &lod, live, out.as_mut_ptr()) };
                self.four(inst, live, &out);
            }
            Op::Slope { y, fine, value } => {
                let v = *self.get(*value);
                let across = if *y { 2 } else { 1 };
                self.put(to, live, |i| {
                    let first = if *fine { i & !across } else { i & !3 };
                    arith::binary(Bin::Sub, Type::F32, v[first | across], v[first])
                });
            }
            Op::Barrier { group, memory } => {
                if *memory {
                    fence(Ordering::SeqCst);
                }
                if *group {
                    unsafe { ((*self.call.help).barrier)(self.call) };
                }
            }
            Op::Discard(on) => self.call.killed |= writes & self.mask(*on),
            Op::If { .. } | Op::Loop(_) | Op::Break | Op::Continue | Op::Return => unreachable!("block() does these"),
        }
    }
}
