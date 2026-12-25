//! Protections that a process can switch on for itself
//! (SetProcessMitigationPolicy).
//!
//! OpOS enforces one of them, always: data is not executable. The others are
//! told to be off, and switching one on fails with ERROR_NOT_SUPPORTED, so
//! that no program counts on what is not there. Sizes, and what can be left
//! off, are as measured on Windows 11 (k32pack.c).

use crate::child::basic;
use crate::error::{ERROR_INVALID_PARAMETER, refuse};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NOT_SUPPORTED: u32 = 50;

/// PROCESS_MITIGATION_POLICY values.
mod policy {
    pub const DEP: u32 = 0;
    pub const ASLR: u32 = 1;
    pub const OPTIONS_MASK: u32 = 5;
    pub const CONTROL_FLOW_GUARD: u32 = 7;
    pub const SYSTEM_CALL_FILTER: u32 = 11;
    pub const PAYLOAD_RESTRICTION: u32 = 12;
    pub const USER_SHADOW_STACK: u32 = 15;
    pub const REDIRECTION_TRUST: u32 = 16;
}
use policy::*;

/// PROCESS_MITIGATION_DEP_POLICY: Enable, and in the byte after the flags
/// Permanent.
const DEP_ON: [u32; 2] = [1, 1];

/// # Safety
/// `out` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessMitigationPolicy(process: usize, which: u32, out: *mut u32, length: usize) -> i32 {
    if which > REDIRECTION_TRUST {
        return refuse(ERROR_NOT_SUPPORTED);
    }
    let right = match which {
        DEP => length == 8,
        OPTIONS_MASK => length == 8 || length == 16,
        _ => length == 4,
    };
    if !right || out.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if basic(process).is_none() {
        return 0;
    }
    let value = if which == DEP { DEP_ON } else { [0; 2] };
    for i in 0..length / 4 {
        // SAFETY: the caller's buffer.
        unsafe { out.add(i).write_unaligned(value.get(i).copied().unwrap_or(0)) };
    }
    1
}

/// # Safety
/// `value` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetProcessMitigationPolicy(which: u32, value: *const u32, length: usize) -> i32 {
    match which {
        // 32-bit programs only.
        DEP => return refuse(ERROR_NOT_SUPPORTED),
        OPTIONS_MASK | SYSTEM_CALL_FILTER | PAYLOAD_RESTRICTION => return refuse(ERROR_INVALID_PARAMETER),
        _ if which > REDIRECTION_TRUST || length != 4 || value.is_null() => return refuse(ERROR_INVALID_PARAMETER),
        // Set when a program is started.
        ASLR | CONTROL_FLOW_GUARD | USER_SHADOW_STACK => return refuse(ERROR_ACCESS_DENIED),
        _ => {}
    }
    // SAFETY: four bytes.
    if unsafe { value.read_unaligned() } == 0 { 1 } else { refuse(ERROR_NOT_SUPPORTED) }
}
