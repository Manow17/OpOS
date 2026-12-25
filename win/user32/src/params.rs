//! SystemParametersInfo, wide and ANSI, and SystemParametersInfoForDpi.
//!
//! The settings are the desktop's own: input and window dragging (windows
//! are dragged whole, hovering is 400 ms within 4 pixels, a wheel notch
//! scrolls 3 lines or characters), the work area (the screen less the
//! shell's dock: the shell sets it), and the non-client metrics, which agree
//! with the frames the compositor draws. What OpOS does not have (sticky
//! keys and the other helps of the keyboard, screen savers, pointer trails)
//! is off: a program may turn it off, as games do while they run, and put
//! back what it was; turning it on fails. Others fail with
//! ERROR_INVALID_PARAMETER.

use crate::dpi::{DPI, button, scale};
use crate::sys::*;
use crate::window;
use opos_winabi::frame;

const SPI_SETMOUSE: u32 = 0x0004;
const SPI_GETICONTITLELOGFONT: u32 = 0x001F;
const SPI_GETNONCLIENTMETRICS: u32 = 0x0029;
const SPI_GETMINIMIZEDMETRICS: u32 = 0x002B;
const SPI_GETICONMETRICS: u32 = 0x002D;
const SPI_SETWORKAREA: u32 = crate::display::SPI_SETWORKAREA as u32;
const SPI_GETWORKAREA: u32 = 0x0030;
const SPI_GETHIGHCONTRAST: u32 = 0x0042;
const SPI_GETANIMATION: u32 = 0x0048;
const SPI_GETMOUSE: u32 = 0x0003;
const SPI_SETMOUSESPEED: u32 = 0x0071;
const SPIF_SENDCHANGE: u32 = 2;
const SMTO_ABORTIFHUNG: u32 = 2;

/// The settings that are one number.
const NUMBERS: [(u32, u32); 46] = [
    (0x0001, 1),                       // SPI_GETBEEP
    (0x0005, 1),                       // SPI_GETBORDER
    (0x000A, 31),                      // SPI_GETKEYBOARDSPEED
    (0x000D, ICON_SPACING as u32),     // SPI_ICONHORIZONTALSPACING
    (0x000E, 0),                       // SPI_GETSCREENSAVETIMEOUT
    (0x0010, 0),                       // SPI_GETSCREENSAVEACTIVE
    (0x0016, 1),                       // SPI_GETKEYBOARDDELAY
    (0x0018, ICON_SPACING as u32),     // SPI_ICONVERTICALSPACING
    (0x0019, 1),                       // SPI_GETICONTITLEWRAP
    (0x001B, 0),                       // SPI_GETMENUDROPALIGNMENT
    (0x0026, 1),                       // SPI_GETDRAGFULLWINDOWS
    (0x0038, 0),                       // SPI_GETSHOWSOUNDS
    (0x0044, 0),                       // SPI_GETKEYBOARDPREF
    (0x0046, 0),                       // SPI_GETSCREENREADER
    (0x004A, 1),                       // SPI_GETFONTSMOOTHING
    (0x005E, 0),                       // SPI_GETMOUSETRAILS
    (0x005F, 0),                       // SPI_GETSNAPTODEFBUTTON
    (0x0062, 4),                       // SPI_GETMOUSEHOVERWIDTH (router.rs HOVER_SIZE)
    (0x0064, 4),                       // SPI_GETMOUSEHOVERHEIGHT
    (0x0066, crate::input::HOVER_MS),  // SPI_GETMOUSEHOVERTIME
    (0x0068, 3),                       // SPI_GETWHEELSCROLLLINES
    (0x006A, 400),                     // SPI_GETMENUSHOWDELAY
    (0x006C, 3),                       // SPI_GETWHEELSCROLLCHARS
    (0x0070, MOUSE_SPEED as u32),      // SPI_GETMOUSESPEED
    (0x0072, 0),                       // SPI_GETSCREENSAVERRUNNING
    (0x1000, 0),                       // SPI_GETACTIVEWINDOWTRACKING
    (0x1002, 0),                       // SPI_GETMENUANIMATION
    (0x1004, 0),                       // SPI_GETCOMBOBOXANIMATION
    (0x1006, 0),                       // SPI_GETLISTBOXSMOOTHSCROLLING
    (0x1008, 0),                       // SPI_GETGRADIENTCAPTIONS
    (0x100A, 0),                       // SPI_GETKEYBOARDCUES
    (0x100C, 0),                       // SPI_GETACTIVEWNDTRKZORDER
    (0x100E, 0),                       // SPI_GETHOTTRACKING
    (0x1012, 0),                       // SPI_GETMENUFADE
    (0x1014, 0),                       // SPI_GETSELECTIONFADE
    (0x1016, 0),                       // SPI_GETTOOLTIPANIMATION
    (0x1018, 0),                       // SPI_GETTOOLTIPFADE
    (0x101A, 0),                       // SPI_GETCURSORSHADOW
    (0x1022, 1),                       // SPI_GETFLATMENU
    (0x1024, 1),                       // SPI_GETDROPSHADOW
    (0x103E, 1),                       // SPI_GETUIEFFECTS
    (0x1042, 1),                       // SPI_GETCLIENTAREAANIMATION
    (0x2004, 7),                       // SPI_GETFOREGROUNDFLASHCOUNT
    (0x2006, 1),                       // SPI_GETCARETWIDTH
    (0x200A, 1),                       // SPI_GETFONTSMOOTHINGTYPE: FE_FONTSMOOTHINGSTANDARD
    (0x2016, 5),                       // SPI_GETMESSAGEDURATION
];

