//! Running a shader on eight lanes: how the software GPU calls the
//! interpreter and compiled code alike. Lanes 0 to 3 are one quad (top
//! left, top right, bottom left, bottom right), 4 to 7 the next.

use alloc::sync::Arc;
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
}

/// What compiled code calls. `at`, `out` and the like have four Lanes.
#[repr(C)]
pub struct Help {
    pub sample: unsafe extern "C" fn(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub fetch: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes),
    pub write: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32),
    pub atomic: unsafe extern "C" fn(call: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub size: unsafe extern "C" fn(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes),
    pub barrier: unsafe extern "C" fn(call: *const Call),
}

#[repr(C)] #[derive(Clone, Copy)]
pub struct SampleHow { pub kind: u32, pub channel: u32, pub offset: [i32; 3], pub reserved: u32 } // kind: 0 sample, 1 gather, 2 its lod; lod: Lanes of Lod's value(s), chosen by bits 8-9 (Auto, Bias, Exact, Gradient)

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
