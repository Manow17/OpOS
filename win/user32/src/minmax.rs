//! Minimizing, maximizing and restoring windows: ShowWindow's SW_MINIMIZE,
//! SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE, SW_FORCEMINIMIZE, SW_MAXIMIZE,
//! SW_RESTORE, SW_SHOWNORMAL and SW_SHOWDEFAULT; WM_SYSCOMMAND's
//! SC_MINIMIZE, SC_MAXIMIZE and SC_RESTORE; IsIconic, IsZoomed,
//! GetWindowPlacement and SetWindowPlacement.
//!
//! Measured on Windows 11 (win/tests/c/wndminmax.c), each a SetWindowPos
//! with SWP_STATECHANGED (0x8000) and SWP_FRAMECHANGED, the style's
//! WS_MINIMIZE or WS_MAXIMIZE changed first:
//!
//! * Maximizing sends WM_GETMINMAXINFO for the maximized size and place
//!   (the screen's size, the work area's with OpOS, and the frame around
//!   it), then the SetWindowPos, which repaints the frame and erases (as a
//!   new size does) and ends with WM_SIZE (SIZE_MAXIMIZED).
//! * Restoring a maximized window puts back its normal rectangle the same
//!   way (WM_SIZE SIZE_RESTORED).
//! * Minimizing takes the focus away first if it is in the window
//!   (WM_KILLFOCUS with NULL), moves the window to (-32000, -32000) at the
//!   minimized size (SM_CXMINIMIZED by SM_CYMINIMIZED: minimized windows
//!   are hidden, ARW_HIDE) with SWP_NOCOPYBITS, at the bottom of the
//!   z-order, its client area empty (WM_SIZE SIZE_MINIMIZED, 0 by 0);
//!   nothing is painted. SW_MINIMIZE hands activation to the next window
//!   below (WM_NCACTIVATE and WM_ACTIVATE then carry the minimized bit);
//!   SW_SHOWMINNOACTIVE and SW_SHOWMINIMIZED keep it.
//! * Restoring a minimized window asks it first (WM_QUERYOPEN, which can
//!   refuse); it comes back as a window that appears: activated after
//!   WM_NCCALCSIZE, painted whole (WM_NCPAINT 1), and afterwards, if it is
//!   the active window, given the focus if nobody has it and sent
//!   WM_ACTIVATE (WA_ACTIVE, NULL) again. A window minimized from
//!   maximized is restored to maximized (WPF_RESTORETOMAXIMIZED).
//! * A hidden window shown maximized or restored gets no WM_SHOWWINDOW:
//!   the state change shows it (SWP_SHOWWINDOW).
//!
//! The placement (the normal rectangle, the minimized and maximized
//! positions) is kept here, per window of this process, and so is snap
//! tiling's state (opos_winabi::snap): the zone a window is snapped to
//! and where it was before, which Win+arrow keys (WM_SYSCOMMAND SC_SNAP,
//! posted by the desktop shell) and a drag out of the zone go back to.

use crate::focus;
use crate::sys::*;
use crate::window::{self, send};
use alloc::vec::Vec;
use opos_winabi::snap::{self, Action, State, Zone};

pub const WS_MINIMIZE: u32 = 0x2000_0000;
pub const WS_MAXIMIZE: u32 = 0x0100_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_TOOLWINDOW: u32 = 0x80;
pub const SWP_STATECHANGED: u32 = 0x8000;
const SWP_NOCOPYBITS: u32 = 0x100;
const HWND_BOTTOM: usize = 1;

const SW_SHOWNORMAL: i32 = 1;
const SW_SHOWMINIMIZED: i32 = 2;
const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SW_SHOWMINNOACTIVE: i32 = 7;
const SW_RESTORE: i32 = 9;
const SW_SHOWDEFAULT: i32 = 10;
const SW_FORCEMINIMIZE: i32 = 11;

