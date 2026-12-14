//! BUTTON: push buttons, check boxes, radio buttons, group boxes and
//! owner-drawn buttons.
//!
//! What a button does was measured on Windows 11 (win/tests/c/
//! ctlbutton.c). Its state (BM_GETSTATE) holds the check (bits 0-1),
//! BST_PUSHED (4) and BST_FOCUS (8), and two bits Windows shows as well:
//! 0x20 while the button is held (by the space bar or the mouse) and 0x40
//! while the mouse holds it. A press takes the focus and the capture and
//! sends BM_SETSTATE TRUE; the release sends BM_SETSTATE FALSE, checks an
//! automatic button (BM_SETCHECK, to every radio button of the group),
//! releases the capture (WM_CAPTURECHANGED) and then tells the parent
//! BN_CLICKED. A radio button that gets the focus unchecked other than by
//! a click tells BN_CLICKED (so that a dialog checks it as the focus
//! moves). BS_NOTIFY adds BN_SETFOCUS, BN_KILLFOCUS and BN_DBLCLK.

use super::draw::{self, Canvas};
use super::*;

const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BM_GETSTATE: u32 = 0x00F2;
const BM_SETSTATE: u32 = 0x00F3;
const BM_SETSTYLE: u32 = 0x00F4;
const BM_CLICK: u32 = 0x00F5;
const BM_GETIMAGE: u32 = 0x00F6;
const BM_SETIMAGE: u32 = 0x00F7;
const BM_SETDONTCLICK: u32 = 0x00F8;

const BN_CLICKED: u32 = 0;
const BN_DBLCLK: u32 = 5;
const BN_SETFOCUS: u32 = 6;
const BN_KILLFOCUS: u32 = 7;

pub const BS_PUSHBUTTON: u32 = 0;
pub const BS_DEFPUSHBUTTON: u32 = 1;
const BS_CHECKBOX: u32 = 2;
const BS_AUTOCHECKBOX: u32 = 3;
const BS_RADIOBUTTON: u32 = 4;
const BS_3STATE: u32 = 5;
const BS_AUTO3STATE: u32 = 6;
const BS_GROUPBOX: u32 = 7;
const BS_USERBUTTON: u32 = 8;
const BS_AUTORADIOBUTTON: u32 = 9;
const BS_PUSHBOX: u32 = 0xA;
const BS_OWNERDRAW: u32 = 0xB;
const BS_LEFTTEXT: u32 = 0x20;
const BS_ICON: u32 = 0x40;
const BS_BITMAP: u32 = 0x80;
const BS_LEFT: u32 = 0x100;
const BS_RIGHT: u32 = 0x200;
const BS_CENTER: u32 = 0x300;
const BS_TOP: u32 = 0x400;
const BS_BOTTOM: u32 = 0x800;
const BS_VCENTER: u32 = 0xC00;
const BS_PUSHLIKE: u32 = 0x1000;
const BS_MULTILINE: u32 = 0x2000;
const BS_NOTIFY: u32 = 0x4000;

const BST_PUSHED: u32 = 4;
const BST_FOCUS: u32 = 8;
/// Held by the space bar or the mouse.
const HELD: u32 = 0x20;
/// Held by the mouse.
const MOUSE: u32 = 0x40;

const ODT_BUTTON: u32 = 4;
const ODA_DRAWENTIRE: u32 = 1;
const ODA_SELECT: u32 = 2;
const ODA_FOCUS: u32 = 4;
const ODS_SELECTED: u32 = 1;
const ODS_DISABLED: u32 = 4;
const ODS_FOCUS: u32 = 0x10;

const HTTRANSPARENT: isize = -1;
const VK_SPACE: usize = 0x20;

/// The size of a check box's box and a radio button's circle.
const BOX: i32 = 13;
/// From the box to the text.
const GAP: i32 = 4;

struct Button {
    state: u32,
    font: usize,
    image: usize,
}

fn kind(style: u32) -> u32 {
    style & 0xF
}

