//! What kinds of operations there are, as far as moving and dropping them goes.

use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

/// What operations write and others read, as bits.
pub const MEMORY: u8 = 1; // behind views and addresses
pub const SHARED: u8 = 2;
pub const SCRATCH: u8 = 4;
pub const ALIVE: u8 = 8; // which lanes are discarded
pub const KINDS: usize = 4;

fn place(p: &Place) -> u8 {
    match p {
        Place::View(_) | Place::Root(_) => MEMORY,
        Place::Shared => SHARED,
        Place::Scratch => SCRATCH,
    }
}

/// What `op` may change.
pub fn writes(op: &Op) -> u8 {
    match op {
        Op::Store { to: p, .. } | Op::Atomic { on: p, .. } => place(p),
        Op::Write { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } => MEMORY,
        Op::Barrier { .. } => MEMORY | SHARED, // what others wrote is seen now
        Op::Discard(_) => ALIVE,
        _ => 0,
    }
}

/// What `op`'s results depend on besides its operands.
pub fn reads(op: &Op) -> u8 {
    match op {
        Op::Load { from, .. } => place(from),
        Op::Sample { .. } | Op::Gather { .. } | Op::Fetch { .. } => MEMORY,
        Op::System(SysValue::LaneAlive) => ALIVE,
        _ => 0,
    }
}

/// Whether nobody notices when it does not run, and its results are those of an
/// equal one before it. Not so of Ballot and ReadLane, whose results are made of
/// all lanes that run them: those before may have been more.
pub fn pure(op: &Op) -> bool {
    writes(op) == 0 && !matches!(op, Op::Ballot(_) | Op::ReadLane { .. } | Op::Emit(_) | Op::Cut(_) | Op::Output { .. } | Op::Set(..) | Op::If { .. } | Op::Loop(_) | Op::Break | Op::Continue | Op::Return)
}

/// Whether it costs about as much as an addition, and may run for lanes that
/// did not ask for it: so nothing that looks at other lanes.
pub fn light(s: &Shader, op: &Op) -> bool {
    let narrow = |v: &Value| !matches!(s.values[v.0 as usize], Type::I64 | Type::F64);
    match op {
        Op::Const(..) | Op::Input { .. } | Op::System(_) | Op::RootWord(_) | Op::Get(_) | Op::Select(..) => true,
        Op::Unary(op, a) => narrow(a) && !matches!(op, Un::Sqrt | Un::Rsqrt | Un::Rcp | Un::Exp2 | Un::Log2 | Un::Sin | Un::Cos),
        Op::Binary(op, a, _) => narrow(a) && !matches!(op, Bin::Div | Bin::DivU | Bin::Rem | Bin::RemU),
        Op::Ternary(_, a, ..) | Op::Compare(_, a, _) => narrow(a),
        Op::Convert(_, to, a) => narrow(a) && !matches!(to, Type::I64 | Type::F64),
        _ => false,
    }
}

/// By block: the variables set in it and in those inside, in order, and what
/// is written there ([`writes`]).
pub fn effects(s: &Shader) -> Vec<(Vec<Var>, u8)> {
    fn block(s: &Shader, b: Block, all: &mut [(Vec<Var>, u8)]) {
        let (mut sets, mut wrote) = (Vec::new(), 0);
        for i in &s.blocks[b.0 as usize] {
            wrote |= writes(&i.op);
            if let Op::Set(v, _) = i.op {
                sets.push(v);
            }
            for inner in blocks(&i.op) {
                block(s, inner, all);
                let (more, too) = &all[inner.0 as usize];
                sets.extend_from_slice(more);
                wrote |= too;
            }
        }
        sets.sort_unstable_by_key(|v| v.0);
        sets.dedup();
        all[b.0 as usize] = (sets, wrote);
    }
    let mut all = vec![(Vec::new(), 0); s.blocks.len()];
    block(s, Block(0), &mut all);
    all
}

/// The values an instruction makes.
pub fn made(i: &Inst) -> impl Iterator<Item = Value> + use<> {
    (i.first.0..i.first.0 + u32::from(i.count)).map(Value)
}

/// A set of small numbers.
#[derive(Clone, PartialEq, Default)]
pub struct Bits(Vec<u64>);

impl Bits {
    pub fn new(count: usize) -> Bits {
        Bits(vec![0; count.div_ceil(64)])
    }

    pub fn has(&self, i: u32) -> bool {
        self.0[i as usize / 64] >> (i % 64) & 1 == 1
    }

    pub fn put(&mut self, i: u32, on: bool) {
        let word = &mut self.0[i as usize / 64];
        *word = *word & !(1 << (i % 64)) | u64::from(on) << (i % 64);
    }

    /// Takes in what `other` has; whether that was new.
    pub fn join(&mut self, other: &Bits) -> bool {
        let mut new = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            new |= *b & !*a != 0;
            *a |= b;
        }
        new
    }
}
