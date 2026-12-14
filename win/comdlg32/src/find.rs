//! FindText and ReplaceText (ANSI and Unicode): modeless dialogs that
//! tell their owner what to do with the registered message FINDMSGSTRING
//! ("commdlg_FindReplace"), its lParam the caller's FINDREPLACE.
//!
//! Measured on Windows 11 (a probe, then win/tests/c/cdlgfind.c):
//!
//! * The dialogs: "Find" and "Replace", style WS_POPUP | WS_VISIBLE |
//!   WS_CLIPSIBLINGS | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME |
//!   DS_SETFONT | DS_3DLOOK, owned by hwndOwner, the focus in the "Find
//!   what" box (edt1). Their controls, every one WS_EX_NOPARENTNOTIFY:
//!   "Fi&nd what:" (a static, id -1), edt1, in Replace "Re&place with:"
//!   and edt2, "Match &whole word only" (chx1), "Match &case" (chx2), a
//!   hidden and disabled "W&rap around" (chx3), in Find the "Direction"
//!   group (grp1) with "&Up" (rad1) and "&Down" (rad2), "&Find Next"
//!   (IDOK, the default), in Replace "&Replace" (psh1) and "Replace &All"
//!   (psh2), Cancel, a hidden and disabled "&Help" (pshHelp, shown with
//!   FR_SHOWHELP) and a hidden static (stc1). FR_HIDE* hide and disable a
//!   control, FR_NO* disable it (the Direction group box is only hidden,
//!   by FR_HIDEUPDOWN); the checked direction has WS_TABSTOP.
//! * Find Next, Replace and Replace All are enabled while edt1 holds text.
//! * Flags change only when a button is pressed: FR_FINDNEXT, FR_REPLACE
//!   or FR_REPLACEALL (the others of the three cleared), FR_WHOLEWORD and
//!   FR_MATCHCASE as checked, FR_DOWN as the Down button is (Replace:
//!   always set); lpstrFindWhat and lpstrReplaceWith get the boxes' text
//!   then too. Cancel and the close button send FR_DIALOGTERM (the three
//!   cleared) and the dialog goes.
//!   A button never clears FR_DIALOGTERM: a FINDREPLACE used again after
//!   its dialog was closed reports it with every button.
//! * Errors, in this order: lStructSize not sizeof(FINDREPLACE):
//!   CDERR_STRUCTSIZE; hwndOwner not a window: CDERR_DIALOGFAILURE;
//!   lpstrFindWhat NULL or wFindWhatLen 0: FRERR_BUFFERLENGTHZERO;
//!   FR_ENABLEHOOK without a hook: CDERR_NOHOOK. ReplaceText takes a
//!   wReplaceWithLen of 0.
//!
//! A hook (FR_ENABLEHOOK) is asked about every message first, as the
//! old file dialog's is (WM_INITDIALOG's lParam the FINDREPLACE).
//! FR_ENABLETEMPLATE's own templates are not used.

use crate::sys::*;
use crate::tpl::{self, Tpl};
use alloc::boxed::Box;
use alloc::vec::Vec;

const FR_DOWN: u32 = 0x1;
const FR_WHOLEWORD: u32 = 0x2;
const FR_MATCHCASE: u32 = 0x4;
const FR_FINDNEXT: u32 = 0x8;
const FR_REPLACE: u32 = 0x10;
const FR_REPLACEALL: u32 = 0x20;
const FR_DIALOGTERM: u32 = 0x40;
const FR_SHOWHELP: u32 = 0x80;
const FR_ENABLEHOOK: u32 = 0x100;
const FR_NOUPDOWN: u32 = 0x400;
const FR_NOMATCHCASE: u32 = 0x800;
const FR_NOWHOLEWORD: u32 = 0x1000;
const FR_HIDEUPDOWN: u32 = 0x4000;
const FR_HIDEMATCHCASE: u32 = 0x8000;
const FR_HIDEWHOLEWORD: u32 = 0x1_0000;

const FRERR_BUFFERLENGTHZERO: u32 = 0x4001;

