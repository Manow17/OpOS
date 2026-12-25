//! The session: OpOS has one, number 1 (as Windows numbers the first user's).

use crate::error::{ERROR_INVALID_PARAMETER, GetLastError, refuse};
use crate::nt;
use crate::procinfo::OpenProcess;

pub(crate) const SESSION: u32 = 1;

const ERROR_ACCESS_DENIED: u32 = 5;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

#[unsafe(no_mangle)]
pub extern "system" fn WTSGetActiveConsoleSessionId() -> u32 {
    SESSION
}

/// The session of process `id`, which must exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessIdToSessionId(id: u32, session: *mut u32) -> i32 {
    if id == 0 || session.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    if process != 0 {
        // SAFETY: the handle just opened.
        unsafe { nt::NtClose(process) };
    } else if GetLastError() != ERROR_ACCESS_DENIED {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's out pointer.
    unsafe { session.write(SESSION) };
    1
}
