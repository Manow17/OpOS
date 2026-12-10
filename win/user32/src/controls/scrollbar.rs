//! SCROLLBAR, windows' own scroll bars, and the functions on both:
//! SetScrollInfo, GetScrollInfo, SetScrollPos, GetScrollPos,
//! SetScrollRange, GetScrollRange, ShowScrollBar, EnableScrollBar,
//! GetScrollBarInfo; and scrolling a window's pixels: ScrollWindowEx,
//! ScrollWindow, ScrollDC.
//!
//! Measured on Windows 11 (win/tests/c/ctlscroll.c):
//!
//! * A bar's range is kept with `max >= min`, the page no larger than the
//!   range (`max - min + 1`) and the position between `min` and
//!   `max - max(page, 1) + 1`. The functions on SB_CTL talk to the control
//!   with SBM_SETSCROLLINFO (SetScrollPos and SetScrollRange too),
//!   SBM_GETSCROLLINFO, SBM_GETPOS and SBM_GETRANGE; EnableScrollBar sends
//!   SBM_ENABLE_ARROWS only when the arrows change; GetScrollBarInfo
//!   sends nothing. SBM_GETRANGE answers MAKELONG(min, max).
//! * A window made with WS_HSCROLL or WS_VSCROLL has a bar with the range
//!   0-100. SetScrollInfo with a range or page that leaves nothing to
//!   scroll hides the bar (or, with SIF_DISABLENOSCROLL, disables both
//!   arrows), and shows it when there is something to scroll; a disabled
//!   bar stays disabled. Showing or hiding takes the style bit quietly and
//!   a SetWindowPos with SWP_FRAMECHANGED.
//! * The thumb: arrows SM_CXHSCROLL long (17; half the bar if it is
//!   shorter), the thumb `MulDiv(page, track, range)` long (17 with no
//!   page), at `MulDiv(pos - min, track - thumb, range - max(page, 1))`
//!   from the first arrow (MulDiv of 0 is -1, which a bar with nothing to
//!   scroll shows).
//! * A press on an arrow or the track sends the parent WM_HSCROLL or
//!   WM_VSCROLL with the code (and repeats it while the button is held);
//!   the release lets the capture go (WM_CAPTURECHANGED) and sends
//!   SB_ENDSCROLL. A press on the thumb sends SB_THUMBTRACK with the
//!   position, takes the capture again (WM_CAPTURECHANGED with the bar
//!   itself), follows the mouse with SB_THUMBTRACK, and on the release
//!   sends SB_THUMBPOSITION and SB_ENDSCROLL. The bar's position does not
//!   change by itself: the parent sets it. A window's bar works the same
//!   way through WM_NCLBUTTONDOWN and WM_SYSCOMMAND 0xF080 + hit test,
//!   with the messages to the window itself.

use super::draw::{self, Canvas};
use super::*;
use crate::sys::*;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};

const SBM_SETPOS: u32 = 0x00E0;
const SBM_GETPOS: u32 = 0x00E1;
const SBM_SETRANGE: u32 = 0x00E2;
const SBM_GETRANGE: u32 = 0x00E3;
const SBM_ENABLE_ARROWS: u32 = 0x00E4;
const SBM_SETRANGEREDRAW: u32 = 0x00E6;
const SBM_SETSCROLLINFO: u32 = 0x00E9;
const SBM_GETSCROLLINFO: u32 = 0x00EA;
const SBM_GETSCROLLBARINFO: u32 = 0x00EB;

pub const SB_HORZ: i32 = 0;
pub const SB_VERT: i32 = 1;
pub const SB_CTL: i32 = 2;
pub const SB_BOTH: i32 = 3;

const SB_LINEUP: u32 = 0;
const SB_LINEDOWN: u32 = 1;
const SB_PAGEUP: u32 = 2;
const SB_PAGEDOWN: u32 = 3;
const SB_THUMBPOSITION: u32 = 4;
const SB_THUMBTRACK: u32 = 5;
const SB_TOP: u32 = 6;
const SB_BOTTOM: u32 = 7;
const SB_ENDSCROLL: u32 = 8;

const SIF_RANGE: u32 = 1;
const SIF_PAGE: u32 = 2;
const SIF_POS: u32 = 4;
const SIF_DISABLENOSCROLL: u32 = 8;
const SIF_TRACKPOS: u32 = 0x10;

const ESB_DISABLE_LTUP: u32 = 1;
const ESB_DISABLE_RTDN: u32 = 2;
const ESB_DISABLE_BOTH: u32 = 3;

const SBS_VERT: u32 = 1;
const SBS_TOPALIGN: u32 = 2;
const SBS_BOTTOMALIGN: u32 = 4;
const SBS_SIZEBOX: u32 = 8;
const SBS_SIZEGRIP: u32 = 0x10;

const OBJID_CLIENT: i32 = -4;
const OBJID_VSCROLL: i32 = -5;
const OBJID_HSCROLL: i32 = -6;

const STATE_UNAVAILABLE: u32 = 1;
const STATE_PRESSED: u32 = 8;
const STATE_INVISIBLE: u32 = 0x8000;

const ERROR_NO_SCROLLBARS: u32 = 1447;

/// SM_CXHSCROLL, SM_CYVSCROLL: the arrows' length and the bars' width.
pub const ARROW: i32 = 17;
/// The thumb with no page (SM_CXHTHUMB).
const THUMB: i32 = 17;
/// The shortest thumb a page gives.
const MIN_THUMB: i32 = 8;

const REPEAT_ID: usize = 0xFFFE;
const REPEAT_FIRST: usize = 350;
const REPEAT_NEXT: usize = 50;

/// A bar's numbers.
#[derive(Clone, Copy)]
pub struct Bar {
    pub min: i32,
    pub max: i32,
    pub page: u32,
    pub pos: i32,
    pub track: i32,
    /// ESB_DISABLE_* bits.
    pub arrows: u32,
    /// Being dragged by the thumb (`track` is the thumb's position).
    pub tracking: bool,
    /// The part being pressed (for drawing), or none.
    pub pressed: Option<Part>,
}

impl Bar {
    pub const fn new(max: i32) -> Bar {
        Bar { min: 0, max, page: 0, pos: 0, track: 0, arrows: 0, tracking: false, pressed: None }
    }

    /// Whether there is anything to scroll.
    pub fn scrolls(&self) -> bool {
        i64::from(self.max) - i64::from(self.min) + 1 > i64::from(self.page.max(1))
    }

    fn top_pos(&self) -> i32 {
        let r = i64::from(self.max) - i64::from(self.page.max(1)) + 1;
        r.max(i64::from(self.min)) as i32
    }

