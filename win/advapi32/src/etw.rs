//! Event Tracing for Windows, the side of programs that write events
//! (`Event*`), and the classic functions before it (`RegisterTraceGuids`,
//! `TraceEvent`).
//!
//! Nothing in OpOS listens: a provider registers and is never enabled, which
//! is how it is on a Windows without a tracing session. Its callback is
//! never called, and events written all the same go nowhere.

use crate::nt::{SetLastError, teb};
use opos_rtl::handle::{self, Object};

const ERROR_SUCCESS: u32 = 0;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_FILE_CORRUPT: u32 = 1392;

type Guid = [u32; 4];

/// TEB.ActivityId.
const ACTIVITY_ID: usize = 0x1710;

/// A registered provider; `REGHANDLE` is a handle for it.
struct Provider;

impl Object for Provider {
    const MARK: u32 = u32::from_le_bytes(*b"EvtP");
}

/// A provider registered the classic way.
struct ClassicProvider;

impl Object for ClassicProvider {
    const MARK: u32 = u32::from_le_bytes(*b"EvtC");
}

/// Gives back an error that is the last error too.
fn failed(error: u32) -> u32 {
    // SAFETY: plain call.
    unsafe { SetLastError(error) };
    error
}

// ------------------------------------------------------------ providers ----

/// # Safety
/// `registration` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventRegister(provider: *const Guid, _callback: usize, _context: usize, registration: *mut u64) -> u32 {
    if provider.is_null() || registration.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's variable.
    unsafe { *registration = handle::open(Provider) as u64 };
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn EventUnregister(registration: u64) -> u32 {
    if handle::close::<Provider>(registration as usize) { ERROR_SUCCESS } else { failed(ERROR_INVALID_HANDLE) }
}

/// What a provider says of itself: its traits must be as long as they say
/// and start with a name that ends.
///
/// # Safety
/// `information` is null or has `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventSetInformation(registration: u64, class: u32, information: *const u8, length: u32) -> u32 {
    /// EventProviderSetTraits
    const TRAITS: u32 = 2;
    /// EventProviderUseDescriptorType
    const LAST_CLASS: u32 = 3;
    if handle::get::<Provider>(registration as usize).is_none() {
        return failed(ERROR_INVALID_HANDLE);
    }
    if class > LAST_CLASS {
        return ERROR_NOT_SUPPORTED;
    }
    if class != TRAITS {
        return ERROR_SUCCESS;
    }
    if information.is_null() || length < 2 {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's buffer.
    let traits = unsafe { core::slice::from_raw_parts(information, length as usize) };
    let whole = u32::from(u16::from_le_bytes([traits[0], traits[1]])) == length;
    if whole && traits[2..].contains(&0) { ERROR_SUCCESS } else { failed(ERROR_FILE_CORRUPT) }
}

/// Never: no session enables anything.
#[unsafe(no_mangle)]
pub extern "system" fn EventEnabled(_registration: u64, _descriptor: *const u8) -> u8 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn EventProviderEnabled(_registration: u64, _level: u8, _keyword: u64) -> u8 {
    0
}

