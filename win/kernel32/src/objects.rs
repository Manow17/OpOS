//! Events, mutexes, semaphores, waitable timers and the waits for them.
//!
//! Named objects live in `\BaseNamedObjects`. The Create functions open an
//! existing object of the same kind (OBJ_OPENIF) and then report
//! ERROR_ALREADY_EXISTS as the last error; otherwise they set it to 0. A
//! name already used by another kind of object fails with
//! ERROR_INVALID_HANDLE.

use crate::error::{SetLastError, fail};
use crate::file::{SecurityAttributes, ansi_arg, wide_z};
use crate::nt::{self, ObjectAttributes, UnicodeString};
use alloc::vec::Vec;

const STATUS_OBJECT_NAME_EXISTS: i32 = 0x4000_0035;
const ERROR_ALREADY_EXISTS: u32 = 183;
const OBJ_INHERIT: u32 = 0x2;
pub(crate) const OBJ_OPENIF: u32 = 0x80;
const WAIT_FAILED: u32 = u32::MAX;
const MAXIMUM_WAIT_OBJECTS: u32 = 64;

const EVENT_ALL_ACCESS: u32 = 0x1F_0003;
const MUTANT_ALL_ACCESS: u32 = 0x1F_0001;
const SEMAPHORE_ALL_ACCESS: u32 = 0x1F_0003;
const TIMER_ALL_ACCESS: u32 = 0x1F_0003;

/// `\BaseNamedObjects\<name>` for a name (None for none or an empty one).
fn nt_name(name: &[u16]) -> Option<Vec<u16>> {
    let name: &[u16] = match name.iter().position(|&c| c == 0) {
        Some(n) => &name[..n],
        None => name,
    };
    if name.is_empty() {
        return None;
    }
    let mut v: Vec<u16> = "\\BaseNamedObjects\\".encode_utf16().collect();
    v.extend_from_slice(name);
    Some(v)
}

/// Calls `f` with object attributes for `name` (UTF-16, may be empty) and
/// the inheritance `sa` asks for, plus `extra` attribute flags.
pub(crate) fn with_attributes<R>(name: &[u16], inherit: bool, extra: u32, f: impl FnOnce(*const ObjectAttributes) -> R) -> R {
    let full = nt_name(name);
    let us = full.as_ref().map(|n| UnicodeString::new(n));
    let oa = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root: 0,
        name: us.as_ref().map_or(core::ptr::null(), |u| u as *const UnicodeString),
        attributes: extra | if inherit { OBJ_INHERIT } else { 0 },
        security: 0,
        qos: 0,
    };
    f(&oa)
}

pub(crate) fn inherits(sa: *const SecurityAttributes) -> bool {
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    !sa.is_null() && unsafe { (*sa).inherit } != 0
}

/// The result of a Create call: the handle, with the last error set as
/// Windows sets it.
pub(crate) fn created(s: i32, h: usize) -> usize {
    if s < 0 {
        fail(s);
        return 0;
    }
    SetLastError(if s == STATUS_OBJECT_NAME_EXISTS { ERROR_ALREADY_EXISTS } else { 0 });
    h
}

