//! Dialog boxes: the dialog class (#32770) and DefDlgProc; dialog
//! templates (DLGTEMPLATE and DLGTEMPLATEEX, from RT_DIALOG resources or
//! from memory); modeless and modal dialogs (CreateDialog*, DialogBox*,
//! EndDialog); the dialog manager's keyboard interface (IsDialogMessage);
//! the helpers for a dialog's items (GetDlgItemText, SetDlgItemInt,
//! CheckRadioButton, MapDialogRect, GetNextDlgTabItem...); and the UI
//! state messages DefWindowProc answers (WM_CHANGEUISTATE,
//! WM_UPDATEUISTATE, WM_QUERYUISTATE).
//!
//! What was measured on Windows 11 (probe programs, then
//! win/tests/c/dlgcreate.c, dlgkeys.c and dlgmodal.c):
//!
//! * The class: CS_SAVEBITS | CS_DBLCLKS, 30 window bytes (DWLP_MSGRESULT
//!   at 0, DWLP_DLGPROC at 8, DWLP_USER at 16), the arrow cursor, no icon
//!   or background; its procedures are DefDlgProcW and DefDlgProcA.
//! * DefDlgProc sets DWLP_MSGRESULT to 0, calls the dialog procedure and,
//!   if it returned TRUE, answers DWLP_MSGRESULT (the procedure's own
//!   answer for WM_CTLCOLOR*, WM_COMPAREITEM, WM_VKEYTOITEM,
//!   WM_CHARTOITEM, WM_QUERYDRAGICON and WM_INITDIALOG); else it does the
//!   default. A #32770 window that CreateWindow made is a dialog without
//!   a font, base units or default id.
//! * Creation: the dialog window, hidden; its dialog procedure (set after
//!   CreateWindowEx: it sees neither WM_NCCREATE nor WM_CREATE);
//!   WM_SETFONT (font, FALSE) to it with DS_SETFONT; each item in
//!   template order: created, WM_SETFONT (font, FALSE), WM_GETDLGCODE (a
//!   default push button's id becomes the default id, the last one
//!   winning; IDOK otherwise); WM_INITDIALOG, whose wParam is the first
//!   visible, enabled WS_TABSTOP control, else the first control, else
//!   the dialog (NULL for DS_CONTROL); if it returns TRUE, that control
//!   gets the focus as the dialog manager gives it (below); then
//!   WM_CHANGEUISTATE (UIS_INITIALIZE), which comes back as
//!   WM_UPDATEUISTATE (UIS_SET, HIDEFOCUS | HIDEACCEL) to the dialog and
//!   every control; then, with WS_VISIBLE, ShowWindow and UpdateWindow. A
//!   control that cannot be made fails the dialog (NULL, last error 0)
//!   unless DS_NOFAILCREATE. A missing template resource: NULL (DialogBox
//!   -1) with FindResource's error.
//! * Styles: DS_3DLOOK always; a top-level dialog gets WS_CLIPSIBLINGS
//!   and WS_EX_CONTROLPARENT; DS_CONTROL gets WS_EX_CONTROLPARENT and
//!   loses WS_CAPTION and WS_SYSMENU; DS_MODALFRAME gives
//!   WS_EX_DLGMODALFRAME; one neither WS_POPUP nor WS_CHILD gets
//!   WS_CAPTION, its size worked out without it. A child dialog's id is 0.
//!   Every control gets WS_EX_NOPARENTNOTIFY, and its WS_BORDER becomes
//!   WS_EX_CLIENTEDGE. An ANSI dialog's controls are ANSI windows.
//! * Geometry: x and cx in quarters of the base width, y and cy in eighths
//!   of the base height (MulDiv each); x, y place the window, cx, cy size
//!   the client area. A pop-up is placed from the given parent's client
//!   origin (DS_ABSALIGN: the screen's); DS_CENTER centres it on the work
//!   area. MapDialogRect converts so.
//! * Fonts: points to -MulDiv(pt, 96, 72), weight 400 whatever the
//!   template says, italic from DLGTEMPLATEEX; 0x7FFF points is the
//!   message font (Segoe UI, -11, DEFAULT_CHARSET), and the template has
//!   no weight, italic or face after it; a face that does not
//!   exist, is empty, or lacks a DLGTEMPLATEEX's character set gives the
//!   system font (WM_GETFONT the stock SYSTEM_FONT, units 8 by 16). The
//!   base units are the average width of the 52 letters ((width / 26 +
//!   1) / 2) and the font's height (Op Sans 8 points: 6 by 13). Without
//!   DS_SETFONT: no WM_SETFONT, WM_GETFONT 0, units 8 by 16 (as
//!   GetDialogBaseUnits).
//! * Creation data: lpCreateParams points at the size word, which counts
//!   the bytes after it in both kinds of template; an ordinal title is
//!   passed as a pointer to its 0xFFFF in the template.
//! * Focus as the dialog manager gives it: WM_GETDLGCODE; EM_SETSEL (0,
//!   0x7FFFFFFF) for DLGC_HASSETSEL; SetFocus; then the default push
//!   button follows (see `check_default`: BM_SETSTYLE with redraw).
//!   DM_SETDEFID moves the look the same way, from the old id's button to
//!   the new id's, before it changes the id.
//!   Deactivation saves the focus (and takes the default look off the
//!   buttons), activation gives it back; WM_SETFOCUS to the dialog gives
//!   the focus to the saved control, else the first tab stop.
//! * IsDialogMessage (1 for any message to the dialog or a descendant,
//!   which is dispatched unless the dialog manager takes it): asks the
//!   window WM_GETDLGCODE with the key and the MSG. Tab (Ctrl+Tab too;
//!   Shift goes back) moves among WS_TABSTOP controls, into the controls
//!   of WS_EX_CONTROLPARENT children, the first time clearing
//!   UISF_HIDEFOCUS; arrows move in the group (WS_GROUP to WS_GROUP,
//!   wrapping; a nested dialog's controls are in the groups, and its first
//!   WS_GROUP control starts one) and click an unchecked radio button
//!   (BM_CLICK); Return sends WM_COMMAND for the focused push button if it
//!   has the default look (one SetFocus gave the focus does not), else for
//!   DM_GETDEFID's id (IDOK if none; lParam the control or NULL); Escape
//!   WM_COMMAND
//!   IDCANCEL. A character the control does not want (or any WM_SYSCHAR)
//!   looks for a mnemonic: the rest of the focus's group, then on from
//!   the group's end round to the focus; disabled controls and those that
//!   want characters are passed over, hidden ones are not (nested dialogs'
//!   controls are searched too); a static or group box gives the focus to
//!   the next tab stop after it; a push button is
//!   pressed and let go (BM_SETSTATE) and sends WM_COMMAND, without the
//!   focus; another button gets the focus and BM_CLICK. A WM_SYSCHAR with
//!   no mnemonic becomes WM_SYSCOMMAND (SC_KEYMENU, character).
//! * The default look: the focus going to a push button without it takes
//!   it from every other (a scan of the whole dialog, nested dialogs
//!   included, from the new focus on); the focus leaving a push button
//!   (or going to one that has it) clears every one, then DM_GETDEFID's
//!   button gets it back.
//! * UI state: a window without its own takes its parent's; a child's
//!   WM_CHANGEUISTATE goes to the parent only if it would change the
//!   child's state.
//! * WM_NEXTDLGCTL: (0, 0) next tab stop, (1, 0) previous, (hwnd, 1) that
//!   control. DM_GETDEFID: MAKELONG(id, DC_HASDEFID). WM_CLOSE posts
//!   WM_COMMAND IDCANCEL (lParam the Cancel button, or NULL) unless that
//!   button is disabled. WM_ERASEBKGND fills with WM_CTLCOLORDLG's brush.
//! * DialogBox: the owner (the given parent's top-level window) is
//!   disabled first; the dialog shows when the queue is first empty,
//!   then WM_ENTERIDLE (MSGF_DIALOGBOX, dialog) goes to the owner each
//!   time it is empty (not with DS_NOIDLEMSG). EndDialog stores the result
//!   (a second call wins), enables the owner, gives the focus to the
//!   dialog if it was inside it, hides it (the owner is activated) and
//!   returns TRUE; the loop ends and destroys the dialog. EndDialog in
//!   WM_INITDIALOG: never shown. WM_QUIT ends the loop (the owner stays
//!   disabled; 0 is returned) and is posted again. The dialog destroyed
//!   without EndDialog ends it too (0, ERROR_INVALID_WINDOW_HANDLE, the
//!   owner still disabled). A parent that is not a window: 0; a template
//!   that fails: -1. EndDialog of a window
//!   that is not a dialog fails with ERROR_WINDOW_NOT_DIALOG.
//! * The items' helpers: a missing id fails with
//!   ERROR_CONTROL_ID_NOT_FOUND. GetDlgItemInt skips leading spaces only,
//!   takes '-' only when signed, fails past the type's range (0), and for
//!   anything after the digits gives them with FALSE (-2147483648 too).
//!   CheckRadioButton sends BM_SETCHECK to each id from the first to the
//!   last.
//! * A radio button's BM_SETCHECK sets or clears its WS_TABSTOP (button.rs),
//!   so Tab reaches the checked one; an automatic one clicked leaves its
//!   hidden and disabled neighbours alone. Image and frame statics keep no
//!   font (static_ctl.rs). GetClassInfoA gives DefDlgProcA (class.rs).

