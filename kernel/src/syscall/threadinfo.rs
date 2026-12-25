//! What is asked and set about a thread: NtOpenThread,
//! NtQueryInformationThread and NtSetInformationThread.
//!
//! The processors a thread asks to run on (its affinity and its ideal one) are
//! kept and given back, but the scheduler does not look at them yet.
//!
//! Handles are checked for the rights Windows wants: either query right
//! for a query, either set right for a priority (threadprio.c).

use super::sync::thread;
use super::{SysResult, arg, object_access};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{read, write};
use crate::ntstatus::*;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{self, Thread, class};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_winabi::sys::{THREAD_BACKGROUND_MODE, THREAD_CYCLES, THREAD_MULTIMEDIA_PRIORITY};

/// Thread access rights (winnt.h).
pub(super) const THREAD_TERMINATE: u32 = 0x1;
pub(super) const THREAD_SUSPEND_RESUME: u32 = 0x2;
pub(super) const THREAD_GET_CONTEXT: u32 = 0x8;
pub(super) const THREAD_SET_CONTEXT: u32 = 0x10;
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
pub(super) fn thread_with(p: &Arc<Process>, h: u64, any: u32) -> Result<Arc<Thread>, NtStatus> {
    let (_, access) = object_access(p, h)?;
    let t = thread(p, h)?;
    if access & any == 0 {
        return Err(ACCESS_DENIED);
    }
    Ok(t)
}

/// NtOpenThread(out handle, access, object attributes*, CLIENT_ID*): the
/// client id's process, if it gives one, must be the thread's. The threads of
/// a process that other programs may not reach into can be waited for and
/// asked about.
pub fn open_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    const SYNCHRONIZE: u32 = 0x10_0000;
    const HARMLESS: u32 = SYNCHRONIZE | THREAD_QUERY_LIMITED_INFORMATION;
    let (out, access, oa, cid) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?);
    write::<u64>(out, 0)?;
    let inherit = super::sync::attributes(oa)?.inherit;
    if cid == 0 {
        return Err(INVALID_PARAMETER_MIX);
    }
    let (pid, tid) = (read::<u64>(cid)?, read::<u64>(cid + 8)?);
    let t = proc::processes().iter().filter(|q| pid == 0 || q.pid == pid).find_map(|q| proc::thread_of(q, tid)).ok_or(INVALID_CID)?;
    let owner = &t.user.as_ref().ok_or(INVALID_CID)?.process;
    let granted = thread_access(access);
    let closed = !Arc::ptr_eq(owner, p) && super::process::is_trusted(owner);
    if granted == 0 || (closed && granted & !HARMLESS != 0) {
        return Err(ACCESS_DENIED);
    }
    super::sync::give_access(p, out, Object::Thread(t.clone()), inherit, granted)?;
    Ok(SUCCESS)
}

// ------------------------------------------------------------- notes ----

const THREAD_AFFINITY_MASK: u32 = 4;
const THREAD_IDEAL_PROCESSOR: u32 = 13;
const THREAD_PAGE_PRIORITY: u32 = 24;
const THREAD_GROUP_INFORMATION: u32 = 30;
const THREAD_IDEAL_PROCESSOR_EX: u32 = 33;
const THREAD_NAME: u32 = 38;
/// MAXIMUM_PROCESSORS: SetThreadIdealProcessor only asks.
const ANY_PROCESSOR: u32 = 64;
const MEMORY_PRIORITY_NORMAL: u32 = 5;
/// UNICODE_STRING.
const STRING_SIZE: u32 = 16;

/// What programs note about a thread.
pub struct ThreadNotes {
    /// The processors it may run on, 0 for all.
    affinity: AtomicU64,
    ideal: AtomicU32,
    /// MEMORY_PRIORITY: a hint for paging, which OpOS does not do.
    page_priority: AtomicU32,
    /// Its description, in UTF-16.
    name: SpinLock<Option<Arc<Vec<u8>>>>,
}

fn processors() -> u32 {
    crate::percpu::online().count() as u32
}

/// A mask of all processors.
fn all_processors() -> u64 {
    let n = processors();
    if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }
}

