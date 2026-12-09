//! What the desktop shell needs from user32: hot keys (RegisterHotKey,
//! UnregisterHotKey), the shell hook (RegisterShellHookWindow,
//! DeregisterShellHookWindow), the work area, and the snap preview the
//! move loop shows (all through win32u's NtUserShell).

use crate::sys::*;
use opos_winabi::user as abi;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, hwnd: usize, a: usize, b: usize, out: usize) -> i32;
}

fn call(op: u32, hwnd: usize, a: usize, b: usize) -> Result<u64, ()> {
    let mut out = 0u64;
    // SAFETY: the kernel checks the arguments; `out` is a valid u64.
    let s = unsafe { NtUserShell(op as usize, hwnd, a, b, &mut out as *mut u64 as usize) };
    check(s).map(|_| out)
}

/// The work area (where windows are maximized and snapped), on the
/// screen: the screen less what the shell's dock keeps.
pub fn work_area() -> [i32; 4] {
    let mut r = [0i32; 4];
    if call(abi::SH_WORK_AREA, 0, r.as_mut_ptr() as usize, 0).is_err() {
        let (w, h) = crate::window::screen();
        r = [0, 0, w, h];
    }
    r
}

/// SPI_SETWORKAREA.
pub fn set_work_area(r: &[i32; 4]) -> bool {
    call(abi::SH_WORK_AREA, 0, r.as_ptr() as usize, 1).is_ok()
}

/// Shows (Some) or hides the snap preview of `hwnd`: where the window
/// would go (what will be seen of it, on the screen).
pub fn set_preview(hwnd: usize, r: Option<[i32; 4]>) {
    let p = r.as_ref().map_or(0, |r| r.as_ptr() as usize);
    let _ = call(abi::SH_SET_PREVIEW, hwnd, p, 0);
}

const MOD_ALL: u32 = abi::MOD_ALT | abi::MOD_CONTROL | abi::MOD_SHIFT | abi::MOD_WIN | abi::MOD_NOREPEAT;

/// RegisterHotKey: WM_HOTKEY (wParam `id`, lParam the modifiers and the
/// key) goes to `hwnd` (or, with none, to the calling thread) when `vk`
/// goes down with exactly the modifiers `mods`; the key itself then goes
/// nowhere. `vk` VK_LWIN with no modifiers is the Win key pressed and
/// released alone (OpOS's own).
#[unsafe(no_mangle)]
pub extern "system" fn RegisterHotKey(hwnd: usize, id: i32, mods: u32, vk: u32) -> i32 {
    if mods & !MOD_ALL != 0 || vk == 0 || vk > 0xFE {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    i32::from(call(abi::SH_REGISTER_HOTKEY, hwnd, id as isize as usize, (mods | (vk << 16)) as usize).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterHotKey(hwnd: usize, id: i32) -> i32 {
    i32::from(call(abi::SH_UNREGISTER_HOTKEY, hwnd, id as isize as usize, 0).is_ok())
}

/// RegisterShellHookWindow: `hwnd` gets the registered message
/// "SHELLHOOK" (RegisterWindowMessage gives its number) with HSHELL_*
/// codes in wParam and the window concerned in lParam: a top-level
/// window that is not owned and not a tool window appearing on the screen
/// (HSHELL_WINDOWCREATED) or leaving it (HSHELL_WINDOWDESTROYED), the
/// foreground window changing (HSHELL_WINDOWACTIVATED) and a window's
/// title changing or the window being minimized or restored
/// (HSHELL_REDRAW).
#[unsafe(no_mangle)]
pub extern "system" fn RegisterShellHookWindow(hwnd: usize) -> i32 {
    i32::from(call(abi::SH_SHELL_HOOK, hwnd, 1, 0).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn DeregisterShellHookWindow(hwnd: usize) -> i32 {
    i32::from(call(abi::SH_SHELL_HOOK, hwnd, 0, 0).is_ok())
}