use crate::controls::{self, DLGC_BUTTON, DLGC_DEFPUSHBUTTON, DLGC_HASSETSEL, DLGC_RADIOBUTTON, DLGC_STATIC, DLGC_UNDEFPUSHBUTTON};
use crate::controls::{DLGC_WANTALLKEYS, DLGC_WANTARROWS, DLGC_WANTCHARS, DLGC_WANTTAB, WM_COMMAND, WM_GETDLGCODE, WM_SETFONT};
use crate::message::Msg;
use crate::procs::WndProc;
use crate::sys::*;
use crate::window;
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::user as abi;

pub const WM_NEXTDLGCTL: u32 = 0x0028;
pub const WM_INITDIALOG: u32 = 0x0110;
pub const WM_ENTERIDLE: u32 = 0x0121;
pub const WM_CHANGEUISTATE: u32 = 0x0127;
pub const WM_UPDATEUISTATE: u32 = 0x0128;
pub const WM_QUERYUISTATE: u32 = 0x0129;
pub const DM_GETDEFID: u32 = 0x0400;
pub const DM_SETDEFID: u32 = 0x0401;
pub const DM_REPOSITION: u32 = 0x0402;
pub const DC_HASDEFID: usize = 0x534B;

const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SHOWWINDOW: u32 = 0x0018;
const WM_GETFONT: u32 = 0x0031;
const WM_QUERYDRAGICON: u32 = 0x0037;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_NCDESTROY: u32 = 0x0082;
const WM_QUIT: u32 = 0x0012;
const SC_KEYMENU: usize = 0xF100;

const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BM_SETSTATE: u32 = 0x00F3;
const BM_SETSTYLE: u32 = 0x00F4;
const BM_CLICK: u32 = 0x00F5;
const EM_SETSEL: u32 = 0x00B1;
const BS_PUSHBUTTON: usize = 0;
const BS_DEFPUSHBUTTON: usize = 1;
const BN_CLICKED: u32 = 0;
const SS_NOPREFIX: u32 = 0x80;

pub const IDOK: u32 = 1;
pub const IDCANCEL: u32 = 2;

pub const DWLP_MSGRESULT: i32 = 0;
pub const DWLP_DLGPROC: i32 = 8;
pub const DWLP_USER: i32 = 16;
const DLGWINDOWEXTRA: i32 = 30;

pub const DS_ABSALIGN: u32 = 0x01;
pub const DS_SYSMODAL: u32 = 0x02;
pub const DS_3DLOOK: u32 = 0x04;
const DS_NOFAILCREATE: u32 = 0x10;
pub const DS_SETFONT: u32 = 0x40;
pub const DS_MODALFRAME: u32 = 0x80;
pub const DS_NOIDLEMSG: u32 = 0x100;
pub const DS_SETFOREGROUND: u32 = 0x200;
const DS_CONTROL: u32 = 0x400;
const DS_CENTER: u32 = 0x800;
const DS_CENTERMOUSE: u32 = 0x1000;
const DS_CONTEXTHELP: u32 = 0x2000;

const WS_POPUP: u32 = 0x8000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_DISABLED: u32 = 0x0800_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_GROUP: u32 = 0x0002_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_EX_DLGMODALFRAME: u32 = 0x1;
const WS_EX_NOPARENTNOTIFY: u32 = 0x4;
const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_CLIENTEDGE: u32 = 0x200;
const WS_EX_CONTEXTHELP: u32 = 0x400;
const WS_EX_CONTROLPARENT: u32 = 0x1_0000;

const VK_CANCEL: usize = 0x03;
const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_SHIFT: u8 = 0x10;
const VK_ESCAPE: usize = 0x1B;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_EXECUTE: usize = 0x2B;

const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_SYSCHAR: u32 = 0x0106;

const GW_HWNDNEXT: u32 = 2;
const GW_CHILD: u32 = 5;
const SW_SHOWNORMAL: i32 = 1;
const MSGF_DIALOGBOX: usize = 0;
const COLOR_BTNFACE: i32 = 15;
const SYSTEM_FONT: i32 = 13;

const ERROR_WINDOW_NOT_DIALOG: u32 = 1420;
const RT_DIALOG: usize = 5;

pub const UIS_SET: u32 = 1;
pub const UIS_CLEAR: u32 = 2;
pub const UIS_INITIALIZE: u32 = 3;
pub const UISF_HIDEFOCUS: u32 = 1;
pub const UISF_HIDEACCEL: u32 = 2;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindResourceExW(module: usize, ty: usize, name: usize, lang: u16) -> usize;
    fn LoadResource(module: usize, entry: usize) -> usize;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFontIndirectW(lf: *const LogFont) -> usize;
    fn EnumFontFamiliesExW(hdc: usize, lf: *const LogFont, proc_: usize, lp: isize, flags: u32) -> i32;
    fn GetTextFaceW(hdc: usize, n: i32, out: *mut u16) -> i32;
}

fn makewparam(lo: u32, hi: u32) -> usize {
    controls::makewparam(lo, hi)
}

fn send(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    window::send(h, msg, wp, lp, false)
}

fn code(h: usize) -> isize {
    send(h, WM_GETDLGCODE, 0, 0)
}

fn style(h: usize) -> u32 {
    controls::style(h)
}

/// MulDiv: a * b / c, rounded half away from zero.
pub fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return -1;
    }
    let p = i64::from(a) * i64::from(b);
    let c = i64::from(c);
    let half = c.abs() / 2;
    let r = if (p < 0) != (c < 0) { (p - half * c.signum()) / c } else { (p + half * c.signum()) / c };
    r as i32
}

// ------------------------------------------------------------ dialogs ----

/// What user32 keeps for a dialog besides its window bytes.
#[derive(Clone, Copy)]
struct Dlg {
    hwnd: usize,
    /// The dialog's font (WM_GETFONT), and whether it made it.
    font: usize,
    own_font: bool,
    /// The base units (MapDialogRect).
    units: (i32, i32),
    def_id: u32,
    saved_focus: usize,
    result: isize,
    ended: bool,
    /// The dialog procedure takes Unicode messages.
    unicode: bool,
    /// DialogBox's: the owner it disabled (0: none).
    enable_owner: usize,
}

impl Dlg {
    fn new(hwnd: usize) -> Dlg {
        let unicode = query(hwnd).is_some_and(|i| i.flags & abi::UNICODE != 0);
        Dlg { hwnd, font: 0, own_font: false, units: (0, 0), def_id: 0, saved_focus: 0, result: 0, ended: false, unicode, enable_owner: 0 }
    }
}

static DIALOGS: Lock<Vec<Dlg>> = Lock::new(Vec::new());

fn get(h: usize) -> Option<Dlg> {
    DIALOGS.with(|t| t.iter().find(|d| d.hwnd == h).copied())
}

fn put(d: Dlg) {
    DIALOGS.with(|t| match t.iter_mut().find(|e| e.hwnd == d.hwnd) {
        Some(e) => *e = d,
        None => t.push(d),
    });
}

fn change(h: usize, f: impl FnOnce(&mut Dlg)) {
    DIALOGS.with(|t| {
        if let Some(d) = t.iter_mut().find(|d| d.hwnd == h) {
            f(d);
        }
    });
}

fn ensure(h: usize) -> Dlg {
    if let Some(d) = get(h) {
        return d;
    }
    let d = Dlg::new(h);
    put(d);
    d
}

/// Forgets a dialog's state, deleting the font it made.
fn drop_dialog(h: usize) {
    if let Some(d) = DIALOGS.with(|t| t.iter().position(|d| d.hwnd == h).map(|i| t.swap_remove(i))) {
        if d.own_font && d.font != 0 {
            // SAFETY: the font create_indirect made.
            unsafe { controls::draw::DeleteObject(d.font) };
        }
    }
}

/// A destroyed window: its dialog state and UI state go (window.rs).
pub fn forget(h: usize) {
    drop_dialog(h);
    UI.with(|t| t.retain(|e| e.0 != h));
}

/// Whether `h` is a dialog (made from a template, of the dialog class, or
/// given to DefDlgProc).
pub fn is_dialog(h: usize) -> bool {
    get(h).is_some()
}

/// Sets the default id without messages (MessageBox's OK).
pub fn set_def_id_quietly(h: usize, id: u32) {
    change(h, |d| d.def_id = id);
}

/// The dialog's font (0: none).
pub fn font_of(h: usize) -> usize {
    get(h).map_or(0, |d| d.font)
}

/// Registers the dialog class (user32's process attach).
pub fn register() {
    let name: Vec<u16> = "#32770".encode_utf16().collect();
    let info = abi::ClassInfo {
        style: 0x808,
        flags: abi::UNICODE | abi::SYSTEM_CLASS,
        wndproc: DefDlgProcW as WndProc as usize as u64,
        wndproc_ansi: DefDlgProcA as WndProc as usize as u64,
        wnd_extra: DLGWINDOWEXTRA,
        cursor: crate::cursor::system(32512) as u64,
        ..Default::default()
    };
    let mut atom = 0u64;
    // SAFETY: valid structures and the name's units.
    unsafe { NtUserRegisterClass(&info as *const _ as usize, name.as_ptr() as usize, name.len(), &mut atom as *mut u64 as usize) };
}

// -------------------------------------------------------- DefDlgProc ----

