//! Thread alerts: the kernel half of ntdll's user-mode locks.
//!
//! `NtWaitForAlertByThreadId` puts the calling thread to sleep until another
//! thread of its process calls `NtAlertThreadByThreadId` for it (or the
//! timeout passes). An alert sent while the thread is not waiting is kept
//! and ends its next wait at once, so a wake-up between "decide to sleep"
//! and "sleep" is never lost. Critical sections, SRW locks, condition
//! variables and WaitOnAddress are built on this in ntdll, as on Windows.

use super::{SysResult, arg, deadline};
use crate::mm::uaccess::read;
use crate::ntstatus::*;
use crate::proc::{self, Process};
use crate::sched::{self, WaitResult};
use alloc::sync::Arc;
use core::sync::atomic::Ordering;

const ALERTED: NtStatus = 0x101;
const INVALID_CID: NtStatus = 0xC000_000Bu32 as NtStatus;

pub fn wait_for_alert(f: &InterruptFrame, _p: &Arc<Process>) -> SysResult {
    let timeout_ptr = arg(f, 1)?;
    let deadline = if timeout_ptr == 0 { None } else { Some(deadline(read::<i64>(timeout_ptr)?)) };
    let t = sched::current();
    let u = t.user.as_ref().ok_or(INVALID_PARAMETER)?;
    let r = u.alert_waiters.wait_timeout(|| u.alerted.swap(false, Ordering::AcqRel), deadline, proc::current_killed);
    match r {
        WaitResult::Satisfied => Ok(ALERTED),
        WaitResult::TimedOut => Ok(TIMEOUT),
        WaitResult::Interrupted => Ok(THREAD_IS_TERMINATING),
    }
}

pub fn alert_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let tid = arg(f, 0)?;
    let t = proc::thread_of(p, tid).ok_or(INVALID_CID)?;
    let u = t.user.as_ref().ok_or(INVALID_CID)?;
    u.alerted.store(true, Ordering::Release);
    u.alert_waiters.wake_all();
    Ok(SUCCESS)
}

/// NtQuerySystemTime: the current UTC time as a FILETIME.
pub fn query_system_time(f: &InterruptFrame, _p: &Arc<Process>) -> SysResult {
    crate::mm::uaccess::write(arg(f, 0)?, crate::time::now_filetime())?;
    Ok(SUCCESS)
}

// ------------------------------------------------ waitable objects ----

use super::file::read_unicode;
use super::threadinfo::{THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME, thread_with};
use super::{CURRENT_PROCESS, CURRENT_THREAD, object};
use crate::mm::pressure::{self, Condition};
use crate::mm::uaccess::write;
use crate::proc::apc;
use crate::proc::dispatcher::{self, MAX_WAIT_OBJECTS, Waitable};
use crate::proc::event::Event;
use crate::proc::handle::{self, Object};
use crate::proc::names::{self, Kind};
use crate::proc::sync::{Mutant, Semaphore, Timer};
use alloc::string::String;
use alloc::vec::Vec;
use opos_winabi::sys::TIMER_HIGH_RESOLUTION;

type InterruptFrame = crate::arch::idt::InterruptFrame;

const OBJ_INHERIT: u32 = 0x2;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const OBJ_OPENIF: u32 = 0x80;

/// What an OBJECT_ATTRIBUTES (or a NULL pointer to one) asks for.
pub(super) struct Attributes {
    pub(super) name: Option<String>,
    pub(super) inherit: bool,
    pub(super) case_insensitive: bool,
    pub(super) open_if: bool,
}

pub(super) fn attributes(oa: u64) -> Result<Attributes, NtStatus> {
    if oa == 0 {
        return Ok(Attributes { name: None, inherit: false, case_insensitive: false, open_if: false });
    }
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let (root, name_ptr, flags) = (read::<u64>(oa + 8)?, read::<u64>(oa + 16)?, read::<u32>(oa + 24)?);
    let name = if name_ptr == 0 { None } else { Some(read_unicode(name_ptr)?).filter(|n| !n.is_empty()) };
    // There are no object directories to be relative to.
    if root != 0 && name.is_some() {
        return Err(OBJECT_TYPE_MISMATCH);
    }
    Ok(Attributes { name, inherit: flags & OBJ_INHERIT != 0, case_insensitive: flags & OBJ_CASE_INSENSITIVE != 0, open_if: flags & OBJ_OPENIF != 0 })
}

