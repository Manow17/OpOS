//! `<process.h>`: processes.

use crate::sys;

/// The identifier of this process.
#[unsafe(no_mangle)]
pub extern "C" fn _getpid() -> i32 {
    // SAFETY: plain call.
    unsafe { sys::GetCurrentProcessId() as i32 }
}