impl ThreadNotes {
    pub const fn new() -> ThreadNotes {
        ThreadNotes { affinity: AtomicU64::new(0), ideal: AtomicU32::new(0), page_priority: AtomicU32::new(MEMORY_PRIORITY_NORMAL), name: SpinLock::new(None) }
    }

    fn affinity(&self) -> u64 {
        match self.affinity.load(Ordering::Relaxed) {
            0 => all_processors(),
            mask => mask,
        }
    }

    /// The answer for `class`, None for one that is no note.
    fn query(&self, class: u32, buf: u64, len: u32, out_len: u64) -> Option<SysResult> {
        let data = match class {
            THREAD_GROUP_INFORMATION => {
                // GROUP_AFFINITY: the mask, then group 0.
                let mut b = alloc::vec![0u8; 16];
                b[..8].copy_from_slice(&self.affinity().to_le_bytes());
                b
            }
            // PROCESSOR_NUMBER: a u16 for the group, then the number.
            THREAD_IDEAL_PROCESSOR_EX => alloc::vec![0, 0, self.ideal.load(Ordering::Relaxed) as u8, 0],
            THREAD_PAGE_PRIORITY => self.page_priority.load(Ordering::Relaxed).to_le_bytes().to_vec(),
            THREAD_NAME => return Some(self.give_name(buf, len, out_len)),
            _ => return None,
        };
        if len as usize != data.len() {
            return Some(Err(INFO_LENGTH_MISMATCH));
        }
        Some(reply(buf, &data, out_len))
    }

    /// THREAD_NAME_INFORMATION: a UNICODE_STRING and its text.
    fn give_name(&self, buf: u64, len: u32, out_len: u64) -> SysResult {
        let held = self.name.lock().clone();
        let name: &[u8] = held.as_ref().map_or(&[], |n| n.as_slice());
        let need = STRING_SIZE + name.len() as u32;
        let text = buf.checked_add(u64::from(STRING_SIZE)).ok_or(ACCESS_VIOLATION)?;
        if len < need {
            if out_len != 0 {
                write::<u32>(out_len, need)?;
            }
            return Err(BUFFER_TOO_SMALL);
        }
        let mut b = [0u8; STRING_SIZE as usize];
        b[0..2].copy_from_slice(&(name.len() as u16).to_le_bytes());
        b[2..4].copy_from_slice(&(name.len() as u16).to_le_bytes());
        b[8..16].copy_from_slice(&text.to_le_bytes());
        crate::mm::uaccess::copy_to_user(text, name)?;
        reply(buf, &b, 0)?;
        if out_len != 0 {
            write::<u32>(out_len, need)?;
        }
        Ok(SUCCESS)
    }

    /// Sets the note `class`, which [`is_note`] knows.
    fn set(&self, class: u32, buf: u64, len: u32) -> SysResult {
        let size = match class {
            THREAD_AFFINITY_MASK => 8,
            THREAD_IDEAL_PROCESSOR | THREAD_IDEAL_PROCESSOR_EX | THREAD_PAGE_PRIORITY => 4,
            _ => STRING_SIZE,
        };
        if len != size {
            return Err(INFO_LENGTH_MISMATCH);
        }
        match class {
            THREAD_AFFINITY_MASK => self.set_affinity(read::<u64>(buf)?),
            THREAD_GROUP_INFORMATION => {
                let (mask, group) = (read::<u64>(buf)?, read::<u64>(buf + 8)?);
                // The group and the reserved words after it are 0.
                if group != 0 {
                    return Err(INVALID_PARAMETER);
                }
                self.set_affinity(mask)
            }
            THREAD_IDEAL_PROCESSOR | THREAD_IDEAL_PROCESSOR_EX => {
                let value = read::<u32>(buf)?;
                let number = if class == THREAD_IDEAL_PROCESSOR { value } else { value >> 16 };
                if class == THREAD_IDEAL_PROCESSOR && number == ANY_PROCESSOR {
                    return Ok(SUCCESS);
                }
                if number >= processors() || (class == THREAD_IDEAL_PROCESSOR_EX && value & 0xFFFF != 0) {
                    return Err(INVALID_PARAMETER);
                }
                self.ideal.store(number, Ordering::Relaxed);
                Ok(SUCCESS)
            }
            THREAD_PAGE_PRIORITY => {
                let priority = read::<u32>(buf)?;
                if !(1..=MEMORY_PRIORITY_NORMAL).contains(&priority) {
                    return Err(INVALID_PARAMETER);
                }
                self.page_priority.store(priority, Ordering::Relaxed);
                Ok(SUCCESS)
            }
            _ => {
                let (bytes, text) = (read::<u16>(buf)?, read::<u64>(buf + 8)?);
                if bytes % 2 != 0 {
                    return Err(INVALID_PARAMETER);
                }
                let mut name = super::file::buffer(usize::from(bytes))?;
                crate::mm::uaccess::copy_from_user(&mut name, text)?;
                let old = self.name.lock().replace(Arc::new(name));
                drop(old); // outside the lock
                Ok(SUCCESS)
            }
        }
    }

