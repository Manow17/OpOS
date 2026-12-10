//! The caret: CreateCaret, DestroyCaret, ShowCaret, HideCaret,
//! SetCaretPos, GetCaretPos, GetCaretBlinkTime, SetCaretBlinkTime.
//!
//! A thread has at most one caret, in one of its windows. It is made
//! hidden (ShowCaret counts the hides down), drawn by inverting its
//! rectangle in the window's client area, and blinks on a system timer
//! of the window (WM_SYSTIMER, which DefWindowProc handles: programs see
//! no WM_TIMER). Painting hides it: BeginPaint takes it off the window and
//! EndPaint puts it back, as on Windows, so that inverting never meets
//! stale pixels. The blink time is the desktop's, as on Windows (the
//! kernel keeps it): a caret's timer reads it when it starts and at each
//! blink, so SetCaretBlinkTime in any process reaches every caret.
//! SetCaretBlinkTime(INFINITE) makes them steady (the GUI scenes use
//! that, so that screenshots do not depend on the blink).

use crate::sys::*;
use alloc::vec::Vec;

/// The system timer id the caret blinks with (Windows's is 0xFFFF).
pub const TIMER_ID: usize = 0xFFFF;
const INFINITE: u32 = 0xFFFF_FFFF;

struct Caret {
    tid: u32,
    hwnd: usize,
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    /// ShowCaret calls still owed (0: shown).
    hidden: i32,
    /// Drawn on the window now.
    drawn: bool,
    /// Taken off for painting (BeginPaint to EndPaint).
    painting: bool,
}

static CARETS: Lock<Vec<Caret>> = Lock::new(Vec::new());
/// The blink time this process's caret timer was started with.
static BLINK: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(opos_winabi::user::DEFAULT_CARET_BLINK);

const PATINVERT_DST: u32 = 0x0055_0009; // DSTINVERT

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PatBlt(hdc: usize, x: i32, y: i32, cx: i32, cy: i32, rop: u32) -> i32;
}

fn with<R>(f: impl FnOnce(Option<&mut Caret>) -> R) -> R {
    let tid = current_tid();
    CARETS.with(|v| f(v.iter_mut().find(|c| c.tid == tid)))
}

/// Inverts the caret's rectangle on its window.
fn invert(hwnd: usize, x: i32, y: i32, w: i32, h: i32) {
    if !crate::window::visible(hwnd) {
        return;
    }
    let hdc = crate::paint::GetDC(hwnd);
    if hdc != 0 {
        // SAFETY: a plain call on our DC.
        unsafe { PatBlt(hdc, x, y, w, h, PATINVERT_DST) };
        crate::paint::ReleaseDC(hwnd, hdc);
    }
}

/// Draws or takes off the caret (`on`), if it is not already so.
fn show_now(on: bool) {
    let todo = with(|c| {
        let c = c?;
        if c.drawn == on {
            return None;
        }
        c.drawn = on;
        Some((c.hwnd, c.x, c.y, c.w, c.h))
    });
    if let Some((h, x, y, w, ht)) = todo {
        invert(h, x, y, w, ht);
    }
}

fn start_timer(hwnd: usize) {
    let t = crate::shell::caret_blink();
    BLINK.store(t, core::sync::atomic::Ordering::Relaxed);
    if t == INFINITE {
        return;
    }
    let mut out = 0u64;
    // SAFETY: a valid out value.
    unsafe { NtUserTimer(opos_winabi::user::TIMER_SET_SYSTEM as usize, hwnd, TIMER_ID, t as usize, 0, &mut out as *mut u64 as usize) };
}

fn stop_timer(hwnd: usize) {
    let mut out = 0u64;
    // SAFETY: as above.
    unsafe { NtUserTimer(opos_winabi::user::TIMER_KILL_SYSTEM as usize, hwnd, TIMER_ID, 0, 0, &mut out as *mut u64 as usize) };
}

/// WM_SYSTIMER of the caret's timer (DefWindowProc): the blink.
pub fn blink(hwnd: usize) {
    let state = with(|c| c.filter(|c| c.hwnd == hwnd && c.hidden == 0 && !c.painting).map(|c| c.drawn));
    if crate::shell::caret_blink() != BLINK.load(core::sync::atomic::Ordering::Relaxed) {
        // Another process changed the blink time: start again with it,
        // the caret shown.
        stop_timer(hwnd);
        if state.is_some() {
            show_now(true);
        }
        start_timer(hwnd);
        return;
    }
    if let Some(drawn) = state {
        show_now(!drawn);
    }
}

