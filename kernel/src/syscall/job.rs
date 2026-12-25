//! The system calls for job objects (what jobs do is in `proc::job`).
//!
//! Limits that OpOS cannot hold a process to (times, affinity, priority,
//! working set, memory of the whole job) and restrictions of the user
//! interface are refused with STATUS_NOT_SUPPORTED, so that a program does
//! not rely on them. Errors come in Windows's order.

use super::process::ticks_100ns;
use super::sync::{create_named, open_named};
use super::{SysResult, arg, object, object_access, process_with};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{copy_from_user, copy_to_user, write};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::proc::job::{self, Job, JobHandle, Limits};
use crate::proc::names::Kind;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// The rights to a job (winnt.h).
const JOB_OBJECT_ASSIGN_PROCESS: u32 = 0x1;
const JOB_OBJECT_SET_ATTRIBUTES: u32 = 0x2;
const JOB_OBJECT_QUERY: u32 = 0x4;
const JOB_OBJECT_TERMINATE: u32 = 0x8;
const JOB_OBJECT_ALL_ACCESS: u32 = 0x1F_003F;

/// The rights a job handle asked for `access` grants, the generic ones
/// mapped to what they stand for.
pub(super) fn job_access(access: u32) -> u32 {
    let generic = |bits: u32, rights: u32| if access & bits != 0 { rights } else { 0 };
    access & JOB_OBJECT_ALL_ACCESS
        | generic(0x8000_0000, 0x2_0000 | JOB_OBJECT_QUERY)
        | generic(0x4000_0000, 0x2_0000 | JOB_OBJECT_ASSIGN_PROCESS | JOB_OBJECT_SET_ATTRIBUTES | JOB_OBJECT_TERMINATE)
        | generic(0x2000_0000, 0x12_0000)
        | generic(0x1000_0000 | 0x0200_0000, JOB_OBJECT_ALL_ACCESS)
}

