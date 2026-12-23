//! Both sides of the audio devices, for the kernel's self-tests
//! (`kernel/src/tests/audio.rs`), which run it from the initrd and expect
//! exit code 0; otherwise it is the number of failed checks, each also in
//! the kernel's log. It makes the system calls itself, as a hostile program
//! could. The first word of its command line says what it is:
//!
//! * `mixer`, `mixer slow`: the mixer, in audiodg.exe's place, until the
//!   event `OpOS-AudioQuit` is set (`mixer.rs`);
//! * `hang`, `die`: a mixer that never opens its device, and one that ends
//!   as soon as it has;
//! * `play <frames>`, `step <n>`: a program that plays, and one that stops
//!   at its n-th step to be killed there (`player.rs`);
//! * `codes`, `mixcodes`: every control code of the programs' devices and
//!   of the mixer's, with their errors and wrong lengths (`codes.rs`,
//!   `mixcodes.rs`);
//! * `limit`: 256 streams and one more, 64 sessions and one more;
//!   `orders`, `renders`: handles closed in every order (`many.rs`);
//! * `priority <id>`: a program that would change the priority of the
//!   mixer, the process `id`.
//!
//! Players number their frames: frame n is n on the left and !n on the
//! right (16 bits each). The mixer checks every frame it takes, so one that
//! is lost, repeated or taken from a ring that was given back is seen.
//! There is nothing on Windows to compare this with.

#![no_std]
#![no_main]

extern crate alloc;

mod codes;
mod many;
mod mixcodes;
mod mixer;
mod nt;
mod player;

use nt::{Device, Event, check};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::audio as abi;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let line = nt::command_line();
    let mut words = line.split_whitespace().skip(1);
    let what = words.next().unwrap_or("");
    let number = |w: Option<&str>| w.and_then(|w| w.parse().ok()).unwrap_or(0);
    match what {
        "mixer" => mixer::run(words.next() == Some("slow")),
        "hang" => drop(Event::named(nt::QUIT).wait(nt::FOREVER)),
        "die" => drop(Device::open(abi::MIXER)),
        "play" => player::play(number(words.next())),
        "step" => player::step(number(words.next())),
        "codes" => codes::run(),
        "mixcodes" => mixcodes::run(),
        "limit" => many::limit(),
        "orders" => many::orders(),
        "renders" => many::renders(),
        "priority" => nt::priority_is_refused(number(words.next())),
        _ => drop(check(false, format_args!("no such mode: {line}"))),
    }
    nt::exit(nt::failures())
}