const WM_QUERYOPEN: u32 = 0x0013;
const WA_ACTIVE: usize = 1;
const WPF_SETMINPOSITION: u32 = 1;
const WPF_RESTORETOMAXIMIZED: u32 = 2;

/// Where a minimized window goes (minimized windows are not shown).
const MINIMIZED_AT: [i32; 2] = [-32000, -32000];

#[derive(Clone, Copy)]
struct Placement {
    hwnd: usize,
    /// The window rectangle when neither minimized nor maximized (parent
    /// coordinates), kept while it is.
    normal: Option<[i32; 4]>,
    min: Option<[i32; 2]>,
    /// Where a maximized window was moved to.
    max: Option<[i32; 2]>,
    /// Minimized from maximized: restoring maximizes.
    restore_max: bool,
    /// The zone the window is snapped to.
    snap: Option<Zone>,
    /// Where a snapped window was before (parent coordinates).
    before_snap: Option<[i32; 4]>,
}

static PLACEMENTS: Lock<Vec<Placement>> = Lock::new(Vec::new());

fn with<R>(hwnd: usize, f: impl FnOnce(&mut Placement) -> R) -> R {
    PLACEMENTS.with(|v| {
        let i = match v.iter().position(|p| p.hwnd == hwnd) {
            Some(i) => i,
            None => {
                v.push(Placement { hwnd, normal: None, min: None, max: None, restore_max: false, snap: None, before_snap: None });
                v.len() - 1
            }
        };
        f(&mut v[i])
    })
}

/// Forgets the placement of a window that goes.
pub fn forget(hwnd: usize) {
    PLACEMENTS.with(|v| v.retain(|p| p.hwnd != hwnd));
}

fn style(hwnd: usize) -> u32 {
    query(hwnd).map_or(0, |i| i.style)
}

/// The window's rectangle in its parent's client coordinates.
fn rect(hwnd: usize) -> Option<[i32; 4]> {
    let i = query(hwnd)?;
    let o = i.origin;
    Some([i.window[0] - o[0], i.window[1] - o[1], i.window[2] - o[0], i.window[3] - o[1]])
}

/// Keeps the normal rectangle of a window that is about to leave it.
fn keep_normal(hwnd: usize) {
    if style(hwnd) & (WS_MINIMIZE | WS_MAXIMIZE) == 0
        && let Some(r) = rect(hwnd)
    {
        with(hwnd, |p| p.normal = Some(r));
    }
}

/// Where a window is when neither minimized nor maximized.
pub fn normal_rect(hwnd: usize) -> [i32; 4] {
    with(hwnd, |p| p.normal).or_else(|| rect(hwnd)).unwrap_or([0; 4])
}

/// Where a maximized window is put when it moved while maximized (for
/// WM_GETMINMAXINFO's ptMaxPosition).
pub fn max_position(hwnd: usize) -> Option<[i32; 2]> {
    PLACEMENTS.with(|v| v.iter().find(|p| p.hwnd == hwnd).and_then(|p| p.max))
}

/// A maximized window was moved (not by a change of state).
pub fn moved(hwnd: usize, x: i32, y: i32) {
    if style(hwnd) & WS_MAXIMIZE != 0 {
        with(hwnd, |p| p.max = Some([x, y]));
    }
}

/// SetWindowLong changed the style: a window that is maximized by that alone
/// is so where it stands.
pub fn styled(hwnd: usize, old: u32, new: u32) {
    if new & !old & WS_MAXIMIZE != 0 {
        with(hwnd, |p| p.max = rect(hwnd).map(|r| [r[0], r[1]]));
    }
}

fn set_state(hwnd: usize, set: u32, clear: u32) {
    let s = style(hwnd);
    window::set_style_quietly(hwnd, (s & !clear) | set);
}

/// The focus leaves a window being minimized (WM_KILLFOCUS with NULL).
fn take_focus(hwnd: usize) {
    let f = focus::focus();
    if f != 0 && window::top_level(f) == window::top_level(hwnd) {
        focus::set_focus(0);
    }
}

