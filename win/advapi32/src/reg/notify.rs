//! `RegNotifyChangeKeyValue`. The kernel does not tell of changes to the
//! registry, so a call whose arguments are right is ERROR_NOT_SUPPORTED: a
//! program that is told so reads its keys again when it needs them, which
//! one waiting for an event that never comes would not.

use super::*;

const ERROR_NOT_SUPPORTED: u32 = 50;
/// REG_NOTIFY_CHANGE_NAME, _ATTRIBUTES, _LAST_SET, _SECURITY and
/// REG_NOTIFY_THREAD_AGNOSTIC.
const FILTERS: u32 = 0x1000_000F;

#[unsafe(no_mangle)]
pub extern "system" fn RegNotifyChangeKeyValue(h: Hkey, _subtree: i32, filter: u32, event: usize, asynchronous: i32) -> u32 {
    if let Err(e) = real(h) {
        return e;
    }
    if filter & !FILTERS != 0 || (asynchronous != 0 && event == 0) {
        return ERROR_INVALID_PARAMETER;
    }
    ERROR_NOT_SUPPORTED
}