/// The messages whose answer is what the dialog procedure returns, not
/// DWLP_MSGRESULT.
fn answers_directly(msg: u32) -> bool {
    matches!(msg, controls::WM_CTLCOLORMSGBOX..=controls::WM_CTLCOLORSTATIC)
        || matches!(msg, controls::WM_COMPAREITEM | controls::WM_VKEYTOITEM | controls::WM_CHARTOITEM | WM_QUERYDRAGICON | WM_INITDIALOG)
}

/// DefDlgProc for a caller of kind `ansi`.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn def_dlg_proc(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    let d = ensure(h);
    let bytes = query(h).map_or(0, |i| i.wnd_extra as i32);
    let proc_ = if bytes >= DWLP_DLGPROC + 8 { window::GetWindowLongPtrW(h, DWLP_DLGPROC) } else { 0 };
    if proc_ != 0 {
        window::SetWindowLongPtrW(h, DWLP_MSGRESULT, 0);
        // SAFETY: the dialog procedure, with the caller's message.
        let r = unsafe { crate::procs::call(proc_, d.unicode, h, msg, wp, lp, !ansi) };
        if !window::exists(h) {
            return if answers_directly(msg) { r } else { 0 };
        }
        if r != 0 {
            return if answers_directly(msg) { r } else { window::GetWindowLongPtrW(h, DWLP_MSGRESULT) as isize };
        }
    }
    // SAFETY: forwarded.
    unsafe { default_dlg(h, msg, wp, lp, ansi) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefDlgProcW(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: forwarded.
    unsafe { def_dlg_proc(h, msg, wp, lp, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefDlgProcA(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: forwarded.
    unsafe { def_dlg_proc(h, msg, wp, lp, true) }
}

/// What DefDlgProc does when the dialog procedure did not.
unsafe fn default_dlg(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    match msg {
        WM_ERASEBKGND => {
            let b = send(h, controls::WM_CTLCOLORDLG, wp, h as isize) as usize;
            let b = if b != 0 { b } else { crate::paint::GetSysColorBrush(COLOR_BTNFACE) };
            let mut r = [0i32; 4];
            // SAFETY: the message's DC, a valid rectangle.
            unsafe {
                window::GetClientRect(h, &mut r);
                crate::paint::FillRect(wp, &r, b);
            }
            1
        }
        WM_SHOWWINDOW => {
            if wp == 0 {
                save_focus(h);
            }
            // SAFETY: forwarded.
            unsafe { window::def_proc(h, msg, wp, lp, ansi) }
        }
        crate::focus::WM_ACTIVATE => {
            if wp & 0xFFFF != 0 {
                restore_focus(h);
            } else {
                save_focus(h);
                let f = focus_in(h);
                clear_defaults(h, f);
            }
            0
        }
        crate::focus::WM_SETFOCUS => {
            if !get(h).is_some_and(|d| d.ended) && !restore_focus(h) {
                let f = next_tab(h, 0, false);
                if f != 0 {
                    dlg_set_focus(f);
                }
            }
            0
        }
        WM_CLOSE => {
            let c = item(h, IDCANCEL);
            if c == 0 || style(c) & WS_DISABLED == 0 {
                crate::message::PostMessageW(h, WM_COMMAND, makewparam(IDCANCEL, BN_CLICKED), c as isize);
            }
            0
        }
        WM_NCDESTROY => {
            drop_dialog(h);
            // SAFETY: forwarded.
            unsafe { window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_GETFONT => font_of(h) as isize,
        WM_NEXTDLGCTL => {
            let old = focus_in(h);
            let new = if lp & 0xFFFF != 0 { wp } else { next_tab(h, old, wp != 0) };
            if new != 0 && window::exists(new) {
                dlg_set_focus(new);
                check_default(h, old, new);
            }
            1
        }
        DM_GETDEFID => {
            let id = get(h).map_or(0, |d| d.def_id);
            if id != 0 { controls::makelong(id as i32, DC_HASDEFID as i32) } else { 0 }
        }
        DM_SETDEFID => {
            // The look moves as it does with the focus, from the old
            // default button to the new one; then the id changes
            // (measured).
            let new = wp as u32;
            let old = get(h).map_or(0, |d| d.def_id);
            let hnew = if new != 0 { item(h, new) } else { 0 };
            let hold = if old != 0 { item(h, old) } else { 0 };
            check_default(h, hold, hnew);
            change(h, |d| d.def_id = new);
            1
        }
        DM_REPOSITION => {
            reposition(h);
            0
        }
        // SAFETY: forwarded.
        _ => unsafe { window::def_proc(h, msg, wp, lp, ansi) },
    }
}

/// DM_REPOSITION: a top-level dialog moved back inside the work area.
fn reposition(h: usize) {
    let Some(i) = query(h) else { return };
    if i.style & WS_CHILD != 0 {
        return;
    }
    let r = i.window;
    let (w, ht) = (r[2] - r[0], r[3] - r[1]);
    let wa = crate::shell::work_area();
    let x = r[0].min(wa[2] - w).max(wa[0]);
    let y = r[1].min(wa[3] - ht).max(wa[1]);
    if (x, y) != (r[0], r[1]) {
        window::set_pos(h, 0, x, y, 0, 0, window::SWP_NOSIZE | window::SWP_NOZORDER | window::SWP_NOACTIVATE);
    }
}

/// The focus window, if it is inside the dialog (else 0).
fn focus_in(dlg: usize) -> usize {
    let f = crate::focus::focus();
    if f != 0 && f != dlg && window::IsChild(dlg, f) != 0 { f } else { 0 }
}

fn save_focus(h: usize) {
    let f = focus_in(h);
    if f != 0 {
        change(h, |d| d.saved_focus = f);
    }
}

/// Gives the focus back to the control that had it when the dialog was
/// deactivated (once); false if there is none.
fn restore_focus(h: usize) -> bool {
    let Some(d) = get(h) else { return false };
    let s = d.saved_focus;
    if d.ended || s == 0 {
        return false;
    }
    change(h, |d| d.saved_focus = 0);
    if !window::exists(s) || window::IsChild(h, s) == 0 {
        return false;
    }
    let old = focus_in(h);
    dlg_set_focus(s);
    check_default(h, old, s);
    true
}

// ----------------------------------------------------------- focus ----

/// Gives a control the focus as the dialog manager does: an edit control
/// has all its text selected first.
fn dlg_set_focus(c: usize) {
    if code(c) & DLGC_HASSETSEL != 0 {
        send(c, EM_SETSEL, 0, 0x7FFF_FFFF);
    }
    crate::focus::set_focus(c);
}

/// A dialog's control by id, without touching the last error.
fn item(dlg: usize, id: u32) -> usize {
    window::relation(dlg, abi::REL_DLG_ITEM, id as usize)
}

/// The children of `p`, in order.
fn kids(p: usize) -> Vec<usize> {
    let mut v = Vec::new();
    let mut c = window::GetWindow(p, GW_CHILD);
    while c != 0 && v.len() < 0x4000 {
        v.push(c);
        c = window::GetWindow(c, GW_HWNDNEXT);
    }
    v
}

/// The dialog a nested one (a DS_CONTROL child of a WS_EX_CONTROLPARENT
/// window) is part of: the outermost such.
fn root(dlg: usize) -> usize {
    let mut r = dlg;
    for _ in 0..16 {
        let Some(i) = query(r) else { break };
        let p = window::GetParent(r);
        if i.style & WS_CHILD == 0 || i.ex_style & WS_EX_CONTROLPARENT == 0 || p == 0 || query(p).is_none_or(|q| q.ex_style & WS_EX_CONTROLPARENT == 0) {
            break;
        }
        r = p;
    }
    r
}

/// Takes the default look off every default push button of the dialog
/// (with the controls of nested dialogs), starting with `start`, else the
/// first (measured: WM_GETDLGCODE to each, in order, wrapping).
fn clear_defaults(dlg: usize, start: usize) {
    let list = flat(root(dlg));
    let n = list.len();
    let at = list.iter().position(|&c| c == start).unwrap_or(0);
    for k in 0..n {
        let c = list[(at + k) % n];
        if code(c) & DLGC_DEFPUSHBUTTON != 0 {
            send(c, BM_SETSTYLE, BS_PUSHBUTTON, 1);
        }
    }
}

/// The default push button follows the focus from `old` to `new`
/// (measured): a push button that gets the focus becomes the default one,
/// the others lose the look; when the focus goes to another kind of
/// control, the default id's button gets it back. (Each step asks the
/// controls with WM_GETDLGCODE, as Windows does.)
fn check_default(dlg: usize, old: usize, new: usize) {
    if new == old {
        return;
    }
    let cn = if new != 0 { code(new) } else { 0 };
    let co = if old != 0 { code(old) } else { 0 };
    if cn & DLGC_UNDEFPUSHBUTTON != 0 {
        clear_defaults(dlg, new);
        send(new, BM_SETSTYLE, BS_DEFPUSHBUTTON, 1);
        return;
    }
    // (The focus leaving a push button, even one SetFocus gave it without
    // the default look.)
    if cn & DLGC_DEFPUSHBUTTON != 0 || co & (DLGC_DEFPUSHBUTTON | DLGC_UNDEFPUSHBUTTON) != 0 {
        clear_defaults(dlg, new);
    }
    let d = send(dlg, DM_GETDEFID, 0, 0) as usize;
    if (d >> 16) & 0xFFFF == DC_HASDEFID {
        let b = item(dlg, (d & 0xFFFF) as u32);
        if b != 0 && code(b) & DLGC_UNDEFPUSHBUTTON != 0 {
            send(b, BM_SETSTYLE, BS_DEFPUSHBUTTON, 1);
        }
    }
}

// ------------------------------------------------------ tab and group ----

/// The dialog's controls in tab order: its children, with the controls of
/// a visible, enabled child that has WS_EX_CONTROLPARENT in its place.
fn flat(dlg: usize) -> Vec<usize> {
    let mut out = Vec::new();
    flatten(dlg, &mut out, 0);
    out
}

fn flatten(p: usize, out: &mut Vec<usize>, depth: u32) {
    for c in kids(p) {
        let Some(i) = query(c) else { continue };
        if i.ex_style & WS_EX_CONTROLPARENT != 0 && i.style & WS_CHILD != 0 && depth < 16 {
            if i.style & WS_VISIBLE != 0 && i.style & WS_DISABLED == 0 {
                flatten(c, out, depth + 1);
            }
        } else {
            out.push(c);
        }
    }
}

fn tab_ok(c: usize) -> bool {
    let s = style(c);
    s & WS_TABSTOP != 0 && s & WS_VISIBLE != 0 && s & WS_DISABLED == 0
}

/// GetNextDlgTabItem: the next (or previous) visible, enabled WS_TABSTOP
/// control after `start`, wrapping; from none, the first (or none).
pub fn next_tab(dlg: usize, start: usize, prev: bool) -> usize {
    let list = flat(dlg);
    let n = list.len();
    let at = if start != 0 { list.iter().position(|&c| c == start || window::IsChild(c, start) != 0) } else { None };
    let Some(i) = at else {
        if start == 0 && prev {
            return 0;
        }
        let found = if prev { list.iter().rev().find(|&&c| tab_ok(c)) } else { list.iter().find(|&&c| tab_ok(c)) };
        return found.copied().unwrap_or(0);
    };
    for k in 1..=n {
        let j = if prev { (i + n - k % n) % n } else { (i + k) % n };
        if tab_ok(list[j]) {
            return list[j];
        }
    }
    start
}

/// The windows of `start`'s group among its siblings, in order from the
/// group's first (WS_GROUP), wrapping round the end of the list.
fn group_of(dlg: usize, start: usize) -> Vec<usize> {
    // The dialog's controls with those of nested dialogs (measured: a
    // nested dialog's first control, WS_GROUP, starts a group).
    let mut sib = flat(dlg);
    if !sib.contains(&start) {
        sib = kids(window::GetParent(start));
    }
    let n = sib.len();
    let Some(i) = sib.iter().position(|&c| c == start) else { return vec![start] };
    let mut first = i;
    for k in 0..n {
        let j = (i + n - k) % n;
        if style(sib[j]) & WS_GROUP != 0 {
            first = j;
            break;
        }
    }
    let mut members = vec![sib[first]];
    let mut j = (first + 1) % n;
    while j != first && style(sib[j]) & WS_GROUP == 0 {
        members.push(sib[j]);
        j = (j + 1) % n;
    }
    members
}

/// GetNextDlgGroupItem: the next (or previous) visible, enabled control of
/// `start`'s group, wrapping; `start` if there is none; from none, the
/// first child (or none).
pub fn next_group(dlg: usize, start: usize, prev: bool) -> usize {
    if start == 0 {
        return if prev { 0 } else { window::GetWindow(dlg, GW_CHILD) };
    }
    let g = group_of(dlg, start);
    let m = g.len();
    let Some(i) = g.iter().position(|&c| c == start) else { return start };
    for k in 1..m {
        let j = if prev { (i + m - k) % m } else { (i + k) % m };
        let s = style(g[j]);
        if s & WS_VISIBLE != 0 && s & WS_DISABLED == 0 {
            return g[j];
        }
    }
    start
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextDlgTabItem(dlg: usize, ctl: usize, prev: i32) -> usize {
    if !window::exists(dlg) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    next_tab(dlg, ctl, prev != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextDlgGroupItem(dlg: usize, ctl: usize, prev: i32) -> usize {
    if !window::exists(dlg) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    next_group(dlg, ctl, prev != 0)
}

// ---------------------------------------------------------- templates ----

#[derive(Clone, Copy)]
enum Name {
    None,
    /// An ordinal, and where its 0xFFFF is.
    Ord(u16, usize),
    /// A string in the template.
    Str(usize),
}

struct FontSpec {
    pt: u16,
    italic: bool,
    charset: u8,
    face: Vec<u16>,
}

struct Template {
    ex_format: bool,
    style: u32,
    ex: u32,
    count: u16,
    x: i16,
    y: i16,
    cx: i16,
    cy: i16,
    menu: Name,
    class: Name,
    title: usize,
    font: Option<FontSpec>,
    items: usize,
}

struct Item {
    style: u32,
    ex: u32,
    x: i16,
    y: i16,
    cx: i16,
    cy: i16,
    id: u32,
    class: Name,
    title: Name,
    data: usize,
    next: usize,
}

unsafe fn rd16(p: usize) -> u16 {
    // SAFETY: as for the caller.
    unsafe { (p as *const u16).read_unaligned() }
}

unsafe fn rd32(p: usize) -> u32 {
    // SAFETY: as for the caller.
    unsafe { (p as *const u32).read_unaligned() }
}

/// The units of a terminated string at `p`.
unsafe fn wstr(p: usize) -> Vec<u16> {
    let mut v = Vec::new();
    // SAFETY: a terminated string in the template.
    unsafe {
        while v.len() < 0x10000 {
            let c = rd16(p + 2 * v.len());
            if c == 0 {
                break;
            }
            v.push(c);
        }
    }
    v
}

/// A sz_Or_Ord field at `*p` (and moves past it).
unsafe fn name_at(p: &mut usize) -> Name {
    // SAFETY: the template.
    unsafe {
        match rd16(*p) {
            0 => {
                *p += 2;
                Name::None
            }
            0xFFFF => {
                let n = Name::Ord(rd16(*p + 2), *p);
                *p += 4;
                n
            }
            _ => {
                let at = *p;
                *p += 2 * (wstr(at).len() + 1);
                Name::Str(at)
            }
        }
    }
}

unsafe fn parse(t: usize) -> Template {
    // SAFETY: the caller's template.
    unsafe {
        let ex_format = rd16(t) == 1 && rd16(t + 2) == 0xFFFF;
        let (style, ex, mut p) = if ex_format { (rd32(t + 12), rd32(t + 8), t + 16) } else { (rd32(t), rd32(t + 4), t + 8) };
        let count = rd16(p);
        let (x, y, cx, cy) = (rd16(p + 2) as i16, rd16(p + 4) as i16, rd16(p + 6) as i16, rd16(p + 8) as i16);
        p += 10;
        let menu = name_at(&mut p);
        let class = name_at(&mut p);
        let title = p;
        p += 2 * (wstr(p).len() + 1);
        let font = if style & DS_SETFONT != 0 {
            let pt = rd16(p);
            p += 2;
            if pt == 0x7FFF {
                // The message font: nothing more is given (measured).
                Some(FontSpec { pt, italic: false, charset: 0, face: Vec::new() })
            } else {
                let (italic, charset) = if ex_format {
                    let b = rd16(p + 2);
                    p += 4;
                    (b & 0xFF != 0, (b >> 8) as u8)
                } else {
                    (false, 0)
                };
                let face = wstr(p);
                p += 2 * (face.len() + 1);
                Some(FontSpec { pt, italic, charset, face })
            }
        } else {
            None
        };
        Template { ex_format, style, ex, count, x, y, cx, cy, menu, class, title, font, items: p }
    }
}

unsafe fn item_at(p: usize, ex_format: bool) -> Item {
    let mut p = (p + 3) & !3;
    // SAFETY: the template.
    unsafe {
        let (style, ex, x, y, cx, cy, id);
        if ex_format {
            ex = rd32(p + 4);
            style = rd32(p + 8);
            (x, y, cx, cy) = (rd16(p + 12) as i16, rd16(p + 14) as i16, rd16(p + 16) as i16, rd16(p + 18) as i16);
            id = rd32(p + 20);
            p += 24;
        } else {
            style = rd32(p);
            ex = rd32(p + 4);
            (x, y, cx, cy) = (rd16(p + 8) as i16, rd16(p + 10) as i16, rd16(p + 12) as i16, rd16(p + 14) as i16);
            id = u32::from(rd16(p + 16));
            p += 18;
        }
        let class = name_at(&mut p);
        let title = name_at(&mut p);
        let n = usize::from(rd16(p));
        let data = if n != 0 { p } else { 0 };
        p += 2 + n;
        Item { style, ex, x, y, cx, cy, id, class, title, data, next: p }
    }
}

// -------------------------------------------------------------- fonts ----

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogFont {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike_out: u8,
    charset: u8,
    out_precision: u8,
    clip_precision: u8,
    quality: u8,
    pitch: u8,
    face: [u16; 32],
}

impl LogFont {
    fn with_face(face: &[u16]) -> LogFont {
        // SAFETY: all zeros is a valid LOGFONTW.
        let mut lf: LogFont = unsafe { core::mem::zeroed() };
        let n = face.len().min(31);
        lf.face[..n].copy_from_slice(&face[..n]);
        lf
    }
}

type EnumProc = unsafe extern "system" fn(usize, usize, u32, isize) -> i32;

unsafe extern "system" fn found(_lf: usize, _tm: usize, _ty: u32, lp: isize) -> i32 {
    // SAFETY: the flag `enumerable` passed.
    unsafe { (lp as *mut bool).write(true) };
    0
}

/// Whether gdi32 has face `face` in character set `charset`.
fn enumerable(face: &[u16], charset: u8) -> bool {
    let mut lf = LogFont::with_face(face);
    lf.charset = charset;
    let mut hit = false;
    // SAFETY: a valid LOGFONTW, a callback that sets the flag.
    unsafe { EnumFontFamiliesExW(0, &lf, found as EnumProc as usize, &mut hit as *mut bool as isize, 0) };
    hit
}

/// The face gdi32 draws `lf` with.
fn drawn_face(lf: &LogFont) -> Vec<u16> {
    use controls::draw::{CreateCompatibleDC, DeleteDC, DeleteObject, SelectObject};
    // SAFETY: a font and a memory DC made and freed here.
    unsafe {
        let f = CreateFontIndirectW(lf);
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, f);
        let mut buf = [0u16; 64];
        let n = GetTextFaceW(dc, 64, buf.as_mut_ptr()).max(1) as usize;
        SelectObject(dc, old);
        DeleteDC(dc);
        DeleteObject(f);
        buf[..n - 1].to_vec()
    }
}

/// Whether a template's face can be had (Windows takes the system font
/// otherwise): a face gdi32 has (with the character set asked for), or
/// one it stands another in for. A name gdi32 does not know is drawn by
/// pitch and family, so asking for it fixed and proportional gives two
/// faces; a substitute gives the same one.
fn face_known(face: &[u16], charset: u8) -> bool {
    if face.is_empty() {
        return false;
    }
    let ask = if charset <= 1 { 1 } else { charset };
    if enumerable(face, ask) {
        return true;
    }
    if ask != 1 && enumerable(face, 1) {
        return false;
    }
    let mut fixed = LogFont::with_face(face);
    fixed.pitch = 0x31; // FIXED_PITCH | FF_MODERN
    let mut prop = LogFont::with_face(face);
    prop.pitch = 0x22; // VARIABLE_PITCH | FF_SWISS
    controls::eq_nocase(&drawn_face(&fixed), &drawn_face(&prop))
}

/// The base units of `font`: the average width of the letters and the
/// height.
pub fn units_of(font: usize) -> (i32, i32) {
    let letters: Vec<u16> = (b'A'..=b'Z').chain(b'a'..=b'z').map(u16::from).collect();
    let (cx, _) = controls::draw::extent(font, &letters);
    let tm = controls::draw::metrics(font);
    ((cx / 26 + 1) / 2, tm.height)
}

/// The font a template asks for: (font, made here, base units).
fn dialog_font(spec: &FontSpec, ex_format: bool) -> (usize, bool, (i32, i32)) {
    let lf = if spec.pt == 0x7FFF {
        // The message font, as Windows gives it (measured: -11).
        let mut lf = LogFont::with_face(&"Segoe UI".encode_utf16().collect::<Vec<u16>>());
        lf.height = -11;
        lf.weight = 400;
        lf.charset = 1;
        lf
    } else {
        if !face_known(&spec.face, if ex_format { spec.charset } else { 0 }) {
            // SAFETY: a plain call.
            return (unsafe { controls::draw::GetStockObject(SYSTEM_FONT) }, false, (8, 16));
        }
        let mut lf = LogFont::with_face(&spec.face);
        lf.height = -mul_div(i32::from(spec.pt), 96, 72);
        lf.weight = 400;
        lf.italic = u8::from(ex_format && spec.italic);
        lf
    };
    // SAFETY: a valid LOGFONTW.
    let f = unsafe { CreateFontIndirectW(&lf) };
    if f == 0 {
        return (0, false, (8, 16));
    }
    (f, true, units_of(f))
}

// ----------------------------------------------------------- creating ----

const CONTROL_CLASSES: [&str; 6] = ["Button", "Edit", "Static", "ListBox", "ScrollBar", "ComboBox"];

/// A string for CreateWindowExW or CreateWindowExA (`ansi`): the units,
/// or the bytes, terminated.
fn arg(s: &[u16], ansi: bool) -> Vec<u8> {
    if ansi {
        to_ansi_z(s)
    } else {
        let mut w: Vec<u16> = s.to_vec();
        w.push(0);
        w.iter().flat_map(|c| c.to_le_bytes()).collect()
    }
}

unsafe fn create_window(ex: u32, class: usize, title: usize, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize, ansi: bool) -> usize {
    // SAFETY: forwarded; the strings are the caller's.
    unsafe {
        if ansi {
            window::CreateWindowExA(ex, class as *const u8, title as *const u8, style, x, y, cx, cy, parent, menu, instance, param)
        } else {
            window::CreateWindowExW(ex, class as *const u16, title as *const u16, style, x, y, cx, cy, parent, menu, instance, param)
        }
    }
}

/// Makes one item of a template.
unsafe fn create_item(dlg: usize, instance: usize, it: &Item, units: (i32, i32), ansi: bool) -> usize {
    let mut style = it.style;
    let mut ex = it.ex | WS_EX_NOPARENTNOTIFY;
    // SAFETY: the template's strings.
    let (class_buf, class_atom) = unsafe {
        match it.class {
            Name::Ord(n, _) if (0x80..=0x85).contains(&n) => {
                let s: Vec<u16> = CONTROL_CLASSES[usize::from(n - 0x80)].encode_utf16().collect();
                (Some(arg(&s, ansi)), 0)
            }
            Name::Ord(n, _) => (None, usize::from(n)),
            Name::Str(p) => (Some(arg(&wstr(p), ansi)), 0),
            Name::None => return 0,
        }
    };
    // (DS_3DLOOK, which every dialog gets.)
    if style & WS_BORDER != 0 {
        style &= !WS_BORDER;
        ex |= WS_EX_CLIENTEDGE;
    }
    let (ux, uy) = units;
    let (x, y) = (mul_div(i32::from(it.x), ux, 4), mul_div(i32::from(it.y), uy, 8));
    let (cx, cy) = (mul_div(i32::from(it.cx), ux, 4), mul_div(i32::from(it.cy), uy, 8));
    let empty = [0u16; 2];
    // SAFETY: the template's strings.
    let title_buf: Option<Vec<u8>> = unsafe {
        match it.title {
            Name::Str(p) if ansi => Some(to_ansi_z(&wstr(p))),
            Name::Ord(n, _) if ansi => Some(vec![0xFF, n as u8, (n >> 8) as u8, 0]),
            _ => None,
        }
    };
    let title = match (&title_buf, it.title) {
        (Some(b), _) => b.as_ptr() as usize,
        (None, Name::Str(p)) => p,
        (None, Name::Ord(_, at)) => at,
        (None, Name::None) => empty.as_ptr() as usize,
    };
    let class = class_buf.as_ref().map_or(class_atom, |b| b.as_ptr() as usize);
    // SAFETY: valid strings (kept until the call returns).
    unsafe { create_window(ex, class, title, style, x, y, cx, cy, dlg, it.id as usize, instance, it.data, ansi) }
}

/// The control WM_INITDIALOG offers the focus to.
fn initial_focus(dlg: usize) -> usize {
    let t = next_tab(dlg, 0, false);
    if t != 0 {
        return t;
    }
    let c = window::GetWindow(dlg, GW_CHILD);
    if c != 0 { c } else { dlg }
}

/// Makes the dialog a template describes (CreateDialogIndirectParam, and
/// DialogBox's first half, for which `enable_owner` is the owner it
/// disabled, or 0).
///
/// # Safety
/// `tpl` is a valid dialog template (or null).
unsafe fn create_indirect(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize, ansi: bool, modal: Option<usize>) -> usize {
    if tpl == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if parent != 0 && !window::exists(parent) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    // SAFETY: the caller's template.
    let t = unsafe { parse(tpl) };
    let (font, own_font, units) = match &t.font {
        Some(f) => dialog_font(f, t.ex_format),
        None => (0, false, (8, 16)),
    };
    let mut style = t.style | DS_3DLOOK;
    let mut ex = t.ex;
    if style & DS_MODALFRAME != 0 {
        ex |= WS_EX_DLGMODALFRAME;
    }
    if style & DS_CONTEXTHELP != 0 {
        ex |= WS_EX_CONTEXTHELP;
    }
    if style & DS_SYSMODAL != 0 {
        ex |= WS_EX_TOPMOST;
    }
    if style & DS_CONTROL != 0 {
        style &= !(WS_CAPTION | WS_SYSMENU);
        ex |= WS_EX_CONTROLPARENT;
    }
    let child = style & (WS_CHILD | WS_POPUP) == WS_CHILD;
    if !child {
        ex |= WS_EX_CONTROLPARENT;
        style |= WS_CLIPSIBLINGS;
    }
    let sized_style = style;
    if style & (WS_CHILD | WS_POPUP) == 0 {
        style |= WS_CAPTION;
    }
    let menu = if child {
        0
    } else {
        match t.menu {
            Name::None => 0,
            Name::Ord(n, _) => crate::menu::load(instance, usize::from(n), false),
            Name::Str(p) => crate::menu::load(instance, p, false),
        }
    };
    let (ux, uy) = units;
    let (mut x, mut y) = (mul_div(i32::from(t.x), ux, 4), mul_div(i32::from(t.y), uy, 8));
    let mut r = [0, 0, mul_div(i32::from(t.cx), ux, 4), mul_div(i32::from(t.cy), uy, 8)];
    // SAFETY: a valid rectangle.
    unsafe { window::AdjustWindowRectEx(&mut r, sized_style, i32::from(menu != 0), ex) };
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    if !child {
        let wa = crate::shell::work_area();
        if style & DS_CENTER != 0 {
            x = wa[0] + (wa[2] - wa[0] - w) / 2;
            y = wa[1] + (wa[3] - wa[1] - h) / 2;
        } else if style & DS_CENTERMOUSE != 0 {
            let mut p = [0i32; 2];
            // SAFETY: a valid point.
            unsafe { crate::cursor::GetCursorPos(&mut p) };
            x = (p[0] - w / 2).min(wa[2] - w).max(wa[0]);
            y = (p[1] - h / 2).min(wa[3] - h).max(wa[1]);
        } else if style & DS_ABSALIGN == 0 && parent != 0 {
            let mut o = [0i32; 2];
            // SAFETY: a valid point.
            unsafe { window::ClientToScreen(parent, &mut o) };
            x += o[0];
            y += o[1];
        }
    }
    let owner = if child || parent == 0 { parent } else { window::top_level(parent) };
    let dialog_w: Vec<u16> = "#32770".encode_utf16().collect();
    // SAFETY: the template's strings.
    let (class_buf, class_atom) = unsafe {
        match t.class {
            Name::None => (Some(arg(&dialog_w, ansi)), 0),
            Name::Ord(n, _) => (None, usize::from(n)),
            Name::Str(p) => (Some(arg(&wstr(p), ansi)), 0),
        }
    };
    let class = class_buf.as_ref().map_or(class_atom, |b| b.as_ptr() as usize);
    // SAFETY: the template's title.
    let title_buf = if ansi { Some(to_ansi_z(&unsafe { wstr(t.title) })) } else { None };
    let title = title_buf.as_ref().map_or(t.title, |b| b.as_ptr() as usize);
    // SAFETY: valid strings.
    let hwnd = unsafe { create_window(ex, class, title, style & !WS_VISIBLE, x, y, w, h, owner, menu, instance, param as usize, ansi) };
    if hwnd == 0 {
        if own_font {
            // SAFETY: the font made above.
            unsafe { controls::draw::DeleteObject(font) };
        }
        return 0;
    }
    let mut d = Dlg::new(hwnd);
    d.font = font;
    d.own_font = own_font;
    d.units = units;
    d.def_id = IDOK;
    d.unicode = !ansi;
    d.enable_owner = modal.unwrap_or(0);
    put(d);
    window::SetWindowLongPtrW(hwnd, DWLP_DLGPROC, proc_ as isize);
    let set_font = t.style & DS_SETFONT != 0 && font != 0;
    if set_font {
        send(hwnd, WM_SETFONT, font, 0);
    }
    let mut p = t.items;
    for _ in 0..t.count {
        // SAFETY: the template's items.
        let it = unsafe { item_at(p, t.ex_format) };
        p = it.next;
        // SAFETY: the item's strings.
        let c = unsafe { create_item(hwnd, instance, &it, units, ansi) };
        if !window::exists(hwnd) {
            return 0;
        }
        if c == 0 {
            if t.style & DS_NOFAILCREATE != 0 {
                continue;
            }
            window::destroy(hwnd);
            set_error(0);
            return 0;
        }
        if set_font {
            send(c, WM_SETFONT, font, 0);
        }
        if code(c) & DLGC_DEFPUSHBUTTON != 0 {
            change(hwnd, |d| d.def_id = it.id);
        }
    }
    let first = if t.style & DS_CONTROL != 0 { 0 } else { initial_focus(hwnd) };
    let take = send(hwnd, WM_INITDIALOG, first, param);
    if !window::exists(hwnd) {
        return 0;
    }
    let ended = get(hwnd).is_some_and(|d| d.ended);
    if take != 0 && first != 0 && !ended && window::exists(first) {
        let old = focus_in(hwnd);
        dlg_set_focus(first);
        // (A dialog without controls takes the focus itself.)
        if first != hwnd {
            check_default(hwnd, old, first);
        }
    }
    send(hwnd, WM_CHANGEUISTATE, UIS_INITIALIZE as usize, 0);
    if !window::exists(hwnd) {
        return 0;
    }
    if modal.is_none() && t.style & WS_VISIBLE != 0 && !get(hwnd).is_some_and(|d| d.ended) {
        window::ShowWindow(hwnd, SW_SHOWNORMAL);
        crate::paint::UpdateWindow(hwnd);
        if style & DS_SETFOREGROUND != 0 {
            crate::focus::SetForegroundWindow(hwnd);
        }
    }
    hwnd
}

/// A template resource of `instance` (`name` a string of the kind `ansi`
/// says, or a number); 0 with FindResource's error if there is none.
unsafe fn find_template(instance: usize, name: usize, ansi: bool) -> usize {
    let wide: Vec<u16>;
    let key = if name >= 0x10000 && ansi {
        // SAFETY: the caller's string.
        wide = to_wide_z(unsafe { bytes_z(name as *const u8) });
        wide.as_ptr() as usize
    } else {
        name
    };
    // SAFETY: plain calls.
    unsafe {
        let r = FindResourceExW(instance, RT_DIALOG, key, 0);
        if r == 0 {
            return 0;
        }
        LoadResource(instance, r)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogIndirectParamW(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize) -> usize {
    // SAFETY: the caller's template.
    unsafe { create_indirect(instance, tpl, parent, proc_, param, false, None) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogIndirectParamA(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize) -> usize {
    // SAFETY: the caller's template.
    unsafe { create_indirect(instance, tpl, parent, proc_, param, true, None) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogParamW(instance: usize, name: usize, parent: usize, proc_: usize, param: isize) -> usize {
    // SAFETY: the caller's name; the resource is a template.
    unsafe {
        let t = find_template(instance, name, false);
        if t == 0 { 0 } else { create_indirect(instance, t, parent, proc_, param, false, None) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogParamA(instance: usize, name: usize, parent: usize, proc_: usize, param: isize) -> usize {
    // SAFETY: as above.
    unsafe {
        let t = find_template(instance, name, true);
        if t == 0 { 0 } else { create_indirect(instance, t, parent, proc_, param, true, None) }
    }
}

// --------------------------------------------------------------- modal ----

/// DialogBox: the owner disabled, the dialog made, its loop run.
unsafe fn dialog_box(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize, ansi: bool) -> isize {
    if parent != 0 && !window::exists(parent) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let owner = if parent != 0 { window::top_level(parent) } else { 0 };
    let disable = owner != 0 && window::IsWindowEnabled(owner) != 0;
    if disable {
        window::EnableWindow(owner, 0);
    }
    // SAFETY: the caller's template.
    let h = unsafe { create_indirect(instance, tpl, parent, proc_, param, ansi, Some(if disable { owner } else { 0 })) };
    if h == 0 {
        if disable {
            window::EnableWindow(owner, 1);
        }
        return -1;
    }
    run_modal(h, owner, ansi)
}

/// The modal loop of dialog `h`.
pub fn run_modal(h: usize, owner: usize, ansi: bool) -> isize {
    let idle = style(h) & DS_NOIDLEMSG == 0;
    let mut shown = false;
    let mut quit = None;
    loop {
        match get(h) {
            Some(d) if !d.ended && window::exists(h) => {}
            _ => break,
        }
        let mut m = Msg::default();
        // SAFETY: a valid MSG; nothing is removed.
        if unsafe { crate::message::PeekMessageW(&mut m, 0, 0, 0, 0) } == 0 {
            if !shown {
                shown = true;
                window::ShowWindow(h, SW_SHOWNORMAL);
                crate::paint::UpdateWindow(h);
                if style(h) & DS_SETFOREGROUND != 0 {
                    crate::focus::SetForegroundWindow(h);
                }
                continue;
            }
            if owner != 0 && idle {
                send(owner, WM_ENTERIDLE, MSGF_DIALOGBOX, h as isize);
            }
            if get(h).is_none_or(|d| d.ended) {
                break;
            }
        }
        let Some(m) = crate::message::next() else { break };
        if m.message == WM_QUIT {
            quit = Some(m.wparam as i32);
            break;
        }
        // SAFETY: a valid MSG.
        unsafe {
            if !crate::hooks::filtered(&m, MSGF_DIALOGBOX as i32) && is_dialog_message(h, &m, ansi) == 0 {
                crate::keyboard::TranslateMessage(&m);
                if ansi {
                    crate::message::DispatchMessageA(&m);
                } else {
                    crate::message::DispatchMessageW(&m);
                }
            }
        }
    }
    let result = get(h).map_or(0, |d| d.result);
    if window::exists(h) {
        window::destroy(h);
    } else if quit.is_none() {
        // Destroyed without EndDialog: 0, and the owner stays disabled
        // (measured).
        set_error(ERROR_INVALID_WINDOW_HANDLE);
    }
    if let Some(code) = quit {
        crate::message::PostQuitMessage(code);
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxIndirectParamW(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize) -> isize {
    // SAFETY: the caller's template.
    unsafe { dialog_box(instance, tpl, parent, proc_, param, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxIndirectParamA(instance: usize, tpl: usize, parent: usize, proc_: usize, param: isize) -> isize {
    // SAFETY: the caller's template.
    unsafe { dialog_box(instance, tpl, parent, proc_, param, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxParamW(instance: usize, name: usize, parent: usize, proc_: usize, param: isize) -> isize {
    // SAFETY: the caller's name; the resource is a template.
    unsafe {
        let t = find_template(instance, name, false);
        if t == 0 { -1 } else { dialog_box(instance, t, parent, proc_, param, false) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxParamA(instance: usize, name: usize, parent: usize, proc_: usize, param: isize) -> isize {
    // SAFETY: as above.
    unsafe {
        let t = find_template(instance, name, true);
        if t == 0 { -1 } else { dialog_box(instance, t, parent, proc_, param, true) }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EndDialog(h: usize, result: isize) -> i32 {
    if !window::exists(h) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let Some(d) = get(h) else {
        set_error(ERROR_WINDOW_NOT_DIALOG);
        return 0;
    };
    change(h, |d| {
        d.result = result;
        d.ended = true;
        d.enable_owner = 0;
    });
    if d.enable_owner != 0 && window::exists(d.enable_owner) {
        window::EnableWindow(d.enable_owner, 1);
    }
    let f = crate::focus::focus();
    if f != 0 && (f == h || window::IsChild(h, f) != 0) {
        crate::focus::set_focus(h);
    }
    if style(h) & WS_VISIBLE != 0 {
        window::set_pos(h, 0, 0, 0, 0, 0, window::SWP_HIDEWINDOW | window::SWP_NOMOVE | window::SWP_NOSIZE | window::SWP_NOZORDER);
    }
    1
}

// ------------------------------------------------------- the keyboard ----

/// IsDialogMessage for a caller of kind `ansi`.
///
/// # Safety
/// `mp` is null or a valid MSG.
pub unsafe fn is_dialog_message(dlg: usize, mp: *const Msg, ansi: bool) -> i32 {
    if mp.is_null() || dlg == 0 {
        return 0;
    }
    // SAFETY: the caller's MSG.
    let m = unsafe { mp.read() };
    if m.hwnd == 0 || (m.hwnd != dlg && window::IsChild(dlg, m.hwnd) == 0) {
        return 0;
    }
    let taken = match m.message {
        WM_KEYDOWN => on_key(dlg, &m, mp),
        WM_CHAR => on_char(dlg, &m, mp, false, ansi),
        WM_SYSCHAR => on_char(dlg, &m, mp, true, ansi),
        _ => false,
    };
    if !taken {
        // SAFETY: the caller's MSG.
        unsafe {
            crate::keyboard::TranslateMessage(mp);
            if ansi {
                crate::message::DispatchMessageA(mp);
            } else {
                crate::message::DispatchMessageW(mp);
            }
        }
    }
    1
}

/// A key the dialog manager may take; true if it did.
fn on_key(dlg: usize, m: &Msg, mp: *const Msg) -> bool {
    let c = send(m.hwnd, WM_GETDLGCODE, m.wparam, mp as isize);
    if c & DLGC_WANTALLKEYS != 0 {
        return false;
    }
    let shift = controls::key_down(VK_SHIFT);
    match m.wparam {
        VK_TAB => {
            if c & DLGC_WANTTAB != 0 {
                return false;
            }
            if ui_state(window::top_level(dlg)) & UISF_HIDEFOCUS != 0 {
                send(dlg, WM_CHANGEUISTATE, makewparam(UIS_CLEAR, UISF_HIDEFOCUS), 0);
            }
            let old = focus_in(dlg);
            let next = next_tab(dlg, old, shift);
            if next != 0 && next != old {
                dlg_set_focus(next);
                check_default(dlg, old, next);
            }
            true
        }
        VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN => {
            if c & DLGC_WANTARROWS != 0 {
                return false;
            }
            let old = focus_in(dlg);
            let next = next_group(dlg, old, matches!(m.wparam, VK_LEFT | VK_UP));
            if next == 0 {
                return true;
            }
            let cn = send(next, WM_GETDLGCODE, m.wparam, mp as isize);
            dlg_set_focus(next);
            check_default(dlg, old, next);
            if cn & DLGC_RADIOBUTTON != 0 && send(next, BM_GETCHECK, 0, 0) == 0 {
                send(next, BM_CLICK, 1, 0);
            }
            true
        }
        VK_RETURN | VK_EXECUTE => {
            let f = focus_in(dlg);
            // (A push button SetFocus gave the focus without the default
            // look does not count.)
            let (id, ctl) = if f != 0 && code(f) & DLGC_DEFPUSHBUTTON != 0 {
                (window::GetDlgCtrlID(f) as u32, f)
            } else {
                let d = send(dlg, DM_GETDEFID, 0, 0) as usize;
                let id = if (d >> 16) & 0xFFFF == DC_HASDEFID { (d & 0xFFFF) as u32 } else { IDOK };
                (id, item(dlg, id))
            };
            if ctl == 0 || style(ctl) & WS_DISABLED == 0 {
                send(dlg, WM_COMMAND, makewparam(id, BN_CLICKED), ctl as isize);
            }
            true
        }
        VK_ESCAPE | VK_CANCEL => {
            let ctl = item(dlg, IDCANCEL);
            if ctl == 0 || style(ctl) & WS_DISABLED == 0 {
                send(dlg, WM_COMMAND, makewparam(IDCANCEL, BN_CLICKED), ctl as isize);
            }
            true
        }
        _ => false,
    }
}

/// A character: the control's if it wants it, else a mnemonic.
fn on_char(dlg: usize, m: &Msg, mp: *const Msg, sys: bool, ansi: bool) -> bool {
    let c = send(m.hwnd, WM_GETDLGCODE, m.wparam, mp as isize);
    if !sys && c & (DLGC_WANTCHARS | DLGC_WANTALLKEYS) != 0 {
        return false;
    }
    let ch = if ansi { opos_rtl::nls::sb_to_wide(CP, m.wparam as u8) } else { m.wparam as u16 };
    if ch < 0x20 {
        return true;
    }
    if !mnemonic(dlg, ch) && sys {
        send(dlg, WM_SYSCOMMAND, SC_KEYMENU, ch as isize);
    }
    true
}

/// The mnemonic of a control's text: the character after a single '&'.
fn mnemonic_of(t: &[u16]) -> Option<u16> {
    let mut i = 0;
    while i + 1 < t.len() {
        if t[i] == u16::from(b'&') {
            if t[i + 1] != u16::from(b'&') {
                return Some(t[i + 1]);
            }
            i += 1;
        }
        i += 1;
    }
    None
}

/// Whether control `c` answers to mnemonic `ch`.
fn answers(c: usize, ch: u16) -> bool {
    let k = code(c);
    let s = style(c);
    if k & DLGC_WANTCHARS != 0 || s & WS_DISABLED != 0 {
        return false;
    }
    if k & DLGC_STATIC != 0 && k & DLGC_BUTTON == 0 && s & SS_NOPREFIX != 0 && s & 0x1F != 7 {
        return false;
    }
    mnemonic_of(&controls::window_text(c)).is_some_and(|m| controls::upper(m) == controls::upper(ch))
}

/// Looks for the control whose mnemonic is `ch` (the rest of the focus's
/// group, then on from the group's end round to the focus) and acts on it.
fn mnemonic(dlg: usize, ch: u16) -> bool {
    let from = focus_in(dlg);
    let list = flat(dlg);
    let n = list.len();
    if n == 0 {
        return false;
    }
    let mut order: Vec<usize> = Vec::new();
    if from != 0 {
        let g = group_of(dlg, from);
        let i = g.iter().position(|&c| c == from).unwrap_or(0);
        for k in 1..g.len() {
            order.push(g[(i + k) % g.len()]);
        }
        let last = g.last().copied().unwrap_or(from);
        let after = list.iter().position(|&c| c == last).or_else(|| list.iter().position(|&c| c == from)).unwrap_or(n - 1);
        let stop = list.iter().position(|&c| c == from).unwrap_or(after);
        let mut j = (after + 1) % n;
        loop {
            order.push(list[j]);
            if j == stop {
                break;
            }
            j = (j + 1) % n;
        }
    } else {
        order.extend_from_slice(&list);
    }
    let Some(&c) = order.iter().find(|&&c| answers(c, ch)) else { return false };
    let k = code(c);
    let old = focus_in(dlg);
    if k & DLGC_STATIC != 0 {
        // A label: the next tab stop after it (measured: a group box's is
        // its group's checked radio button).
        let t = next_tab(dlg, c, false);
        if t != 0 {
            dlg_set_focus(t);
            check_default(dlg, old, t);
        }
    } else if k & (DLGC_DEFPUSHBUTTON | DLGC_UNDEFPUSHBUTTON) != 0 {
        send(c, BM_SETSTATE, 1, 0);
        send(c, BM_SETSTATE, 0, 0);
        send(window::GetParent(c), WM_COMMAND, makewparam(window::GetDlgCtrlID(c) as u32, BN_CLICKED), c as isize);
    } else if k & DLGC_BUTTON != 0 {
        dlg_set_focus(c);
        send(c, BM_CLICK, 1, 0);
        check_default(dlg, old, c);
    } else {
        dlg_set_focus(c);
        check_default(dlg, old, c);
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessageW(dlg: usize, m: *const Msg) -> i32 {
    // SAFETY: forwarded.
    unsafe { is_dialog_message(dlg, m, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessageA(dlg: usize, m: *const Msg) -> i32 {
    // SAFETY: forwarded.
    unsafe { is_dialog_message(dlg, m, true) }
}

/// The plain name user32 also exports (the ANSI function).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessage(dlg: usize, m: *const Msg) -> i32 {
    // SAFETY: forwarded.
    unsafe { is_dialog_message(dlg, m, true) }
}

// ------------------------------------------------------------- items ----

/// A dialog's control by id, failing as GetDlgItem does.
fn ctl(dlg: usize, id: i32) -> usize {
    window::GetDlgItem(dlg, id)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDlgItemTextW(dlg: usize, id: i32, text: *const u16) -> i32 {
    let c = ctl(dlg, id);
    // SAFETY: forwarded.
    if c == 0 { 0 } else { unsafe { window::SetWindowTextW(c, text) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDlgItemTextA(dlg: usize, id: i32, text: *const u8) -> i32 {
    let c = ctl(dlg, id);
    // SAFETY: forwarded.
    if c == 0 { 0 } else { unsafe { window::SetWindowTextA(c, text) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemTextW(dlg: usize, id: i32, buf: *mut u16, max: i32) -> u32 {
    let c = ctl(dlg, id);
    if c == 0 {
        if !buf.is_null() && max > 0 {
            // SAFETY: the caller's buffer.
            unsafe { buf.write(0) };
        }
        return 0;
    }
    // SAFETY: forwarded.
    unsafe { window::GetWindowTextW(c, buf, max) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemTextA(dlg: usize, id: i32, buf: *mut u8, max: i32) -> u32 {
    let c = ctl(dlg, id);
    if c == 0 {
        if !buf.is_null() && max > 0 {
            // SAFETY: the caller's buffer.
            unsafe { buf.write(0) };
        }
        return 0;
    }
    // SAFETY: forwarded.
    unsafe { window::GetWindowTextA(c, buf, max) as u32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDlgItemInt(dlg: usize, id: i32, value: u32, signed: i32) -> i32 {
    let neg = signed != 0 && (value as i32) < 0;
    let mut v = if neg { (value as i32).unsigned_abs() } else { value };
    let mut digits = Vec::new();
    loop {
        digits.push(u16::from(b'0') + (v % 10) as u16);
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if neg {
        digits.push(u16::from(b'-'));
    }
    let w: Vec<u16> = digits.iter().rev().copied().chain(core::iter::once(0)).collect();
    // SAFETY: a terminated string.
    unsafe { SetDlgItemTextW(dlg, id, w.as_ptr()) }
}

/// GetDlgItemInt's reading of a text: (value, whether all of it was a
/// number of the type).
pub fn parse_int(t: &[u16], signed: bool) -> (u32, bool) {
    let mut i = 0;
    while t.get(i) == Some(&u16::from(b' ')) {
        i += 1;
    }
    let neg = signed && t.get(i) == Some(&u16::from(b'-'));
    if neg {
        i += 1;
    }
    let digit = |c: Option<&u16>| c.filter(|&&c| (0x30..=0x39).contains(&c)).map(|&c| u64::from(c - 0x30));
    if digit(t.get(i)).is_none() {
        return (0, false);
    }
    let limit: u64 = if !signed {
        u64::from(u32::MAX)
    } else if neg {
        1 << 31
    } else {
        (1 << 31) - 1
    };
    let mut v = 0u64;
    while let Some(d) = digit(t.get(i)) {
        v = v * 10 + d;
        if v > limit {
            return (0, false);
        }
        i += 1;
    }
    let value = if neg { (v as i64).wrapping_neg() as u32 } else { v as u32 };
    // (-2147483648 is given, but as not translated: measured.)
    (value, i == t.len() && !(neg && v == 1 << 31))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemInt(dlg: usize, id: i32, translated: *mut i32, signed: i32) -> u32 {
    let c = ctl(dlg, id);
    let (v, ok) = if c == 0 {
        (0, false)
    } else {
        let mut buf = [0u16; 64];
        // SAFETY: a valid buffer.
        let n = unsafe { window::GetWindowTextW(c, buf.as_mut_ptr(), 64) }.max(0) as usize;
        parse_int(&buf[..n], signed != 0)
    };
    if !translated.is_null() {
        // SAFETY: the caller's BOOL.
        unsafe { translated.write(i32::from(ok)) };
    }
    v
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckDlgButton(dlg: usize, id: i32, check: u32) -> i32 {
    let c = ctl(dlg, id);
    if c == 0 {
        return 0;
    }
    send(c, BM_SETCHECK, check as usize, 0);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDlgButtonChecked(dlg: usize, id: i32) -> u32 {
    let c = ctl(dlg, id);
    if c == 0 { 0 } else { send(c, BM_GETCHECK, 0, 0) as u32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckRadioButton(dlg: usize, first: i32, last: i32, check: i32) -> i32 {
    if first <= last {
        for id in first..=last {
            let c = item(dlg, id as u32);
            if c != 0 {
                send(c, BM_SETCHECK, usize::from(id == check), 0);
            }
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendDlgItemMessageW(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    let c = ctl(dlg, id);
    // SAFETY: forwarded.
    if c == 0 { 0 } else { unsafe { crate::message::SendMessageW(c, msg, wp, lp) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendDlgItemMessageA(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    let c = ctl(dlg, id);
    // SAFETY: forwarded.
    if c == 0 { 0 } else { unsafe { crate::message::SendMessageA(c, msg, wp, lp) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapDialogRect(dlg: usize, r: *mut [i32; 4]) -> i32 {
    if !window::exists(dlg) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let Some(d) = get(dlg) else {
        set_error(ERROR_WINDOW_NOT_DIALOG);
        return 0;
    };
    if r.is_null() {
        return 0;
    }
    let (ux, uy) = d.units;
    // SAFETY: the caller's RECT.
    unsafe {
        let v = r.read_unaligned();
        r.write_unaligned([mul_div(v[0], ux, 4), mul_div(v[1], uy, 8), mul_div(v[2], ux, 4), mul_div(v[3], uy, 8)]);
    }
    1
}

// ------------------------------------------------------------ UI state ----

static UI: Lock<Vec<(usize, u32)>> = Lock::new(Vec::new());

/// A window's UI state (UISF_HIDEFOCUS, UISF_HIDEACCEL): its own, else its
/// parent's (a new child starts with its parent's: measured, dlgkeys.c).
pub fn ui_state(h: usize) -> u32 {
    let mut w = h;
    for _ in 0..64 {
        if let Some(v) = UI.with(|t| t.iter().find(|e| e.0 == w).map(|e| e.1)) {
            return v;
        }
        match query(w) {
            Some(i) if i.style & WS_CHILD != 0 && i.parent != 0 => w = i.parent as usize,
            _ => break,
        }
    }
    0
}

fn set_ui_state(h: usize, v: u32) {
    UI.with(|t| match t.iter_mut().find(|e| e.0 == h) {
        Some(e) => e.1 = v,
        None => t.push((h, v)),
    });
}

fn apply(old: u32, action: u32, flags: u32) -> u32 {
    match action {
        UIS_SET => old | flags,
        UIS_CLEAR => old & !flags,
        _ => old,
    }
}

/// DefWindowProc's WM_CHANGEUISTATE (a child passes it to its parent; a
/// top-level window whose state changes sends itself WM_UPDATEUISTATE;
/// UIS_INITIALIZE sets both flags, as Windows does when the last input
/// was not from the keyboard), WM_UPDATEUISTATE (the window's state, then
/// each child's) and WM_QUERYUISTATE.
pub fn def_ui(h: usize, msg: u32, wp: usize) -> isize {
    let action = (wp & 0xFFFF) as u32;
    let mut flags = ((wp >> 16) & 0xFFFF) as u32;
    match msg {
        WM_QUERYUISTATE => ui_state(h) as isize,
        WM_CHANGEUISTATE => {
            if !(UIS_SET..=UIS_INITIALIZE).contains(&action) || flags & !7 != 0 {
                return 0;
            }
            let Some(i) = query(h) else { return 0 };
            if i.style & WS_CHILD != 0 && i.parent != 0 {
                // (Not passed on when it would change nothing here.)
                let old = ui_state(h);
                if action == UIS_INITIALIZE || apply(old, action, flags) != old {
                    send(i.parent as usize, WM_CHANGEUISTATE, wp, 0);
                }
                return 0;
            }
            let mut act = action;
            if act == UIS_INITIALIZE {
                act = UIS_SET;
                if flags == 0 {
                    flags = UISF_HIDEFOCUS | UISF_HIDEACCEL;
                }
            }
            let old = ui_state(h);
            if apply(old, act, flags) != old {
                send(h, WM_UPDATEUISTATE, makewparam(act, flags), 0);
            }
            0
        }
        WM_UPDATEUISTATE => {
            set_ui_state(h, apply(ui_state(h), action, flags & 7));
            for c in kids(h) {
                send(c, WM_UPDATEUISTATE, wp, 0);
            }
            0
        }
        _ => 0,
    }
}
