//! Monitors: GetMonitorInfo, EnumDisplayMonitors, MonitorFromPoint,
//! MonitorFromRect and MonitorFromWindow. There is one screen, so there is
//! one monitor, the primary one.
//!
//! Measured on Windows 11 (win/tests/c/monitors.c):
//!
//! * GetMonitorInfo takes only the exact sizes of MONITORINFO and
//!   MONITORINFOEX (ERROR_INVALID_PARAMETER for others), ends the device's
//!   name with one NUL and leaves the rest of its room alone.
//! * A rectangle without an area counts as the pixel at its corner; one
//!   that only touches the screen is not on it. The place of a minimized
//!   window is its normal one.
//! * EnumDisplayMonitors succeeds without a call when the rectangle has
//!   nothing on a monitor, and gives what the function gave otherwise. With
//!   a DC the rectangles are in its coordinates and within its clip box.

use crate::sys::*;
use crate::window;

/// The one monitor's handle.
const MONITOR: usize = 0x1_0001;

const MONITOR_DEFAULTTONULL: u32 = 0;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const MONITORINFOF_PRIMARY: u32 = 1;
const ERROR_INVALID_FLAGS: u32 = 1004;
const ERROR_INVALID_MONITOR_HANDLE: u32 = 1461;

type Rect = [i32; 4];
type MonitorEnumProc = unsafe extern "system" fn(usize, usize, *mut Rect, isize) -> i32;

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetClipBox(hdc: usize, out: *mut Rect) -> i32;
    fn GetDCOrgEx(hdc: usize, out: *mut [i32; 2]) -> i32;
}

/// The monitor's rectangle.
pub fn bounds() -> Rect {
    let (w, h) = window::screen();
    [0, 0, w, h]
}

fn common(a: Rect, b: Rect) -> Option<Rect> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// The monitor, or what `flags` say stands for none.
fn pick(on: bool, flags: u32) -> usize {
    if flags > MONITOR_DEFAULTTONEAREST {
        set_error(ERROR_INVALID_FLAGS);
        return 0;
    }
    if on || flags != MONITOR_DEFAULTTONULL { MONITOR } else { 0 }
}

/// Whether a rectangle is on the monitor.
fn on_monitor(r: Rect) -> bool {
    let r = if r[0] >= r[2] || r[1] >= r[3] { [r[0], r[1], r[0] + 1, r[1] + 1] } else { r };
    common(r, bounds()).is_some()
}

/// A POINT passed by value (x in the low half).
#[unsafe(no_mangle)]
pub extern "system" fn MonitorFromPoint(p: u64, flags: u32) -> usize {
    let (x, y) = (p as u32 as i32, (p >> 32) as u32 as i32);
    let b = bounds();
    pick((b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y), flags)
}

/// # Safety
/// `r` is null or points at a rectangle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MonitorFromRect(r: *const Rect, flags: u32) -> usize {
    // SAFETY: the caller's rectangle.
    let on = !r.is_null() && on_monitor(unsafe { r.read_unaligned() });
    pick(on, flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn MonitorFromWindow(hwnd: usize, flags: u32) -> usize {
    if hwnd == 0 || flags > MONITOR_DEFAULTTONEAREST {
        return pick(false, flags);
    }
    // (A child window is where its top-level window is.)
    let Some(i) = query(window::top_level(hwnd)).filter(|_| window::exists(hwnd)) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    let r = if i.style & crate::minmax::WS_MINIMIZE != 0 { crate::minmax::normal_rect(window::top_level(hwnd)) } else { i.window };
    pick(on_monitor(r), flags)
}

/// MONITORINFO, and the device's name of MONITORINFOEX after it.
#[repr(C)]
pub struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}

/// # Safety
/// `out` points at as many bytes as its first field says.
unsafe fn info(monitor: usize, out: *mut MonitorInfo, unit: usize) -> i32 {
    const NAME: usize = 32;
    let plain = size_of::<MonitorInfo>();
    // SAFETY: the structure begins with its size.
    let size = unsafe { (*out).size } as usize;
    if size != plain && size != plain + NAME * unit {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if monitor != MONITOR {
        set_error(ERROR_INVALID_MONITOR_HANDLE);
        return 0;
    }
    // SAFETY: the caller's structure, as large as its size says.
    unsafe {
        (*out).monitor = bounds();
        (*out).work = crate::shell::work_area();
        (*out).flags = MONITORINFOF_PRIMARY;
        if size > plain {
            let name = out.add(1).cast::<u8>();
            for (i, c) in crate::display::DEVICE.bytes().chain([0]).enumerate() {
                if unit == 1 { name.add(i).write(c) } else { name.cast::<u16>().add(i).write_unaligned(c.into()) }
            }
        }
    }
    1
}

/// # Safety
/// `out` points at a MONITORINFO or MONITORINFOEXW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMonitorInfoW(monitor: usize, out: *mut MonitorInfo) -> i32 {
    // SAFETY: the caller's.
    unsafe { info(monitor, out, 2) }
}

/// # Safety
/// `out` points at a MONITORINFO or MONITORINFOEXA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMonitorInfoA(monitor: usize, out: *mut MonitorInfo) -> i32 {
    // SAFETY: the caller's.
    unsafe { info(monitor, out, 1) }
}

/// # Safety
/// `clip` is null or points at a rectangle; `f` is a MONITORENUMPROC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayMonitors(hdc: usize, clip: *const Rect, f: MonitorEnumProc, lp: isize) -> i32 {
    let mut area = Some(bounds());
    if hdc != 0 {
        // The part of the monitor a window's DC draws on.
        let (mut org, mut visible) = ([0; 2], [0; 4]);
        // SAFETY: valid out structures.
        if crate::paint::WindowFromDC(hdc) == 0 || unsafe { GetDCOrgEx(hdc, &mut org) == 0 || GetClipBox(hdc, &mut visible) == 0 } {
            return 0;
        }
        let b = bounds();
        area = common([b[0] - org[0], b[1] - org[1], b[2] - org[0], b[3] - org[1]], visible);
    }
    if !clip.is_null() {
        // SAFETY: the caller's rectangle.
        let c = unsafe { clip.read_unaligned() };
        area = area.and_then(|a| common(a, c));
    }
    match area {
        // SAFETY: the caller's function; the rectangle lives through it.
        Some(mut r) => unsafe { f(MONITOR, hdc, &mut r, lp) },
        None => 1,
    }
}

/// InheritWindowMonitor: with one monitor every window is on it already.
#[unsafe(no_mangle)]
pub extern "system" fn InheritWindowMonitor(hwnd: usize, from: usize) -> i32 {
    if !window::exists(hwnd) || from != 0 && !window::exists(from) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    1
}
