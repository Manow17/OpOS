//! Notepad's own dialogs, from templates written in memory: the question
//! before unsaved changes are lost, Go To Line, and the Encoding box the
//! Save As dialog shows below its own controls (an Explorer-style hook
//! dialog, as Windows's Notepad adds it).

use crate::text::Encoding;
use alloc::format;
use alloc::string::String;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winapp::dlg::{self, BUTTON, COMBOBOX, EDIT, IDCANCEL, IDOK, STATIC, Template};
use opos_winapp::sys::*;

pub const IDYES: isize = 6;
pub const IDNO: isize = 7;
const ID_TEXT: u16 = 100;
const ID_LINE: u16 = 101;
const ID_ENCODING: u16 = 102;
const ID_ENCODING_LABEL: u16 = 103;
const CBN_SELCHANGE: u32 = 1;
const MB_OK: u32 = 0x0;

/// "Do you want to save changes to `name`?": IDYES (Save), IDNO (Don't
/// Save) or IDCANCEL.
pub fn save_changes(owner: usize, name: &str) -> isize {
    let text = format!("Do you want to save changes to {name}?");
    let mut t = Template::new("Notepad", 236, 66, 0);
    t.item(STATIC, ID_TEXT, &text, dlg::SS_LEFT, [10, 10, 216, 26]);
    t.item(BUTTON, IDYES as u16, "&Save", WS_TABSTOP | dlg::WS_GROUP | dlg::BS_DEFPUSHBUTTON, [70, 44, 50, 14]);
    t.item(BUTTON, IDNO as u16, "Do&n't Save", WS_TABSTOP, [124, 44, 50, 14]);
    t.item(BUTTON, IDCANCEL as u16, "Cancel", WS_TABSTOP, [178, 44, 50, 14]);
    t.run(owner, prompt_proc, 0)
}

unsafe extern "system" fn prompt_proc(h: usize, m: u32, wp: usize, _lp: isize) -> isize {
    match m {
        dlg::WM_INITDIALOG => {
            dlg::center(h);
            1
        }
        WM_COMMAND => {
            let id = loword(wp) as isize;
            if matches!(id, IDYES | IDNO) || id == IDCANCEL as isize {
                // SAFETY: our dialog.
                unsafe { dlg::EndDialog(h, id) };
            }
            1
        }
        _ => 0,
    }
}

/// The Go To Line dialog, starting at line `current` of `lines`: the line
/// chosen, or None.
pub fn go_to(owner: usize, current: usize, lines: usize) -> Option<usize> {
    let mut t = Template::new("Go To Line", 180, 62, 0);
    t.item(STATIC, 0xFFFF, "&Line number:", dlg::SS_LEFTNOWORDWRAP, [7, 7, 166, 9]);
    t.item(EDIT, ID_LINE, "", WS_TABSTOP | WS_BORDER | dlg::ES_AUTOHSCROLL | dlg::ES_NUMBER, [7, 18, 166, 13]);
    t.item(BUTTON, IDOK as u16, "Go To", WS_TABSTOP | dlg::WS_GROUP | dlg::BS_DEFPUSHBUTTON, [69, 41, 50, 14]);
    t.item(BUTTON, IDCANCEL as u16, "Cancel", WS_TABSTOP, [123, 41, 50, 14]);
    LINES.store(lines, Ordering::Relaxed);
    let r = t.run(owner, go_to_proc, current as isize);
    if r > 0 { Some(r as usize) } else { None }
}

static LINES: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn go_to_proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        dlg::WM_INITDIALOG => {
            dlg::center(h);
            dlg::set_item_text(h, i32::from(ID_LINE), &format!("{lp}"));
            // SAFETY: plain calls on our controls.
            unsafe {
                let e = dlg::GetDlgItem(h, i32::from(ID_LINE));
                SendMessageW(e, dlg::EM_SETSEL, 0, -1);
                SetFocus(e);
            }
            0
        }
        WM_COMMAND => {
            match loword(wp) as usize {
                IDOK => {
                    let s = dlg::item_text(h, i32::from(ID_LINE));
                    let lines = LINES.load(Ordering::Relaxed);
                    match s.trim().parse::<usize>() {
                        Ok(n) if n >= 1 && n <= lines => {
                            // SAFETY: our dialog.
                            unsafe { dlg::EndDialog(h, n as isize) };
                        }
                        _ => {
                            let (t, c) = (wide("The line number is beyond the total number of lines"), wide("Notepad - Goto Line"));
                            // SAFETY: terminated strings.
                            unsafe { MessageBoxW(h, t.as_ptr(), c.as_ptr(), MB_OK) };
                        }
                    }
                }
                IDCANCEL => {
                    // SAFETY: our dialog.
                    unsafe { dlg::EndDialog(h, 0) };
                }
                _ => {}
            }
            1
        }
        _ => 0,
    }
}

/// The Save As dialog's Encoding box: a child template for comdlg32
/// (OFN_ENABLETEMPLATEHANDLE), laid out under its "Save as type" row.
pub fn encoding_template() -> alloc::vec::Vec<u32> {
    let mut t = Template::child(300, 18);
    t.item(STATIC, ID_ENCODING_LABEL, "&Encoding:", dlg::SS_LEFTNOWORDWRAP, [7, 4, 52, 9]);
    t.item(COMBOBOX, ID_ENCODING, "", WS_TABSTOP | WS_VSCROLL | dlg::CBS_DROPDOWNLIST | dlg::CBS_HASSTRINGS, [62, 2, 178, 100]);
    t.finish()
}

/// The encoding chosen in the Save As dialog (an index into
/// `Encoding::ALL`); the hook starts it from the OPENFILENAME's
/// lCustData.
pub static CHOSEN: AtomicUsize = AtomicUsize::new(3);

/// The Encoding box's hook procedure.
pub unsafe extern "system" fn encoding_hook(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        dlg::WM_INITDIALOG => {
            // SAFETY: comdlg32 gives the OPENFILENAME as lParam.
            let start = unsafe { (*(lp as *const crate::sys::Ofn)).cust_data } as usize;
            CHOSEN.store(start, Ordering::Relaxed);
            for e in Encoding::ALL {
                let n = wide(e.name());
                // SAFETY: a terminated string.
                unsafe { dlg::SendDlgItemMessageW(h, i32::from(ID_ENCODING), dlg::CB_ADDSTRING, 0, n.as_ptr() as isize) };
            }
            // SAFETY: a plain call on our combo box.
            unsafe { dlg::SendDlgItemMessageW(h, i32::from(ID_ENCODING), dlg::CB_SETCURSEL, start, 0) };
            0
        }
        WM_COMMAND if loword(wp) == u32::from(ID_ENCODING) && hiword(wp) == CBN_SELCHANGE => {
            // SAFETY: a plain call on our combo box.
            let i = unsafe { dlg::SendDlgItemMessageW(h, i32::from(ID_ENCODING), dlg::CB_GETCURSEL, 0, 0) };
            if i >= 0 {
                CHOSEN.store(i as usize, Ordering::Relaxed);
            }
            0
        }
        _ => 0,
    }
}

/// The name a file's prompt uses: its path, or "Untitled".
pub fn display_name(path: Option<&str>) -> String {
    String::from(path.unwrap_or("Untitled"))
}