fn maximize(hwnd: usize) {
    keep_normal(hwnd);
    let hidden = style(hwnd) & WS_VISIBLE == 0;
    let (size, pos) = window::max_size(hwnd);
    set_state(hwnd, WS_MAXIMIZE, WS_MINIMIZE);
    let flags = SWP_STATECHANGED | window::SWP_FRAMECHANGED | if hidden { window::SWP_SHOWWINDOW } else { 0 };
    window::set_pos_state(hwnd, 0, pos[0], pos[1], size[0], size[1], flags, true, Some(false));
    window::sized_once(hwnd);
}

fn restore_from_max(hwnd: usize) {
    let hidden = style(hwnd) & WS_VISIBLE == 0;
    set_state(hwnd, 0, WS_MAXIMIZE);
    let r = normal_rect(hwnd);
    let flags = SWP_STATECHANGED | window::SWP_FRAMECHANGED | if hidden { window::SWP_SHOWWINDOW } else { 0 };
    window::set_pos_state(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], flags, true, Some(false));
    // (WM_GETMINMAXINFO on the way still says where it was.)
    with(hwnd, |p| p.max = None);
    window::sized_once(hwnd);
}

fn minimize(hwnd: usize, cmd: i32) {
    let s = style(hwnd);
    keep_normal(hwnd);
    with(hwnd, |p| {
        p.restore_max = s & WS_MAXIMIZE != 0;
        p.max = None;
        p.min = Some(MINIMIZED_AT);
    });
    let hand_on = matches!(cmd, SW_MINIMIZE | SW_FORCEMINIMIZE) && focus::active() == hwnd;
    let next = if hand_on { focus::successor(hwnd) } else { 0 };
    take_focus(hwnd);
    set_state(hwnd, WS_MINIMIZE, WS_MAXIMIZE);
    let activate = cmd == SW_SHOWMINIMIZED;
    let flags = SWP_STATECHANGED | SWP_NOCOPYBITS | window::SWP_FRAMECHANGED | window::SWP_SHOWWINDOW | if activate { 0 } else { window::SWP_NOACTIVATE };
    let (cx, cy) = (window::CX_MINIMIZED, window::CY_MINIMIZED);
    window::set_pos_state(hwnd, HWND_BOTTOM, MINIMIZED_AT[0], MINIMIZED_AT[1], cx, cy, flags, activate, Some(false));
    window::sized_once(hwnd);
    if hand_on && window::exists(hwnd) && focus::active() == hwnd {
        focus::set_active(next);
    }
}

fn unminimize(hwnd: usize, to_max: bool) {
    let hidden = style(hwnd) & WS_VISIBLE == 0;
    let max = to_max.then(|| window::max_size(hwnd));
    if send(hwnd, WM_QUERYOPEN, 0, 0, false) == 0 || !window::exists(hwnd) {
        return;
    }
    let r = match max {
        Some((size, pos)) => {
            set_state(hwnd, WS_MAXIMIZE, WS_MINIMIZE);
            [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1]]
        }
        None => {
            set_state(hwnd, 0, WS_MINIMIZE);
            normal_rect(hwnd)
        }
    };
    let flags = SWP_STATECHANGED | SWP_NOCOPYBITS | window::SWP_FRAMECHANGED | if hidden { window::SWP_SHOWWINDOW } else { 0 };
    window::set_pos_state(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], flags, true, Some(true));
    window::sized_once(hwnd);
    if window::exists(hwnd) && focus::active() == hwnd {
        if focus::focus() == 0 {
            focus::set_focus(hwnd);
        }
        send(hwnd, focus::WM_ACTIVATE, WA_ACTIVE, 0, false);
    }
}

