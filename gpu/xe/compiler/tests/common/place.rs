//! What a scene's shader finds: views at root 0 and 3, samplers at root 1, and
//! addresses wherever it looks for them.

use super::textures::{Kind, SMOOTH, SUM};
use super::{thread, zero};
use opos_shader::run::{Call, Help, Lanes, Program, SampleHow, SoftView};
use opos_shader::{Op, Place as Heap, Shader, Type};
use std::cell::RefCell;

const VIEWS: usize = 128; // 64: the second table
const WORDS: usize = 4096; // of a buffer, of which there are three
const BYTES: u64 = 4 * WORDS as u64;

pub struct Place {
    inputs: Vec<Lanes>,
    system: Vec<Lanes>,
    root: [u32; opos_gputypes::ROOT_WORDS],
    views: Vec<SoftView>,
    memory: Vec<u32>,
    shared: Vec<u32>,
    outputs: Vec<Lanes>,
    scratch: usize,
    /// The root words that hold an address.
    pub addresses: Vec<(usize, u64)>,
}

/// What a run left behind, without what discarded lanes gave.
#[derive(Debug)]
pub struct Left {
    pub killed: u32,
    pub words: Vec<u32>, // outputs, memory, the group's memory
    pub written: u32,
}

/// Whether a shader could be written for textures of this kind: it asks for no
/// coordinate that they do not have.
pub fn fits(kind: Kind, s: &Shader) -> bool {
    s.blocks.iter().flatten().all(|i| match &i.op {
        Op::Sample { at, .. } | Op::Gather { at, .. } | Op::LodOf { at, .. } | Op::Fetch { at, .. } | Op::Write { at, .. } | Op::AtomicTexel { at, .. } => {
            let none = |k: usize| zero(s, at[k]);
            match kind.dimension {
                1 => none(1) && none(2) && none(3),
                2 => none(1) && none(2),
                3 => none(2),
                4 => none(3),
                _ => !none(2),
            }
        }
        _ => true,
    })
}

impl Place {
    /// `seed` changes what is in memory and in the inputs.
    pub fn new(s: &Shader, seed: u32) -> Place {
        let memory: Vec<u32> = (0..3 * WORDS as u32).map(|i| (i + seed) % 7).collect();
        let start = memory.as_ptr().expose_provenance() as u64;
        let of = |k: usize| start + k as u64 * BYTES;
        let mut root = [3 + seed; opos_gputypes::ROOT_WORDS];
        (root[0], root[1], root[3]) = (0, 0, 64);
        let mut addresses = Vec::new();
        for i in s.blocks.iter().flatten() {
            if let Op::RootWord(n) = i.op
                && s.values[i.first.0 as usize] == Type::F32
            {
                root[n as usize] = (0.3 + (n * 5 % 8) as f32 / 8.0 + seed as f32 / 4.0).to_bits();
            }
        }
        for op in s.blocks.iter().flatten().map(|i| &i.op) {
            if let Op::Load { from: Heap::Root(n), .. } | Op::Store { to: Heap::Root(n), .. } | Op::Atomic { on: Heap::Root(n), .. } = op {
                let (n, k) = (*n as usize, 1 + *n as usize / 2 % 2);
                (root[n], root[n + 1]) = (of(k) as u32, (of(k) >> 32) as u32);
                addresses.push((n, BYTES));
            }
        }
        let view = SoftView { base: start, layer: 0, width: BYTES as u32, height: 0, depth: 0, format: 0, dimension: 1, samples: 0, first_mip: 0, mips: 0, swizzle: 0, first_layer: 0, layers: 0, stride: 16, write: 1, texture_mips: 0, counter: of(3) - 4 };
        let number = |k: usize, i: usize| (((k * 3 + i) as u32 + seed) as f32 / 40.0).to_bits();
        let mut system: Vec<Lanes> = (0..opos_shader::SYSTEM_VALUES)
            .map(|k| {
                core::array::from_fn(|i| match k {
                    2 => ((i & 1 | i >> 1 & 2) as f32 + 0.5).to_bits(),
                    3 => ((i >> 1 & 1) as f32 + 0.5).to_bits(),
                    4 | 5 => 1f32.to_bits(),
                    6 => 0u32.wrapping_sub(seed & 1),
                    8 => 0xf,
                    10..13 => 1 + seed,
                    _ => i as u32,
                })
            })
            .collect();
        let mut inputs: Vec<Lanes> = (0..4 * s.inputs.len()).map(|k| core::array::from_fn(|i| number(k, i))).collect();
        thread::tame(s, &mut inputs, &mut system);
        Place { inputs, system, root, views: vec![view; VIEWS], memory, shared: vec![0; s.shared as usize / 4 + 1], outputs: vec![[0; 8]; 4 * s.outputs.len()], scratch: 2 * s.scratch as usize + 8, addresses }
    }

