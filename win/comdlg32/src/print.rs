//! PrintDlg and PageSetupDlg (ANSI and Unicode). OpOS has no printers
//! yet, so these answer as Windows does when none is installed; no
//! dialog is ever shown.
//!
//! Measured on Windows 11 with the print spooler stopped (it then knows
//! no printer; win/tests/c/cdlgprint.c). PrintDlg without a hook or a
//! template is handed on Windows 11 to the modern print dialog, which
//! cannot be measured that way (it waits for the spooler); OpOS answers
//! it as the classic dialog's path below.
//!
//! * PrintDlg, in this order: no structure: CDERR_INITIALIZATION;
//!   lStructSize not sizeof(PRINTDLG) (120): CDERR_STRUCTSIZE; without a
//!   hook or template and with PD_PAGENUMS, pages outside nMinPage..
//!   nMaxPage (or nMinPage above nMaxPage): PDERR_INITFAILURE;
//!   PD_RETURNDEFAULT with hDevMode or hDevNames: PDERR_RETDEFFAILURE;
//!   PD_RETURNDEFAULT: PDERR_NODEFAULTPRN (the hooks are not looked at).
//!   Then the default printer is looked for: there is none, and unless
//!   PD_NOWARNING a message box says so ("Before you
//!   can perform printer-related tasks such as page setup or printing a
//!   document, you need to install a printer. Do you want to install a
//!   printer now?", Yes and No, an exclamation mark; its caption the
//!   owner's text, or "Printing Error" when it has none). After it:
//!   PD_ENABLEPRINTHOOK without a hook, or with PD_PRINTSETUP,
//!   PD_ENABLESETUPHOOK without one: CDERR_NOHOOK; a template handle flag
//!   with no template: CDERR_NOTEMPLATE; a template resource not found:
//!   CDERR_FINDRESFAILURE; otherwise PDERR_NODEFAULTPRN. The answer is
//!   always FALSE, and nothing in the structure changes. (Yes would offer
//!   to install a printer on Windows; OpOS has nothing to offer and
//!   takes it as No.)
//! * PageSetupDlg, in this order: no structure: CDERR_INITIALIZATION;
//!   lStructSize not sizeof(PAGESETUPDLG) (128): CDERR_STRUCTSIZE;
//!   PSD_MARGINS and PSD_MINMARGINS with a margin below its minimum, or
//!   both units (PSD_INHUNDREDTHSOFMILLIMETERS and
//!   PSD_INTHOUSANDTHSOFINCHES): PDERR_INITFAILURE; PSD_RETURNDEFAULT with
//!   hDevMode or hDevNames: PDERR_RETDEFFAILURE; PSD_ENABLEPAGESETUPHOOK
//!   or PSD_ENABLEPAGEPAINTHOOK without its hook: CDERR_NOHOOK. Then the
//!   same message box (unless PSD_NOWARNING; PSD_RETURNDEFAULT shows it
//!   too), then the template errors (not looked at with PSD_RETURNDEFAULT;
//!   not measured), otherwise PDERR_NODEFAULTPRN. The margins are checked
//!   against the minimum ones only when both flags are given.

use crate::sys::*;
use alloc::vec::Vec;

const PD_PAGENUMS: u32 = 0x2;
const PD_PRINTSETUP: u32 = 0x40;
const PD_NOWARNING: u32 = 0x80;
const PD_RETURNDEFAULT: u32 = 0x400;
const PD_ENABLEPRINTHOOK: u32 = 0x1000;
const PD_ENABLESETUPHOOK: u32 = 0x2000;
const PD_ENABLEPRINTTEMPLATE: u32 = 0x4000;
const PD_ENABLESETUPTEMPLATE: u32 = 0x8000;
const PD_ENABLEPRINTTEMPLATEHANDLE: u32 = 0x1_0000;
const PD_ENABLESETUPTEMPLATEHANDLE: u32 = 0x2_0000;

