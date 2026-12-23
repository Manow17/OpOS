//! `audiodg.exe`: the process that mixes what programs play. The kernel
//! starts it with the first stream (ARCHITECTURE.md, "The mixer and its
//! deadlines"); the mixing itself is `opos-mixer`.
//!
//! * `mixing.rs`: the first thread, at priority 24: a pass for each of the
//!   device's periods, and nothing else.
//! * `output.rs`: the sound card's buffer as that thread holds it.
//! * `streams.rs`: the second thread, at priority 23: it keeps the list of
//!   streams, maps new rings and frees old ones.
//! * `bench.rs`: `audiodg.exe bench` measures a pass on made-up streams.
//!
//! It never ends by itself. If it dies the kernel starts it again, and the
//! streams go on from what their rings say.

#![no_std]
#![no_main]

extern crate alloc;

mod bench;
mod mixing;
mod output;
mod streams;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division. Nothing here ever unwinds
/// (panic=abort), so it is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    if sys::argument_is("bench") {
        bench::run();
        sys::exit(0);
    }
    let error = streams::run();
    opos_dllrt::log(format_args!("audiodg: cannot mix: {error:#010x}"));
    sys::exit(1)
}
