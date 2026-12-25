//! A plain interpreter of the form, for what the back ends lack until piece
//! 108: waves, 64-bit atomics, least mips and the number of samples. Compute
//! only; a whole group is one wave, so that a barrier has nothing to do.
//! Textures are read by the functions that the software GPU has for them.

use super::{World, address};
use opos_gputypes::front::Front;
use opos_gputypes::shader::*;
use opos_gputypes::{Format, ViewDesc};
use opos_shader::arith;
use opos_shader::run::{Call, LANES, Lanes, SampleHow};
use opos_texture::HELP;

struct Group<'a> {
    shader: &'a Shader,
    world: &'a World,
    root: &'a [u32],
    call: &'a Call,
    lanes: usize,
    group: [u32; 3],
    values: Vec<Vec<u64>>,
    vars: Vec<Vec<u64>>,
    shared: Vec<u8>,
    scratch: Vec<Vec<u8>>,
}

/// Whether this knows all that a shader does.
pub fn can(shader: &Shader) -> bool {
    use Op::*;
    let more = |op: &Op| matches!(op, Gather { .. } | Write { .. } | Counter { .. } | LodOf { .. });
    shader.stage == Stage::Compute && !shader.blocks.iter().flatten().any(|i| more(&i.op))
}

/// Which lanes go on: a bit each.
#[derive(Clone, Copy)]
struct Flow {
    on: u64,
    again: u64,
    left: u64,
}

pub fn dispatch(world: &World, front: &Front, [x, y, z]: [u32; 3]) {
    let (root, _data) = world.root(&front.data);
    let (views, samplers) = world.heaps();
    // SAFETY: all numbers and pointers, for which zeros are fine.
    let call = Call { root: root.as_ptr(), views: views.address() as *const u8, samplers: samplers.address() as *const u8, help: &HELP, ..unsafe { std::mem::zeroed() } };
    let lanes = front.shader.group.iter().product::<u32>() as usize;
    assert!(lanes <= 64);
    for n in 0..x * y * z {
        let mut g = Group {
            shader: &front.shader,
            world,
            root: &root,
            call: &call,
            lanes,
            group: [n % x, n / x % y, n / x / y],
            values: vec![Vec::new(); front.shader.values.len()],
            vars: vec![vec![0; lanes]; front.shader.vars.len()],
            shared: vec![0; front.shader.shared as usize],
            scratch: vec![vec![0; front.shader.scratch as usize]; lanes],
        };
        let mut flow = Flow { on: !0 >> (64 - lanes), again: 0, left: 0 };
        g.block(0, &mut flow);
    }
}

/// `size` bytes at an address, or in nothing.
type Spot = Option<*mut u8>;

