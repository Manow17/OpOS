//! ChooseColor (ANSI and Unicode): the Color dialog.
//!
//! Measured on Windows 11 (a probe, then win/tests/c/cdlgcolor.c):
//!
//! * The dialog: "Color", WS_POPUP | WS_CLIPSIBLINGS | WS_CAPTION |
//!   WS_SYSMENU | DS_MODALFRAME | DS_SETFONT | DS_3DLOOK, "MS Shell Dlg"
//!   8, its client 222 by 299 pixels (148 by 184 dialog units) and 447
//!   wide when fully open. Its controls, in this order, all
//!   WS_EX_NOPARENTNOTIFY: "&Basic colors:" (a static, id -1), the basic
//!   colours (COLOR_BOX1, a WS_TABSTOP | WS_GROUP static the dialog
//!   paints), "&Custom colors:", the custom colours (COLOR_CUSTOM1),
//!   "&Define Custom Colors >>" (COLOR_MIX), OK, Cancel, a hidden
//!   "&Help"; then the right half: the spectrum (COLOR_RAINBOW), the
//!   luminosity bar (COLOR_LUMSCROLL), the colour (COLOR_CURRENT), all
//!   three SS_SUNKEN with WS_EX_STATICEDGE; a hidden "&o" button
//!   (COLOR_SOLID), "Color" and "|S&olid", Hue, Sat, Lum, Red, Green and
//!   Blue with their edit boxes (WS_EX_CLIENTEDGE) and "&Add to Custom
//!   Colors" (COLOR_ADD). Until the dialog opens fully, the right half's
//!   labels, boxes and buttons are disabled and the edit boxes empty.
//! * The basic colours are 48 cells of 19 by 17 pixels, 8 to a row, 26
//!   pixels apart across and 22 down, from (4, 3) of their static; the
//!   custom colours 16 cells in two rows the same way. A click on a cell
//!   (anywhere else in the statics does nothing) makes its colour the
//!   current one; on a custom cell, it also makes that cell the one "Add
//!   to Custom Colors" fills next. That button writes the current colour
//!   into lpCustColors at once and moves on down the column, then to the
//!   next column: 0, 8, 1, 9, ... 7, 15, then 0 again.
//! * Hue, Sat and Lum are 0..239, 0..240 and 0..240, converted to and from
//!   RGB as Microsoft's article "Converting colors between RGB and HLS
//!   (HBS)" does (`to_hls`, `from_hls`): Windows's values matched for
//!   every colour tried. A box typed into changes the colour as soon as
//!   it changes, the other values the current colour's (an empty box
//!   changes nothing); text that is not a number
//!   (`-5`, `abc`, `0x10`) or a number past the top becomes the top
//!   (255, 239 or 240), written back into the box.
//! * A click in the spectrum (its client area, 175 by 187 pixels) sets
//!   the hue from x (x * 239 / 174) and the saturation from y (240 - y *
//!   240 / 186), the luminosity unchanged; one in the bar (its client
//!   area's rows, and as far as 21 pixels right of its left edge, over
//!   its pointer) sets the luminosity from y the same way.
//! * The current colour starts as rgbResult with CC_RGBINIT, black
//!   without. OK writes it to rgbResult after the hook has taken it with
//!   COLOROKSTRING (a hook answering non-zero keeps the dialog open);
//!   Cancel leaves rgbResult alone. A hook's SETRGBSTRING sets the colour.
//! * Errors: lStructSize not sizeof(CHOOSECOLOR): CDERR_STRUCTSIZE;
//!   CC_ENABLEHOOK without a hook: CDERR_NOHOOK; CC_ENABLETEMPLATEHANDLE
//!   with hInstance NULL: CDERR_LOCKRESFAILURE; CC_ENABLETEMPLATE whose
//!   template is not found: CDERR_FINDRESFAILURE; no structure:
//!   CDERR_INITIALIZATION. (lpCustColors NULL faults on Windows; OpOS
//!   takes it as 16 black cells and writes nothing.)
//!
//! A program's own template (CC_ENABLETEMPLATE or CC_ENABLETEMPLATEHANDLE)
//! is run in place of OpOS's, its controls working by their ids. The
//! cells and the spectrum are OpOS's drawing; the keyboard moves among
//! the cells with the arrow keys.

use crate::sys::*;
use crate::tpl::{self, Tpl};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

const CC_RGBINIT: u32 = 0x1;
const CC_FULLOPEN: u32 = 0x2;
const CC_PREVENTFULLOPEN: u32 = 0x4;
const CC_SHOWHELP: u32 = 0x8;
const CC_ENABLEHOOK: u32 = 0x10;
const CC_ENABLETEMPLATE: u32 = 0x20;
const CC_ENABLETEMPLATEHANDLE: u32 = 0x40;

pub const COLOR_LUMSCROLL: i32 = 702;
pub const COLOR_HUE: i32 = 703;
pub const COLOR_SAT: i32 = 704;
pub const COLOR_LUM: i32 = 705;
pub const COLOR_RED: i32 = 706;
pub const COLOR_GREEN: i32 = 707;
pub const COLOR_BLUE: i32 = 708;
pub const COLOR_CURRENT: i32 = 709;
pub const COLOR_RAINBOW: i32 = 710;
pub const COLOR_ADD: i32 = 712;
pub const COLOR_SOLID: i32 = 713;
pub const COLOR_MIX: i32 = 719;
pub const COLOR_BOX1: i32 = 720;
pub const COLOR_CUSTOM1: i32 = 721;
const COLOR_HUEACCEL: i32 = 723;
const COLOR_SATACCEL: i32 = 724;
const COLOR_LUMACCEL: i32 = 725;
const COLOR_REDACCEL: i32 = 726;
const COLOR_GREENACCEL: i32 = 727;
const COLOR_BLUEACCEL: i32 = 728;
const COLOR_SOLID_LEFT: i32 = 730;
const COLOR_SOLID_RIGHT: i32 = 731;
const PSH_HELP: i32 = 0x40E;

