//! Full screen: a window without a frame over a whole monitor, on top while
//! it is in front. The desktop's mode stays.

use crate::sys::{self, *};
use crate::colors::Ramp;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_d3d_common::Lock;

const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
/// Caption, thick frame, system menu, the two boxes; maximized, minimized.
const FRAME: u32 = 0x00CF_0000 | 0x0100_0000 | 0x2000_0000;
/// The frames of a window's extended style, and its place on top.
const MORE_FRAME: u32 = 0x0001 | 0x0100 | 0x0200 | 0x0002_0000 | TOPMOST;
const TOPMOST: u32 = 0x8;

const HWND_TOPMOST: isize = -1;
const HWND_NOTOPMOST: isize = -2;
const SWP_NOSIZE: u32 = 0x1;
const SWP_NOMOVE: u32 = 0x2;
const SWP_NOZORDER: u32 = 0x4;
const SWP_NOACTIVATE: u32 = 0x10;
const SWP_FRAMECHANGED: u32 = 0x20;
const SWP_SHOWWINDOW: u32 = 0x40;
const SWP_NOOWNERZORDER: u32 = 0x200;
/// Its thread may wait for the one that presents.
const SWP_ASYNCWINDOWPOS: u32 = 0x4000;

/// One chain's window. It is no part of the chain's object: the hook for
/// Alt+Enter finds it too.
pub struct Screen {
    pub window: usize,
    /// While it is full screen.
    full: Lock<Option<Before>>,
    /// Its monitor's gamma ramp, as long.
    ramp: Lock<Option<Arc<Ramp>>>,
}

/// Those that are or were full screen, for the outputs to find.
static FULL: Lock<Vec<Weak<Screen>>> = Lock::new(Vec::new());

/// What the window goes back to.
#[derive(Clone, Copy)]
struct Before {
    style: u32,
    more: u32,
    place: Rect,
    monitor: usize,
    on_top: bool,
}

impl Screen {
    pub fn new(window: usize) -> Screen {
        Screen { window, full: Lock::new(None), ramp: Lock::new(None) }
    }

    /// The one that fills a monitor.
    pub fn on(monitor: usize) -> Option<Arc<Screen>> {
        let all: Vec<Arc<Screen>> = FULL.lock().iter().filter_map(Weak::upgrade).collect();
        all.into_iter().find(|s| s.monitor() == Some(monitor))
    }

    pub fn ramp(&self) -> Option<Arc<Ramp>> {
        self.ramp.lock().clone()
    }

    pub fn set_ramp(&self, ramp: Arc<Ramp>) {
        *self.ramp.lock() = Some(ramp);
    }

    /// The monitor it fills.
    pub fn monitor(&self) -> Option<usize> {
        self.full.lock().map(|before| before.monitor)
    }

    /// `monitor`: 0 for the one the window is on.
    pub fn enter(self: &Arc<Screen>, monitor: usize) {
        const NEAREST: u32 = 2;
        let monitor = if monitor != 0 { monitor } else { sys::MonitorFromWindow(self.window, NEAREST) };
        let Some(about) = crate::output::about(monitor) else { return };
        let mut place = [0; 4];
        // SAFETY: any number may be asked about, and the out value is valid.
        let (style, more) = unsafe {
            GetWindowRect(self.window, &mut place);
            (GetWindowLongW(self.window, GWL_STYLE), GetWindowLongW(self.window, GWL_EXSTYLE))
        };
        {
            // Not held below: the window's messages may come back here.
            let mut full = self.full.lock();
            // From one monitor to another: it still goes back to the first.
            let before = full.unwrap_or(Before { style, more, place, monitor, on_top: true });
            *full = Some(Before { monitor, on_top: true, ..before });
        }
        {
            let mut all = FULL.lock();
            all.retain(|s| s.strong_count() > 0 && s.as_ptr() != Arc::as_ptr(self));
            all.push(Arc::downgrade(self));
        }
        self.shape(style & !FRAME | WS_POPUP | WS_VISIBLE, more & !MORE_FRAME);
        self.put(HWND_TOPMOST, about.whole, SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER);
        sys::SetForegroundWindow(self.window);
    }

    pub fn leave(&self) {
        let Some(before) = self.full.lock().take() else { return };
        *self.ramp.lock() = None;
        self.shape(before.style | WS_VISIBLE, before.more & !TOPMOST);
        let after = if before.more & TOPMOST != 0 { HWND_TOPMOST } else { HWND_NOTOPMOST };
        self.put(after, before.place, SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER);
    }

    pub fn toggle(self: &Arc<Screen>) {
        if self.monitor().is_some() { self.leave() } else { self.enter(0) }
    }

    /// At a Present: whether it is full screen and not in front. It is on
    /// top of the others only while it is.
    pub fn covered(&self) -> bool {
        const ROOT: u32 = 2;
        let mut full = self.full.lock();
        let Some(before) = &mut *full else { return false };
        let front = sys::GetForegroundWindow() == sys::GetAncestor(self.window, ROOT);
        let changed = core::mem::replace(&mut before.on_top, front) != front;
        drop(full);
        if changed {
            let after = if front { HWND_TOPMOST } else { HWND_NOTOPMOST };
            self.put(after, [0; 4], SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        !front
    }

    /// ResizeTarget: the client area gets this size, the window stays where
    /// it is. A full screen is as large as it is.
    pub fn resize(&self, width: u32, height: u32) {
        if self.monitor().is_some() {
            return;
        }
        let mut place = [0, 0, width as i32, height as i32];
        // SAFETY: as in `enter`.
        unsafe {
            let (style, more) = (GetWindowLongW(self.window, GWL_STYLE), GetWindowLongW(self.window, GWL_EXSTYLE));
            AdjustWindowRectEx(&mut place, style, i32::from(style & WS_CHILD == 0 && sys::GetMenu(self.window) != 0), more);
        }
        self.put(0, place, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }

    fn shape(&self, style: u32, more: u32) {
        // SAFETY: plain values; a window that is gone changes nothing.
        unsafe {
            SetWindowLongW(self.window, GWL_STYLE, style);
            SetWindowLongW(self.window, GWL_EXSTYLE, more);
        }
    }

    fn put(&self, after: isize, place: Rect, flags: u32) {
        let [left, top, right, bottom] = place;
        // SAFETY: as above.
        unsafe { SetWindowPos(self.window, after, left, top, right - left, bottom - top, flags) };
    }
}

const WS_CHILD: u32 = 0x4000_0000;
