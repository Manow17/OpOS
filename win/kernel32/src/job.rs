//! Job objects: a group of processes that are watched, limited and ended
//! together (the rules are in the kernel's `proc::job`).
//!
//! Of the limits, OpOS keeps KILL_ON_JOB_CLOSE, both BREAKAWAY ones,
//! ACTIVE_PROCESS, PROCESS_MEMORY and DIE_ON_UNHANDLED_EXCEPTION. The others
//! and restrictions of the user interface fail with ERROR_NOT_SUPPORTED.

use crate::error::{ERROR_INVALID_PARAMETER, fail, refuse};
use crate::file::{SecurityAttributes, ansi_arg, wide_z};
use crate::nt;
use crate::objects::{OBJ_OPENIF, bool_result, created, inherits, opened, with_attributes};

const JOB_OBJECT_ALL_ACCESS: u32 = 0x1F_003F;

fn create(sa: *const SecurityAttributes, name: &[u16]) -> usize {
    let mut h = 0;
    // SAFETY: valid out pointer and attributes.
    let s = with_attributes(name, inherits(sa), OBJ_OPENIF, |oa| unsafe { nt::NtCreateJobObject(&mut h, JOB_OBJECT_ALL_ACCESS, oa) });
    created(s, h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateJobObjectW(sa: *const SecurityAttributes, name: *const u16) -> usize {
    create(sa, wide_z(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateJobObjectA(sa: *const SecurityAttributes, name: *const u8) -> usize {
    create(sa, &ansi_arg(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenJobObjectW(access: u32, inherit: i32, name: *const u16) -> usize {
    // SAFETY: valid out pointer and attributes.
    opened(name, |oa, h| unsafe { nt::NtOpenJobObject(h, access, oa) }, inherit)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenJobObjectA(access: u32, inherit: i32, name: *const u8) -> usize {
    if name.is_null() {
        return refuse(ERROR_INVALID_PARAMETER) as usize;
    }
    OpenJobObjectW(access, inherit, ansi_arg(name).as_ptr())
}

#[unsafe(no_mangle)]
pub extern "system" fn AssignProcessToJobObject(job: usize, process: usize) -> i32 {
    // SAFETY: the kernel checks the handles.
    bool_result(unsafe { nt::NtAssignProcessToJobObject(job, process) })
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateJobObject(job: usize, code: u32) -> i32 {
    // SAFETY: the kernel checks the handle.
    bool_result(unsafe { nt::NtTerminateJobObject(job, code as i32) })
}

/// Whether the process is in `job`, or in any job if that is 0.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsProcessInJob(process: usize, job: usize, result: *mut i32) -> i32 {
    const STATUS_PROCESS_IN_JOB: i32 = 0x124;
    // SAFETY: the kernel checks the handles.
    let s = unsafe { nt::NtIsProcessInJob(process, job) };
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's out pointer.
    unsafe { result.write(i32::from(s == STATUS_PROCESS_IN_JOB)) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryInformationJobObject(job: usize, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32 {
    // SAFETY: the kernel checks the handle and the buffers.
    bool_result(unsafe { nt::NtQueryInformationJobObject(job, class, buffer, length, out_length) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetInformationJobObject(job: usize, class: u32, buffer: *const u8, length: u32) -> i32 {
    // SAFETY: the kernel checks the handle and the buffer.
    bool_result(unsafe { nt::NtSetInformationJobObject(job, class, buffer, length) })
}
