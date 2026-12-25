//! Small shaders, written by hand.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::*;

struct Asm(Shader);

impl Asm {
    fn new(stage: Stage) -> Asm {
        Asm(Shader { stage, values: Vec::new(), vars: Vec::new(), blocks: vec![Vec::new()], inputs: Vec::new(), outputs: Vec::new(), group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None })
    }

    fn op(&mut self, count: u8, kind: Type, op: Op) -> Value {
        // The form's rule: an instruction that makes no value names 0.
        let first = Value(if count == 0 { 0 } else { self.0.values.len() as u32 });
        self.0.values.extend((0..count).map(|_| kind));
        self.0.blocks[0].push(Inst { first, count, op });
        first
    }

    fn int(&mut self, v: u32) -> Value {
        self.op(1, Type::I32, Op::Const(Type::I32, v.into()))
    }

    fn float(&mut self, v: f32) -> Value {
        self.op(1, Type::F32, Op::Const(Type::F32, v.to_bits().into()))
    }

    fn done(self) -> Arc<Shader> {
        Arc::new(self.0)
    }
}

const fn io(mask: u8, system: Option<Sys>) -> Io {
    Io { mask, kind: Interpolate::Smooth, system }
}

/// Reads a position at input 0 and an address in root words 0 and 1; gives
/// a position and two numbers at slot 1.
pub fn vertex() -> Arc<Shader> {
    let mut a = Asm::new(Stage::Vertex);
    a.0.inputs = vec![io(15, None)];
    a.0.outputs = vec![io(15, Some(Sys::Position)), io(3, None)];
    let zero = a.int(0);
    let scale = a.op(1, Type::I32, Op::Load { from: Place::Root(0), at: zero });
    let scale = a.op(1, Type::F32, Op::Convert(Conv::Bits, Type::F32, scale));
    for component in 0..4 {
        let v = a.op(1, Type::F32, Op::Input { slot: 0, component });
        let v = a.op(1, Type::F32, Op::Binary(Bin::Mul, v, scale));
        a.op(0, Type::F32, Op::Output { slot: 0, component, value: v });
        if component < 2 {
            a.op(0, Type::F32, Op::Output { slot: 1, component, value: v });
        }
    }
    a.done()
}

/// Samples view `root[2] + 1` with sampler `root[3]`; gives `outputs`
/// colours.
pub fn pixel(outputs: u32) -> Arc<Shader> {
    let mut a = Asm::new(Stage::Pixel);
    a.0.inputs = vec![io(0, None), io(3, None)];
    a.0.outputs = (0..outputs).map(|_| io(15, None)).collect();
    let (x, y) = (a.op(1, Type::F32, Op::Input { slot: 1, component: 0 }), a.op(1, Type::F32, Op::Input { slot: 1, component: 1 }));
    let (one, zero, none) = (a.int(1), a.int(0), a.float(0.0));
    let view = Bound { table: 2, index: one, varies: false };
    let sampler = Bound { table: 3, index: zero, varies: false };
    let color = a.op(4, Type::F32, Op::Sample { view, sampler, at: [x, y, none, none], lod: Lod::Auto, least: None, offset: [0; 3], compare: None });
    for slot in 0..outputs {
        for component in 0..4 {
            a.op(0, Type::F32, Op::Output { slot, component, value: Value(color.0 + component) });
        }
    }
    a.done()
}

/// Adds the root word 5 to a word of view `root[2]`.
pub fn compute(group: [u32; 3]) -> Arc<Shader> {
    let mut a = Asm::new(Stage::Compute);
    a.0.group = group;
    let zero = a.int(0);
    let add = a.op(1, Type::I32, Op::RootWord(5));
    let on = Place::View(Bound { table: 2, index: zero, varies: false });
    a.op(1, Type::I32, Op::Atomic { op: AtomicOp::Add, on, at: zero, value: add, compare: None });
    a.done()
}

/// Writes a word at the address in root words 0 and 1.
pub fn store() -> Arc<Shader> {
    let mut a = Asm::new(Stage::Compute);
    let zero = a.int(0);
    a.op(0, Type::I32, Op::Store { to: Place::Root(0), at: zero, values: [zero; 4], count: 1 });
    a.done()
}

/// Uses the root words from `word` on: as an address, a table or a word.
pub fn past_the_root(what: u32, word: u32) -> Arc<Shader> {
    let mut a = Asm::new(Stage::Compute);
    let zero = a.int(0);
    match what {
        0 => a.op(1, Type::I32, Op::Load { from: Place::Root(word), at: zero }),
        1 => a.op(1, Type::I32, Op::Load { from: Place::View(Bound { table: word, index: zero, varies: false }), at: zero }),
        _ => a.op(1, Type::I32, Op::RootWord(word)),
    };
    a.done()
}

pub fn with(shader: &Arc<Shader>, change: impl FnOnce(&mut Shader)) -> Arc<Shader> {
    let mut s = (**shader).clone();
    change(&mut s);
    Arc::new(s)
}
