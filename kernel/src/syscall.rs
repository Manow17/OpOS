//! System calls: OpOS service numbers with NT semantics and NTSTATUS
//! results. Arguments follow the NT convention: r10, rdx, r8, r9, then the
//! caller's stack at [rsp+0x28], [rsp+0x30], ... Every user pointer goes
//! through `uaccess`, so a bad pointer yields STATUS_ACCESS_VIOLATION.
//!
//! The numbers must match user/src/lib.rs.

mod file;

use crate::arch::idt::InterruptFrame;
use crate::mm::aspace::Kind;
use crate::mm::uaccess::{self, read, write};
use crate::ntstatus::*;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{self, State, WaitQueue, WaitResult};
use crate::{percpu, time};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

pub const NT_TERMINATE_PROCESS: u32 = 0;
pub const NT_TERMINATE_THREAD: u32 = 1;
pub const NT_CLOSE: u32 = 2;
pub const NT_YIELD_EXECUTION: u32 = 3;
pub const NT_DELAY_EXECUTION: u32 = 4;
pub const NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 5;
pub const NT_FREE_VIRTUAL_MEMORY: u32 = 6;
pub const NT_PROTECT_VIRTUAL_MEMORY: u32 = 7;
pub const NT_CREATE_EVENT: u32 = 8;
pub const NT_SET_EVENT: u32 = 9;
pub const NT_RESET_EVENT: u32 = 10;
pub const NT_WAIT_FOR_SINGLE_OBJECT: u32 = 11;
pub const OP_CREATE_THREAD: u32 = 12;
pub const NT_QUERY_PERFORMANCE_COUNTER: u32 = 13;
pub const OP_DEBUG_PRINT: u32 = 14;
pub const NT_GET_CURRENT_PROCESSOR_NUMBER: u32 = 15;
pub const OP_CREATE_PROCESS: u32 = 16;
pub const OP_QUERY_EXIT_STATUS: u32 = 17;
pub const NT_CREATE_FILE: u32 = 18;
pub const NT_READ_FILE: u32 = 19;
pub const NT_WRITE_FILE: u32 = 20;
pub const NT_QUERY_INFORMATION_FILE: u32 = 21;
pub const NT_SET_INFORMATION_FILE: u32 = 22;
pub const NT_QUERY_DIRECTORY_FILE: u32 = 23;
pub const NT_FLUSH_BUFFERS_FILE: u32 = 24;

/// The NTSTATUS for a storage error (used where files are read for the
/// kernel's own purposes, e.g. loading a program).
pub fn file_status(e: opos_storage::Error) -> NtStatus {
    file::status_of(e)
}

const CURRENT_PROCESS: u64 = u64::MAX; // -1
const CURRENT_THREAD: u64 = u64::MAX - 1; // -2

static CALLS: AtomicU64 = AtomicU64::new(0);

pub fn count() -> u64 {
    CALLS.load(Ordering::Relaxed)
}

type SysResult = Result<NtStatus, NtStatus>;

#[unsafe(no_mangle)]
extern "C" fn opos_syscall_dispatch(frame: *mut InterruptFrame) {
    // SAFETY: the entry code passes the frame it built on this stack.
    let frame = unsafe { &mut *frame };
    CALLS.fetch_add(1, Ordering::Relaxed);
    let status = dispatch(frame);
    frame.rax = u64::from(status as u32);
    // On the way back: let a waiting higher-priority thread run, and leave
    // for good if this thread was asked to exit (that includes the calls
    // that terminate the caller, which only set the flag, so that nothing of
    // theirs is left on the stack). Interrupts stay off from the kill check
    // to `sysretq`: a kill that comes later finds the thread in user mode
    // and interrupts it there.
    crate::arch::cpu::disable_interrupts();
    if percpu::this().sched.need_resched() {
        sched::schedule();
    }
    proc::on_return_to_user();
}

