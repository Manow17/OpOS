//! DPI awareness. The screen always has 96 DPI, so awareness changes no
//! coordinate here; programs still declare it, ask for it and stop if the
//! answers do not agree, so it is kept as Windows keeps it.
//!
//! Measured on Windows 11 (win/tests/c/dpiaware.c):
//!
//! * A context's handle says what it is: the awareness in the low bits, the
//!   DPI above them (none for the two per-monitor ones), and a bit for GDI
//!   scaling. The documented constants (-1 to -5) stand for them.
//! * A process's awareness is set once, by its manifest or by a call; later
//!   calls fail with ERROR_ACCESS_DENIED, but SetProcessDPIAware always says
//!   yes. Neither windows made before nor questions asked stand in its way.
//! * A thread has the process's awareness until it sets its own; what
//!   SetThreadDpiAwarenessContext gives back then has the bit that undoes
//!   it. IsProcessDPIAware answers for the calling thread.
//! * Metrics for a DPI: buttons, scroll bars, icons and fonts grow with it,
//!   rounded half up; a caption is a pixel more than its button and a menu
//!   than its box; the padded border is 4 and the sizing frame 3 and a
//!   border's width. Borders and edges stay as they are.

use crate::sys::*;
use crate::window;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::frame;

/// The screen's DPI.
pub const DPI: u32 = 96;

const UNAWARE: usize = 0x6010;
const SYSTEM: usize = 0x6011;
const PER_MONITOR: usize = 0x12;
const PER_MONITOR_V2: usize = 0x22;
const GDI_SCALED: usize = 0x4000_6010;
/// In what SetThreadDpiAwarenessContext gives back: the thread had the
/// process's.
const AS_PROCESS: usize = 0x8000_0000;

/// DPI_AWARENESS_INVALID.
const INVALID: i32 = -1;

/// The context a handle stands for.
fn context(h: usize) -> Option<usize> {
    match h as isize {
        -1 => Some(UNAWARE),
        -2 => Some(SYSTEM),
        -3 => Some(PER_MONITOR),
        -4 => Some(PER_MONITOR_V2),
        -5 => Some(GDI_SCALED),
        _ => Some(h & !AS_PROCESS).filter(|c| [UNAWARE, SYSTEM, PER_MONITOR, PER_MONITOR_V2, GDI_SCALED].contains(c)),
    }
}

fn awareness(c: usize) -> i32 {
    (c & 3) as i32
}

// --------------------------------------------------------- the process's ----

/// The process's context as a call or the manifest set it; 0: nobody did.
static PROCESS: AtomicUsize = AtomicUsize::new(NOT_READ);
const NOT_READ: usize = usize::MAX;

/// What was set for the process, the manifest read the first time.
fn declared() -> usize {
    let c = PROCESS.load(Ordering::Acquire);
    if c != NOT_READ {
        return c;
    }
    // SAFETY: a plain call.
    let error = unsafe { GetLastError() };
    let c = crate::resource(0, RT_MANIFEST, 1).and_then(from_manifest).unwrap_or(0);
    set_error(error); // (a program without a manifest does not hear of it)
    match PROCESS.compare_exchange(NOT_READ, c, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => c,
        Err(now) => now,
    }
}

const RT_MANIFEST: usize = 24;

/// What the element `name` of a manifest contains.
fn element<'a>(text: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let at = |t: &[u8], what: &[u8]| t.windows(what.len()).position(|w| w == what);
    let mut rest = text;
    loop {
        let i = at(rest, name)? + name.len();
        let opens = i > name.len() && matches!(rest[i - name.len() - 1], b'<' | b':');
        rest = &rest[i..];
        if opens && matches!(rest.first(), Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            let from = at(rest, b">")? + 1;
            let to = at(&rest[from..], b"</")?;
            return Some(&rest[from..from + to]);
        }
    }
}

