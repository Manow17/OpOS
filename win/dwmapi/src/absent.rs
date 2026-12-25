//! What OpOS's compositor does not have: live thumbnails of windows, the
//! shell's previews, legacy frame timing, the MIL connection of WPF.
//!
//! The errors are Windows 11's for wrong arguments
//! (win/tests/c/dwmcompose.c); where Windows would do the thing, it is
//! E_NOTIMPL.

use crate::sys::*;

/// DwmDefWindowProc: hit-tests the caption buttons over an extended frame.
/// The frame is never the program's here, so no message is ever handled.
#[unsafe(no_mangle)]
pub extern "system" fn DwmDefWindowProc(_window: usize, _message: u32, _w: usize, _l: isize, _result: *mut isize) -> i32 {
    0
}

/// DwmRegisterThumbnail: no window shows another's.
#[unsafe(no_mangle)]
pub extern "system" fn DwmRegisterThumbnail(to: usize, from: usize, thumbnail: *mut usize) -> i32 {
    if to == from || thumbnail.is_null() || !is_top(to) || !is_top(from) { E_INVALIDARG } else { E_NOTIMPL }
}

/// DwmSetIconicThumbnail: the dock shows none.
#[unsafe(no_mangle)]
pub extern "system" fn DwmSetIconicThumbnail(window: usize, bitmap: usize, _flags: u32) -> i32 {
    if bitmap == 0 || !is_top(window) { E_INVALIDARG } else { E_NOTIMPL }
}

/// DwmSetIconicLivePreviewBitmap: the dock shows none.
#[unsafe(no_mangle)]
pub extern "system" fn DwmSetIconicLivePreviewBitmap(window: usize, bitmap: usize, _client: *const i32, _flags: u32) -> i32 {
    if bitmap == 0 || !is_top(window) { E_INVALIDARG } else { E_NOTIMPL }
}

/// DwmGetTransportAttributes: the desktop is this computer's own.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetTransportAttributes(remote: *mut i32, connected: *mut i32, generation: *mut u32) -> i32 {
    if remote.is_null() || connected.is_null() || generation.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        remote.write(0);
        connected.write(1);
        generation.write(1);
    }
    S_OK
}

macro_rules! always {
    ($($(#[$doc:meta])* $name:ident($($t:ty),*) = $answer:expr;)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $t),*) -> i32 {
            $answer
        }
    )*};
}

always! {
    /// DwmUnregisterThumbnail: there are none.
    DwmUnregisterThumbnail(usize) = E_INVALIDARG;
    /// DwmUpdateThumbnailProperties: there are none.
    DwmUpdateThumbnailProperties(usize, usize) = E_INVALIDARG;
    /// DwmQueryThumbnailSourceSize: there are none.
    DwmQueryThumbnailSourceSize(usize, *mut [i32; 2]) = E_INVALIDARG;
    /// DwmInvalidateIconicBitmaps: none is kept, so none is stale.
    DwmInvalidateIconicBitmaps(usize) = S_OK;
    /// DwmEnableMMCSS: the compositor's priority is its own affair.
    DwmEnableMMCSS(i32) = E_NOTIMPL;
    /// DwmSetPresentParameters: gone on Windows since 8 too.
    DwmSetPresentParameters(usize, usize) = E_NOTIMPL;
    /// DwmSetDxFrameDuration: gone on Windows since 8 too.
    DwmSetDxFrameDuration(usize, i32) = E_NOTIMPL;
    /// DwmModifyPreviousDxFrameDuration: gone on Windows since 8 too.
    DwmModifyPreviousDxFrameDuration(usize, i32, i32) = E_NOTIMPL;
    /// DwmAttachMilContent: gone on Windows since 8 too.
    DwmAttachMilContent(usize) = DWM_E_COMPOSITIONDISABLED;
    /// DwmDetachMilContent: gone on Windows since 8 too.
    DwmDetachMilContent(usize) = DWM_E_COMPOSITIONDISABLED;
    /// DwmGetGraphicsStreamClient: gone on Windows since 8 too.
    DwmGetGraphicsStreamClient(u32, usize) = DWM_E_COMPOSITIONDISABLED;
    /// DwmGetGraphicsStreamTransformHint: gone on Windows since 8 too.
    DwmGetGraphicsStreamTransformHint(u32, usize) = DWM_E_COMPOSITIONDISABLED;
}