/// A window made with WS_MINIMIZE or WS_MAXIMIZE (in `made`, of which the
/// first counts) goes into that state, hidden: as ShowWindow does it, but
/// not activated, in its place among the windows, and not shown (measured,
/// win/tests/c/wndfull.c).
pub fn made(hwnd: usize, made: u32) {
    let quiet = SWP_STATECHANGED | window::SWP_FRAMECHANGED | window::SWP_NOACTIVATE;
    set_state(hwnd, 0, WS_MINIMIZE | WS_MAXIMIZE);
    keep_normal(hwnd);
    if made & WS_MINIMIZE != 0 {
        with(hwnd, |p| {
            p.restore_max = made & WS_MAXIMIZE != 0;
            p.min = Some(MINIMIZED_AT);
        });
        set_state(hwnd, WS_MINIMIZE, 0);
        let (cx, cy) = (window::CX_MINIMIZED, window::CY_MINIMIZED);
        window::set_pos_state(hwnd, HWND_BOTTOM, MINIMIZED_AT[0], MINIMIZED_AT[1], cx, cy, quiet | SWP_NOCOPYBITS, false, Some(false));
    } else {
        let (size, pos) = window::max_size(hwnd);
        set_state(hwnd, WS_MAXIMIZE, 0);
        window::set_pos_state(hwnd, 0, pos[0], pos[1], size[0], size[1], quiet, false, Some(false));
        if made & window::WS_CHILD != 0 {
            with(hwnd, |p| p.max = Some(pos));
        }
    }
    window::sized_once(hwnd);
}

/// ShowWindow's commands that change a window's state: what was done
/// (whether the window was visible), or None for the others (and for
/// those that change nothing here: shown as usual).
pub fn show(hwnd: usize, cmd: i32) -> Option<bool> {
    let s = style(hwnd);
    let was = s & WS_VISIBLE != 0;
    let (min, max) = (s & WS_MINIMIZE != 0, s & WS_MAXIMIZE != 0);
    match cmd {
        SW_MINIMIZE | SW_SHOWMINIMIZED | SW_SHOWMINNOACTIVE | SW_FORCEMINIMIZE => {
            if !(min && was) {
                minimize(hwnd, cmd);
            }
        }
        SW_MAXIMIZE => {
            if min {
                unminimize(hwnd, true);
            } else if !(max && was) {
                maximize(hwnd);
            }
        }
        SW_RESTORE | SW_SHOWNORMAL | SW_SHOWDEFAULT => {
            if min {
                unminimize(hwnd, with(hwnd, |p| p.restore_max));
            } else if max {
                restore_from_max(hwnd);
            } else {
                return None;
            }
        }
        _ => return None,
    }
    Some(was)
}

// ------------------------------------------------------------- snapping ----

/// The zone a window is snapped to.
pub fn snapped(hwnd: usize) -> Option<Zone> {
    PLACEMENTS.with(|v| v.iter().find(|p| p.hwnd == hwnd).and_then(|p| p.snap))
}

/// Whether a window can be snapped: a top-level window with a sizing
/// frame.
pub fn snappable(hwnd: usize) -> bool {
    query(hwnd).is_some_and(|i| i.parent == 0 && opos_winabi::frame::sizing(i.style, i.flags & opos_winabi::user::LEGACY_FRAME != 0))
}

fn invisible(hwnd: usize) -> i32 {
    query(hwnd).map_or(0, |i| opos_winabi::frame::invisible(i.style, i.ex_style, i.flags & opos_winabi::user::LEGACY_FRAME != 0))
}

/// The window rectangle of `hwnd` snapped to `zone` of the work area.
pub fn snap_rect(hwnd: usize, zone: Zone) -> [i32; 4] {
    snap::window_rect(snap::rect(zone, crate::shell::work_area()), invisible(hwnd))
}

