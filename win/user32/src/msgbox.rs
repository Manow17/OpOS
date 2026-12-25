//! Message boxes: MessageBox, MessageBoxEx and MessageBoxIndirect (ANSI
//! and Unicode), made as a dialog template in memory and run by
//! DialogBoxIndirectParam; and MessageBeep.
//!
//! What was measured on Windows 11 (a probe, then win/tests/c/msgbox.c):
//!
//! * The box: a #32770 dialog, style WS_POPUP | WS_VISIBLE |
//!   WS_CLIPSIBLINGS | WS_CAPTION | WS_SYSMENU | DS_ABSALIGN | DS_3DLOOK |
//!   DS_SETFONT | DS_MODALFRAME | DS_NOIDLEMSG (0x94C801C5), extended
//!   style WS_EX_CONTROLPARENT | WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME;
//!   MB_TOPMOST adds WS_EX_TOPMOST, MB_SETFOREGROUND DS_SETFOREGROUND,
//!   MB_SYSTEMMODAL DS_SYSMODAL and DS_SETFOREGROUND without
//!   DS_MODALFRAME (topmost), MB_RIGHT WS_EX_RIGHT (and SS_RIGHT,
//!   WS_EX_RIGHT on the text). The font is the message font (a template's
//!   0x7FFF points). The caption is "Error" when none is given; the owner
//!   is disabled while the box is up.
//! * Its controls, in order: the buttons (BUTTON, the first WS_GROUP,
//!   all WS_TABSTOP, the default one BS_DEFPUSHBUTTON), the icon (STATIC
//!   id 20, SS_ICON | WS_GROUP, 32 by 32) if there is one, the text
//!   (STATIC id 0xFFFF, SS_EDITCONTROL | SS_NOPREFIX | WS_GROUP). The
//!   button sets, ids and texts: MB_OK "OK" (id IDCANCEL, so that Escape
//!   and the close button answer; it returns IDOK), MB_OKCANCEL OK 1 and
//!   Cancel 2, MB_ABORTRETRYIGNORE "&Abort" 3, "&Retry" 4, "&Ignore" 5,
//!   MB_YESNOCANCEL "&Yes" 6, "&No" 7, Cancel 2, MB_YESNO Yes, No,
//!   MB_RETRYCANCEL Retry 4, Cancel 2, MB_CANCELTRYCONTINUE Cancel 2,
//!   "&Try Again" 10, "&Continue" 11; MB_HELP adds "Help" 9, which sends
//!   WM_HELP to the owner (HELPINFO_WINDOW) and does not close the box.
//!   Another set is ERROR_INVALID_MSGBOX_STYLE (0).
//! * MB_DEFBUTTON1-4 pick the default button (and the focus) by position,
//!   the Help button counting; past the last, the first. DM_GETDEFID gives
//!   its id (IDOK for MB_OK).
//! * Escape, the close button and WM_CLOSE answer IDCANCEL only when there
//!   is a Cancel button (or the box is MB_OK, which answers IDOK); MB_YESNO
//!   and MB_ABORTRETRYIGNORE ignore them. Other commands are ignored.
//! * Icons: MB_ICONHAND, MB_ICONQUESTION, MB_ICONEXCLAMATION and
//!   MB_ICONASTERISK (the system's icons, which OpOS draws itself);
//!   MB_USERICON (MessageBoxIndirect) the program's; other values none.
//! * An owner that is not a window: 0, ERROR_INVALID_WINDOW_HANDLE.
//!   MB_TASKMODAL without an owner disables the thread's other top-level
//!   windows while the box is up.
//!
//! The box is laid out in pixels from the text (DrawText) and the
//! buttons (50 by 14 dialog units): Windows 11's margins. For the sets
//! without Cancel (MB_YESNO, MB_ABORTRETRYIGNORE) the system menu's Close
//! is grayed. A box makes the sound of its icon as it appears, the default
//! one without a system icon (not measured: the tests do not listen). The
//! shell plays it (NtUserShell's SH_SOUND).

use crate::controls::{self, draw};
use crate::dialog::{self, IDCANCEL, IDOK};
use crate::sys::*;
use crate::window;
use alloc::vec;
use alloc::vec::Vec;

