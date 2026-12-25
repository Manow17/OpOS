//! Power requests: what a program wants to stay on while it works.
//!
//! OpOS never sleeps or turns the screen off by itself, so every request
//! holds; how often each was made is kept, for the answers.
//!
//! Measured on Windows (k32query.c): a request is counted by its type, and
//! clearing one that is not set is ERROR_NOT_SUPPORTED, as is an unknown
//! type.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, refuse};
use crate::file::INVALID_HANDLE_VALUE;
use crate::locked::Locked;
use crate::objects::CreateEventW;
use alloc::vec::Vec;

const ERROR_NOT_SUPPORTED: u32 = 50;

const POWER_REQUEST_CONTEXT_VERSION: u32 = 0;
const POWER_REQUEST_CONTEXT_SIMPLE_STRING: u32 = 1;
const POWER_REQUEST_CONTEXT_DETAILED_STRING: u32 = 2;
/// PowerRequestDisplayRequired, SystemRequired, AwayModeRequired and
/// ExecutionRequired.
const TYPES: usize = 4;

/// REASON_CONTEXT, up to the simple string.
#[repr(C)]
pub struct ReasonContext {
    version: u32,
    flags: u32,
    simple: *const u16,
}

/// The requests by their handles, and how often each type is set.
static REQUESTS: Locked<Vec<(usize, [u32; TYPES])>> = Locked::new(Vec::new());

/// A request is an event nobody signals, so that it can be closed like any
/// handle.
///
/// # Safety
/// `context` is null or a REASON_CONTEXT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerCreateRequest(context: *const ReasonContext) -> usize {
    // SAFETY: the caller's contract.
    let good = unsafe { context.as_ref() }.is_some_and(|c| {
        c.version == POWER_REQUEST_CONTEXT_VERSION
            && match c.flags {
                POWER_REQUEST_CONTEXT_SIMPLE_STRING => !c.simple.is_null(),
                flags => flags == POWER_REQUEST_CONTEXT_DETAILED_STRING,
            }
    });
    if !good {
        refuse(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let request = CreateEventW(core::ptr::null(), 1, 0, core::ptr::null());
    if request == 0 {
        return INVALID_HANDLE_VALUE;
    }
    REQUESTS.with(|all| {
        // One of the same value was closed.
        all.retain(|r| r.0 != request);
        all.push((request, [0; TYPES]));
    });
    request
}

/// Changes the count of `kind` in `request`; None from `f` is an error.
fn change(request: usize, kind: u32, f: impl FnOnce(u32) -> Option<u32>) -> i32 {
    // SAFETY: the flags go to a local.
    if unsafe { crate::thread::GetHandleInformation(request, &mut 0) } == 0 {
        return refuse(ERROR_INVALID_HANDLE);
    }
    let changed = REQUESTS.with(|all| {
        let counts = &mut all.iter_mut().find(|r| r.0 == request).ok_or(ERROR_INVALID_HANDLE)?.1;
        let count = counts.get_mut(kind as usize).ok_or(ERROR_NOT_SUPPORTED)?;
        *count = f(*count).ok_or(ERROR_NOT_SUPPORTED)?;
        Ok(())
    });
    changed.map_or_else(refuse, |()| 1)
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerSetRequest(request: usize, kind: u32) -> i32 {
    change(request, kind, |n| Some(n.saturating_add(1)))
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerClearRequest(request: usize, kind: u32) -> i32 {
    change(request, kind, |n| n.checked_sub(1))
}