    /// The views the shader asks for texels, from now on of one kind.
    pub fn textures(&mut self, program: &dyn Program, kind: Kind) {
        ASKED.take();
        let first = (self.memory.clone(), self.shared.clone());
        self.call(program, &ASK, 0xff, 0);
        self.back(first);
        for view in ASKED.take() {
            (self.views[view as usize].dimension, self.views[view as usize].samples) = (kind.dimension, kind.samples);
        }
    }

    fn back(&mut self, (memory, shared): (Vec<u32>, Vec<u32>)) {
        // Not another place: the addresses stay.
        self.memory.copy_from_slice(&memory);
        self.shared = shared;
        self.outputs.fill([0; 8]);
    }

    fn call(&mut self, program: &dyn Program, help: &'static Help, live: u32, helpers: u32) -> u32 {
        let mut scratch = vec![0u32; self.scratch];
        let mut call = Call {
            live,
            helpers,
            killed: 0,
            reserved: 0,
            inputs: self.inputs.as_ptr(),
            outputs: self.outputs.as_mut_ptr(),
            system: self.system.as_ptr(),
            root: self.root.as_ptr(),
            views: self.views.as_ptr().cast(),
            samplers: core::ptr::null(),
            shared: self.shared.as_mut_ptr().cast(),
            scratch: scratch.as_mut_ptr().cast(),
            ..Call::new(help)
        };
        // SAFETY: everything the shader looks at is there.
        unsafe { program.run(&mut call) };
        call.killed
    }

    /// Runs from the same memory each time.
    pub fn run(&mut self, program: &dyn Program, live: u32, helpers: u32) -> Left {
        let first = (self.memory.clone(), self.shared.clone());
        SUM.set(0);
        let killed = self.call(program, &SMOOTH, live, helpers) & live & !helpers;
        let counts = live & !helpers & !killed;
        for o in &mut self.outputs {
            (0..8).filter(|i| counts >> i & 1 == 0).for_each(|i| o[i] = 0);
        }
        let words = [self.outputs.concat(), self.memory.clone(), self.shared.clone()].concat();
        self.back(first);
        Left { killed, words, written: SUM.get() }
    }
}

thread_local! {
    static ASKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

type L = *const Lanes;

unsafe fn asked(view: L, live: u32, out: *mut Lanes) {
    // SAFETY: as `Help` says, for all of these.
    unsafe {
        ASKED.with_borrow_mut(|a| a.extend((0..8).filter(|i| live >> i & 1 == 1).map(|i| (*view)[i])));
        if !out.is_null() {
            (0..4).for_each(|k| *out.add(k) = [0; 8]);
        }
    }
}

unsafe extern "C" fn sample(_: *const Call, view: L, _: L, _: *const SampleHow, _: L, _: L, _: L, live: u32, out: *mut Lanes) {
    unsafe { asked(view, live, out) };
}

unsafe extern "C" fn fetch(_: *const Call, view: L, _: L, _: L, _: L, live: u32, out: *mut Lanes) {
    unsafe { asked(view, live, out) };
}

unsafe extern "C" fn write(_: *const Call, view: L, _: L, _: L, live: u32) {
    unsafe { asked(view, live, core::ptr::null_mut()) };
}

unsafe extern "C" fn atomic(_: *const Call, view: L, _: u32, _: L, _: L, _: L, live: u32, out: *mut Lanes) {
    unsafe {
        asked(view, live, core::ptr::null_mut());
        *out = [0; 8];
    }
}

unsafe extern "C" fn size(_: *const Call, _: L, _: L, _: u32, out: *mut Lanes) {
    unsafe { (0..4).for_each(|k| *out.add(k) = [4; 8]) };
}

unsafe extern "C" fn barrier(_: *const Call) {}

/// Notes which views are asked for texels.
static ASK: Help = Help { sample, fetch, write, atomic, size, barrier, ..opos_shader::run::REFUSED };
