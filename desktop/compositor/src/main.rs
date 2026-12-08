//! opcomp.exe: the desktop's compositor.
//!
//! It owns the display, composes layers into a back buffer with
//! `opos-gfx` and presents the rectangles that changed, once per tick of
//! the display's frame clock, and the pointer as soon as the mouse moves
//! (it reads the kernel's raw input queue; `pointer.rs`). Window surfaces
//! from the kernel's window manager come in a later piece of Phase 5; for
//! now it shows its own scenes:
//!
//! * `opcomp test`: the screenshot scenes, the pointer driven by injected
//!   input, and the frame-time and input-latency tests (`scenes.rs`),
//!   driven by the test harness;
//! * `opcomp selftest`: checks of the display and input services, run by
//!   a kernel self-test (`selftest.rs`);
//! * `opcomp`: a ten-second animation with a pointer that follows the
//!   mouse (Esc ends it).

#![no_std]
#![no_main]

extern crate alloc;

mod display;
mod pointer;
mod scenes;
mod selftest;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let code = match sys::arguments() {
        "test" => scenes::run_tests(),
        "selftest" => selftest::run(),
        _ => scenes::demo(),
    };
    sys::exit(code)
}
