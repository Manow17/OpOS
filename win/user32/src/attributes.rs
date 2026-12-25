//! What a program may say and ask about a window beyond its place and
//! style: layered windows, its region, who may copy it, GetWindowInfo,
//! FlashWindow, and the small calls around activation and ownership.
//!
//! Measured on Windows 11 (win/tests/c/usrmisc.c): a layered window's
//! values are known only once they were set, and go with WS_EX_LAYERED;
//! only what the flags name changes; GetWindowInfo answers with any size,
//! with ERROR_INVALID_PARAMETER for a wrong one.
//!
//! The compositor does not draw a layered window's opacity or colour key
//! yet, nor cut a window to its region: both are kept and given back.

use crate::sys::*;
use crate::window::{self, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_LAYERED};
use alloc::vec::Vec;

const LWA_COLORKEY: u32 = 1;
const LWA_ALPHA: u32 = 2;
const RGN_COPY: i32 = 5;

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CombineRgn(to: usize, a: usize, b: usize, how: i32) -> i32;
    fn GetRgnBox(rgn: usize, r: *mut [i32; 4]) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessId(process: usize) -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
}

#[derive(Clone, Copy, Default)]
struct Attributes {
    /// Colour key, opacity and LWA_* flags.
    layered: Option<(u32, u8, u32)>,
    region: usize,
    affinity: u32,
    /// Hidden by ShowOwnedPopups.
    put_away: bool,
}

static TABLE: Lock<Vec<(usize, Attributes)>> = Lock::new(Vec::new());

fn get(hwnd: usize) -> Attributes {
    TABLE.with(|t| t.iter().find(|w| w.0 == hwnd).map_or(Attributes::default(), |w| w.1))
}

fn change<R>(hwnd: usize, f: impl FnOnce(&mut Attributes) -> R) -> R {
    TABLE.with(|t| {
        let i = t.iter().position(|w| w.0 == hwnd).unwrap_or_else(|| {
            t.push((hwnd, Attributes::default()));
            t.len() - 1
        });
        f(&mut t[i].1)
    })
}

/// The window is gone.
pub fn forget(hwnd: usize) {
    let gone = TABLE.with(|t| t.iter().position(|w| w.0 == hwnd).map(|i| t.remove(i).1));
    if let Some(a) = gone.filter(|a| a.region != 0) {
        // SAFETY: the region is the window's.
        unsafe { crate::paint::DeleteObject(a.region) };
    }
}

/// SetWindowLong changed the extended style.
pub fn styled(hwnd: usize, ex: u32) {
    if ex & WS_EX_LAYERED == 0 && get(hwnd).layered.is_some() {
        change(hwnd, |a| a.layered = None);
    }
}

// ----------------------------------------------------------- layered ----

/// Whether `hwnd` is a layered window; the last error says why not.
fn layered(hwnd: usize) -> bool {
    let Some(i) = query(hwnd) else { return false };
    if i.ex_style & WS_EX_LAYERED == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return false;
    }
    true
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLayeredWindowAttributes(hwnd: usize, key: u32, alpha: u8, flags: u32) -> i32 {
    if !layered(hwnd) {
        return 0;
    }
    if flags & !(LWA_COLORKEY | LWA_ALPHA) != 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    change(hwnd, |a| {
        let (k, o, _) = a.layered.unwrap_or_default();
        a.layered = Some((if flags & LWA_COLORKEY != 0 { key } else { k }, if flags & LWA_ALPHA != 0 { alpha } else { o }, flags));
    });
    1
}

/// # Safety
/// The out values are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLayeredWindowAttributes(hwnd: usize, key: *mut u32, alpha: *mut u8, flags: *mut u32) -> i32 {
    if !layered(hwnd) {
        return 0;
    }
    let Some((k, a, f)) = get(hwnd).layered else { return 0 };
    // SAFETY: the caller's out values.
    unsafe {
        if !key.is_null() {
            key.write(k);
        }
        if !alpha.is_null() {
            alpha.write(a);
        }
        if !flags.is_null() {
            flags.write(f);
        }
    }
    1
}

/// A window drawn from a picture with alpha: not supported (programs that
/// use it have a plain window to fall back on).
#[unsafe(no_mangle)]
pub extern "system" fn UpdateLayeredWindow(hwnd: usize, _dst: usize, _at: usize, _size: usize, _src: usize, _from: usize, _key: u32, _blend: usize, _flags: u32) -> i32 {
    if layered(hwnd) {
        set_error(50); // ERROR_NOT_SUPPORTED
    }
    0
}

// ------------------------------------------------------------ region ----

/// The region becomes the window's (the caller's handle is no longer its
/// own); the frame is worked out and drawn anew.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowRgn(hwnd: usize, rgn: usize, _redraw: i32) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    let old = change(hwnd, |a| core::mem::replace(&mut a.region, rgn));
    if old != 0 && old != rgn {
        // SAFETY: the window's region until now.
        unsafe { crate::paint::DeleteObject(old) };
    }
    window::set_pos(hwnd, 0, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE);
    1
}