/// The pointer moves as the mouse does: the middle speed, no acceleration.
const MOUSE_SPEED: usize = 10;
const ICON_SPACING: i32 = 75;

/// What is always off, by the action that asks (the one after it sets) and
/// the size of its structure, which begins with that size and with flags,
/// the first of which means "on": filter, toggle, mouse and sticky keys,
/// and the time after which they end.
const HELPS: [(u32, u32); 5] = [(0x0032, 24), (0x0034, 8), (0x0036, 28), (0x003A, 8), (0x003C, 12)];
const ON: u32 = 1;

/// Turning off what is off: screen savers (their time, their use) and
/// pointer trails, with a plain number.
const OFF_ONLY: [u32; 3] = [0x000F, 0x0011, 0x005D];

/// The fonts of the non-client area (the caption's, the menu's, the
/// status bar's, message boxes' and icon titles'): Windows 11's, Segoe UI
/// at 9 points (-12 at 96 DPI), which gdi32 draws with Op Sans.
const NC_FONT_HEIGHT: i32 = -12;
const NC_FONT_FACE: &str = "Segoe UI";

/// Writes a LOGFONTW (`wide`) or LOGFONTA of the non-client font for `dpi`
/// at `p`; returns its size.
///
/// # Safety
/// `p` must have room for it (92 or 60 bytes).
unsafe fn write_nc_font(p: *mut u8, wide: bool, dpi: u32) -> usize {
    let mut b = [0u8; 92];
    b[0..4].copy_from_slice(&scale(NC_FONT_HEIGHT, dpi).to_le_bytes());
    b[16..20].copy_from_slice(&400i32.to_le_bytes()); // FW_NORMAL
    b[23] = 1; // DEFAULT_CHARSET
    let n = if wide {
        for (i, c) in NC_FONT_FACE.encode_utf16().enumerate() {
            b[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes());
        }
        92
    } else {
        b[28..28 + NC_FONT_FACE.len()].copy_from_slice(NC_FONT_FACE.as_bytes());
        60
    };
    // SAFETY: the caller's room.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p, n) };
    n
}

