//! What compiled code calls for textures.

use opos_shader::run::{Call, Help, Lanes, SampleHow};

/// Every function of [`Help`] but the barrier, which stops the program.
pub static HELP: Help = Help { sample, fetch, write, atomic, size, barrier };

unsafe extern "C" fn sample(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    let _ = (call, view, sampler, how, at, lod, compare, live, out);
    unimplemented!("Phase 8 piece 7")
}

unsafe extern "C" fn fetch(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes) {
    let _ = (call, view, at, lod, sample, live, out);
    unimplemented!("Phase 8 piece 7")
}

unsafe extern "C" fn write(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32) {
    let _ = (call, view, at, values, live);
    unimplemented!("Phase 8 piece 7")
}

unsafe extern "C" fn atomic(call: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    let _ = (call, view, op, at, value, compare, live, out);
    unimplemented!("Phase 8 piece 7")
}

unsafe extern "C" fn size(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes) {
    let _ = (call, view, lod, live, out);
    unimplemented!("Phase 8 piece 7")
}

unsafe extern "C" fn barrier(call: *const Call) {
    let _ = call;
    unimplemented!("Phase 8 piece 7")
}