const MB_TYPEMASK: u32 = 0xF;
const MB_ICONMASK: u32 = 0xF0;
const MB_DEFMASK: u32 = 0xF00;
const MB_MODEMASK: u32 = 0x3000;
const MB_USERICON: u32 = 0x80;
const MB_SYSTEMMODAL: u32 = 0x1000;
const MB_TASKMODAL: u32 = 0x2000;
const MB_HELP: u32 = 0x4000;
const MB_SETFOREGROUND: u32 = 0x1_0000;
const MB_TOPMOST: u32 = 0x4_0000;
const MB_RIGHT: u32 = 0x8_0000;

const IDHELP: u32 = 9;
const ID_ICON: u16 = 20;
const ID_TEXT: u16 = 0xFFFF;

const WS_POPUP: u32 = 0x8000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_GROUP: u32 = 0x0002_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_RIGHT: u32 = 0x1000;
const BS_DEFPUSHBUTTON: u32 = 1;
const SS_RIGHT: u32 = 2;
const SS_ICON: u32 = 3;
const SS_NOPREFIX: u32 = 0x80;
const SS_EDITCONTROL: u32 = 0x2000;

const WM_HELP: u32 = 0x0053;
const WM_ERASEBKGND: u32 = 0x0014;
const STM_SETICON: u32 = 0x0170;
const DT_WORDBREAK: u32 = 0x10;
const DT_EXPANDTABS: u32 = 0x40;
const DT_CALCRECT: u32 = 0x400;
const DT_NOPREFIX: u32 = 0x800;
const DT_EDITCONTROL: u32 = 0x2000;
const COLOR_WINDOW: i32 = 5;
const COLOR_WINDOWTEXT: i32 = 8;
const COLOR_BTNFACE: i32 = 15;
const ERROR_INVALID_MSGBOX_STYLE: u32 = 1438;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, hwnd: usize, a: usize, b: usize, out: usize) -> i32;
}

/// Windows 11's margins (pixels at 96 DPI, measured with its message
/// font).
const TEXT_LEFT: i32 = 11;
const TEXT_TOP: i32 = 23;
const TEXT_RIGHT: i32 = 29;
const ICON_LEFT: i32 = 21;
const ICON_SIZE: i32 = 32;
const ICON_GAP: i32 = 9;
const BUTTONS_LEFT: i32 = 27;
const BUTTONS_RIGHT: i32 = 15;
const BUTTON_GAP: i32 = 8;
const BUTTONS_BELOW_TEXT: i32 = 30;
const BOTTOM: i32 = 10;

