//! What is asked and set about a thread: NtQueryInformationThread and
//! NtSetInformationThread.
//!
//! Handles are checked for the rights Windows wants: either query right
//! for a query, either set right for a priority (threadprio.c).

use super::sync::thread;
use super::{SysResult, arg, object_access};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{read, write};
use crate::ntstatus::*;
use crate::proc::{self, Process};
use crate::sched::{self, Thread, class};
use alloc::sync::Arc;
use core::sync::atomic::Ordering;
use opos_winabi::sys::{THREAD_BACKGROUND_MODE, THREAD_MULTIMEDIA_PRIORITY};

/// Thread access rights (winnt.h).
const THREAD_SET_INFORMATION: u32 = 0x20;
const THREAD_QUERY_INFORMATION: u32 = 0x40;
const THREAD_SET_LIMITED_INFORMATION: u32 = 0x400;
const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x800;
const THREAD_SET_ANY: u32 = THREAD_SET_INFORMATION | THREAD_SET_LIMITED_INFORMATION;
const THREAD_QUERY_ANY: u32 = THREAD_QUERY_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION;

/// The rights a thread handle asked for `access` grants, as measured: the
/// generic ones mapped, and the limited right that comes with a full one.
pub(super) fn thread_access(access: u32) -> u32 {
    const GENERIC: [(u32, u32); 4] = [(0x8000_0000, 0x0002_0848), (0x4000_0000, 0x0002_1437), (0x2000_0000, 0x0012_1800), (0x1200_0000, 0x001F_FFFF)];
    const IMPLIED: [(u32, u32); 3] = [(0x2, 0x1000), (THREAD_SET_INFORMATION, THREAD_SET_LIMITED_INFORMATION), (THREAD_QUERY_INFORMATION, THREAD_QUERY_LIMITED_INFORMATION)];
    let added = |table: &[(u32, u32)], a: u32| table.iter().filter(|(asked, _)| a & asked != 0).fold(0, |g, (_, more)| g | more);
    let granted = access & 0x01FF_FFFF | added(&GENERIC, access);
    granted | added(&IMPLIED, granted)
}

/// The thread handle `h` names, if the handle grants one of the rights in
/// `any` (STATUS_ACCESS_DENIED otherwise).
fn thread_with(p: &Arc<Process>, h: u64, any: u32) -> Result<Arc<Thread>, NtStatus> {
    let (_, access) = object_access(p, h)?;
    let t = thread(p, h)?;
    if access & any == 0 {
        return Err(ACCESS_DENIED);
    }
    Ok(t)
}

// ----------------------------------------------------------- queries ----

const THREAD_TIMES: u32 = 1;

/// NtQueryInformationThread(thread, class, out, length, out length):
/// ThreadBasicInformation (class 0), ThreadTimes (1) and
/// ThreadPriorityBoost (14).
pub fn query_information_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let t = thread_with(p, h, THREAD_QUERY_ANY)?;
    if class == THREAD_TIMES {
        // KERNEL_USER_TIMES: creation, exit, kernel and user time.
        if len != 32 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        let (k, u) = t.times();
        let mut b = [0u8; 32];
        b[0..8].copy_from_slice(&t.created.to_le_bytes());
        b[8..16].copy_from_slice(&t.exit_time.load(core::sync::atomic::Ordering::Relaxed).to_le_bytes());
        b[16..24].copy_from_slice(&super::process::ticks_100ns(k).to_le_bytes());
        b[24..32].copy_from_slice(&super::process::ticks_100ns(u).to_le_bytes());
        crate::mm::uaccess::copy_to_user(buf, &b)?;
        if out_len != 0 {
            write::<u32>(out_len, 32)?;
        }
        return Ok(SUCCESS);
    }
    if class == THREAD_PRIORITY_BOOST {
        if len != 4 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        if buf % 4 != 0 {
            return Err(DATATYPE_MISALIGNMENT);
        }
        write::<u32>(buf, u32::from(t.no_boost.load(Ordering::Relaxed)))?;
        if out_len != 0 {
            write::<u32>(out_len, 4)?;
        }
        return Ok(SUCCESS);
    }
    if class != 0 {
        return Err(INVALID_INFO_CLASS);
    }
    const SIZE: u32 = 48;
    if len < SIZE {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    let cpus = crate::percpu::online().count() as u32;
    let affinity: u64 = if cpus >= 64 { u64::MAX } else { (1u64 << cpus) - 1 };
    let mut b = [0u8; SIZE as usize];
    b[0..4].copy_from_slice(&u.exit_status().to_le_bytes());
    b[8..16].copy_from_slice(&u.teb.to_le_bytes());
    b[16..24].copy_from_slice(&u.process.pid.to_le_bytes());
    b[24..32].copy_from_slice(&t.id.to_le_bytes());
    b[32..40].copy_from_slice(&affinity.to_le_bytes());
    b[40..44].copy_from_slice(&i32::from(t.priority()).to_le_bytes());
    b[44..48].copy_from_slice(&increment(&t, &u.process).to_le_bytes());
    crate::mm::uaccess::copy_to_user(buf, &b)?;
    if out_len != 0 {
        write::<u32>(out_len, SIZE)?;
    }
    Ok(SUCCESS)
}

