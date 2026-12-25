//! Windows that want WM_WTSSESSION_CHANGE. OpOS's session is never locked,
//! left or taken over, so nothing ever comes; that is what registering
//! means there too, and how often a window did is counted as on Windows.
//! The count is a property of the window and goes with it.

use crate::sys::fail;
use opos_shelltext::utf16;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// NOTIFY_FOR_ALL_SESSIONS; the other flag is 0.
const ALL_SESSIONS: u32 = 1;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsWindow(window: usize) -> i32;
    fn GetPropW(window: usize, name: *const u16) -> usize;
    fn SetPropW(window: usize, name: *const u16, value: usize) -> i32;
    fn RemovePropW(window: usize, name: *const u16) -> usize;
}

/// Counts a window's registrations up or down.
fn count(window: usize, up: bool) -> i32 {
    let name = utf16("OpOS.SessionNotification\0");
    // SAFETY: plain calls, a name with a NUL.
    unsafe {
        if window == 0 || IsWindow(window) == 0 {
            return fail(ERROR_INVALID_PARAMETER);
        }
        match (GetPropW(window, name.as_ptr()), up) {
            (0, false) => fail(ERROR_FILE_NOT_FOUND),
            (1, false) => i32::from(RemovePropW(window, name.as_ptr()) != 0),
            (n, true) => SetPropW(window, name.as_ptr(), n + 1),
            (n, false) => SetPropW(window, name.as_ptr(), n - 1),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSRegisterSessionNotification(window: usize, flags: u32) -> i32 {
    if flags > ALL_SESSIONS {
        return fail(ERROR_INVALID_PARAMETER);
    }
    count(window, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSUnRegisterSessionNotification(window: usize) -> i32 {
    count(window, false)
}
