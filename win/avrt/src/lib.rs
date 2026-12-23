//! OpOS's avrt.dll: threads with multimedia deadlines (Windows's Multimedia
//! Class Scheduler). A thread that joins a task runs above every ordinary
//! one, for a bounded share of each processor (the kernel's
//! `sched::priority`), until it leaves.
//!
//! Measured on Windows 11 (avrt.c):
//! * A task of the category Medium runs at 15 plus its Priority value,
//!   AvSetMmThreadPriority's -2 to 2 is added to that. The category High
//!   runs at 23 to 26 there; here at 23, as 24 is the mixer's.
//! * GetThreadPriority tells the distance from the process's base. The
//!   priority stays when the class changes; SetThreadPriority replaces it
//!   until the next AvSetMmThreadPriority (there also until the thread has
//!   used up its share once). Leaving brings back the level the thread had
//!   when it joined.
//! * Any thread may use a handle. AvRevertMmThreadCharacteristics closes
//!   whatever handle it is given.
//! * A task index names a group of threads in the same task, and is good
//!   while one of them is in it.
//!
//! Unlike Windows: the tasks are a table, not the registry's; an index is
//! good in its own process only; closing a handle with CloseHandle does not
//! leave the task, and a duplicate of one is no such handle.

#![no_std]

extern crate alloc;

mod sys;
mod tasks;

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::sys::THREAD_MULTIMEDIA_PRIORITY;
use sys::{
    CURRENT_PROCESS, CURRENT_THREAD, CloseHandle, CreateEventW, DUPLICATE_SAME_ACCESS, DuplicateHandle, GetHandleInformation, SetLastError, THREAD_BASE_PRIORITY,
    WaitForSingleObject,
};
use tasks::Task;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;
const ERROR_NOACCESS: u32 = 998;
const ERROR_SERVICE_DISABLED: u32 = 1058;
const ERROR_INVALID_TASK_NAME: u32 = 1550;
const ERROR_INVALID_TASK_INDEX: u32 = 1551;
const ERROR_THREAD_ALREADY_IN_TASK: u32 = 1552;

/// The part of each processor kept for ordinary threads, in percent.
const SYSTEM_RESPONSIVENESS: u32 = 20;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

// ------------------------------------------------------- who is in what ----

/// A thread in a task.
struct Member {
    /// What the program holds: an event that is always signaled (Windows's
    /// handle can be waited for as well).
    handle: usize,
    /// The thread, by a handle of our own.
    thread: usize,
    id: u32,
    task: &'static Task,
    index: u32,
    /// Its level when it joined, as ThreadBasePriority takes it.
    level: i32,
}

impl Member {
    /// False once the thread has ended or the program closed the handle.
    fn is_current(&self) -> bool {
        let mut flags = 0;
        // SAFETY: valid out pointer; handles are checked by the kernel.
        unsafe { WaitForSingleObject(self.thread, 0) != 0 && GetHandleInformation(self.handle, &mut flags) != 0 }
    }

    /// Gives the thread the task's priority, `relative` to its middle.
    fn raise(&self, relative: i32) {
        sys::set_thread(self.thread, THREAD_MULTIMEDIA_PRIORITY, self.task.priority(relative));
    }
}

struct Members {
    list: Vec<Member>,
    last_index: u32,
}

/// [`Members`] behind an SRW lock: a thread that waits for it sleeps, so
/// one at 23 never spins against a holder below it.
struct Shared {
    lock: UnsafeCell<usize>,
    members: UnsafeCell<Members>,
}

// SAFETY: `members` is only reached with `lock` held.
unsafe impl Sync for Shared {}

static SHARED: Shared = Shared { lock: UnsafeCell::new(0), members: UnsafeCell::new(Members { list: Vec::new(), last_index: 0 }) };

impl Shared {
    fn with<R>(&self, f: impl FnOnce(&mut Members) -> R) -> R {
        // SAFETY: the SRW lock is ours alone and makes the access exclusive.
        unsafe {
            sys::AcquireSRWLockExclusive(self.lock.get());
            let r = f(&mut *self.members.get());
            sys::ReleaseSRWLockExclusive(self.lock.get());
            r
        }
    }
}

/// The result of a BOOL function: TRUE, or FALSE with the error.
fn result(r: Result<(), u32>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => {
            // SAFETY: a plain call.
            unsafe { SetLastError(e) };
            0
        }
    }
}

// ------------------------------------------------------------ joining ----

/// The calling thread joins `task`: a group of its own if `index` is 0 (or
/// -1), else the one `index` names. Returns the handle and the index.
fn join(task: &'static Task, index: u32) -> Result<(usize, u32), u32> {
    // SAFETY: a plain call.
    let id = unsafe { sys::GetCurrentThreadId() };
    SHARED.with(|m| {
        m.list.retain(|x| {
            let keep = x.is_current();
            if !keep {
                // SAFETY: our own handle.
                unsafe { CloseHandle(x.thread) };
            }
            keep
        });
        if m.list.iter().any(|x| x.id == id) {
            return Err(ERROR_THREAD_ALREADY_IN_TASK);
        }
        let index = if index == 0 || index == u32::MAX {
            m.last_index += 1;
            m.last_index
        } else if m.list.iter().any(|x| x.index == index && core::ptr::eq(x.task, task)) {
            index
        } else {
            return Err(ERROR_INVALID_TASK_INDEX);
        };
        let member = enter(task, id, index)?;
        let handle = member.handle;
        m.list.push(member);
        Ok((handle, index))
    })
}