/// The highest check BM_SETCHECK keeps (0: the button has none).
fn max_check(style: u32) -> u32 {
    match kind(style) {
        BS_CHECKBOX | BS_AUTOCHECKBOX | BS_RADIOBUTTON | BS_AUTORADIOBUTTON => 1,
        BS_3STATE | BS_AUTO3STATE => 2,
        _ => 0,
    }
}

fn is_radio(style: u32) -> bool {
    matches!(kind(style), BS_RADIOBUTTON | BS_AUTORADIOBUTTON)
}

fn is_push(style: u32) -> bool {
    matches!(kind(style), BS_PUSHBUTTON | BS_DEFPUSHBUTTON | BS_USERBUTTON | BS_PUSHBOX | 0xC..=0xF) || (max_check(style) > 0 && style & BS_PUSHLIKE != 0)
}

fn dlg_code(style: u32) -> isize {
    match kind(style) {
        BS_PUSHBUTTON | BS_USERBUTTON => DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON,
        BS_DEFPUSHBUTTON => DLGC_BUTTON | DLGC_DEFPUSHBUTTON,
        BS_RADIOBUTTON | BS_AUTORADIOBUTTON => DLGC_BUTTON | DLGC_RADIOBUTTON,
        BS_GROUPBOX => DLGC_STATIC,
        _ => DLGC_BUTTON,
    }
}

fn st(h: usize) -> Option<&'static mut Button> {
    state::<Button>(h)
}

