//! COMBOBOX: a selection field with a list, simple (the list always
//! shows under an edit field), drop-down (an edit field and a list that
//! drops down) and drop-down list (a field that shows the selection).
//!
//! Measured on Windows 11 (win/tests/c/ctlcombo.c):
//!
//! * The combo box makes an "Edit" child (identifier 1001, ES_NOHIDESEL
//!   and the undocumented ES_COMBO 0x200, ES_AUTOHSCROLL for
//!   CBS_AUTOHSCROLL) and a "ComboLBox" list (identifier 1000,
//!   LBS_COMBOBOX | LBS_NOTIFY and the CBS_ styles' list box twins, the
//!   combo box's WS_VSCROLL, which the combo box takes off itself). A
//!   simple combo box's list is its child with a client edge; a drop-down
//!   one is a hidden child of the desktop (WS_BORDER, WS_EX_TOOLWINDOW),
//!   at (0, field height) of the screen until it drops, and topmost when
//!   it shows. Non-owner-drawn combo boxes get CBS_HASSTRINGS.
//! * The field is the font's height + 2 (owner-drawn: WM_MEASUREITEM for
//!   item -1, before the list asks for item 0), inside 3 pixels; the
//!   button is the scroll bar width, 2 pixels in. A drop-down combo box is
//!   as high as its field; the height it was made with sets how much room
//!   the list has below it (cut to whole items). The font changes all of
//!   that at once, and the field is drawn again.
//! * The list's notifications come to the combo box as WM_COMMAND (and its
//!   owner-draw messages, passed on to the parent as the combo box's own);
//!   the edit field's too, except that it tells its losing the focus with
//!   message 0x167, and asks CB_GETEXTENDEDUI and CB_GETDROPPEDSTATE
//!   before handing Up and Down to the combo box (F4 without asking).
//! * A selection by the keyboard while closed sends CBN_SELENDOK then
//!   CBN_SELCHANGE; while dropped, CBN_SELCHANGE alone; a click in a
//!   dropped list CBN_SELENDOK, closes it (CBN_CLOSEUP) and then sends
//!   CBN_SELCHANGE. The field shows the new selection after them.
//! * Dropping sends CBN_DROPDOWN first, then shows the list (no longer
//!   than its items, unless it has none) with the selection at the top (as far as it goes)
//!   and gives it the capture.
//!   Closing sends CBN_SELENDOK (Return, F4, Alt+Up, a click) or
//!   CBN_SELENDCANCEL (Escape, a click elsewhere, the focus going), sets
//!   the combo box's own size again (a SetWindowPos that changes nothing)
//!   and sends CBN_CLOSEUP. Losing the focus sends CBN_SELENDCANCEL even
//!   when closed (not for a simple combo box), then CBN_KILLFOCUS.
//! * A press on a drop-down list combo box (on the button of a drop-down
//!   one) takes the focus, drops the list and keeps the capture until the
//!   release, which hands it to the list. A dropped list follows the mouse
//!   without telling; its press sends WM_LBTRACKPOINT (0x131) to the combo
//!   box.
//! * CB_SETCURSEL also puts the item at the top of the list; text typed in
//!   a simple (or dropped) combo box's edit field selects the first item
//!   it starts (none: the top goes to 0). WM_SETTEXT, CB_SETEDITSEL and
//!   CB_LIMITTEXT answer CB_ERR in a drop-down list combo box.
//!
//! The drop-down's own drag (pressing the button and releasing over the
//! list) chooses the item released on.

use super::draw::{self, Canvas};
use super::*;
use alloc::vec;
use alloc::vec::Vec;

const CBS_SIMPLE: u32 = 0x1;
const CBS_DROPDOWN: u32 = 0x2;
const CBS_DROPDOWNLIST: u32 = 0x3;
const CBS_OWNERDRAWFIXED: u32 = 0x10;
const CBS_OWNERDRAWVARIABLE: u32 = 0x20;
const CBS_AUTOHSCROLL: u32 = 0x40;
const CBS_OEMCONVERT: u32 = 0x80;
const CBS_SORT: u32 = 0x100;
const CBS_HASSTRINGS: u32 = 0x200;
const CBS_NOINTEGRALHEIGHT: u32 = 0x400;
const CBS_DISABLENOSCROLL: u32 = 0x800;
const CBS_UPPERCASE: u32 = 0x2000;
const CBS_LOWERCASE: u32 = 0x4000;

const LBS_NOTIFY: u32 = 0x1;
const LBS_SORT: u32 = 0x2;
const LBS_OWNERDRAWFIXED: u32 = 0x10;
const LBS_OWNERDRAWVARIABLE: u32 = 0x20;
const LBS_HASSTRINGS: u32 = 0x40;
const LBS_NOINTEGRALHEIGHT: u32 = 0x100;
const LBS_DISABLENOSCROLL: u32 = 0x1000;
const LBS_COMBOBOX: u32 = 0x8000;

const ES_UPPERCASE: u32 = 0x8;
const ES_LOWERCASE: u32 = 0x10;
const ES_AUTOHSCROLL: u32 = 0x80;
const ES_NOHIDESEL: u32 = 0x100;
const ES_OEMCONVERT: u32 = 0x400;

const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_EX_TOOLWINDOW: u32 = 0x80;

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_LIMITTEXT: u32 = 0x00C5;
const EN_SETFOCUS: u32 = 0x100;
const EN_CHANGE: u32 = 0x300;
const EN_UPDATE: u32 = 0x400;
const EN_ERRSPACE: u32 = 0x500;
const LBN_ERRSPACE: u32 = 0xFFFE;
const LBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;

const CBN_ERRSPACE: u32 = 0xFFFF;
const CBN_SELCHANGE: u32 = 1;
const CBN_DBLCLK: u32 = 2;
const CBN_SETFOCUS: u32 = 3;
const CBN_KILLFOCUS: u32 = 4;
const CBN_EDITCHANGE: u32 = 5;
const CBN_EDITUPDATE: u32 = 6;
const CBN_DROPDOWN: u32 = 7;
const CBN_CLOSEUP: u32 = 8;
const CBN_SELENDOK: u32 = 9;
const CBN_SELENDCANCEL: u32 = 10;

