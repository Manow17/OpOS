//! Moving and sizing windows by their frames, and the caption buttons:
//! DefWindowProc's WM_NCLBUTTONDOWN and WM_SYSCOMMAND (SC_MOVE, SC_SIZE,
//! SC_CLOSE), and Alt+F4.
//!
//! A press on the caption or a sizing border activates the window (as a
//! click does) and sends WM_SYSCOMMAND (SC_MOVE | HTCAPTION, or SC_SIZE
//! with the WMSZ_* edge), whose default handling runs a loop of its own
//! with the mouse captured: the first motion sends WM_ENTERSIZEMOVE; each
//! one sends WM_MOVING or WM_SIZING with the rectangle proposed (screen
//! coordinates, which the window may change) and moves the window (the
//! contents follow live, as with Windows's "show window contents while
//! dragging"); the button going up ends it, Esc puts the window back.
//!
//! Snap tiling (opos_winabi::snap) is part of the same loop, so it works
//! for every program: a top-level window with a sizing frame dragged by
//! its caption until the cursor reaches an edge or a corner of the screen
//! shows where it would go (a preview the compositor draws under it), and
//! goes there when the button goes up (the top edge maximizes, if the
//! window has a maximize box). A maximized or snapped window dragged by
//! its caption comes out of that state once the cursor has moved
//! SM_CXDRAG pixels: back to its normal size, under the cursor at the
//! same fraction of its width as before.
//! Then the capture goes (WM_CAPTURECHANGED), WM_EXITSIZEMOVE if the
//! window moved, and the window is brought to the top. Messages the loop
//! does not want are dispatched as usual. A click without motion was
//! measured on Windows 11 (activation, WM_SYSCOMMAND, WM_CAPTURECHANGED,
//! the final z-order change); the drags are win/tests/c/indrag.c, which
//! the host it was written on could not compare (it shows outlines while
//! dragging), so their order follows Windows's documentation. Windows
//! also posts WM_NCMOUSELEAVE after a click on the caption (DefWindowProc
//! tracks the mouse leaving the frame); OpOS does not track it yet.

use crate::focus;
use crate::input::{self, HTBOTTOMRIGHT, HTCAPTION, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON};
use crate::message::{self, Msg};
use crate::sys::*;
use crate::window::{self, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, send};
use opos_winabi::snap::{self, Target};

pub const WM_SYSCOMMAND: u32 = 0x0112;
const WM_SIZING: u32 = 0x0214;
const WM_MOVING: u32 = 0x0216;
const WM_ENTERSIZEMOVE: u32 = 0x0231;
const WM_EXITSIZEMOVE: u32 = 0x0232;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_QUIT: u32 = 0x0012;

const SC_SIZE: usize = 0xF000;
const SC_MOVE: usize = 0xF010;
const SC_MINIMIZE: usize = 0xF020;
const SC_MAXIMIZE: usize = 0xF030;
const SC_RESTORE: usize = 0xF120;
const SC_CLOSE: usize = 0xF060;
const SC_KEYMENU: usize = 0xF100;
const SC_MOUSEMENU: usize = 0xF090;

const VK_ESCAPE: usize = 0x1B;
const VK_RETURN: usize = 0x0D;
const VK_F4: usize = 0x73;
const VK_F10: usize = 0x79;
const VK_MENU: usize = 0x12;

/// Activates the top-level window of `hwnd` as a click does, unless it is
/// the active foreground window already.
fn click_activate(hwnd: usize) {
    let top = window::top_level(hwnd);
    if top != focus::active() || focus::foreground() != top {
        focus::activate(top, focus::How::Click);
    }
}

/// DefWindowProc's WM_NCLBUTTONDOWN at hit test `hit`, screen point `lp`.
pub fn nc_button_down(hwnd: usize, hit: isize, lp: isize) {
    match hit {
        HTCAPTION => {
            click_activate(hwnd);
            send(hwnd, WM_SYSCOMMAND, SC_MOVE | HTCAPTION as usize, lp, false);
        }
        HTLEFT..=HTBOTTOMRIGHT => {
            click_activate(hwnd);
            send(hwnd, WM_SYSCOMMAND, SC_SIZE + (hit - HTLEFT + 1) as usize, lp, false);
        }
        HTCLOSE | HTMINBUTTON | HTMAXBUTTON => {
            click_activate(hwnd);
            if track_button(hwnd, hit) {
                let cmd = match hit {
                    HTCLOSE => SC_CLOSE,
                    HTMINBUTTON => SC_MINIMIZE,
                    _ if maximized(hwnd) => SC_RESTORE,
                    _ => SC_MAXIMIZE,
                };
                send(hwnd, WM_SYSCOMMAND, cmd, lp, false);
            }
        }
        input::HTSYSMENU => {
            click_activate(hwnd);
            send(hwnd, WM_SYSCOMMAND, SC_MOUSEMENU | input::HTSYSMENU as usize, lp, false);
        }
        input::HTMENU => {
            click_activate(hwnd);
            send(hwnd, WM_SYSCOMMAND, SC_MOUSEMENU | input::HTMENU as usize, lp, false);
        }
        _ => {}
    }
}

