//! terminal.exe: the Terminal, the window a console is shown in.
//!
//! * `terminal --console ID`: hosts console ID (`term.rs`) until its last
//!   process has gone. kernel32 starts this when a program gets a new
//!   console that is to be seen: CreateProcess with CREATE_NEW_CONSOLE,
//!   AllocConsole, a console program started by a GUI program.
//! * `terminal [COMMAND]`: starts COMMAND (by default `opsh.exe`, the
//!   command shell) in a new console, which brings a Terminal of its own,
//!   and ends. The launcher and the dock start the Terminal this way.
//!
//! Each console has its own Terminal process and window; there are no
//! tabs. Text is selected with the mouse or the keyboard (`select.rs`)
//! and copied and pasted through the clipboard.

#![no_std]
#![no_main]

extern crate alloc;

mod grid;
mod keys;
mod select;
mod sys;
mod term;

use opos_dllmem as _;
use opos_dllrt as _;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The Terminal is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let args = sys::arguments();
    let code = if let Some(id) = args.strip_prefix("--console") {
        match id.trim().parse::<u64>() {
            Ok(id) => term::host(id),
            Err(_) => {
                say!("terminal: usage: terminal --console ID | terminal [COMMAND]");
                1
            }
        }
    } else {
        let command = if args.is_empty() { "opsh.exe" } else { args.as_str() };
        if sys::start_in_new_console(command) {
            0
        } else {
            say!("terminal: cannot start {command}");
            1
        }
    };
    sys::exit(code)
}