pub const CB_GETEDITSEL: u32 = 0x0140;
pub const CB_LIMITTEXT: u32 = 0x0141;
pub const CB_SETEDITSEL: u32 = 0x0142;
pub const CB_ADDSTRING: u32 = 0x0143;
pub const CB_DELETESTRING: u32 = 0x0144;
pub const CB_DIR: u32 = 0x0145;
pub const CB_GETCOUNT: u32 = 0x0146;
pub const CB_GETCURSEL: u32 = 0x0147;
pub const CB_GETLBTEXT: u32 = 0x0148;
pub const CB_GETLBTEXTLEN: u32 = 0x0149;
pub const CB_INSERTSTRING: u32 = 0x014A;
pub const CB_RESETCONTENT: u32 = 0x014B;
pub const CB_FINDSTRING: u32 = 0x014C;
pub const CB_SELECTSTRING: u32 = 0x014D;
pub const CB_SETCURSEL: u32 = 0x014E;
pub const CB_SHOWDROPDOWN: u32 = 0x014F;
pub const CB_GETITEMDATA: u32 = 0x0150;
pub const CB_SETITEMDATA: u32 = 0x0151;
pub const CB_GETDROPPEDCONTROLRECT: u32 = 0x0152;
pub const CB_SETITEMHEIGHT: u32 = 0x0153;
pub const CB_GETITEMHEIGHT: u32 = 0x0154;
pub const CB_SETEXTENDEDUI: u32 = 0x0155;
pub const CB_GETEXTENDEDUI: u32 = 0x0156;
pub const CB_GETDROPPEDSTATE: u32 = 0x0157;
pub const CB_FINDSTRINGEXACT: u32 = 0x0158;
pub const CB_SETLOCALE: u32 = 0x0159;
pub const CB_GETLOCALE: u32 = 0x015A;
pub const CB_GETTOPINDEX: u32 = 0x015B;
pub const CB_SETTOPINDEX: u32 = 0x015C;
pub const CB_GETHORIZONTALEXTENT: u32 = 0x015D;
pub const CB_SETHORIZONTALEXTENT: u32 = 0x015E;
pub const CB_GETDROPPEDWIDTH: u32 = 0x015F;
pub const CB_SETDROPPEDWIDTH: u32 = 0x0160;
pub const CB_INITSTORAGE: u32 = 0x0161;
pub const CB_GETCOMBOBOXINFO: u32 = 0x0164;
/// What a combo box's edit field sends its combo box when it loses the
/// focus (measured; Windows has no name for it).
pub const CB_EDIT_KILLFOCUS: u32 = 0x0167;

const LB_ADDSTRING: u32 = 0x0180;
const LB_INSERTSTRING: u32 = 0x0181;
const LB_DELETESTRING: u32 = 0x0182;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_SETCURSEL: u32 = 0x0186;
const LB_GETCURSEL: u32 = 0x0188;
const LB_GETTEXT: u32 = 0x0189;
const LB_GETTEXTLEN: u32 = 0x018A;
const LB_GETCOUNT: u32 = 0x018B;
const LB_SELECTSTRING: u32 = 0x018C;
const LB_DIR: u32 = 0x018D;
const LB_GETTOPINDEX: u32 = 0x018E;
const LB_FINDSTRING: u32 = 0x018F;
const LB_GETHORIZONTALEXTENT: u32 = 0x0193;
const LB_SETHORIZONTALEXTENT: u32 = 0x0194;
const LB_SETTOPINDEX: u32 = 0x0197;
const LB_GETITEMDATA: u32 = 0x0199;
const LB_SETITEMDATA: u32 = 0x019A;
const LB_SETITEMHEIGHT: u32 = 0x01A0;
const LB_GETITEMHEIGHT: u32 = 0x01A1;
const LB_FINDSTRINGEXACT: u32 = 0x01A2;
const LB_SETLOCALE: u32 = 0x01A5;
const LB_GETLOCALE: u32 = 0x01A6;
const LB_INITSTORAGE: u32 = 0x01A8;
const LB_ITEMFROMPOINT: u32 = 0x01A9;

const WM_LBTRACKPOINT: u32 = 0x0131;
const DLGC_WANTMESSAGE: isize = 0x0004;
const ODT_COMBOBOX: u32 = 3;
const ODA_DRAWENTIRE: u32 = 1;
const ODS_SELECTED: u32 = 0x1;
const ODS_DISABLED: u32 = 0x4;
const ODS_FOCUS: u32 = 0x10;
const ODS_COMBOBOXEDIT: u32 = 0x1000;
const STATE_SYSTEM_PRESSED: u32 = 0x8;
const STATE_SYSTEM_INVISIBLE: u32 = 0x8000;

const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_F4: u32 = 0x73;

const CB_ERR: isize = -1;
const HWND_TOPMOST: usize = usize::MAX;
const COLOR_WINDOW: i32 = 5;
const COLOR_BTNFACE: i32 = 15;

/// The edit field's and the list's identifiers (measured).
const EDIT_ID: usize = 1001;
const LIST_ID: usize = 1000;

pub struct Combo {
    /// CBS_SIMPLE, CBS_DROPDOWN or CBS_DROPDOWNLIST.
    kind: u32,
    edit: usize,
    list: usize,
    font: usize,
    /// The selection field's height (inside its 3-pixel frame).
    sel_h: i32,
    /// The room below the field the list has (the height the combo box
    /// was made with, less the field).
    list_h: i32,
    drop_w: i32,
    dropped: bool,
    focused: bool,
    extended: bool,
    /// A press on the button is being followed (the combo box has the
    /// capture).
    tracking: bool,
    /// The last LBN_SELCHANGE came from a release in the list.
    released: bool,
    /// The combo box is setting its own size.
    sizing: bool,
    /// The combo box was made with WS_VSCROLL (its list gets it).
    vscroll: bool,
}

fn combo(h: usize) -> Option<&'static mut Combo> {
    state::<Combo>(h)
}

fn owner_drawn(style: u32) -> bool {
    style & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE) != 0
}

/// The field's height with its frame (a drop-down combo box's height).
fn field_h(s: &Combo) -> i32 {
    s.sel_h + 6
}

fn button_w() -> i32 {
    crate::window::GetSystemMetrics(2) // SM_CXVSCROLL
}

/// The selection field's rectangle (COMBOBOXINFO's rcItem).
fn item_rect(h: usize, s: &Combo) -> [i32; 4] {
    let (w, _) = client_size(h);
    let right = if s.kind == CBS_SIMPLE { w - 3 } else { w - 2 - button_w() - 1 };
    [3, 3, right, 3 + s.sel_h]
}