/// The window's region; 0 (which is also ERROR) without one.
fn region(hwnd: usize) -> usize {
    if query(hwnd).is_some() { get(hwnd).region } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowRgn(hwnd: usize, to: usize) -> i32 {
    match region(hwnd) {
        0 => 0,
        // SAFETY: a plain call.
        r => unsafe { CombineRgn(to, r, 0, RGN_COPY) },
    }
}

/// # Safety
/// `to` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowRgnBox(hwnd: usize, to: *mut [i32; 4]) -> i32 {
    match region(hwnd) {
        0 => 0,
        // SAFETY: the caller's RECT.
        r => unsafe { GetRgnBox(r, to) },
    }
}

// ---------------------------------------------------------- affinity ----

/// No program can copy another's windows from the screen in OpOS, whatever
/// this says; it is kept for GetWindowDisplayAffinity.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowDisplayAffinity(hwnd: usize, affinity: u32) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    // SAFETY: a plain call.
    if i.process != unsafe { GetCurrentProcessId() } {
        set_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    change(hwnd, |a| a.affinity = affinity);
    1
}

/// # Safety
/// `out` is valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowDisplayAffinity(hwnd: usize, out: *mut u32) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's out value.
    unsafe { out.write(get(hwnd).affinity) };
    1
}

// ------------------------------------------------------- information ----

/// WINDOWINFO.
#[repr(C)]
pub struct WindowInformation {
    size: u32,
    window: [i32; 4],
    client: [i32; 4],
    style: u32,
    ex_style: u32,
    status: u32,
    borders: [u32; 2],
    atom: u16,
    version: u16,
}

const WS_ACTIVECAPTION: u32 = 1;

/// # Safety
/// `out` points at a WINDOWINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowInfo(hwnd: usize, out: *mut WindowInformation) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (border, _) = window::frame(i.style, i.ex_style);
    // SAFETY: the caller's structure.
    unsafe {
        let size = (*out).size;
        if size as usize != size_of::<WindowInformation>() {
            set_error(ERROR_INVALID_PARAMETER);
        }
        out.write(WindowInformation {
            size,
            window: i.window,
            client: i.client,
            style: i.style,
            ex_style: i.ex_style,
            status: if crate::focus::active() == hwnd { WS_ACTIVECAPTION } else { 0 },
            borders: [border as u32; 2],
            atom: crate::class::GetClassLongW(hwnd, -32) as u16, // GCW_ATOM
            version: 0x500,
        });
    }
    1
}

/// The window that was active last among `hwnd` and those it owns.
#[unsafe(no_mangle)]
pub extern "system" fn GetLastActivePopup(hwnd: usize) -> usize {
    let Some(i) = query(hwnd) else { return 0 };
    let active = crate::focus::foreground();
    let owned = active != 0 && active != hwnd && query(active).is_some_and(|a| a.owner == hwnd as u64 && a.thread == i.thread);
    if owned { active } else { hwnd }
}

/// Hides the visible windows that `hwnd` owns, or shows those it hid.
#[unsafe(no_mangle)]
pub extern "system" fn ShowOwnedPopups(hwnd: usize, show: i32) -> i32 {
    const SW_HIDE: i32 = 0;
    const SW_SHOWNA: i32 = 8;
    let Some(i) = query(hwnd) else { return 0 };
    for h in window::list(0, i.thread, false) {
        if query(h).is_none_or(|w| w.owner != hwnd as u64) {
            continue;
        }
        if show == 0 && window::visible(h) {
            window::ShowWindow(h, SW_HIDE);
            change(h, |a| a.put_away = true);
        } else if show != 0 && get(h).put_away {
            change(h, |a| a.put_away = false);
            window::ShowWindow(h, SW_SHOWNA);
        }
    }
    1
}

// -------------------------------------------------------- activation ----

/// FLASHWINFO.
#[repr(C)]
pub struct FlashInfo {
    size: u32,
    hwnd: usize,
    flags: u32,
    count: u32,
    ms: u32,
}

/// Whether the window's caption was drawn active, which is all Windows
/// answers; the dock has no way to ask for attention yet.
fn flash(hwnd: usize) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    i32::from(crate::focus::active() == hwnd)
}