/// Argument `i` (0-based) of the current system call.
fn arg(f: &InterruptFrame, i: usize) -> Result<u64, NtStatus> {
    match i {
        0 => Ok(f.r10),
        1 => Ok(f.rdx),
        2 => Ok(f.r8),
        3 => Ok(f.r9),
        _ => read::<u64>(f.rsp + 0x28 + 8 * (i as u64 - 4)),
    }
}

fn dispatch(f: &mut InterruptFrame) -> NtStatus {
    let Some(p) = proc::current_process() else { return INVALID_SYSTEM_SERVICE };
    let result = match f.rax as u32 {
        NT_TERMINATE_PROCESS => terminate_process(f, &p),
        NT_TERMINATE_THREAD => terminate_thread(f, &p),
        NT_CLOSE => close(f, &p),
        NT_YIELD_EXECUTION => {
            sched::yield_now();
            Ok(SUCCESS)
        }
        NT_DELAY_EXECUTION => delay(f),
        NT_ALLOCATE_VIRTUAL_MEMORY => allocate(f, &p),
        NT_FREE_VIRTUAL_MEMORY => free(f, &p),
        NT_PROTECT_VIRTUAL_MEMORY => protect(f, &p),
        NT_CREATE_EVENT => create_event(f, &p),
        NT_SET_EVENT => set_event(f, &p, true),
        NT_RESET_EVENT => set_event(f, &p, false),
        NT_WAIT_FOR_SINGLE_OBJECT => wait(f, &p),
        OP_CREATE_THREAD => create_thread(f, &p),
        NT_QUERY_PERFORMANCE_COUNTER => perf_counter(f),
        OP_DEBUG_PRINT => debug_print(f, &p),
        NT_GET_CURRENT_PROCESSOR_NUMBER => Ok(sched::cpu_index() as NtStatus),
        OP_CREATE_PROCESS => create_process(f, &p),
        OP_QUERY_EXIT_STATUS => query_exit_status(f, &p),
        NT_CREATE_FILE => file::create(f, &p),
        NT_READ_FILE => file::read_file(f, &p),
        NT_WRITE_FILE => file::write_file(f, &p),
        NT_QUERY_INFORMATION_FILE => file::query_info(f, &p),
        NT_SET_INFORMATION_FILE => file::set_info(f, &p),
        NT_QUERY_DIRECTORY_FILE => file::query_directory(f, &p),
        NT_FLUSH_BUFFERS_FILE => file::flush(f, &p),
        _ => Err(INVALID_SYSTEM_SERVICE),
    };
    result.unwrap_or_else(|e| e)
}

fn object(p: &Arc<Process>, h: u64) -> Result<Object, NtStatus> {
    match h {
        CURRENT_PROCESS => Ok(Object::Process(p.clone())),
        CURRENT_THREAD => Ok(Object::Thread(sched::current())),
        _ => p.handles.lock().get(h).ok_or(INVALID_HANDLE),
    }
}