/// THREAD_BASIC_INFORMATION's BasePriority: what is added to the process's
/// base, as Windows has it. Levels 15 and -15 are 16 and -16; a multimedia
/// thread's is the distance to its priority.
fn increment(t: &Thread, p: &Process) -> i32 {
    match (t.multimedia(), i32::from(t.level.load(Ordering::Relaxed))) {
        (Some(priority), _) => i32::from(priority) - i32::from(p.base_priority()),
        (None, level) if level.abs() == class::SATURATED => level + level.signum(),
        (None, level) => level,
    }
}

/// The base priority the process list reports for a thread.
pub(super) fn reported_base(t: &Thread) -> u8 {
    t.multimedia().unwrap_or_else(|| t.base_priority())
}

// ----------------------------------------------------------- setting ----

const THREAD_PRIORITY: u32 = 2;
const THREAD_BASE_PRIORITY: u32 = 3;
const THREAD_PRIORITY_BOOST: u32 = 14;
const THREAD_ZERO_TLS_CELL: u32 = 10;
const THREAD_HIDE_FROM_DEBUGGER: u32 = 17;

/// NtSetInformationThread: ThreadZeroTlsCell (TlsFree: the TLS slot is
/// cleared in every thread of the caller's process, as on Windows),
/// ThreadHideFromDebugger (accepted; there is no debugger) and the
/// priorities (see [`set_priority`]).
pub fn set_information_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use opos_winabi::teb::{TLS_EXPANSION_SLOT_COUNT, TLS_EXPANSION_SLOTS, TLS_SLOT_COUNT, TLS_SLOTS};
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32);
    if matches!(class, THREAD_PRIORITY | THREAD_BASE_PRIORITY | THREAD_PRIORITY_BOOST | THREAD_MULTIMEDIA_PRIORITY | THREAD_BACKGROUND_MODE) {
        return set_priority(p, h, class, buf, len);
    }
    let t = thread(p, h)?;
    match class {
        THREAD_ZERO_TLS_CELL => {
            if len != 4 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            if !t.user.as_ref().is_some_and(|u| Arc::ptr_eq(&u.process, p)) {
                return Err(INVALID_PARAMETER);
            }
            let index = u64::from(read::<u32>(buf)?);
            if index >= (TLS_SLOT_COUNT + TLS_EXPANSION_SLOT_COUNT) as u64 {
                return Err(INVALID_PARAMETER);
            }
            proc::with_tebs(p, |tebs| {
                for &(_, teb) in tebs {
                    let at = if index < TLS_SLOT_COUNT as u64 {
                        teb + TLS_SLOTS as u64 + 8 * index
                    } else {
                        match read::<u64>(teb + TLS_EXPANSION_SLOTS as u64)? {
                            0 => continue,
                            exp => exp + 8 * (index - TLS_SLOT_COUNT as u64),
                        }
                    };
                    write::<u64>(at, 0)?;
                }
                Ok(SUCCESS)
            })
        }
        THREAD_HIDE_FROM_DEBUGGER => {
            if len != 0 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            Ok(SUCCESS)
        }
        _ => Err(INVALID_INFO_CLASS),
    }
}

/// What the kernel's mixer runs at, above every multimedia thread.
const MIXER_PRIORITY: u8 = 24;

/// Whether `p` is the kernel's mixer. (Phase 7 piece 5 puts
/// `crate::audio::is_mixer` here.)
fn is_mixer(_p: &Process) -> bool {
    false
}

/// The classes that take an i32 about a thread's priority. Errors come in
/// Windows's order: the length, the buffer, ThreadPriority's value, the
/// handle, the other values.
fn set_priority(p: &Arc<Process>, h: u64, class: u32, buf: u64, len: u32) -> SysResult {
    if len != 4 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    if buf % 4 != 0 {
        return Err(DATATYPE_MISALIGNMENT);
    }
    let value = read::<i32>(buf)?;
    if class == THREAD_PRIORITY {
        match value {
            1..=15 => {}
            16..=31 => return Err(PRIVILEGE_NOT_HELD),
            _ => return Err(INVALID_PARAMETER),
        }
    }
    let t = thread_with(p, h, THREAD_SET_ANY)?;
    let owner = &t.user.as_ref().ok_or(INVALID_HANDLE)?.process;
    match class {
        THREAD_BASE_PRIORITY => match value {
            -2..=2 => owner.set_level(&t, value),
            -16 | 16 => owner.set_level(&t, value.signum() * class::SATURATED),
            _ => return Err(INVALID_PARAMETER),
        },
        THREAD_PRIORITY_BOOST => t.no_boost.store(value != 0, Ordering::Relaxed),
        THREAD_MULTIMEDIA_PRIORITY => match value {
            0 => owner.leave_multimedia(&t),
            16..=23 => sched::set_multimedia(&t, Some(value as u8)),
            24 if is_mixer(p) && Arc::ptr_eq(owner, p) => sched::set_base_priority(&t, MIXER_PRIORITY),
            24 => return Err(ACCESS_DENIED),
            _ => return Err(INVALID_PARAMETER),
        },
        THREAD_BACKGROUND_MODE => {
            if !Arc::ptr_eq(&t, &sched::current()) {
                return Err(INVALID_PARAMETER);
            }
            if !owner.set_background(&t, value != 0) {
                return Err(UNSUCCESSFUL);
            }
        }
        // ThreadPriority lifts a thread until its next quantum ends; here
        // it is checked and has no effect.
        _ => {}
    }
    Ok(SUCCESS)
}