/// The button's procedure (both kinds).
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        if !attach(h, Button { state: 0, font: 0, image: 0 }) {
            return 0;
        }
        // (Measured: a BS_USERBUTTON is made a BS_PUSHBUTTON.)
        let st = style(h);
        if kind(st) == BS_USERBUTTON {
            set_style(h, st & !0xF);
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(b) = st(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    let style = style(h);
    match msg {
        WM_NCDESTROY => {
            detach::<Button>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_GETDLGCODE => dlg_code(style),
        WM_ENABLE => {
            paint_now(h, ODA_DRAWENTIRE);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            if msg == WM_PRINTCLIENT {
                paint(h, wp, ODA_DRAWENTIRE);
            } else {
                let mut ps = [0u8; 72];
                // SAFETY: a PAINTSTRUCT's room.
                let hdc = unsafe { crate::paint::BeginPaint(h, ps.as_mut_ptr() as *mut _) };
                if hdc != 0 {
                    paint(h, hdc, ODA_DRAWENTIRE);
                }
                // SAFETY: the structure BeginPaint filled.
                unsafe { crate::paint::EndPaint(h, ps.as_ptr() as *const _) };
            }
            0
        }
        WM_SETTEXT => {
            // SAFETY: forwarded.
            let r = unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
            paint_now(h, ODA_DRAWENTIRE);
            r
        }
        WM_SETFONT => {
            b.font = wp;
            if lp != 0 {
                invalidate(h, true);
            }
            0
        }
        WM_GETFONT => b.font as isize,
        WM_SETFOCUS => {
            b.state |= BST_FOCUS;
            paint_now(h, ODA_FOCUS);
            if style & BS_NOTIFY != 0 {
                notify(h, BN_SETFOCUS);
            }
            // A radio button reached other than by a click: clicked.
            if let Some(b) = st(h) {
                if is_radio(style) && b.state & 3 == 0 && b.state & MOUSE == 0 {
                    notify(h, BN_CLICKED);
                }
            }
            0
        }
        WM_KILLFOCUS => {
            if style & BS_NOTIFY != 0 {
                notify(h, BN_KILLFOCUS);
            }
            let Some(b) = st(h) else { return 0 };
            b.state &= !BST_FOCUS;
            paint_now(h, ODA_FOCUS);
            if st(h).is_some_and(|b| b.state & HELD != 0) {
                let pushed = st(h).is_some_and(|b| b.state & BST_PUSHED != 0);
                release_click(h, pushed);
            }
            0
        }
        WM_LBUTTONDBLCLK if style & BS_NOTIFY != 0 || matches!(kind(style), BS_RADIOBUTTON | BS_USERBUTTON | BS_OWNERDRAW) => {
            notify(h, BN_DBLCLK);
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            b.state |= MOUSE;
            if focus() != h && style & WS_DISABLED == 0 {
                set_focus(h);
            }
            if !alive(h) {
                return 0;
            }
            grab(h);
            if let Some(b) = st(h) {
                b.state |= HELD | MOUSE;
            }
            send(h, BM_SETSTATE, 1, 0);
            0
        }
        WM_MOUSEMOVE => {
            if b.state & MOUSE != 0 && has_capture(h) {
                let inside = inside(h, lp);
                if inside != (b.state & BST_PUSHED != 0) {
                    send(h, BM_SETSTATE, usize::from(inside), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            if b.state & MOUSE != 0 {
                let click = b.state & BST_PUSHED != 0 && inside(h, lp);
                release_click(h, click);
            }
            0
        }
        WM_CAPTURECHANGED => {
            if b.state & (HELD | MOUSE) != 0 {
                b.state &= !(HELD | MOUSE);
                if b.state & BST_PUSHED != 0 {
                    send(h, BM_SETSTATE, 0, 0);
                }
            }
            0
        }
        WM_KEYDOWN => {
            if wp == VK_SPACE && b.state & MOUSE == 0 {
                grab(h);
                if let Some(b) = st(h) {
                    b.state |= HELD;
                }
                send(h, BM_SETSTATE, 1, 0);
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_KEYUP => {
            if wp == VK_SPACE && b.state & HELD != 0 && b.state & MOUSE == 0 {
                let pushed = b.state & BST_PUSHED != 0;
                release_click(h, pushed);
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_CHAR => {
            // '+' and '=' check a check box, '-' clears it.
            let c = wp as u32;
            if matches!(kind(style), BS_CHECKBOX | BS_AUTOCHECKBOX | BS_3STATE | BS_AUTO3STATE) && matches!(c, 0x2B | 0x3D | 0x2D) {
                let want = u32::from(c != 0x2D);
                if b.state & 3 != want {
                    if matches!(kind(style), BS_AUTOCHECKBOX | BS_AUTO3STATE) {
                        send(h, BM_SETCHECK, want as usize, 0);
                    }
                    grab(h);
                    release();
                    if alive(h) {
                        notify(h, BN_CLICKED);
                    }
                }
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        BM_GETCHECK => (b.state & 3) as isize,
        BM_SETCHECK => {
            let max = max_check(style);
            if max == 0 {
                return 0;
            }
            let new = (wp as u32).min(max);
            // A radio button is a tab stop while checked (measured,
            // dlgkeys.c: the dialog manager's Tab reaches the checked one).
            if is_radio(style) {
                let s = if new != 0 { style | WS_TABSTOP } else { style & !WS_TABSTOP };
                if s != style {
                    set_style(h, s);
                }
            }
            if b.state & 3 != new {
                b.state = (b.state & !3) | new;
                paint_now(h, ODA_DRAWENTIRE);
            }
            0
        }
        BM_GETSTATE => b.state as isize,
        BM_SETSTATE => {
            let old = b.state;
            if wp != 0 {
                b.state |= BST_PUSHED;
            } else {
                b.state &= !BST_PUSHED;
            }
            if old != b.state {
                paint_now(h, ODA_SELECT);
            }
            0
        }
        BM_SETSTYLE => {
            set_style(h, (style & 0xFFFF_0000) | (wp as u32 & 0xFFFF));
            if lp != 0 {
                invalidate(h, true);
                update(h);
            }
            0
        }
        BM_CLICK => {
            send(h, WM_LBUTTONDOWN, 1, 0);
            send(h, WM_LBUTTONUP, 0, 0);
            0
        }
        BM_GETIMAGE => {
            if style & (BS_BITMAP | BS_ICON) != 0 {
                b.image as isize
            } else {
                0
            }
        }
        BM_SETIMAGE => {
            let old = b.image;
            b.image = lp as usize;
            invalidate(h, true);
            old as isize
        }
        BM_SETDONTCLICK => 0,
        WM_NCHITTEST if kind(style) == BS_GROUPBOX => HTTRANSPARENT,
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}

/// Whether a mouse message's point is inside the client area.
fn inside(h: usize, lp: isize) -> bool {
    let (w, ht) = client_size(h);
    let (x, y) = (lo(lp), hi(lp));
    x >= 0 && y >= 0 && x < w && y < ht
}

/// The end of a press: BM_SETSTATE FALSE and, for a click, the automatic
/// check; the capture released; BN_CLICKED for a click.
fn release_click(h: usize, click: bool) {
    let pushed = st(h).is_some_and(|b| b.state & BST_PUSHED != 0);
    if let Some(b) = st(h) {
        b.state &= !(HELD | MOUSE);
    }
    if pushed {
        send(h, BM_SETSTATE, 0, 0);
    }
    let style = style(h);
    if click && alive(h) {
        match kind(style) {
            BS_AUTOCHECKBOX => {
                let c = st(h).map_or(0, |b| b.state & 3);
                send(h, BM_SETCHECK, usize::from(c == 0), 0);
            }
            BS_AUTO3STATE => {
                let c = st(h).map_or(0, |b| b.state & 3);
                send(h, BM_SETCHECK, ((c + 1) % 3) as usize, 0);
            }
            BS_AUTORADIOBUTTON => check_group(h),
            _ => {}
        }
    }
    if has_capture(h) {
        release();
    } else {
        grab(h);
        release();
    }
    if click && alive(h) {
        notify(h, BN_CLICKED);
    }
}

/// The next window of `h`'s group as the dialog manager walks it: the
/// next sibling (the first after the last), or, where the next starts a
/// group (WS_GROUP), the first of `h`'s own group.
fn next_in_group(h: usize) -> usize {
    let p = crate::window::GetParent(h);
    let first = crate::window::GetWindow(p, 5);
    let mut n = crate::window::GetWindow(h, 2);
    if n == 0 {
        n = first;
    }
    if n == 0 || n == h {
        return h;
    }
    if style(n) & WS_GROUP == 0 {
        return n;
    }
    // Back to the start of h's group.
    let mut g = h;
    loop {
        if style(g) & WS_GROUP != 0 {
            return g;
        }
        let mut prev = crate::window::GetWindow(g, 3);
        if prev == 0 {
            prev = crate::window::GetWindow(first, 1);
        }
        if prev == 0 || prev == h {
            return g;
        }
        g = prev;
    }
}

/// Checks automatic radio button `h` and clears every other radio button
/// of its group (measured: WM_GETDLGCODE to each window of the group from
/// `h` on, BM_SETCHECK to those that are radio buttons).
fn check_group(h: usize) {
    let mut w = h;
    let mut n = 0;
    loop {
        // (Hidden and disabled ones are passed over: measured, dlgkeys.c.)
        let s = style(w);
        let open = s & WS_VISIBLE != 0 && s & WS_DISABLED == 0;
        if (w == h || open) && send(w, WM_GETDLGCODE, 0, 0) & DLGC_RADIOBUTTON != 0 {
            send(w, BM_SETCHECK, usize::from(w == h), 0);
        }
        w = next_in_group(w);
        n += 1;
        if w == h || w == 0 || n > 1000 {
            break;
        }
    }
}

// ------------------------------------------------------------ drawing ----

/// Paints now (if the button is on the screen), as Windows's buttons do
/// when their state changes.
fn paint_now(h: usize, action: u32) {
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc != 0 {
        paint(h, hdc, action);
        crate::paint::ReleaseDC(h, hdc);
    }
}

#[repr(C)]
struct DrawItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    action: u32,
    state: u32,
    hwnd: usize,
    hdc: usize,
    rect: [i32; 4],
    data: usize,
}

fn paint(h: usize, hdc: usize, action: u32) {
    let Some(b) = st(h) else { return };
    let (state, font) = (b.state, b.font);
    let style = style(h);
    let (w, ht) = client_size(h);
    let disabled = style & WS_DISABLED != 0;
    if kind(style) == BS_OWNERDRAW {
        ctlcolor(h, hdc, WM_CTLCOLORBTN);
        let mut s = 0;
        if state & BST_PUSHED != 0 {
            s |= ODS_SELECTED;
        }
        if state & BST_FOCUS != 0 {
            s |= ODS_FOCUS;
        }
        if disabled {
            s |= ODS_DISABLED;
        }
        let d = DrawItem { ctl_type: ODT_BUTTON, ctl_id: id(h), item_id: 0, action, state: s, hwnd: h, hdc, rect: [0, 0, w, ht], data: 0 };
        send(parent(h), WM_DRAWITEM, id(h) as usize, &d as *const DrawItem as isize);
        return;
    }
    let push = is_push(style);
    let Some(mut c) = Canvas::new(w, ht) else { return };
    let brush = ctlcolor(h, c.dc, if push { WM_CTLCOLORBTN } else { WM_CTLCOLORSTATIC });
    c.brush([0, 0, w, ht], brush);
    // SAFETY: our canvas's DC.
    let text_color = unsafe { draw::GetTextColor(c.dc) };
    let text = window_text(h);
    let font = draw::font_or_system(font);
    let pushed = state & BST_PUSHED != 0;
    let focused = state & BST_FOCUS != 0;
    let check = state & 3;
    let mut prefix = draw::DT_HIDEPREFIX;
    if text.contains(&0x26) && crate::keyboard::GetKeyState(0x12) < 0 {
        prefix = 0;
    }
    if push {
        let default = kind(style) == BS_DEFPUSHBUTTON;
        let on = pushed || (style & BS_PUSHLIKE != 0 && check != 0);
        let r = [0, 0, w, ht];
        let (fill, edge, fg) = if disabled {
            (draw::DISABLED_FACE, draw::DISABLED_BORDER, draw::DISABLED_TEXT)
        } else if default || (style & BS_PUSHLIKE != 0 && check != 0) {
            (if pushed { draw::accent_pressed() } else { draw::accent() }, if pushed { draw::accent_pressed() } else { draw::accent() }, draw::ACCENT_TEXT)
        } else {
            (if on { draw::FACE_PRESSED } else { draw::FACE }, draw::BORDER, draw::TEXT)
        };
        c.round(r, opos_winabi::theme::BUTTON_RADIUS as i32, fill);
        c.rim(r, opos_winabi::theme::BUTTON_RADIUS as i32, edge);
        if focused && !disabled {
            if default {
                c.rim([2, 2, w - 2, ht - 2], 2, draw::ACCENT_TEXT);
            } else {
                c.ring(r, opos_winabi::theme::BUTTON_RADIUS as i32, 2, draw::accent());
            }
        }
        let flags = align(style, draw::DT_CENTER, draw::DT_VCENTER) | prefix;
        let tr = [4, 2, w - 4, ht - 2];
        c.text(font, draw::cref(fg), tr, &text, flags);
    } else if kind(style) == BS_GROUPBOX {
        let tm = draw::metrics(font);
        let top = tm.height / 2;
        c.rim([0, top, w, ht], opos_winabi::theme::BUTTON_RADIUS as i32, if disabled { draw::DISABLED_BORDER } else { draw::BORDER });
        if !text.is_empty() {
            let (tw, _) = draw::extent(font, &text);
            let x = if style & BS_CENTER == BS_RIGHT {
                w - 8 - tw - 2
            } else if style & BS_CENTER == BS_CENTER {
                (w - tw) / 2 - 2
            } else {
                8
            };
            c.brush([x, 0, x + tw + 4, tm.height], brush);
            let fg = if disabled { draw::cref(draw::DISABLED_TEXT) } else { text_color };
            c.text(font, fg, [x + 2, 0, x + 2 + tw, tm.height], &text, draw::DT_SINGLELINE | prefix);
        }
    } else {
        // Check boxes and radio buttons: the box, then the text.
        let left_text = style & BS_LEFTTEXT != 0;
        let by = match style & BS_VCENTER {
            BS_TOP => 0,
            BS_BOTTOM => ht - BOX,
            _ => (ht - BOX) / 2,
        };
        let bx = if left_text { w - BOX } else { 0 };
        let radio = is_radio(style);
        let on = check != 0;
        let (face, edge) = if disabled {
            (draw::DISABLED_FACE, draw::DISABLED_BORDER)
        } else if on {
            (if pushed { draw::accent_pressed() } else { draw::accent() }, if pushed { draw::accent_pressed() } else { draw::accent() })
        } else {
            (if pushed { draw::FACE_PRESSED } else { 0xFFFFFF }, draw::BORDER_STRONG)
        };
        if radio {
            c.disc(bx, by, BOX, face);
            c.circle(bx, by, BOX, 1, edge);
            if on {
                let dot = if disabled { draw::DISABLED_TEXT } else { draw::ACCENT_TEXT };
                c.disc(bx + 4, by + 4, BOX - 8, dot);
            }
        } else {
            c.round([bx, by, bx + BOX, by + BOX], 3, face);
            c.rim([bx, by, bx + BOX, by + BOX], 3, edge);
            let mark = if disabled { draw::DISABLED_TEXT } else { draw::ACCENT_TEXT };
            if check == 1 {
                draw::check_mark(&mut c, bx, by, BOX, mark);
            } else if check == 2 {
                c.fill([bx + 3, by + BOX / 2 - 1, bx + BOX - 3, by + BOX / 2 + 1], mark);
            }
        }
        let tr = if left_text { [0, 0, w - BOX - GAP, ht] } else { [BOX + GAP, 0, w, ht] };
        let fg = if disabled { draw::cref(draw::DISABLED_TEXT) } else { text_color };
        let flags = align(style, 0, draw::DT_VCENTER) | prefix;
        c.text(font, fg, tr, &text, flags);
        if focused && !text.is_empty() {
            let mut calc = tr;
            // SAFETY: our canvas's DC; the text's units.
            unsafe {
                let old = draw::SelectObject(c.dc, font);
                crate::text::DrawTextW(c.dc, text.as_ptr(), text.len() as i32, &mut calc as *mut [i32; 4] as *mut _, flags | draw::DT_CALCRECT);
                draw::SelectObject(c.dc, old);
            }
            let th = calc[3] - calc[1];
            let tw = calc[2] - calc[0];
            let x0 = match style & BS_CENTER {
                BS_RIGHT => tr[2] - tw,
                BS_CENTER => tr[0] + (tr[2] - tr[0] - tw) / 2,
                _ => tr[0],
            };
            let y0 = match style & BS_VCENTER {
                BS_TOP => 0,
                BS_BOTTOM => ht - th,
                _ => (ht - th) / 2,
            };
            draw::focus_rim(&mut c, [x0 - 2, y0 - 1, (x0 + tw + 2).min(w), (y0 + th + 1).min(ht)]);
        }
    }
    let _ = action;
    if kind(style) == BS_GROUPBOX {
        // A group box leaves its inside alone, as Windows's does (what
        // the parent paints there stays: ChooseFont's sample is painted
        // inside its Sample group): only the bands holding the frame and
        // the title are copied.
        let band = opos_winabi::theme::BUTTON_RADIUS as i32 + 1;
        let top = draw::metrics(font).height.max(band);
        c.blit_part(hdc, [0, 0, w, top + band]);
        c.blit_part(hdc, [0, ht - band, w, ht]);
        c.blit_part(hdc, [0, 0, band, ht]);
        c.blit_part(hdc, [w - band, 0, w, ht]);
        return;
    }
    c.blit(hdc, 0, 0);
}

/// DrawText flags for the button's alignment styles (single line unless
/// BS_MULTILINE).
fn align(style: u32, hdefault: u32, vdefault: u32) -> u32 {
    let hz = match style & BS_CENTER {
        BS_LEFT => 0,
        BS_RIGHT => draw::DT_RIGHT,
        BS_CENTER => draw::DT_CENTER,
        _ => hdefault,
    };
    if style & BS_MULTILINE != 0 {
        return hz | draw::DT_WORDBREAK;
    }
    let vt = match style & BS_VCENTER {
        BS_TOP => 0,
        BS_BOTTOM => draw::DT_BOTTOM,
        BS_VCENTER => draw::DT_VCENTER,
        _ => vdefault,
    };
    hz | vt | draw::DT_SINGLELINE
}
