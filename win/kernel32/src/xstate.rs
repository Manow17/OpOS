//! The processor's extended state (AVX and later) and the CONTEXT that can
//! hold it.
//!
//! OpOS keeps the extended registers of each thread, but its services for
//! contexts know only the CONTEXT itself, so a context with room for more is
//! refused. Measured on Windows (k32xstate.c): a plain one takes 1279 bytes,
//! of which the context begins at the first multiple of 16, and tells where
//! its x87 and SSE state are.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, refuse};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::system::{cpuid, xgetbv0};
use opos_winabi::context as cx;

const ERROR_NOT_SUPPORTED: u32 = 50;

/// What every CONTEXT has: x87 and SSE.
const LEGACY: u64 = 3;
const CONTEXT_XSTATE: u32 = cx::CONTEXT_AMD64 | 0x40;
const ALIGNMENT: usize = 16;
/// The CONTEXT, what Windows keeps after it (its CONTEXT_EX), and what may be
/// lost to the alignment.
const ROOM: u32 = (cx::SIZE + 32 + ALIGNMENT - 1) as u32;

/// The features the system has switched on, 0 without XSAVE.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnabledXStateFeatures() -> u64 {
    const OSXSAVE: u32 = 1 << 27;
    if cpuid(1, 0).ecx & OSXSAVE != 0 { xgetbv0() } else { LEGACY }
}

/// # Safety
/// `length` is writable, `context` too, and `buffer` is null or has `*length`
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeContext(buffer: *mut u8, flags: u32, context: *mut *mut u8, length: *mut u32) -> i32 {
    if flags & cx::CONTEXT_AMD64 == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if flags & CONTEXT_XSTATE == CONTEXT_XSTATE {
        return refuse(ERROR_NOT_SUPPORTED);
    }
    // SAFETY: the caller's contract; the context fits after the alignment.
    unsafe {
        let have = length.read();
        length.write(ROOM);
        if buffer.is_null() || have < ROOM {
            return refuse(ERROR_INSUFFICIENT_BUFFER);
        }
        let at = buffer.add(buffer.align_offset(ALIGNMENT));
        at.add(cx::CONTEXT_FLAGS).cast::<u32>().write(flags);
        context.write(at);
    }
    1
}

/// # Safety
/// `context` is a CONTEXT and `features` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetXStateFeaturesMask(_context: *const u8, features: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { features.write(LEGACY) };
    1
}

/// A context without extended state can only be told to have none.
#[unsafe(no_mangle)]
pub extern "system" fn SetXStateFeaturesMask(_context: *mut u8, features: u64) -> i32 {
    if features & !LEGACY != 0 { refuse(ERROR_INVALID_PARAMETER) } else { 1 }
}

/// Where a feature's state is in `context`, or null.
///
/// # Safety
/// `context` is a CONTEXT; `length` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocateXStateFeature(context: *mut u8, feature: u32, length: *mut u32) -> *mut u8 {
    const X87_SIZE: usize = cx::XMM0 - cx::FLT_SAVE;
    const XMM_SIZE: usize = 16 * 16;
    let (at, size) = match feature {
        0 => (cx::FLT_SAVE, X87_SIZE),
        1 => (cx::XMM0, XMM_SIZE),
        _ => {
            SetLastError(0);
            return core::ptr::null_mut();
        }
    };
    // SAFETY: the caller's contract.
    unsafe {
        if !length.is_null() {
            length.write(size as u32);
        }
        context.add(at)
    }
}