/// The context a manifest asks for: the first name `dpiAwareness` lists that
/// is one, else what `dpiAware` says.
fn from_manifest(text: &[u8]) -> Option<usize> {
    let is = |v: &[u8], names: &[&str]| names.iter().any(|n| v.trim_ascii().eq_ignore_ascii_case(n.as_bytes()));
    let first = |v: &[u8]| {
        v.split(|&c| c == b',').find_map(|v| match v {
            v if is(v, &["permonitorv2"]) => Some(PER_MONITOR_V2),
            v if is(v, &["permonitor"]) => Some(PER_MONITOR),
            v if is(v, &["system"]) => Some(SYSTEM),
            v if is(v, &["unaware"]) => Some(UNAWARE),
            _ => None,
        })
    };
    if let Some(c) = element(text, b"dpiAwareness").and_then(first) {
        return Some(c);
    }
    match element(text, b"dpiAware")? {
        v if is(v, &["true"]) => Some(SYSTEM),
        v if is(v, &["true/pm", "per monitor"]) => Some(PER_MONITOR),
        v if is(v, &["false"]) => Some(UNAWARE),
        _ => None,
    }
}

fn process() -> usize {
    match declared() {
        0 => UNAWARE,
        c => c,
    }
}

/// Sets the process's context if nobody has.
fn declare(c: usize) -> bool {
    declared() == 0 && PROCESS.compare_exchange(0, c, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDpiAwarenessContext(value: usize) -> i32 {
    let Some(c) = context(value) else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if !declare(c) {
        set_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDPIAware() -> i32 {
    declare(SYSTEM);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn IsProcessDPIAware() -> i32 {
    i32::from(awareness(thread()) != 0)
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessId(process: usize) -> u32;
}

/// GetDpiAwarenessContextForProcess: another process's is not known here,
/// and is said to be the usual one.
#[unsafe(no_mangle)]
pub extern "system" fn GetDpiAwarenessContextForProcess(handle: usize) -> usize {
    // SAFETY: plain calls.
    if handle == 0 || unsafe { GetProcessId(handle) == GetCurrentProcessId() } { process() } else { UNAWARE }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDpiForProcess(_handle: usize) -> u32 {
    DPI
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiForSystem() -> u32 {
    DPI
}

// -------------------------------------------------------- the thread's ----

fn thread() -> usize {
    match crate::message::thread_dpi() {
        Some(0) | None => process(),
        Some(c) => c,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadDpiAwarenessContext() -> usize {
    thread()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDpiAwarenessContext(value: usize) -> usize {
    let Some(c) = context(value) else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let own = if value as isize >= 0 && value & AS_PROCESS != 0 { 0 } else { c };
    match crate::message::set_thread_dpi(own) {
        0 => process() | AS_PROCESS,
        old => old,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidDpiAwarenessContext(value: usize) -> i32 {
    if context(value).is_none() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn AreDpiAwarenessContextsEqual(a: usize, b: usize) -> i32 {
    i32::from(context(a).is_some() && context(a) == context(b))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAwarenessFromDpiAwarenessContext(value: usize) -> i32 {
    context(value).map_or(INVALID, awareness)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiFromDpiAwarenessContext(value: usize) -> u32 {
    context(value).map_or(0, |c| (c >> 8) as u32 & 0xFFFF)
}

// ------------------------------------------------------------- windows ----

/// The windows made by threads with a context of their own.
static WINDOWS: Lock<Vec<(usize, usize)>> = Lock::new(Vec::new());

/// The calling thread has made `hwnd`.
pub fn window_made(hwnd: usize) {
    if let Some(c) = crate::message::thread_dpi().filter(|&c| c != 0) {
        WINDOWS.with(|v| v.push((hwnd, c)));
    }
}

pub fn forget(hwnd: usize) {
    WINDOWS.with(|v| v.retain(|w| w.0 != hwnd));
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowDpiAwarenessContext(hwnd: usize) -> usize {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let own = WINDOWS.with(|v| v.iter().find(|w| w.0 == hwnd).map(|w| w.1));
    let mut pid = 0;
    // SAFETY: a valid out value; a plain call.
    let ours = unsafe {
        window::GetWindowThreadProcessId(hwnd, &mut pid);
        pid == GetCurrentProcessId()
    };
    own.unwrap_or_else(|| if ours { process() } else { UNAWARE })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiForWindow(hwnd: usize) -> u32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    DPI
}

/// EnableNonClientDpiScaling is for a window of a per-monitor aware thread
/// that is being made (WM_NCCREATE); there is nothing to scale.
#[unsafe(no_mangle)]
pub extern "system" fn EnableNonClientDpiScaling(hwnd: usize) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    i32::from(GetWindowDpiAwarenessContext(hwnd) == PER_MONITOR && query(hwnd).is_some_and(|i| i.flags & opos_winabi::user::NEED_SIZE != 0))
}

/// The conversions between a window's pixels and the screen's: the same
/// ones; whether the point is in the window.
///
/// # Safety
/// `p` points at a point.
unsafe fn same_point(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    let Some(i) = query(if hwnd == 0 { window::DESKTOP } else { hwnd }) else { return 0 };
    // SAFETY: the caller's point.
    let [x, y] = unsafe { p.read_unaligned() };
    i32::from((i.window[0]..i.window[2]).contains(&x) && (i.window[1]..i.window[3]).contains(&y))
}

/// # Safety
/// `p` points at a point.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogicalToPhysicalPoint(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    // SAFETY: the caller's.
    unsafe { same_point(hwnd, p) }
}

/// # Safety
/// `p` points at a point.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PhysicalToLogicalPoint(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    // SAFETY: the caller's.
    unsafe { same_point(hwnd, p) }
}

/// # Safety
/// `p` points at a point.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogicalToPhysicalPointForPerMonitorDPI(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    // SAFETY: the caller's.
    unsafe { same_point(hwnd, p) }
}

/// # Safety
/// `p` points at a point.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PhysicalToLogicalPointForPerMonitorDPI(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    // SAFETY: the caller's.
    unsafe { same_point(hwnd, p) }
}

// ------------------------------------------------------ sizes for a DPI ----

/// A size at 96 DPI at another (or a font's height, below zero).
pub fn scale(v: i32, dpi: u32) -> i32 {
    let n = (i64::from(v.abs()) * i64::from(dpi) + i64::from(DPI / 2)) / i64::from(DPI);
    n as i32 * v.signum()
}

/// The sizing frame and its padding.
fn sizing(dpi: u32) -> i32 {
    frame::CX_SIZEFRAME - frame::CX_BORDER + scale(frame::CX_BORDER, dpi) + scale(frame::CX_PADDEDBORDER, dpi)
}

/// A caption button's width, which stays even.
pub fn button(dpi: u32) -> i32 {
    2 * scale(frame::CX_SIZE / 2, dpi)
}

/// How much wider the frame, and higher the caption, is than at 96 DPI.
fn wider(dpi: u32) -> i32 {
    sizing(dpi) - sizing(DPI)
}

fn higher(dpi: u32) -> i32 {
    scale(frame::CY_SIZE, dpi) - frame::CY_SIZE
}

/// GetSystemMetricsForDpi. (The smallest width of a window with a caption
/// and the size of a menu's check mark are Windows's only at 96 DPI: it
/// takes them from its fonts.)
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32 {
    if dpi == 0 {
        return 0;
    }
    let v = window::GetSystemMetrics(index);
    match index {
        // Scroll bars, icons, cursors, buttons, the menu's boxes and check marks, the icons' grid.
        2 | 3 | 9..=14 | 20 | 21 | 31 | 38 | 39 | 49 | 50 | 52..=55 | 71 | 72 | 92 => scale(v, dpi),
        30 => button(dpi),
        4 | 51 => v + higher(dpi),
        15 => scale(v - 1, dpi) + 1,
        32 | 33 => v + wider(dpi) - if window::legacy() { 0 } else { scale(frame::CX_PADDEDBORDER, dpi) - frame::CX_PADDEDBORDER },
        28 | 34 => scale(v, dpi),
        29 | 35 => v + higher(dpi) + 2 * wider(dpi),
        61 | 62 => v + 2 * wider(dpi),
        _ => v,
    }
}

/// # Safety
/// `r` is null or points at a rectangle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRectExForDpi(r: *mut [i32; 4], style: u32, menu: i32, ex: u32, dpi: u32) -> i32 {
    // SAFETY: forwarded.
    if dpi == 0 || unsafe { window::AdjustWindowRectEx(r, style, menu, ex) } == 0 {
        return 0;
    }
    let b = if frame::sizing(style, window::legacy()) { wider(dpi) } else { 0 };
    let caption = if style & frame::WS_CAPTION == frame::WS_CAPTION { higher(dpi) } else { 0 };
    let bar = if menu != 0 { GetSystemMetricsForDpi(15, dpi) - window::GetSystemMetrics(15) } else { 0 };
    // SAFETY: the caller's rectangle, which was there above.
    unsafe {
        let r = &mut *r;
        r[0] -= b;
        r[1] -= b + caption + bar;
        r[2] += b;
        r[3] += b;
    }
    1
}