/// The basic colours, row by row (COLORREFs, measured).
const BASIC: [u32; 48] = {
    const RGB: [u32; 48] = [
        0xff8080, 0xffff80, 0x80ff80, 0x00ff80, 0x80ffff, 0x0080ff, 0xff80c0, 0xff80ff, //
        0xff0000, 0xffff00, 0x80ff00, 0x00ff40, 0x00ffff, 0x0080c0, 0x8080c0, 0xff00ff, //
        0x804040, 0xff8040, 0x00ff00, 0x008080, 0x004080, 0x8080ff, 0x800040, 0xff0080, //
        0x800000, 0xff8000, 0x008000, 0x008040, 0x0000ff, 0x0000a0, 0x800080, 0x8000ff, //
        0x400000, 0x804000, 0x004000, 0x004040, 0x000080, 0x000040, 0x400040, 0x400080, //
        0x000000, 0x808000, 0x808040, 0x808080, 0x408080, 0xc0c0c0, 0x400040, 0xffffff,
    ];
    let mut out = [0u32; 48];
    let mut i = 0;
    while i < 48 {
        out[i] = rgb(RGB[i]);
        i += 1;
    }
    out
};

/// Where the cells are in their static (window coordinates).
const CELL_X: i32 = 4;
const CELL_Y: i32 = 3;
const CELL_W: i32 = 19;
const CELL_H: i32 = 17;
const STEP_X: i32 = 26;
const STEP_Y: i32 = 22;

/// The spectrum's client area.
const SPEC_W: i32 = 175;
const SPEC_H: i32 = 187;

/// CHOOSECOLOR (A and W have the same layout).
#[repr(C)]
pub struct Cc {
    size: u32,
    owner: usize,
    instance: usize,
    result: u32,
    cust: usize,
    flags: u32,
    cust_data: isize,
    hook: usize,
    template: usize,
}

// ------------------------------------------------------------ HLS

const HLSMAX: i32 = 240;
const RGBMAX: i32 = 255;

