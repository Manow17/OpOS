//! The composition itself: whether there is one, its clock, how a window's
//! client area is laid over the desktop.
//!
//! OpOS's compositor (desktop/compositor) draws every window from its own
//! surface, one frame per frame of the display's clock, as Windows since 8:
//! composition is always on and cannot be turned off. Measured on Windows
//! 11 (win/tests/c/dwmcompose.c): DwmFlush returns when the next frame
//! begins; the timing is the desktop's only, a window's is E_INVALIDARG.

use crate::sys::*;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::frame;
use opos_winabi::gui::{DisplayInfo, FrameInfo, INFO};
use opos_winabi::user::{CA_ALPHA, CA_SHADOW, accent_of};

const GWL_STYLE: i32 = -16;
const DWM_BB_ENABLE: u32 = 0x1;
const DWM_BB_ALL: u32 = 0x7;

/// The display, opened when it is first asked for.
fn display() -> Option<usize> {
    static DISPLAY: AtomicUsize = AtomicUsize::new(0);
    let known = DISPLAY.load(Ordering::Acquire);
    if known != 0 {
        return Some(known);
    }
    let mut handle = 0;
    // SAFETY: a local for the handle and no other answer.
    let status = unsafe { OpOpenDisplay(&mut handle, 0, core::ptr::null_mut(), 0) };
    if status < 0 {
        return None;
    }
    match DISPLAY.compare_exchange(0, handle, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Some(handle),
        Err(first) => {
            // SAFETY: another thread was faster; this one is not needed.
            unsafe { CloseHandle(handle) };
            Some(first)
        }
    }
}

/// Waits until frame `after + 1` has begun; `u64::MAX` for the next one.
fn wait(after: u64) -> Option<FrameInfo> {
    let mut frame = FrameInfo::default();
    // SAFETY: the kernel fills the local; no timeout.
    let status = unsafe { OpWaitForFrame(display()?, after, (&raw mut frame).cast(), core::ptr::null()) };
    (status >= 0).then_some(frame)
}

/// DwmIsCompositionEnabled: always.
///
/// # Safety
/// `enabled` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32 {
    if enabled.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe { enabled.write(1) };
    S_OK
}

/// DwmEnableComposition: since Windows 8 it does nothing and succeeds.
#[unsafe(no_mangle)]
pub extern "system" fn DwmEnableComposition(_action: u32) -> i32 {
    S_OK
}

/// DwmFlush: returns when the next frame begins.
#[unsafe(no_mangle)]
pub extern "system" fn DwmFlush() -> i32 {
    if wait(u64::MAX).is_some() { S_OK } else { DWM_E_COMPOSITIONDISABLED }
}

/// DWM_TIMING_INFO as this DLL fills it; the counts of what was late,
/// dropped or missed are not kept and stay 0.
#[repr(C, packed)]
pub struct Timing {
    size: u32,
    refresh_rate: [u32; 2],
    refresh_period: u64,
    compose_rate: [u32; 2],
    vertical_blank: u64,
    refresh: u64,
    dx_refresh: u32,
    composed_at: u64,
    frame: u64,
    dx_present: u32,
    refresh_of_frame: u64,
    rest: [u8; 216],
}

const _: () = assert!(size_of::<Timing>() == 292);

/// DwmGetCompositionTimingInfo.
///
/// # Safety
/// `timing` is null or a DWM_TIMING_INFO with its size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetCompositionTimingInfo(window: usize, timing: *mut Timing) -> i32 {
    if window != 0 || timing.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the size is the first number of the caller's structure.
    if unsafe { timing.cast::<u32>().read_unaligned() } as usize != size_of::<Timing>() {
        return WRONG_SIZE;
    }
    let mut info = DisplayInfo::default();
    let Some(handle) = display() else { return DWM_E_COMPOSITIONDISABLED };
    // SAFETY: the kernel fills the local.
    let status = unsafe { OpQueryDisplay(handle, INFO, (&raw mut info).cast(), size_of::<DisplayInfo>() as u32, core::ptr::null_mut()) };
    if status < 0 {
        return DWM_E_COMPOSITIONDISABLED;
    }
    // The frame under way has begun, so this does not wait.
    let Some(now) = wait(info.frame.saturating_sub(1)) else { return DWM_E_COMPOSITIONDISABLED };
    let rate = [info.refresh_mhz, 1000];
    let filled = Timing {
        size: size_of::<Timing>() as u32,
        refresh_rate: rate,
        refresh_period: info.frame_period,
        compose_rate: rate,
        vertical_blank: now.start,
        refresh: now.frame,
        dx_refresh: now.frame as u32,
        composed_at: now.start,
        frame: now.frame,
        dx_present: 0,
        refresh_of_frame: now.frame,
        rest: [0; 216],
    };
    // SAFETY: the caller's structure, whose size was checked.
    unsafe { timing.write_unaligned(filled) };
    S_OK
}

/// DwmGetColorizationColor: the desktop's accent colour.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetColorizationColor(color: *mut u32, opaque: *mut i32) -> i32 {
    if color.is_null() || opaque.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        color.write(0xFF00_0000 | accent_of(desktop()));
        opaque.write(1);
    }
    S_OK
}

/// DwmExtendFrameIntoClientArea. Negative margins make the whole window
/// glass: its pixels' own alpha counts. A window without a frame gets the
/// frame's shadow for any margin, which is what programs that draw their
/// own frame want of it. There is no glass along single sides.
///
/// # Safety
/// `margins` is four numbers: left, right, top, bottom.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmExtendFrameIntoClientArea(window: usize, margins: *const [i32; 4]) -> i32 {
    if margins.is_null() || !is_top(window) {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's margins; a plain call.
    let (margins, style) = unsafe { (margins.read_unaligned(), GetWindowLongW(window, GWL_STYLE) as u32) };
    let framed = style & frame::WS_CAPTION == frame::WS_CAPTION;
    let look = if margins.iter().any(|&m| m < 0) {
        CA_ALPHA
    } else if margins == [0; 4] {
        0
    } else if framed {
        return E_NOTIMPL;
    } else {
        CA_SHADOW
    };
    compose(window, CA_ALPHA | CA_SHADOW, look)
}

/// DwmEnableBlurBehindWindow: the window's pixels' own alpha counts or
/// not; nothing is blurred, as on Windows since 8.
///
/// # Safety
/// `blur` is a DWM_BLURBEHIND: flags, whether, a region, whether when
/// maximized.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmEnableBlurBehindWindow(window: usize, blur: *const u32) -> i32 {
    if blur.is_null() || !is_top(window) {
        return E_INVALIDARG;
    }
    // SAFETY: the structure's first two numbers.
    let (flags, on) = unsafe { (blur.read_unaligned(), blur.add(1).read_unaligned() != 0) };
    if flags & DWM_BB_ALL == 0 || flags & !DWM_BB_ALL != 0 {
        return E_INVALIDARG;
    }
    if flags & DWM_BB_ENABLE == 0 {
        return S_OK;
    }
    compose(window, CA_ALPHA, if on { CA_ALPHA } else { 0 })
}
