//! Visual styles: there are none. user32 draws the controls in OpOS's own
//! theme, and nothing else can be drawn in it part by part, so programs are
//! told that styles are off and draw their own parts the classic way.
//!
//! The errors are Windows 11's (win/tests/c/uxnone.c): a class without a
//! theme is ERROR_NOT_FOUND's HRESULT as last error, a handle that is none
//! ERROR_INVALID_HANDLE's in all that takes one, and nothing is stored.

use crate::sys::*;
use core::sync::atomic::{AtomicU32, Ordering};

/// STAP_ALLOW_NONCLIENT and STAP_ALLOW_CONTROLS, what a program starts with.
static PROPERTIES: AtomicU32 = AtomicU32::new(3);

/// SetThemeAppProperties.
#[unsafe(no_mangle)]
pub extern "system" fn SetThemeAppProperties(flags: u32) {
    PROPERTIES.store(flags, Ordering::Relaxed);
}

/// GetThemeAppProperties.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeAppProperties() -> u32 {
    PROPERTIES.load(Ordering::Relaxed)
}

/// Null, with the HRESULT Windows leaves for a class without a theme.
///
/// # Safety
/// `classes` is null or a NUL-terminated string.
unsafe fn open(window: usize, classes: *const u16) -> usize {
    let error = if classes.is_null() {
        E_POINTER
    } else if window != 0 && !is_window(window) {
        E_HANDLE as u32
    // SAFETY: the caller's string has at least its NUL.
    } else if unsafe { classes.read_unaligned() } == 0 {
        E_INVALIDARG as u32
    } else {
        E_NOT_FOUND as u32
    };
    // SAFETY: a plain call.
    unsafe { SetLastError(error) };
    0
}

/// OpenThemeData: no class has a theme.
///
/// # Safety
/// `classes` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThemeData(window: usize, classes: *const u16) -> usize {
    // SAFETY: the caller's string.
    unsafe { open(window, classes) }
}

/// OpenThemeDataEx: no class has a theme.
///
/// # Safety
/// `classes` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThemeDataEx(window: usize, classes: *const u16, _flags: u32) -> usize {
    // SAFETY: the caller's string.
    unsafe { open(window, classes) }
}

/// OpenThemeDataForDpi: no class has a theme.
///
/// # Safety
/// `classes` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThemeDataForDpi(window: usize, classes: *const u16, _dpi: u32) -> usize {
    // SAFETY: the caller's string.
    unsafe { open(window, classes) }
}

/// SetWindowTheme: a window's classes may have other names in a theme; there
/// is none to look them up in.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowTheme(window: usize, _application: *const u16, _classes: *const u16) -> i32 {
    if is_window(window) { S_OK } else { E_HANDLE }
}

/// SetWindowThemeAttribute: the caption always has its title, icon and
/// menu, so only what asks for that succeeds.
///
/// # Safety
/// `options` is null or a WTA_OPTIONS: the flags and which of them count.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowThemeAttribute(window: usize, attribute: u32, options: *const [u32; 2], size: u32) -> i32 {
    const WTA_NONCLIENT: u32 = 1;
    if attribute != WTA_NONCLIENT || options.is_null() || size as usize != size_of::<[u32; 2]>() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's structure, whose size was checked.
    let [flags, mask] = unsafe { options.read_unaligned() };
    match flags & mask {
        0 => S_OK,
        _ if is_window(window) => E_NOTIMPL,
        _ => E_FAIL,
    }
}

/// EnableThemeDialogTexture: a dialog's background is the same everywhere.
#[unsafe(no_mangle)]
pub extern "system" fn EnableThemeDialogTexture(window: usize, _flags: u32) -> i32 {
    /// HRESULT_FROM_WIN32(ERROR_INVALID_WINDOW_HANDLE).
    const NO_WINDOW: i32 = 0x8007_0578_u32 as i32;
    if is_window(window) { S_OK } else { NO_WINDOW }
}

macro_rules! nothing {
    ($($(#[$doc:meta])* $name:ident($($t:ty),*) -> $r:ty = $answer:expr;)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $t),*) -> $r {
            $answer
        }
    )*};
}

