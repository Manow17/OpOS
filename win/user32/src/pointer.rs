//! Touch and pointers (WM_POINTER, WM_TOUCH). OpOS has neither a touch
//! screen nor a pen, so there is never a pointer to tell of, and every
//! question about one gets the answer Windows gives for a pointer that is
//! not there (measured on Windows 11, win/tests/c/usrmisc.c). The mouse
//! sends no WM_POINTER either: EnableMouseInPointer is refused.

use crate::sys::*;
use alloc::vec::Vec;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;

/// Windows registered for touch, with their flags.
static TOUCH: Lock<Vec<(usize, u32)>> = Lock::new(Vec::new());

pub fn forget(hwnd: usize) {
    TOUCH.with(|t| t.retain(|w| w.0 != hwnd));
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterTouchWindow(hwnd: usize, flags: u32) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    forget(hwnd);
    TOUCH.with(|t| t.push((hwnd, flags)));
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterTouchWindow(hwnd: usize) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    forget(hwnd);
    1
}

/// # Safety
/// `flags` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsTouchWindow(hwnd: usize, flags: *mut u32) -> i32 {
    let found = TOUCH.with(|t| t.iter().find(|w| w.0 == hwnd).map(|w| w.1));
    if !flags.is_null() {
        // SAFETY: the caller's out value.
        unsafe { flags.write(found.unwrap_or(0)) };
    }
    i32::from(found.is_some())
}

/// Functions that are asked about a pointer or a touch that is not there.
macro_rules! none {
    ($error:expr, $($name:ident($($arg:ident: $ty:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($($arg: $ty),*) -> i32 {
            $(let _ = $arg;)*
            set_error($error);
            0
        }
    )*};
}

none! { ERROR_INVALID_PARAMETER,
    GetPointerType(id: u32, out: usize);
    GetPointerInfo(id: u32, out: usize);
    GetPointerInfoHistory(id: u32, count: usize, out: usize);
    GetPointerFrameInfo(id: u32, count: usize, out: usize);
    GetPointerPenInfo(id: u32, out: usize);
    GetPointerPenInfoHistory(id: u32, count: usize, out: usize);
    GetPointerTouchInfo(id: u32, out: usize);
    GetPointerTouchInfoHistory(id: u32, count: usize, out: usize);
    GetPointerDevice(device: usize, out: usize);
}

none! { ERROR_INVALID_HANDLE,
    GetTouchInputInfo(touch: usize, count: u32, out: usize, size: i32);
    CloseTouchInputHandle(touch: usize);
}

none! { ERROR_NOT_SUPPORTED,
    EnableMouseInPointer(on: i32);
}

#[unsafe(no_mangle)]
pub extern "system" fn IsMouseInPointerEnabled() -> i32 {
    0
}

/// No pointer devices.
///
/// # Safety
/// `count` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPointerDevices(count: *mut u32, _out: usize) -> i32 {
    if count.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's count.
    unsafe { count.write(0) };
    1
}

/// (Kept by nobody: no such device ever comes.)
#[unsafe(no_mangle)]
pub extern "system" fn RegisterPointerDeviceNotifications(hwnd: usize, _range: i32) -> i32 {
    i32::from(query(hwnd).is_some())
}