/// SPI_GETNONCLIENTMETRICS into the caller's NONCLIENTMETRICSW (`wide`)
/// or NONCLIENTMETRICSA: the sizes OpOS's frames have (as Windows 11's at
/// 96 DPI, see opos_winabi::frame) and the non-client fonts, scaled to
/// `dpi`. The structure must say its size: with iPaddedBorderWidth (Windows
/// Vista's) or without; any other fails (leaving the last error alone, as
/// Windows does).
///
/// # Safety
/// `p` must point at the caller's structure.
unsafe fn nonclient_metrics(p: *mut u8, wide: bool, dpi: u32) -> i32 {
    let font = if wide { 92 } else { 60 };
    let full = 24 + 8 + 8 + 5 * font + 4;
    // SAFETY: the caller's structure starts with its size.
    let size = unsafe { p.cast::<u32>().read_unaligned() } as usize;
    if size != full && size != full - 4 {
        return 0;
    }
    let put = |at: usize, v: i32| {
        // SAFETY: inside the caller's structure (`size` bytes).
        unsafe { p.add(at).cast::<i32>().write_unaligned(scale(v, dpi)) };
    };
    // Programs made before Vista are told the padding is part of the
    // border (measured: 5 for them, 1 otherwise).
    put(4, frame::CX_BORDER + if window::legacy() { frame::CX_PADDEDBORDER } else { 0 });
    put(8, window::CX_VSCROLL);
    put(12, window::CX_VSCROLL);
    // SAFETY: as above.
    unsafe { p.add(16).cast::<i32>().write_unaligned(button(dpi)) };
    put(20, frame::CY_SIZE);
    let mut at = 24;
    // SAFETY: room for each font, as the size says.
    unsafe {
        at += write_nc_font(p.add(at), wide, dpi);
        put(at, frame::CY_SIZE);
        put(at + 4, frame::CY_SIZE);
        at += 8;
        at += write_nc_font(p.add(at), wide, dpi);
        put(at, window::CX_MENUSIZE);
        put(at + 4, window::CX_MENUSIZE);
        at += 8;
        for _ in 0..3 {
            at += write_nc_font(p.add(at), wide, dpi);
        }
    }
    if size == full {
        put(at, window::GetSystemMetrics(92));
    }
    1
}

/// What depends on the DPI, for one (None: `action` does not): the
/// non-client metrics, the icons' and their titles' font.
///
/// # Safety
/// `out` must be null or point at what `action` asks for.
unsafe fn for_dpi(action: u32, out: *mut u8, wide: bool, dpi: u32) -> Option<i32> {
    if !matches!(action, SPI_GETNONCLIENTMETRICS | SPI_GETICONMETRICS | SPI_GETICONTITLELOGFONT) {
        return None;
    }
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return Some(0);
    }
    // SAFETY: the caller's structure; ICONMETRICS begins with its size, then
    // the spacings, whether titles wrap, and the font.
    unsafe {
        match action {
            SPI_GETNONCLIENTMETRICS => return Some(nonclient_metrics(out, wide, dpi)),
            SPI_GETICONMETRICS => {
                if out.cast::<u32>().read_unaligned() != if wide { 108 } else { 76 } {
                    return Some(0);
                }
                let spacing = scale(ICON_SPACING, dpi);
                out.add(4).cast::<[i32; 3]>().write_unaligned([spacing, spacing, 1]);
                write_nc_font(out.add(16), wide, dpi);
            }
            _ => {
                write_nc_font(out, wide, dpi);
            }
        }
    }
    Some(1)
}

/// The structures that begin with their size, which must be `size`, and
/// whose other words are `rest`: a wrong size fails with the last error left
/// alone.
///
/// # Safety
/// `out` points at a structure that begins with its size.
unsafe fn sized(out: *mut u32, size: u32, rest: &[u32]) -> i32 {
    // SAFETY: the caller's structure, `size` bytes if it says so.
    unsafe {
        if out.read_unaligned() != size {
            return 0;
        }
        for i in 1..size as usize / 4 {
            out.add(i).write_unaligned(rest.get(i - 1).copied().unwrap_or(0));
        }
    }
    1
}