const EDT1: i32 = 0x480;
const EDT2: i32 = 0x481;
const CHX1: i32 = 0x410;
const CHX2: i32 = 0x411;
const CHX3: i32 = 0x412;
const RAD1: i32 = 0x420;
const RAD2: i32 = 0x421;
const GRP1: i32 = 0x430;
const STC1: i32 = 0x440;
const PSH1: i32 = 0x400;
const PSH2: i32 = 0x401;
const PSH_HELP: i32 = 0x40E;

/// FINDREPLACE (A and W: the same layout).
#[repr(C)]
pub struct FindReplace {
    pub size: u32,
    pub owner: usize,
    pub instance: usize,
    pub flags: u32,
    pub find_what: usize,
    pub replace_with: usize,
    pub find_len: u16,
    pub replace_len: u16,
    pub cust_data: isize,
    pub hook: usize,
    pub template_name: usize,
}

struct Find {
    fr: *mut FindReplace,
    ansi: bool,
    replace: bool,
    hook: Option<DlgProc>,
    msg: u32,
    /// While CreateDialogIndirectParam runs: set once WM_INITDIALOG has
    /// handed the state to the dialog, which frees it when it goes (a hook
    /// may destroy the dialog before CreateDialogIndirectParam returns).
    taken: *mut bool,
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The dialog's template, laid out as Windows's (dialog units of "MS
/// Shell Dlg" 8, which OpOS draws with Op Sans).
fn template(replace: bool, flags: u32, has_text: bool) -> Vec<u32> {
    const NPN: u32 = tpl::WS_EX_NOPARENTNOTIFY;
    let vis = tpl::WS_VISIBLE;
    let hidden = tpl::WS_DISABLED;
    let style = tpl::WS_POPUP | vis | tpl::WS_CLIPSIBLINGS | tpl::WS_CAPTION | tpl::WS_SYSMENU | tpl::DS_MODALFRAME | tpl::DS_3DLOOK | tpl::DS_SETFONT;
    let (cx, cy) = if replace { (230, 94) } else { (236, 74) };
    let mut t = Tpl::new(style, 0, cx, cy, &w(if replace { "Replace" } else { "Find" }));
    // A check box's or radio button's look by the hide and disable flags.
    let opt = |hide: u32, no: u32| -> u32 {
        if flags & hide != 0 {
            hidden
        } else if flags & no != 0 {
            vis | tpl::WS_DISABLED
        } else {
            vis
        }
    };
    let off = if has_text { 0 } else { tpl::WS_DISABLED };
    t.item(tpl::STATIC, 0xFFFF, &w("Fi&nd what:"), vis | tpl::WS_GROUP, NPN, 4, if replace { 9 } else { 8 }, if replace { 48 } else { 42 }, 8);
    let ex = tpl::WS_GROUP | tpl::WS_TABSTOP | tpl::ES_AUTOHSCROLL | tpl::WS_BORDER | vis;
    if replace {
        t.item(tpl::EDIT, EDT1 as u16, &[], ex, NPN, 54, 7, 114, 12);
        t.item(tpl::STATIC, 0xFFFF, &w("Re&place with:"), vis | tpl::WS_GROUP, NPN, 4, 26, 48, 8);
        t.item(tpl::EDIT, EDT2 as u16, &[], ex, NPN, 54, 24, 114, 12);
        t.item(tpl::BUTTON, CHX1 as u16, &w("Match &whole word only"), opt(FR_HIDEWHOLEWORD, FR_NOWHOLEWORD) | tpl::WS_GROUP | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 46, 104, 12);
        t.item(tpl::BUTTON, CHX2 as u16, &w("Match &case"), opt(FR_HIDEMATCHCASE, FR_NOMATCHCASE) | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 62, 59, 12);
        t.item(tpl::BUTTON, CHX3 as u16, &w("W&rap around"), hidden | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 78, 64, 12);
        t.item(tpl::BUTTON, 1, &w("&Find Next"), vis | off | tpl::WS_GROUP | tpl::WS_TABSTOP | tpl::BS_DEFPUSHBUTTON, NPN, 174, 4, 50, 14);
        t.item(tpl::BUTTON, PSH1 as u16, &w("&Replace"), vis | off | tpl::WS_TABSTOP, NPN, 174, 21, 50, 14);
        t.item(tpl::BUTTON, PSH2 as u16, &w("Replace &All"), vis | off | tpl::WS_TABSTOP, NPN, 174, 38, 50, 14);
        t.item(tpl::BUTTON, 2, &w("Cancel"), vis | tpl::WS_TABSTOP, NPN, 174, 55, 50, 14);
        let help = if flags & FR_SHOWHELP != 0 { vis } else { hidden };
        t.item(tpl::BUTTON, PSH_HELP as u16, &w("&Help"), help | tpl::WS_TABSTOP, NPN, 174, 75, 50, 14);
        t.item(tpl::STATIC, STC1 as u16, &[], tpl::WS_GROUP, NPN, 4, 76, 1, 1);
    } else {
        t.item(tpl::EDIT, EDT1 as u16, &[], ex, NPN, 47, 7, 128, 12);
        t.item(tpl::BUTTON, CHX1 as u16, &w("Match &whole word only"), opt(FR_HIDEWHOLEWORD, FR_NOWHOLEWORD) | tpl::WS_GROUP | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 26, 100, 12);
        t.item(tpl::BUTTON, CHX2 as u16, &w("Match &case"), opt(FR_HIDEMATCHCASE, FR_NOMATCHCASE) | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 42, 64, 12);
        t.item(tpl::BUTTON, CHX3 as u16, &w("W&rap around"), hidden | tpl::WS_TABSTOP | tpl::BS_AUTOCHECKBOX, NPN, 4, 58, 64, 12);
        let ud = opt(FR_HIDEUPDOWN, FR_NOUPDOWN);
        let down = flags & FR_DOWN != 0;
        // The group box is hidden by FR_HIDEUPDOWN, never disabled.
        let gv = if flags & FR_HIDEUPDOWN != 0 { 0 } else { vis };
        t.item(tpl::BUTTON, GRP1 as u16, &w("Direction"), gv | tpl::WS_GROUP | tpl::BS_GROUPBOX, NPN, 107, 26, 68, 28);
        t.item(tpl::BUTTON, RAD1 as u16, &w("&Up"), ud | tpl::WS_GROUP | if down { 0 } else { tpl::WS_TABSTOP } | tpl::BS_AUTORADIOBUTTON, NPN, 111, 38, 25, 12);
        t.item(tpl::BUTTON, RAD2 as u16, &w("&Down"), ud | if down { tpl::WS_TABSTOP } else { 0 } | tpl::BS_AUTORADIOBUTTON, NPN, 138, 38, 35, 12);
        t.item(tpl::BUTTON, 1, &w("&Find Next"), vis | off | tpl::WS_GROUP | tpl::WS_TABSTOP | tpl::BS_DEFPUSHBUTTON, NPN, 182, 5, 50, 14);
        t.item(tpl::BUTTON, 2, &w("Cancel"), vis | tpl::WS_TABSTOP, NPN, 182, 23, 50, 14);
        let help = if flags & FR_SHOWHELP != 0 { vis } else { hidden };
        t.item(tpl::BUTTON, PSH_HELP as u16, &w("&Help"), help | tpl::WS_TABSTOP, NPN, 182, 45, 50, 14);
        t.item(tpl::STATIC, STC1 as u16, &[], tpl::WS_GROUP, NPN, 4, 56, 1, 1);
    }
    t.finish()
}

fn make(fr: *mut FindReplace, replace: bool, ansi: bool) -> usize {
    crate::set_error(0);
    if fr.is_null() {
        crate::set_error(crate::file::CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure.
    let f = unsafe { &mut *fr };
    if f.size as usize != core::mem::size_of::<FindReplace>() {
        crate::set_error(crate::file::CDERR_STRUCTSIZE);
        return 0;
    }
    // SAFETY: a plain call.
    if unsafe { IsWindow(f.owner) } == 0 {
        crate::set_error(crate::file::CDERR_DIALOGFAILURE);
        return 0;
    }
    if f.find_what == 0 || f.find_len == 0 {
        crate::set_error(FRERR_BUFFERLENGTHZERO);
        return 0;
    }
    if f.flags & FR_ENABLEHOOK != 0 && f.hook == 0 {
        crate::set_error(crate::file::CDERR_NOHOOK);
        return 0;
    }
    let what = text_at(f.find_what, ansi);
    let msg = {
        let n = wz("commdlg_FindReplace");
        // SAFETY: a NUL-terminated name.
        unsafe { RegisterWindowMessageW(n.as_ptr()) }
    };
    let mut taken = false;
    let st = Box::new(Find {
        taken: &raw mut taken,
        fr,
        ansi,
        replace,
        hook: if f.flags & FR_ENABLEHOOK != 0 {
            // SAFETY: the caller's hook (LPFRHOOKPROC has a dialog
            // procedure's signature).
            Some(unsafe { core::mem::transmute::<usize, DlgProc>(f.hook) })
        } else {
            None
        },
        msg,
    });
    let t = template(replace, f.flags, !what.is_empty());
    let p = Box::into_raw(st);
    // SAFETY: an in-memory template; the state is freed when the dialog
    // goes (WM_DESTROY).
    let h = unsafe { CreateDialogIndirectParamW(crate::module(), t.as_ptr() as *const u8, f.owner, proc_, p as isize) };
    if h != 0 {
        if let Some(s) = state(h) {
            s.taken = core::ptr::null_mut();
        }
    } else if !taken {
        // SAFETY: not handed to any window.
        drop(unsafe { Box::from_raw(p) });
        crate::set_error(crate::file::CDERR_DIALOGFAILURE);
    }
    // (Taken and gone: the hook destroyed the dialog in WM_INITDIALOG,
    // which freed the state. Windows returns NULL with no error then.)
    h
}

fn state(h: usize) -> Option<&'static mut Find> {
    // SAFETY: DWLP_USER holds the state from WM_INITDIALOG to WM_DESTROY.
    let p = unsafe { GetWindowLongPtrW(h, DWLP_USER) } as *mut Find;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

/// Enables Find Next (and Replace, Replace All) by whether edt1 has text.
fn enable(h: usize) {
    let on = i32::from(!item_text(h, EDT1).is_empty());
    for id in [1, PSH1, PSH2] {
        // SAFETY: plain calls.
        unsafe {
            let c = GetDlgItem(h, id);
            if c != 0 {
                EnableWindow(c, on);
            }
        }
    }
}

/// Copies a box's text to the caller's buffer of `len` characters.
fn store(h: usize, id: i32, p: usize, len: u16, ansi: bool) {
    if p == 0 || len == 0 {
        return;
    }
    let t = item_text(h, id);
    let max = len as usize;
    if ansi {
        let mut b = to_ansi(&t);
        b.truncate(max - 1);
        b.push(0);
        // SAFETY: at most `len` bytes into the caller's buffer.
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len()) };
    } else {
        let mut v = t;
        v.truncate(max - 1);
        v.push(0);
        // SAFETY: at most `len` characters.
        unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), p as *mut u16, v.len()) };
    }
}