nothing! {
    /// IsThemeActive: no.
    IsThemeActive() -> i32 = 0;
    /// IsAppThemed: no.
    IsAppThemed() -> i32 = 0;
    /// IsCompositionActive: always (dwmapi's DwmIsCompositionEnabled).
    IsCompositionActive() -> i32 = 1;
    /// EnableTheming: styles cannot be switched on or off.
    EnableTheming(i32) -> i32 = E_NOTIMPL;
    /// GetCurrentThemeName: there is no theme's file.
    GetCurrentThemeName(*mut u16, i32, *mut u16, i32, *mut u16, i32) -> i32 = E_NOT_FOUND;
    /// GetThemeDocumentationProperty: there is no theme's file.
    GetThemeDocumentationProperty(*const u16, *const u16, *mut u16, i32) -> i32 = 0x8007_0002_u32 as i32;
    /// GetWindowTheme: no window has one.
    GetWindowTheme(usize) -> usize = 0;
    /// IsThemeDialogTextureEnabled: there is no texture.
    IsThemeDialogTextureEnabled(usize) -> i32 = 0;
    /// CloseThemeData: no theme is open.
    CloseThemeData(usize) -> i32 = E_HANDLE;
    /// DrawThemeBackground: no theme is open.
    DrawThemeBackground(usize, usize, i32, i32, *const Rect, *const Rect) -> i32 = E_HANDLE;
    /// DrawThemeBackgroundEx: no theme is open.
    DrawThemeBackgroundEx(usize, usize, i32, i32, *const Rect, usize) -> i32 = E_HANDLE;
    /// DrawThemeText: no theme is open.
    DrawThemeText(usize, usize, i32, i32, *const u16, i32, u32, u32, *const Rect) -> i32 = E_HANDLE;
    /// DrawThemeTextEx: no theme is open.
    DrawThemeTextEx(usize, usize, i32, i32, *const u16, i32, u32, *mut Rect, usize) -> i32 = E_HANDLE;
    /// DrawThemeEdge: no theme is open.
    DrawThemeEdge(usize, usize, i32, i32, *const Rect, u32, u32, *mut Rect) -> i32 = E_HANDLE;
    /// DrawThemeIcon: no theme is open.
    DrawThemeIcon(usize, usize, i32, i32, *const Rect, usize, i32) -> i32 = E_HANDLE;
    /// GetThemePartSize: no theme is open.
    GetThemePartSize(usize, usize, i32, i32, *const Rect, i32, *mut [i32; 2]) -> i32 = E_HANDLE;
    /// GetThemeBackgroundContentRect: no theme is open.
    GetThemeBackgroundContentRect(usize, usize, i32, i32, *const Rect, *mut Rect) -> i32 = E_HANDLE;
    /// GetThemeBackgroundExtent: no theme is open.
    GetThemeBackgroundExtent(usize, usize, i32, i32, *const Rect, *mut Rect) -> i32 = E_HANDLE;
    /// GetThemeBackgroundRegion: no theme is open.
    GetThemeBackgroundRegion(usize, usize, i32, i32, *const Rect, *mut usize) -> i32 = E_HANDLE;
    /// HitTestThemeBackground: no theme is open.
    HitTestThemeBackground(usize, usize, i32, i32, u32, *const Rect, usize, u64, *mut u16) -> i32 = E_HANDLE;
    /// GetThemeTextExtent: no theme is open.
    GetThemeTextExtent(usize, usize, i32, i32, *const u16, i32, u32, *const Rect, *mut Rect) -> i32 = E_HANDLE;
    /// GetThemeTextMetrics: no theme is open.
    GetThemeTextMetrics(usize, usize, i32, i32, usize) -> i32 = E_HANDLE;
    /// GetThemeColor: no theme is open.
    GetThemeColor(usize, i32, i32, i32, *mut u32) -> i32 = E_HANDLE;
    /// GetThemeInt: no theme is open.
    GetThemeInt(usize, i32, i32, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeEnumValue: no theme is open.
    GetThemeEnumValue(usize, i32, i32, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeBool: no theme is open.
    GetThemeBool(usize, i32, i32, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeMetric: no theme is open.
    GetThemeMetric(usize, usize, i32, i32, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeMargins: no theme is open.
    GetThemeMargins(usize, usize, i32, i32, i32, *const Rect, *mut Rect) -> i32 = E_HANDLE;
    /// GetThemeFont: no theme is open.
    GetThemeFont(usize, usize, i32, i32, i32, usize) -> i32 = E_HANDLE;
    /// GetThemeRect: no theme is open.
    GetThemeRect(usize, i32, i32, i32, *mut Rect) -> i32 = E_HANDLE;
    /// GetThemePosition: no theme is open.
    GetThemePosition(usize, i32, i32, i32, *mut [i32; 2]) -> i32 = E_HANDLE;
    /// GetThemeString: no theme is open.
    GetThemeString(usize, i32, i32, i32, *mut u16, i32) -> i32 = E_HANDLE;
    /// GetThemeFilename: no theme is open.
    GetThemeFilename(usize, i32, i32, i32, *mut u16, i32) -> i32 = E_HANDLE;
    /// GetThemeIntList: no theme is open.
    GetThemeIntList(usize, i32, i32, i32, usize) -> i32 = E_HANDLE;
    /// GetThemePropertyOrigin: no theme is open.
    GetThemePropertyOrigin(usize, i32, i32, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeTransitionDuration: no theme is open.
    GetThemeTransitionDuration(usize, i32, i32, i32, i32, *mut u32) -> i32 = E_HANDLE;
    /// GetThemeStream: no theme is open.
    GetThemeStream(usize, i32, i32, i32, *mut usize, *mut u32, usize) -> i32 = E_HANDLE;
    /// GetThemeBitmap: no theme is open.
    GetThemeBitmap(usize, i32, i32, i32, u32, *mut usize) -> i32 = E_HANDLE;
    /// GetThemeSysInt: no theme is open.
    GetThemeSysInt(usize, i32, *mut i32) -> i32 = E_HANDLE;
    /// GetThemeSysString: no theme is open.
    GetThemeSysString(usize, i32, *mut u16, i32) -> i32 = E_HANDLE;
    /// IsThemePartDefined: no theme is open.
    IsThemePartDefined(usize, i32, i32) -> i32 = 0;
    /// IsThemeBackgroundPartiallyTransparent: no theme is open.
    IsThemeBackgroundPartiallyTransparent(usize, i32, i32) -> i32 = 0;
}