/// SPI_SETWORKAREA.
fn set_work_area(r: &[i32; 4], change: u32) -> i32 {
    let done = crate::shell::set_work_area(r);
    if done && change & SPIF_SENDCHANGE != 0 {
        // Each process fits its windows to it as it hears of it.
        // SAFETY: a message without a string.
        unsafe { crate::message::SendMessageTimeoutW(crate::message::HWND_BROADCAST, window::WM_SETTINGCHANGE, SPI_SETWORKAREA as usize, 0, SMTO_ABORTIFHUNG, 1000, core::ptr::null_mut()) };
    }
    i32::from(done)
}

/// SystemParametersInfo, wide or ANSI (the structures holding text
/// differ).
///
/// # Safety
/// `out` must be null or point at what `action` asks for.
unsafe fn system_parameters(action: u32, param: u32, out: *mut u32, change: u32, wide: bool) -> i32 {
    // SAFETY: the caller's structure.
    if let Some(r) = unsafe { for_dpi(action, out.cast(), wide, DPI) } {
        return r;
    }
    let allowed = match action {
        SPI_SETMOUSESPEED => Some(out as usize == MOUSE_SPEED),
        a if OFF_ONLY.contains(&a) => Some(param == 0),
        _ => None,
    };
    if allowed == Some(true) {
        return 1;
    }
    if allowed.is_some() || out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structures: what each action takes.
    unsafe {
        if let Some(&(_, v)) = NUMBERS.iter().find(|n| n.0 == action) {
            out.write_unaligned(v);
            return 1;
        }
        if let Some(&(_, size)) = HELPS.iter().find(|h| h.0 == action) {
            return sized(out, size, &[]);
        }
        let sets_off = HELPS.iter().any(|h| h.0 + 1 == action && out.read_unaligned() == h.1 && out.add(1).read_unaligned() & ON == 0);
        match action {
            _ if sets_off => 1,
            SPI_GETMOUSE => {
                out.cast::<[u32; 3]>().write_unaligned([0; 3]);
                1
            }
            SPI_SETMOUSE if out.add(2).read_unaligned() == 0 => 1,
            // Windows 11 says 154 wide, with SM_CXMINIMIZED 160.
            SPI_GETMINIMIZEDMETRICS => sized(out, 20, &[154, 0, 0, window::ARW_HIDE as u32]),
            SPI_GETHIGHCONTRAST => sized(out, 16, &[]),
            SPI_GETANIMATION => sized(out, 8, &[1]),
            SPI_GETWORKAREA => {
                out.cast::<[i32; 4]>().write_unaligned(crate::shell::work_area());
                1
            }
            SPI_SETWORKAREA => set_work_area(&out.cast::<[i32; 4]>().read_unaligned(), change),
            _ => {
                set_error(ERROR_INVALID_PARAMETER);
                0
            }
        }
    }
}

/// # Safety
/// `out` must be null or point at what `action` asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoW(action: u32, param: u32, out: *mut u32, change: u32) -> i32 {
    // SAFETY: the caller's structures.
    unsafe { system_parameters(action, param, out, change, true) }
}

/// # Safety
/// `out` must be null or point at what `action` asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoA(action: u32, param: u32, out: *mut u32, change: u32) -> i32 {
    // SAFETY: the caller's structures (ANSI where they hold text).
    unsafe { system_parameters(action, param, out, change, false) }
}

/// # Safety
/// `out` must be null or point at what `action` asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoForDpi(action: u32, _param: u32, out: *mut u8, _change: u32, dpi: u32) -> i32 {
    // SAFETY: the caller's structure, a wide one.
    unsafe { for_dpi(action, out, true, dpi) }.unwrap_or_else(|| {
        set_error(ERROR_INVALID_PARAMETER);
        0
    })
}
