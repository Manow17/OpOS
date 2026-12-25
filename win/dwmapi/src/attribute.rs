//! DwmGetWindowAttribute and DwmSetWindowAttribute.
//!
//! Measured on Windows 11 with windows that are never shown
//! (win/tests/c/dwmattr.c): a window that is none, a child or the desktop
//! is ERROR_INVALID_HANDLE's HRESULT; attributes that can only be set, or
//! only be read, and unknown ones are E_INVALIDARG the other way; a value
//! too small for a rectangle is ERROR_INSUFFICIENT_BUFFER's. A sizing
//! frame's outer 7 pixels (all 8 of a maximized window's) are not seen, so
//! DWMWA_EXTENDED_FRAME_BOUNDS is smaller than the window's rectangle.
//!
//! A program that asks for what this compositor does not do hears
//! E_NOTIMPL; if it asks for how things are anyway, S_OK. OpOS calls itself
//! Windows 10 22H2, so what came with Windows 11 (corners, frame colours,
//! backdrops: 33 and above) is E_INVALIDARG, as there.

use crate::sys::*;
use opos_winabi::frame;
use opos_winabi::user::{CA_TRANSITION_SHIFT, DS_LIGHT_APPS, TRANSITION_NONE, TRANSITION_WINDOW};

const NCRENDERING_ENABLED: u32 = 1;
const NCRENDERING_POLICY: u32 = 2;
const TRANSITIONS_FORCEDISABLED: u32 = 3;
const ALLOW_NCPAINT: u32 = 4;
const CAPTION_BUTTON_BOUNDS: u32 = 5;
const NONCLIENT_RTL_LAYOUT: u32 = 6;
const FORCE_ICONIC_REPRESENTATION: u32 = 7;
const EXTENDED_FRAME_BOUNDS: u32 = 9;
const HAS_ICONIC_BITMAP: u32 = 10;
const DISALLOW_PEEK: u32 = 11;
const EXCLUDED_FROM_PEEK: u32 = 12;
const CLOAK: u32 = 13;
const CLOAKED: u32 = 14;
const FREEZE_REPRESENTATION: u32 = 15;
const PASSIVE_UPDATE_MODE: u32 = 16;
/// The dark mode's number before Windows 10 2004, and since.
const DARK_MODE_OLD: u32 = 19;
const DARK_MODE: u32 = 20;

/// DWMNCRP_DISABLED.
const POLICY_DISABLED: u32 = 1;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;

/// Whether programs' frames are drawn dark.
fn dark() -> bool {
    desktop() & DS_LIGHT_APPS == 0
}

/// Whether this program was made before Windows Vista, whose captions bring
/// no sizing frame (`opos_winabi::frame`).
fn legacy() -> bool {
    // SAFETY: the headers of the program's image are mapped; its major
    // subsystem version is 24 + 48 bytes into the NT headers.
    let major = unsafe {
        let image = GetModuleHandleW(core::ptr::null());
        let headers = image.add(image.add(0x3C).cast::<u32>().read_unaligned() as usize);
        headers.add(24 + 48).cast::<u16>().read_unaligned()
    };
    major < 6
}

/// What the compositor draws of a window: its rectangle on the screen and
/// the caption's buttons in the window's coordinates.
struct Frame {
    seen: [i32; 4],
    buttons: [i32; 4],
    drawn: bool,
}

impl Frame {
    fn of(window: usize) -> Frame {
        let mut r = [0; 4];
        // SAFETY: plain calls and a local rectangle.
        let (style, ex) = unsafe {
            GetWindowRect(window, &mut r);
            (GetWindowLongW(window, GWL_STYLE) as u32, GetWindowLongW(window, GWL_EXSTYLE) as u32)
        };
        let legacy = legacy();
        let (side, top) = if style & frame::WS_MAXIMIZE != 0 {
            let (border, _) = frame::size(style, ex, legacy);
            (border, border)
        } else {
            (frame::invisible(style, ex, legacy), 0)
        };
        let b = frame::buttons(r[2] - r[0], style, ex, legacy);
        let buttons = match (b.minimize.or(b.close), b.close) {
            (Some(first), Some(last)) => [first[0], first[1], last[2], last[3]],
            _ => [0; 4],
        };
        Frame { seen: [r[0] + side, r[1] + top, r[2] - side, r[3] - side], buttons, drawn: frame::sizing(style, legacy) || style & frame::WS_CAPTION == frame::WS_CAPTION }
    }
}

/// DwmGetWindowAttribute.
///
/// # Safety
/// `value` is null or takes `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetWindowAttribute(window: usize, attribute: u32, value: *mut u8, size: u32) -> i32 {
    if value.is_null() {
        return E_INVALIDARG;
    }
    if !is_top(window) {
        return E_HANDLE;
    }
    let number = match attribute {
        CAPTION_BUTTON_BOUNDS | EXTENDED_FRAME_BOUNDS => {
            if (size as usize) < size_of::<[i32; 4]>() {
                return E_TOO_SMALL;
            }
            let frame = Frame::of(window);
            // SAFETY: the caller's buffer, large enough for a RECT.
            unsafe { value.cast::<[i32; 4]>().write_unaligned(if attribute == CAPTION_BUTTON_BOUNDS { frame.buttons } else { frame.seen }) };
            return S_OK;
        }
        NCRENDERING_ENABLED => Frame::of(window).drawn,
        // Nothing is cloaked or frozen.
        CLOAKED | FREEZE_REPRESENTATION | PASSIVE_UPDATE_MODE => false,
        DARK_MODE_OLD | DARK_MODE => dark(),
        _ => return E_INVALIDARG,
    };
    if (size as usize) < size_of::<u32>() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's buffer, large enough for a number.
    unsafe { value.cast::<u32>().write_unaligned(number.into()) };
    S_OK
}

/// DwmSetWindowAttribute.
///
/// # Safety
/// `value` is null or holds `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmSetWindowAttribute(window: usize, attribute: u32, value: *const u8, size: u32) -> i32 {
    if value.is_null() || (size as usize) < size_of::<u32>() {
        return E_INVALIDARG;
    }
    if !is_top(window) {
        return E_HANDLE;
    }
    // SAFETY: the caller's value, large enough for a number.
    let number = unsafe { value.cast::<u32>().read_unaligned() };
    let on = number != 0;
    let is_so = match attribute {
        TRANSITIONS_FORCEDISABLED => {
            let transition = if on { TRANSITION_NONE } else { TRANSITION_WINDOW };
            return compose(window, 0xFF << CA_TRANSITION_SHIFT, transition << CA_TRANSITION_SHIFT);
        }
        // The compositor draws every frame.
        NCRENDERING_POLICY => number != POLICY_DISABLED,
        // Nothing here shows a window's thumbnail or lets the user peek.
        FORCE_ICONIC_REPRESENTATION | HAS_ICONIC_BITMAP | DISALLOW_PEEK | EXCLUDED_FROM_PEEK => true,
        ALLOW_NCPAINT | NONCLIENT_RTL_LAYOUT | CLOAK | PASSIVE_UPDATE_MODE => !on,
        // Frames are as the desktop's setting for programs.
        DARK_MODE_OLD | DARK_MODE => on == dark(),
        CAPTION_BUTTON_BOUNDS | EXTENDED_FRAME_BOUNDS if size < 16 => return E_TOO_SMALL,
        _ => return E_INVALIDARG,
    };
    if is_so { S_OK } else { E_NOTIMPL }
}