/// Snaps a normal, snapped or maximized window to `zone`. `before` is
/// where it was before (a drag's starting place); by default where it is
/// now, or its normal rectangle if it is maximized. A window snapped
/// already keeps the place it had before its first snap.
pub fn snap_to(hwnd: usize, zone: Zone, before: Option<[i32; 4]>) {
    let s = style(hwnd);
    if s & WS_MINIMIZE != 0 || !snappable(hwnd) {
        return;
    }
    let max = s & WS_MAXIMIZE != 0;
    if snapped(hwnd).is_none() {
        let b = before.unwrap_or_else(|| if max { normal_rect(hwnd) } else { rect(hwnd).unwrap_or([0; 4]) });
        with(hwnd, |p| p.before_snap = Some(b));
    }
    let r = snap_rect(hwnd, zone);
    let mut flags = window::SWP_NOZORDER | window::SWP_NOACTIVATE;
    if max {
        set_state(hwnd, 0, WS_MAXIMIZE);
        with(hwnd, |p| p.max = None);
        flags |= SWP_STATECHANGED | window::SWP_FRAMECHANGED;
    }
    window::set_pos_state(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], flags, false, Some(false));
    with(hwnd, |p| {
        p.snap = Some(zone);
        p.normal = Some(r);
    });
    window::sized_once(hwnd);
}

/// How much of a window's top edge must be in the work area for the mouse
/// to reach it.
const REACH: [i32; 2] = [64, 31];

/// A window at `r` that could be reached on a screen as large as `largest`
/// and cannot be in the work area `a`: where it goes, moved as little as it
/// can be. (One that was put outside the screen stays there.)
fn brought_in(r: [i32; 4], a: [i32; 4], largest: (i32, i32)) -> Option<[i32; 4]> {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let there = r[0] < largest.0 && r[1] < largest.1 && r[2] > 0 && r[3] > 0;
    let seen = |lo: i32, len: i32, from: i32, to: i32| (lo + len).min(to) - lo.max(from);
    let reached = seen(r[0], w, a[0], a[2]) >= REACH[0].min(w) && r[1] + REACH[1].min(h) <= a[3];
    if !there || reached {
        return None;
    }
    let into = |v: i32, len: i32, from: i32, to: i32| v.min(to - len).max(from);
    let (x, y) = (into(r[0], w, a[0], a[2]), into(r[1], h, a[1], a[3]));
    Some([x, y, x + w, y + h])
}

/// The screen or the work area has another size: a maximized window fills
/// it again, a snapped one its zone, and one that can no longer be reached
/// comes in; so do the places they go back to. `largest`: the largest
/// screen the window may have been put on.
pub fn refit(hwnd: usize, largest: (i32, i32)) {
    let Some(i) = query(hwnd).filter(|i| i.parent == 0) else { return };
    // (The dock itself, and what else floats above, may be over its room.)
    let floats = i.ex_style & (WS_EX_TOPMOST | WS_EX_TOOLWINDOW) != 0;
    let area = if floats { [0, 0, window::screen().0, window::screen().1] } else { crate::shell::work_area() };
    PLACEMENTS.with(|v| {
        if let Some(p) = v.iter_mut().find(|p| p.hwnd == hwnd) {
            for r in [&mut p.normal, &mut p.before_snap].into_iter().flatten() {
                *r = brought_in(*r, area, largest).unwrap_or(*r);
            }
        }
    });
    let mut flags = window::SWP_NOZORDER | window::SWP_NOACTIVATE;
    let to = if i.style & WS_MINIMIZE != 0 {
        None
    } else if i.style & WS_MAXIMIZE != 0 {
        with(hwnd, |p| p.max = None);
        let ([w, h], [x, y]) = window::max_size(hwnd);
        // (What makes room for the dock, inside a rectangle that may well
        // be the same.)
        flags |= SWP_STATECHANGED;
        Some([x, y, x + w, y + h])
    } else if let Some(zone) = snapped(hwnd) {
        let r = snap_rect(hwnd, zone);
        with(hwnd, |p| p.normal = Some(r));
        Some(r)
    } else {
        brought_in(i.window, area, largest)
    };
    if let Some(r) = to.filter(|r| *r != i.window || flags & SWP_STATECHANGED != 0) {
        window::set_pos_state(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], flags, false, Some(false));
    }
}