/// # Safety
/// `info` points at a FLASHWINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlashWindowEx(info: *const FlashInfo) -> i32 {
    // SAFETY: the caller's structure.
    match unsafe { info.as_ref() } {
        Some(i) if i.size as usize == size_of::<FlashInfo>() => flash(i.hwnd),
        _ => {
            set_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlashWindow(hwnd: usize, _invert: i32) -> i32 {
    flash(hwnd)
}

/// The kernel decides who may take the foreground (the program in front,
/// what it started, who got the last input); one may not hand that on.
#[unsafe(no_mangle)]
pub extern "system" fn AllowSetForegroundWindow(pid: u32) -> i32 {
    const ASFW_ANY: u32 = u32::MAX;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    let there = pid == ASFW_ANY || {
        // SAFETY: plain calls.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        // SAFETY: our handle.
        process != 0 && unsafe { CloseHandle(process) } != 0
    };
    set_error(if there { ERROR_ACCESS_DENIED } else { ERROR_INVALID_PARAMETER });
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SwitchToThisWindow(hwnd: usize, _alt_tab: i32) {
    const SW_RESTORE: i32 = 9;
    if query(hwnd).is_some_and(|i| i.style & crate::minmax::WS_MINIMIZE != 0) {
        window::ShowWindow(hwnd, SW_RESTORE);
    }
    crate::focus::SetForegroundWindow(hwnd);
}

/// The shell's window behind all others.
#[unsafe(no_mangle)]
pub extern "system" fn GetShellWindow() -> usize {
    let class: Vec<u16> = "OpShell\0".encode_utf16().collect();
    // SAFETY: a terminated string; the last error stays when there is none.
    unsafe {
        let e = GetLastError();
        let shell = window::FindWindowW(class.as_ptr(), core::ptr::null());
        SetLastError(e);
        shell
    }
}

/// Every thread has its own active window, focus and key states: sharing
/// them is not supported.
#[unsafe(no_mangle)]
pub extern "system" fn AttachThreadInput(from: u32, to: u32, _attach: i32) -> i32 {
    set_error(if from == to || crate::station::GetThreadDesktop(to) == 0 { ERROR_INVALID_PARAMETER } else { ERROR_ACCESS_DENIED });
    0
}

// ------------------------------------------------------- the process ----

const WAIT_TIMEOUT: u32 = 258;
const WAIT_FAILED: u32 = u32::MAX;

/// Waits until the program has started, that is, waits for its first
/// message, or ends; one that ended before is a failure, which leaves the
/// last error alone (measured, win/tests/c/usridle.c). (Of a console program Windows knows that it never will
/// and fails at once; here the time runs out.)
#[unsafe(no_mangle)]
pub extern "system" fn WaitForInputIdle(process: usize, ms: u32) -> u32 {
    /// How often it is looked at.
    const STEP_MS: u32 = 5;
    // SAFETY: plain calls and a valid out value.
    unsafe {
        let pid = GetProcessId(process);
        if pid == 0 || WaitForSingleObject(process, 0) == 0 {
            return WAIT_FAILED;
        }
        let begun = GetTickCount();
        loop {
            let mut idle = 0u64;
            if check(NtUserQueueInfo(opos_winabi::user::QUEUE_PROCESS_IDLE as usize, pid as usize, &mut idle as *mut u64 as usize)).is_err() {
                return WAIT_FAILED;
            }
            if idle != 0 {
                return 0;
            }
            let gone = GetTickCount().wrapping_sub(begun);
            if ms != u32::MAX && gone >= ms {
                return WAIT_TIMEOUT;
            }
            match WaitForSingleObject(process, STEP_MS.min(ms - gone.min(ms)).max(1)) {
                WAIT_TIMEOUT => {}
                ended_or_failed => return ended_or_failed,
            }
        }
    }
}

/// Drawing cannot be held up; without a window there is nothing to end.
#[unsafe(no_mangle)]
pub extern "system" fn LockWindowUpdate(_hwnd: usize) -> i32 {
    set_error(ERROR_INVALID_PARAMETER);
    0
}

/// A window that hangs is never replaced by a ghost in OpOS.
#[unsafe(no_mangle)]
pub extern "system" fn DisableProcessWindowsGhosting() {}

/// Windows are laid out from left to right.
///
/// # Safety
/// `out` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessDefaultLayout(out: *mut u32) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's out value.
    unsafe { out.write(0) };
    1
}

/// Not counted.
#[unsafe(no_mangle)]
pub extern "system" fn GetGuiResources(_process: usize, _what: u32) -> u32 {
    0
}

/// Every program may send any other any message: there are no levels
/// between which a filter would stand.
#[unsafe(no_mangle)]
pub extern "system" fn ChangeWindowMessageFilter(_msg: u32, action: u32) -> i32 {
    let ok = matches!(action, 1 | 2);
    if !ok {
        set_error(ERROR_INVALID_PARAMETER);
    }
    i32::from(ok)
}

/// # Safety
/// `status` is null or points at a CHANGEFILTERSTRUCT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeWindowMessageFilterEx(hwnd: usize, _msg: u32, _action: u32, status: *mut [u32; 2]) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    if !status.is_null() {
        // SAFETY: the caller's structure: its size, then what the filter
        // did before (nothing).
        unsafe { (*status)[1] = 0 };
    }
    1
}