fn button_rect(h: usize, s: &Combo) -> [i32; 4] {
    if s.kind == CBS_SIMPLE {
        return [0; 4];
    }
    let (w, _) = client_size(h);
    [w - 2 - button_w(), 2, w - 2, field_h(s) - 2]
}

fn window_rect(h: usize) -> [i32; 4] {
    let mut r = [0; 4];
    // SAFETY: a valid rectangle.
    unsafe { crate::window::GetWindowRect(h, &mut r) };
    r
}

fn lb(s: &Combo, msg: u32, wp: usize, lp: isize) -> isize {
    if s.list == 0 { CB_ERR } else { send(s.list, msg, wp, lp) }
}

/// A message to the list in the caller's kind (the ones with text).
fn lb_kind(s: &Combo, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if s.list == 0 { CB_ERR } else { crate::window::send(s.list, msg, wp, lp, ansi) }
}

/// The list's item `i`'s text.
fn item_text(s: &Combo, i: isize) -> Vec<u16> {
    if i < 0 {
        return Vec::new();
    }
    let n = lb(s, LB_GETTEXTLEN, i as usize, 0);
    if n <= 0 {
        return Vec::new();
    }
    let mut b = vec![0u16; n as usize + 1];
    let got = lb(s, LB_GETTEXT, i as usize, b.as_mut_ptr() as isize);
    b.truncate(got.clamp(0, n) as usize);
    b
}

