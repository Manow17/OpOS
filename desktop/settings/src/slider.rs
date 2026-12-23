//! A volume slider: a child window that shows a percentage, muted or not,
//! and lets the mouse (a press anywhere, a drag, the wheel) and the keys
//! (arrows, Page Up and Down, Home, End) change it.
//!
//! It tells its parent with [`MOVED`], sent for every change and once
//! more when a drag ends. Its whole state fits the window's user data, so
//! it needs no memory of its own.

use crate::sound::Volume;
use opos_applib::volume::step;
use opos_gfx::volume::{self as draw, SliderLook};
use opos_gfx::{Image, Rect, paint};
use opos_winabi::user as ua;
use opos_winapp::sys::*;
use opos_winapp::app;

const CLASS: &str = "OpOS Slider";
/// Sent to the parent: wParam's low word is the slider's identifier, its
/// high word 1 when the value has settled (the mouse let go, a key, the
/// wheel); lParam the percentage.
pub const MOVED: u32 = WM_APP + 2;

const WM_ENABLE: u32 = 0x000A;
const GWLP_USERDATA: i32 = -21;
/// The page behind it.
const WHITE: u32 = 0xFFFF_FFFF;
/// Room around the slider for the focus rim.
const INSET: (i32, i32) = (4, 3);

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetWindowLongPtrW(h: usize, index: i32) -> isize;
    fn IsWindowEnabled(h: usize) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct State {
    percent: u32,
    muted: bool,
    /// The mouse holds the thumb.
    held: bool,
    /// The cursor is over it.
    hot: bool,
}

impl State {
    fn of(h: usize) -> State {
        // SAFETY: a plain call.
        let v = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as u32;
        State { percent: v & 0xFF, muted: v & 0x100 != 0, held: v & 0x200 != 0, hot: v & 0x400 != 0 }
    }

    /// Keeps the state, and has the slider drawn again if it changed.
    fn keep(self, h: usize) {
        if self == State::of(h) {
            return;
        }
        let v = self.percent.min(100) | u32::from(self.muted) << 8 | u32::from(self.held) << 9 | u32::from(self.hot) << 10;
        // SAFETY: plain calls on our own window.
        unsafe {
            SetWindowLongPtrW(h, GWLP_USERDATA, v as isize);
            InvalidateRect(h, core::ptr::null(), 0);
        }
    }
}

pub fn register() -> bool {
    app::register(CLASS, wndproc)
}

/// A slider in `r` of `parent`, with identifier `id`.
pub fn create(parent: usize, id: usize, r: [i32; 4]) -> usize {
    app::control(parent, CLASS, "", WS_TABSTOP | WS_GROUP, 0, id, r)
}

/// Shows `v`, unless the mouse holds the thumb.
pub fn set(h: usize, v: Volume) {
    let s = State::of(h);
    if !s.held {
        State { percent: v.percent, muted: v.muted, ..s }.keep(h);
    }
}

/// Whether the mouse holds the thumb.
pub fn held(h: usize) -> bool {
    State::of(h).held
}

/// The slider in window `h`, in its client coordinates.
fn bounds(h: usize) -> Rect {
    let (w, ht) = app::client_size(h);
    Rect::from_edges(INSET.0, INSET.1, w - INSET.0, ht - INSET.1)
}

/// The user moved it to `percent` (which unmutes): tells the parent.
fn moved(h: usize, percent: u32, settled: bool) {
    let s = State::of(h);
    if s.percent == percent && !s.muted && !settled {
        return;
    }
    State { percent, muted: false, ..s }.keep(h);
    // SAFETY: plain calls.
    unsafe {
        let id = GetDlgCtrlID(h) as usize & 0xFFFF;
        SendMessageW(GetParent(h), MOVED, id | usize::from(settled) << 16, percent as isize);
    }
}

fn paint(h: usize, hdc: usize) {
    let s = State::of(h);
    // SAFETY: plain calls.
    let (enabled, focused) = unsafe { (IsWindowEnabled(h) != 0, GetFocus() == h) };
    let accent = 0xFF00_0000 | ua::accent_of(desktop_settings());
    let color = match (enabled, s.muted) {
        (false, _) => 0xFFC4_CAD3,
        (true, true) => 0xFF8A_929E,
        (true, false) => accent,
    };
    let look = SliderLook { groove: 0xFFD8_DCE2, fill: color, thumb: WHITE, thumb_rim: 0xFFB4_BBC6, dot: color };
    let (w, ht) = app::client_size(h);
    let (w, ht) = (w.max(1) as u32, ht.max(1) as u32);
    let mut img = Image::new(w, ht, WHITE);
    if focused {
        paint::fill_round(&mut img, Rect::new(0, 0, w as i32, ht as i32), 4, accent);
        paint::fill_round(&mut img, Rect::new(1, 1, w as i32 - 2, ht as i32 - 2), 3, WHITE);
    }
    draw::slider(&mut img, bounds(h), s.percent, enabled && (s.hot || s.held), &look);
    crate::blit(hdc, &img, 0, 0);
}

/// What key `vk` makes of `percent`.
fn key(percent: u32, vk: u32) -> Option<u32> {
    Some(match vk {
        VK_LEFT | VK_DOWN => step(percent, false),
        VK_RIGHT | VK_UP => step(percent, true),
        VK_PRIOR => (percent + 10).min(100),
        VK_NEXT => percent.saturating_sub(10),
        VK_HOME => 0,
        VK_END => 100,
        _ => return None,
    })
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let s = State::of(h);
    let at = || draw::slider_at(bounds(h), point(lp).0);
    match m {
        WM_ERASEBKGND => return 1,
        WM_PAINT => app::paint(h, |dc, _| paint(h, dc.0)),
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            // SAFETY: a plain call.
            unsafe { InvalidateRect(h, core::ptr::null(), 0) };
        }
        WM_LBUTTONDOWN => {
            // SAFETY: plain calls on our own window.
            unsafe {
                SetFocus(h);
                SetCapture(h);
            }
            State { held: true, ..State::of(h) }.keep(h);
            moved(h, at(), false);
        }
        WM_MOUSEMOVE => {
            if !s.hot {
                let mut t = TrackMouse { size: size_of::<TrackMouse>() as u32, flags: TME_LEAVE, hwnd: h, hover_time: 0 };
                // SAFETY: a TRACKMOUSEEVENT.
                let hot = unsafe { TrackMouseEvent(&mut t) } != 0;
                State { hot, ..s }.keep(h);
            }
            if s.held {
                moved(h, at(), false);
            }
        }
        WM_MOUSELEAVE => State { hot: false, ..s }.keep(h),
        // SAFETY: a plain call (WM_CAPTURECHANGED follows).
        WM_LBUTTONUP if s.held => unsafe {
            ReleaseCapture();
        },
        WM_CAPTURECHANGED if s.held => {
            State { held: false, ..s }.keep(h);
            moved(h, s.percent, true);
        }
        WM_MOUSEWHEEL => {
            let notches = i32::from((wp >> 16) as u16 as i16) / 120;
            let percent = (0..notches.abs().min(50)).fold(s.percent, |p, _| step(p, notches > 0));
            if percent != s.percent && !s.held {
                moved(h, percent, true);
            }
        }
        WM_KEYDOWN if !s.held => match key(s.percent, wp as u32) {
            Some(percent) => moved(h, percent, true),
            // SAFETY: forwarded.
            None => return unsafe { DefWindowProcW(h, m, wp, lp) },
        },
        // SAFETY: forwarded.
        _ => return unsafe { DefWindowProcW(h, m, wp, lp) },
    }
    0
}