/// Only the caller's own process is supported as a target for now.
fn own_process(p: &Arc<Process>, h: u64) -> Result<(), NtStatus> {
    match object(p, h)? {
        Object::Process(q) if Arc::ptr_eq(&q, p) => Ok(()),
        Object::Process(_) => Err(NOT_SUPPORTED),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// NT timeout (100 ns units; negative = relative, positive = absolute
/// time since boot) to a TSC deadline.
fn deadline(t: i64) -> u64 {
    let hz = u128::from(time::tsc_hz());
    let ticks = |units: u64| (u128::from(units) * hz / 10_000_000).min(u128::from(u64::MAX)) as u64;
    if t < 0 { crate::arch::cpu::rdtsc().saturating_add(ticks(t.unsigned_abs())) } else { ticks(t as u64) }
}

fn terminate_process(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, status) = (arg(f, 0)?, arg(f, 1)? as NtStatus);
    let target = match h {
        0 => return Err(NOT_SUPPORTED),
        _ => match object(p, h)? {
            Object::Process(q) => q,
            _ => return Err(OBJECT_TYPE_MISMATCH),
        },
    };
    // For the caller's own process this also kills the caller, which then
    // exits on its way back to user mode.
    proc::terminate(&target, status);
    Ok(SUCCESS)
}

fn terminate_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, status) = (arg(f, 0)?, arg(f, 1)? as NtStatus);
    match object(p, h)? {
        Object::Thread(t) => {
            if !t.is_user() {
                return Err(INVALID_HANDLE);
            }
            // The caller itself exits on its way back to user mode.
            proc::kill_thread(&t, status);
            Ok(SUCCESS)
        }
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

fn close(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let h = arg(f, 0)?;
    if h == CURRENT_PROCESS || h == CURRENT_THREAD {
        return Ok(SUCCESS);
    }
    let object = p.handles.lock().remove(h).ok_or(INVALID_HANDLE)?;
    drop(object); // outside the handle-table lock
    Ok(SUCCESS)
}

fn delay(f: &InterruptFrame) -> SysResult {
    let interval = read::<i64>(arg(f, 1)?)?;
    static NEVER: WaitQueue = WaitQueue::new();
    let _ = NEVER.wait_timeout(|| false, Some(deadline(interval)), proc::current_killed);
    Ok(SUCCESS)
}

fn allocate(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    own_process(p, arg(f, 0)?)?;
    let (base_ptr, zero_bits, size_ptr) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let (alloc_type, protect) = (arg(f, 4)? as u32, arg(f, 5)? as u32);
    if zero_bits > 53 {
        return Err(INVALID_PARAMETER);
    }
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    let (b, s) = p.aspace.allocate(base, size, alloc_type, protect, Kind::Private)?;
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    Ok(SUCCESS)
}

fn free(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    own_process(p, arg(f, 0)?)?;
    let (base_ptr, size_ptr, free_type) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32);
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    let (b, s) = p.aspace.free(base, size, free_type)?;
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    Ok(SUCCESS)
}

fn protect(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    own_process(p, arg(f, 0)?)?;
    let (base_ptr, size_ptr, new, old_ptr) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    read::<u32>(old_ptr)?; // must be valid before we change anything
    let (b, s, old) = p.aspace.protect(base, size, new)?;
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    write(old_ptr, old)?;
    Ok(SUCCESS)
}

fn create_event(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, event_type, initial) = (arg(f, 0)?, arg(f, 3)?, arg(f, 4)? & 0xFF != 0);
    if event_type > 1 {
        return Err(INVALID_PARAMETER);
    }
    write::<u64>(out, 0)?;
    // Kernel heap for a user request: never from the kernel's reserve.
    if !crate::mm::pmm::user_headroom(1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let e = Arc::new(Event::new(event_type == 0, initial));
    let r = p.handles.lock().insert(Object::Event(e));
    let h = r.map_err(|(s, o)| {
        drop(o);
        s
    })?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(SUCCESS)
}

fn set_event(f: &InterruptFrame, p: &Arc<Process>, set: bool) -> SysResult {
    let (h, previous_ptr) = (arg(f, 0)?, arg(f, 1)?);
    let Object::Event(e) = object(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let previous = if set { e.set() } else { e.reset() };
    if previous_ptr != 0 {
        write(previous_ptr, i32::from(previous))?;
    }
    Ok(SUCCESS)
}

fn wait(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, timeout_ptr) = (arg(f, 0)?, arg(f, 2)?);
    let target = object(p, h)?;
    let deadline = if timeout_ptr == 0 { None } else { Some(deadline(read::<i64>(timeout_ptr)?)) };
    let killed = proc::current_killed;
    let r = match &target {
        Object::Event(e) => e.waiters.wait_timeout(|| e.try_acquire(), deadline, killed),
        Object::Thread(t) => t.exit_queue().wait_timeout(|| t.state() == State::Dead, deadline, killed),
        Object::Process(q) => q.exit_waiters.wait_timeout(|| q.has_exited(), deadline, killed),
        Object::File(_) => return Err(OBJECT_TYPE_MISMATCH),
    };
    match r {
        WaitResult::Satisfied => Ok(SUCCESS),
        WaitResult::TimedOut => Ok(TIMEOUT),
        WaitResult::Interrupted => Ok(THREAD_IS_TERMINATING),
    }
}

