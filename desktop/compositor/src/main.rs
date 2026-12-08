//! opcomp.exe: the desktop's compositor.
//!
//! It owns the display, composes layers into a back buffer with
//! `opos-gfx` and presents the rectangles that changed, once per tick of
//! the display's frame clock. Window surfaces from the kernel's window
//! manager come in a later piece of Phase 5; for now it shows its own
//! scenes:
//!
//! * `opcomp test`: the screenshot scenes and the frame-time test
//!   (`scenes.rs`), driven by the test harness;
//! * `opcomp selftest`: checks of the display services, run by a kernel
//!   self-test (`selftest.rs`);
//! * `opcomp`: a ten-second animation.

#![no_std]
#![no_main]

extern crate alloc;

mod display;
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