/// Hands `o` out as a new handle written to `out`.
pub(super) fn give(p: &Arc<Process>, out: u64, o: Object, inherit: bool) -> Result<(), NtStatus> {
    give_access(p, out, o, inherit, handle::ALL_ACCESS)
}

/// [`give`] for a handle that grants only `access`.
pub(super) fn give_access(p: &Arc<Process>, out: u64, o: Object, inherit: bool, access: u32) -> Result<(), NtStatus> {
    let inserted = p.handles.lock().insert_access(o, if inherit { handle::INHERIT } else { 0 }, access);
    // (An object that did not fit is dropped here, outside the lock.)
    let h = inserted.map_err(|(e, _)| e)?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(())
}

/// The create half of NtCreateEvent/Mutant/Semaphore/Timer: arguments 0
/// (out handle) and 2 (object attributes); `make` builds a new object.
/// Returns STATUS_OBJECT_NAME_EXISTS when an existing named object of the
/// kind was opened (OBJ_OPENIF).
pub(super) fn create_named(f: &InterruptFrame, p: &Arc<Process>, kind: Kind, make: impl FnOnce() -> Object) -> SysResult {
    let (out, a) = (arg(f, 0)?, attributes(arg(f, 2)?)?);
    write::<u64>(out, 0)?;
    // Kernel heap for a user request: never from the kernel's reserve.
    if !crate::mm::pmm::user_headroom(1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let (o, existed) = match &a.name {
        None => (make(), false),
        Some(n) => names::create(names::parse(n)?, a.case_insensitive, a.open_if, kind, make)?,
    };
    give_access(p, out, o, a.inherit, access_for(kind, arg(f, 1)? as u32))?;
    Ok(if existed { OBJECT_NAME_EXISTS } else { SUCCESS })
}

/// NtOpenEvent/Mutant/Semaphore/Timer(out handle, access, attributes).
pub(super) fn open_named(f: &InterruptFrame, p: &Arc<Process>, kind: Kind) -> SysResult {
    let (out, a) = (arg(f, 0)?, attributes(arg(f, 2)?)?);
    write::<u64>(out, 0)?;
    let name = a.name.ok_or(OBJECT_PATH_SYNTAX_BAD)?;
    let o = names::open(names::parse(&name)?, a.case_insensitive, kind)?;
    give_access(p, out, o, a.inherit, access_for(kind, arg(f, 1)? as u32))?;
    Ok(SUCCESS)
}

/// EVENT_, SEMAPHORE_ and TIMER_MODIFY_STATE.
const MODIFY_STATE: u32 = 2;

/// What a handle asked for `access` grants. A section's handle has its access
/// in it.
fn access_for(kind: Kind, access: u32) -> u32 {
    match kind {
        Kind::Event | Kind::Mutant | Kind::Semaphore | Kind::Timer => state_access(access),
        Kind::Job => super::job::job_access(access),
        Kind::Section => handle::ALL_ACCESS,
    }
}

/// The rights that a handle of an event, mutant, semaphore or timer asked for
/// `access` grants, the generic ones mapped as Windows maps them. (To release
/// a mutant takes no right, only to own it.)
fn state_access(access: u32) -> u32 {
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_EXECUTE: u32 = 0x2000_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    const EVERY_RIGHT: u32 = 0x001F_0003;
    let generic = |bits: u32, rights: u32| if access & bits != 0 { rights } else { 0 };
    access & EVERY_RIGHT
        | generic(GENERIC_READ, 0x0002_0001)
        | generic(GENERIC_WRITE, 0x0002_0002)
        | generic(GENERIC_EXECUTE, 0x0012_0000)
        | generic(GENERIC_ALL | MAXIMUM_ALLOWED, EVERY_RIGHT)
}

fn write_previous(ptr: u64, v: i32) -> Result<(), NtStatus> {
    if ptr != 0 { write(ptr, v) } else { Ok(()) }
}

/// NtCreateEvent(out, access, attributes, type (0 notification, 1
/// synchronization), initial state).
#[inline(never)]
pub fn create_event(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (kind, initial) = (arg(f, 3)?, arg(f, 4)? & 0xFF != 0);
    if kind > 1 {
        return Err(INVALID_PARAMETER);
    }
    create_named(f, p, Kind::Event, || Object::Event(Arc::new(Event::new(kind == 0, initial))))
}

pub fn open_event(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let a = attributes(arg(f, 2)?)?;
    if let Some(condition) = a.name.as_deref().and_then(Condition::named) {
        write::<u64>(arg(f, 0)?, 0)?;
        let event = pressure::event(condition).ok_or(INSUFFICIENT_RESOURCES)?;
        // Programs may wait for it and ask for its state, not change it.
        give_access(p, arg(f, 0)?, Object::Event(event), a.inherit, state_access(arg(f, 1)? as u32) & !MODIFY_STATE)?;
        return Ok(SUCCESS);
    }
    open_named(f, p, Kind::Event)
}

/// The event a handle lets its holder set and reset.
pub(super) fn event(p: &Arc<Process>, h: u64) -> Result<Arc<Event>, NtStatus> {
    match super::object_access(p, h)? {
        (Object::Event(e), access) if access & MODIFY_STATE != 0 => Ok(e),
        (Object::Event(_), _) => Err(ACCESS_DENIED),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// NtSetEvent / NtResetEvent(event, out previous state* or 0).
#[inline(never)]
pub fn set_event(f: &InterruptFrame, p: &Arc<Process>, set: bool) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let e = event(p, h)?;
    let previous = if set { e.set() } else { e.reset() };
    write_previous(previous_ptr, i32::from(previous))?;
    Ok(SUCCESS)
}

/// NtPulseEvent(event, out previous state* or 0).
pub fn pulse_event(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let previous = event(p, h)?.pulse();
    write_previous(previous_ptr, i32::from(previous))?;
    Ok(SUCCESS)
}

/// NtCreateMutant(out, access, attributes, initial owner).
pub fn create_mutant(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let owned = arg(f, 3)? & 0xFF != 0;
    let me = sched::current();
    create_named(f, p, Kind::Mutant, || Object::Mutant(Mutant::create(owned.then_some(&me))))
}

pub fn open_mutant(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open_named(f, p, Kind::Mutant)
}

/// NtReleaseMutant(mutant, out previous count* or 0).
pub fn release_mutant(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let Object::Mutant(m) = object(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let previous = m.release(&sched::current())?;
    write_previous(previous_ptr, previous)?;
    Ok(SUCCESS)
}

/// NtCreateSemaphore(out, access, attributes, initial, maximum).
pub fn create_semaphore(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (initial, maximum) = (arg(f, 3)? as i32, arg(f, 4)? as i32);
    if maximum <= 0 || initial < 0 || initial > maximum {
        return Err(INVALID_PARAMETER);
    }
    create_named(f, p, Kind::Semaphore, || Object::Semaphore(Arc::new(Semaphore::new(initial, maximum))))
}

pub fn open_semaphore(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open_named(f, p, Kind::Semaphore)
}

/// NtReleaseSemaphore(semaphore, count, out previous count* or 0).
pub fn release_semaphore(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, count, previous_ptr) = (arg(f, 0)?, arg(f, 1)? as i32, arg(f, 2)?);
    if count <= 0 {
        return Err(INVALID_PARAMETER);
    }
    let (Object::Semaphore(s), access) = super::object_access(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & MODIFY_STATE == 0 {
        return Err(ACCESS_DENIED);
    }
    let previous = s.release(count)?;
    write_previous(previous_ptr, previous)?;
    Ok(SUCCESS)
}

/// NtCreateTimer(out, access, attributes, type (0 notification, 1
/// synchronization; with TIMER_HIGH_RESOLUTION, a flag of OpOS's own, a
/// high-resolution timer)).
pub fn create_timer(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let kind = arg(f, 3)? as u32;
    let (kind, high_resolution) = (kind & !TIMER_HIGH_RESOLUTION, kind & TIMER_HIGH_RESOLUTION != 0);
    if kind > 1 {
        return Err(INVALID_PARAMETER);
    }
    create_named(f, p, Kind::Timer, || Object::Timer(Arc::new(Timer::new(kind == 0, high_resolution))))
}

pub fn open_timer(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open_named(f, p, Kind::Timer)
}

/// The timer a handle lets its holder set and cancel.
fn timer(p: &Arc<Process>, h: u64) -> Result<Arc<Timer>, NtStatus> {
    match super::object_access(p, h)? {
        (Object::Timer(t), access) if access & MODIFY_STATE != 0 => Ok(t),
        (Object::Timer(_), _) => Err(ACCESS_DENIED),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// NtSetTimer(timer, due time*, APC routine or 0, APC context, resume,
/// period (ms), out previous state* or 0). The routine is queued as an
/// APC to the calling thread each time the timer fires. A high-resolution
/// timer takes no routine or context and no resume, and a refused call changes
/// nothing, as on Windows. (kernel32 passes a tolerable delay as resume
/// too: such timers refuse it the same way.)
pub fn set_timer(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, due_ptr, apc, context) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let (resume, period, previous_ptr) = (arg(f, 4)? & 0xFF != 0, arg(f, 5)? as i32, arg(f, 6)?);
    if apc != 0 && p.apc_dispatcher == 0 {
        return Err(NOT_SUPPORTED);
    }
    if period < 0 {
        return Err(INVALID_PARAMETER);
    }
    let t = timer(p, h)?;
    if t.high_resolution && (apc != 0 || context != 0 || resume) {
        return Err(INVALID_PARAMETER);
    }
    let due = deadline(read::<i64>(due_ptr)?);
    let period = crate::time::us_to_ticks(period as u64 * 1000);
    let me = sched::current();
    let previous = t.set(due, period, (apc != 0).then_some((&me, apc, context)))?;
    write_previous(previous_ptr, i32::from(previous))?;
    Ok(SUCCESS)
}

/// NtCancelTimer(timer, out current state* or 0).
pub fn cancel_timer(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, state_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let state = timer(p, h)?.cancel();
    write_previous(state_ptr, i32::from(state))?;
    Ok(SUCCESS)
}

/// What a wait on handle `h` waits for.
pub(super) fn waitable(p: &Arc<Process>, h: u64) -> Result<Waitable, NtStatus> {
    let (o, access) = super::object_access(p, h)?;
    Ok(match o {
        // The handle must grant SYNCHRONIZE (one opened by id, or made with
        // little access, may not).
        Object::Process(_) | Object::Event(_) | Object::Mutant(_) | Object::Semaphore(_) | Object::Timer(_) | Object::Job(_) if access & super::SYNCHRONIZE == 0 => return Err(ACCESS_DENIED),
        Object::Event(e) => Waitable::Event(e),
        Object::Mutant(m) => Waitable::Mutant(m),
        Object::Semaphore(s) => Waitable::Semaphore(s),
        Object::Timer(t) => Waitable::Timer(t),
        Object::Process(q) => Waitable::Process(q),
        Object::Thread(t) => Waitable::Thread(t),
        Object::Job(j) => j.0.waitable(),
        Object::Console(c) if c.is_input() => Waitable::ConsoleInput(c.console.clone()),
        Object::Console(c) if c.is_host() => Waitable::Event(c.console.host_event.clone()),
        // File objects: signaled when an I/O on them completes.
        Object::Console(c) => Waitable::Event(c.io.event.clone()),
        Object::File(file) => Waitable::Event(file.fio.event.clone()),
        Object::Pipe(end) => Waitable::Event(end.io.event.clone()),
        Object::Null(io) => Waitable::Event(io.event.clone()),
        Object::Socket(s) => Waitable::Event(s.io.event.clone()),
        Object::Port(port) => Waitable::Port(port.0.clone()),
        _ => return Err(OBJECT_TYPE_MISMATCH),
    })
}

fn timeout(ptr: u64) -> Result<Option<u64>, NtStatus> {
    if ptr == 0 { Ok(None) } else { Ok(Some(deadline(read::<i64>(ptr)?))) }
}

/// NtWaitForSingleObject(handle, alertable, timeout* or 0).
#[inline(never)]
pub fn wait_single(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, alertable, timeout_ptr) = (arg(f, 0)?, arg(f, 1)? & 0xFF != 0, arg(f, 2)?);
    let w = waitable(p, h)?;
    let deadline = timeout(timeout_ptr)?;
    let r = dispatcher::wait(core::slice::from_ref(&w), false, deadline, alertable, proc::current_killed);
    apc::deliver_if_alerted(f, r)
}

/// NtWaitForMultipleObjects(count, handles*, type (0 all, 1 any),
/// alertable, timeout* or 0).
pub fn wait_multiple(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (count, handles, kind, timeout_ptr) = (arg(f, 0)? as u32 as usize, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 4)?);
    let alertable = arg(f, 3)? & 0xFF != 0;
    if count == 0 || count > MAX_WAIT_OBJECTS {
        return Err(INVALID_PARAMETER_1);
    }
    if kind > 1 {
        return Err(INVALID_PARAMETER_3);
    }
    let all = kind == 0;
    let mut objects = Vec::new();
    objects.try_reserve_exact(count).map_err(|_| INSUFFICIENT_RESOURCES)?;
    for i in 0..count {
        let h = read::<u64>(handles + 8 * i as u64)?;
        objects.push(waitable(p, h)?);
    }
    if all {
        for i in 1..count {
            if objects[..i].iter().any(|o| o.same(&objects[i])) {
                return Err(INVALID_PARAMETER_MIX);
            }
        }
    }
    let deadline = timeout(timeout_ptr)?;
    let r = dispatcher::wait(&objects, all, deadline, alertable, proc::current_killed);
    apc::deliver_if_alerted(f, r)
}

/// NtSignalAndWaitForSingleObject(signal, wait, alertable, timeout*): sets
/// an event, releases a semaphore once or releases a mutant, then waits,
/// in one step.
pub fn signal_and_wait(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (sh, wh, alertable, timeout_ptr) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? & 0xFF != 0, arg(f, 3)?);
    let (signal, access) = super::object_access(p, sh)?;
    if matches!(signal, Object::Event(_) | Object::Semaphore(_)) && access & MODIFY_STATE == 0 {
        return Err(ACCESS_DENIED);
    }
    let w = waitable(p, wh)?;
    let deadline = timeout(timeout_ptr)?;
    let me = sched::current();
    let mut g = dispatcher::lock();
    match &signal {
        Object::Event(e) => {
            e.set_locked(&mut g);
        }
        Object::Semaphore(s) => {
            s.release_locked(&mut g, 1)?;
        }
        Object::Mutant(m) => {
            m.release_locked(&mut g, &me)?;
        }
        _ => return Err(OBJECT_TYPE_MISMATCH),
    }
    drop(me);
    let r = dispatcher::wait_locked(g, core::slice::from_ref(&w), false, deadline, alertable, proc::current_killed);
    apc::deliver_if_alerted(f, r)
}

// --------------------------------------------------------- threads ----

const THREAD_CREATE_SUSPENDED: u64 = 1;
const PROCESS_CREATE_THREAD: u32 = 0x2;

/// NtCreateThreadEx(out, access, attributes, process, start, argument,
/// flags, zero bits, stack commit, stack reserve, attribute list): a thread
/// of `process` that starts at `start(argument)` (through ntdll's
/// LdrInitializeThunk in a Windows process, where the first thread to come
/// sets the process up). A handle to another process must allow it.
pub fn create_thread_ex(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, oa, process, start, argument, flags) = (arg(f, 0)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?, arg(f, 6)?);
    let (commit, reserve) = (arg(f, 8)?, arg(f, 9)?);
    let q = super::process_with(p, process, PROCESS_CREATE_THREAD)?;
    if !Arc::ptr_eq(&q, p) && super::process::is_trusted(&q) {
        return Err(ACCESS_DENIED);
    }
    // One that is still being made gets its first thread from its maker.
    if q.peak_threads() == 0 {
        return Err(ACCESS_DENIED);
    }
    let a = attributes(oa)?;
    if !crate::mm::uaccess::range_ok(start, 1) {
        return Err(INVALID_PARAMETER);
    }
    const MIB: u64 = 1 << 20;
    let reserve = if reserve != 0 { reserve } else { q.image.stack_reserve.max(commit.div_ceil(MIB).saturating_mul(MIB)) };
    if reserve > (1 << 30) {
        return Err(INVALID_PARAMETER);
    }
    write::<u64>(out, 0)?;
    let (entry, a1, a2) = if q.thread_entry != 0 { (q.thread_entry, start, argument) } else { (start, argument, 0) };
    let t = proc::create_thread_with(&q, entry, a1, a2, reserve, flags & THREAD_CREATE_SUSPENDED == 0)?;
    if let Err(e) = give(p, out, Object::Thread(t.clone()), a.inherit) {
        // The caller never gets the handle: the thread must not run on.
        proc::kill_thread(&t, e);
        return Err(e);
    }
    Ok(SUCCESS)
}