    /// SetScrollInfo's change; returns the position.
    pub fn set(&mut self, mask: u32, min: i32, max: i32, page: u32, pos: i32) -> i32 {
        if mask & SIF_RANGE != 0 {
            self.min = min;
            self.max = max.max(min);
        }
        if mask & SIF_PAGE != 0 {
            self.page = page;
        }
        if mask & SIF_POS != 0 {
            self.pos = pos;
        }
        let range = i64::from(self.max) - i64::from(self.min) + 1;
        if i64::from(self.page) > range {
            self.page = range as u32;
        }
        self.pos = self.pos.clamp(self.min, self.top_pos());
        if !self.tracking {
            self.track = self.pos;
        }
        self.pos
    }
}

/// MulDiv: `a * b / c` rounded, -1 when `c` is 0.
fn muldiv(a: i64, b: i64, c: i64) -> i32 {
    if c == 0 {
        return -1;
    }
    let p = a * b;
    let q = if (p < 0) != (c < 0) { (p - c / 2) / c } else { (p + c / 2) / c };
    q.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// The parts of a bar `len` pixels long: (arrow length, thumb's top,
/// thumb's bottom).
pub fn layout(len: i32, b: &Bar, pos: i32) -> (i32, i32, i32) {
    let arrow = if len < 2 * ARROW { len / 2 } else { ARROW };
    let track = len - 2 * arrow;
    let range = i64::from(b.max) - i64::from(b.min) + 1;
    let thumb = if b.page == 0 { THUMB } else { muldiv(i64::from(b.page), i64::from(track), range).max(MIN_THUMB) };
    let thumb = thumb.min(track.max(0));
    let denom = range - i64::from(b.page.max(1));
    let top = arrow + muldiv(i64::from(pos) - i64::from(b.min), i64::from(track - thumb), denom);
    (arrow, top, top + thumb)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    LineUp,
    PageUp,
    Thumb,
    PageDown,
    LineDown,
}

fn part_at(len: i32, b: &Bar, p: i32) -> Part {
    let (arrow, top, bottom) = layout(len, b, b.pos);
    if p < arrow {
        Part::LineUp
    } else if p >= len - arrow {
        Part::LineDown
    } else if p < top {
        Part::PageUp
    } else if p >= bottom {
        Part::PageDown
    } else {
        Part::Thumb
    }
}

fn code_of(p: Part) -> u32 {
    match p {
        Part::LineUp => SB_LINEUP,
        Part::LineDown => SB_LINEDOWN,
        Part::PageUp => SB_PAGEUP,
        Part::PageDown => SB_PAGEDOWN,
        Part::Thumb => SB_THUMBTRACK,
    }
}

/// SCROLLINFO.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ScrollInfo {
    size: u32,
    mask: u32,
    min: i32,
    max: i32,
    page: u32,
    pos: i32,
    track: i32,
}

/// SCROLLBARINFO.
#[repr(C)]
pub struct ScrollBarInfo {
    size: u32,
    rect: [i32; 4],
    line: i32,
    thumb_top: i32,
    thumb_bottom: i32,
    reserved: i32,
    state: [u32; 6],
}

/// Reads a SCROLLINFO (its size must be the structure's, or the older one
/// without nTrackPos, as Windows takes).
unsafe fn read_info(p: *const ScrollInfo) -> Option<ScrollInfo> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller's structure; its size field first.
    let size = unsafe { (p as *const u32).read_unaligned() };
    if size != 28 && size != 24 {
        return None;
    }
    let mut si = ScrollInfo::default();
    // SAFETY: `size` bytes of the caller's structure.
    unsafe { core::ptr::copy_nonoverlapping(p as *const u8, &mut si as *mut ScrollInfo as *mut u8, size as usize) };
    Some(si)
}

/// Fills a SCROLLINFO from a bar as its mask asks.
unsafe fn write_info(p: *mut ScrollInfo, b: &Bar) -> bool {
    // SAFETY: as for `read_info`.
    let Some(mut si) = (unsafe { read_info(p) }) else { return false };
    if si.mask & SIF_RANGE != 0 {
        si.min = b.min;
        si.max = b.max;
    }
    if si.mask & SIF_PAGE != 0 {
        si.page = b.page;
    }
    if si.mask & SIF_POS != 0 {
        si.pos = b.pos;
    }
    if si.mask & SIF_TRACKPOS != 0 {
        si.track = if b.tracking { b.track } else { b.pos };
    }
    // SAFETY: the caller's structure, `size` bytes.
    unsafe { core::ptr::copy_nonoverlapping(&si as *const ScrollInfo as *const u8, p as *mut u8, si.size as usize) };
    true
}

fn states(len: i32, b: &Bar, pos: i32, hidden: bool) -> [u32; 6] {
    let (arrow, top, bottom) = layout(len, b, pos);
    let mut s = [0u32; 6];
    if b.arrows & ESB_DISABLE_BOTH == ESB_DISABLE_BOTH {
        s[0] |= STATE_UNAVAILABLE;
    }
    if hidden {
        s[0] |= STATE_INVISIBLE;
    }
    if b.arrows & ESB_DISABLE_LTUP != 0 {
        s[1] |= STATE_UNAVAILABLE;
        s[2] |= STATE_UNAVAILABLE;
    }
    if b.arrows & ESB_DISABLE_RTDN != 0 {
        s[4] |= STATE_UNAVAILABLE;
        s[5] |= STATE_UNAVAILABLE;
    }
    if top == arrow {
        s[2] |= STATE_INVISIBLE;
    }
    if bottom == len - arrow {
        s[4] |= STATE_INVISIBLE;
    }
    match b.pressed {
        Some(Part::LineUp) => s[1] |= STATE_PRESSED,
        Some(Part::PageUp) => s[2] |= STATE_PRESSED,
        Some(Part::Thumb) => s[3] |= STATE_PRESSED,
        Some(Part::PageDown) => s[4] |= STATE_PRESSED,
        Some(Part::LineDown) => s[5] |= STATE_PRESSED,
        None => {}
    }
    s
}

// ------------------------------------------------------------ drawing ----