fn create_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, start, arg1, arg2, stack) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    if !uaccess::range_ok(start, 1) || stack > (64 << 20) {
        return Err(INVALID_PARAMETER);
    }
    write::<u64>(out, 0)?;
    let t = proc::create_thread(p, start, arg1, arg2, stack)?;
    let r = p.handles.lock().insert(Object::Thread(t.clone()));
    let h = match r {
        Ok(h) => h,
        Err((e, o)) => {
            drop(o);
            proc::kill_thread(&t, e);
            return Err(e);
        }
    };
    if let Err(e) = write(out, h) {
        // The caller never gets the handle: the thread must not run on.
        let o = p.handles.lock().remove(h);
        drop(o);
        proc::kill_thread(&t, e);
        return Err(e);
    }
    Ok(SUCCESS)
}

fn perf_counter(f: &InterruptFrame) -> SysResult {
    let (counter, frequency) = (arg(f, 0)?, arg(f, 1)?);
    write(counter, crate::arch::cpu::rdtsc() as i64)?;
    if frequency != 0 {
        write(frequency, time::tsc_hz() as i64)?;
    }
    Ok(SUCCESS)
}

/// Bytes of text one OpDebugPrint call prints at most.
const DEBUG_PRINT_MAX: usize = 1024;
/// Characters per printed line at most (about 20 ms on a 115200-baud UART).
const DEBUG_LINE_MAX: usize = 240;
/// Lines one OpDebugPrint call prints at most.
const DEBUG_LINES_MAX: usize = 32;

fn debug_print(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (ptr, len) = (arg(f, 0)?, arg(f, 1)?);
    if !uaccess::range_ok(ptr, len) {
        return Err(ACCESS_VIOLATION);
    }
    let mut buf = [0u8; DEBUG_PRINT_MAX];
    let n = (len as usize).min(buf.len());
    uaccess::copy_from_user(&mut buf[..n], ptr)?;
    let text = core::str::from_utf8(&buf[..n]).unwrap_or("<invalid UTF-8>");
    // Printing holds the print lock with interrupts off while a polled UART
    // sends the text, so each line is printed (and capped) on its own, and
    // one call prints a bounded number of lines.
    for line in text.trim_end_matches('\n').split('\n').take(DEBUG_LINES_MAX) {
        let mut cut = line.len().min(DEBUG_LINE_MAX);
        while !line.is_char_boundary(cut) {
            cut -= 1;
        }
        kprintln!("[{}:{}] {}", p.name, p.pid, &line[..cut]);
    }
    Ok(SUCCESS)
}

fn create_process(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, name_ptr, name_len, start_arg) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    if name_len == 0 || name_len > 260 {
        return Err(INVALID_PARAMETER);
    }
    let mut name = [0u8; 260];
    uaccess::copy_from_user(&mut name[..name_len as usize], name_ptr)?;
    let name = core::str::from_utf8(&name[..name_len as usize]).map_err(|_| INVALID_PARAMETER)?;
    write::<u64>(out, 0)?;
    let child = proc::spawn(name, start_arg)?;
    let inserted = p.handles.lock().insert(Object::Process(child.clone()));
    match inserted {
        Ok(h) => {
            if let Err(e) = write(out, h) {
                // The caller never gets the handle: do not leave it running.
                let o = p.handles.lock().remove(h);
                drop(o);
                proc::terminate(&child, e);
                return Err(e);
            }
            Ok(SUCCESS)
        }
        Err((e, o)) => {
            drop(o);
            // Nobody could ever wait for or stop it: do not leave it running.
            proc::terminate(&child, e);
            Err(e)
        }
    }
}

fn query_exit_status(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, out) = (arg(f, 0)?, arg(f, 1)?);
    let status = match object(p, h)? {
        Object::Thread(t) => t.user.as_ref().map_or(STILL_ACTIVE, |u| u.exit_status()),
        Object::Process(q) => q.exit_status(),
        Object::Event(_) | Object::File(_) => return Err(OBJECT_TYPE_MISMATCH),
    };
    write(out, status)?;
    Ok(SUCCESS)
}