/// A button pressed: the flags and texts, then FINDMSGSTRING to the owner.
fn press(h: usize, what: u32) {
    let Some(s) = state(h) else { return };
    // SAFETY: the caller's structure.
    let f = unsafe { &mut *s.fr };
    // FR_DIALOGTERM stays set once it was (a FINDREPLACE used again after
    // its dialog closed keeps it, as on Windows).
    let mut flags = f.flags & !(FR_FINDNEXT | FR_REPLACE | FR_REPLACEALL);
    if what != FR_DIALOGTERM {
        flags &= !(FR_WHOLEWORD | FR_MATCHCASE | FR_DOWN);
        // SAFETY: plain calls.
        unsafe {
            if IsDlgButtonChecked(h, CHX1) != 0 {
                flags |= FR_WHOLEWORD;
            }
            if IsDlgButtonChecked(h, CHX2) != 0 {
                flags |= FR_MATCHCASE;
            }
            if s.replace || IsDlgButtonChecked(h, RAD2) != 0 {
                flags |= FR_DOWN;
            }
        }
        store(h, EDT1, f.find_what, f.find_len, s.ansi);
        if s.replace {
            store(h, EDT2, f.replace_with, f.replace_len, s.ansi);
        }
    }
    f.flags = flags | what;
    let (owner, msg, fr) = (f.owner, s.msg, s.fr as isize);
    // SAFETY: the registered message to the owner, as Windows sends it.
    unsafe { SendMessageW(owner, msg, 0, fr) };
}

