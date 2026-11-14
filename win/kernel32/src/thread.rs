//! Threads (CreateThread and friends) and handle functions
//! (DuplicateHandle, Get/SetHandleInformation).

use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, SetLastError, fail};
use crate::file::SecurityAttributes;
use crate::nt::{self, ObjectAttributes};

const THREAD_ALL_ACCESS: u32 = 0x1F_FFFF;
const CREATE_SUSPENDED: u32 = 0x4;
const STACK_SIZE_PARAM_IS_A_RESERVATION: u32 = 0x1_0000;
const CURRENT_PROCESS: usize = usize::MAX;

/// THREAD_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
struct BasicInformation {
    exit_status: i32,
    teb: usize,
    process_id: usize,
    thread_id: usize,
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

fn basic(h: usize) -> Option<BasicInformation> {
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
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: core::ptr::null(), attributes: if inherit { 2 } else { 0 }, security: 0, qos: 0 };
    let (commit, reserve) = if flags & STACK_SIZE_PARAM_IS_A_RESERVATION != 0 { (0, stack) } else { (stack, 0) };
    let mut h = 0;
    // SAFETY: valid out pointer and attributes; the kernel checks the rest.
    let s = unsafe { nt::NtCreateThreadEx(&mut h, THREAD_ALL_ACCESS, &oa, CURRENT_PROCESS, start, parameter, u32::from(flags & CREATE_SUSPENDED != 0), 0, commit, reserve, 0) };
    if s < 0 {
        fail(s);
        return 0;
    }
    if !thread_id.is_null() {
        let id = basic(h).map_or(0, |b| b.thread_id as u32);
        // SAFETY: the caller's out pointer.
        unsafe { thread_id.write(id) };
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

// ------------------------------------- what the scheduler does not have ----

const THREAD_PRIORITY_NORMAL: i32 = 0;

/// Every thread runs at normal priority: OpOS's scheduler has none.
#[unsafe(no_mangle)]
pub extern "system" fn GetThreadPriority(_h: usize) -> i32 {
    THREAD_PRIORITY_NORMAL
}

/// Setting the priority it already has succeeds; others cannot be given.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadPriority(_h: usize, priority: i32) -> i32 {
    if priority == THREAD_PRIORITY_NORMAL {
        return 1;
    }
    SetLastError(ERROR_CALL_NOT_IMPLEMENTED);
    0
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

/// A thread's registers cannot be read or written from outside.
#[unsafe(no_mangle)]
pub extern "system" fn GetThreadContext(_h: usize, _context: *mut u8) -> i32 {
    SetLastError(ERROR_CALL_NOT_IMPLEMENTED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadContext(_h: usize, _context: *const u8) -> i32 {
    SetLastError(ERROR_CALL_NOT_IMPLEMENTED);
    0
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

// ------------------------------------------------------------ pipes ----

const FSCTL_PIPE_PEEK: u32 = 0x0011_400C;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePipe(read: *mut usize, write: *mut usize, sa: *const SecurityAttributes, size: u32) -> i32 {
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let (mut r, mut w) = (0, 0);
    // SAFETY: valid out pointers.
    let s = unsafe { nt::OpCreatePipe(&mut r, &mut w, size, if inherit { 2 } else { 0 }) };
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's out pointers.
    unsafe {
        read.write(r);
        write.write(w);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekNamedPipe(h: usize, buf: *mut u8, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32 {
    // FILE_PIPE_PEEK_BUFFER: state, available, messages, message length,
    // then the data.
    let want = if buf.is_null() { 0 } else { size as usize };
    let mut out = alloc::vec![0u8; 16 + want];
    let mut iosb = nt::IoStatus::default();
    // SAFETY: valid buffers.
    let s = unsafe { nt::NtFsControlFile(h, 0, 0, 0, &mut iosb, FSCTL_PIPE_PEEK, core::ptr::null(), 0, out.as_mut_ptr(), out.len() as u32) };
    // STATUS_BUFFER_OVERFLOW: more is buffered than was asked for.
    if s < 0 && s != STATUS_BUFFER_OVERFLOW {
        return fail(s);
    }
    let n = iosb.information.saturating_sub(16).min(want);
    let avail = u32::from_le_bytes(out[4..8].try_into().unwrap());
    // SAFETY: the caller's buffers.
    unsafe {
        if n > 0 {
            core::ptr::copy_nonoverlapping(out.as_ptr().add(16), buf, n);
        }
        if !read.is_null() {
            read.write(n as u32);
        }
        if !available.is_null() {
            available.write(avail);
        }
        if !left.is_null() {
            // Message length minus bytes read, as Windows computes it even
            // for byte pipes (whose message length is 0).
            left.write(0u32.wrapping_sub(n as u32));
        }
    }
    1
}