fn edit_text(s: &Combo) -> Vec<u16> {
    if s.edit == 0 {
        return Vec::new();
    }
    let n = send(s.edit, WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
    let mut b = vec![0u16; n + 1];
    let got = send(s.edit, WM_GETTEXT, n + 1, b.as_mut_ptr() as isize).clamp(0, n as isize);
    b.truncate(got as usize);
    b
}

fn set_edit_text(s: &Combo, t: &[u16]) {
    let mut z = t.to_vec();
    z.push(0);
    send(s.edit, WM_SETTEXT, 0, z.as_ptr() as isize);
}

/// The first item `t` starts (or -1).
fn find_prefix(s: &Combo, t: &[u16]) -> isize {
    if t.is_empty() {
        return -1;
    }
    let mut z = t.to_vec();
    z.push(0);
    lb(s, LB_FINDSTRING, usize::MAX, z.as_ptr() as isize)
}

/// The height of a list of room `room` with `edge` pixels of frame (cut
/// to whole items; `items`: no more rows than the list has items).
fn fit(h: usize, s: &Combo, room: i32, edge: i32, items: bool) -> i32 {
    let st = style(h);
    if st & (CBS_NOINTEGRALHEIGHT | CBS_OWNERDRAWVARIABLE) != 0 {
        return room.max(edge);
    }
    let ih = lb(s, LB_GETITEMHEIGHT, 0, 0).max(1) as i32;
    let mut rows = ((room - edge) / ih).max(1);
    let n = lb(s, LB_GETCOUNT, 0, 0) as i32;
    if items && n > 0 {
        // (Measured: an empty list keeps its whole height.)
        rows = rows.min(n);
    }
    rows * ih + edge
}

/// Places the edit field and the list and sets a drop-down combo box's
/// height to its field.
fn layout(h: usize) {
    let Some(s) = combo(h) else { return };
    let Some(i) = info(h) else { return };
    let (w, ht) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
    use crate::window::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
    let fh = field_h(s);
    if s.kind != CBS_SIMPLE && !s.dropped && ht != fh {
        s.sizing = true;
        crate::window::set_pos(h, 0, 0, 0, w, fh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        let Some(s) = combo(h) else { return };
        s.sizing = false;
    }
    let Some(s) = combo(h) else { return };
    let r = item_rect(h, s);
    if s.edit != 0 {
        crate::window::set_pos(s.edit, 0, r[0], r[1], r[2] - r[0], s.sel_h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    if s.list != 0 {
        if s.kind == CBS_SIMPLE {
            let lh = fit(h, s, ht - fh, 4, false);
            crate::window::set_pos(s.list, 0, 0, fh, w, lh, SWP_NOZORDER | SWP_NOACTIVATE);
        } else if !s.dropped {
            // (Measured: the hidden list waits at (0, the field's height)
            // of the screen.)
            let lh = fit(h, s, s.list_h, 2, false);
            crate::window::set_pos(s.list, 0, 0, fh, w, lh, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

// ----------------------------------------------------------- painting ----

fn paint(h: usize, hdc: usize) {
    let Some(s) = combo(h) else { return };
    let style = style(h);
    let (w, ht) = client_size(h);
    if w <= 0 || ht <= 0 {
        return;
    }
    let Some(mut c) = Canvas::new(w, ht) else { return };
    let disabled = style & WS_DISABLED != 0;
    let fh = field_h(s).min(ht);
    let field = [0, 0, w, fh];
    c.fill([0, 0, w, ht], draw::rgb(crate::paint::GetSysColor(COLOR_BTNFACE)));
    let face = if disabled {
        draw::DISABLED_FACE
    } else if s.kind == CBS_DROPDOWNLIST {
        draw::FACE
    } else {
        draw::rgb(crate::paint::GetSysColor(COLOR_WINDOW))
    };
    c.fill(field, face);
    c.frame(field, if disabled { draw::DISABLED_BORDER } else { draw::BORDER });
    if s.focused && !disabled {
        c.fill([0, fh - 2, w, fh], draw::accent());
    }
    if s.kind != CBS_SIMPLE {
        let b = button_rect(h, s);
        if s.dropped || s.tracking {
            c.fill(b, draw::FACE_PRESSED);
        }
        draw::chevron(&mut c, b, 8, 1, if disabled { draw::DISABLED_TEXT } else { draw::ARROW });
    }
    let ir = item_rect(h, s);
    let owner = owner_drawn(style);
    if s.kind == CBS_DROPDOWNLIST && !owner {
        let cur = lb(s, LB_GETCURSEL, 0, 0);
        let t = item_text(s, cur);
        let chosen = s.focused && !s.dropped && !disabled;
        if chosen {
            c.fill(ir, draw::selection());
        }
        let color = if disabled {
            draw::DISABLED_TEXT
        } else if chosen {
            draw::SELECTION_TEXT
        } else {
            draw::TEXT
        };
        let font = draw::font_or_system(s.font);
        c.text(font, draw::cref(color), [ir[0] + 2, ir[1], ir[2] - 1, ir[3]], &t, draw::DT_SINGLELINE | draw::DT_VCENTER | draw::DT_NOPREFIX);
    }
    // SAFETY: the caller's DC.
    unsafe {
        let saved = draw::SaveDC(hdc);
        // The children draw themselves (the combo box does not clip them).
        if s.edit != 0 {
            draw::ExcludeClipRect(hdc, ir[0], ir[1], ir[2], ir[3]);
        }
        if s.kind == CBS_SIMPLE && s.list != 0 {
            if let Some(l) = info(s.list) {
                let o = info(h).map_or([0, 0], |i| [i.client[0], i.client[1]]);
                draw::ExcludeClipRect(hdc, l.window[0] - o[0], l.window[1] - o[1], l.window[2] - o[0], l.window[3] - o[1]);
            }
        }
        c.blit(hdc, 0, 0);
        draw::RestoreDC(hdc, saved);
    }
    if s.kind == CBS_DROPDOWNLIST && owner {
        draw_item(h, hdc);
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

/// WM_DRAWITEM for an owner-drawn field.
fn draw_item(h: usize, hdc: usize) {
    let Some(s) = combo(h) else { return };
    let cur = lb(s, LB_GETCURSEL, 0, 0);
    let mut state = ODS_COMBOBOXEDIT;
    if s.focused && !s.dropped {
        state |= ODS_SELECTED | ODS_FOCUS;
    }
    if style(h) & WS_DISABLED != 0 {
        state |= ODS_DISABLED;
    }
    let d = DrawItem {
        ctl_type: ODT_COMBOBOX,
        ctl_id: id(h),
        item_id: cur as u32,
        action: ODA_DRAWENTIRE,
        state,
        hwnd: h,
        hdc,
        rect: item_rect(h, s),
        data: lb(s, LB_GETITEMDATA, cur as usize, 0) as usize,
    };
    send(parent(h), WM_DRAWITEM, id(h) as usize, &d as *const DrawItem as isize);
}

/// Draws the combo box now (the field after a change; measured for
/// owner-drawn fields: WM_CTLCOLOREDIT, then WM_DRAWITEM).
fn paint_now(h: usize) {
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc == 0 {
        return;
    }
    if combo(h).is_some_and(|s| s.kind == CBS_DROPDOWNLIST) {
        ctlcolor(h, hdc, WM_CTLCOLOREDIT);
    }
    paint(h, hdc);
    crate::paint::ReleaseDC(h, hdc);
}

/// Shows the list's selection in the field (the edit field's text, all
/// selected while the combo box has the focus).
fn show_selection(h: usize) {
    let Some(s) = combo(h) else { return };
    if s.edit != 0 {
        let cur = lb(s, LB_GETCURSEL, 0, 0);
        let t = if style(h) & CBS_HASSTRINGS != 0 || !owner_drawn(style(h)) { item_text(s, cur) } else { Vec::new() };
        set_edit_text(s, &t);
        let Some(s) = combo(h) else { return };
        if s.focused {
            send(s.edit, EM_SETSEL, 0, -1);
        }
    } else {
        paint_now(h);
    }
}

// ------------------------------------------------------ the drop-down ----

/// Drops the list down (`mouse`: by a press, which keeps the capture until
/// its release).
fn drop_down(h: usize, mouse: bool) {
    let Some(s) = combo(h) else { return };
    if s.kind == CBS_SIMPLE || s.dropped {
        return;
    }
    notify(h, CBN_DROPDOWN);
    let Some(s) = combo(h) else { return };
    if !alive(h) || s.list == 0 {
        return;
    }
    if s.edit != 0 {
        let i = find_prefix(s, &edit_text(s));
        if i >= 0 {
            lb(s, LB_SETCURSEL, i as usize, 0);
        }
    }
    let cur = lb(s, LB_GETCURSEL, 0, 0);
    lb(s, LB_SETTOPINDEX, cur.max(0) as usize, 0);
    let r = window_rect(h);
    let lw = (r[2] - r[0]).max(s.drop_w);
    // A dropped list is no longer than its items.
    let lh = fit(h, s, s.list_h, 2, true);
    let (_, sh) = crate::window::screen();
    let y = if r[3] + lh > sh && r[1] - lh >= 0 { r[1] - lh } else { r[3] };
    s.dropped = true;
    use crate::window::{SWP_NOACTIVATE, SWP_SHOWWINDOW};
    crate::window::set_pos(s.list, HWND_TOPMOST, r[0], y, lw, lh, SWP_SHOWWINDOW | SWP_NOACTIVATE);
    let Some(s) = combo(h) else { return };
    if mouse {
        s.tracking = true;
        grab(h);
    } else {
        crate::input::set_capture(s.list);
    }
    paint_now(h);
}

/// Closes the list (`ok`: the choice stands): CBN_SELENDOK or
/// CBN_SELENDCANCEL, even when it is not dropped; then, if it was,
/// CBN_CLOSEUP.
fn close_up(h: usize, ok: bool) {
    let Some(s) = combo(h) else { return };
    if s.kind == CBS_SIMPLE {
        return;
    }
    notify(h, if ok { CBN_SELENDOK } else { CBN_SELENDCANCEL });
    let Some(s) = combo(h) else { return };
    if !alive(h) || !s.dropped {
        return;
    }
    s.dropped = false;
    s.tracking = false;
    let cap = crate::input::capture();
    if cap == s.list || cap == h {
        release();
    }
    let Some(s) = combo(h) else { return };
    use crate::window::{SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};
    crate::window::set_pos(s.list, 0, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    let Some(s) = combo(h) else { return };
    let r = window_rect(h);
    s.sizing = true;
    crate::window::set_pos(h, 0, 0, 0, r[2] - r[0], field_h(s), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    if let Some(s) = combo(h) {
        s.sizing = false;
    }
    notify(h, CBN_CLOSEUP);
    paint_now(h);
}

fn toggle(h: usize) {
    if combo(h).is_some_and(|s| s.dropped) {
        close_up(h, true);
    } else {
        drop_down(h, false);
    }
}

/// The list's LBN_SELCHANGE.
fn list_changed(h: usize) {
    let Some(s) = combo(h) else { return };
    let released = core::mem::take(&mut s.released);
    if s.dropped {
        if released {
            close_up(h, true);
            if !alive(h) {
                return;
            }
        }
        notify(h, CBN_SELCHANGE);
    } else {
        notify(h, CBN_SELENDOK);
        if !alive(h) {
            return;
        }
        notify(h, CBN_SELCHANGE);
    }
    if alive(h) {
        show_selection(h);
    }
}

/// The edit field's text changed: a showing list selects the first item
/// it starts.
fn edit_changed(h: usize) {
    let Some(s) = combo(h) else { return };
    if s.kind != CBS_SIMPLE && !s.dropped {
        return;
    }
    let i = find_prefix(s, &edit_text(s));
    lb(s, LB_SETCURSEL, i as usize, 0);
    lb(s, LB_SETTOPINDEX, i.max(0) as usize, 0);
}

fn got_focus(h: usize) {
    let Some(s) = combo(h) else { return };
    if s.focused {
        return;
    }
    s.focused = true;
    if s.edit != 0 {
        send(s.edit, EM_SETSEL, 0, -1);
    }
    paint_now(h);
    notify(h, CBN_SETFOCUS);
}

fn lost_focus(h: usize) {
    let Some(s) = combo(h) else { return };
    if !s.focused {
        return;
    }
    close_up(h, false);
    let Some(s) = combo(h) else { return };
    s.focused = false;
    paint_now(h);
    notify(h, CBN_KILLFOCUS);
}

// --------------------------------------------- for the list and edit ----

/// Whether combo box `c`'s list is dropped down.
pub fn dropped(c: usize) -> bool {
    combo(c).is_some_and(|s| s.dropped)
}

/// A press outside combo box `c`'s dropped list closes it.
pub fn list_outside(c: usize) {
    close_up(c, false);
}

/// A press in combo box `c`'s list gives the combo box the focus.
pub fn take_focus(c: usize) {
    let Some(s) = combo(c) else { return };
    let f = focus();
    if f != c && (s.edit == 0 || f != s.edit) {
        set_focus(c);
    }
}

/// The release ending a press in combo box `c`'s list (the LBN_SELCHANGE
/// that follows chooses).
pub fn list_released(c: usize) {
    if let Some(s) = combo(c) {
        s.released = true;
    }
}

/// A key in combo box `c`'s edit field that the combo box takes (measured:
/// Up and Down after CB_GETEXTENDEDUI and CB_GETDROPPEDSTATE, F4, Alt+Up
/// and Alt+Down).
pub fn edit_key(c: usize, msg: u32, wp: usize, lp: isize) -> bool {
    if combo(c).is_none() {
        return false;
    }
    let vk = wp as u32;
    if msg == WM_SYSKEYDOWN {
        if vk == VK_UP || vk == VK_DOWN {
            send(c, WM_SYSKEYDOWN, wp, lp);
            return true;
        }
        return false;
    }
    match vk {
        VK_UP | VK_DOWN => {
            send(c, CB_GETEXTENDEDUI, 0, 0);
            send(c, CB_GETDROPPEDSTATE, 0, 0);
            send(c, WM_KEYDOWN, wp, lp);
            true
        }
        VK_F4 => {
            send(c, WM_KEYDOWN, wp, lp);
            true
        }
        _ => false,
    }
}

// ----------------------------------------------------------- the proc ----

/// # Safety
/// `lp` is the CREATESTRUCT of WM_NCCREATE.
unsafe fn create(h: usize) -> bool {
    let st = style(h);
    let Some(s) = combo(h) else { return false };
    let (w, ht) = client_size(h);
    let ex_list = if s.kind == CBS_SIMPLE { WS_EX_CLIENTEDGE } else { WS_EX_TOOLWINDOW };
    let base_sel = draw::metrics(0).height + 2;
    s.sel_h = base_sel;
    if owner_drawn(st) {
        #[repr(C)]
        struct Measure {
            ctl_type: u32,
            ctl_id: u32,
            item_id: u32,
            width: u32,
            height: u32,
            data: usize,
        }
        let mut m = Measure { ctl_type: ODT_COMBOBOX, ctl_id: id(h), item_id: u32::MAX, width: 0, height: base_sel as u32, data: 0 };
        send(parent(h), WM_MEASUREITEM, id(h) as usize, &mut m as *mut Measure as isize);
        let Some(s) = combo(h) else { return false };
        s.sel_h = (m.height as i32).max(1);
    }
    let Some(s) = combo(h) else { return false };
    let fh = field_h(s);
    s.list_h = (ht - fh).max(0);
    let mut lst = WS_CHILD | WS_CLIPSIBLINGS | LBS_COMBOBOX | LBS_NOTIFY;
    if st & CBS_SORT != 0 {
        lst |= LBS_SORT;
    }
    if st & CBS_HASSTRINGS != 0 {
        lst |= LBS_HASSTRINGS;
    }
    if st & CBS_OWNERDRAWFIXED != 0 {
        lst |= LBS_OWNERDRAWFIXED;
    }
    if st & CBS_OWNERDRAWVARIABLE != 0 {
        lst |= LBS_OWNERDRAWVARIABLE;
    }
    if st & CBS_NOINTEGRALHEIGHT != 0 {
        lst |= LBS_NOINTEGRALHEIGHT;
    }
    if st & CBS_DISABLENOSCROLL != 0 {
        lst |= LBS_DISABLENOSCROLL;
    }
    let vscroll = s.vscroll;
    if vscroll {
        lst |= WS_VSCROLL;
    }
    let (lparent, ly) = if s.kind == CBS_SIMPLE {
        lst |= WS_VISIBLE;
        (h, fh)
    } else {
        lst |= WS_BORDER;
        (crate::window::GetDesktopWindow(), fh)
    };
    let class: Vec<u16> = "ComboLBox\0".encode_utf16().collect();
    let empty = [0u16];
    // SAFETY: terminated strings; the list reads its combo box from the
    // creation parameter.
    let list = unsafe {
        crate::window::CreateWindowExW(ex_list, class.as_ptr(), empty.as_ptr(), lst, 0, ly, w, (ht - fh).max(0), lparent, LIST_ID, 0, h)
    };
    let Some(s) = combo(h) else { return false };
    if list == 0 {
        return false;
    }
    s.list = list;
    if s.kind != CBS_DROPDOWNLIST {
        let mut est = WS_CHILD | WS_VISIBLE | ES_NOHIDESEL | super::edit::ES_COMBO;
        if st & CBS_AUTOHSCROLL != 0 {
            est |= ES_AUTOHSCROLL;
        }
        if st & CBS_OEMCONVERT != 0 {
            est |= ES_OEMCONVERT;
        }
        if st & CBS_UPPERCASE != 0 {
            est |= ES_UPPERCASE;
        }
        if st & CBS_LOWERCASE != 0 {
            est |= ES_LOWERCASE;
        }
        let r = item_rect(h, s);
        let class: Vec<u16> = "Edit\0".encode_utf16().collect();
        // SAFETY: terminated strings.
        let edit = unsafe { crate::window::CreateWindowExW(0, class.as_ptr(), empty.as_ptr(), est, r[0], r[1], r[2] - r[0], s.sel_h, h, EDIT_ID, 0, 0) };
        let Some(s) = combo(h) else { return false };
        if edit == 0 {
            return false;
        }
        s.edit = edit;
    }
    layout(h);
    true
}

/// GetWindowText of a drop-down list combo box: the selection's text.
fn selection_text(s: &Combo) -> Vec<u16> {
    let cur = lb(s, LB_GETCURSEL, 0, 0);
    item_text(s, cur)
}

/// The combo box's procedure.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        let st = style(h);
        let mut ns = st & !(WS_VSCROLL | WS_HSCROLL);
        if !owner_drawn(st) {
            ns |= CBS_HASSTRINGS;
        }
        if ns != st {
            set_style(h, ns);
        }
        let kind = match st & 3 {
            CBS_DROPDOWN => CBS_DROPDOWN,
            CBS_DROPDOWNLIST => CBS_DROPDOWNLIST,
            _ => CBS_SIMPLE,
        };
        let c = Combo {
            kind,
            edit: 0,
            list: 0,
            font: 0,
            sel_h: 0,
            list_h: 0,
            drop_w: 0,
            dropped: false,
            focused: false,
            extended: false,
            tracking: false,
            released: false,
            sizing: false,
            vscroll: st & WS_VSCROLL != 0,
        };
        if !attach(h, c) {
            return 0;
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(s) = combo(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    let style = style(h);
    match msg {
        // SAFETY: during WM_CREATE.
        WM_CREATE => {
            if unsafe { create(h) } {
                0
            } else {
                -1
            }
        }
        WM_DESTROY => {
            if s.kind != CBS_SIMPLE && s.list != 0 {
                let l = s.list;
                s.list = 0;
                crate::window::DestroyWindow(l);
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_NCDESTROY => {
            detach::<Combo>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_SIZE => {
            if !s.sizing {
                if s.kind != CBS_SIMPLE && !s.dropped {
                    // A new height is the room for the list.
                    let ht = info(h).map_or(0, |i| i.window[3] - i.window[1]);
                    if ht > field_h(s) {
                        s.list_h = ht - field_h(s);
                    }
                }
                layout(h);
                invalidate(h, true);
            }
            0
        }
        WM_GETDLGCODE => {
            let mut r = DLGC_WANTARROWS | DLGC_WANTCHARS;
            if lp != 0 && s.dropped {
                // SAFETY: the dialog manager's MSG.
                let (m, k) = unsafe { (((lp as usize + 8) as *const u32).read_unaligned(), ((lp as usize + 16) as *const usize).read_unaligned()) };
                if m == WM_KEYDOWN && (k as u32 == VK_RETURN || k as u32 == VK_ESCAPE) {
                    r |= DLGC_WANTMESSAGE;
                }
            }
            r
        }
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            if msg == WM_PRINTCLIENT {
                paint(h, wp);
            } else {
                let mut ps = [0u8; 72];
                // SAFETY: a PAINTSTRUCT's room.
                let hdc = unsafe { crate::paint::BeginPaint(h, ps.as_mut_ptr() as *mut _) };
                if hdc != 0 {
                    paint(h, hdc);
                }
                // SAFETY: the structure BeginPaint filled.
                unsafe { crate::paint::EndPaint(h, ps.as_ptr() as *const _) };
            }
            0
        }
        WM_SETFONT => {
            s.font = wp;
            let (e, l) = (s.edit, s.list);
            if e != 0 {
                send(e, WM_SETFONT, wp, 0);
            }
            if l != 0 {
                send(l, WM_SETFONT, wp, 0);
            }
            let Some(s) = combo(h) else { return 0 };
            if !owner_drawn(style) {
                s.sel_h = draw::metrics(wp).height + 2;
            }
            layout(h);
            paint_now(h);
            0
        }
        WM_GETFONT => s.font as isize,
        WM_SETFOCUS => {
            if s.edit != 0 {
                set_focus(s.edit);
            } else {
                got_focus(h);
            }
            0
        }
        WM_KILLFOCUS => {
            if s.edit == 0 || wp != s.edit {
                lost_focus(h);
            }
            0
        }
        CB_EDIT_KILLFOCUS => {
            lost_focus(h);
            0
        }
        WM_ENABLE => {
            if s.edit != 0 {
                crate::window::EnableWindow(s.edit, (wp != 0) as i32);
            }
            paint_now(h);
            0
        }
        WM_SETTEXT => {
            if s.edit == 0 {
                return CB_ERR;
            }
            crate::window::send(s.edit, WM_SETTEXT, wp, lp, ansi);
            1
        }
        WM_GETTEXTLENGTH => {
            if s.edit != 0 {
                return crate::window::send(s.edit, WM_GETTEXTLENGTH, 0, 0, ansi);
            }
            text_len(&selection_text(s), ansi)
        }
        WM_GETTEXT => {
            if s.edit != 0 {
                return crate::window::send(s.edit, WM_GETTEXT, wp, lp, ansi);
            }
            if wp == 0 || lp == 0 {
                return 0;
            }
            let t = selection_text(s);
            // SAFETY: the caller's buffer of `wp` units.
            unsafe { super::edit::copy_text(lp, wp, &t, ansi) }
        }
        WM_COMMAND => {
            let from = lp as usize;
            let code = (wp >> 16) as u32 & 0xFFFF;
            if from != 0 && from == s.list {
                match code {
                    LBN_SELCHANGE => list_changed(h),
                    LBN_DBLCLK => notify(h, CBN_DBLCLK),
                    LBN_ERRSPACE => notify(h, CBN_ERRSPACE),
                    _ => {}
                }
            } else if from != 0 && from == s.edit {
                match code {
                    EN_SETFOCUS => got_focus(h),
                    EN_UPDATE => notify(h, CBN_EDITUPDATE),
                    EN_CHANGE => {
                        notify(h, CBN_EDITCHANGE);
                        if alive(h) {
                            edit_changed(h);
                        }
                    }
                    EN_ERRSPACE => notify(h, CBN_ERRSPACE),
                    _ => {}
                }
            }
            0
        }
        WM_DRAWITEM | WM_MEASUREITEM | WM_DELETEITEM | WM_COMPAREITEM => {
            // The list's: passed on as the combo box's own.
            if lp != 0 {
                let p = lp as *mut u32;
                // SAFETY: the list's structure (each begins with the type
                // and the identifier; WM_DELETEITEM's window is at 16,
                // WM_COMPAREITEM's at 8).
                unsafe {
                    p.write(ODT_COMBOBOX);
                    p.add(1).write(id(h));
                    if msg == WM_DELETEITEM {
                        ((lp as usize + 16) as *mut usize).write_unaligned(h);
                    } else if msg == WM_COMPAREITEM {
                        ((lp as usize + 8) as *mut usize).write_unaligned(h);
                    }
                }
            }
            send(parent(h), msg, id(h) as usize, lp)
        }
        WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let p = parent(h);
            let r = if p != 0 { send(p, msg, wp, lp) } else { 0 };
            if r != 0 { r } else { def_ctlcolor(msg, wp) }
        }
        WM_LBTRACKPOINT => 0,
        WM_KEYDOWN => {
            let vk = wp as u32;
            match vk {
                VK_F4 => {
                    if s.kind != CBS_SIMPLE {
                        toggle(h);
                    }
                }
                VK_ESCAPE => {
                    if s.dropped {
                        close_up(h, false);
                    }
                }
                VK_RETURN => {
                    if s.dropped {
                        close_up(h, true);
                    }
                }
                VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END | VK_LEFT | VK_RIGHT => {
                    if s.edit != 0 && !matches!(vk, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT) {
                        return 0;
                    }
                    if s.extended && s.kind != CBS_SIMPLE && !s.dropped && vk == VK_DOWN {
                        drop_down(h, false);
                        return 0;
                    }
                    if s.edit != 0 && lb(s, LB_GETCURSEL, 0, 0) < 0 {
                        // (Measured: with nothing selected the keys start at
                        // the item the edit field's text starts.)
                        let i = find_prefix(s, &edit_text(s));
                        if i >= 0 {
                            super::listbox::set_caret_only(s.list, i as usize);
                        }
                    }
                    if let Some(s) = combo(h) {
                        lb(s, WM_KEYDOWN, wp, lp);
                    }
                }
                // SAFETY: forwarded.
                _ => return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
            }
            0
        }
        WM_SYSKEYDOWN => {
            let vk = wp as u32;
            if (vk == VK_UP || vk == VK_DOWN) && s.kind != CBS_SIMPLE {
                toggle(h);
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_CHAR => {
            if s.edit != 0 {
                crate::window::send(s.edit, WM_CHAR, wp, lp, ansi);
            } else if s.list != 0 {
                crate::window::send(s.list, WM_CHAR, wp, lp, ansi);
            }
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            take_focus(h);
            let Some(s) = combo(h) else { return 0 };
            if !alive(h) || s.kind == CBS_SIMPLE {
                return 0;
            }
            let (x, y) = (lo(lp), hi(lp));
            let b = button_rect(h, s);
            let on_button = x >= b[0] && x < b[2] && y >= b[1] && y < b[3];
            if s.kind == CBS_DROPDOWNLIST || on_button {
                if s.dropped {
                    close_up(h, false);
                } else {
                    drop_down(h, true);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if s.tracking && s.dropped {
                if let Some(i) = list_item_at(h, s, lp) {
                    super::listbox::hover(s.list, i);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            if !s.tracking {
                return 0;
            }
            s.tracking = false;
            release();
            let Some(s) = combo(h) else { return 0 };
            if !s.dropped {
                return 0;
            }
            if let Some(i) = list_item_at(h, s, lp) {
                // Released over the list: that item.
                lb(s, LB_SETCURSEL, i, 0);
                close_up(h, true);
                if alive(h) {
                    notify(h, CBN_SELCHANGE);
                }
                if alive(h) {
                    show_selection(h);
                }
                return 0;
            }
            crate::input::set_capture(s.list);
            paint_now(h);
            0
        }
        WM_CAPTURECHANGED => {
            if s.tracking {
                s.tracking = false;
                paint_now(h);
            }
            0
        }
        CB_GETEDITSEL => {
            if s.edit == 0 {
                return CB_ERR;
            }
            send(s.edit, EM_GETSEL, wp, lp)
        }
        CB_SETEDITSEL => {
            if s.edit == 0 {
                return CB_ERR;
            }
            send(s.edit, EM_SETSEL, lo(lp) as isize as usize, hi(lp) as isize);
            1
        }
        // Its edit field's (measured: the field's answer).
        WM_CUT | WM_COPY | WM_PASTE | WM_CLEAR => {
            if s.edit == 0 {
                return 0;
            }
            send(s.edit, msg, wp, lp)
        }
        CB_LIMITTEXT => {
            if s.edit == 0 {
                return CB_ERR;
            }
            send(s.edit, EM_LIMITTEXT, wp, 0);
            1
        }
        CB_ADDSTRING => lb_kind(s, LB_ADDSTRING, wp, lp, ansi),
        CB_INSERTSTRING => lb_kind(s, LB_INSERTSTRING, wp, lp, ansi),
        CB_DELETESTRING => {
            let cur = lb(s, LB_GETCURSEL, 0, 0);
            let r = lb(s, LB_DELETESTRING, wp, 0);
            if r >= 0 && cur == wp as isize && s.kind == CBS_DROPDOWNLIST {
                paint_now(h);
            }
            r
        }
        CB_DIR => lb_kind(s, LB_DIR, wp, lp, ansi),
        CB_GETCOUNT => lb(s, LB_GETCOUNT, 0, 0),
        CB_GETCURSEL => lb(s, LB_GETCURSEL, 0, 0),
        CB_GETLBTEXT => lb_kind(s, LB_GETTEXT, wp, lp, ansi),
        CB_GETLBTEXTLEN => lb_kind(s, LB_GETTEXTLEN, wp, lp, ansi),
        CB_RESETCONTENT => {
            lb(s, LB_RESETCONTENT, 0, 0);
            let Some(s) = combo(h) else { return 1 };
            if s.edit != 0 {
                set_edit_text(s, &[]);
            } else {
                paint_now(h);
            }
            // (Measured: TRUE.)
            1
        }
        CB_FINDSTRING => lb_kind(s, LB_FINDSTRING, wp, lp, ansi),
        CB_FINDSTRINGEXACT => lb_kind(s, LB_FINDSTRINGEXACT, wp, lp, ansi),
        CB_SELECTSTRING => {
            let r = lb_kind(s, LB_SELECTSTRING, wp, lp, ansi);
            if r >= 0 {
                show_selection(h);
            }
            r
        }
        CB_SETCURSEL => {
            let i = wp as isize;
            if i < -1 || i >= lb(s, LB_GETCOUNT, 0, 0) {
                return CB_ERR;
            }
            let r = lb(s, LB_SETCURSEL, wp, 0);
            if i >= 0 {
                lb(s, LB_SETTOPINDEX, wp, 0);
            }
            show_selection(h);
            r
        }
        CB_SHOWDROPDOWN => {
            if wp != 0 {
                drop_down(h, false);
            } else if s.dropped {
                close_up(h, false);
            }
            1
        }
        CB_GETITEMDATA => lb(s, LB_GETITEMDATA, wp, 0),
        CB_SETITEMDATA => lb(s, LB_SETITEMDATA, wp, lp),
        CB_GETDROPPEDCONTROLRECT => {
            if lp != 0 {
                let r = window_rect(h);
                let d = [r[0], r[1], r[2], r[1] + field_h(s) + s.list_h];
                // SAFETY: the caller's RECT.
                unsafe { (lp as *mut [i32; 4]).write_unaligned(d) };
            }
            1
        }
        CB_SETITEMHEIGHT => {
            if wp as isize == -1 {
                if lp <= 0 || lp > 255 {
                    return CB_ERR;
                }
                s.sel_h = lp as i32;
                layout(h);
                invalidate(h, true);
                return 0;
            }
            let r = lb(s, LB_SETITEMHEIGHT, wp, lp);
            layout(h);
            r
        }
        CB_GETITEMHEIGHT => {
            if wp as isize == -1 {
                return s.sel_h as isize;
            }
            lb(s, LB_GETITEMHEIGHT, wp, 0)
        }
        CB_SETEXTENDEDUI => {
            s.extended = wp != 0;
            0
        }
        CB_GETEXTENDEDUI => isize::from(s.extended),
        CB_GETDROPPEDSTATE => isize::from(s.kind == CBS_SIMPLE || s.dropped),
        CB_SETLOCALE => lb(s, LB_SETLOCALE, wp, 0),
        CB_GETLOCALE => lb(s, LB_GETLOCALE, 0, 0),
        CB_GETTOPINDEX => lb(s, LB_GETTOPINDEX, 0, 0),
        CB_SETTOPINDEX => lb(s, LB_SETTOPINDEX, wp, 0),
        CB_GETHORIZONTALEXTENT => lb(s, LB_GETHORIZONTALEXTENT, 0, 0),
        CB_SETHORIZONTALEXTENT => {
            lb(s, LB_SETHORIZONTALEXTENT, wp, 0);
            0
        }
        CB_GETDROPPEDWIDTH => {
            let w = info(h).map_or(0, |i| i.window[2] - i.window[0]);
            s.drop_w.max(w) as isize
        }
        CB_SETDROPPEDWIDTH => {
            s.drop_w = wp as i32;
            let w = info(h).map_or(0, |i| i.window[2] - i.window[0]);
            s.drop_w.max(w) as isize
        }
        CB_INITSTORAGE => lb(s, LB_INITSTORAGE, wp, lp),
        CB_GETCOMBOBOXINFO => {
            // SAFETY: the caller's COMBOBOXINFO.
            isize::from(unsafe { fill_info(h, lp as *mut u8) })
        }
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}

/// The list item under a point of the combo box's client area (None: not
/// over the list's items).
fn list_item_at(h: usize, s: &Combo, lp: isize) -> Option<usize> {
    let mut p = [lo(lp), hi(lp)];
    // SAFETY: valid points.
    unsafe {
        crate::window::ClientToScreen(h, &mut p);
        crate::window::ScreenToClient(s.list, &mut p);
    }
    let (cw, ch) = client_size(s.list);
    if p[0] < 0 || p[1] < 0 || p[0] >= cw || p[1] >= ch {
        return None;
    }
    let r = lb(s, LB_ITEMFROMPOINT, 0, makelong(p[0], p[1]));
    (r >= 0 && (r >> 16) & 0xFFFF == 0).then_some((r & 0xFFFF) as usize)
}

/// COMBOBOXINFO (cbSize 64).
///
/// # Safety
/// `p` is null or points at a COMBOBOXINFO.
unsafe fn fill_info(h: usize, p: *mut u8) -> bool {
    let Some(s) = combo(h) else { return false };
    // SAFETY: as for the caller.
    unsafe {
        if p.is_null() || (p as *const u32).read_unaligned() != 64 {
            crate::sys::set_error(87);
            return false;
        }
        let ir = item_rect(h, s);
        let br = button_rect(h, s);
        let state = if s.kind == CBS_SIMPLE {
            STATE_SYSTEM_INVISIBLE
        } else if s.tracking {
            STATE_SYSTEM_PRESSED
        } else {
            0
        };
        (p.add(4) as *mut [i32; 4]).write_unaligned(ir);
        (p.add(20) as *mut [i32; 4]).write_unaligned(br);
        (p.add(36) as *mut u32).write_unaligned(state);
        (p.add(40) as *mut usize).write_unaligned(h);
        (p.add(48) as *mut usize).write_unaligned(s.edit);
        (p.add(56) as *mut usize).write_unaligned(s.list);
    }
    true
}

/// # Safety
/// `info` points at a COMBOBOXINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComboBoxInfo(h: usize, info: *mut u8) -> i32 {
    let mut name = [0u16; 16];
    // SAFETY: a buffer of 16 units.
    let n = unsafe { crate::class::GetClassNameW(h, name.as_mut_ptr(), 16) };
    let combo_class: Vec<u16> = "ComboBox".encode_utf16().collect();
    if n <= 0 || !eq_nocase(&name[..n as usize], &combo_class) {
        crate::sys::set_error(1400); // ERROR_INVALID_WINDOW_HANDLE
        return 0;
    }
    // SAFETY: as for the caller.
    i32::from(unsafe { fill_info(h, info) })
}
