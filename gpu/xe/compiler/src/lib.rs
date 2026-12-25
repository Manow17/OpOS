//! `opos-xe-compiler`: shaders as Xe-LP code for 8 and 16 lanes.
//!
//! The way of a shader, once `opos-shader-passes` has made it shorter:
//!
//! 1. `arrive.rs`: what its threads find in their registers.
//! 2. `select.rs` with `arith.rs`, `wide.rs`, `message.rs`, `memory.rs`,
//!    `texture.rs` and `leave.rs`: instructions over as many registers as it
//!    takes (`code.rs`).
//! 3. `registers.rs`: real registers, and the thread's memory where they do not
//!    suffice.
//! 4. `marks.rs`: which instruction waits for which; [`check`](check::check)
//!    proves it.
//!
//! What a thread is given and what it leaves is said at the head of
//! `arrive.rs` and in `leave.rs`.

#![no_std]

extern crate alloc;

mod arith;
mod arrive;
pub mod check;
mod code;
mod leave;
mod marks;
mod memory;
mod message;
mod registers;
mod select;
mod texture;
mod touch;
mod wide;

use alloc::vec::Vec;
use opos_gputypes::{Element, Error, ROOT_WORDS};
use opos_shader::*;
use opos_xe_isa::{Instr, encode};
use select::Select;

