//! What belongs to the shell as a running program: the notification area,
//! the taskbar, changes told, who the user is. The process's own identity
//! (AppUserModelID) is shcore's, forwarded there by build.rs.
//!
//! OpOS's shell has no notification area, no taskbar that programs can ask
//! and nobody it tells of changed files, so these functions give what
//! Windows gives while Explorer is not running: FALSE, 0 or null.

use crate::sys::*;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, S_OK};

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoGetMalloc(context: u32, out: *mut *mut c_void) -> i32;
}

const MEMCTX_TASK: u32 = 1;

/// QUERY_USER_NOTIFICATION_STATE: a program fills the screen; nothing is in
/// the way of a notification.
const QUNS_BUSY: i32 = 2;
const QUNS_ACCEPTS_NOTIFICATIONS: i32 = 5;

/// Shell_NotifyIconW: there is no notification area.
#[unsafe(no_mangle)]
pub extern "system" fn Shell_NotifyIconW(_message: u32, _data: *mut c_void) -> i32 {
    set_error(ERROR_NOT_SUPPORTED);
    0
}

/// Shell_NotifyIconA: there is no notification area.
#[unsafe(no_mangle)]
pub extern "system" fn Shell_NotifyIconA(_message: u32, _data: *mut c_void) -> i32 {
    set_error(ERROR_NOT_SUPPORTED);
    0
}

/// Shell_NotifyIconGetRect: no icon is there.
///
/// # Safety
/// `rect` is null or a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_NotifyIconGetRect(_icon: *const c_void, rect: *mut [i32; 4]) -> i32 {
    if rect.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's rectangle.
    unsafe { rect.write([0; 4]) };
    opos_com::E_FAIL
}

/// SHAppBarMessage: no taskbar answers.
#[unsafe(no_mangle)]
pub extern "system" fn SHAppBarMessage(_message: u32, _data: *mut c_void) -> usize {
    0
}

/// SHQueryUserNotificationState: busy while the foreground window covers the
/// whole screen.
///
/// # Safety
/// `state` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryUserNotificationState(state: *mut i32) -> i32 {
    if state.is_null() {
        return E_INVALIDARG;
    }
    let (mut window, mut screen) = ([0; 4], [0; 4]);
    // SAFETY: plain calls, two rectangles and the caller's pointer.
    unsafe {
        let front = GetForegroundWindow();
        let full = front != 0
            && GetWindowRect(front, &mut window) != 0
            && GetWindowRect(GetDesktopWindow(), &mut screen) != 0
            && window[0] <= screen[0]
            && window[1] <= screen[1]
            && window[2] >= screen[2]
            && window[3] >= screen[3];
        state.write(if full { QUNS_BUSY } else { QUNS_ACCEPTS_NOTIFICATIONS });
    }
    S_OK
}

/// SHAddToRecentDocs: there is no list of recent documents.
#[unsafe(no_mangle)]
pub extern "system" fn SHAddToRecentDocs(_kind: u32, _what: *const c_void) {}

/// SHChangeNotify: nobody is told.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotify(_event: i32, _flags: u32, _a: *const c_void, _b: *const c_void) {}

/// SHChangeNotifyRegister (ordinal 2): 0, no registration.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotifyRegister(_window: usize, _sources: i32, _events: i32, _message: u32, _count: i32, _entries: *const c_void) -> u32 {
    0
}

/// SHChangeNotifyDeregister (ordinal 4): there is no registration.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotifyDeregister(_id: u32) -> i32 {
    0
}

/// SHChangeNotification_Lock (ordinal 644): there is no notification.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotification_Lock(_change: usize, _process: u32, _lists: *mut *mut *mut c_void, _event: *mut i32) -> usize {
    0
}

/// SHChangeNotification_Unlock (ordinal 645).
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotification_Unlock(_lock: usize) -> i32 {
    0
}

/// SHGetMalloc: COM's task memory.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetMalloc(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word is the same.
    unsafe { CoGetMalloc(MEMCTX_TASK, out) }
}

/// SHAlloc (ordinal 196): task memory.
#[unsafe(no_mangle)]
pub extern "system" fn SHAlloc(bytes: usize) -> *mut c_void {
    opos_com::alloc(bytes)
}

/// SHFree (ordinal 195).
///
/// # Safety
/// `p` is null or task memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFree(p: *mut c_void) {
    // SAFETY: the caller's word.
    unsafe { opos_com::free(p) };
}

/// IsUserAnAdmin (ordinal 680): what advapi32 says of this process's token
/// and the group of administrators; FALSE if it cannot say.
#[unsafe(no_mangle)]
pub extern "system" fn IsUserAnAdmin() -> i32 {
    /// S-1-5-32-544, the administrators.
    static ADMINISTRATORS: [u32; 4] = [0x0000_0201, 0x0500_0000, 32, 544];
    type Check = unsafe extern "system" fn(usize, *const u32, *mut i32) -> i32;
    let name = opos_shelltext::zero_ended(&opos_shelltext::utf16("advapi32.dll"));
    let mut member = 0;
    // SAFETY: NUL-terminated names; a function of that name has that type.
    unsafe {
        let check = GetProcAddress(GetModuleHandleW(name.as_ptr()), c"CheckTokenMembership".as_ptr().cast());
        if check == 0 {
            return 0;
        }
        let check = core::mem::transmute::<usize, Check>(check);
        i32::from(check(0, ADMINISTRATORS.as_ptr(), &mut member) != 0 && member != 0)
    }
}