/// Draws a bar into canvas `c` at `r` (vertical if `vert`).
fn draw_bar(c: &mut Canvas, r: [i32; 4], vert: bool, b: &Bar, enabled: bool) {
    let len = if vert { r[3] - r[1] } else { r[2] - r[0] };
    let across = if vert { r[2] - r[0] } else { r[3] - r[1] };
    c.fill(r, draw::TRACK);
    let pos = if b.tracking { b.track } else { b.pos };
    let (arrow, top, bottom) = layout(len, b, pos);
    let at = |a: i32, z: i32| if vert { [r[0], r[1] + a, r[2], r[1] + z] } else { [r[0] + a, r[1], r[0] + z, r[3]] };
    let dis_up = !enabled || b.arrows & ESB_DISABLE_LTUP != 0;
    let dis_down = !enabled || b.arrows & ESB_DISABLE_RTDN != 0;
    let arrow_color = |dis: bool, pressed: bool| if dis { draw::DISABLED_BORDER } else if pressed { draw::TEXT } else { draw::ARROW };
    let size = (across / 3).clamp(3, 7);
    draw::chevron(c, at(0, arrow), size, if vert { 0 } else { 2 }, arrow_color(dis_up, b.pressed == Some(Part::LineUp)));
    draw::chevron(c, at(len - arrow, len), size, if vert { 1 } else { 3 }, arrow_color(dis_down, b.pressed == Some(Part::LineDown)));
    if enabled && b.scrolls() && b.arrows & ESB_DISABLE_BOTH != ESB_DISABLE_BOTH && bottom > top {
        let inset = (across / 4).max(2);
        let t = at(top + 1, bottom - 1);
        let t = if vert { [t[0] + inset, t[1], t[2] - inset, t[3]] } else { [t[0], t[1] + inset, t[2], t[3] - inset] };
        let col = if b.tracking || b.pressed == Some(Part::Thumb) { draw::THUMB_PRESSED } else { draw::THUMB };
        c.round(t, ((across - 2 * inset) / 2).max(1), col);
    }
}

// ------------------------------------------------------------ control ----

struct Ctl {
    bar: Bar,
    /// A press is being followed (WM_CAPTURECHANGED from elsewhere ends
    /// it).
    lost: bool,
}

fn ctl(h: usize) -> Option<&'static mut Ctl> {
    state::<Ctl>(h)
}

fn is_vert(h: usize) -> bool {
    style(h) & SBS_VERT != 0
}

fn ctl_len(h: usize) -> i32 {
    let (w, ht) = client_size(h);
    if is_vert(h) { ht } else { w }
}

fn paint_ctl(h: usize, hdc: usize) {
    let Some(s) = ctl(h) else { return };
    let b = s.bar;
    let (w, ht) = client_size(h);
    let Some(mut c) = Canvas::new(w, ht) else { return };
    let st = style(h);
    if st & (SBS_SIZEBOX | SBS_SIZEGRIP) != 0 {
        // A size box: the button face; a grip, its dots.
        c.fill([0, 0, w, ht], draw::rgb(crate::paint::GetSysColor(15)));
        if st & SBS_SIZEGRIP != 0 {
            for k in 0..3 {
                for j in 0..=k {
                    let x = w - 4 - 4 * j;
                    let y = ht - 4 - 4 * (k - j);
                    c.disc(x - 1, y - 1, 2, draw::ARROW);
                }
            }
        }
    } else {
        draw_bar(&mut c, [0, 0, w, ht], is_vert(h), &b, st & WS_DISABLED == 0);
    }
    c.blit(hdc, 0, 0);
}

fn redraw_ctl(h: usize) {
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc != 0 {
        paint_ctl(h, hdc);
        crate::paint::ReleaseDC(h, hdc);
    }
}