unsafe extern "system" fn proc_(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_INITDIALOG {
        // SAFETY: the state given to CreateDialogIndirectParam.
        unsafe { SetWindowLongPtrW(h, DWLP_USER, lp) };
        let Some(s) = state(h) else { return 1 };
        if !s.taken.is_null() {
            // SAFETY: `make`'s flag, alive while it waits for the dialog.
            unsafe { *s.taken = true };
        }
        // SAFETY: the caller's structure.
        let f = unsafe { &*s.fr };
        let what = z(&text_at(f.find_what, s.ansi));
        // SAFETY: plain calls on our controls.
        unsafe {
            SendDlgItemMessageW(h, EDT1, EM_LIMITTEXT, f.find_len.saturating_sub(1) as usize, 0);
            SetDlgItemTextW(h, EDT1, what.as_ptr());
            if s.replace {
                let with = z(&text_at(f.replace_with, s.ansi));
                SendDlgItemMessageW(h, EDT2, EM_LIMITTEXT, f.replace_len.saturating_sub(1).max(1) as usize, 0);
                SetDlgItemTextW(h, EDT2, with.as_ptr());
            } else {
                CheckRadioButton(h, RAD1, RAD2, if f.flags & FR_DOWN != 0 { RAD2 } else { RAD1 });
            }
            CheckDlgButton(h, CHX1, u32::from(f.flags & FR_WHOLEWORD != 0));
            CheckDlgButton(h, CHX2, u32::from(f.flags & FR_MATCHCASE != 0));
        }
        enable(h);
        let (hook, fr) = (s.hook, s.fr as isize);
        let mut r = 1;
        if let Some(hk) = hook {
            // SAFETY: the caller's hook.
            r = unsafe { hk(h, WM_INITDIALOG, wp, fr) };
        }
        if r != 0 {
            // SAFETY: plain calls.
            unsafe {
                let e = GetDlgItem(h, EDT1);
                SetFocus(e);
                SendMessageW(e, EM_SETSEL, 0, -1);
            }
        }
        return 0;
    }
    let Some(s) = state(h) else { return 0 };
    if let Some(hk) = s.hook {
        // SAFETY: the caller's hook, asked first.
        let r = unsafe { hk(h, msg, wp, lp) };
        if r != 0 {
            return r;
        }
    }
    match msg {
        WM_COMMAND => {
            let (id, code) = ((wp & 0xFFFF) as i32, (wp >> 16) as u32 & 0xFFFF);
            match (id, code) {
                (EDT1, EN_CHANGE) => enable(h),
                (1, BN_CLICKED) => press(h, FR_FINDNEXT),
                (PSH1, BN_CLICKED) => press(h, FR_REPLACE),
                (PSH2, BN_CLICKED) => press(h, FR_REPLACEALL),
                (2, BN_CLICKED) => {
                    press(h, FR_DIALOGTERM);
                    // SAFETY: our dialog.
                    unsafe { DestroyWindow(h) };
                }
                (PSH_HELP, BN_CLICKED) => {
                    let n = wz("commdlg_help");
                    // SAFETY: HELPMSGSTRING to the owner.
                    unsafe {
                        let m = RegisterWindowMessageW(n.as_ptr());
                        SendMessageW((*s.fr).owner, m, h, s.fr as isize);
                    }
                }
                _ => return 0,
            }
            1
        }
        WM_CLOSE => {
            press(h, FR_DIALOGTERM);
            // SAFETY: our dialog.
            unsafe { DestroyWindow(h) };
            1
        }
        WM_DESTROY => {
            // SAFETY: the state from `make`, freed once.
            unsafe {
                let p = SetWindowLongPtrW(h, DWLP_USER, 0) as *mut Find;
                if !p.is_null() {
                    drop(Box::from_raw(p));
                }
            }
            0
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FindTextW(fr: *mut FindReplace) -> usize {
    make(fr, false, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindTextA(fr: *mut FindReplace) -> usize {
    make(fr, false, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn ReplaceTextW(fr: *mut FindReplace) -> usize {
    make(fr, true, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn ReplaceTextA(fr: *mut FindReplace) -> usize {
    make(fr, true, true)
}