const PSD_MINMARGINS: u32 = 0x1;
const PSD_MARGINS: u32 = 0x2;
const PSD_INTHOUSANDTHSOFINCHES: u32 = 0x4;
const PSD_INHUNDREDTHSOFMILLIMETERS: u32 = 0x8;
const PSD_NOWARNING: u32 = 0x80;
const PSD_RETURNDEFAULT: u32 = 0x400;
const PSD_ENABLEPAGESETUPHOOK: u32 = 0x2000;
const PSD_ENABLEPAGESETUPTEMPLATE: u32 = 0x8000;
const PSD_ENABLEPAGESETUPTEMPLATEHANDLE: u32 = 0x2_0000;
const PSD_ENABLEPAGEPAINTHOOK: u32 = 0x4_0000;

const CDERR_NOTEMPLATE: u32 = 0x3;
const PDERR_RETDEFFAILURE: u32 = 0x1003;
const PDERR_INITFAILURE: u32 = 0x1006;
const PDERR_NODEFAULTPRN: u32 = 0x1008;

/// PRINTDLG (A and W have the same layout).
#[repr(C)]
pub struct Pd {
    size: u32,
    owner: usize,
    dev_mode: usize,
    dev_names: usize,
    dc: usize,
    flags: u32,
    from_page: u16,
    to_page: u16,
    min_page: u16,
    max_page: u16,
    copies: u16,
    instance: usize,
    cust_data: isize,
    print_hook: usize,
    setup_hook: usize,
    print_template_name: usize,
    setup_template_name: usize,
    print_template: usize,
    setup_template: usize,
}

/// PAGESETUPDLG (A and W have the same layout).
#[repr(C)]
pub struct Psd {
    size: u32,
    owner: usize,
    dev_mode: usize,
    dev_names: usize,
    flags: u32,
    paper: [i32; 2],
    min_margin: [i32; 4],
    margin: [i32; 4],
    instance: usize,
    cust_data: isize,
    setup_hook: usize,
    paint_hook: usize,
    template_name: usize,
    template: usize,
}

/// The message box Windows shows when there is no printer.
fn no_printer(owner: usize) {
    let text = wz(
        "Before you can perform printer-related tasks such as page setup or printing a document, you need to install a printer. Do you want to install a printer now?",
    );
    let mut caption = if owner != 0 { window_text(owner) } else { Vec::new() };
    if caption.is_empty() {
        caption = "Printing Error".encode_utf16().collect();
    }
    let c = z(&caption);
    // SAFETY: NUL-terminated strings.
    unsafe { MessageBoxW(owner, text.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONEXCLAMATION) };
}

/// A template resource's check: CDERR_FINDRESFAILURE when it is not there.
fn find_template(instance: usize, name: usize, ansi: bool) -> bool {
    let a = if ansi && name >> 16 != 0 { z(&ansi_at(name)) } else { Vec::new() };
    let n = if a.is_empty() { name } else { a.as_ptr() as usize };
    // SAFETY: a plain resource call.
    name != 0 && unsafe { FindResourceW(instance, n, 5) } != 0
}

