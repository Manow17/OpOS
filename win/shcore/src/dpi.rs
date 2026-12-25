//! DPI awareness and the monitors' DPI. The awareness itself is user32's;
//! every monitor of OpOS has 96 DPI and shows things at their size (100 %).
//!
//! Measured on Windows 11 (win/tests/c/shdpi.c): the awareness can be set
//! once, E_ACCESSDENIED after that; a process that is not there is
//! E_INVALIDARG with awareness -1; GetDpiForMonitor looks at the kind first
//! (ERROR_BAD_ARGUMENTS), then the pointers (ERROR_INVALID_ADDRESS), then
//! the monitor; GetScaleFactorForMonitor gives 100 even for a monitor that
//! is none.

use crate::sys::*;
use opos_com::{E_ACCESSDENIED, E_HANDLE, E_INVALIDARG, E_POINTER, S_OK};

const ERROR_BAD_ARGUMENTS: u32 = 160;
const ERROR_INVALID_ADDRESS: u32 = 487;

/// The highest PROCESS_DPI_AWARENESS, and the DPI_AWARENESS_CONTEXTs for
/// each: unaware, aware of the system's, of each monitor's.
const PER_MONITOR: u32 = 2;
const DPI_AWARENESS_INVALID: i32 = -1;
/// The highest MONITOR_DPI_TYPE.
const MDT_RAW_DPI: u32 = 2;
const DPI: u32 = 96;
const SCALE: u32 = 100;

/// SetProcessDpiAwareness.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDpiAwareness(value: u32) -> i32 {
    if value > PER_MONITOR {
        return E_INVALIDARG;
    }
    // The contexts are the pseudo-handles -1, -2 and -3.
    let context = (value as usize + 1).wrapping_neg();
    // SAFETY: a plain call.
    if unsafe { SetProcessDpiAwarenessContext(context) } != 0 { S_OK } else { E_ACCESSDENIED }
}

/// GetProcessDpiAwareness: `process` 0 is the caller's own.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessDpiAwareness(process: usize, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: plain calls, and the caller's pointer.
    unsafe {
        let process = if process == 0 { GetCurrentProcess() } else { process };
        if GetProcessId(process) == 0 {
            out.write(DPI_AWARENESS_INVALID);
            return E_INVALIDARG;
        }
        let awareness = GetAwarenessFromDpiAwarenessContext(GetDpiAwarenessContextForProcess(process));
        out.write(awareness);
        if awareness == DPI_AWARENESS_INVALID { E_INVALIDARG } else { S_OK }
    }
}

/// GetDpiForMonitor.
///
/// # Safety
/// `x` and `y` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDpiForMonitor(monitor: usize, kind: u32, x: *mut u32, y: *mut u32) -> i32 {
    if kind > MDT_RAW_DPI {
        return hresult(ERROR_BAD_ARGUMENTS);
    }
    if x.is_null() || y.is_null() {
        return hresult(ERROR_INVALID_ADDRESS);
    }
    let mut info = [0; 10];
    info[0] = size_of_val(&info) as u32;
    // SAFETY: a MONITORINFO, and the caller's pointers.
    unsafe {
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return E_HANDLE;
        }
        x.write(DPI);
        y.write(DPI);
    }
    S_OK
}

/// GetScaleFactorForMonitor.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScaleFactorForMonitor(_monitor: usize, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(SCALE) };
    S_OK
}

/// GetScaleFactorForDevice.
#[unsafe(no_mangle)]
pub extern "system" fn GetScaleFactorForDevice(_device: u32) -> u32 {
    SCALE
}