/// What a message box shows and answers.
struct Run {
    owner: usize,
    style: u32,
    text: Vec<u16>,
    /// (id, text) of each button, in order.
    buttons: Vec<(u32, &'static str)>,
    default: usize,
    icon: usize,
    help_id: usize,
    callback: usize,
}

/// The buttons of a set (None: no such set).
fn buttons(kind: u32) -> Option<&'static [(u32, &'static str)]> {
    Some(match kind {
        0 => &[(IDCANCEL, "OK")],
        1 => &[(IDOK, "OK"), (IDCANCEL, "Cancel")],
        2 => &[(3, "&Abort"), (4, "&Retry"), (5, "&Ignore")],
        3 => &[(6, "&Yes"), (7, "&No"), (IDCANCEL, "Cancel")],
        4 => &[(6, "&Yes"), (7, "&No")],
        5 => &[(4, "&Retry"), (IDCANCEL, "Cancel")],
        6 => &[(IDCANCEL, "Cancel"), (10, "&Try Again"), (11, "&Continue")],
        _ => return None,
    })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A dialog template being written (WORDs; items start on DWORDs).
struct Tpl(Vec<u16>);

impl Tpl {
    fn word(&mut self, v: u16) {
        self.0.push(v);
    }
    fn dword(&mut self, v: u32) {
        self.0.push(v as u16);
        self.0.push((v >> 16) as u16);
    }
    fn text(&mut self, s: &[u16]) {
        self.0.extend_from_slice(s);
        self.0.push(0);
    }
    fn item(&mut self, style: u32, ex: u32, id: u16, class: u16, text: &[u16]) {
        if self.0.len() % 2 != 0 {
            self.0.push(0);
        }
        self.dword(style);
        self.dword(ex);
        for _ in 0..4 {
            self.word(0);
        }
        self.word(id);
        self.word(0xFFFF);
        self.word(class);
        self.text(text);
        self.word(0);
    }
    /// The template in DWORD-aligned memory.
    fn finish(&self) -> Vec<u32> {
        let mut v = vec![0u32; self.0.len().div_ceil(2)];
        for (i, w) in self.0.iter().enumerate() {
            v[i / 2] |= u32::from(*w) << (16 * (i % 2));
        }
        v
    }
}

/// The box's template.
fn template(r: &Run, caption: &[u16]) -> Vec<u32> {
    let mut style = WS_POPUP | WS_VISIBLE | WS_CAPTION | WS_SYSMENU | dialog::DS_ABSALIGN | dialog::DS_SETFONT | dialog::DS_NOIDLEMSG;
    if r.style & MB_MODEMASK == MB_SYSTEMMODAL {
        style |= dialog::DS_SYSMODAL | dialog::DS_SETFOREGROUND;
    } else {
        style |= dialog::DS_MODALFRAME;
    }
    if r.style & MB_SETFOREGROUND != 0 {
        style |= dialog::DS_SETFOREGROUND;
    }
    let mut ex = 0;
    if r.style & MB_TOPMOST != 0 {
        ex |= WS_EX_TOPMOST;
    }
    if r.style & MB_RIGHT != 0 {
        ex |= WS_EX_RIGHT;
    }
    let mut t = Tpl(Vec::new());
    t.dword(style);
    t.dword(ex);
    t.word((r.buttons.len() + usize::from(r.icon != 0) + 1) as u16);
    for _ in 0..4 {
        t.word(0);
    }
    t.word(0); // no menu
    t.word(0); // the dialog class
    t.text(caption);
    t.word(0x7FFF); // the message font (nothing follows it)
    for (i, &(id, text)) in r.buttons.iter().enumerate() {
        let mut s = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
        if i == 0 {
            s |= WS_GROUP;
        }
        if i == r.default {
            s |= BS_DEFPUSHBUTTON;
        }
        t.item(s, 0, id as u16, 0x80, &wide(text));
    }
    if r.icon != 0 {
        t.item(WS_CHILD | WS_VISIBLE | WS_GROUP | SS_ICON, 0, ID_ICON, 0x82, &[]);
    }
    let (align, tex) = if r.style & MB_RIGHT != 0 { (SS_RIGHT, WS_EX_RIGHT) } else { (0, 0) };
    t.item(WS_CHILD | WS_VISIBLE | WS_GROUP | SS_EDITCONTROL | SS_NOPREFIX | align, tex, ID_TEXT, 0x82, &r.text);
    t.finish()
}

#[repr(C)]
struct HelpInfo {
    size: u32,
    context_type: i32,
    ctrl_id: i32,
    item: usize,
    context_id: usize,
    pos: [i32; 2],
}

/// The Help button: WM_HELP to the owner, or MessageBoxIndirect's
/// callback.
fn help(h: usize, r: &Run) {
    let mut pos = [0i32; 2];
    // SAFETY: a valid point.
    unsafe { crate::cursor::GetCursorPos(&mut pos) };
    let hi = HelpInfo {
        size: core::mem::size_of::<HelpInfo>() as u32,
        context_type: 1, // HELPINFO_WINDOW
        ctrl_id: IDHELP as i32,
        item: h,
        context_id: r.help_id,
        pos,
    };
    if r.callback != 0 {
        // SAFETY: MSGBOXPARAMS's callback, with a HELPINFO.
        unsafe { core::mem::transmute::<usize, unsafe extern "system" fn(*const HelpInfo)>(r.callback)(&hi) };
    } else if r.owner != 0 {
        window::send(r.owner, WM_HELP, 0, &hi as *const HelpInfo as isize, false);
    }
}

/// Places the box and its controls in pixels.
fn layout(h: usize, r: &Run) {
    let font = dialog::font_of(h);
    let (ux, uy) = dialog::units_of(font);
    let (bw, bh) = (dialog::mul_div(50, ux, 4), dialog::mul_div(14, uy, 8));
    let wa = crate::shell::work_area();
    let icon = r.icon != 0;
    let text_x = if icon { ICON_LEFT + ICON_SIZE + ICON_GAP } else { TEXT_LEFT };
    let max_w = ((wa[2] - wa[0]) * 5 / 8 - text_x - TEXT_RIGHT).max(100);
    let mut rc = [0, 0, max_w, 0];
    let dc = crate::paint::GetDC(h);
    // SAFETY: our DC, the text's units and a rectangle.
    unsafe {
        let old = draw::SelectObject(dc, draw::font_or_system(font));
        crate::text::DrawTextW(dc, r.text.as_ptr(), r.text.len() as i32, rc.as_mut_ptr() as *mut crate::text::Rect, DT_CALCRECT | DT_WORDBREAK | DT_EXPANDTABS | DT_NOPREFIX | DT_EDITCONTROL);
        draw::SelectObject(dc, old);
    }
    crate::paint::ReleaseDC(h, dc);
    let (tw, th) = (rc[2] - rc[0], rc[3] - rc[1]);
    let text_y = if icon && th < ICON_SIZE { TEXT_TOP + (ICON_SIZE - th) / 2 + 2 } else { TEXT_TOP };
    let bottom = if icon { (text_y + th).max(TEXT_TOP + ICON_SIZE) + 3 } else { text_y + th };
    let buttons_y = bottom + BUTTONS_BELOW_TEXT;
    let n = r.buttons.len() as i32;
    let row = n * bw + (n - 1) * BUTTON_GAP;
    let cw = (text_x + tw + TEXT_RIGHT).max(BUTTONS_LEFT + row + BUTTONS_RIGHT);
    let ch = buttons_y + bh + BOTTOM;
    let Some(i) = query(h) else { return };
    let mut wr = [0, 0, cw, ch];
    // SAFETY: a valid rectangle.
    unsafe { window::AdjustWindowRectEx(&mut wr, i.style, 0, i.ex_style) };
    let (w, ht) = (wr[2] - wr[0], wr[3] - wr[1]);
    let x = wa[0] + (wa[2] - wa[0] - w) / 2;
    let y = wa[1] + (wa[3] - wa[1] - ht) / 2;
    window::set_pos(h, 0, x, y, w, ht, window::SWP_NOZORDER | window::SWP_NOACTIVATE);
    let mut bx = cw - BUTTONS_RIGHT - row;
    for &(id, _) in &r.buttons {
        let b = window::relation(h, opos_winabi::user::REL_DLG_ITEM, id as usize);
        window::MoveWindow(b, bx, buttons_y, bw, bh, 0);
        bx += bw + BUTTON_GAP;
    }
    if icon {
        let s = window::relation(h, opos_winabi::user::REL_DLG_ITEM, usize::from(ID_ICON));
        controls::send(s, STM_SETICON, r.icon, 0);
        window::MoveWindow(s, ICON_LEFT, TEXT_TOP, ICON_SIZE, ICON_SIZE, 0);
    }
    let t = window::relation(h, opos_winabi::user::REL_DLG_ITEM, usize::from(ID_TEXT));
    window::MoveWindow(t, text_x, text_y, tw, th, 0);
}

/// The sound of a box's icon: the default one (0) for the program's own
/// icon or none.
fn sound_of(style: u32) -> u32 {
    match style & MB_ICONMASK {
        kind @ (0x10 | 0x20 | 0x30 | 0x40) => kind,
        _ => 0,
    }
}

/// The box's dialog procedure.
unsafe extern "system" fn proc_(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        dialog::WM_INITDIALOG => {
            window::SetWindowLongPtrW(h, dialog::DWLP_USER, lp);
            // SAFETY: the Run `show` passed, alive while the box is up.
            let r = unsafe { &*(lp as *const Run) };
            layout(h, r);
            let (id, _) = r.buttons[r.default];
            dialog::set_def_id_quietly(h, if r.style & MB_TYPEMASK == 0 { IDOK } else { id });
            let b = window::relation(h, opos_winabi::user::REL_DLG_ITEM, id as usize);
            crate::focus::set_focus(b);
            if r.style & MB_TYPEMASK != 0 && !r.buttons.iter().any(|b| b.0 == IDCANCEL) {
                let m = crate::menu::bar::GetSystemMenu(h, 0);
                if m != 0 {
                    crate::menu::EnableMenuItem(m, 0xF060, crate::menu::MF_GRAYED); // SC_CLOSE, by command
                }
            }
            MessageBeep(sound_of(r.style));
            0
        }
        controls::WM_COMMAND => {
            let p = window::GetWindowLongPtrW(h, dialog::DWLP_USER);
            if p == 0 {
                return 0;
            }
            // SAFETY: as above.
            let r = unsafe { &*(p as *const Run) };
            let id = (wp & 0xFFFF) as u32;
            if id == IDHELP && r.style & MB_HELP != 0 {
                help(h, r);
            } else if r.style & MB_TYPEMASK == 0 {
                if id == IDOK || id == IDCANCEL {
                    dialog::EndDialog(h, IDOK as isize);
                }
            } else if r.buttons.iter().any(|b| b.0 == id && id != IDHELP) {
                dialog::EndDialog(h, id as isize);
            }
            1
        }
        controls::WM_CTLCOLORSTATIC => {
            // SAFETY: the message's DC.
            unsafe {
                draw::SetTextColor(wp, crate::paint::GetSysColor(COLOR_WINDOWTEXT));
                draw::SetBkColor(wp, crate::paint::GetSysColor(COLOR_WINDOW));
            }
            crate::paint::GetSysColorBrush(COLOR_WINDOW) as isize
        }
        WM_ERASEBKGND => {
            // The text on the window colour, the buttons on a strip of
            // the button face.
            let mut c = [0i32; 4];
            // SAFETY: valid rectangles, the message's DC.
            unsafe {
                window::GetClientRect(h, &mut c);
                // The first button's top, less a margin.
                let top = query(window::GetWindow(h, 5)).zip(query(h)).map(|(b, d)| b.window[1] - d.client[1]);
                let strip = top.map_or(c[3], |t| t - 11);
                crate::paint::FillRect(wp, &[c[0], c[1], c[2], strip], crate::paint::GetSysColorBrush(COLOR_WINDOW));
                crate::paint::FillRect(wp, &[c[0], strip, c[2], c[3]], crate::paint::GetSysColorBrush(COLOR_BTNFACE));
            }
            window::SetWindowLongPtrW(h, dialog::DWLP_MSGRESULT, 1);
            1
        }
        _ => 0,
    }
}

