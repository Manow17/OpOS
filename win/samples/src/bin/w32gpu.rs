//! The GPU device from user mode, for the kernel's self-tests
//! (`kernel/src/tests/gpu/calls.rs`), which run it and expect exit code 0;
//! otherwise it is the number of failed checks, each also in the kernel's
//! log. It makes the system calls itself, as a hostile program could. The
//! first word of its command line says what it is:
//!
//! * `codes`: every code on every adapter, with its errors, wrong lengths
//!   and addresses that are not the program's (`codes.rs`);
//! * `races`: a device closed while other threads submit and wait
//!   (`races.rs`);
//! * `stop held|runs|hangs|waits`: a program that gets its job that far,
//!   sets the event `OpOS-GpuStep` and is killed (`races.rs`);
//! * `random <seed> <calls>`: two threads that make as many calls each,
//!   most of them right, and look for memory that is not theirs
//!   (`random.rs`).

#![no_std]
#![no_main]

extern crate alloc;

#[path = "w32gpu/codes.rs"]
mod codes;
#[path = "w32gpu/nt.rs"]
mod nt;
#[path = "w32gpu/races.rs"]
mod races;
#[path = "w32gpu/random.rs"]
mod random;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let line = nt::command_line();
    let mut words = line.split_whitespace().skip(1);
    let what = words.next().unwrap_or("");
    match what {
        "codes" => codes::run(),
        "races" => races::run(),
        "stop" => races::stop(words.next().unwrap_or("")),
        "random" => {
            let mut number = || words.next().and_then(|w| w.parse().ok()).unwrap_or(1);
            random::run(number(), number());
        }
        _ => drop(nt::check(false, format_args!("no such mode: {line}"))),
    }
    nt::exit(nt::failures())
}