    fn set_affinity(&self, mask: u64) -> SysResult {
        if mask == 0 || mask & !all_processors() != 0 {
            return Err(INVALID_PARAMETER);
        }
        self.affinity.store(mask, Ordering::Relaxed);
        Ok(SUCCESS)
    }
}

/// Whether NtSetInformationThread's `class` is a note.
fn is_note(class: u32) -> bool {
    matches!(
        class,
        THREAD_AFFINITY_MASK | THREAD_IDEAL_PROCESSOR | THREAD_PAGE_PRIORITY | THREAD_GROUP_INFORMATION | THREAD_IDEAL_PROCESSOR_EX | THREAD_NAME
    )
}

/// Writes an answer and its length.
fn reply(buf: u64, data: &[u8], out_len: u64) -> SysResult {
    crate::mm::uaccess::copy_to_user(buf, data)?;
    if out_len != 0 {
        write::<u32>(out_len, data.len() as u32)?;
    }
    Ok(SUCCESS)
}

// ----------------------------------------------------------- queries ----

const THREAD_TIMES: u32 = 1;

/// NtQueryInformationThread(thread, class, out, length, out length):
/// ThreadBasicInformation (class 0), ThreadTimes (1), ThreadPriorityBoost
/// (14), the notes and THREAD_CYCLES.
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
        return reply(buf, &b, out_len);
    }
    if class == THREAD_CYCLES {
        if len != 8 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        let (k, u) = t.times();
        return reply(buf, &(k + u).to_le_bytes(), out_len);
    }
    if let Some(answer) = t.user.as_ref().and_then(|u| u.notes.query(class, buf, len, out_len)) {
        return answer;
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
    let mut b = [0u8; SIZE as usize];
    b[0..4].copy_from_slice(&u.exit_status().to_le_bytes());
    b[8..16].copy_from_slice(&u.teb.to_le_bytes());
    b[16..24].copy_from_slice(&u.process.pid.to_le_bytes());
    b[24..32].copy_from_slice(&t.id.to_le_bytes());
    b[32..40].copy_from_slice(&u.notes.affinity().to_le_bytes());
    b[40..44].copy_from_slice(&i32::from(t.priority()).to_le_bytes());
    b[44..48].copy_from_slice(&increment(&t, &u.process).to_le_bytes());
    reply(buf, &b, out_len)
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
/// ThreadHideFromDebugger (accepted; there is no debugger), the notes and
/// the priorities (see [`set_priority`]).
pub fn set_information_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use opos_winabi::teb::{TLS_EXPANSION_SLOT_COUNT, TLS_EXPANSION_SLOTS, TLS_SLOT_COUNT, TLS_SLOTS};
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32);
    if matches!(class, THREAD_PRIORITY | THREAD_BASE_PRIORITY | THREAD_PRIORITY_BOOST | THREAD_MULTIMEDIA_PRIORITY | THREAD_BACKGROUND_MODE) {
        return set_priority(p, h, class, buf, len);
    }
    if is_note(class) {
        let t = thread_with(p, h, THREAD_SET_ANY)?;
        return t.user.as_ref().ok_or(INVALID_HANDLE)?.notes.set(class, buf, len);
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
            24 if crate::audio::is_mixer(p) && Arc::ptr_eq(owner, p) => sched::set_base_priority(&t, MIXER_PRIORITY),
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
