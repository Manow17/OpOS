//! Activation and keyboard focus: SetActiveWindow, SetForegroundWindow,
//! SetFocus, BringWindowToTop and their getters.
//!
//! The kernel keeps each thread's active and focus window and the
//! foreground window (the active window of the foreground thread); user32
//! sends the messages, in the order measured on Windows 11
//! (win/tests/c/wndshow.c). Activating `new` when `old` was active:
//!
//! 1. `old` gets WM_NCACTIVATE (FALSE, `new`) and WM_ACTIVATE
//!    (WA_INACTIVE, `new`);
//! 2. `new` is brought to the top (WM_WINDOWPOSCHANGING with
//!    SWP_NOMOVE | SWP_NOSIZE, and WM_WINDOWPOSCHANGED if the z-order
//!    changed);
//! 3. if the thread became (or stopped being) the foreground thread, every
//!    top-level window of the thread, in z-order, gets WM_ACTIVATEAPP
//!    (TRUE or FALSE, the other thread's id);
//! 4. `new` gets WM_NCACTIVATE (TRUE, `old`) and WM_ACTIVATE (WA_ACTIVE,
//!    `old`), whose default handling gives it the focus (WM_KILLFOCUS to
//!    the old focus window, WM_SETFOCUS to the new one); with nothing to
//!    activate, the focus window gets WM_KILLFOCUS (NULL).
//!
//! The window handles in lParam are of windows of the same thread (NULL
//! otherwise, as on Windows).
//!
//! When the foreground moves to another thread (a click there, or
//! SetForegroundWindow), the kernel queues an event for the thread that
//! had it, which deactivates its window the next time it looks at its
//! queue ([`event`]); a thread given the foreground by another activates
//! the window the same way.

use crate::sys::*;
use crate::window::{self, send};
use opos_winabi::user as abi;

pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_ACTIVATEAPP: u32 = 0x001C;
pub const WM_NCACTIVATE: u32 = 0x0086;

const WA_INACTIVE: usize = 0;
const WA_ACTIVE: usize = 1;
const WA_CLICKACTIVE: usize = 2;

fn act(op: u32, hwnd: usize) -> Result<u64, ()> {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    check(unsafe { NtUserActivation(op as usize, hwnd, &mut out as *mut u64 as usize) })?;
    Ok(out)
}

pub fn active() -> usize {
    act(abi::ACT_GET_ACTIVE, 0).unwrap_or(0) as usize
}

pub fn focus() -> usize {
    act(abi::ACT_GET_FOCUS, 0).unwrap_or(0) as usize
}

pub fn foreground() -> usize {
    act(abi::ACT_GET_FOREGROUND, 0).unwrap_or(0) as usize
}

fn foreground_thread() -> u64 {
    act(abi::ACT_FOREGROUND_THREAD, 0).unwrap_or(0)
}

/// `h` if it is a window of this thread, else 0 (what lParam carries).
fn same_thread(h: usize) -> usize {
    if h == 0 || !window::exists(h) {
        return 0;
    }
    match query(h) {
        Some(i) if i.thread == current_tid() => h,
        _ => 0,
    }
}

/// What WM_ACTIVATE's high word (and WM_NCACTIVATE's wParam, shifted)
/// carries for a minimized window: its WS_MINIMIZE bit moved down
/// (measured: 0x20).
fn minimized(h: usize) -> usize {
    query(h).map_or(0, |i| ((i.style & crate::minmax::WS_MINIMIZE) >> 24) as usize)
}

/// How a window is activated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// SetActiveWindow and the like (WA_ACTIVE; the foreground moves only
    /// if this thread has it or nobody does).
    Plain,
    /// A click (WA_CLICKACTIVE): the thread takes the foreground, whoever
    /// had it.
    Click,
    /// SetForegroundWindow on a window of this thread: as `Plain`, but
    /// the kernel is asked even when the window is the thread's active
    /// one already, if it is not the foreground (another thread's window
    /// took it). A process in front may move the foreground among its
    /// threads.
    Foreground,
    /// Another thread gave this one the foreground (SetForegroundWindow):
    /// the kernel moved it already; the thread that had it is given.
    Given(u64),
}

/// Makes `new` (a top-level window of this thread, or 0) the thread's
/// active window, with the messages; returns the window that was active.
pub fn set_active(new: usize) -> usize {
    activate(new, How::Plain)
}

/// [`set_active`], as `how` says.
pub fn activate(new: usize, how: How) -> usize {
    let old = active();
    let given = matches!(how, How::Given(_));
    if new == old && !given && (how == How::Plain || foreground() == new) {
        return old;
    }
    if new != 0 && new != old && crate::hooks::activates(new, how == How::Click, old) {
        return old;
    }
    let me = u64::from(current_tid());
    let was_fg = !given && foreground_thread() == me;
    if old != 0 && old != new && window::exists(old) {
        send(old, WM_NCACTIVATE, minimized(old) << 16, same_thread(new) as isize, false);
        send(old, WM_ACTIVATE, WA_INACTIVE | (minimized(old) << 16), same_thread(new) as isize, false);
    }
    if new != 0 {
        if !window::exists(new) {
            return old;
        }
        window::set_pos_ex(new, 0, 0, 0, 0, 0, window::SWP_NOMOVE | window::SWP_NOSIZE, false);
    }
    let before = match how {
        How::Given(t) => t,
        _ => foreground_thread(),
    };
    // SAFETY: a plain query.
    let in_front = || query(foreground()).is_some_and(|i| i.process == unsafe { GetCurrentProcessId() });
    let op = if how == How::Click || (how == How::Foreground && in_front()) { abi::ACT_TAKE_FOREGROUND } else { abi::ACT_SET_ACTIVE };
    if act(op, new).is_err() {
        return old;
    }
    let after = foreground_thread();
    let is_fg = after == me;
    if is_fg != was_fg {
        let other = if is_fg { before } else { after };
        for w in window::list(0, current_tid(), false) {
            if window::exists(w) {
                send(w, WM_ACTIVATEAPP, usize::from(is_fg), other as u32 as isize, false);
            }
        }
    }
    if new != 0 && window::exists(new) {
        let state = if how == How::Click { WA_CLICKACTIVE } else { WA_ACTIVE };
        send(new, WM_NCACTIVATE, 1, same_thread(old) as isize, false);
        send(new, WM_ACTIVATE, state | (minimized(new) << 16), same_thread(old) as isize, false);
    } else if new == 0 && focus() != 0 {
        set_focus(0);
    }
    old
}