impl Group<'_> {
    fn block(&mut self, block: usize, flow: &mut Flow) {
        for inst in &self.shader.blocks[block] {
            if flow.on == 0 {
                return;
            }
            self.inst(inst, flow);
        }
    }

    fn each(&self, on: u64) -> impl Iterator<Item = usize> + use<> {
        (0..self.lanes).filter(move |l| on >> l & 1 != 0)
    }

    fn of(&self, v: Value, lane: usize) -> u64 {
        self.values[v.0 as usize][lane]
    }

    fn mask(&self, v: Value, on: u64) -> u64 {
        self.each(on).map(|l| (self.of(v, l) & 1) << l).sum()
    }

    fn local(&self, lane: usize) -> [u32; 3] {
        let ([x, y, _], n) = (self.shader.group, lane as u32);
        [n % x, n / x % y, n / x / y]
    }

    /// The view that a lane takes, and how large its elements are.
    fn view(&self, b: Bound, lane: usize) -> &ViewDesc {
        &self.world.views[self.root[b.table as usize].wrapping_add(self.of(b.index, lane) as u32) as usize]
    }

    fn spot(&mut self, place: Place, at: u64, size: u64, lane: usize) -> Spot {
        let at = at & !3;
        let inside = |memory: &mut [u8]| (at + size <= memory.len() as u64).then(|| memory[at as usize..].as_mut_ptr());
        match place {
            Place::Shared => inside(&mut self.shared),
            Place::Scratch => inside(&mut self.scratch[lane]),
            Place::Root(n) => Some((u64::from(self.root[n as usize]) | u64::from(self.root[n as usize + 1]) << 32).wrapping_add(at) as *mut u8),
            Place::View(b) => match self.view(b, lane) {
                ViewDesc::Buffer { buffer, .. } if at + size <= buffer.size => Some((address(buffer) + at) as *mut u8),
                _ => None,
            },
        }
    }

    /// A texel of a texture or typed buffer.
    fn texel(&self, b: Bound, at: [u64; 4], lane: usize) -> Spot {
        let step = |f: Format| u64::from(opos_texture::bytes(f));
        match self.view(b, lane) {
            ViewDesc::Buffer { buffer, format, .. } => {
                let at = at[0] * step(*format);
                (at + step(*format) <= buffer.size).then_some((address(buffer) + at) as *mut u8)
            }
            ViewDesc::Texture { texture: t, .. } => {
                let (d, mip) = (&t.desc, t.layout.mips[0]);
                let inside = at[0] < d.width.into() && at[1] < d.height.into() && at[2] < d.depth.into() && at[3] < d.layers.into();
                let at = t.memory.address + t.offset + at[3] * t.layout.layer + mip.offset + at[2] * mip.slice + at[1] * u64::from(mip.row) + at[0] * step(d.format);
                inside.then_some(at as *mut u8)
            }
            ViewDesc::Null(_) => None,
        }
    }

    fn load(spot: Spot, size: usize) -> u64 {
        let mut bytes = [0; 8];
        if let Some(p) = spot {
            // SAFETY: `spot` looked at the bounds, or the shader vouches for them.
            unsafe { p.copy_to_nonoverlapping(bytes.as_mut_ptr(), size) };
        }
        u64::from_le_bytes(bytes)
    }

    fn store(spot: Spot, size: usize, v: u64) {
        if let Some(p) = spot {
            // SAFETY: as above.
            unsafe { p.copy_from_nonoverlapping(v.to_le_bytes().as_ptr(), size) };
        }
    }

    fn atomic(&self, op: AtomicOp, t: Type, spot: Spot, value: u64, compare: Option<u64>) -> u64 {
        let size = if t == Type::I64 { 8 } else { 4 };
        let old = Self::load(spot, size);
        let bin = |op| arith::binary(op, t, old, value);
        let new = match op {
            AtomicOp::Add => bin(Bin::Add),
            AtomicOp::And => bin(Bin::And),
            AtomicOp::Or => bin(Bin::Or),
            AtomicOp::Xor => bin(Bin::Xor),
            AtomicOp::Min => bin(Bin::Min),
            AtomicOp::Max => bin(Bin::Max),
            AtomicOp::MinU => bin(Bin::MinU),
            AtomicOp::MaxU => bin(Bin::MaxU),
            AtomicOp::Swap => value,
            AtomicOp::CompareSwap => if compare == Some(old) { value } else { old },
        };
        Self::store(spot, size, new);
        old
    }

    /// A lane's entry of a heap, and other values of it, as the functions of
    /// the software GPU take them: in the first of eight lanes.
    fn entry(&self, b: Bound, lane: usize) -> Lanes {
        [self.root[b.table as usize].wrapping_add(self.of(b.index, lane) as u32); LANES]
    }

    fn words<const N: usize>(&self, of: [Value; N], lane: usize) -> [Lanes; N] {
        of.map(|v| [self.of(v, lane) as u32; LANES])
    }

    /// What `op` reads of a texture.
    fn texture(&self, op: &Op, lane: usize) -> [u32; 4] {
        let mut out: [Lanes; 4] = [[0; LANES]; 4];
        let to = out.as_mut_ptr();
        match op {
            Op::Sample { view, sampler, at, lod, least, offset, compare } => {
                let (view, sampler, at) = (self.entry(*view, lane), self.entry(*sampler, lane), self.words(*at, lane));
                let compare = compare.map(|c| self.words([c], lane));
                let (mut how, mut steps) = match lod {
                    Lod::Exact(at) => (2, self.words([*at; 6], lane)),
                    Lod::Gradient(x, y) => (3, self.words([x[0], x[1], x[2], y[0], y[1], y[2]], lane)),
                    _ => panic!("a mip that only pixels find"),
                };
                let sample = |kind, steps: &[Lanes; 6], compare: *const Lanes| {
                    let how = SampleHow { kind, channel: 0, offset: offset.map(i32::from), reserved: 0 };
                    // SAFETY: the heaps live as long as the group; the rest is here.
                    unsafe { (HELP.sample)(self.call, &view, &sampler, &how, at.as_ptr(), steps.as_ptr(), compare, 1, to) };
                };
                if let Some(least) = least {
                    // The mip first, then the sample at no smaller one.
                    sample(how << 8 | 2, &steps, std::ptr::null());
                    // SAFETY: `to` has four.
                    let mip = f32::from_bits(unsafe { (*to.add(1))[0] }).max(f32::from_bits(self.of(*least, lane) as u32));
                    (how, steps) = (2, [[mip.to_bits(); LANES]; 6]);
                }
                sample(how << 8, &steps, compare.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()));
            }
            Op::Fetch { view, at, lod, sample } => {
                let (view, at, [lod, sample]) = (self.entry(*view, lane), self.words(*at, lane), self.words([*lod, *sample], lane));
                // SAFETY: as above.
                unsafe { (HELP.fetch)(self.call, &view, at.as_ptr(), &lod, &sample, 1, to) };
            }
            Op::Size { view, lod } => {
                let (view, [lod]) = (self.entry(*view, lane), self.words([*lod], lane));
                // SAFETY: as above.
                unsafe { (HELP.size)(self.call, &view, &lod, 1, to) };
            }
            _ => unreachable!(),
        }
        out.map(|v| v[0])
    }

    fn inst(&mut self, inst: &Inst, flow: &mut Flow) {
        let (s, on) = (self.shader, flow.on);
        let type_of = |v: Value| s.values[v.0 as usize];
        let mut out: Vec<Vec<u64>> = vec![vec![0; self.lanes]; inst.count.into()];
        // One value from each lane's own.
        let mut one = |this: &Self, f: &dyn Fn(usize) -> u64| this.each(on).for_each(|l| out[0][l] = f(l));
        match &inst.op {
            Op::Const(_, v) => one(self, &|_| *v),
            Op::Unary(op, a) => one(self, &|l| arith::unary(*op, type_of(*a), self.of(*a, l))),
            Op::Binary(op, a, b) => one(self, &|l| arith::binary(*op, type_of(*a), self.of(*a, l), self.of(*b, l))),
            Op::Ternary(op, a, b, c) => one(self, &|l| arith::ternary(*op, type_of(*a), self.of(*a, l), self.of(*b, l), self.of(*c, l))),
            Op::Compare(op, a, b) => one(self, &|l| arith::compare(*op, type_of(*a), self.of(*a, l), self.of(*b, l)).into()),
            Op::Select(on, a, b) => one(self, &|l| if self.of(*on, l) != 0 { self.of(*a, l) } else { self.of(*b, l) }),
            Op::Convert(c, to, a) => one(self, &|l| arith::convert(*c, type_of(*a), *to, self.of(*a, l))),
            Op::RootWord(n) => one(self, &|_| self.root[*n as usize].into()),
            Op::Get(v) => one(self, &|l| self.vars[v.0 as usize][l]),
            Op::System(v) => one(self, &|l| {
                use SysValue::*;
                u64::from(match v {
                    GroupX => self.group[0],
                    GroupY => self.group[1],
                    GroupZ => self.group[2],
                    LocalX => self.local(l)[0],
                    LocalY => self.local(l)[1],
                    LocalZ => self.local(l)[2],
                    LaneIndex => l as u32,
                    LaneCount => self.lanes as u32,
                    LaneAlive => 1,
                    _ => panic!("{v:?} of a compute shader"),
                })
            }),
            Op::Ballot(v) => {
                let ballot = self.mask(*v, on);
                assert!(self.lanes <= 32);
                one(self, &|_| ballot);
            }
            Op::ReadLane { value, lane } => one(self, &|l| {
                let from = self.of(*lane, l) as usize;
                if from < self.lanes && on >> from & 1 != 0 { self.of(*value, from) } else { 0 }
            }),
            Op::Set(v, a) => self.each(on).for_each(|l| self.vars[v.0 as usize][l] = self.values[a.0 as usize][l]),
            Op::Load { from, at } => {
                for l in self.each(on) {
                    for (k, out) in out.iter_mut().enumerate() {
                        let at = self.of(*at, l) as u32;
                        out[l] = Self::load(self.spot(*from, u64::from(at) + 4 * k as u64, 4, l), 4);
                    }
                }
            }
            Op::Store { to, at, values, count } => {
                for l in self.each(on) {
                    for (k, v) in values[..usize::from(*count)].iter().enumerate() {
                        let (at, v) = (self.of(*at, l) as u32, self.of(*v, l));
                        Self::store(self.spot(*to, u64::from(at) + 4 * k as u64, 4, l), 4, v);
                    }
                }
            }
            Op::Atomic { op, on: place, at, value, compare } => {
                let t = type_of(*value);
                for l in self.each(on) {
                    let spot = self.spot(*place, u64::from(self.of(*at, l) as u32), if t == Type::I64 { 8 } else { 4 }, l);
                    out[0][l] = self.atomic(*op, t, spot, self.of(*value, l), compare.map(|c| self.of(c, l)));
                }
            }
            Op::AtomicTexel { op, view, at, value, compare } => {
                for l in self.each(on) {
                    let spot = self.texel(*view, at.map(|c| self.of(c, l)), l);
                    out[0][l] = self.atomic(*op, type_of(*value), spot, self.of(*value, l), compare.map(|c| self.of(c, l)));
                }
            }
            Op::Sample { .. } | Op::Fetch { .. } | Op::Size { .. } => {
                for l in self.each(on) {
                    let got = self.texture(&inst.op, l);
                    out.iter_mut().zip(got).for_each(|(out, v)| out[l] = v.into());
                }
            }
            Op::Samples { view: Some(view) } => one(self, &|l| if let ViewDesc::Texture { texture, .. } = self.view(*view, l) { texture.desc.samples.into() } else { 0 }),
            Op::Barrier { .. } => {}
            Op::If { on: which, then, other } => {
                let yes = self.mask(*which, on);
                let mut end = Flow { on: 0, ..*flow };
                for (lanes, block) in [(on & yes, Some(then)), (on & !yes, other.as_ref())] {
                    let mut inner = Flow { on: lanes, again: 0, left: 0 };
                    if let Some(block) = block {
                        self.block(block.0 as usize, &mut inner);
                    }
                    end.on |= inner.on;
                    end.again |= inner.again;
                    end.left |= inner.left;
                }
                *flow = end;
            }
            Op::Loop(body) => {
                let mut inner = *flow;
                let mut left = 0;
                while inner.on != 0 {
                    inner.again = 0;
                    inner.left = 0;
                    self.block(body.0 as usize, &mut inner);
                    left |= inner.left;
                    inner.on |= inner.again;
                }
                flow.on = left;
            }
            Op::Break => {
                flow.left |= flow.on;
                flow.on = 0;
            }
            Op::Continue => {
                flow.again |= flow.on;
                flow.on = 0;
            }
            Op::Return => flow.on = 0,
            other => panic!("{other:?} is not written here"),
        }
        for (k, v) in out.into_iter().enumerate() {
            // Lanes that do not run keep nothing worth reading.
            self.values[inst.first.0 as usize + k] = v;
        }
    }
}