/// An event written: checked, and heard by nobody.
fn write(registration: u64, event: bool) -> u32 {
    if handle::get::<Provider>(registration as usize).is_none() {
        ERROR_INVALID_HANDLE
    } else if !event {
        ERROR_INVALID_PARAMETER
    } else {
        ERROR_SUCCESS
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EventWrite(registration: u64, descriptor: *const u8, _count: u32, _data: *const u8) -> u32 {
    write(registration, !descriptor.is_null())
}

#[unsafe(no_mangle)]
pub extern "system" fn EventWriteTransfer(registration: u64, descriptor: *const u8, _activity: *const Guid, _related: *const Guid, _count: u32, _data: *const u8) -> u32 {
    write(registration, !descriptor.is_null())
}

#[unsafe(no_mangle)]
pub extern "system" fn EventWriteEx(
    registration: u64,
    descriptor: *const u8,
    _filter: u64,
    _flags: u32,
    _activity: *const Guid,
    _related: *const Guid,
    _count: u32,
    _data: *const u8,
) -> u32 {
    write(registration, !descriptor.is_null())
}

#[unsafe(no_mangle)]
pub extern "system" fn EventWriteString(registration: u64, _level: u8, _keyword: u64, text: *const u16) -> u32 {
    write(registration, !text.is_null())
}

/// The thread's activity, which its TEB keeps.
///
/// # Safety
/// `id` is null or points at a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventActivityIdControl(control: u32, id: *mut Guid) -> u32 {
    if id.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let mut new = [0; 16];
    if matches!(control, 3 | 5) {
        opos_dllrt::gen_random(&mut new);
    }
    // SAFETY: the bytes of a GUID.
    let new: Guid = unsafe { core::mem::transmute(new) };
    // SAFETY: the caller's GUID, and this thread's TEB.
    unsafe {
        let activity = teb().add(ACTIVITY_ID).cast::<Guid>().cast_mut();
        let old = *activity;
        match control {
            // EVENT_ACTIVITY_CTRL_GET_ID, _SET_ID, _CREATE_ID, _GET_SET_ID
            // and _CREATE_SET_ID
            1 => *id = old,
            2 => *activity = *id,
            3 => *id = new,
            4 => {
                *activity = *id;
                *id = old;
            }
            5 => {
                *activity = new;
                *id = old;
            }
            _ => return failed(ERROR_INVALID_PARAMETER),
        }
    }
    ERROR_SUCCESS
}

// -------------------------------------------------------------- classic ----

/// TRACE_GUID_REGISTRATION.
#[repr(C)]
pub struct TraceGuid {
    _guid: *const Guid,
    handle: usize,
}

/// # Safety
/// `classes` is null or has `count` entries, `registration` is null or
/// writable.
unsafe fn register(callback: usize, provider: *const Guid, count: u32, classes: *mut TraceGuid, registration: *mut u64) -> u32 {
    if callback == 0 || provider.is_null() || registration.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    let h = handle::open(ClassicProvider);
    // SAFETY: the caller's variable and list.
    unsafe {
        *registration = h as u64;
        if !classes.is_null() {
            (0..count as usize).for_each(|i| (*classes.add(i)).handle = h);
        }
    }
    ERROR_SUCCESS
}

/// # Safety
/// `classes` is null or has `count` entries, `registration` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsW(
    callback: usize,
    _context: usize,
    provider: *const Guid,
    count: u32,
    classes: *mut TraceGuid,
    _image: *const u16,
    _resource: *const u16,
    registration: *mut u64,
) -> u32 {
    // SAFETY: the caller's pointers.
    unsafe { register(callback, provider, count, classes, registration) }
}

/// # Safety
/// `classes` is null or has `count` entries, `registration` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsA(
    callback: usize,
    _context: usize,
    provider: *const Guid,
    count: u32,
    classes: *mut TraceGuid,
    _image: *const u8,
    _resource: *const u8,
    registration: *mut u64,
) -> u32 {
    // SAFETY: the caller's pointers.
    unsafe { register(callback, provider, count, classes, registration) }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterTraceGuids(registration: u64) -> u32 {
    if handle::close::<ClassicProvider>(registration as usize) { ERROR_SUCCESS } else { failed(ERROR_INVALID_HANDLE) }
}

/// A callback asks which session enables it; none ever does.
#[unsafe(no_mangle)]
pub extern "system" fn GetTraceLoggerHandle(buffer: *const u8) -> u64 {
    failed(if buffer.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_BAD_LENGTH });
    u64::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTraceEnableFlags(_session: u64) -> u32 {
    failed(ERROR_INVALID_HANDLE);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTraceEnableLevel(_session: u64) -> u8 {
    failed(ERROR_INVALID_HANDLE);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn TraceEvent(_session: u64, _event: *const u8) -> u32 {
    ERROR_INVALID_HANDLE
}

/// TraceMessage takes more arguments, which no session needs.
#[unsafe(no_mangle)]
pub extern "C" fn TraceMessage(_session: u64, _flags: u32, _class: *const Guid, _number: u16) -> u32 {
    ERROR_INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn TraceMessageVa(_session: u64, _flags: u32, _class: *const Guid, _number: u16, _args: *const u8) -> u32 {
    ERROR_INVALID_HANDLE
}