/// The scroll bar control's procedure.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        if !attach(h, Ctl { bar: Bar::new(0), lost: false }) {
            return 0;
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(s) = ctl(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    match msg {
        WM_CREATE => {
            fit(h);
            0
        }
        WM_NCDESTROY => {
            detach::<Ctl>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_GETDLGCODE => DLGC_WANTARROWS,
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            if msg == WM_PRINTCLIENT {
                paint_ctl(h, wp);
            } else {
                let mut ps = [0u8; 72];
                // SAFETY: a PAINTSTRUCT's room.
                let hdc = unsafe { crate::paint::BeginPaint(h, ps.as_mut_ptr() as *mut _) };
                if hdc != 0 {
                    paint_ctl(h, hdc);
                }
                // SAFETY: the structure BeginPaint filled.
                unsafe { crate::paint::EndPaint(h, ps.as_ptr() as *const _) };
            }
            0
        }
        WM_ENABLE => {
            send(h, SBM_ENABLE_ARROWS, if wp != 0 { 0 } else { ESB_DISABLE_BOTH as usize }, 0);
            0
        }
        WM_SIZE => {
            invalidate(h, false);
            0
        }
        SBM_SETPOS => {
            let old = s.bar.pos;
            s.bar.set(SIF_POS, 0, 0, 0, wp as i32);
            if lp != 0 {
                redraw_ctl(h);
            }
            old as isize
        }
        SBM_GETPOS => s.bar.pos as isize,
        SBM_SETRANGE | SBM_SETRANGEREDRAW => {
            let old = s.bar.pos;
            s.bar.set(SIF_RANGE, wp as i32, lp as i32, 0, 0);
            if msg == SBM_SETRANGEREDRAW {
                redraw_ctl(h);
            }
            old as isize
        }
        SBM_GETRANGE => {
            // SAFETY: the caller's two ints (either may be null).
            unsafe {
                if wp != 0 {
                    (wp as *mut i32).write_unaligned(s.bar.min);
                }
                if lp != 0 {
                    (lp as *mut i32).write_unaligned(s.bar.max);
                }
            }
            makelong(s.bar.min, s.bar.max)
        }
        SBM_ENABLE_ARROWS => {
            let new = wp as u32 & ESB_DISABLE_BOTH;
            if s.bar.arrows != new {
                s.bar.arrows = new;
                redraw_ctl(h);
            }
            1
        }
        SBM_SETSCROLLINFO => {
            // SAFETY: the message's SCROLLINFO.
            let Some(si) = (unsafe { read_info(lp as *const ScrollInfo) }) else { return 0 };
            let r = s.bar.set(si.mask, si.min, si.max, si.page, si.pos);
            if si.mask & SIF_DISABLENOSCROLL != 0 && si.mask & (SIF_RANGE | SIF_PAGE) != 0 {
                s.bar.arrows = if s.bar.scrolls() { 0 } else { ESB_DISABLE_BOTH };
            }
            if wp != 0 {
                redraw_ctl(h);
            }
            r as isize
        }
        SBM_GETSCROLLINFO => {
            // SAFETY: the message's SCROLLINFO.
            isize::from(unsafe { write_info(lp as *mut ScrollInfo, &s.bar) })
        }
        SBM_GETSCROLLBARINFO => {
            // SAFETY: the message's SCROLLBARINFO.
            isize::from(unsafe { ctl_bar_info(h, lp as *mut ScrollBarInfo) })
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if style(h) & (SBS_SIZEBOX | SBS_SIZEGRIP) != 0 {
                return 0;
            }
            if style(h) & WS_TABSTOP != 0 && focus() != h {
                set_focus(h);
            }
            let p = if is_vert(h) { hi(lp) } else { lo(lp) };
            press_ctl(h, p);
            0
        }
        WM_CAPTURECHANGED => {
            if lp as usize != h {
                s.lost = true;
            }
            0
        }
        WM_KEYDOWN => {
            let code = match wp {
                0x26 | 0x25 => SB_LINEUP,
                0x28 | 0x27 => SB_LINEDOWN,
                0x21 => SB_PAGEUP,
                0x22 => SB_PAGEDOWN,
                0x24 => SB_TOP,
                0x23 => SB_BOTTOM,
                // SAFETY: forwarded.
                _ => return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
            };
            tell_ctl(h, code, 0);
            0
        }
        WM_KEYUP => {
            if matches!(wp, 0x21..=0x28) {
                tell_ctl(h, SB_ENDSCROLL, 0);
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}

/// SBS_TOPALIGN and SBS_BOTTOMALIGN (left and right for vertical bars):
/// the bar takes its standard width at that edge of the rectangle it was
/// given.
fn fit(h: usize) {
    let st = style(h);
    if st & (SBS_TOPALIGN | SBS_BOTTOMALIGN) == 0 {
        return;
    }
    let Some(i) = query(h) else { return };
    let o = i.origin;
    let (x, y) = (i.window[0] - o[0], i.window[1] - o[1]);
    let (w, ht) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
    let sizebox = st & (SBS_SIZEBOX | SBS_SIZEGRIP) != 0;
    let (nx, ny, nw, nh) = if sizebox {
        if st & SBS_BOTTOMALIGN != 0 { (x + w - ARROW, y + ht - ARROW, ARROW, ARROW) } else { (x, y, ARROW, ARROW) }
    } else if st & SBS_VERT != 0 {
        if st & SBS_BOTTOMALIGN != 0 { (x + w - ARROW, y, ARROW, ht) } else { (x, y, ARROW, ht) }
    } else if st & SBS_BOTTOMALIGN != 0 {
        (x, y + ht - ARROW, w, ARROW)
    } else {
        (x, y, w, ARROW)
    };
    crate::window::MoveWindow(h, nx, ny, nw, nh, 0);
}

fn tell_ctl(h: usize, code: u32, pos: i32) {
    let msg = if is_vert(h) { WM_VSCROLL } else { WM_HSCROLL };
    send(parent(h), msg, makewparam(code, pos as u32), h as isize);
}

/// The position the thumb's top at `top` stands for.
fn pos_for(len: i32, b: &Bar, top: i32) -> i32 {
    let (arrow, t0, b0) = layout(len, b, b.min);
    let thumb = b0 - t0;
    let track = len - 2 * arrow;
    let room = track - thumb;
    if room <= 0 {
        return b.min;
    }
    let range = i64::from(b.max) - i64::from(b.min) + 1 - i64::from(b.page.max(1));
    let off = (top - arrow).clamp(0, room);
    (i64::from(b.min) + i64::from(muldiv(i64::from(off), range, i64::from(room)))).clamp(i64::from(b.min), i64::from(b.top_pos())) as i32
}

/// What a tracking loop is told by each message it takes.
enum Event {
    Move(i32),
    Up,
    Repeat,
    Other,
}

/// Runs a press: `start` is told the first part, the loop follows the
/// mouse until the button is released or the capture lost; `at` turns a
/// message's point into a place along the bar.
fn follow(capture: usize, lost: &dyn Fn() -> bool, at: &dyn Fn(&crate::message::Msg) -> Option<i32>, mut on: impl FnMut(Event)) {
    loop {
        if lost() {
            break;
        }
        let Some(m) = crate::message::next() else { break };
        match m.message {
            WM_LBUTTONUP => {
                on(Event::Up);
                break;
            }
            WM_MOUSEMOVE => {
                if let Some(p) = at(&m) {
                    on(Event::Move(p));
                }
            }
            WM_SYSTIMER if m.hwnd == capture && m.wparam == REPEAT_ID => on(Event::Repeat),
            0x0012 => {
                // WM_QUIT: back to the queue for the program's loop.
                crate::message::PostQuitMessage(m.wparam as i32);
                break;
            }
            _ => {
                // SAFETY: a message from the queue.
                unsafe {
                    crate::keyboard::TranslateMessage(&m);
                    crate::message::DispatchMessageW(&m);
                }
                on(Event::Other);
            }
        }
    }
}

fn repeat_timer(h: usize, ms: usize) {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    unsafe { NtUserTimer(opos_winabi::user::TIMER_SET_SYSTEM as usize, h, REPEAT_ID, ms, 0, &mut out as *mut u64 as usize) };
}

fn stop_repeat(h: usize) {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    unsafe { NtUserTimer(opos_winabi::user::TIMER_KILL_SYSTEM as usize, h, REPEAT_ID, 0, 0, &mut out as *mut u64 as usize) };
}

/// A press at `p` along the control.
fn press_ctl(h: usize, p: i32) {
    let Some(s) = ctl(h) else { return };
    let len = ctl_len(h);
    let b = s.bar;
    if style(h) & WS_DISABLED != 0 || b.arrows == ESB_DISABLE_BOTH {
        return;
    }
    let part = part_at(len, &b, p);
    if (part == Part::LineUp || part == Part::PageUp) && b.arrows & ESB_DISABLE_LTUP != 0 || (part == Part::LineDown || part == Part::PageDown) && b.arrows & ESB_DISABLE_RTDN != 0 {
        return;
    }
    s.lost = false;
    grab(h);
    let vert = is_vert(h);
    let at = move |m: &crate::message::Msg| Some(if vert { hi(m.lparam) } else { lo(m.lparam) });
    let lost = move || ctl(h).is_none_or(|s| s.lost);
    if part == Part::Thumb {
        let (_, top, _) = layout(len, &b, b.pos);
        s.bar.tracking = true;
        s.bar.track = b.pos;
        s.bar.pressed = Some(Part::Thumb);
        redraw_ctl(h);
        tell_ctl(h, SB_THUMBTRACK, b.pos);
        // (Windows takes the capture again here.)
        send(h, WM_CAPTURECHANGED, 0, h as isize);
        let mut last = b.pos;
        follow(h, &lost, &at, |e| {
            if let Event::Move(q) = e {
                let Some(s) = ctl(h) else { return };
                let np = pos_for(len, &s.bar, top + q - p);
                if np != last {
                    last = np;
                    s.bar.track = np;
                    redraw_ctl(h);
                    tell_ctl(h, SB_THUMBTRACK, np);
                }
            }
        });
        if let Some(s) = ctl(h) {
            s.bar.tracking = false;
            s.bar.pressed = None;
        }
        if has_capture(h) {
            release();
        }
        redraw_ctl(h);
        tell_ctl(h, SB_THUMBPOSITION, last);
        tell_ctl(h, SB_ENDSCROLL, 0);
        return;
    }
    s.bar.pressed = Some(part);
    redraw_ctl(h);
    tell_ctl(h, code_of(part), 0);
    repeat_timer(h, REPEAT_FIRST);
    let mut here = p;
    follow(h, &lost, &at, |e| match e {
        Event::Move(q) => here = q,
        Event::Repeat => {
            repeat_timer(h, REPEAT_NEXT);
            let Some(s) = ctl(h) else { return };
            if part_at(len, &s.bar, here) == part {
                tell_ctl(h, code_of(part), 0);
            }
        }
        _ => {}
    });
    stop_repeat(h);
    if let Some(s) = ctl(h) {
        s.bar.pressed = None;
    }
    if has_capture(h) {
        release();
    }
    redraw_ctl(h);
    tell_ctl(h, SB_ENDSCROLL, 0);
}

unsafe fn ctl_bar_info(h: usize, out: *mut ScrollBarInfo) -> bool {
    let Some(s) = ctl(h) else { return false };
    if out.is_null() {
        return false;
    }
    // SAFETY: the caller's structure (its size checked by the caller).
    let mut r = [0i32; 4];
    unsafe { crate::window::GetWindowRect(h, &mut r) };
    let len = ctl_len(h);
    let pos = if s.bar.tracking { s.bar.track } else { s.bar.pos };
    let (arrow, top, bottom) = layout(len, &s.bar, pos);
    let hidden = !visible(h);
    // SAFETY: as above.
    unsafe {
        let o = &mut *out;
        o.rect = r;
        o.line = arrow;
        o.thumb_top = top;
        o.thumb_bottom = bottom;
        o.reserved = 0;
        o.state = states(len, &s.bar, pos, hidden);
        if style(h) & WS_DISABLED != 0 {
            o.state[0] |= STATE_UNAVAILABLE;
        }
    }
    true
}

// -------------------------------------------------------- window bars ----

/// The bars of windows (horizontal, vertical), made when a window with
/// WS_HSCROLL or WS_VSCROLL is first asked about, or by SetScrollInfo.
static BARS: Lock<alloc::vec::Vec<(usize, [Bar; 2])>> = Lock::new(alloc::vec::Vec::new());

/// The bars of `h`; None if it has none (and `make` is false).
fn bars(h: usize, make: bool) -> Option<[Bar; 2]> {
    if let Some(b) = BARS.with(|v| v.iter().find(|e| e.0 == h).map(|e| e.1)) {
        return Some(b);
    }
    let st = style(h);
    if !make && st & (WS_HSCROLL | WS_VSCROLL) == 0 {
        return None;
    }
    let b = [Bar::new(100), Bar::new(100)];
    BARS.with(|v| v.push((h, b)));
    Some(b)
}

fn put_bar(h: usize, which: usize, b: Bar) {
    BARS.with(|v| {
        if let Some(e) = v.iter_mut().find(|e| e.0 == h) {
            e.1[which] = b;
        }
    });
}

/// The window is going (its bars with it).
pub fn window_destroyed(h: usize) {
    BARS.with(|v| v.retain(|e| e.0 != h));
}

/// The bar's rectangle in window coordinates (None if hidden).
fn bar_rect(i: &opos_winabi::user::WindowInfo, vert: bool) -> Option<[i32; 4]> {
    let (w, c) = (i.window, i.client);
    let rel = [c[0] - w[0], c[1] - w[1], c[2] - w[0], c[3] - w[1]];
    if vert {
        (i.style & WS_VSCROLL != 0).then_some([rel[2], rel[1], rel[2] + ARROW, rel[3]])
    } else {
        (i.style & WS_HSCROLL != 0).then_some([rel[0], rel[3], rel[2], rel[3] + ARROW])
    }
}

/// Draws a window's scroll bars on its window DC (DefWindowProc's
/// WM_NCPAINT).
pub fn nc_paint(h: usize, hdc: usize) {
    let Some(i) = query(h) else { return };
    if i.style & (WS_HSCROLL | WS_VSCROLL) == 0 {
        return;
    }
    let Some(b) = bars(h, false) else { return };
    let enabled = i.style & WS_DISABLED == 0;
    for (k, vert) in [(0usize, false), (1usize, true)] {
        if let Some(r) = bar_rect(&i, vert) {
            let (w, ht) = (r[2] - r[0], r[3] - r[1]);
            if w <= 0 || ht <= 0 {
                continue;
            }
            if let Some(mut c) = Canvas::new(w, ht) {
                draw_bar(&mut c, [0, 0, w, ht], vert, &b[k], enabled);
                c.blit(hdc, r[0], r[1]);
            }
        }
    }
    if let (Some(v), Some(hz)) = (bar_rect(&i, true), bar_rect(&i, false)) {
        // The corner between the bars.
        let r = [v[0], hz[1], v[2], hz[3]];
        if let Some(mut c) = Canvas::new(r[2] - r[0], r[3] - r[1]) {
            c.fill([0, 0, r[2] - r[0], r[3] - r[1]], draw::TRACK);
            c.blit(hdc, r[0], r[1]);
        }
    }
}

fn redraw_window_bars(h: usize) {
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetWindowDC(h);
    if hdc != 0 {
        nc_paint(h, hdc);
        crate::paint::ReleaseDC(h, hdc);
    }
}

/// Shows or hides a window's bars (the style bits, quietly, and the frame
/// worked out again); whether anything changed.
fn show_bars(h: usize, horz: bool, vert: bool, show: bool) -> bool {
    let st = style(h);
    let mut bits = 0;
    if horz {
        bits |= WS_HSCROLL;
    }
    if vert {
        bits |= WS_VSCROLL;
    }
    let new = if show { st | bits } else { st & !bits };
    if new == st {
        return false;
    }
    bars(h, true);
    set_style(h, new);
    use crate::window::{SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};
    crate::window::set_pos(h, 0, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    true
}

fn set_window_bar(h: usize, which: i32, si: &ScrollInfo, redraw: bool) -> i32 {
    let k = which as usize;
    let Some(mut all) = bars(h, true) else { return 0 };
    let b = &mut all[k];
    let r = b.set(si.mask, si.min, si.max, si.page, si.pos);
    let b = *b;
    put_bar(h, k, b);
    if si.mask & (SIF_RANGE | SIF_PAGE) != 0 {
        let (horz, vert) = (which == SB_HORZ, which == SB_VERT);
        if b.scrolls() {
            show_bars(h, horz, vert, true);
        } else if si.mask & SIF_DISABLENOSCROLL != 0 {
            let mut b2 = b;
            b2.arrows = ESB_DISABLE_BOTH;
            put_bar(h, k, b2);
            show_bars(h, horz, vert, true);
        } else {
            show_bars(h, horz, vert, false);
        }
    }
    if redraw {
        redraw_window_bars(h);
    }
    r
}

// ---------------------------------------------------------- functions ----

/// # Safety
/// `si` points at a SCROLLINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetScrollInfo(h: usize, which: i32, si: *const ScrollInfo, redraw: i32) -> i32 {
    if which == SB_CTL {
        return send(h, SBM_SETSCROLLINFO, usize::from(redraw != 0), si as isize) as i32;
    }
    if !crate::window::exists(h) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    // SAFETY: the caller's structure.
    let Some(info) = (unsafe { read_info(si) }) else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    match which {
        SB_HORZ | SB_VERT => set_window_bar(h, which, &info, redraw != 0),
        _ => {
            set_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

/// # Safety
/// `si` points at a SCROLLINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollInfo(h: usize, which: i32, si: *mut ScrollInfo) -> i32 {
    if which == SB_CTL {
        return send(h, SBM_GETSCROLLINFO, 0, si as isize) as i32;
    }
    if !crate::window::exists(h) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let Some(b) = bars(h, false).filter(|_| matches!(which, SB_HORZ | SB_VERT)) else {
        set_error(ERROR_NO_SCROLLBARS);
        return 0;
    };
    // SAFETY: the caller's structure.
    i32::from(unsafe { write_info(si, &b[which as usize]) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetScrollPos(h: usize, which: i32) -> i32 {
    if which == SB_CTL {
        return send(h, SBM_GETPOS, 0, 0) as i32;
    }
    match bars(h, false) {
        Some(b) if matches!(which, SB_HORZ | SB_VERT) => b[which as usize].pos,
        _ => {
            set_error(ERROR_NO_SCROLLBARS);
            0
        }
    }
}

/// # Safety
/// `min` and `max` point at ints.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollRange(h: usize, which: i32, min: *mut i32, max: *mut i32) -> i32 {
    if which == SB_CTL {
        send(h, SBM_GETRANGE, min as usize, max as isize);
        return 1;
    }
    let (lo, hi) = match bars(h, false) {
        Some(b) if matches!(which, SB_HORZ | SB_VERT) => (b[which as usize].min, b[which as usize].max),
        _ => (0, 0),
    };
    // SAFETY: the caller's ints.
    unsafe {
        if !min.is_null() {
            min.write_unaligned(lo);
        }
        if !max.is_null() {
            max.write_unaligned(hi);
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetScrollPos(h: usize, which: i32, pos: i32, redraw: i32) -> i32 {
    let si = ScrollInfo { size: 28, mask: SIF_POS, pos, ..Default::default() };
    if which == SB_CTL {
        if !crate::window::exists(h) {
            return 0;
        }
        let old = ctl_bar_of(h).map_or(0, |b| b.pos);
        // SAFETY: a valid SCROLLINFO.
        unsafe { SetScrollInfo(h, which, &si, redraw) };
        return old;
    }
    let Some(b) = bars(h, false).filter(|_| matches!(which, SB_HORZ | SB_VERT)) else {
        set_error(ERROR_NO_SCROLLBARS);
        return 0;
    };
    let old = b[which as usize].pos;
    set_window_bar(h, which, &si, redraw != 0);
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn SetScrollRange(h: usize, which: i32, min: i32, max: i32, redraw: i32) -> i32 {
    let si = ScrollInfo { size: 28, mask: SIF_RANGE, min, max, ..Default::default() };
    if which != SB_CTL && !matches!(which, SB_HORZ | SB_VERT) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: a valid SCROLLINFO.
    unsafe { SetScrollInfo(h, which, &si, redraw) };
    1
}

/// A scroll bar control's numbers (None for another window).
fn ctl_bar_of(h: usize) -> Option<Bar> {
    if is_scrollbar(h) { ctl(h).map(|s| s.bar) } else { None }
}

fn is_scrollbar(h: usize) -> bool {
    let mut name = [0u16; 16];
    // SAFETY: a buffer of 16 units.
    let n = unsafe { crate::class::GetClassNameW(h, name.as_mut_ptr(), 16) };
    n == 9 && eq_nocase(&name[..9], &"ScrollBar".encode_utf16().collect::<alloc::vec::Vec<u16>>())
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowScrollBar(h: usize, which: i32, show: i32) -> i32 {
    if which == SB_CTL {
        crate::window::ShowWindow(h, if show != 0 { 5 } else { 0 });
        return 1;
    }
    if !crate::window::exists(h) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let (horz, vert) = match which {
        SB_HORZ => (true, false),
        SB_VERT => (false, true),
        SB_BOTH => (true, true),
        _ => return 0,
    };
    show_bars(h, horz, vert, show != 0);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableScrollBar(h: usize, which: i32, arrows: u32) -> i32 {
    let new = arrows & ESB_DISABLE_BOTH;
    if which == SB_CTL {
        let Some(b) = ctl_bar_of(h) else {
            return send(h, SBM_ENABLE_ARROWS, new as usize, 0) as i32;
        };
        if b.arrows == new {
            return 0;
        }
        send(h, SBM_ENABLE_ARROWS, new as usize, 0);
        return 1;
    }
    let Some(all) = bars(h, false) else {
        set_error(ERROR_NO_SCROLLBARS);
        return 0;
    };
    let ks: &[usize] = match which {
        SB_HORZ => &[0],
        SB_VERT => &[1],
        SB_BOTH => &[0, 1],
        _ => return 0,
    };
    let mut changed = false;
    for &k in ks {
        // (Measured, win/tests/c/ctlscroll.c: disabling an arrow of a
        // window's bar adds to what is disabled; a bar disabled whole
        // stays so, and the call answers FALSE.)
        let want = if new == 0 { 0 } else { all[k].arrows | new };
        if all[k].arrows != want {
            let mut b = all[k];
            b.arrows = want;
            put_bar(h, k, b);
            changed = true;
        }
    }
    if changed {
        redraw_window_bars(h);
    }
    i32::from(changed)
}

/// # Safety
/// `out` points at a SCROLLBARINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollBarInfo(h: usize, id: i32, out: *mut ScrollBarInfo) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    if unsafe { (out as *const u32).read_unaligned() } != size_of::<ScrollBarInfo>() as u32 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if id == OBJID_CLIENT {
        if ctl(h).is_some() && is_scrollbar(h) {
            // SAFETY: as above.
            return i32::from(unsafe { ctl_bar_info(h, out) });
        }
        return send(h, SBM_GETSCROLLBARINFO, 0, out as isize) as i32;
    }
    let vert = match id {
        OBJID_VSCROLL => true,
        OBJID_HSCROLL => false,
        _ => {
            set_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
    };
    let Some(i) = query(h) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    let b = bars(h, false).map_or(Bar::new(100), |b| b[usize::from(vert)]);
    let shown = bar_rect(&i, vert);
    // A hidden bar is where it would be.
    let r = shown.unwrap_or_else(|| {
        let c = i.client;
        let w = i.window;
        if vert { [c[2] - w[0], c[1] - w[1], c[2] - w[0] + ARROW, c[3] - w[1]] } else { [c[0] - w[0], c[3] - w[1], c[2] - w[0], c[3] - w[1] + ARROW] }
    });
    let len = if vert { r[3] - r[1] } else { r[2] - r[0] };
    let pos = if b.tracking { b.track } else { b.pos };
    let (arrow, top, bottom) = layout(len, &b, pos);
    // SAFETY: as above.
    unsafe {
        let o = &mut *out;
        o.rect = [r[0] + i.window[0], r[1] + i.window[1], r[2] + i.window[0], r[3] + i.window[1]];
        o.line = arrow;
        o.thumb_top = top;
        o.thumb_bottom = bottom;
        o.reserved = 0;
        o.state = states(len, &b, pos, shown.is_none());
    }
    1
}

/// WM_SYSCOMMAND SC_HSCROLL (0xF080) with hit test `hit` (HTHSCROLL or
/// HTVSCROLL) at screen point `lp`: a press on a window's bar.
pub fn track_window_bar(h: usize, hit: isize, lp: isize) {
    let vert = hit == crate::input::HTVSCROLL;
    let Some(i) = query(h) else { return };
    let Some(r) = bar_rect(&i, vert) else { return };
    let Some(all) = bars(h, false) else { return };
    let k = usize::from(vert);
    let b = all[k];
    if i.style & WS_DISABLED != 0 || b.arrows == ESB_DISABLE_BOTH {
        return;
    }
    let len = if vert { r[3] - r[1] } else { r[2] - r[0] };
    let (sx, sy) = (lo(lp) - i.window[0] - r[0], hi(lp) - i.window[1] - r[1]);
    let p = if vert { sy } else { sx };
    let part = part_at(len, &b, p);
    if (part == Part::LineUp || part == Part::PageUp) && b.arrows & ESB_DISABLE_LTUP != 0 || (part == Part::LineDown || part == Part::PageDown) && b.arrows & ESB_DISABLE_RTDN != 0 {
        return;
    }
    let msg = if vert { WM_VSCROLL } else { WM_HSCROLL };
    let tell = |code: u32, pos: i32| {
        send(h, msg, makewparam(code, pos as u32), 0);
    };
    // Points of messages to the window (client coordinates) along the bar.
    let (ox, oy) = (i.client[0] - i.window[0] - r[0], i.client[1] - i.window[1] - r[1]);
    let at = move |m: &crate::message::Msg| Some(if vert { hi(m.lparam) + oy } else { lo(m.lparam) + ox });
    let start = crate::input::capture();
    grab(h);
    let lost = move || crate::input::capture() != h;
    let _ = start;
    let set_pressed = |p: Option<Part>, tracking: bool, track: i32| {
        if let Some(mut all) = bars(h, false) {
            all[k].pressed = p;
            all[k].tracking = tracking;
            all[k].track = track;
            put_bar(h, k, all[k]);
            redraw_window_bars(h);
        }
    };
    if part == Part::Thumb {
        let (_, top, _) = layout(len, &b, b.pos);
        set_pressed(Some(Part::Thumb), true, b.pos);
        tell(SB_THUMBTRACK, b.pos);
        let mut last = b.pos;
        follow(h, &lost, &at, |e| {
            if let Event::Move(q) = e {
                let np = pos_for(len, &b, top + q - p);
                if np != last {
                    last = np;
                    set_pressed(Some(Part::Thumb), true, np);
                    tell(SB_THUMBTRACK, np);
                }
            }
        });
        set_pressed(None, false, last);
        if has_capture(h) {
            release();
        }
        tell(SB_THUMBPOSITION, last);
        tell(SB_ENDSCROLL, 0);
        return;
    }
    set_pressed(Some(part), false, b.pos);
    tell(code_of(part), 0);
    repeat_timer(h, REPEAT_FIRST);
    let mut here = p;
    follow(h, &lost, &at, |e| match e {
        Event::Move(q) => here = q,
        Event::Repeat => {
            repeat_timer(h, REPEAT_NEXT);
            if let Some(all) = bars(h, false) {
                if part_at(len, &all[k], here) == part {
                    tell(code_of(part), 0);
                }
            }
        }
        _ => {}
    });
    stop_repeat(h);
    set_pressed(None, false, b.pos);
    if has_capture(h) {
        release();
    }
    tell(SB_ENDSCROLL, 0);
}

// ---------------------------------------------------------- scrolling ----

const SW_SCROLLCHILDREN: u32 = 1;
const SW_INVALIDATE: u32 = 2;
const SW_ERASE: u32 = 4;
const RDW_INVALIDATE: u32 = 1;
const RDW_ERASE: u32 = 4;
const RDW_ALLCHILDREN: u32 = 0x80;

fn rect_of(a: [i32; 4]) -> Rect {
    Rect::new(a[0], a[1], a[2], a[3])
}

unsafe fn opt_rect(p: *const [i32; 4]) -> Option<[i32; 4]> {
    // SAFETY: the caller's rectangle, if any.
    (!p.is_null()).then(|| unsafe { p.read_unaligned() })
}

/// The region type of `r` (NULLREGION, SIMPLEREGION, COMPLEXREGION).
fn kind_of(r: &Rgn) -> i32 {
    match r.rects().count() {
        0 => 1,
        1 => 2,
        _ => 3,
    }
}

/// Moves the pixels of `scroll ∩ clip` by (dx, dy) on `hdc`; returns the
/// area uncovered.
fn move_pixels(hdc: usize, dx: i32, dy: i32, scroll: [i32; 4], clip: [i32; 4]) -> Rgn {
    let area = Rgn::combine(&Rgn::rect(rect_of(scroll)), &Rgn::rect(rect_of(clip)), Op::And);
    let mut moved = area.clone();
    moved.offset(dx, dy);
    let kept = Rgn::combine(&moved, &area, Op::And);
    let b = kept.bounds();
    if !kept.is_empty() {
        // SAFETY: copying within the caller's DC.
        unsafe { draw::BitBlt(hdc, b.left, b.top, b.right - b.left, b.bottom - b.top, hdc, b.left - dx, b.top - dy, draw::SRCCOPY) };
    }
    Rgn::combine(&area, &kept, Op::Diff)
}

/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollWindowEx(h: usize, dx: i32, dy: i32, scroll: *const [i32; 4], clip: *const [i32; 4], rgn: usize, update: *mut [i32; 4], flags: u32) -> i32 {
    let Some(i) = query(h) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    let client = [0, 0, i.client[2] - i.client[0], i.client[3] - i.client[1]];
    // SAFETY: the caller's rectangles.
    let (sr, cr) = unsafe { (opt_rect(scroll), opt_rect(clip)) };
    let s = sr.unwrap_or(client);
    let c = cr.map_or(client, |c| [c[0].max(0), c[1].max(0), c[2].min(client[2]), c[3].min(client[3])]);
    let uncovered = if visible(h) {
        let hdc = crate::paint::GetDC(h);
        let u = move_pixels(hdc, dx, dy, s, c);
        crate::paint::ReleaseDC(h, hdc);
        u
    } else {
        let area = Rgn::combine(&Rgn::rect(rect_of(s)), &Rgn::rect(rect_of(c)), Op::And);
        let mut moved = area.clone();
        moved.offset(dx, dy);
        Rgn::combine(&area, &Rgn::combine(&moved, &area, Op::And), Op::Diff)
    };
    // What was waiting to be painted in the scrolled area moves with it.
    if let Some((_, _, rects)) = crate::paint::update_state(h, opos_winabi::user::UPD_GET) {
        let old = Rgn::combine(&Rgn::from_rects(&rects), &Rgn::rect(rect_of(s)), Op::And);
        if !old.is_empty() {
            crate::paint::validate(h, Some(&old), 0);
            let mut moved = old.clone();
            moved.offset(dx, dy);
            let moved = Rgn::combine(&moved, &Rgn::rect(rect_of(c)), Op::And);
            crate::paint::invalidate(h, Some(&moved), RDW_INVALIDATE);
        }
    }
    if flags & SW_SCROLLCHILDREN != 0 {
        for child in crate::window::list(h, 0, false) {
            let Some(ci) = query(child) else { continue };
            if ci.style & WS_CHILD == 0 || ci.parent as usize != h {
                continue;
            }
            let o = i.client;
            let cr = [ci.window[0] - o[0], ci.window[1] - o[1], ci.window[2] - o[0], ci.window[3] - o[1]];
            if sr.is_none() || (cr[0] < s[2] && cr[2] > s[0] && cr[1] < s[3] && cr[3] > s[1]) {
                crate::window::shift_quietly(child, dx, dy);
            }
        }
    }
    if flags & SW_INVALIDATE != 0 && !uncovered.is_empty() {
        let f = RDW_INVALIDATE | if flags & SW_ERASE != 0 { RDW_ERASE } else { 0 } | if flags & SW_SCROLLCHILDREN != 0 { RDW_ALLCHILDREN } else { 0 };
        crate::paint::invalidate(h, Some(&uncovered), f);
    }
    if rgn != 0 {
        crate::paint::set_region(rgn, &uncovered);
    }
    if !update.is_null() {
        let b = uncovered.bounds();
        // SAFETY: the caller's rectangle.
        unsafe { update.write_unaligned(if uncovered.is_empty() { [0; 4] } else { [b.left, b.top, b.right, b.bottom] }) };
    }
    kind_of(&uncovered)
}

/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollWindow(h: usize, dx: i32, dy: i32, scroll: *const [i32; 4], clip: *const [i32; 4]) -> i32 {
    let flags = SW_INVALIDATE | SW_ERASE | if scroll.is_null() { SW_SCROLLCHILDREN } else { 0 };
    // SAFETY: forwarded.
    i32::from(unsafe { ScrollWindowEx(h, dx, dy, scroll, clip, 0, core::ptr::null_mut(), flags) } != 0)
}

/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollDC(hdc: usize, dx: i32, dy: i32, scroll: *const [i32; 4], clip: *const [i32; 4], rgn: usize, update: *mut [i32; 4]) -> i32 {
    let mut cb = [0i32; 4];
    // SAFETY: the caller's DC; a valid out rectangle.
    unsafe { draw::GetClipBox(hdc, &mut cb) };
    // SAFETY: the caller's rectangles.
    let (sr, cr) = unsafe { (opt_rect(scroll), opt_rect(clip)) };
    let s = sr.unwrap_or(cb);
    let c = cr.unwrap_or(s);
    let uncovered = move_pixels(hdc, dx, dy, s, c);
    if rgn != 0 {
        crate::paint::set_region(rgn, &uncovered);
    }
    if !update.is_null() {
        let b = uncovered.bounds();
        // SAFETY: the caller's rectangle.
        unsafe { update.write_unaligned(if uncovered.is_empty() { [0; 4] } else { [b.left, b.top, b.right, b.bottom] }) };
    }
    1
}

/// Sets a window bar as an edit control keeps its own: the range, page
/// and position, disabled (not hidden) when there is nothing to scroll,
/// enabled again when there is.
pub fn set_own_bar(h: usize, which: i32, max: i32, page: u32, pos: i32) {
    let si = ScrollInfo { size: 28, mask: SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL, min: 0, max, page, pos, track: 0 };
    set_window_bar(h, which, &si, true);
    if let Some(all) = bars(h, false) {
        let mut b = all[which as usize];
        if b.scrolls() && b.arrows != 0 {
            b.arrows = 0;
            put_bar(h, which as usize, b);
            redraw_window_bars(h);
        }
    }
}

/// Sets a window bar as a list box keeps its own: hidden when there is
/// nothing to scroll (disabled with `keep`, LBS_DISABLENOSCROLL).
pub fn set_list_bar(h: usize, which: i32, max: i32, page: u32, pos: i32, keep: bool) {
    let mask = SIF_RANGE | SIF_PAGE | SIF_POS | if keep { SIF_DISABLENOSCROLL } else { 0 };
    let si = ScrollInfo { size: 28, mask, min: 0, max, page, pos, track: 0 };
    set_window_bar(h, which, &si, true);
    if keep {
        if let Some(all) = bars(h, false) {
            let mut b = all[which as usize];
            if b.scrolls() && b.arrows != 0 {
                b.arrows = 0;
                put_bar(h, which as usize, b);
                redraw_window_bars(h);
            }
        }
    }
}