/// BeginPaint of `hwnd`: the caret comes off it.
pub fn paint_begin(hwnd: usize) {
    let drawn = with(|c| match c {
        Some(c) if c.hwnd == hwnd => {
            c.painting = true;
            c.drawn
        }
        _ => false,
    });
    if drawn {
        // The window repaints what lies below: only forget the inversion
        // if the area is to be painted over; inverting back is exact.
        show_now(false);
    }
}

/// EndPaint of `hwnd`: the caret goes back.
pub fn paint_end(hwnd: usize) {
    let show = with(|c| match c {
        Some(c) if c.hwnd == hwnd && c.painting => {
            c.painting = false;
            c.hidden == 0
        }
        _ => false,
    });
    if show {
        show_now(true);
    }
}

/// The window is going: so is its caret.
pub fn window_destroyed(hwnd: usize) {
    if with(|c| c.is_some_and(|c| c.hwnd == hwnd)) {
        DestroyCaret();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCaret(hwnd: usize, _bitmap: usize, w: i32, h: i32) -> i32 {
    let Some(i) = query(hwnd) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    if i.thread != current_tid() {
        set_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    DestroyCaret();
    let c = Caret { tid: current_tid(), hwnd, w: if w <= 0 { 1 } else { w }, h: if h <= 0 { 1 } else { h }, x: 0, y: 0, hidden: 1, drawn: false, painting: false };
    CARETS.with(|v| v.push(c));
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyCaret() -> i32 {
    let hwnd = with(|c| c.map(|c| c.hwnd));
    let Some(hwnd) = hwnd else { return 0 };
    show_now(false);
    stop_timer(hwnd);
    let tid = current_tid();
    CARETS.with(|v| v.retain(|c| c.tid != tid));
    1
}

fn owns(c: &Caret, hwnd: usize) -> bool {
    hwnd == 0 || c.hwnd == hwnd
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowCaret(hwnd: usize) -> i32 {
    let r = with(|c| match c {
        Some(c) if owns(c, hwnd) => {
            if c.hidden > 0 {
                c.hidden -= 1;
            }
            Some((c.hidden == 0, c.hwnd, c.painting))
        }
        _ => None,
    });
    let Some((shown, h, painting)) = r else { return 0 };
    if shown && !painting {
        show_now(true);
        start_timer(h);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn HideCaret(hwnd: usize) -> i32 {
    let r = with(|c| match c {
        Some(c) if owns(c, hwnd) => {
            c.hidden += 1;
            Some(c.hwnd)
        }
        _ => None,
    });
    let Some(h) = r else { return 0 };
    show_now(false);
    stop_timer(h);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCaretPos(x: i32, y: i32) -> i32 {
    let r = with(|c| c.map(|c| (c.x == x && c.y == y, c.hidden == 0 && !c.painting, c.hwnd)));
    let Some((same, shown, h)) = r else { return 0 };
    if same {
        return 1;
    }
    show_now(false);
    with(|c| {
        if let Some(c) = c {
            c.x = x;
            c.y = y;
        }
    });
    if shown {
        show_now(true);
        start_timer(h);
    }
    1
}

/// # Safety
/// `p` points at a POINT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCaretPos(p: *mut [i32; 2]) -> i32 {
    if p.is_null() {
        return 0;
    }
    let pos = with(|c| c.map(|c| [c.x, c.y]));
    // SAFETY: the caller's POINT.
    unsafe { p.write(pos.unwrap_or([0, 0])) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCaretBlinkTime() -> u32 {
    crate::shell::caret_blink()
}

/// Sets the desktop's blink time (INFINITE: steady carets).
#[unsafe(no_mangle)]
pub extern "system" fn SetCaretBlinkTime(ms: u32) -> i32 {
    crate::shell::set_caret_blink(ms);
    let h = with(|c| c.filter(|c| c.hidden == 0).map(|c| c.hwnd));
    if let Some(h) = h {
        stop_timer(h);
        show_now(true);
        start_timer(h);
    }
    1
}