/// Sets the normal rectangle a window is restored to.
pub fn set_normal(hwnd: usize, r: [i32; 4]) {
    with(hwnd, |p| p.normal = Some(r));
}

/// The window is no longer snapped (moved or sized by other means).
pub fn forget_snap(hwnd: usize) {
    PLACEMENTS.with(|v| {
        if let Some(p) = v.iter_mut().find(|p| p.hwnd == hwnd) {
            p.snap = None;
            p.before_snap = None;
        }
    });
}

/// The rectangle a drag pulls a maximized or snapped window out to: its
/// normal one, or where it was before it was snapped (None: neither).
pub fn drag_out_rect(hwnd: usize) -> Option<[i32; 4]> {
    let s = style(hwnd);
    if s & WS_MINIMIZE != 0 || query(hwnd).is_none_or(|i| i.parent != 0) {
        return None;
    }
    if s & WS_MAXIMIZE != 0 {
        return Some(normal_rect(hwnd));
    }
    snapped(hwnd)?;
    with(hwnd, |p| p.before_snap)
}

/// A drag pulls a maximized or snapped window out: it goes to `r` (its
/// normal size, under the cursor), neither maximized nor snapped.
pub fn drag_out(hwnd: usize, r: [i32; 4]) {
    let max = style(hwnd) & WS_MAXIMIZE != 0;
    forget_snap(hwnd);
    let mut flags = window::SWP_NOZORDER | window::SWP_NOACTIVATE;
    if max {
        set_state(hwnd, 0, WS_MAXIMIZE);
        flags |= SWP_STATECHANGED | window::SWP_FRAMECHANGED;
    }
    window::set_pos_state(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], flags, false, Some(false));
    with(hwnd, |p| {
        p.max = None;
        p.normal = Some(r);
    });
    window::sized_once(hwnd);
}

/// Puts a snapped window back where it was before it was snapped.
fn unsnap(hwnd: usize) {
    let Some(b) = with(hwnd, |p| p.before_snap) else { return };
    forget_snap(hwnd);
    window::set_pos(hwnd, 0, b[0], b[1], b[2] - b[0], b[3] - b[1], window::SWP_NOZORDER | window::SWP_NOACTIVATE);
    with(hwnd, |p| p.normal = Some(b));
}

/// WM_SYSCOMMAND SC_SNAP: Win and arrow key `vk` (opos_winabi::snap::key).
/// Minimizing and maximizing need the caption's boxes, snapping a sizing
/// frame.
pub fn snap_key(hwnd: usize, vk: u32) {
    let s = style(hwnd);
    if s & WS_MINIMIZE != 0 || !snappable(hwnd) {
        return;
    }
    let state = if s & WS_MAXIMIZE != 0 {
        State::Maximized
    } else if let Some(z) = snapped(hwnd) {
        State::Snapped(z)
    } else {
        State::Normal
    };
    match snap::key(state, vk) {
        Action::None => {}
        Action::Snap(z) => snap_to(hwnd, z, None),
        Action::Maximize => {
            if s & opos_winabi::frame::WS_MAXIMIZEBOX != 0 {
                show(hwnd, SW_MAXIMIZE);
            }
        }
        Action::Restore => {
            if s & WS_MAXIMIZE != 0 {
                show(hwnd, SW_RESTORE);
            } else {
                unsnap(hwnd);
            }
        }
        Action::Minimize => {
            if s & opos_winabi::frame::WS_MINIMIZEBOX != 0 {
                show(hwnd, SW_MINIMIZE);
            }
        }
    }
}

