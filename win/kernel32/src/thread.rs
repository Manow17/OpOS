//! Threads (CreateThread and friends) and handle functions
//! (DuplicateHandle, Get/SetHandleInformation).

use crate::actctx;
use crate::attrlist::AttributeList;
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, fail, refuse};
use crate::file::SecurityAttributes;
use crate::nt::{self, ObjectAttributes};
use crate::procinfo::ClientIdArg;

const THREAD_ALL_ACCESS: u32 = 0x1F_FFFF;
const CREATE_SUSPENDED: u32 = 0x4;
const STACK_SIZE_PARAM_IS_A_RESERVATION: u32 = 0x1_0000;
const CURRENT_PROCESS: usize = usize::MAX;

/// THREAD_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub(crate) struct BasicInformation {
    exit_status: i32,
    teb: usize,
    process_id: usize,
    pub(crate) thread_id: usize,
    affinity: usize,
    priority: i32,
    pub(crate) base_priority: i32,
}

pub(crate) fn basic(h: usize) -> Option<BasicInformation> {
    let mut b = BasicInformation::default();
    // SAFETY: a buffer of the class's size.
    let s = unsafe { nt::NtQueryInformationThread(h, 0, (&raw mut b).cast(), size_of::<BasicInformation>() as u32, core::ptr::null_mut()) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(b)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThread(sa: *const SecurityAttributes, stack: usize, start: usize, parameter: usize, flags: u32, thread_id: *mut u32) -> usize {
    // SAFETY: forwarded.
    unsafe { CreateRemoteThread(CURRENT_PROCESS, sa, stack, start, parameter, flags, thread_id) }
}

/// CreateRemoteThread with an attribute list, which can hold nothing that is
/// for a thread here (see `attrlist`).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn CreateRemoteThreadEx(process: usize, sa: *const SecurityAttributes, stack: usize, start: usize, parameter: usize, flags: u32, list: *const AttributeList, thread_id: *mut u32) -> usize {
    // SAFETY: the caller's optional list.
    if !unsafe { crate::attrlist::is_empty(list) } {
        return refuse(ERROR_INVALID_PARAMETER) as usize;
    }
    // SAFETY: forwarded.
    unsafe { CreateRemoteThread(process, sa, stack, start, parameter, flags, thread_id) }
}

/// A thread in another process, if the handle has PROCESS_CREATE_THREAD.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRemoteThread(process: usize, sa: *const SecurityAttributes, stack: usize, start: usize, parameter: usize, flags: u32, thread_id: *mut u32) -> usize {
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let oa = ObjectAttributes::unnamed(inherit);
    let (commit, reserve) = if flags & STACK_SIZE_PARAM_IS_A_RESERVATION != 0 { (0, stack) } else { (stack, 0) };
    // Of this process, it begins with this thread's activation context, which
    // it is given before it runs.
    let context = if process == CURRENT_PROCESS { actctx::current() } else { 0 };
    let suspended = flags & CREATE_SUSPENDED != 0;
    let mut h = 0;
    // SAFETY: valid out pointer and attributes; the kernel checks the rest.
    let s = unsafe { nt::NtCreateThreadEx(&mut h, THREAD_ALL_ACCESS, &oa, process, start, parameter, u32::from(suspended || context != 0), 0, commit, reserve, 0) };
    if s < 0 {
        fail(s);
        return 0;
    }
    if !thread_id.is_null() || context != 0 {
        let id = basic(h).map_or(0, |b| b.thread_id as u32);
        if !thread_id.is_null() {
            // SAFETY: the caller's out pointer.
            unsafe { thread_id.write(id) };
        }
        if context != 0 {
            actctx::hand_down(context, id);
            if !suspended {
                ResumeThread(h);
            }
        }
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenThread(access: u32, inherit: i32, id: u32) -> usize {
    let (oa, cid) = (ObjectAttributes::unnamed(inherit != 0), ClientIdArg { process: 0, thread: id as usize });
    let mut h = 0;
    // SAFETY: valid pointers.
    let s = unsafe { nt::NtOpenThread(&mut h, access, &oa, &cid) };
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn ExitThread(code: u32) -> ! {
    // SAFETY: ends the calling thread (the process with its last one).
    unsafe { nt::RtlExitUserThread(code) }
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateThread(h: usize, code: u32) -> i32 {
    // SAFETY: the kernel checks the handle.
    let s = unsafe { nt::NtTerminateThread(h, code as i32) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExitCodeThread(h: usize, code: *mut u32) -> i32 {
    let Some(b) = basic(h) else { return 0 };
    if !code.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { code.write(b.exit_status as u32) };
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadId(h: usize) -> u32 {
    basic(h).map_or(0, |b| b.thread_id as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessIdOfThread(h: usize) -> u32 {
    basic(h).map_or(0, |b| b.process_id as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn ResumeThread(h: usize) -> u32 {
    let mut previous = 0;
    // SAFETY: the kernel checks the handle; valid out pointer.
    let s = unsafe { nt::NtResumeThread(h, &mut previous) };
    if s < 0 {
        fail(s);
        return u32::MAX;
    }
    previous
}

/// Raises the suspend count of a thread of this process; returns the
/// previous count (-1: failure).
#[unsafe(no_mangle)]
pub extern "system" fn SuspendThread(h: usize) -> u32 {
    let mut previous = 0;
    // SAFETY: the kernel checks the handle; valid out pointer.
    let s = unsafe { nt::NtSuspendThread(h, &mut previous) };
    if s < 0 {
        fail(s);
        return u32::MAX;
    }
    previous
}

/// Queues `routine(data)` as a user APC to a thread of this process: it
/// runs when that thread next waits alertably.
#[unsafe(no_mangle)]
pub extern "system" fn QueueUserAPC(routine: usize, h: usize, data: usize) -> u32 {
    // SAFETY: the kernel checks the handle; the routine runs in the target
    // thread as `routine(data, 0, 0, context)`, which a PAPCFUNC takes as
    // `routine(data)`.
    let s = unsafe { nt::NtQueueApcThread(h, routine, data, 0, 0) };
    if s < 0 { fail(s) as u32 } else { 1 }
}

/// The registers of a thread, of those the CONTEXT's flags ask for (k32ctx.c).
#[unsafe(no_mangle)]
pub extern "system" fn GetThreadContext(h: usize, context: *mut u8) -> i32 {
    // SAFETY: the kernel checks the handle and the pointer.
    let s = unsafe { nt::NtGetContextThread(h, context) };
    if s < 0 { fail(s) } else { 1 }
}

/// Breakpoints in the debug registers are refused (error 50).
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadContext(h: usize, context: *const u8) -> i32 {
    // SAFETY: the kernel checks the handle, the pointer and the registers.
    let s = unsafe { nt::NtSetContextThread(h, context) };
    if s < 0 { fail(s) } else { 1 }
}

// ---------------------------------------------------------- handles ----

const HANDLE_FLAG_INHERIT: u32 = 1;
const HANDLE_FLAG_PROTECT_FROM_CLOSE: u32 = 2;
const OBJECT_HANDLE_FLAG_INFORMATION: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateHandle(source_process: usize, source: usize, target_process: usize, target: *mut usize, access: u32, inherit: i32, options: u32) -> i32 {
    // A STD_*_HANDLE number as the source stands for that standard handle.
    let source = crate::file::std_handle(source);
    // SAFETY: the kernel checks the handles and the out pointer.
    let s = unsafe { nt::NtDuplicateObject(source_process, source, target_process, target, access, if inherit != 0 { 2 } else { 0 }, options) };
    if s < 0 { fail(s) } else { 1 }
}

fn handle_flags(h: usize) -> Option<u32> {
    let h = crate::file::std_handle(h);
    let mut info = [0u8; 2];
    // SAFETY: a 2-byte buffer for OBJECT_HANDLE_FLAG_INFORMATION.
    let s = unsafe { nt::NtQueryObject(h, OBJECT_HANDLE_FLAG_INFORMATION, info.as_mut_ptr(), 2, core::ptr::null_mut()) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some((if info[0] != 0 { HANDLE_FLAG_INHERIT } else { 0 }) | if info[1] != 0 { HANDLE_FLAG_PROTECT_FROM_CLOSE } else { 0 })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHandleInformation(h: usize, flags: *mut u32) -> i32 {
    let Some(f) = handle_flags(h) else { return 0 };
    if flags.is_null() {
        SetLastError(998); // ERROR_NOACCESS
        return 0;
    }
    // SAFETY: the caller's out pointer.
    unsafe { flags.write(f) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetHandleInformation(h: usize, mask: u32, flags: u32) -> i32 {
    let Some(old) = handle_flags(h) else { return 0 };
    let new = (old & !mask) | (flags & mask);
    let info = [u8::from(new & HANDLE_FLAG_INHERIT != 0), u8::from(new & HANDLE_FLAG_PROTECT_FROM_CLOSE != 0)];
    // SAFETY: a 2-byte OBJECT_HANDLE_FLAG_INFORMATION.
    let s = unsafe { nt::NtSetInformationObject(crate::file::std_handle(h), OBJECT_HANDLE_FLAG_INFORMATION, info.as_ptr(), 2) };
    if s < 0 { fail(s) } else { 1 }
}

