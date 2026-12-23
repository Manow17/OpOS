//! System calls: OpOS service numbers with NT semantics and NTSTATUS
//! results. Arguments follow the NT convention: r10, rdx, r8, r9, then the
//! caller's stack at [rsp+0x28], [rsp+0x30], ... Every user pointer goes
//! through `uaccess`, so a bad pointer yields STATUS_ACCESS_VIOLATION.
//!
//! The numbers must match user/src/lib.rs.

mod completion;
mod file;
mod device;
mod gui;
mod key;
mod pipe;
mod process;
pub mod section;
mod socket;
mod sync;
mod system;
mod threadinfo;
mod user;

use crate::arch::idt::InterruptFrame;
use crate::mm::aspace::Kind;
use crate::mm::uaccess::{self, read, write};
use crate::ntstatus::*;

use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{self, WaitQueue};
use crate::{percpu, time};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::sys;

pub use socket::insert_socket;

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

pub type SysResult = Result<NtStatus, NtStatus>;

#[unsafe(no_mangle)]
extern "C" fn opos_syscall_dispatch(frame: *mut InterruptFrame) {
    // SAFETY: the entry code passes the frame it built on this stack.
    let frame = unsafe { &mut *frame };
    // The entry code leaves interrupts off so that the time in user mode
    // is charged before anything can switch this thread out.
    sched::enter_from_user();
    crate::arch::cpu::enable_interrupts();
    CALLS.fetch_add(1, Ordering::Relaxed);
    let status = dispatch(frame);
    // A call that loaded a whole register context (NtContinue) keeps RAX.
    if frame.vector != crate::proc::except::CONTEXT_LOADED {
        frame.rax = u64::from(status as u32);
    }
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

/// Argument `i` (0-based) of the current system call: from the caller's
/// argument block (`rdx`, count in `r8`) when the number carries
/// `ARGS_IN_BLOCK` (the first four from r10, r9, rsi and rdi if it also
/// carries `ARGS_IN_REGS`), else from r10, rdx, r8, r9 and the caller's
/// stack.
fn arg(f: &InterruptFrame, i: usize) -> Result<u64, NtStatus> {
    let flags = f.rax as u32;
    if flags & opos_winabi::sys::ARGS_IN_BLOCK != 0 {
        if i as u64 >= f.r8.min(opos_winabi::sys::MAX_ARGS as u64) {
            return Err(INVALID_PARAMETER);
        }
        if flags & opos_winabi::sys::ARGS_IN_REGS != 0 && i < 4 {
            return Ok([f.r10, f.r9, f.rsi, f.rdi][i]);
        }
        return read::<u64>(f.rdx.checked_add(8 * i as u64).ok_or(ACCESS_VIOLATION)?);
    }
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
    let number = f.rax as u32 & !(opos_winabi::sys::ARGS_IN_BLOCK | opos_winabi::sys::ARGS_IN_REGS);
    // The calls that load a register context need the frame itself.
    if number == sys::NT_CONTINUE || number == sys::NT_RAISE_EXCEPTION {
        return context_service(number, f);
    }
    let result = match number {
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
        sys::NT_QUERY_VIRTUAL_MEMORY => query_memory(f, &p),
        NT_CREATE_EVENT => sync::create_event(f, &p),
        NT_SET_EVENT => sync::set_event(f, &p, true),
        NT_RESET_EVENT => sync::set_event(f, &p, false),
        NT_WAIT_FOR_SINGLE_OBJECT => sync::wait_single(f, &p),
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
        sys::NT_OPEN_SECTION => section::open_section(f, &p),
        sys::NT_DEVICE_IO_CONTROL_FILE => device::device_io_control(f, &p),
        sys::NT_QUERY_VOLUME_INFORMATION_FILE => device::query_volume_information(f, &p),
        sys::NT_WAIT_FOR_ALERT_BY_THREAD_ID => sync::wait_for_alert(f, &p),
        sys::NT_ALERT_THREAD_BY_THREAD_ID => sync::alert_thread(f, &p),
        sys::NT_QUERY_SYSTEM_TIME => sync::query_system_time(f, &p),
        sys::NT_CREATE_SECTION => section::create_section(f, &p),
        sys::NT_MAP_VIEW_OF_SECTION => section::map_view(f, &p),
        sys::NT_UNMAP_VIEW_OF_SECTION => section::unmap_view(f, &p),
        n if (opos_winabi::gui::BASE..opos_winabi::gui::END).contains(&n) => gui::service(n, f, &p),
        _ => other_service(number, f, &p),
    };
    result.unwrap_or_else(|e| e)
}

/// NtContinue and NtRaiseException, which load a whole register context
/// into the frame. Rare, and kept out of `dispatch`: their CONTEXT and
/// exception record make a 2 KiB stack frame that, inlined there, every
/// system call paid for (about 100 ns per round trip under QEMU/TCG).
#[cold]
#[inline(never)]
fn context_service(number: u32, f: &mut InterruptFrame) -> NtStatus {
    if number == sys::NT_CONTINUE {
        return match (arg(f, 0), arg(f, 1)) {
            (Ok(c), Ok(test_alert)) => match crate::proc::except::nt_continue(f, c) {
                Ok(s) => {
                    // With test alert (KiUserApcDispatcher's NtContinue),
                    // the next queued APC runs first, from the context
                    // just loaded.
                    if test_alert & 0xFF != 0 {
                        crate::proc::apc::deliver(f, f.rax as NtStatus);
                    }
                    s
                }
                Err(e) => e,
            },
            (Err(e), _) | (_, Err(e)) => e,
        };
    }
    let args = (arg(f, 0), arg(f, 1), arg(f, 2));
    match args {
        (Ok(r), Ok(c), Ok(first)) => crate::proc::except::nt_raise(f, r, c, first & 0xFF != 0).unwrap_or_else(|e| e),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => e,
    }
}

/// Services called rarely, out of `dispatch` for the same reason.
#[cold]
#[inline(never)]
fn other_service(number: u32, f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    match number {
        sys::OP_CREATE_USER_PROCESS => process::create_user_process(f, p),
        sys::NT_QUERY_INFORMATION_PROCESS => process::query_information_process(f, p),
        sys::NT_SET_INFORMATION_PROCESS => process::set_information_process(f, p),
        sys::NT_SET_INFORMATION_THREAD => threadinfo::set_information_thread(f, p),
        sys::NT_QUERY_ATTRIBUTES_FILE => file::query_attributes(f, p, false),
        sys::NT_QUERY_SYSTEM_INFORMATION => system::query_system_information(f, p),
        sys::NT_FLUSH_INSTRUCTION_CACHE => system::flush_instruction_cache(f, p),
        sys::NT_FLUSH_PROCESS_WRITE_BUFFERS => system::flush_process_write_buffers(f, p),
        sys::NT_QUERY_FULL_ATTRIBUTES_FILE => file::query_attributes(f, p, true),
        sys::NT_CREATE_KEY => key::create_key(f, p),
        sys::NT_OPEN_KEY => key::open_key(f, p),
        sys::NT_DELETE_KEY => key::delete_key(f, p),
        sys::NT_SET_VALUE_KEY => key::set_value_key(f, p),
        sys::NT_QUERY_VALUE_KEY => key::query_value_key(f, p),
        sys::NT_DELETE_VALUE_KEY => key::delete_value_key(f, p),
        sys::NT_ENUMERATE_KEY => key::enumerate_key(f, p),
        sys::NT_ENUMERATE_VALUE_KEY => key::enumerate_value_key(f, p),
        sys::NT_QUERY_KEY => key::query_key(f, p),
        sys::NT_FLUSH_KEY => key::flush_key(f, p),
        sys::NT_OPEN_EVENT => sync::open_event(f, p),
        sys::NT_PULSE_EVENT => sync::pulse_event(f, p),
        sys::NT_CREATE_MUTANT => sync::create_mutant(f, p),
        sys::NT_OPEN_MUTANT => sync::open_mutant(f, p),
        sys::NT_RELEASE_MUTANT => sync::release_mutant(f, p),
        sys::NT_CREATE_SEMAPHORE => sync::create_semaphore(f, p),
        sys::NT_OPEN_SEMAPHORE => sync::open_semaphore(f, p),
        sys::NT_RELEASE_SEMAPHORE => sync::release_semaphore(f, p),
        sys::NT_CREATE_TIMER => sync::create_timer(f, p),
        sys::NT_OPEN_TIMER => sync::open_timer(f, p),
        sys::NT_SET_TIMER => sync::set_timer(f, p),
        sys::NT_CANCEL_TIMER => sync::cancel_timer(f, p),
        sys::NT_WAIT_FOR_MULTIPLE_OBJECTS => sync::wait_multiple(f, p),
        sys::NT_SIGNAL_AND_WAIT_FOR_SINGLE_OBJECT => sync::signal_and_wait(f, p),
        sys::NT_CREATE_THREAD_EX => sync::create_thread_ex(f, p),
        sys::NT_RESUME_THREAD => sync::resume_thread(f, p),
        sys::NT_SUSPEND_THREAD => sync::suspend_thread(f, p),
        sys::NT_QUEUE_APC_THREAD => sync::queue_apc_thread(f, p),
        sys::NT_TEST_ALERT => sync::test_alert(f, p),
        sys::NT_QUERY_INFORMATION_THREAD => threadinfo::query_information_thread(f, p),
        sys::NT_DUPLICATE_OBJECT => sync::duplicate_object(f, p),
        sys::NT_QUERY_OBJECT => sync::query_object(f, p),
        sys::NT_SET_INFORMATION_OBJECT => sync::set_information_object(f, p),
        sys::OP_CREATE_PIPE => pipe::create_pipe(f, p),
        sys::NT_FS_CONTROL_FILE => pipe::fs_control(f, p),
        sys::NT_CREATE_NAMED_PIPE_FILE => pipe::create_named_pipe(f, p),
        sys::NT_CREATE_IO_COMPLETION => completion::create(f, p),
        sys::NT_SET_IO_COMPLETION => completion::set(f, p),
        sys::NT_REMOVE_IO_COMPLETION => completion::remove(f, p),
        sys::NT_REMOVE_IO_COMPLETION_EX => completion::remove_ex(f, p),
        sys::NT_CANCEL_IO_FILE => completion::cancel(f, p),
        sys::NT_CANCEL_IO_FILE_EX => completion::cancel_ex(f, p),
        sys::NT_FLUSH_VIRTUAL_MEMORY => section::flush_virtual_memory(f, p),
        sys::NT_OPEN_PROCESS => process::open_process(f, p),
        sys::OP_GEN_RANDOM => system::gen_random(f, p),
        _ => Err(INVALID_SYSTEM_SERVICE),
    }
}

fn object(p: &Arc<Process>, h: u64) -> Result<Object, NtStatus> {
    match h {
        CURRENT_PROCESS => Ok(Object::Process(p.clone())),
        CURRENT_THREAD => Ok(Object::Thread(sched::current())),
        _ => p.handles.lock().get(h).ok_or(INVALID_HANDLE),
    }
}

/// Process access rights (winnt.h) the kernel checks on process handles.
pub const PROCESS_TERMINATE: u32 = 0x1;
pub const PROCESS_QUERY_INFORMATION: u32 = 0x400;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
pub const SYNCHRONIZE: u32 = 0x10_0000;
/// Either query right (a handle with PROCESS_QUERY_INFORMATION has the
/// limited one too, as on Windows).
pub const PROCESS_QUERY_ANY: u32 = PROCESS_QUERY_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION;

/// Handle `h`'s object and the access it grants (the pseudo handles grant
/// everything).
fn object_access(p: &Arc<Process>, h: u64) -> Result<(Object, u32), NtStatus> {
    match h {
        CURRENT_PROCESS | CURRENT_THREAD => Ok((object(p, h)?, proc::handle::ALL_ACCESS)),
        _ => p.handles.lock().get_with_access(h).ok_or(INVALID_HANDLE),
    }
}

/// The process handle `h` names, if the handle grants one of the rights
/// in `any` (STATUS_ACCESS_DENIED otherwise).
fn process_with(p: &Arc<Process>, h: u64, any: u32) -> Result<Arc<Process>, NtStatus> {
    let (o, access) = object_access(p, h)?;
    let Object::Process(q) = o else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & any == 0 {
        return Err(ACCESS_DENIED);
    }
    Ok(q)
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
/// system time, a UTC FILETIME) to a TSC deadline. An absolute time in the
/// past is a deadline that has passed.
pub fn deadline_of(t: i64) -> u64 {
    deadline(t)
}

fn deadline(t: i64) -> u64 {
    let hz = u128::from(time::tsc_hz());
    let ticks = |units: u64| (u128::from(units) * hz / 10_000_000).min(u128::from(u64::MAX)) as u64;
    let now = crate::arch::cpu::rdtsc();
    if t < 0 {
        now.saturating_add(ticks(t.unsigned_abs()))
    } else {
        now.saturating_add(ticks((t as u64).saturating_sub(time::now_filetime())))
    }
}

fn terminate_process(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, status) = (arg(f, 0)?, arg(f, 1)? as NtStatus);
    let target = match h {
        // Every thread but the caller (ExitProcess, before DLL detach).
        0 => {
            proc::terminate_others(p, status);
            return Ok(SUCCESS);
        }
        _ => process_with(p, h, PROCESS_TERMINATE)?,
    };
    // A process that has already ended is refused (as on Windows; its exit
    // status stays).
    if target.has_exited() {
        return Err(PROCESS_IS_TERMINATING);
    }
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
    let object = {
        let mut table = p.handles.lock();
        if table.flags(h).is_some_and(|f| f & crate::proc::handle::PROTECT_FROM_CLOSE != 0) {
            return Err(HANDLE_NOT_CLOSABLE);
        }
        table.remove(h).ok_or(INVALID_HANDLE)?
    };
    drop(object); // outside the handle-table lock
    Ok(SUCCESS)
}

/// NtDelayExecution(alertable, interval*). An alertable delay ends early,
/// with STATUS_USER_APC, for user APCs (also ones already queued).
fn delay(f: &mut InterruptFrame) -> SysResult {
    let (alertable, interval) = (arg(f, 0)? & 0xFF != 0, read::<i64>(arg(f, 1)?)?);
    static NEVER: WaitQueue = WaitQueue::new();
    let apc = || alertable && proc::apc::pending();
    if !apc() {
        let _ = NEVER.wait_timeout(|| false, Some(deadline(interval)), || proc::current_killed() || apc());
    }
    if apc() {
        proc::apc::deliver(f, USER_APC);
        return Ok(USER_APC);
    }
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

/// NtQueryVirtualMemory(process, base, class, out, length, out length):
/// class 0 (MemoryBasicInformation) only.
fn query_memory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    own_process(p, arg(f, 0)?)?;
    let (base, class, out, len, out_len) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?);
    if class != 0 {
        return Err(INVALID_INFO_CLASS);
    }
    if len < 48 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let r = p.aspace.query(base).ok_or(INVALID_PARAMETER)?;
    let mut b = [0u8; 48];
    b[0..8].copy_from_slice(&r.base.to_le_bytes());
    b[8..16].copy_from_slice(&r.allocation_base.to_le_bytes());
    b[16..20].copy_from_slice(&r.allocation_protect.to_le_bytes());
    b[24..32].copy_from_slice(&r.size.to_le_bytes());
    b[32..36].copy_from_slice(&r.state.to_le_bytes());
    b[36..40].copy_from_slice(&r.protect.to_le_bytes());
    b[40..44].copy_from_slice(&r.kind.to_le_bytes());
    crate::mm::uaccess::copy_to_user(out, &b)?;
    if out_len != 0 {
        write::<u64>(out_len, 48)?;
    }
    Ok(SUCCESS)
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
    let status = match object_access(p, h)? {
        (Object::Thread(t), _) => t.user.as_ref().map_or(STILL_ACTIVE, |u| u.exit_status()),
        (Object::Process(q), access) if access & PROCESS_QUERY_ANY != 0 => q.exit_status(),
        (Object::Process(_), _) => return Err(ACCESS_DENIED),
        _ => return Err(OBJECT_TYPE_MISMATCH),
    };
    write(out, status)?;
    Ok(SUCCESS)
}