/// MessageBoxIndirect's fields, as wide strings.
struct Params {
    owner: usize,
    text: Option<Vec<u16>>,
    caption: Option<Vec<u16>>,
    style: u32,
    icon: usize,
    help_id: usize,
    callback: usize,
}

/// Shows a message box; its answer, or 0.
fn show(p: Params) -> i32 {
    if p.owner != 0 && !window::exists(p.owner) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let Some(set) = buttons(p.style & MB_TYPEMASK) else {
        set_error(ERROR_INVALID_MSGBOX_STYLE);
        return 0;
    };
    let mut list: Vec<(u32, &'static str)> = set.to_vec();
    if p.style & MB_HELP != 0 {
        list.push((IDHELP, "Help"));
    }
    let default = ((p.style & MB_DEFMASK) >> 8) as usize;
    let default = if default < list.len() { default } else { 0 };
    let icon = match p.style & MB_ICONMASK {
        0x10 | 0x20 | 0x30 | 0x40 => {
            let id = [32513usize, 32514, 32515, 32516][((p.style & MB_ICONMASK) >> 4) as usize - 1];
            // SAFETY: a system icon's number.
            unsafe { crate::icon::LoadIconW(0, id as *const u16) }
        }
        MB_USERICON => p.icon,
        _ => 0,
    };
    let run = Run { owner: p.owner, style: p.style, text: p.text.unwrap_or_default(), buttons: list, default, icon, help_id: p.help_id, callback: p.callback };
    let caption = p.caption.unwrap_or_else(|| wide("Error"));
    let tpl = template(&run, &caption);
    // MB_TASKMODAL without an owner: the thread's windows are disabled.
    let mut disabled = Vec::new();
    if p.owner == 0 && p.style & MB_MODEMASK == MB_TASKMODAL {
        for w in window::list(0, current_tid(), false) {
            if window::IsWindowEnabled(w) != 0 && query(w).is_some_and(|i| i.style & WS_VISIBLE != 0) {
                window::EnableWindow(w, 0);
                disabled.push(w);
            }
        }
    }
    // SAFETY: a valid template; `run` outlives the box.
    let r = unsafe { dialog::DialogBoxIndirectParamW(crate::module(), tpl.as_ptr() as usize, p.owner, proc_ as crate::procs::WndProc as usize, &run as *const Run as isize) };
    for w in disabled {
        if window::exists(w) {
            window::EnableWindow(w, 1);
        }
    }
    if r < 0 { 0 } else { r as i32 }
}

/// A string argument: None for null; a resource string for a number.
///
/// # Safety
/// `p` is null, a number below 0x10000, or a terminated string of the kind
/// `ansi` says.
unsafe fn string(p: usize, ansi: bool, instance: usize) -> Option<Vec<u16>> {
    if p == 0 {
        return None;
    }
    if p < 0x10000 {
        let mut ptr: *const u16 = core::ptr::null();
        // SAFETY: LoadStringW with size 0 gives a pointer to the string.
        let n = unsafe { crate::LoadStringW(instance, p as u32, &mut ptr as *mut *const u16 as *mut u16, 0) };
        if n <= 0 || ptr.is_null() {
            return Some(Vec::new());
        }
        // SAFETY: `n` units of the module's string table.
        return Some(unsafe { core::slice::from_raw_parts(ptr, n as usize) }.to_vec());
    }
    // SAFETY: as documented.
    Some(unsafe { if ansi { to_wide(bytes_z(p as *const u8)) } else { wide_z(p as *const u16).to_vec() } })
}

/// # Safety
/// `text` and `caption` are null or terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxW(owner: usize, text: *const u16, caption: *const u16, style: u32) -> i32 {
    // SAFETY: as documented.
    let (t, c) = unsafe { (string(text as usize, false, 0), string(caption as usize, false, 0)) };
    show(Params { owner, text: t, caption: c, style, icon: 0, help_id: 0, callback: 0 })
}