/// The job `h` names, if the handle grants `right`.
pub(super) fn job_with(p: &Arc<Process>, h: u64, right: u32) -> Result<Arc<JobHandle>, NtStatus> {
    let (Object::Job(job), access) = object_access(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & right == 0 {
        return Err(ACCESS_DENIED);
    }
    Ok(job)
}

/// NtCreateJobObject(out handle, access, object attributes).
pub fn create(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    create_named(f, p, Kind::Job, || Object::Job(Arc::new(JobHandle(Job::new()))))
}

/// NtOpenJobObject(out handle, access, object attributes).
pub fn open(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open_named(f, p, Kind::Job)
}

/// NtAssignProcessToJobObject(job, process): the process handle must allow
/// both to set a quota and to end the process.
pub fn assign_process(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    const PROCESS_SET_QUOTA: u32 = 0x100;
    let (job, process) = (arg(f, 0)?, arg(f, 1)?);
    let job = job_with(p, job, JOB_OBJECT_ASSIGN_PROCESS)?;
    process_with(p, process, PROCESS_SET_QUOTA)?;
    let q = process_with(p, process, super::PROCESS_TERMINATE)?;
    if super::process::is_trusted(&q) && !Arc::ptr_eq(&q, p) {
        return Err(ACCESS_DENIED);
    }
    job::assign(&job.0, &q)?;
    Ok(SUCCESS)
}

/// NtTerminateJobObject(job, exit status).
pub fn terminate(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let status = arg(f, 1)? as NtStatus;
    job_with(p, arg(f, 0)?, JOB_OBJECT_TERMINATE)?.0.terminate(status);
    Ok(SUCCESS)
}

/// NtIsProcessInJob(process, job or 0 for any): says so by its status.
pub fn is_process_in(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (process, job) = (arg(f, 0)?, arg(f, 1)?);
    let q = process_with(p, process, super::PROCESS_QUERY_ANY)?;
    let within = if job == 0 { job::contains(None, &q) } else { job::contains(Some(&job_with(p, job, JOB_OBJECT_QUERY)?.0), &q) };
    Ok(if within { PROCESS_IN_JOB } else { PROCESS_NOT_IN_JOB })
}

const BASIC_ACCOUNTING: u32 = 1;
const BASIC_LIMIT: u32 = 2;
const PROCESS_ID_LIST: u32 = 3;
const UI_RESTRICTIONS: u32 = 4;
const COMPLETION_PORT: u32 = 7;
const EXTENDED_LIMIT: u32 = 9;

/// The sizes of JOBOBJECT_BASIC_LIMIT_INFORMATION and
/// JOBOBJECT_EXTENDED_LIMIT_INFORMATION, and where their fields are.
const BASIC_SIZE: usize = 64;
const EXTENDED_SIZE: usize = 144;
const LIMIT_FLAGS: usize = 16;
const ACTIVE_LIMIT: usize = 40;
const PRIORITY_CLASS: usize = 56;
const SCHEDULING_CLASS: usize = 60;
const PROCESS_MEMORY_LIMIT: usize = 112;
const PEAK_PROCESS_MEMORY: usize = 128;
const PEAK_JOB_MEMORY: usize = 136;

/// The limits a basic structure can carry, all there are, and those a job
/// of OpOS keeps.
const BASIC_LIMITS: u32 = 0xFF;
const ALL_LIMITS: u32 = 0x7FFF;
const KEPT_LIMITS: u32 = job::LIMIT_ACTIVE_PROCESS
    | job::LIMIT_PROCESS_MEMORY
    | job::LIMIT_DIE_ON_UNHANDLED_EXCEPTION
    | job::LIMIT_BREAKAWAY_OK
    | job::LIMIT_SILENT_BREAKAWAY_OK
    | job::LIMIT_KILL_ON_JOB_CLOSE;

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn get64(b: &[u8; EXTENDED_SIZE], at: usize) -> u64 {
    core::array::from_fn::<_, 8, _>(|i| b[at + i]).iter().rev().fold(0, |v, &byte| v << 8 | u64::from(byte))
}

/// JOBOBJECT_BASIC_ACCOUNTING_INFORMATION. (No limit of OpOS ends a process,
/// so the number of those is 0.)
fn accounting(job: &Job) -> [u8; 48] {
    let a = job.accounting();
    let (user, kernel) = (ticks_100ns(a.user), ticks_100ns(a.kernel));
    let mut b = [0; 48];
    for (i, time) in [user, kernel, user, kernel].into_iter().enumerate() {
        put64(&mut b, 8 * i, time);
    }
    for (i, n) in [a.faults as u32, a.total, a.active].into_iter().enumerate() {
        put32(&mut b, 32 + 4 * i, n);
    }
    b
}

/// JOBOBJECT_EXTENDED_LIMIT_INFORMATION, which starts with the basic one.
fn limits(job: &Job) -> [u8; EXTENDED_SIZE] {
    const NORMAL_PRIORITY_CLASS: u32 = 0x20;
    let (l, a) = (job.limits(), job.accounting());
    let mut b = [0; EXTENDED_SIZE];
    put32(&mut b, LIMIT_FLAGS, l.flags);
    put32(&mut b, ACTIVE_LIMIT, l.active);
    put32(&mut b, PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
    put32(&mut b, SCHEDULING_CLASS, 5);
    put64(&mut b, PROCESS_MEMORY_LIMIT, l.process_memory);
    put64(&mut b, PEAK_PROCESS_MEMORY, a.peak_process);
    put64(&mut b, PEAK_JOB_MEMORY, a.peak_job);
    b
}

/// JOBOBJECT_BASIC_PROCESS_ID_LIST with as many ids as fit into `len` bytes,
/// and STATUS_BUFFER_OVERFLOW if that is not all.
fn process_ids(job: &Job, len: usize) -> (Vec<u8>, usize, NtStatus) {
    let ids = job.process_ids();
    let fit = ids.len().min((len - 8) / 8);
    let mut b = alloc::vec![0; 8 + 8 * fit];
    put32(&mut b, 0, ids.len() as u32);
    put32(&mut b, 4, fit as u32);
    for (i, id) in ids[..fit].iter().enumerate() {
        put64(&mut b, 8 + 8 * i, *id);
    }
    (b, 8 + 8 * ids.len(), if fit < ids.len() { BUFFER_OVERFLOW } else { SUCCESS })
}

/// NtQueryInformationJobObject(job or 0 for the caller's own, class, buffer,
/// length, out length). The accounting with I/O counts is not there: OpOS
/// does not count a process's reads and writes.
pub fn query_information(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    let fits = match class {
        BASIC_ACCOUNTING => len == 48,
        BASIC_LIMIT => len == BASIC_SIZE,
        PROCESS_ID_LIST => len >= 16,
        UI_RESTRICTIONS => len == 4,
        EXTENDED_LIMIT => len == EXTENDED_SIZE,
        _ => return Err(INVALID_INFO_CLASS),
    };
    if !fits {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let job = if h == 0 { job::of(p).ok_or(ACCESS_DENIED)? } else { job_with(p, h, JOB_OBJECT_QUERY)?.0.clone() };
    let (status, size) = match class {
        BASIC_ACCOUNTING => {
            copy_to_user(buf, &accounting(&job))?;
            (SUCCESS, len)
        }
        PROCESS_ID_LIST => {
            let (list, size, status) = process_ids(&job, len);
            copy_to_user(buf, &list)?;
            (status, size)
        }
        UI_RESTRICTIONS => {
            write::<u32>(buf, 0)?;
            (SUCCESS, len)
        }
        _ => {
            copy_to_user(buf, &limits(&job)[..len])?;
            (SUCCESS, len)
        }
    };
    if out_len != 0 {
        write::<u32>(out_len, size as u32)?;
    }
    if status == SUCCESS { Ok(status) } else { Err(status) }
}

/// NtSetInformationJobObject(job, class, buffer, length).
pub fn set_information(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize);
    let size = match class {
        BASIC_LIMIT => BASIC_SIZE,
        EXTENDED_LIMIT => EXTENDED_SIZE,
        COMPLETION_PORT => 16,
        UI_RESTRICTIONS => 4,
        _ => return Err(INVALID_INFO_CLASS),
    };
    if len != size {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let mut b = [0; EXTENDED_SIZE];
    copy_from_user(&mut b[..size], buf)?;
    let job = job_with(p, h, JOB_OBJECT_SET_ATTRIBUTES)?;
    match class {
        COMPLETION_PORT => {
            let (key, port) = (get64(&b, 0), get64(&b, 8));
            let port = match port {
                0 => None,
                _ => match object(p, port)? {
                    Object::Port(port) => Some((key, port.0.clone())),
                    _ => return Err(OBJECT_TYPE_MISMATCH),
                },
            };
            job.0.set_port(port)?;
        }
        UI_RESTRICTIONS => {
            if b[..4] != [0; 4] {
                return Err(NOT_SUPPORTED);
            }
        }
        _ => job.0.set_limits(asked_limits(&b, if class == BASIC_LIMIT { BASIC_LIMITS } else { ALL_LIMITS })?),
    }
    Ok(SUCCESS)
}

/// The limits a structure asks for, of those in `valid`.
fn asked_limits(b: &[u8; EXTENDED_SIZE], valid: u32) -> Result<Limits, NtStatus> {
    let get32 = |at| get64(b, at) as u32;
    let flags = get32(LIMIT_FLAGS);
    let mut limits = Limits { flags, ..Limits::default() };
    if flags & job::LIMIT_ACTIVE_PROCESS != 0 {
        limits.active = get32(ACTIVE_LIMIT);
    }
    if flags & job::LIMIT_PROCESS_MEMORY != 0 {
        limits.process_memory = get64(b, PROCESS_MEMORY_LIMIT);
    }
    if flags & !valid != 0 || flags & job::LIMIT_PROCESS_MEMORY != 0 && limits.process_memory == 0 {
        return Err(INVALID_PARAMETER);
    }
    if flags & !KEPT_LIMITS != 0 {
        return Err(NOT_SUPPORTED);
    }
    Ok(limits)
}