fn maximized(hwnd: usize) -> bool {
    query(hwnd).is_some_and(|i| i.style & crate::minmax::WS_MAXIMIZE != 0)
}

/// DefWindowProc's WM_NCLBUTTONDBLCLK: a double click on the caption of a
/// window with a maximize box maximizes it, or restores it if it is
/// maximized.
pub fn nc_double_click(hwnd: usize, hit: isize, lp: isize) {
    if hit == HTCAPTION && query(hwnd).is_some_and(|i| i.style & opos_winabi::frame::WS_MAXIMIZEBOX != 0) {
        let cmd = if maximized(hwnd) { SC_RESTORE } else { SC_MAXIMIZE };
        send(hwnd, WM_SYSCOMMAND, cmd, lp, false);
    }
}

/// The next message of the thread (waits), or None for WM_QUIT (which is
/// put back for the program's own loop).
fn next() -> Option<Msg> {
    let m = message::next()?;
    if m.message == WM_QUIT {
        message::PostQuitMessage(m.wparam as i32);
        return None;
    }
    Some(m)
}

fn dispatch(m: &Msg) {
    // SAFETY: a message the thread took.
    unsafe {
        crate::keyboard::TranslateMessage(m);
        message::DispatchMessageW(m);
    }
}

/// Holds the mouse until the button goes up: whether it went up over the
/// caption button `hit` it went down on. The button is drawn pushed while
/// the cursor is over it (the frame's state, which the compositor draws).
fn track_button(hwnd: usize, hit: isize) -> bool {
    input::set_capture(hwnd);
    crate::paint::set_frame_button(hwnd, hit as u32, true);
    let mut inside = true;
    while input::capture() == hwnd {
        let Some(m) = next() else { break };
        match m.message {
            WM_LBUTTONUP | WM_NCLBUTTONUP => {
                inside = input::hit_test(hwnd, m.pt[0], m.pt[1]) == hit;
                break;
            }
            WM_MOUSEMOVE => {
                let over = input::hit_test(hwnd, m.pt[0], m.pt[1]) == hit;
                if over != inside {
                    inside = over;
                    crate::paint::set_frame_button(hwnd, hit as u32, over);
                }
            }
            _ => dispatch(&m),
        }
    }
    if input::capture() == hwnd {
        input::set_capture(0);
    }
    if window::exists(hwnd) {
        crate::paint::set_frame_button(hwnd, 0, false);
    }
    inside
}

/// The window's rectangle relative to its parent's client area, and that
/// origin on the screen.
fn rect_of(hwnd: usize) -> Option<([i32; 4], [i32; 2])> {
    let i = query(hwnd)?;
    let o = i.origin;
    Some(([i.window[0] - o[0], i.window[1] - o[1], i.window[2] - o[0], i.window[3] - o[1]], o))
}

/// How far the cursor moves before a drag pulls a maximized or snapped
/// window out (SM_CXDRAG, SM_CYDRAG).
const DRAG: i32 = 4;

/// The rectangle the preview shows for a drag's target: what is seen of
/// the window there.
fn preview_rect(t: Target) -> [i32; 4] {
    let work = crate::shell::work_area();
    match t {
        Target::Snap(z) => snap::rect(z, work),
        Target::Maximize => work,
    }
}

/// The window starts to move or change its size. (That ends a ClipCursor,
/// as on Windows.)
fn begin(hwnd: usize) {
    crate::cursor::ClipCursor(core::ptr::null());
    send(hwnd, WM_ENTERSIZEMOVE, 0, 0, false);
}