/// RGB to hue, luminosity and saturation, as Microsoft's article does it.
pub fn to_hls(c: u32) -> (i32, i32, i32) {
    let (r, g, b) = ((c & 0xFF) as i32, ((c >> 8) & 0xFF) as i32, ((c >> 16) & 0xFF) as i32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = ((max + min) * HLSMAX + RGBMAX) / (2 * RGBMAX);
    if max == min {
        return (HLSMAX * 2 / 3, l, 0);
    }
    let s = if l <= HLSMAX / 2 {
        ((max - min) * HLSMAX + (max + min) / 2) / (max + min)
    } else {
        ((max - min) * HLSMAX + (2 * RGBMAX - max - min) / 2) / (2 * RGBMAX - max - min)
    };
    let delta = |v: i32| ((max - v) * (HLSMAX / 6) + (max - min) / 2) / (max - min);
    let (rd, gd, bd) = (delta(r), delta(g), delta(b));
    let mut h = if r == max {
        bd - gd
    } else if g == max {
        HLSMAX / 3 + rd - bd
    } else {
        2 * HLSMAX / 3 + gd - rd
    };
    if h < 0 {
        h += HLSMAX;
    }
    if h > HLSMAX {
        h -= HLSMAX;
    }
    (h, l, s)
}

fn hue_to_rgb(n1: i32, n2: i32, mut hue: i32) -> i32 {
    if hue < 0 {
        hue += HLSMAX;
    }
    if hue > HLSMAX {
        hue -= HLSMAX;
    }
    if hue < HLSMAX / 6 {
        return n1 + ((n2 - n1) * hue + HLSMAX / 12) / (HLSMAX / 6);
    }
    if hue < HLSMAX / 2 {
        return n2;
    }
    if hue < HLSMAX * 2 / 3 {
        return n1 + ((n2 - n1) * (HLSMAX * 2 / 3 - hue) + HLSMAX / 12) / (HLSMAX / 6);
    }
    n1
}

/// Hue, luminosity and saturation to a COLORREF.
pub fn from_hls(h: i32, l: i32, s: i32) -> u32 {
    let (r, g, b) = if s == 0 {
        let v = l * RGBMAX / HLSMAX;
        (v, v, v)
    } else {
        let m2 = if l <= HLSMAX / 2 { (l * (HLSMAX + s) + HLSMAX / 2) / HLSMAX } else { l + s - (l * s + HLSMAX / 2) / HLSMAX };
        let m1 = 2 * l - m2;
        let ch = |hue: i32| ((hue_to_rgb(m1, m2, hue) * RGBMAX + HLSMAX / 2) / HLSMAX).clamp(0, 255);
        (ch(h + HLSMAX / 3), ch(h), ch(h - HLSMAX / 3))
    };
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

// ------------------------------------------------------------ the state

struct Dlg {
    cc: *mut Cc,
    hook: Option<DlgProc>,
    flags: u32,
    /// The current colour, and its hue, luminosity and saturation (kept
    /// as typed: RGB and back is not exact).
    cur: u32,
    h: i32,
    l: i32,
    s: i32,
    cust: [u32; 16],
    /// The custom cell "Add to Custom Colors" fills next.
    cust_pos: usize,
    /// The cell chosen: (custom, index).
    chosen: Option<(bool, usize)>,
    full: bool,
    /// Set while the dialog writes its own edit boxes.
    updating: bool,
    /// The mouse is held in the spectrum (1) or the bar (2).
    tracking: u8,
    okmsg: u32,
    setrgb: u32,
    help: u32,
    /// The spectrum's pixels (made once).
    spectrum: Vec<u32>,
}

fn state(h: usize) -> Option<&'static mut Dlg> {
    // SAFETY: DWLP_USER holds the state from WM_INITDIALOG to the end of
    // the dialog (the state outlives it).
    let p = unsafe { GetWindowLongPtrW(h, DWLP_USER) } as *mut Dlg;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

fn register(name: &str) -> u32 {
    let w = wz(name);
    // SAFETY: a NUL-terminated name.
    unsafe { RegisterWindowMessageW(w.as_ptr()) }
}

/// The template's place in memory: OpOS's, or the program's own.
enum Template {
    Ours(Vec<u32>),
    Theirs(usize, usize),
}

/// The program's template (CC_ENABLETEMPLATE*, CF_ENABLETEMPLATE*,
/// PD_..., all the same way): (instance, template) or an error.
pub fn program_template(flags_handle: bool, flags_res: bool, instance: usize, name: usize) -> Result<Option<(usize, usize)>, u32> {
    if flags_handle {
        if instance == 0 {
            return Err(crate::file::CDERR_LOCKRESFAILURE);
        }
        return Ok(Some((crate::module(), instance)));
    }
    if flags_res {
        // SAFETY: plain resource calls.
        let r = unsafe { FindResourceW(instance, name, 5) };
        if r == 0 || name == 0 {
            return Err(crate::file::CDERR_FINDRESFAILURE);
        }
        // SAFETY: as above.
        let p = unsafe { LockResource(LoadResource(instance, r)) };
        if p.is_null() {
            return Err(crate::file::CDERR_LOADRESFAILURE);
        }
        return Ok(Some((instance, p as usize)));
    }
    Ok(None)
}

fn run(cc: *mut Cc, ansi: bool) -> i32 {
    crate::set_error(0);
    if cc.is_null() {
        crate::set_error(crate::file::CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure, of the size it says.
    let c = unsafe { &mut *cc };
    if c.size as usize != core::mem::size_of::<Cc>() {
        crate::set_error(crate::file::CDERR_STRUCTSIZE);
        return 0;
    }
    if c.flags & CC_ENABLEHOOK != 0 && c.hook == 0 {
        crate::set_error(crate::file::CDERR_NOHOOK);
        return 0;
    }
    let name = if ansi && c.template != 0 && c.template >> 16 != 0 { z(&ansi_at(c.template)) } else { Vec::new() };
    let tname = if name.is_empty() { c.template } else { name.as_ptr() as usize };
    let tpl = match program_template(c.flags & CC_ENABLETEMPLATEHANDLE != 0, c.flags & CC_ENABLETEMPLATE != 0, c.instance, tname) {
        Err(e) => {
            crate::set_error(e);
            return 0;
        }
        Ok(Some((inst, p))) => Template::Theirs(inst, p),
        Ok(None) => Template::Ours(template()),
    };
    let mut cust = [0u32; 16];
    if c.cust != 0 {
        // SAFETY: the caller's array of 16 COLORREFs.
        unsafe { core::ptr::copy_nonoverlapping(c.cust as *const u32, cust.as_mut_ptr(), 16) };
    }
    let cur = if c.flags & CC_RGBINIT != 0 { c.result & 0xFF_FFFF } else { 0 };
    let (h, l, s) = to_hls(cur);
    let mut d = Box::new(Dlg {
        cc,
        hook: if c.flags & CC_ENABLEHOOK != 0 {
            // SAFETY: the caller's hook (LPCCHOOKPROC has a dialog
            // procedure's signature).
            Some(unsafe { core::mem::transmute::<usize, DlgProc>(c.hook) })
        } else {
            None
        },
        flags: c.flags,
        cur,
        h,
        l,
        s,
        cust,
        cust_pos: 0,
        chosen: BASIC.iter().position(|b| *b == cur).map(|i| (false, i)),
        full: false,
        updating: false,
        tracking: 0,
        okmsg: register("commdlg_ColorOK"),
        setrgb: register("commdlg_SetRGBColor"),
        help: register("commdlg_help"),
        spectrum: Vec::new(),
    });
    let dp: *mut Dlg = &mut *d;
    let (inst, tp) = match &tpl {
        Template::Ours(v) => (crate::module(), v.as_ptr() as usize),
        Template::Theirs(i, p) => (*i, *p),
    };
    // SAFETY: a template in memory; the state outlives the dialog.
    let r = unsafe { DialogBoxIndirectParamW(inst, tp as *const u8, c.owner, proc_, dp as isize) };
    if r == -1 {
        crate::set_error(crate::file::CDERR_DIALOGFAILURE);
        return 0;
    }
    i32::from(r == 1)
}

/// The dialog's template, as Windows's (dialog units, measured).
fn template() -> Vec<u32> {
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let mut t = Tpl::new(
        tpl::WS_POPUP | tpl::WS_CLIPSIBLINGS | tpl::WS_CAPTION | tpl::WS_SYSMENU | tpl::DS_MODALFRAME | tpl::DS_3DLOOK | tpl::DS_SETFONT,
        0,
        148,
        184,
        &w("Color"),
    );
    const NPN: u32 = tpl::WS_EX_NOPARENTNOTIFY;
    const SS_SIMPLE: u32 = 0xB;
    const SS_RIGHT: u32 = 0x2;
    const SS_SUNKEN: u32 = 0x1000;
    const WS_EX_STATICEDGE: u32 = 0x2_0000;
    const WS_EX_CLIENTEDGE: u32 = 0x200;
    let v = tpl::WS_VISIBLE;
    let off = tpl::WS_VISIBLE | tpl::WS_DISABLED;
    let g = tpl::WS_GROUP;
    let ts = tpl::WS_TABSTOP;
    t.item(tpl::STATIC, 0xFFFF, &w("&Basic colors:"), v | g, NPN, 4, 4, 140, 9);
    t.item(tpl::STATIC, COLOR_BOX1 as u16, &[], v | g | ts | SS_SIMPLE, NPN, 4, 14, 140, 86);
    t.item(tpl::STATIC, 0xFFFF, &w("&Custom colors:"), v | g, NPN, 4, 106, 140, 9);
    t.item(tpl::STATIC, COLOR_CUSTOM1 as u16, &[], v | g | ts | SS_SIMPLE, NPN, 4, 116, 140, 28);
    t.item(tpl::BUTTON, COLOR_MIX as u16, &w("&Define Custom Colors >>"), v | g | ts, NPN, 4, 150, 138, 14);
    t.item(tpl::BUTTON, 1, &w("OK"), v | g | ts | tpl::BS_DEFPUSHBUTTON, NPN, 4, 166, 44, 14);
    t.item(tpl::BUTTON, 2, &w("Cancel"), v | g | ts, NPN, 52, 166, 44, 14);
    t.item(tpl::BUTTON, PSH_HELP as u16, &w("&Help"), tpl::WS_DISABLED | g | ts, NPN, 100, 166, 44, 14);
    t.item(tpl::STATIC, COLOR_RAINBOW as u16, &[], v | SS_SUNKEN | SS_SIMPLE, NPN | WS_EX_STATICEDGE, 152, 4, 118, 116);
    t.item(tpl::STATIC, COLOR_LUMSCROLL as u16, &[], v | SS_SUNKEN | SS_SIMPLE, NPN | WS_EX_STATICEDGE, 280, 4, 8, 116);
    t.item(tpl::STATIC, COLOR_CURRENT as u16, &[], v | SS_SUNKEN | SS_SIMPLE, NPN | WS_EX_STATICEDGE, 152, 124, 40, 26);
    t.item(tpl::BUTTON, COLOR_SOLID as u16, &w("&o"), off | g, NPN, 300, 200, 4, 14);
    t.item(tpl::STATIC, COLOR_SOLID_LEFT as u16, &w("Color"), v | g | SS_RIGHT, NPN, 152, 151, 20, 9);
    t.item(tpl::STATIC, COLOR_SOLID_RIGHT as u16, &w("|S&olid"), off | g, NPN, 172, 151, 20, 9);
    let boxes = [
        (COLOR_HUEACCEL, "Hu&e:", COLOR_HUE, 194, 126, 20, 216, 124),
        (COLOR_SATACCEL, "&Sat:", COLOR_SAT, 194, 140, 20, 216, 138),
        (COLOR_LUMACCEL, "&Lum:", COLOR_LUM, 194, 154, 20, 216, 152),
        (COLOR_REDACCEL, "&Red:", COLOR_RED, 243, 126, 24, 269, 124),
        (COLOR_GREENACCEL, "&Green:", COLOR_GREEN, 243, 140, 24, 269, 138),
        (COLOR_BLUEACCEL, "Bl&ue:", COLOR_BLUE, 243, 154, 24, 269, 152),
    ];
    for (lid, label, eid, lx, ly, lw, ex, ey) in boxes {
        t.item(tpl::STATIC, lid as u16, &w(label), off | g | SS_RIGHT, NPN, lx, ly, lw, 9);
        t.item(tpl::EDIT, eid as u16, &[], off | g | ts, NPN | WS_EX_CLIENTEDGE, ex, ey, 18, 12);
    }
    t.item(tpl::BUTTON, COLOR_ADD as u16, &w("&Add to Custom Colors"), off | g | ts, NPN, 152, 166, 142, 14);
    t.finish()
}

// ------------------------------------------------------------ the dialog

/// The system's static control procedure, which the painted statics call
/// for what they do not handle.
static STATIC_PROC: AtomicUsize = AtomicUsize::new(0);

const GWLP_WNDPROC: i32 = -4;

/// Calls the hook (asked first about every message, as Windows does).
fn call_hook(d: &Dlg, h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match d.hook {
        // SAFETY: the caller's hook procedure.
        Some(f) => unsafe { f(h, msg, wp, lp) },
        None => 0,
    }
}

unsafe extern "system" fn proc_(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_INITDIALOG {
        // SAFETY: the state given to DialogBoxIndirectParam.
        unsafe { SetWindowLongPtrW(h, DWLP_USER, lp) };
        init(h);
        let Some(d) = state(h) else { return 1 };
        if d.hook.is_some() {
            let cc = d.cc as isize;
            return call_hook(d, h, WM_INITDIALOG, 0, cc);
        }
        return 1;
    }
    let Some(d) = state(h) else { return 0 };
    if d.hook.is_some() {
        let r = call_hook(d, h, msg, wp, lp);
        if r != 0 {
            return r;
        }
    }
    let Some(d) = state(h) else { return 0 };
    if msg == d.setrgb && msg != 0 {
        set_color(h, lp as u32 & 0xFF_FFFF, None);
        return 1;
    }
    match msg {
        WM_COMMAND => {
            command(h, (wp & 0xFFFF) as i32, (wp >> 16) as u32 & 0xFFFF);
            1
        }
        WM_CLOSE => {
            // SAFETY: our dialog.
            unsafe { EndDialog(h, 0) };
            1
        }
        WM_LBUTTONDOWN => {
            mouse(h, lp, true);
            1
        }
        WM_MOUSEMOVE => {
            if d.tracking != 0 && wp & MK_LBUTTON != 0 {
                mouse(h, lp, false);
            }
            1
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if d.tracking != 0 {
                d.tracking = 0;
                if msg == WM_LBUTTONUP {
                    // SAFETY: a plain call.
                    unsafe { ReleaseCapture() };
                }
            }
            1
        }
        WM_PAINT => {
            paint_dialog(h);
            1
        }
        _ => 0,
    }
}

fn init(h: usize) {
    let Some(d) = state(h) else { return };
    // The statics the dialog paints.
    for id in [COLOR_BOX1, COLOR_CUSTOM1, COLOR_RAINBOW, COLOR_LUMSCROLL, COLOR_CURRENT] {
        // SAFETY: plain calls on our own controls.
        unsafe {
            let c = GetDlgItem(h, id);
            if c != 0 {
                let ours = painted as *const () as usize;
                let old = SetWindowLongPtrW(c, GWLP_WNDPROC, ours as isize);
                if old as usize != ours {
                    STATIC_PROC.store(old as usize, Ordering::Relaxed);
                }
            }
        }
    }
    for id in [COLOR_HUE, COLOR_SAT, COLOR_LUM, COLOR_RED, COLOR_GREEN, COLOR_BLUE] {
        // SAFETY: a plain call.
        unsafe { SendDlgItemMessageW(h, id, EM_LIMITTEXT, 3, 0) };
    }
    if d.flags & CC_SHOWHELP != 0 {
        // SAFETY: plain calls.
        unsafe {
            let b = GetDlgItem(h, PSH_HELP);
            EnableWindow(b, 1);
            ShowWindow(b, SW_SHOW);
        }
    }
    if d.flags & CC_PREVENTFULLOPEN != 0 {
        // SAFETY: a plain call.
        unsafe { EnableWindow(GetDlgItem(h, COLOR_MIX), 0) };
    }
    if d.flags & CC_FULLOPEN != 0 && d.flags & CC_PREVENTFULLOPEN == 0 {
        open_fully(h);
    }
}

/// "Define Custom Colors >>": the right half shows and works.
fn open_fully(h: usize) {
    let Some(d) = state(h) else { return };
    if d.full {
        return;
    }
    d.full = true;
    let mut r = Rect { left: 0, top: 0, right: 150, bottom: 0 };
    let mut wr = Rect::default();
    // SAFETY: plain calls on our dialog.
    unsafe {
        MapDialogRect(h, &mut r);
        GetWindowRect(h, &mut wr);
        SetWindowPos(h, 0, 0, 0, wr.right - wr.left + r.right, wr.bottom - wr.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        for id in [
            COLOR_SOLID_RIGHT,
            COLOR_HUEACCEL,
            COLOR_HUE,
            COLOR_SATACCEL,
            COLOR_SAT,
            COLOR_LUMACCEL,
            COLOR_LUM,
            COLOR_REDACCEL,
            COLOR_RED,
            COLOR_GREENACCEL,
            COLOR_GREEN,
            COLOR_BLUEACCEL,
            COLOR_BLUE,
            COLOR_ADD,
            COLOR_SOLID,
        ] {
            EnableWindow(GetDlgItem(h, id), 1);
        }
        let mix = GetDlgItem(h, COLOR_MIX);
        if GetFocus() == mix {
            SetFocus(GetDlgItem(h, COLOR_HUE));
        }
        EnableWindow(mix, 0);
    }
    write_boxes(h, true, true);
}

/// Writes the current colour into the edit boxes (when the dialog is
/// fully open).
fn write_boxes(h: usize, hls: bool, rgb_too: bool) {
    let Some(d) = state(h) else { return };
    if !d.full {
        return;
    }
    d.updating = true;
    let (hh, l, s, c) = (d.h, d.l, d.s, d.cur);
    let set = |id: i32, v: i32| {
        let t = wz(&alloc::format!("{v}"));
        // SAFETY: NUL-terminated text.
        unsafe { SetDlgItemTextW(h, id, t.as_ptr()) };
    };
    if hls {
        set(COLOR_HUE, hh);
        set(COLOR_SAT, s);
        set(COLOR_LUM, l);
    }
    if rgb_too {
        set(COLOR_RED, (c & 0xFF) as i32);
        set(COLOR_GREEN, ((c >> 8) & 0xFF) as i32);
        set(COLOR_BLUE, ((c >> 16) & 0xFF) as i32);
    }
    if let Some(d) = state(h) {
        d.updating = false;
    }
}

/// Makes `c` the current colour (its hue, luminosity and saturation from
/// it, or as given), the boxes and the drawing follow.
fn set_color(h: usize, c: u32, hls: Option<(i32, i32, i32)>) {
    let Some(d) = state(h) else { return };
    d.cur = c;
    let (hh, l, s) = hls.unwrap_or_else(|| to_hls(c));
    d.h = hh;
    d.l = l;
    d.s = s;
    write_boxes(h, true, true);
    redraw(h, &[COLOR_CURRENT, COLOR_LUMSCROLL, COLOR_RAINBOW]);
    redraw_pointer(h);
}

fn redraw(h: usize, ids: &[i32]) {
    for id in ids {
        // SAFETY: plain calls.
        unsafe {
            let c = GetDlgItem(h, *id);
            if c != 0 {
                InvalidateRect(c, core::ptr::null(), 0);
            }
        }
    }
}

/// The luminosity pointer, right of the bar, is the dialog's.
fn redraw_pointer(h: usize) {
    let r = pointer_area(h);
    // SAFETY: a plain call.
    unsafe { InvalidateRect(h, &r, 1) };
}

/// The bar's window rectangle in the dialog's client coordinates.
fn item_rect(h: usize, id: i32) -> Rect {
    let mut r = Rect::default();
    // SAFETY: plain calls.
    unsafe {
        GetWindowRect(GetDlgItem(h, id), &mut r);
        MapWindowPoints(0, h, &mut r, 2);
    }
    r
}

fn pointer_area(h: usize) -> Rect {
    let r = item_rect(h, COLOR_LUMSCROLL);
    Rect { left: r.right, top: r.top - 6, right: r.left + 22, bottom: r.bottom + 6 }
}

fn command(h: usize, id: i32, code: u32) {
    let Some(d) = state(h) else { return };
    match id {
        1 if code == BN_CLICKED => {
            // SAFETY: the caller's structure.
            let c = unsafe { &mut *d.cc };
            let keep = c.result;
            c.result = d.cur;
            if d.hook.is_some() {
                let (m, cc) = (d.okmsg, d.cc as isize);
                if call_hook(d, h, m, 0, cc) != 0 {
                    c.result = keep;
                    return;
                }
            }
            // SAFETY: our dialog.
            unsafe { EndDialog(h, 1) };
        }
        2 if code == BN_CLICKED => {
            // SAFETY: our dialog.
            unsafe { EndDialog(h, 0) };
        }
        COLOR_MIX if code == BN_CLICKED => open_fully(h),
        COLOR_ADD if code == BN_CLICKED => {
            let pos = d.cust_pos;
            d.cust[pos] = d.cur;
            // SAFETY: the caller's structure.
            let c = unsafe { &*d.cc };
            if c.cust != 0 {
                // SAFETY: the caller's array of 16.
                unsafe { (c.cust as *mut u32).add(pos).write(d.cur) };
            }
            d.cust_pos = if pos < 8 { pos + 8 } else if pos == 15 { 0 } else { pos - 7 };
            redraw(h, &[COLOR_CUSTOM1]);
        }
        PSH_HELP if code == BN_CLICKED => {
            // SAFETY: the caller's structure.
            let owner = unsafe { (*d.cc).owner };
            if owner != 0 {
                let (m, cc) = (d.help, d.cc as isize);
                // SAFETY: HELPMSGSTRING to the owner, as Windows sends it.
                unsafe { SendMessageW(owner, m, h, cc) };
            }
        }
        COLOR_HUE..=COLOR_BLUE if code == EN_CHANGE && !d.updating => typed(h, id),
        _ => {}
    }
}

/// A box was typed into.
fn typed(h: usize, id: i32) {
    let max = match id {
        COLOR_HUE => 239,
        COLOR_SAT | COLOR_LUM => 240,
        _ => 255,
    };
    let Some(v) = read_box(h, id, max, true) else { return };
    let Some(d) = state(h) else { return };
    // The other values are the current colour's (an empty box changed
    // nothing, so it is not read).
    if id >= COLOR_RED {
        let c = d.cur;
        let (mut r, mut g, mut b) = ((c & 0xFF) as i32, ((c >> 8) & 0xFF) as i32, ((c >> 16) & 0xFF) as i32);
        match id {
            COLOR_RED => r = v,
            COLOR_GREEN => g = v,
            _ => b = v,
        }
        let c = r as u32 | (g as u32) << 8 | (b as u32) << 16;
        d.cur = c;
        let (hh, l, s) = to_hls(c);
        d.h = hh;
        d.l = l;
        d.s = s;
        write_boxes(h, true, false);
    } else {
        match id {
            COLOR_HUE => d.h = v,
            COLOR_SAT => d.s = v,
            _ => d.l = v,
        }
        d.cur = from_hls(d.h, d.l, d.s);
        write_boxes(h, false, true);
    }
    if let Some(d) = state(h) {
        d.chosen = None;
    }
    redraw(h, &[COLOR_CURRENT, COLOR_LUMSCROLL, COLOR_RAINBOW, COLOR_BOX1, COLOR_CUSTOM1]);
    redraw_pointer(h);
}

/// A box's number: None when it is empty; past `max` or not a number, the
/// top (written back when `fix`).
fn read_box(h: usize, id: i32, max: i32, fix: bool) -> Option<i32> {
    let t = item_text(h, id);
    if t.is_empty() {
        return None;
    }
    let mut v: i64 = 0;
    let mut ok = true;
    for c in &t {
        if !(u16::from(b'0')..=u16::from(b'9')).contains(c) {
            ok = false;
            break;
        }
        v = (v * 10 + i64::from(*c - u16::from(b'0'))).min(100_000);
    }
    if !ok || v > i64::from(max) {
        if fix {
            if let Some(d) = state(h) {
                d.updating = true;
            }
            let s = wz(&alloc::format!("{max}"));
            // SAFETY: NUL-terminated text.
            unsafe { SetDlgItemTextW(h, id, s.as_ptr()) };
            if let Some(d) = state(h) {
                d.updating = false;
            }
        }
        return Some(max);
    }
    Some(v as i32)
}

/// A click (or a drag) at `lp`, in the dialog's client coordinates.
fn mouse(h: usize, lp: isize, down: bool) {
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    let Some(d) = state(h) else { return };
    let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    if down {
        for (id, custom, n) in [(COLOR_BOX1, false, 48usize), (COLOR_CUSTOM1, true, 16)] {
            let r = item_rect(h, id);
            if !inside(&r) {
                continue;
            }
            let (cx, cy) = (x - r.left - CELL_X, y - r.top - CELL_Y);
            if cx < 0 || cy < 0 || cx % STEP_X >= CELL_W || cy % STEP_Y >= CELL_H {
                return;
            }
            let i = (cy / STEP_Y * 8 + cx / STEP_X) as usize;
            if i >= n {
                return;
            }
            let c = if custom { d.cust[i] } else { BASIC[i] };
            if custom {
                d.cust_pos = i;
            }
            d.chosen = Some((custom, i));
            // SAFETY: a plain call.
            unsafe { SetFocus(GetDlgItem(h, id)) };
            set_color(h, c & 0xFF_FFFF, None);
            redraw(h, &[COLOR_BOX1, COLOR_CUSTOM1]);
            return;
        }
    }
    if !d.full {
        return;
    }
    let spec = item_rect(h, COLOR_RAINBOW);
    let bar = item_rect(h, COLOR_LUMSCROLL);
    // The client areas start a pixel inside (the static edge).
    let (sx, sy) = (x - spec.left - 1, y - spec.top - 1);
    let (by, bx) = (y - bar.top - 1, x - bar.left);
    let in_spec = (0..SPEC_W).contains(&sx) && (0..SPEC_H).contains(&sy);
    let in_bar = (1..=21).contains(&bx) && (0..SPEC_H).contains(&by);
    let what = if d.tracking != 0 {
        d.tracking
    } else if in_spec {
        1
    } else if in_bar {
        2
    } else {
        0
    };
    if what == 0 {
        return;
    }
    if down {
        d.tracking = what;
        // SAFETY: a plain call.
        unsafe { SetCapture(h) };
    }
    if what == 1 {
        let hh = sx.clamp(0, SPEC_W - 1) * 239 / (SPEC_W - 1);
        let s = 240 - sy.clamp(0, SPEC_H - 1) * 240 / (SPEC_H - 1);
        let l = d.l;
        d.chosen = None;
        set_color(h, from_hls(hh, l, s), Some((hh, l, s)));
    } else {
        let l = 240 - by.clamp(0, SPEC_H - 1) * 240 / (SPEC_H - 1);
        let (hh, s) = (d.h, d.s);
        d.chosen = None;
        set_color(h, from_hls(hh, l, s), Some((hh, l, s)));
    }
    redraw(h, &[COLOR_BOX1, COLOR_CUSTOM1]);
}

// ------------------------------------------------------------ drawing

fn fill(dc: usize, r: &Rect, c: u32) {
    // SAFETY: a brush made and freed here.
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

fn face() -> u32 {
    // SAFETY: a plain call (COLOR_BTNFACE).
    unsafe { GetSysColor(15) }
}

/// The statics the dialog draws: the cells, the spectrum, the bar and the
/// colour.
unsafe extern "system" fn painted(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PaintStruct::default();
            // SAFETY: our PAINTSTRUCT.
            let dc = unsafe { BeginPaint(h, &mut ps) };
            if dc != 0 {
                // SAFETY: plain calls.
                let (parent, id) = unsafe { (GetParent(h), GetDlgCtrlID(h)) };
                draw_static(parent, h, id, dc);
                // SAFETY: as above.
                unsafe { EndPaint(h, &ps) };
            }
            0
        }
        WM_GETDLGCODE => DLGC_WANTARROWS,
        WM_SETFOCUS | WM_KILLFOCUS => {
            // SAFETY: plain calls.
            unsafe { InvalidateRect(h, core::ptr::null(), 0) };
            // SAFETY: the static procedure underneath.
            unsafe { CallWindowProcW(STATIC_PROC.load(Ordering::Relaxed), h, msg, wp, lp) }
        }
        WM_KEYDOWN => {
            // SAFETY: plain calls.
            let (parent, id) = unsafe { (GetParent(h), GetDlgCtrlID(h)) };
            key(parent, id, wp as u32);
            0
        }
        // SAFETY: the static procedure underneath.
        _ => unsafe { CallWindowProcW(STATIC_PROC.load(Ordering::Relaxed), h, msg, wp, lp) },
    }
}

/// The arrow keys move among the cells of the focused static.
fn key(h: usize, id: i32, vk: u32) {
    let Some(d) = state(h) else { return };
    let custom = id == COLOR_CUSTOM1;
    if id != COLOR_BOX1 && !custom {
        return;
    }
    let (n, rows) = if custom { (16usize, 2usize) } else { (48, 6) };
    let at = match d.chosen {
        Some((c, i)) if c == custom => i,
        _ => 0,
    };
    let (row, col) = (at / 8, at % 8);
    let next = match vk {
        0x25 => row * 8 + (col + 7) % 8,  // left
        0x27 => row * 8 + (col + 1) % 8,  // right
        0x26 => ((row + rows - 1) % rows) * 8 + col, // up
        0x28 => ((row + 1) % rows) * 8 + col, // down
        _ => return,
    };
    if next >= n {
        return;
    }
    let c = if custom { d.cust[next] } else { BASIC[next] };
    if custom {
        d.cust_pos = next;
    }
    d.chosen = Some((custom, next));
    set_color(h, c & 0xFF_FFFF, None);
    redraw(h, &[COLOR_BOX1, COLOR_CUSTOM1]);
}

fn draw_static(h: usize, s: usize, id: i32, dc: usize) {
    let Some(d) = state(h) else { return };
    let mut cr = Rect::default();
    // SAFETY: a plain call.
    unsafe { GetClientRect(s, &mut cr) };
    match id {
        COLOR_BOX1 | COLOR_CUSTOM1 => {
            let custom = id == COLOR_CUSTOM1;
            fill(dc, &cr, face());
            let n = if custom { 16 } else { 48 };
            // SAFETY: a plain call.
            let focused = unsafe { GetFocus() } == s;
            for i in 0..n {
                let (x, y) = (CELL_X + (i as i32 % 8) * STEP_X, CELL_Y + (i as i32 / 8) * STEP_Y);
                let c = if custom { d.cust[i] } else { BASIC[i] } & 0xFF_FFFF;
                let r = Rect { left: x, top: y, right: x + CELL_W, bottom: y + CELL_H };
                // A sunken cell: dark above and left, light below and right.
                fill(dc, &r, rgb(0xA0A0A0));
                fill(dc, &Rect { left: x + 1, top: y + 1, right: x + CELL_W, bottom: y + CELL_H }, rgb(0xFFFFFF));
                fill(dc, &Rect { left: x + 1, top: y + 1, right: x + CELL_W - 1, bottom: y + CELL_H - 1 }, rgb(0x696969));
                fill(dc, &Rect { left: x + 2, top: y + 2, right: x + CELL_W - 1, bottom: y + CELL_H - 1 }, c);
                if d.chosen == Some((custom, i)) {
                    let o = Rect { left: x - 2, top: y - 2, right: x + CELL_W + 2, bottom: y + CELL_H + 2 };
                    frame(dc, &o, rgb(0x000000));
                    if focused {
                        let f = Rect { left: x - 3, top: y - 3, right: x + CELL_W + 3, bottom: y + CELL_H + 3 };
                        // SAFETY: a plain call.
                        unsafe { DrawFocusRect(dc, &f) };
                    }
                }
            }
        }
        COLOR_RAINBOW => {
            if d.spectrum.is_empty() {
                let mut px = Vec::with_capacity((SPEC_W * SPEC_H) as usize);
                for y in 0..SPEC_H {
                    let s = 240 - y * 240 / (SPEC_H - 1);
                    for x in 0..SPEC_W {
                        let c = from_hls(x * 239 / (SPEC_W - 1), 120, s);
                        px.push(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF));
                    }
                }
                d.spectrum = px;
            }
            blit(dc, 0, 0, SPEC_W, SPEC_H, &d.spectrum);
            // The cross at the current hue and saturation.
            let cx = d.h * (SPEC_W - 1) / 239;
            let cy = (240 - d.s) * (SPEC_H - 1) / 240;
            let k = rgb(0x000000);
            for (a, b) in [(-6, -2), (3, 7)] {
                fill(dc, &Rect { left: cx + a, top: cy - 1, right: cx + b, bottom: cy + 1 }, k);
                fill(dc, &Rect { left: cx - 1, top: cy + a, right: cx + 1, bottom: cy + b }, k);
            }
        }
        COLOR_LUMSCROLL => {
            let w = cr.right.max(1);
            let mut px = Vec::with_capacity((w * SPEC_H) as usize);
            for y in 0..SPEC_H {
                let c = from_hls(d.h, 240 - y * 240 / (SPEC_H - 1), d.s);
                let v = ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
                for _ in 0..w {
                    px.push(v);
                }
            }
            blit(dc, 0, 0, w, SPEC_H, &px);
        }
        COLOR_CURRENT => fill(dc, &cr, d.cur & 0xFF_FFFF),
        _ => {}
    }
}

/// A one-pixel outline.
fn frame(dc: usize, r: &Rect, c: u32) {
    fill(dc, &Rect { left: r.left, top: r.top, right: r.right, bottom: r.top + 1 }, c);
    fill(dc, &Rect { left: r.left, top: r.bottom - 1, right: r.right, bottom: r.bottom }, c);
    fill(dc, &Rect { left: r.left, top: r.top, right: r.left + 1, bottom: r.bottom }, c);
    fill(dc, &Rect { left: r.right - 1, top: r.top, right: r.right, bottom: r.bottom }, c);
}

/// 0x00RRGGBB pixels, `w` by `h`, top row first, to (x, y).
fn blit(dc: usize, x: i32, y: i32, w: i32, h: i32, px: &[u32]) {
    let bi = BitmapInfoHeader { size: 40, width: w, height: -h, planes: 1, bit_count: 32, ..Default::default() };
    // SAFETY: `px` holds w * h pixels in the layout the header says.
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            px.as_ptr() as *const u8,
            &bi as *const BitmapInfoHeader as *const u8,
            0,
        )
    };
}

/// The dialog's own drawing: the pointer beside the luminosity bar.
fn paint_dialog(h: usize) {
    let mut ps = PaintStruct::default();
    // SAFETY: our PAINTSTRUCT.
    let dc = unsafe { BeginPaint(h, &mut ps) };
    if dc == 0 {
        return;
    }
    if let Some(d) = state(h) {
        if d.full {
            let bar = item_rect(h, COLOR_LUMSCROLL);
            let y = bar.top + 1 + (240 - d.l) * (SPEC_H - 1) / 240;
            let x = bar.right + 1;
            // A small triangle pointing at the bar.
            for i in 0..6 {
                fill(dc, &Rect { left: x + i, top: y - i, right: x + i + 1, bottom: y + i + 1 }, rgb(0x000000));
            }
        }
    }
    // SAFETY: as above.
    unsafe { EndPaint(h, &ps) };
}

// ------------------------------------------------------------ exports

#[unsafe(no_mangle)]
pub extern "system" fn ChooseColorW(cc: *mut Cc) -> i32 {
    run(cc, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChooseColorA(cc: *mut Cc) -> i32 {
    run(cc, true)
}
