//! The system's own colours, sizes and fonts, which programs may ask of "no
//! theme" too; and whether programs are in the dark mode.
//!
//! Measured on Windows 11 (win/tests/c/uxnone.c): a null theme means user32's
//! values; SM_CXSIZE answers a caption button's height; only flat menus are a
//! system flag; a theme that is none gives 0.

use crate::sys::*;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::user::{DS_LIGHT_APPS, DS_LIGHT_SYSTEM, SH_DESKTOP};

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, window: usize, a: usize, b: usize, out: usize) -> i32;
}

const TMT_FLATMENUS: i32 = 1001;
const SPI_GETICONTITLELOGFONT: u32 = 0x1F;
const SPI_GETNONCLIENTMETRICS: u32 = 0x29;
const SPI_GETFLATMENU: u32 = 0x1022;
const SM_CXSIZE: i32 = 30;
const SM_CYSIZE: i32 = 31;

/// GetThemeSysColor.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysColor(theme: usize, index: i32) -> u32 {
    // SAFETY: a plain call.
    if theme == 0 { unsafe { GetSysColor(index) } } else { 0 }
}

/// GetThemeSysColorBrush.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysColorBrush(theme: usize, index: i32) -> usize {
    // SAFETY: a plain call.
    if theme == 0 { unsafe { GetSysColorBrush(index) } } else { 0 }
}

/// GetThemeSysSize.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysSize(theme: usize, index: i32) -> i32 {
    // SAFETY: a plain call.
    if theme == 0 { unsafe { GetSystemMetrics(if index == SM_CXSIZE { SM_CYSIZE } else { index }) } } else { 0 }
}

/// GetThemeSysBool.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysBool(theme: usize, flag: i32) -> i32 {
    let mut on = 0;
    if theme == 0 && flag == TMT_FLATMENUS {
        // SAFETY: a BOOL to fill.
        unsafe { SystemParametersInfoW(SPI_GETFLATMENU, 0, (&raw mut on).cast(), 0) };
    }
    on
}

/// LOGFONTW.
type Font = [u8; 92];

/// The system's font TMT_CAPTIONFONT (801) to TMT_ICONTITLEFONT (806).
fn system_font(which: i32) -> Option<Font> {
    /// NONCLIENTMETRICSW with its last number, and where each font is.
    const METRICS: usize = 504;
    const FONTS: [usize; 5] = [24, 124, 224, 316, 408];
    let mut font = [0; size_of::<Font>()];
    if which == 806 {
        // SAFETY: a LOGFONTW to fill.
        return (unsafe { SystemParametersInfoW(SPI_GETICONTITLELOGFONT, font.len() as u32, font.as_mut_ptr(), 0) } != 0).then_some(font);
    }
    let at = *FONTS.get(usize::try_from(which - 801).ok()?)?;
    let mut metrics = [0_u32; METRICS / 4];
    metrics[0] = METRICS as u32;
    // SAFETY: the structure with its size; the font lies inside it.
    unsafe {
        if SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, METRICS as u32, metrics.as_mut_ptr().cast(), 0) == 0 {
            return None;
        }
        font = metrics.as_ptr().cast::<u8>().add(at).cast::<Font>().read();
    }
    Some(font)
}

/// GetThemeSysFont.
///
/// # Safety
/// `font` is null or a LOGFONTW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThemeSysFont(theme: usize, which: i32, font: *mut Font) -> i32 {
    if theme != 0 {
        return E_HANDLE;
    }
    match system_font(which) {
        Some(found) if !font.is_null() => {
            // SAFETY: the caller's pointer.
            unsafe { font.write(found) };
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// Whether one of the desktop's settings is off.
fn off(setting: u32) -> u8 {
    let mut settings = 0_u64;
    // SAFETY: the kernel fills the local.
    unsafe { NtUserShell(SH_DESKTOP as usize, 0, 0, 0, &raw mut settings as usize) };
    (settings as u32 & setting == 0).into()
}

/// ShouldAppsUseDarkMode (ordinal 132).
#[unsafe(no_mangle)]
pub extern "system" fn ShouldAppsUseDarkMode() -> u8 {
    off(DS_LIGHT_APPS)
}

/// ShouldSystemUseDarkMode (ordinal 138).
#[unsafe(no_mangle)]
pub extern "system" fn ShouldSystemUseDarkMode() -> u8 {
    off(DS_LIGHT_SYSTEM)
}

/// SetPreferredAppMode (ordinal 135): the mode until now. Menus are drawn as
/// the desktop's settings say, whatever a program prefers.
#[unsafe(no_mangle)]
pub extern "system" fn SetPreferredAppMode(mode: u32) -> u32 {
    static MODE: AtomicU32 = AtomicU32::new(0);
    MODE.swap(mode, Ordering::Relaxed)
}