/// Makes the calling thread, `id`, a member at the task's priority.
fn enter(task: &'static Task, id: u32, index: u32) -> Result<Member, u32> {
    let mut thread = 0;
    // SAFETY: a valid out pointer.
    if unsafe { DuplicateHandle(CURRENT_PROCESS, CURRENT_THREAD, CURRENT_PROCESS, &mut thread, 0, 0, DUPLICATE_SAME_ACCESS) } == 0 {
        return Err(sys::last_error());
    }
    // SAFETY: no attributes and no name.
    let handle = unsafe { CreateEventW(0, 1, 1, core::ptr::null()) };
    if handle == 0 {
        let error = sys::last_error();
        // SAFETY: the handle just made.
        unsafe { CloseHandle(thread) };
        return Err(error);
    }
    let member = Member { handle, thread, id, task, index, level: sys::level(thread) };
    member.raise(0);
    Ok(member)
}

/// Joins `task` (None: no such name) for a program: a handle, or 0 with the
/// error. `index` is read, and written if that succeeds, which leaves the
/// last error as it was.
///
/// # Safety
/// `index` is the caller's DWORD.
unsafe fn join_for(task: Option<&'static Task>, index: *mut u32) -> usize {
    let before = sys::last_error();
    // SAFETY: the caller's contract.
    let joined = task.ok_or(ERROR_INVALID_TASK_NAME).and_then(|t| join(t, unsafe { index.read() }));
    match joined {
        Ok((handle, i)) => {
            // SAFETY: the caller's contract.
            unsafe {
                index.write(i);
                SetLastError(before);
            }
            handle
        }
        Err(e) => result(Err(e)) as usize,
    }
}

/// The higher of two tasks; the second may be left out.
fn higher(first: Option<&'static Task>, second: Option<Option<&'static Task>>) -> Option<&'static Task> {
    match (first?, second) {
        (a, None) => Some(a),
        (a, Some(b)) => b.map(|b| if b.priority(0) > a.priority(0) { b } else { a }),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmThreadCharacteristicsA(name: *const u8, index: *mut u32) -> usize {
    // SAFETY: the caller's string and DWORD.
    unsafe { join_for(tasks::find_a(name), index) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmThreadCharacteristicsW(name: *const u16, index: *mut u32) -> usize {
    // SAFETY: the caller's string and DWORD.
    unsafe { join_for(tasks::find_w(name), index) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmMaxThreadCharacteristicsA(first: *const u8, second: *const u8, index: *mut u32) -> usize {
    // SAFETY: the caller's strings and DWORD.
    unsafe { join_for(higher(tasks::find_a(first), (!second.is_null()).then(|| tasks::find_a(second))), index) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmMaxThreadCharacteristicsW(first: *const u16, second: *const u16, index: *mut u32) -> usize {
    // SAFETY: the caller's strings and DWORD.
    unsafe { join_for(higher(tasks::find_w(first), (!second.is_null()).then(|| tasks::find_w(second))), index) }
}

// ------------------------------------------------------- in the task ----

/// AVRT_PRIORITY: -2 (very low) to 2 (critical).
#[unsafe(no_mangle)]
pub extern "system" fn AvSetMmThreadPriority(handle: usize, priority: i32) -> i32 {
    result(SHARED.with(|m| {
        let member = m.list.iter().find(|x| x.handle == handle).ok_or(ERROR_INVALID_HANDLE)?;
        if !(-2..=2).contains(&priority) {
            return Err(ERROR_INVALID_PARAMETER);
        }
        member.raise(priority);
        Ok(())
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn AvRevertMmThreadCharacteristics(handle: usize) -> i32 {
    let member = SHARED.with(|m| {
        let at = m.list.iter().position(|x| x.handle == handle)?;
        Some(m.list.swap_remove(at))
    });
    if let Some(m) = member {
        // Out of the task, and the level from before if it was changed in
        // it (a background thread's is none ThreadBasePriority takes, and
        // stays as it is).
        sys::set_thread(m.thread, THREAD_MULTIMEDIA_PRIORITY, 0);
        sys::set_thread(m.thread, THREAD_BASE_PRIORITY, m.level);
        // SAFETY: our own handle.
        unsafe { CloseHandle(m.thread) };
    }
    // SAFETY: the kernel checks the handle.
    unsafe { CloseHandle(handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvQuerySystemResponsiveness(handle: usize, percent: *mut u32) -> i32 {
    result(if !SHARED.with(|m| m.list.iter().any(|x| x.handle == handle)) {
        Err(ERROR_INVALID_HANDLE)
    } else if percent.is_null() {
        Err(ERROR_NOACCESS)
    } else {
        // SAFETY: the caller's DWORD.
        unsafe { percent.write(SYSTEM_RESPONSIVENESS) };
        Ok(())
    })
}

// --------------------------------------------------- not there to use ----

macro_rules! failing {
    ($error:expr; $($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            result(Err($error))
        }
    )*};
}

// Thread ordering groups: Windows 11 has their names only, and says this.
failing! {
    ERROR_SERVICE_DISABLED;
    AvRtCreateThreadOrderingGroup
    AvRtCreateThreadOrderingGroupExA
    AvRtCreateThreadOrderingGroupExW
    AvRtDeleteThreadOrderingGroup
    AvRtJoinThreadOrderingGroup
    AvRtLeaveThreadOrderingGroup
    AvRtWaitOnThreadOrderingGroup
}

// Exported by Windows without documentation.
failing! {
    ERROR_CALL_NOT_IMPLEMENTED;
    AvCreateTaskIndex
    AvQueryTaskIndexValue
    AvSetMultimediaMode
    AvTaskIndexYield
    AvTaskIndexYieldCancel
    AvThreadOpenTaskIndex
}