/// The result of an Open call.
pub(crate) fn opened(name: *const u16, open: impl FnOnce(*const ObjectAttributes, &mut usize) -> i32, inherit: i32) -> usize {
    if name.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut h = 0;
    let s = with_attributes(wide_z(name), inherit != 0, 0, |oa| open(oa, &mut h));
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

pub(crate) fn bool_result(s: i32) -> i32 {
    if s < 0 { fail(s) } else { 1 }
}

// ---------------------------------------------------------- events ----

const CREATE_EVENT_MANUAL_RESET: u32 = 1;
const CREATE_EVENT_INITIAL_SET: u32 = 2;

fn create_event(sa: *const SecurityAttributes, name: &[u16], flags: u32, access: u32) -> usize {
    let mut h = 0;
    // SAFETY: valid out pointer and attributes. Notification = 0.
    let s = with_attributes(name, inherits(sa), OBJ_OPENIF, |oa| unsafe {
        nt::NtCreateEvent(&mut h, access, oa, u32::from(flags & CREATE_EVENT_MANUAL_RESET == 0), u8::from(flags & CREATE_EVENT_INITIAL_SET != 0))
    });
    created(s, h)
}

fn event_flags(manual: i32, initial: i32) -> u32 {
    (if manual != 0 { CREATE_EVENT_MANUAL_RESET } else { 0 }) | if initial != 0 { CREATE_EVENT_INITIAL_SET } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEventW(sa: *const SecurityAttributes, manual: i32, initial: i32, name: *const u16) -> usize {
    create_event(sa, wide_z(name), event_flags(manual, initial), EVENT_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEventA(sa: *const SecurityAttributes, manual: i32, initial: i32, name: *const u8) -> usize {
    create_event(sa, &ansi_arg(name), event_flags(manual, initial), EVENT_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEventExW(sa: *const SecurityAttributes, name: *const u16, flags: u32, access: u32) -> usize {
    create_event(sa, wide_z(name), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEventExA(sa: *const SecurityAttributes, name: *const u8, flags: u32, access: u32) -> usize {
    create_event(sa, &ansi_arg(name), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> usize {
    // SAFETY: valid out pointer and attributes.
    opened(name, |oa, h| unsafe { nt::NtOpenEvent(h, access, oa) }, inherit)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenEventA(access: u32, inherit: i32, name: *const u8) -> usize {
    let w = ansi_arg(name);
    OpenEventW(access, inherit, if name.is_null() { core::ptr::null() } else { w.as_ptr() })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEvent(h: usize) -> i32 {
    // SAFETY: the kernel checks the handle.
    bool_result(unsafe { nt::NtSetEvent(h, core::ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetEvent(h: usize) -> i32 {
    // SAFETY: as above.
    bool_result(unsafe { nt::NtResetEvent(h, core::ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub extern "system" fn PulseEvent(h: usize) -> i32 {
    // SAFETY: as above.
    bool_result(unsafe { nt::NtPulseEvent(h, core::ptr::null_mut()) })
}

// --------------------------------------------------------- mutexes ----

const CREATE_MUTEX_INITIAL_OWNER: u32 = 1;

fn create_mutex(sa: *const SecurityAttributes, name: &[u16], flags: u32, access: u32) -> usize {
    let mut h = 0;
    // SAFETY: valid out pointer and attributes.
    let s = with_attributes(name, inherits(sa), OBJ_OPENIF, |oa| unsafe { nt::NtCreateMutant(&mut h, access, oa, u8::from(flags & CREATE_MUTEX_INITIAL_OWNER != 0)) });
    created(s, h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateMutexW(sa: *const SecurityAttributes, owner: i32, name: *const u16) -> usize {
    create_mutex(sa, wide_z(name), if owner != 0 { CREATE_MUTEX_INITIAL_OWNER } else { 0 }, MUTANT_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateMutexA(sa: *const SecurityAttributes, owner: i32, name: *const u8) -> usize {
    create_mutex(sa, &ansi_arg(name), if owner != 0 { CREATE_MUTEX_INITIAL_OWNER } else { 0 }, MUTANT_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateMutexExW(sa: *const SecurityAttributes, name: *const u16, flags: u32, access: u32) -> usize {
    create_mutex(sa, wide_z(name), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateMutexExA(sa: *const SecurityAttributes, name: *const u8, flags: u32, access: u32) -> usize {
    create_mutex(sa, &ansi_arg(name), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> usize {
    // SAFETY: valid out pointer and attributes.
    opened(name, |oa, h| unsafe { nt::NtOpenMutant(h, access, oa) }, inherit)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenMutexA(access: u32, inherit: i32, name: *const u8) -> usize {
    let w = ansi_arg(name);
    OpenMutexW(access, inherit, if name.is_null() { core::ptr::null() } else { w.as_ptr() })
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseMutex(h: usize) -> i32 {
    // SAFETY: the kernel checks the handle.
    bool_result(unsafe { nt::NtReleaseMutant(h, core::ptr::null_mut()) })
}

// ------------------------------------------------------ semaphores ----

fn create_semaphore(sa: *const SecurityAttributes, initial: i32, maximum: i32, name: &[u16], access: u32) -> usize {
    let mut h = 0;
    // SAFETY: valid out pointer and attributes.
    let s = with_attributes(name, inherits(sa), OBJ_OPENIF, |oa| unsafe { nt::NtCreateSemaphore(&mut h, access, oa, initial, maximum) });
    created(s, h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSemaphoreW(sa: *const SecurityAttributes, initial: i32, maximum: i32, name: *const u16) -> usize {
    create_semaphore(sa, initial, maximum, wide_z(name), SEMAPHORE_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSemaphoreA(sa: *const SecurityAttributes, initial: i32, maximum: i32, name: *const u8) -> usize {
    create_semaphore(sa, initial, maximum, &ansi_arg(name), SEMAPHORE_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSemaphoreExW(sa: *const SecurityAttributes, initial: i32, maximum: i32, name: *const u16, _flags: u32, access: u32) -> usize {
    create_semaphore(sa, initial, maximum, wide_z(name), access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSemaphoreExA(sa: *const SecurityAttributes, initial: i32, maximum: i32, name: *const u8, _flags: u32, access: u32) -> usize {
    create_semaphore(sa, initial, maximum, &ansi_arg(name), access)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenSemaphoreW(access: u32, inherit: i32, name: *const u16) -> usize {
    // SAFETY: valid out pointer and attributes.
    opened(name, |oa, h| unsafe { nt::NtOpenSemaphore(h, access, oa) }, inherit)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenSemaphoreA(access: u32, inherit: i32, name: *const u8) -> usize {
    let w = ansi_arg(name);
    OpenSemaphoreW(access, inherit, if name.is_null() { core::ptr::null() } else { w.as_ptr() })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseSemaphore(h: usize, count: i32, previous: *mut i32) -> i32 {
    let mut p = 0;
    // SAFETY: the kernel checks the handle; valid out pointer.
    let s = unsafe { nt::NtReleaseSemaphore(h, count, &mut p) };
    if s < 0 {
        return fail(s);
    }
    if !previous.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { previous.write(p) };
    }
    1
}

// -------------------------------------------------- waitable timers ----

const CREATE_WAITABLE_TIMER_MANUAL_RESET: u32 = 1;
const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 2;

/// Every timer of OpOS is as exact as a high-resolution one of Windows;
/// what the flag changes is what such a timer refuses: a name and security
/// attributes here, and a completion routine, waking the machine and a
/// tolerable delay when it is set (by the kernel).
fn create_timer(sa: *const SecurityAttributes, name: Option<&[u16]>, flags: u32, access: u32) -> usize {
    let high_resolution = flags & CREATE_WAITABLE_TIMER_HIGH_RESOLUTION != 0;
    if flags & !(CREATE_WAITABLE_TIMER_MANUAL_RESET | CREATE_WAITABLE_TIMER_HIGH_RESOLUTION) != 0 || (high_resolution && (name.is_some() || !sa.is_null())) {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // Notification = 0, synchronization = 1.
    let kind = u32::from(flags & CREATE_WAITABLE_TIMER_MANUAL_RESET == 0) | if high_resolution { opos_winabi::sys::TIMER_HIGH_RESOLUTION } else { 0 };
    let mut h = 0;
    // SAFETY: valid out pointer and attributes.
    let s = with_attributes(name.unwrap_or(&[]), inherits(sa), OBJ_OPENIF, |oa| unsafe { nt::NtCreateTimer(&mut h, access, oa, kind) });
    created(s, h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWaitableTimerW(sa: *const SecurityAttributes, manual: i32, name: *const u16) -> usize {
    create_timer(sa, Some(wide_z(name)), u32::from(manual != 0), TIMER_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWaitableTimerA(sa: *const SecurityAttributes, manual: i32, name: *const u8) -> usize {
    create_timer(sa, Some(&ansi_arg(name)), u32::from(manual != 0), TIMER_ALL_ACCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWaitableTimerExW(sa: *const SecurityAttributes, name: *const u16, flags: u32, access: u32) -> usize {
    create_timer(sa, (!name.is_null()).then(|| wide_z(name)), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWaitableTimerExA(sa: *const SecurityAttributes, name: *const u8, flags: u32, access: u32) -> usize {
    create_timer(sa, (!name.is_null()).then(|| ansi_arg(name)).as_deref(), flags, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenWaitableTimerW(access: u32, inherit: i32, name: *const u16) -> usize {
    // SAFETY: valid out pointer and attributes.
    opened(name, |oa, h| unsafe { nt::NtOpenTimer(h, access, oa) }, inherit)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenWaitableTimerA(access: u32, inherit: i32, name: *const u8) -> usize {
    let w = ansi_arg(name);
    OpenWaitableTimerW(access, inherit, if name.is_null() { core::ptr::null() } else { w.as_ptr() })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWaitableTimer(h: usize, due: *const i64, period: i32, routine: usize, argument: usize, resume: i32) -> i32 {
    if due.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's due time; the kernel checks the rest.
    let s = unsafe { nt::NtSetTimer(h, due, routine, argument, u8::from(resume != 0), period, core::ptr::null_mut()) };
    if s < 0 {
        return fail(s);
    }
    SetLastError(0);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWaitableTimerEx(h: usize, due: *const i64, period: i32, routine: usize, argument: usize, _context: usize, delay: u32) -> i32 {
    // No timer is late on purpose, so a tolerable delay changes nothing; a
    // high-resolution timer refuses one just as it refuses `resume`, which
    // is how the kernel is told.
    // SAFETY: forwarded.
    unsafe { SetWaitableTimer(h, due, period, routine, argument, i32::from(delay != 0)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelWaitableTimer(h: usize) -> i32 {
    // SAFETY: the kernel checks the handle.
    bool_result(unsafe { nt::NtCancelTimer(h, core::ptr::null_mut()) })
}

// ---------------------------------------------------------- waits ----

/// The result of a wait call: the NTSTATUS for the WAIT_* values (they are
/// the same numbers), else WAIT_FAILED with the last error set.
fn wait_result(s: i32) -> u32 {
    if s < 0 {
        fail(s);
        return WAIT_FAILED;
    }
    s as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForMultipleObjectsEx(count: u32, handles: *const usize, all: i32, ms: u32, alertable: i32) -> u32 {
    if count == 0 || count > MAXIMUM_WAIT_OBJECTS {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return WAIT_FAILED;
    }
    let t = nt::timeout_ms(ms);
    // STD_*_HANDLE numbers stand for the standard handles.
    let mut own = [0usize; MAXIMUM_WAIT_OBJECTS as usize];
    for (i, slot) in own[..count as usize].iter_mut().enumerate() {
        // SAFETY: the caller's array of `count` handles.
        *slot = crate::file::std_handle(unsafe { handles.add(i).read() });
    }
    // SAFETY: `count` handles. WaitAll = 0, WaitAny = 1.
    wait_result(unsafe { nt::NtWaitForMultipleObjects(count, own.as_ptr(), u32::from(all == 0), u8::from(alertable != 0), nt::timeout_ptr(&t)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { WaitForMultipleObjectsEx(count, handles, all, ms, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SignalObjectAndWait(signal: usize, wait: usize, ms: u32, alertable: i32) -> u32 {
    let t = nt::timeout_ms(ms);
    // SAFETY: the kernel checks the handles.
    wait_result(unsafe { nt::NtSignalAndWaitForSingleObject(signal, wait, u8::from(alertable != 0), nt::timeout_ptr(&t)) })
}

/// How many handles a program may have has long been without a limit; it gets
/// the number back.
#[unsafe(no_mangle)]
pub extern "system" fn SetHandleCount(count: u32) -> u32 {
    count
}