pub(super) fn thread(p: &Arc<Process>, h: u64) -> Result<Arc<sched::Thread>, NtStatus> {
    match object(p, h)? {
        Object::Thread(t) if t.is_user() => Ok(t),
        Object::Thread(_) => Err(INVALID_HANDLE),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// True if `t` is a thread of `p`.
fn of_process(t: &sched::Thread, p: &Arc<Process>) -> bool {
    t.user.as_ref().is_some_and(|u| Arc::ptr_eq(&u.process, p))
}

/// NtResumeThread(thread, out previous suspend count* or 0). Another
/// process's thread can only be started (the first thread of a child
/// created suspended): one that runs already is left alone, and reported
/// as not suspended if it is not.
pub fn resume_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let t = thread_with(p, h, THREAD_SUSPEND_RESUME)?;
    let previous = if of_process(&t, p) || proc::never_started(&t) {
        proc::resume_thread(&t)
    } else if proc::suspend_count(&t) == 0 {
        0
    } else {
        return Err(NOT_SUPPORTED);
    };
    write_previous(previous_ptr, previous as i32)?;
    Ok(SUCCESS)
}

/// NtSuspendThread(thread, out previous suspend count* or 0): a thread of
/// the caller's own process.
pub fn suspend_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let t = thread_with(p, h, THREAD_SUSPEND_RESUME)?;
    if !of_process(&t, p) {
        return Err(NOT_SUPPORTED);
    }
    if previous_ptr != 0 {
        write::<u32>(previous_ptr, 0)?;
    }
    let previous = proc::suspend_thread(&t)?;
    write_previous(previous_ptr, previous as i32)?;
    Ok(SUCCESS)
}

