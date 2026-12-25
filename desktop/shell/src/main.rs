//! opshell.exe: the desktop shell (`shell.rs`): the wallpaper, the dock,
//! the launcher, toasts and the notifications panel, the volume panel and
//! its keys, Alt+Tab's list, and the hot keys that snap windows.
//!
//! * `opshell`: runs the shell (the compositor's `opcomp desktop` starts
//!   it, as do the GUI tests' shell scenes);
//! * `opshell notify TITLE [BODY]`: asks the running shell for a toast
//!   (WM_COPYDATA to its main window; quote words with spaces);
//! * `opshell exit`: tells the running shell to end;
//! * `opshell mode light|dark`: puts programs and the shell in the light
//!   or the dark mode, as Settings does: the registry's
//!   `AppsUseLightTheme` and `SystemUsesLightTheme`, the kernel's desktop
//!   settings, and WM_SETTINGCHANGE ("ImmersiveColorSet") to every
//!   top-level window (no shell need run).

#![no_std]
#![no_main]

extern crate alloc;

mod paint;
mod programs;
mod shell;
mod sound;
mod sys;
mod volume;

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

/// `opshell mode light|dark`.
fn mode(args: &[String]) -> u32 {
    use opos_winabi::theme as t;
    use opos_winabi::user as ua;
    let light = match args.first().map(String::as_str) {
        Some("light") => true,
        Some("dark") => false,
        _ => {
            say!("usage: opshell mode light|dark");
            return 1;
        }
    };
    let ok = sys::Key::create(sys::HKEY_CURRENT_USER, t::PERSONALIZE_KEY).is_some_and(|k| k.set_dword(t::APPS_LIGHT_VALUE, u32::from(light)) && k.set_dword(t::SYSTEM_LIGHT_VALUE, u32::from(light)));
    if !ok {
        say!("opshell: cannot write HKEY_CURRENT_USER\\{}", t::PERSONALIZE_KEY);
        return 1;
    }
    let modes = ua::DS_LIGHT_APPS | ua::DS_LIGHT_SYSTEM;
    let ds = sys::shell(ua::SH_DESKTOP, 0, 0, 0).map_or(0, |v| v as u32) & !modes;
    if let Err(s) = sys::shell(ua::SH_DESKTOP, 0, (ds | if light { modes } else { 0 }) as usize, 1) {
        say!("opshell: SH_DESKTOP failed: {:#010x}", s as u32);
        return 1;
    }
    let what = sys::wide(t::COLOR_SET_CHANGE);
    // SAFETY: a terminated string living through the call
    // (HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG).
    unsafe { sys::SendMessageTimeoutW(0xFFFF, 0x001A, 0, what.as_ptr() as isize, 2, 1000, core::ptr::null_mut()) };
    say!("opshell: the {} mode", if light { "light" } else { "dark" });
    0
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
        Some("mode") => mode(&args[1..]),
        Some("exit") => match running_shell() {
            Some(h) => {
                // SAFETY: a plain call (WM_CLOSE).
                unsafe { sys::SendMessageW(h, 0x0010, 0, 0) };
                0
            }
            None => 1,
        },
        Some(other) => {
            say!("opshell: unknown command {other:?} (opshell, opshell notify TITLE [BODY], opshell exit, opshell mode light|dark)");
            1
        }
    };
    sys::exit(code)
}
