//! Event Tracing for Windows, the side that listens: sessions and logs.
//!
//! There are no sessions. Starting one is ERROR_NO_SYSTEM_RESOURCES, the
//! error for as many as the system can have; one that is asked for by name
//! is not there, and no handle is one's. Log files are not read
//! (ERROR_NOT_SUPPORTED).

use crate::nt::SetLastError;

const ERROR_SUCCESS: u32 = 0;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NO_SYSTEM_RESOURCES: u32 = 1450;
const ERROR_WMI_INSTANCE_NOT_FOUND: u32 = 4201;

/// Gives back an error that is the last error too.
fn failed(error: u32) -> u32 {
    // SAFETY: plain call.
    unsafe { SetLastError(error) };
    error
}

fn start(session: *const u64, name: bool, properties: *const u8) -> u32 {
    failed(if session.is_null() || !name || properties.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_NO_SYSTEM_RESOURCES })
}

#[unsafe(no_mangle)]
pub extern "system" fn StartTraceW(session: *mut u64, name: *const u16, properties: *mut u8) -> u32 {
    start(session, !name.is_null(), properties)
}

#[unsafe(no_mangle)]
pub extern "system" fn StartTraceA(session: *mut u64, name: *const u8, properties: *mut u8) -> u32 {
    start(session, !name.is_null(), properties)
}

fn control(session: u64, name: bool, properties: *const u8) -> u32 {
    failed(if properties.is_null() || (session == 0 && !name) {
        ERROR_INVALID_PARAMETER
    } else if session != 0 {
        ERROR_INVALID_HANDLE
    } else {
        ERROR_WMI_INSTANCE_NOT_FOUND
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn ControlTraceW(session: u64, name: *const u16, properties: *mut u8, _code: u32) -> u32 {
    control(session, !name.is_null(), properties)
}

#[unsafe(no_mangle)]
pub extern "system" fn ControlTraceA(session: u64, name: *const u8, properties: *mut u8, _code: u32) -> u32 {
    control(session, !name.is_null(), properties)
}

/// Enables a provider for a session; no handle is a session's.
#[unsafe(no_mangle)]
pub extern "system" fn EnableTraceEx2(_session: u64, _provider: *const u8, _code: u32, _level: u8, _any: u64, _all: u64, _timeout: u32, _parameters: *const u8) -> u32 {
    failed(ERROR_INVALID_PARAMETER)
}

#[unsafe(no_mangle)]
pub extern "system" fn TraceSetInformation(_session: u64, _class: u32, _information: *const u8, _length: u32) -> u32 {
    ERROR_WMI_INSTANCE_NOT_FOUND
}

/// The list of providers of other programs is empty; other questions are
/// about one of them.
///
/// # Safety
/// `returned` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateTraceGuidsEx(class: u32, _input: *const u8, _input_size: u32, _out: *mut u8, _out_size: u32, returned: *mut u32) -> u32 {
    if class != 0 || returned.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's variable.
    unsafe { *returned = 0 };
    ERROR_SUCCESS
}

// ----------------------------------------------------------------- logs ----

/// The names at the start of EVENT_TRACE_LOGFILE.
#[repr(C)]
pub struct LogFile {
    file: usize,
    session: usize,
}

/// # Safety
/// `log` is null or points at an EVENT_TRACE_LOGFILE.
unsafe fn open(log: *const LogFile) -> u64 {
    // SAFETY: the caller's structure.
    failed(match unsafe { log.as_ref() } {
        None => ERROR_INVALID_PARAMETER,
        Some(LogFile { session: 1.., .. }) => ERROR_WMI_INSTANCE_NOT_FOUND,
        Some(LogFile { file: 1.., .. }) => ERROR_NOT_SUPPORTED,
        Some(_) => ERROR_PATH_NOT_FOUND,
    });
    u64::MAX
}

/// # Safety
/// `log` is null or points at an EVENT_TRACE_LOGFILE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTraceW(log: *const LogFile) -> u64 {
    // SAFETY: the caller's structure.
    unsafe { open(log) }
}

/// # Safety
/// `log` is null or points at an EVENT_TRACE_LOGFILE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTraceA(log: *const LogFile) -> u64 {
    // SAFETY: the caller's structure.
    unsafe { open(log) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ProcessTrace(traces: *const u64, count: u32, _from: *const u64, _to: *const u64) -> u32 {
    if traces.is_null() || count == 0 { ERROR_BAD_LENGTH } else { ERROR_INVALID_HANDLE }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseTrace(_trace: u64) -> u32 {
    ERROR_INVALID_HANDLE
}
