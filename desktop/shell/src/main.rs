//! opshell.exe: the desktop shell (`shell.rs`): the wallpaper, the dock,
//! the launcher, toasts and the notifications panel, and the hot keys
//! that snap windows.
//!
//! * `opshell`: runs the shell (the compositor's `opcomp desktop` starts
//!   it, as do the GUI tests' shell scenes);
//! * `opshell notify TITLE [BODY]`: asks the running shell for a toast
//!   (WM_COPYDATA to its main window; quote words with spaces);
//! * `opshell exit`: tells the running shell to end.

#![no_std]
#![no_main]

extern crate alloc;

mod paint;
mod programs;
mod shell;
mod sys;

use alloc::string::String;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The shell is built with panic=abort, so nothing ever unwinds and this
/// is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// Splits a command line into words; double quotes group words.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any {
                    out.push(core::mem::take(&mut cur));
                    any = false;
                }
            }
            _ => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// The running shell's main window.
fn running_shell() -> Option<usize> {
    let class = sys::wide(shell::MAIN_CLASS);
    // SAFETY: a terminated class name.
    let h = unsafe { sys::FindWindowW(class.as_ptr(), core::ptr::null()) };
    if h == 0 {
        say!("opshell: no shell is running");
    }
    (h != 0).then_some(h)
}

fn notify(args: &[String]) -> u32 {
    let Some(title) = args.first() else {
        say!("usage: opshell notify TITLE [BODY]");
        return 1;
    };
    let Some(h) = running_shell() else { return 1 };
    let body = args[1..].join(" ");
    let text: Vec<u16> = title.encode_utf16().chain(core::iter::once(0)).chain(body.encode_utf16()).collect();
    let cds = sys::CopyData { data: shell::COPY_NOTIFY, len: (text.len() * 2) as u32, ptr: text.as_ptr().cast() };
    // SAFETY: a COPYDATASTRUCT whose data lives through the call.
    let r = unsafe { sys::SendMessageW(h, 0x004A, 0, &cds as *const _ as isize) };
    if r == 0 {
        say!("opshell: the shell did not take the notification");
        return 1;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let args = words(&sys::arguments());
    let code = match args.first().map(String::as_str) {
        None => shell::run(),
        Some("notify") => notify(&args[1..]),
        Some("exit") => match running_shell() {
            Some(h) => {
                // SAFETY: a plain call (WM_CLOSE).
                unsafe { sys::SendMessageW(h, 0x0010, 0, 0) };
                0
            }
            None => 1,
        },
        Some(other) => {
            say!("opshell: unknown command {other:?} (opshell, opshell notify TITLE [BODY], opshell exit)");
            1
        }
    };
    sys::exit(code)
}