/// NtQueueApcThread(thread, routine, argument 1, argument 2, argument 3):
/// a thread of the caller's own process.
pub fn queue_apc_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, routine, a1, a2, a3) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let t = thread_with(p, h, THREAD_SET_CONTEXT)?;
    if !of_process(&t, p) {
        return Err(NOT_SUPPORTED);
    }
    apc::queue(&t, apc::Apc { routine, arguments: [a1, a2, a3], timer: 0 })?;
    Ok(SUCCESS)
}

/// NtTestAlert(): the caller's queued APCs run on its way back.
pub fn test_alert(f: &mut InterruptFrame, _p: &Arc<Process>) -> SysResult {
    apc::deliver(f, SUCCESS);
    Ok(SUCCESS)
}

// --------------------------------------------------------- handles ----

const DUPLICATE_CLOSE_SOURCE: u32 = 1;
const DUPLICATE_SAME_ACCESS: u32 = 2;
const DUPLICATE_SAME_ATTRIBUTES: u32 = 4;

/// The right a process handle needs to be the source or the target of
/// NtDuplicateObject.
const PROCESS_DUP_HANDLE: u32 = 0x40;

/// NtDuplicateObject(source process, source handle, target process, out
/// target handle* or 0, access, attributes, options). Both process
/// handles need PROCESS_DUP_HANDLE, and neither may be one of the kernel's
/// helpers unless it is the caller. A copy of a process, thread or timer
/// handle has the access asked for (generic rights mapped; the source's
/// with DUPLICATE_SAME_ACCESS), as on Windows (`duphandle.c`); OpOS checks
/// no other kind's access, so other copies keep the source's.
pub fn duplicate_object(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (sp, sh, tp, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let options = arg(f, 6)? as u32;
    // The copy's place is cleared first, whatever fails next.
    if out != 0 {
        write::<u64>(out, 0)?;
    }
    let source = super::process::reachable(p, sp, PROCESS_DUP_HANDLE)?;
    let own = Arc::ptr_eq(&source, p);
    // The pseudo handles stand for the caller's process and thread.
    let (o, flags, access) = match sh {
        CURRENT_PROCESS | CURRENT_THREAD if own => (object(p, sh)?, 0, handle::ALL_ACCESS),
        _ => {
            let table = source.handles.lock();
            let (o, access) = table.get_with_access(sh).ok_or(INVALID_HANDLE)?;
            (o, table.flags(sh).unwrap_or(0), access)
        }
    };
    // DUPLICATE_CLOSE_SOURCE closes the source handle whatever happens
    // next, and before the copy is made (in the same process the copy
    // then gets its value), as on Windows. A handle protected from closing
    // stays open. Locks of a file go only once the copy is there: one in the
    // same process keeps them (lockshare.c).
    let close = options & DUPLICATE_CLOSE_SOURCE != 0 && sh != CURRENT_PROCESS && sh != CURRENT_THREAD && flags & handle::PROTECT_FROM_CLOSE == 0;
    let closed = if close { source.handles.lock().remove(sh) } else { None };
    let done = if tp == 0 && out == 0 { Ok(SUCCESS) } else { copy_to(f, p, o, flags, access) };
    if let Some(o) = closed {
        crate::proc::handle_closed(&source, o);
    }
    done
}

/// The second half of [`duplicate_object`]: a handle to `o` in the target
/// process. The source has these flags and grants this access.
fn copy_to(f: &InterruptFrame, p: &Arc<Process>, o: Object, flags: u8, access: u32) -> SysResult {
    let (tp, out, attrs, options) = (arg(f, 2)?, arg(f, 3)?, arg(f, 5)? as u32, arg(f, 6)? as u32);
    let target = super::process::reachable(p, tp, PROCESS_DUP_HANDLE)?;
    // A section handle carries its access (Windows checks it when mapping),
    // so a copy with other access is a handle of its own.
    let o = match o {
        Object::Section(h) if options & DUPLICATE_SAME_ACCESS == 0 => super::section::with_access(&h, arg(f, 4)? as u32),
        o => o,
    };
    let access = match &o {
        Object::Process(_) if options & DUPLICATE_SAME_ACCESS == 0 => super::process::process_access(arg(f, 4)? as u32),
        Object::Thread(_) if options & DUPLICATE_SAME_ACCESS == 0 => super::threadinfo::thread_access(arg(f, 4)? as u32),
        Object::Event(e) if options & DUPLICATE_SAME_ACCESS == 0 && pressure::follows(e) => state_access(arg(f, 4)? as u32) & !MODIFY_STATE,
        Object::Event(_) | Object::Mutant(_) | Object::Semaphore(_) | Object::Timer(_) if options & DUPLICATE_SAME_ACCESS == 0 => state_access(arg(f, 4)? as u32),
        Object::Job(_) if options & DUPLICATE_SAME_ACCESS == 0 => super::job::job_access(arg(f, 4)? as u32),
        _ => access,
    };
    let new_flags = if options & DUPLICATE_SAME_ATTRIBUTES != 0 {
        flags & handle::INHERIT
    } else if attrs & OBJ_INHERIT != 0 {
        handle::INHERIT
    } else {
        0
    };
    let r = target.handles.lock().insert_access(o, new_flags, access);
    let h = match r {
        Ok(h) => h,
        Err((e, o)) => {
            drop(o);
            return Err(e);
        }
    };
    if out != 0 {
        if let Err(e) = write(out, h) {
            let o = target.handles.lock().remove(h);
            if let Some(o) = o {
                crate::proc::handle_closed(&target, o);
            }
            return Err(e);
        }
    }
    Ok(SUCCESS)
}

/// NtQueryObject(handle, class, out, length, out length):
/// ObjectHandleFlagInformation (class 4) only.
pub fn query_object(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    if class != 4 {
        return Err(INVALID_INFO_CLASS);
    }
    let flags = match h {
        CURRENT_PROCESS | CURRENT_THREAD => 0,
        _ => p.handles.lock().flags(h).ok_or(INVALID_HANDLE)?,
    };
    if len < 2 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let b = [u8::from(flags & handle::INHERIT != 0), u8::from(flags & handle::PROTECT_FROM_CLOSE != 0)];
    crate::mm::uaccess::copy_to_user(buf, &b)?;
    if out_len != 0 {
        write::<u32>(out_len, 2)?;
    }
    Ok(SUCCESS)
}

/// NtSetInformationObject(handle, class, in, length):
/// ObjectHandleFlagInformation (class 4) only.
pub fn set_information_object(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32);
    if class != 4 {
        return Err(INVALID_INFO_CLASS);
    }
    if len < 2 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let (inherit, protect) = (read::<u8>(buf)?, read::<u8>(buf + 1)?);
    let flags = if inherit != 0 { handle::INHERIT } else { 0 } | if protect != 0 { handle::PROTECT_FROM_CLOSE } else { 0 };
    if !p.handles.lock().set_flags(h, flags) {
        return Err(INVALID_HANDLE);
    }
    Ok(SUCCESS)
}