fn print(p: *mut Pd, ansi: bool) -> i32 {
    crate::set_error(0);
    if p.is_null() {
        crate::set_error(crate::file::CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure, of the size it says.
    let d = unsafe { &*p };
    if d.size as usize != core::mem::size_of::<Pd>() {
        crate::set_error(crate::file::CDERR_STRUCTSIZE);
        return 0;
    }
    let classic = d.flags & (PD_ENABLEPRINTHOOK | PD_ENABLESETUPHOOK | PD_ENABLEPRINTTEMPLATE | PD_ENABLESETUPTEMPLATE | PD_ENABLEPRINTTEMPLATEHANDLE | PD_ENABLESETUPTEMPLATEHANDLE) != 0;
    if !classic && d.flags & PD_PAGENUMS != 0 {
        let (from, to, min, max) = (d.from_page, d.to_page, d.min_page, d.max_page);
        if min > max || from < min || from > max || to < min || to > max {
            crate::set_error(PDERR_INITFAILURE);
            return 0;
        }
    }
    if d.flags & PD_RETURNDEFAULT != 0 && (d.dev_mode != 0 || d.dev_names != 0) {
        crate::set_error(PDERR_RETDEFFAILURE);
        return 0;
    }
    if d.flags & PD_RETURNDEFAULT != 0 {
        crate::set_error(PDERR_NODEFAULTPRN);
        return 0;
    }
    if d.flags & PD_NOWARNING == 0 {
        no_printer(d.owner);
    }
    let setup = d.flags & PD_PRINTSETUP != 0;
    let e = if d.flags & PD_ENABLEPRINTHOOK != 0 && d.print_hook == 0 || setup && d.flags & PD_ENABLESETUPHOOK != 0 && d.setup_hook == 0 {
        crate::file::CDERR_NOHOOK
    } else if d.flags & PD_ENABLEPRINTTEMPLATEHANDLE != 0 && d.print_template == 0
        || setup && d.flags & PD_ENABLESETUPTEMPLATEHANDLE != 0 && d.setup_template == 0
    {
        CDERR_NOTEMPLATE
    } else if d.flags & PD_ENABLEPRINTTEMPLATE != 0 && !find_template(d.instance, d.print_template_name, ansi)
        || setup && d.flags & PD_ENABLESETUPTEMPLATE != 0 && !find_template(d.instance, d.setup_template_name, ansi)
    {
        crate::file::CDERR_FINDRESFAILURE
    } else {
        PDERR_NODEFAULTPRN
    };
    crate::set_error(e);
    0
}

fn page_setup(p: *mut Psd, ansi: bool) -> i32 {
    crate::set_error(0);
    if p.is_null() {
        crate::set_error(crate::file::CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure, of the size it says.
    let d = unsafe { &*p };
    if d.size as usize != core::mem::size_of::<Psd>() {
        crate::set_error(crate::file::CDERR_STRUCTSIZE);
        return 0;
    }
    let both_units = d.flags & (PSD_INHUNDREDTHSOFMILLIMETERS | PSD_INTHOUSANDTHSOFINCHES) == PSD_INHUNDREDTHSOFMILLIMETERS | PSD_INTHOUSANDTHSOFINCHES;
    let margins = d.flags & (PSD_MARGINS | PSD_MINMARGINS) == PSD_MARGINS | PSD_MINMARGINS && (0..4).any(|i| d.margin[i] < d.min_margin[i]);
    if both_units || margins {
        crate::set_error(PDERR_INITFAILURE);
        return 0;
    }
    if d.flags & PSD_RETURNDEFAULT != 0 && (d.dev_mode != 0 || d.dev_names != 0) {
        crate::set_error(PDERR_RETDEFFAILURE);
        return 0;
    }
    if d.flags & PSD_ENABLEPAGESETUPHOOK != 0 && d.setup_hook == 0 || d.flags & PSD_ENABLEPAGEPAINTHOOK != 0 && d.paint_hook == 0 {
        crate::set_error(crate::file::CDERR_NOHOOK);
        return 0;
    }
    if d.flags & PSD_NOWARNING == 0 {
        no_printer(d.owner);
    }
    let e = if d.flags & PSD_RETURNDEFAULT != 0 {
        PDERR_NODEFAULTPRN
    } else if d.flags & PSD_ENABLEPAGESETUPTEMPLATEHANDLE != 0 && d.template == 0 {
        CDERR_NOTEMPLATE
    } else if d.flags & PSD_ENABLEPAGESETUPTEMPLATE != 0 && !find_template(d.instance, d.template_name, ansi) {
        crate::file::CDERR_FINDRESFAILURE
    } else {
        PDERR_NODEFAULTPRN
    };
    crate::set_error(e);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PrintDlgW(p: *mut Pd) -> i32 {
    print(p, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn PrintDlgA(p: *mut Pd) -> i32 {
    print(p, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn PageSetupDlgW(p: *mut Psd) -> i32 {
    page_setup(p, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn PageSetupDlgA(p: *mut Psd) -> i32 {
    page_setup(p, true)
}