pub struct Key { pub stage: Stage, pub elements: Vec<Element>, pub inputs: Vec<u32>, pub targets: u8, pub samples: u32, pub dual: bool } // inputs: where a pixel shader finds each slot
pub struct Kernel {
    pub code: Vec<u8>, // all widths
    pub starts: [Option<Start>; 3], // for 8, 16 and 32 lanes
    pub scratch: u32, // bytes a thread
    pub shared: u32,
    pub barrier: bool,
    pub inputs: Vec<u32>, // slots read, in the order they arrive
    pub outputs: Vec<u32>, // slots written, in the order they leave
    pub root: Vec<u32>, // root words pushed into registers, in order; ROOT_VIEWS and ROOT_SAMPLERS are two more
    pub uses: u32, // USES_*
    pub barycentrics: u8, // 3DSTATE_WM's six bits, in its order: which sets arrive
    pub local_ids: bool, // a compute thread gets its lanes' X, Y, Z: three registers a set of 16 lanes, 16 bits each
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start { pub offset: u32, pub payload: u8 } // first instruction, first register after the header
pub const USES_KILL: u32 = 1;
pub const USES_DEPTH_OUT: u32 = 2;
pub const USES_COVERAGE_OUT: u32 = 4;
pub const USES_POSITION: u32 = 8;
pub const USES_SAMPLE_RATE: u32 = 16;
pub const USES_WRITES: u32 = 32; // side effects
pub const USES_DEPTH_IN: u32 = 64;
pub const USES_W_IN: u32 = 128;
pub const USES_COVERAGE_IN: u32 = 256;
pub const USES_VERTEX_ID: u32 = 512;
pub const USES_INSTANCE_ID: u32 = 1024;
pub const USES_PRIMITIVE_ID: u32 = 2048;

/// Where a device's 4 GiB for views and samplers begin. Shaders look into their
/// views' states there, so the back end has to put them there.
pub const HEAPS: u64 = 0x100_0000_0000;
/// Two words more than a shader's root has, for [`Kernel::root`]: how many views
/// from HEAPS on the bound heap of views begins, and how many samplers from
/// there on that of samplers.
pub const ROOT_VIEWS: u32 = ROOT_WORDS as u32;
pub const ROOT_SAMPLERS: u32 = ROOT_VIEWS + 1;
/// Two words of a buffer view's state in which the back end leaves the address
/// of its counter's page, 0 without a counter: the message for counters reaches
/// the first word of a page alone. The hardware looks at neither these nor the
/// next without an auxiliary surface.
pub const STATE_COUNTER: u32 = 10;
/// The word with the bytes of an element, or 1, in bits 17:6 and the counter's
/// place in its page, in words, in bits 27:18.
pub const STATE_ELEMENT: u32 = 12;

/// Empty instructions after a program: the hardware reads ahead.
const AHEAD: usize = 512;
/// A program begins at a multiple of this.
const ALIGNED: usize = 64;

/// A shader for one width, before its instructions are bytes.
pub struct Program {
    pub code: Vec<Instr>,
    pub kernel: Kernel, // `code` and `starts` still empty
    pub payload: u8,
}

/// How many samples have a z that is not the constant 0.
fn deep(s: &Shader) -> usize {
    let all = || s.blocks.iter().flatten();
    let zeros: Vec<Value> = all().filter(|i| matches!(i.op, Op::Const(Type::F32, bits) if (bits as u32) << 1 == 0)).map(|i| i.first).collect();
    all().filter(|i| matches!(&i.op, Op::Sample { at, .. } | Op::Gather { at, .. } | Op::LodOf { at, .. } if !zeros.contains(&at[2]))).count()
}

/// The shader made shorter, but for one that would lose the z of a sample by
/// it: with a constant 0 there a cube is taken for a flat texture.
fn shorter(shader: &Shader) -> Result<Shader, Error> {
    opos_shader::check(shader)?;
    opos_shader::plain(shader)?;
    let mut short = shader.clone();
    opos_shader_passes::optimize(&mut short);
    Ok(if deep(&short) == deep(shader) { short } else { shader.clone() })
}

/// Compiles for `lanes` lanes, 8 or 16.
pub fn program(shader: &Shader, key: &Key, lanes: u8) -> Result<Program, Error> {
    compile(&shorter(shader)?, key, lanes)
}

fn compile(shader: &Shader, key: &Key, lanes: u8) -> Result<Program, Error> {
    if key.stage != shader.stage {
        return Err(Error::Invalid("a shader of another stage"));
    }
    if shader.values.iter().chain(&shader.vars).any(|t| *t == Type::F64) || !matches!(lanes, 8 | 16) {
        return Err(Error::Unsupported);
    }
    let mut s = Select::run(shader, key, lanes)?;
    s.code.sweep();
    let own = (shader.scratch * u32::from(lanes)).div_ceil(32);
    let (labels, header) = (s.code.labels, s.came.header);
    let (lines, used) = registers::settle(s.code, header, own)?;
    let code = marks::mark(lines, labels);
    let barrier = select::has(shader, |op| matches!(op, Op::Barrier { group: true, .. })) && shader.stage == Stage::Compute;
    let kernel = Kernel {
        code: Vec::new(),
        starts: [None; 3],
        scratch: used * 32,
        shared: shader.shared,
        barrier,
        inputs: s.came.inputs,
        outputs: leave::handed(shader),
        root: s.came.root,
        uses: s.uses,
        barycentrics: s.came.barycentrics,
        local_ids: s.came.local_ids,
    };
    Ok(Program { code, kernel, payload: s.came.payload })
}

/// Compiles for 8 lanes and, but for vertices, which come eight at a time, for
/// 16. A shader too large for 16 has 8 alone.
pub fn compile_xe(shader: &Shader, key: &Key) -> Result<Kernel, Error> {
    let shader = &shorter(shader)?;
    let Program { code, mut kernel, payload } = compile(shader, key, 8)?;
    let mut all = alloc::vec![(0, code, payload)];
    if shader.stage != Stage::Vertex
        && let Ok(p) = compile(shader, key, 16)
    {
        kernel.scratch = kernel.scratch.max(p.kernel.scratch);
        all.push((1, p.code, p.payload));
    }
    for (width, code, payload) in all {
        check::check(&code).map_err(|w| Error::Shader(w.what))?;
        kernel.code.resize(kernel.code.len().next_multiple_of(ALIGNED), 0);
        kernel.starts[width] = Some(Start { offset: kernel.code.len() as u32, payload });
        for i in &code {
            kernel.code.extend(encode(i)?);
        }
    }
    kernel.code.resize(kernel.code.len() + AHEAD, 0);
    Ok(kernel)
}