/// SC_MOVE and SC_SIZE: the loop (`edge` is WMSZ_* for sizing, 0 for
/// moving) from screen point `start`.
fn move_size(hwnd: usize, edge: usize, start: (i32, i32)) {
    let Some((mut orig, origin)) = rect_of(hwnd) else { return };
    let mut start = start;
    let snappable = crate::minmax::snappable(hwnd);
    let can_max = query(hwnd).is_some_and(|i| i.style & opos_winabi::frame::WS_MAXIMIZEBOX != 0);
    // A maximized or snapped window stays until the cursor has moved far
    // enough (only a caption drag pulls it out).
    let mut held = if edge == 0 { crate::minmax::drag_out_rect(hwnd) } else { None };
    if edge == 0 && held.is_none() && maximized(hwnd) {
        return;
    }
    // Where the window was before the drag, for a snap to remember.
    let mut before = orig;
    let mut target: Option<Target> = None;
    let mut dropped = false;
    input::set_capture(hwnd);
    let mut started = false;
    let mut last = start;
    let mut limits = None;
    while input::capture() == hwnd {
        let Some(m) = next() else { break };
        match m.message {
            WM_MOUSEMOVE => {
                let p = (m.pt[0], m.pt[1]);
                if p == last {
                    continue;
                }
                last = p;
                if let Some(normal) = held {
                    if (p.0 - start.0).abs() < DRAG && (p.1 - start.1).abs() < DRAG {
                        continue;
                    }
                    held = None;
                    let screen = [orig[0] + origin[0], orig[1] + origin[1], orig[2] + origin[0], orig[3] + origin[1]];
                    let (w, h) = (normal[2] - normal[0], normal[3] - normal[1]);
                    let (x, y) = snap::unsnap_origin(screen, start, p, w);
                    let y = y.max(crate::shell::work_area()[1]);
                    if !started {
                        started = true;
                        begin(hwnd);
                    }
                    crate::minmax::drag_out(hwnd, [x - origin[0], y - origin[1], x - origin[0] + w, y - origin[1] + h]);
                    let Some((r, _)) = rect_of(hwnd) else { break };
                    orig = r;
                    before = normal;
                    start = p;
                }
                if !started {
                    started = true;
                    begin(hwnd);
                    if edge != 0 {
                        // Sized by hand: no longer snapped.
                        crate::minmax::forget_snap(hwnd);
                    }
                }
                let (dx, dy) = (p.0 - start.0, p.1 - start.1);
                // The proposed rectangle, on the screen.
                let mut r = [orig[0] + origin[0], orig[1] + origin[1], orig[2] + origin[0], orig[3] + origin[1]];
                if edge == 0 {
                    r = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
                    send(hwnd, WM_MOVING, 0, &mut r as *mut _ as isize, false);
                } else {
                    let (lo, hi) = *limits.get_or_insert_with(|| window::track_limits(hwnd));
                    // WMSZ_LEFT 1, RIGHT 2, TOP 3, TOPLEFT 4, TOPRIGHT 5,
                    // BOTTOM 6, BOTTOMLEFT 7, BOTTOMRIGHT 8.
                    let left = matches!(edge, 1 | 4 | 7);
                    let right = matches!(edge, 2 | 5 | 8);
                    let top = matches!(edge, 3..=5);
                    let bottom = matches!(edge, 6..=8);
                    if left {
                        r[0] = (r[0] + dx).clamp(r[2] - hi[0], r[2] - lo[0]);
                    }
                    if right {
                        r[2] = (r[2] + dx).clamp(r[0] + lo[0], r[0] + hi[0]);
                    }
                    if top {
                        r[1] = (r[1] + dy).clamp(r[3] - hi[1], r[3] - lo[1]);
                    }
                    if bottom {
                        r[3] = (r[3] + dy).clamp(r[1] + lo[1], r[1] + hi[1]);
                    }
                    send(hwnd, WM_SIZING, edge, &mut r as *mut _ as isize, false);
                }
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | if edge == 0 { SWP_NOSIZE } else { 0 };
                window::set_pos_ex(hwnd, 0, r[0] - origin[0], r[1] - origin[1], r[2] - r[0], r[3] - r[1], flags, false);
                if edge == 0 && snappable {
                    let (sw, sh) = window::screen();
                    let t = snap::at(p.0, p.1, (sw, sh), crate::shell::work_area()).filter(|&t| t != Target::Maximize || can_max);
                    if t != target {
                        target = t;
                        crate::shell::set_preview(hwnd, t.map(preview_rect));
                    }
                }
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP => {
                dropped = true;
                break;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if m.wparam == VK_ESCAPE => {
                if started {
                    window::set_pos_ex(hwnd, 0, orig[0], orig[1], orig[2] - orig[0], orig[3] - orig[1], SWP_NOZORDER | SWP_NOACTIVATE, false);
                }
                break;
            }
            WM_KEYDOWN if m.wparam == VK_RETURN => {
                dropped = true;
                break;
            }
            _ => dispatch(&m),
        }
    }
    if input::capture() == hwnd {
        input::set_capture(0);
    }
    if target.is_some() && window::exists(hwnd) {
        crate::shell::set_preview(hwnd, None);
    }
    if started && dropped && window::exists(hwnd) {
        match target {
            Some(Target::Snap(z)) => crate::minmax::snap_to(hwnd, z, Some(before)),
            Some(Target::Maximize) => {
                crate::minmax::forget_snap(hwnd);
                crate::minmax::sys_command(hwnd, SC_MAXIMIZE);
                // Restored later to where the drag started.
                crate::minmax::set_normal(hwnd, before);
            }
            None => {}
        }
    }
    if started {
        send(hwnd, WM_EXITSIZEMOVE, 0, 0, false);
    }
    if window::exists(hwnd) {
        window::set_pos_ex(hwnd, 0, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE, false);
    }
}

/// DefWindowProc's WM_SYSCOMMAND.
pub fn sys_command(hwnd: usize, wp: usize, lp: isize) -> isize {
    let start = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    if crate::hooks::cbt(crate::hooks::HCBT_SYSCOMMAND, wp, lp) {
        return 0;
    }
    match wp & 0xFFF0 {
        // A maximized window is not sized; a drag of its caption pulls it
        // out (move_size).
        SC_SIZE if maximized(hwnd) => {}
        SC_MOVE => move_size(hwnd, 0, start),
        SC_SIZE => move_size(hwnd, wp & 0xF, start),
        SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE => crate::minmax::sys_command(hwnd, wp & 0xFFF0),
        snap::SC_SNAP => crate::minmax::snap_key(hwnd, lp as u32),
        SC_CLOSE => {
            send(hwnd, window::WM_CLOSE, 0, 0, false);
        }
        SC_KEYMENU => crate::menu::track::track_bar(hwnd, crate::menu::track::Start::Key(lp as u16)),
        SC_MOUSEMENU => {
            let sys = (wp & 0xF) as isize == input::HTSYSMENU;
            crate::menu::track::track_bar(hwnd, crate::menu::track::Start::Mouse(start.0, start.1, sys));
        }
        // SC_HSCROLL and SC_VSCROLL: the low bits are the hit test.
        0xF080 | 0xF070 => crate::controls::scrollbar::track_window_bar(hwnd, (wp & 0xF) as isize, lp),
        _ => {}
    }
    0
}

/// The key (VK_MENU or VK_F10) that went down alone, for the
/// WM_SYSCOMMAND SC_KEYMENU its release sends (0: none).
static MENU_KEY: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// DefWindowProc's key messages (as measured on Windows 11 by
/// win/tests/c/inhit.c): Alt or F10 pressed and released with no other
/// system key between sends WM_SYSCOMMAND SC_KEYMENU (0) to the window,
/// WM_SYSCHAR sends SC_KEYMENU with the character (Alt+Space, the system
/// menu's, to the top-level window; menus come later: nothing more
/// happens), and Alt+F4 closes the top-level window, but only when the
/// WM_SYSKEYDOWN came from the keyboard (one sent or posted does not).
pub fn key(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    use core::sync::atomic::Ordering::Relaxed;
    match msg {
        WM_SYSKEYDOWN => {
            if wp == VK_F4 && lp & (1 << 29) != 0 && crate::keyboard::from_input(msg, wp, lp) {
                send(window::top_level(hwnd), WM_SYSCOMMAND, SC_CLOSE, 0, false);
            }
            let alone = (wp == VK_MENU || wp == VK_F10) && lp & (1 << 30) == 0;
            if alone || MENU_KEY.load(Relaxed) != wp {
                MENU_KEY.store(if alone { wp } else { 0 }, Relaxed);
            }
        }
        WM_SYSKEYUP | WM_KEYUP => {
            if wp != 0 && MENU_KEY.swap(0, Relaxed) == wp {
                send(hwnd, WM_SYSCOMMAND, SC_KEYMENU, 0, false);
            }
        }
        WM_SYSCHAR => {
            let to = if wp & 0xFFFF == usize::from(b' ') { window::top_level(hwnd) } else { hwnd };
            send(to, WM_SYSCOMMAND, SC_KEYMENU, lp_char(wp), false);
        }
        _ => {}
    }
    0
}

fn lp_char(wp: usize) -> isize {
    (wp & 0xFFFF) as isize
}