/// WM_SYSCOMMAND's SC_MINIMIZE, SC_MAXIMIZE and SC_RESTORE.
pub fn sys_command(hwnd: usize, sc: usize) {
    let cmd = match sc {
        0xF020 => SW_MINIMIZE,
        0xF030 => SW_MAXIMIZE,
        _ => SW_RESTORE,
    };
    show(hwnd, cmd);
}

#[unsafe(no_mangle)]
pub extern "system" fn IsIconic(hwnd: usize) -> i32 {
    i32::from(style(hwnd) & WS_MINIMIZE != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsZoomed(hwnd: usize) -> i32 {
    i32::from(style(hwnd) & WS_MAXIMIZE != 0)
}

/// WINDOWPLACEMENT.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WindowPlacement {
    length: u32,
    flags: u32,
    show: u32,
    min: [i32; 2],
    max: [i32; 2],
    normal: [i32; 4],
}

/// GetWindowPlacement: the state (SW_SHOWMINIMIZED, SW_SHOWMAXIMIZED,
/// else SW_SHOWNORMAL), WPF_RESTORETOMAXIMIZED while maximized or after
/// minimizing from maximized (until minimized again from normal, or
/// placed), the minimized and maximized positions ((-1, -1) until there
/// are), and the normal rectangle.
///
/// # Safety
/// `p` must be null or point at a WINDOWPLACEMENT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowPlacement(hwnd: usize, p: *mut WindowPlacement) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    if p.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let s = style(hwnd);
    let (min, max) = (s & WS_MINIMIZE != 0, s & WS_MAXIMIZE != 0);
    let pl = with(hwnd, |p| *p);
    // A snapped window's normal place is where it was before (as Windows
    // reports it).
    let normal = match pl.before_snap {
        Some(b) if pl.snap.is_some() => b,
        _ if min || max => normal_rect(hwnd),
        _ => rect(hwnd).unwrap_or([0; 4]),
    };
    // SAFETY: the caller's structure.
    unsafe {
        (*p).flags = if max || pl.restore_max { WPF_RESTORETOMAXIMIZED } else { 0 };
        (*p).show = if min {
            SW_SHOWMINIMIZED as u32
        } else if max {
            SW_MAXIMIZE as u32
        } else {
            SW_SHOWNORMAL as u32
        };
        (*p).min = pl.min.unwrap_or([-1, -1]);
        (*p).max = pl.max.unwrap_or([-1, -1]);
        (*p).normal = normal;
    }
    1
}

/// SetWindowPlacement: the normal rectangle and the minimized position
/// (if WPF_SETMINPOSITION) are taken, then the window is put in the state
/// asked for: a normal window placed normal is moved there (SWP_NOZORDER
/// | SWP_NOACTIVATE); placed maximized, moved there first and maximized.
///
/// # Safety
/// `p` must be null or point at a WINDOWPLACEMENT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowPlacement(hwnd: usize, p: *const WindowPlacement) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    if p.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    let w = unsafe { p.read_unaligned() };
    let cmd = w.show as i32;
    let minimizing = matches!(cmd, SW_MINIMIZE | SW_SHOWMINIMIZED | SW_SHOWMINNOACTIVE | SW_FORCEMINIMIZE);
    with(hwnd, |pl| {
        pl.normal = Some(w.normal);
        pl.min = (w.flags & WPF_SETMINPOSITION != 0).then_some(w.min);
        pl.max = None;
        pl.restore_max = minimizing && w.flags & WPF_RESTORETOMAXIMIZED != 0;
        pl.snap = None;
        pl.before_snap = None;
    });
    let s = style(hwnd);
    if s & (WS_MINIMIZE | WS_MAXIMIZE) == 0 {
        let r = w.normal;
        window::set_pos(hwnd, 0, r[0], r[1], r[2] - r[0], r[3] - r[1], window::SWP_NOZORDER | window::SWP_NOACTIVATE);
    }
    window::ShowWindow(hwnd, cmd);
    1
}