/// An activation event from the kernel (`MSG_EVENT`): the foreground went
/// to another thread, or another thread gave it to this one.
pub fn event(m: &abi::Message) {
    match m.message {
        abi::EV_DEACTIVATE => {
            // Measured order: the active window's WM_NCACTIVATE and
            // WM_ACTIVATE, WM_ACTIVATEAPP to the thread's top-level
            // windows, then the focus goes (and the capture).
            let old = active();
            if old != 0 && window::exists(old) {
                send(old, WM_NCACTIVATE, minimized(old) << 16, 0, false);
                send(old, WM_ACTIVATE, WA_INACTIVE | (minimized(old) << 16), 0, false);
            }
            let _ = act(abi::ACT_SET_ACTIVE, 0);
            for w in window::list(0, current_tid(), false) {
                if window::exists(w) {
                    send(w, WM_ACTIVATEAPP, 0, m.wparam as u32 as isize, false);
                }
            }
            if focus() != 0 {
                set_focus(0);
            }
            if crate::input::capture() != 0 {
                crate::input::set_capture(0);
            }
        }
        abi::EV_ACTIVATE => {
            let h = m.hwnd as usize;
            if window::exists(h) {
                activate(h, How::Given(m.wparam));
            }
        }
        _ => {}
    }
}

/// Gives the keyboard focus to `new` (a window of this thread, or 0),
/// activating its top-level window first if need be; returns the window
/// that had it.
pub fn set_focus(new: usize) -> usize {
    let old = focus();
    if new == old {
        return old;
    }
    if new != 0 {
        let Some(i) = query(new) else { return 0 };
        if i.thread != current_tid() {
            set_error(ERROR_ACCESS_DENIED);
            return 0;
        }
        let top = window::top_level(new);
        if top != active() {
            set_active(top);
            if focus() == new {
                return old;
            }
        }
    }
    let old = focus();
    if crate::hooks::any() && crate::hooks::cbt(crate::hooks::HCBT_SETFOCUS, new, old as isize) {
        return 0;
    }
    if old != 0 && window::exists(old) {
        send(old, WM_KILLFOCUS, new, 0, false);
    }
    if act(abi::ACT_SET_FOCUS, new).is_err() {
        return 0;
    }
    if new != 0 && window::exists(new) {
        send(new, WM_SETFOCUS, same_thread(old), 0, false);
    }
    old
}

const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

/// Whether `h` is a window of this thread that activation may go to.
fn can_take(h: usize) -> bool {
    query(h).is_some_and(|i| {
        window::visible(h) && i.style & window::WS_DISABLED == 0 && i.ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && i.thread == current_tid()
    })
}

/// The window a hidden or destroyed active window hands activation to:
/// its owner if that can take it; else the next top-level window below it
/// in the z-order that is visible, enabled and activatable (measured on
/// Windows 11, wndshow.c: a window of ours above it is not chosen). When
/// that window is another thread's, or there is none, none: Windows then
/// activates that window or another program's at its own pace, and OpOS
/// leaves the foreground empty.
pub fn successor(hwnd: usize) -> usize {
    let Some(i) = query(hwnd) else { return 0 };
    if i.owner != 0 && can_take(i.owner as usize) {
        return i.owner as usize;
    }
    let mut h = window::relation(hwnd, window::GW_HWNDNEXT, 0);
    while h != 0 {
        if let Some(n) = query(h) {
            if window::visible(h) && n.style & window::WS_DISABLED == 0 && n.ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 {
                return if can_take(h) { h } else { 0 };
            }
        }
        h = window::relation(h, window::GW_HWNDNEXT, 0);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveWindow() -> usize {
    active()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFocus() -> usize {
    focus()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetForegroundWindow() -> usize {
    foreground()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetActiveWindow(hwnd: usize) -> usize {
    if hwnd != 0 {
        let Some(i) = query(hwnd) else { return 0 };
        if i.thread != current_tid() {
            return 0;
        }
    }
    set_active(if hwnd == 0 { 0 } else { window::top_level(hwnd) })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFocus(hwnd: usize) -> usize {
    if hwnd != 0 && !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    set_focus(hwnd)
}

/// SetForegroundWindow. A window of another thread becomes the foreground
/// window at once in the kernel's state; that thread activates it (with
/// its messages) the next time it looks at its queue.
#[unsafe(no_mangle)]
pub extern "system" fn SetForegroundWindow(hwnd: usize) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if i.thread == current_tid() {
        activate(window::top_level(hwnd), How::Foreground);
        return 1;
    }
    let mine = active();
    if mine != 0 {
        set_active(0);
    }
    i32::from(act(abi::ACT_SET_FOREGROUND, window::top_level(hwnd)).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn BringWindowToTop(hwnd: usize) -> i32 {
    i32::from(window::set_pos(hwnd, 0, 0, 0, 0, 0, window::SWP_NOMOVE | window::SWP_NOSIZE))
}
