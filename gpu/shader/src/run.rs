//! Running a shader on eight lanes: how the software GPU calls the
//! interpreter and compiled code alike. Lanes 0 to 3 are one quad (top
//! left, top right, bottom left, bottom right), 4 to 7 the next.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::sync::atomic::AtomicU32;
use opos_gputypes::shader::Shader;

pub const LANES: usize = 8;
pub type Lanes = [u32; LANES]; // I32, F32 bits; Bool all ones or zero; 64-bit values take two

#[repr(C)]
pub struct Call {
    pub live: u32, // lanes that run; pixel shaders run the others of a live quad too
    pub helpers: u32, // of those, the ones whose writes and outputs do not count
    pub killed: u32, // out: lanes discarded
    pub reserved: u32,
    pub inputs: *const Lanes, // slot * 4 + component, interpolated already
    pub outputs: *mut Lanes, // slot * 4 + component
    pub system: *const Lanes, // by SysValue
    pub root: *const u32,
    pub views: *const u8,
    pub samplers: *const u8,
    pub shared: *mut u8,
    pub scratch: *mut u8, // lane by lane, Shader::scratch bytes each
    pub help: *const Help,
    pub vertices: *const Lanes, // Op::InputOf: (vertex * inputs.len() + slot) * 4 + component
    pub points: *const Lanes, // Op::PointOf: the same over Shape's `points`
    pub primitive: *const c_void, // whoever runs it: for `emit` and `at`
    pub stop: *const AtomicU32, // not 0: every loop ends at its next turn
}

/// `Call::stop` of who never stops a shader.
pub static NEVER: AtomicU32 = AtomicU32::new(0);

impl Call {
    /// A call of all eight lanes that names nothing but its help.
    pub const fn new(help: *const Help) -> Call {
        use core::ptr::{null, null_mut};
        Call { live: 0xff, helpers: 0, killed: 0, reserved: 0, inputs: null(), outputs: null_mut(), system: null(), root: null(), views: null(), samplers: null(), shared: null_mut(), scratch: null_mut(), help, vertices: null(), points: null(), primitive: null(), stop: &NEVER }
    }
}

/// What compiled code calls. `at`, `out` and the like have four Lanes.
/// `atomic`: `op` is AtomicOp's number, plus 256 for 64 bits; `value`,
/// `compare` and `out` are then `[u64; LANES]`.
#[repr(C)]
pub struct Help {
    pub sample: unsafe extern "C" fn(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub fetch: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes),
    pub write: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32),
    pub atomic: unsafe extern "C" fn(call: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub size: unsafe extern "C" fn(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes),
    pub barrier: unsafe extern "C" fn(call: *const Call),
    /// The outputs as they are become a vertex of `stream`, or its strip ends.
    pub emit: unsafe extern "C" fn(call: *const Call, stream: u32, cut: u32, live: u32),
    /// Op::InputAt; how: 0 centroid, 1 sample `x`, 2 offset `x`, `y`, 3 vertex `x`.
    pub at: unsafe extern "C" fn(call: *const Call, slot: u32, component: u32, how: u32, x: *const Lanes, y: *const Lanes, live: u32, out: *mut Lanes),
    /// Op::Samples; view null: the targets'.
    pub samples: unsafe extern "C" fn(call: *const Call, view: *const Lanes, live: u32, out: *mut Lanes),
}

/// Help for shaders that need none: each function ends the program.
/// `plain` keeps shaders away that ask for what nobody gives yet.
pub const REFUSED: Help = {
    unsafe extern "C" fn sample(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const SampleHow, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller does not sample") }
    unsafe extern "C" fn fetch(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller does not fetch") }
    unsafe extern "C" fn write(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32) { panic!("this shader's caller does not write") }
    unsafe extern "C" fn atomic(_: *const Call, _: *const Lanes, _: u32, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller has no atomics") }
    unsafe extern "C" fn size(_: *const Call, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller knows no sizes") }
    unsafe extern "C" fn barrier(_: *const Call) { panic!("this shader's caller has no groups") }
    unsafe extern "C" fn emit(_: *const Call, _: u32, _: u32, _: u32) { panic!("this shader's caller takes no vertices") }
    unsafe extern "C" fn at(_: *const Call, _: u32, _: u32, _: u32, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller does not interpolate elsewhere") }
    unsafe extern "C" fn samples(_: *const Call, _: *const Lanes, _: u32, _: *mut Lanes) { panic!("this shader's caller knows no counts of samples") }
    Help { sample, fetch, write, atomic, size, barrier, emit, at, samples }
};

#[repr(C)] #[derive(Clone, Copy)]
pub struct SampleHow { pub kind: u32, pub channel: u32, pub offset: [i32; 3], pub reserved: u32 } // kind: 0 sample, 1 gather, 2 its lod; lod: Lanes of Lod's value(s), chosen by bits 8-9 (Auto, Bias, Exact, Gradient); bit 10: the seventh of them is the least mip

/// What the software GPU writes into a view heap: opos-texture fills it, the
/// interpreter and compiled code read buffers through it.
#[repr(C)] #[derive(Clone, Copy)]
pub struct SoftView { // what the software GPU writes into a view heap
    pub base: u64, // of mip 0, layer 0 of the texture, or the buffer
    pub layer: u64, // bytes from layer to layer
    pub width: u32, pub height: u32, pub depth: u32, // of mip 0; a buffer's bytes in width
    pub format: u16, pub dimension: u8, pub samples: u8, // dimension: 0 null, 1 buffer, 2 D1, 3 D2, 4 D3, 5 cube
    pub first_mip: u8, pub mips: u8, pub swizzle: u16, // 3 bits a channel
    pub first_layer: u32, pub layers: u32,
    pub stride: u32, // of a structured buffer
    pub write: u32,
    pub texture_mips: u32, // the texture's own count, for its layout
    pub counter: u64, // of a buffer; 0: none
}

/// A shader ready to run on eight lanes.
pub trait Program: Send + Sync {
    /// # Safety
    /// `call`'s pointers are valid for what the shader declares.
    unsafe fn run(&self, call: &mut Call);
}

/// The interpreter, for a shader that [`check`](crate::check) finds valid and
/// [`plain`](crate::plain) takes; it panics for another rather than calculate wrongly.
pub fn interpret(shader: &Arc<Shader>) -> Arc<dyn Program> {
    assert_eq!(crate::plain(shader), Ok(()), "the interpreter lacks an operation of this shader");
    Arc::new(crate::interpret::Interpreter { shader: shader.clone() })
}

const _: () = assert!(size_of::<SoftView>() == opos_gputypes::VIEW_BYTES);
