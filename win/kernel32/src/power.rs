//! Power: what keeps the machine awake, and what it runs on.
//!
//! Measured on Windows 11 (k32info.c): SetThreadExecutionState returns the
//! state before, at first ES_CONTINUOUS; without ES_CONTINUOUS it changes
//! nothing that lasts.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::nt::teb;
use opos_winabi::teb as T;

const ES_SYSTEM_REQUIRED: u32 = 0x1;
const ES_DISPLAY_REQUIRED: u32 = 0x2;
const ES_AWAYMODE_REQUIRED: u32 = 0x40;
const ES_CONTINUOUS: u32 = 0x8000_0000;

/// OpOS never sleeps or turns the screen off by itself, so what the thread
/// asks for holds; the state is kept to be given back.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadExecutionState(state: u32) -> u32 {
    let lasting = state & ES_CONTINUOUS != 0;
    let known = ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED | ES_CONTINUOUS | if lasting { ES_AWAYMODE_REQUIRED } else { 0 };
    if state & !known != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: this thread's TEB field, which is 0 until it is written here.
    unsafe {
        let kept = teb().add(T::EXECUTION_STATE) as *mut u32;
        let old = kept.read() | ES_CONTINUOUS;
        if lasting {
            kept.write(state);
        }
        old
    }
}

/// SYSTEM_POWER_STATUS.
#[repr(C)]
pub struct PowerStatus {
    ac_line: u8,
    battery_flag: u8,
    battery_percent: u8,
    system_flag: u8,
    battery_seconds: u32,
    battery_full_seconds: u32,
}

/// OpOS does not read the machine's batteries, so everything is unknown, for
/// which each field has a value.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPowerStatus(out: *mut PowerStatus) -> i32 {
    const UNKNOWN: u8 = 255;
    // SAFETY: the caller's contract.
    unsafe {
        out.write(PowerStatus {
            ac_line: UNKNOWN,
            battery_flag: UNKNOWN,
            battery_percent: UNKNOWN,
            system_flag: 0,
            battery_seconds: u32::MAX,
            battery_full_seconds: u32::MAX,
        });
    }
    1
}