/// # Safety
/// `text` and `caption` are null or terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxA(owner: usize, text: *const u8, caption: *const u8, style: u32) -> i32 {
    // SAFETY: as documented.
    let (t, c) = unsafe { (string(text as usize, true, 0), string(caption as usize, true, 0)) };
    show(Params { owner, text: t, caption: c, style, icon: 0, help_id: 0, callback: 0 })
}

/// # Safety
/// As MessageBoxW (the language is not used).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxExW(owner: usize, text: *const u16, caption: *const u16, style: u32, _lang: u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { MessageBoxW(owner, text, caption, style) }
}

/// # Safety
/// As MessageBoxA (the language is not used).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxExA(owner: usize, text: *const u8, caption: *const u8, style: u32, _lang: u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { MessageBoxA(owner, text, caption, style) }
}

/// MSGBOXPARAMS (A and W share the layout).
#[repr(C)]
pub struct MsgBoxParams {
    size: u32,
    owner: usize,
    instance: usize,
    text: usize,
    caption: usize,
    style: u32,
    icon: usize,
    help_id: usize,
    callback: usize,
    language: u32,
}

unsafe fn indirect(p: *const MsgBoxParams, ansi: bool) -> i32 {
    if p.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    let m = unsafe { &*p };
    // SAFETY: its strings.
    let (t, c) = unsafe { (string(m.text, ansi, m.instance), string(m.caption, ansi, m.instance)) };
    let icon = if m.style & MB_ICONMASK == MB_USERICON && m.icon != 0 {
        // SAFETY: a name or a number of the program's.
        unsafe { if ansi { crate::icon::LoadIconA(m.instance, m.icon as *const u8) } else { crate::icon::LoadIconW(m.instance, m.icon as *const u16) } }
    } else {
        0
    };
    show(Params { owner: m.owner, text: t, caption: c, style: m.style, icon, help_id: m.help_id, callback: m.callback })
}

/// # Safety
/// `p` is null or a valid MSGBOXPARAMSW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxIndirectW(p: *const MsgBoxParams) -> i32 {
    // SAFETY: forwarded.
    unsafe { indirect(p, false) }
}

/// # Safety
/// `p` is null or a valid MSGBOXPARAMSA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxIndirectA(p: *const MsgBoxParams) -> i32 {
    // SAFETY: forwarded.
    unsafe { indirect(p, true) }
}

/// MessageBeep: the kernel posts `kind` to the shell, which plays its
/// sound, so this returns at once. It succeeds whatever the kernel says (a
/// desktop without a shell is silent, as Windows is without a sound card)
/// and leaves the last error alone.
#[unsafe(no_mangle)]
pub extern "system" fn MessageBeep(kind: u32) -> i32 {
    let mut out = 0u64;
    // SAFETY: the kernel checks the arguments; `out` is a valid u64.
    unsafe { NtUserShell(opos_winabi::user::SH_SOUND as usize, 0, kind as usize, 0, &mut out as *mut u64 as usize) };
    1
}
