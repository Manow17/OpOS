//! opcomp.exe: the desktop's compositor.
//!
//! It owns the display, draws a scene of layers (`opos-gfx`) through a
//! renderer (`render.rs`: the CPU's in `cpu.rs`, the GPU's in `gpu.rs`)
//! and presents the rectangles that changed, once per tick of
//! the display's frame clock, and the pointer as soon as the mouse moves
//! (it follows the cursor of the kernel's raw input thread; `pointer.rs`). Windows of the
//! kernel's window manager are layers whose pixels come from their
//! surfaces (`windows.rs`), and the chains of pictures some present
//! (`chains.rs`). It shows:
//!
//! * `opcomp desktop`: the desktop: the desktop shell (opshell.exe) and
//!   the windows of the programs it starts, until the shell ends
//!   (`desktop.rs`);
//! * `opcomp test [painter input text theme snap]`: the screenshot
//!   scenes, the pointer driven by injected input, and the frame-time and
//!   input-latency tests (`scenes.rs`), driven by the test harness; with
//!   programs, then the windows the first draws, and frame times while it
//!   animates them, the second's window driven by injected input (a drag,
//!   a size, a click, typing, Alt+F4), the third's text, the fourth in the
//!   theme's states (`themescene.rs`), and the desktop shell with the
//!   fifth snapped about (`shellscene.rs`);
//! * `opcomp frames THEME SNAP FOLDER`: only the scenes that measure
//!   frames (`cargo xtask frames`);
//! * `opcomp selftest`: checks of the display and cursor services, run by
//!   a kernel self-test (`selftest.rs`);
//! * `opcomp presents [killed]`: pictures presented from memory, for the
//!   kernel self-tests (`presenttest.rs`);
//! * `opcomp`: a ten-second animation with a pointer that follows the
//!   mouse.
//!
//! `--renderer=cpu` or `--renderer=gpu` before any of these says what
//! draws.

#![no_std]
#![no_main]

extern crate alloc;

mod appscene;
mod chains;
mod cpu;
mod desktop;
mod direct;
mod display;
mod notescene;
mod filescene;
mod gpu;
mod pointer;
mod presenttest;
mod realscene;
mod render;
mod scenes;
mod selftest;
mod shellscene;
mod soundscene;
mod storescene;
mod sys;
mod termscene;
mod theme;
mod themescene;
mod windows;

use opos_dllmem as _;
use opos_dllrt as _;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The compositor is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in gdi32).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let args = render::after_option(sys::arguments());
    let code = match args.split_once(' ').map_or(args, |x| x.0) {
        "test" => scenes::run_tests(args.split_once(' ').map_or("", |x| x.1.trim())),
        "frames" => scenes::run_frames(args.split_once(' ').map_or("", |x| x.1.trim())),
        "selftest" => selftest::run(),
        "presents" => presenttest::run(args.ends_with(" killed")),
        "desktop" => desktop::run(),
        _ => scenes::demo(),
    };
    sys::exit(code)
}
