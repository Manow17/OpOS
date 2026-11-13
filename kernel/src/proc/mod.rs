//! Processes and user threads.
//!
//! A process owns an address space, a handle table and its threads. Each
//! user thread has a kernel thread (its kernel stack and scheduling state)
//! plus a user stack, a TEB (`gs:[0x30]` points at it, as on Windows) and
//! its own FPU/SSE/AVX state. The process exits when its last thread does;
//! its exit status is that of the terminating call (or of the last thread).
//!
//! Killing a thread sets a flag that the thread acts on before it next runs
//! user code. The flag is checked with interrupts off right before every
//! entry to ring 3 (first entry, system call return, interrupt return), and
//! a killer that finds the thread running interrupts its CPU, so a kill can
//! never be lost.

pub mod event;
pub mod handle;
pub mod image;

use crate::arch::fpu::FpuState;
use crate::arch::idt::InterruptFrame;
use crate::arch::{cpu, syscall};
use crate::mm::aspace::{self, AddressSpace, Fault, Kind, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, prot};
use crate::mm::{PAGE_SIZE, kstack, pmm, uaccess};
use crate::ntstatus::*;
use crate::sched::{self, Thread, WaitQueue};
use crate::sync::SpinLock;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering, fence};
use handle::HandleTable;
use image::Image;

pub const USER_PRIORITY: u8 = 8;
/// Most threads one process can have at a time.
pub const MAX_THREADS: usize = 1024;
/// Most processes that can exist at a time.
pub const MAX_PROCESSES: usize = 1024;

pub struct Process {
    pub pid: u64,
    pub name: String,
    pub aspace: Arc<AddressSpace>,
    pub image: Arc<Image>,
    pub peb: u64,
    pub handles: SpinLock<HandleTable>,
    threads: SpinLock<Vec<Arc<Thread>>>,
    live: AtomicUsize,
    exit_status: AtomicI32,
    terminating: AtomicBool,
    exited: AtomicBool,
    /// Woken when the process has exited.
    pub exit_waiters: WaitQueue,
}

impl Process {
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn exit_status(&self) -> NtStatus {
        if self.has_exited() { self.exit_status.load(Ordering::Acquire) } else { STILL_ACTIVE }
    }

    pub fn is_terminating(&self) -> bool {
        self.terminating.load(Ordering::Acquire)
    }

    pub fn thread_count(&self) -> usize {
        self.live.load(Ordering::Relaxed)
    }
}

/// The user-mode part of a thread (stored in `sched::Thread::user`).
pub struct UserThread {
    pub process: Arc<Process>,
    pub teb: u64,
    /// User stack reservation: (base, top).
    pub stack: (u64, u64),
    pub fpu: FpuState,
    /// Where the thread enters user mode: (rip, rsp, rcx, rdx).
    start: (u64, u64, u64, u64),
    /// Set when the thread must leave user mode for good.
    pub kill: AtomicBool,
    /// Set once the thread has entered user mode for the first time.
    entered: AtomicBool,
    kill_status: AtomicI32,
    exit_status: AtomicI32,
}

impl UserThread {
    /// The thread's exit status, or STILL_ACTIVE.
    pub fn exit_status(&self) -> NtStatus {
        self.exit_status.load(Ordering::Acquire)
    }

    /// True once the thread has run user code (or was about to).
    pub fn has_entered_user(&self) -> bool {
        self.entered.load(Ordering::Acquire)
    }
}

static NEXT_PID: AtomicU64 = AtomicU64::new(1);
static PROCESSES: SpinLock<Vec<Arc<Process>>> = SpinLock::new(Vec::new());

/// Live processes.
pub fn processes() -> Vec<Arc<Process>> {
    PROCESSES.lock().clone()
}

pub fn find(pid: u64) -> Option<Arc<Process>> {
    PROCESSES.lock().iter().find(|p| p.pid == pid).cloned()
}

/// Starts boot program `name` with `arg` as the entry argument.
pub fn spawn(name: &str, arg: u64) -> Result<Arc<Process>, NtStatus> {
    spawn_inner(name, arg, true).map(|(p, _)| p)
}

/// Like [`spawn`], but the first thread is not started until
/// [`resume_new_thread`]. (The self-tests use this to kill a thread before
/// it ever runs; the process cannot exit while that thread is held.)
pub fn spawn_suspended(name: &str, arg: u64) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    spawn_inner(name, arg, false)
}

/// Starts a thread created suspended.
pub fn resume_new_thread(t: Arc<Thread>) {
    sched::start(t);
}

fn spawn_inner(name: &str, arg: u64, run: bool) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    if PROCESSES.lock().len() >= MAX_PROCESSES {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let image = image::get(name)?;
    let aspace = AddressSpace::new().ok_or(NO_MEMORY)?;
    aspace.map_image(&image)?;
    let (peb, _) = aspace.allocate(0, PAGE_SIZE, MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private)?;
    aspace.write_bytes(peb + 0x10, &image.base.to_le_bytes())?; // PEB.ImageBaseAddress
    let p = Arc::new(Process {
        pid: NEXT_PID.fetch_add(1, Ordering::Relaxed) * 4,
        name: String::from(image.name.as_str()),
        aspace,
        image: image.clone(),
        peb,
        handles: SpinLock::new(HandleTable::new()),
        threads: SpinLock::new(Vec::new()),
        live: AtomicUsize::new(0),
        exit_status: AtomicI32::new(STILL_ACTIVE),
        terminating: AtomicBool::new(false),
        exited: AtomicBool::new(false),
        exit_waiters: WaitQueue::new(),
    });
    PROCESSES.lock().push(p.clone());
    match new_thread(&p, image.entry, arg, 0, image.stack_reserve, run) {
        Ok(t) => Ok((p, t)),
        Err(e) => {
            PROCESSES.lock().retain(|x| !Arc::ptr_eq(x, &p));
            p.terminating.store(true, Ordering::Release);
            finish_process(&p, e);
            Err(e)
        }
    }
}

/// Creates a user thread in `p` that starts at `start(arg1, arg2)`.
pub fn create_thread(p: &Arc<Process>, start: u64, arg1: u64, arg2: u64, stack_size: u64) -> Result<Arc<Thread>, NtStatus> {
    new_thread(p, start, arg1, arg2, stack_size, true)
}

fn new_thread(p: &Arc<Process>, start: u64, arg1: u64, arg2: u64, stack_size: u64, run: bool) -> Result<Arc<Thread>, NtStatus> {
    if p.is_terminating() {
        return Err(PROCESS_IS_TERMINATING);
    }
    if p.thread_count() >= MAX_THREADS {
        return Err(INSUFFICIENT_RESOURCES);
    }
    // The kernel stack and FPU area are kernel memory: a user request must
    // not take the kernel's reserve, and running out is an error.
    if !pmm::user_headroom((kstack::STACK_SIZE / PAGE_SIZE) as usize + 2) {
        return Err(NO_MEMORY);
    }
    let fpu = FpuState::new().ok_or(NO_MEMORY)?;
    let reserve = if stack_size == 0 { p.image.stack_reserve } else { stack_size };
    let (stack_base, stack_top) = p.aspace.allocate_stack(reserve)?;
    let teb = match p.aspace.allocate(0, PAGE_SIZE, MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private) {
        Ok((teb, _)) => teb,
        Err(e) => {
            let _ = p.aspace.free(stack_base, 0, MEM_RELEASE);
            return Err(e);
        }
    };
    let release = || {
        let _ = p.aspace.free(stack_base, 0, MEM_RELEASE);
        let _ = p.aspace.free(teb, 0, MEM_RELEASE);
    };
    // Windows x64 entry state: rsp 8 bytes below a 16-byte boundary, with
    // 32 bytes of home space above the (absent) return address.
    let user = UserThread {
        process: p.clone(),
        teb,
        stack: (stack_base, stack_top),
        fpu,
        start: (start, stack_top - 0x28, arg1, arg2),
        kill: AtomicBool::new(false),
        entered: AtomicBool::new(false),
        kill_status: AtomicI32::new(0),
        exit_status: AtomicI32::new(STILL_ACTIVE),
    };
    let index = p.thread_count();
    let Some(t) = sched::new_user_thread(&format!("{}#{}", p.name, index), USER_PRIORITY, user) else {
        release();
        return Err(NO_MEMORY);
    };
    // TEB fields that Windows code and our runtime read.
    let mut tib = [0u8; 0x68];
    let mut put = |off: usize, v: u64| tib[off..off + 8].copy_from_slice(&v.to_le_bytes());
    put(0x08, stack_top); // NT_TIB.StackBase
    put(0x10, stack_base + PAGE_SIZE); // NT_TIB.StackLimit (above the guard)
    put(0x30, teb); // NT_TIB.Self
    put(0x40, p.pid); // ClientId.UniqueProcess
    put(0x48, t.id); // ClientId.UniqueThread
    put(0x60, p.peb); // ProcessEnvironmentBlock
    if let Err(e) = p.aspace.write_bytes(teb, &tib) {
        release();
        return Err(e);
    }
    {
        let mut threads = p.threads.lock();
        // terminate() sets `terminating` under this lock and kills the
        // threads it finds here, so a new thread is either in its list or
        // never starts.
        let refused = if p.is_terminating() {
            Some(PROCESS_IS_TERMINATING)
        } else if threads.len() >= MAX_THREADS {
            Some(INSUFFICIENT_RESOURCES)
        } else {
            None
        };
        if let Some(e) = refused {
            drop(threads);
            release();
            return Err(e);
        }
        threads.push(t.clone());
        p.live.fetch_add(1, Ordering::AcqRel);
    }
    if run {
        sched::start(t.clone());
    }
    Ok(t)
}

/// The first code a new user thread runs (on its kernel stack): it leaves
/// at once if it was killed before it ever ran, else it enters user mode.
pub fn start_user_thread() -> ! {
    cpu::disable_interrupts();
    // Pairs with the fence in kill_thread: either the killer saw this
    // thread on a CPU (and interrupts it in user mode), or we see the kill.
    fence(Ordering::SeqCst);
    on_return_to_user();
    let (rip, rsp, rcx, rdx) = {
        let t = sched::current();
        let u = t.user.as_ref().expect("start_user_thread on a kernel thread");
        u.entered.store(true, Ordering::Release);
        u.start
    };
    syscall::enter_user(rip, rsp, rcx, rdx)
}

/// The user part of the running thread, if it is a user thread.
fn current_user() -> Option<Arc<Thread>> {
    let t = sched::current();
    t.user.is_some().then_some(t)
}

/// The process of the running thread.
pub fn current_process() -> Option<Arc<Process>> {
    current_user().map(|t| t.user.as_ref().unwrap().process.clone())
}

/// Ends the running user thread (and its process, if it was the last one).
///
/// Callers must not hold references (`Arc`s) of their own in frames below
/// this one: the function never returns, so those would never be dropped.
pub fn exit_current_thread(status: NtStatus) -> ! {
    // Always called on the thread's own kernel stack (never on an IST
    // stack), so the clean-up can run with interrupts on.
    cpu::enable_interrupts();
    {
        let t = sched::current();
        let u = t.user.as_ref().expect("exit_current_thread from a kernel thread");
        let p = u.process.clone();
        u.exit_status.store(status, Ordering::Release);
        let last = {
            let mut threads = p.threads.lock();
            threads.retain(|x| !Arc::ptr_eq(x, &t));
            let last = p.live.fetch_sub(1, Ordering::AcqRel) == 1;
            // The first termination decides the exit status. terminate()
            // decides under this lock too, so its status is stored by the
            // time we can see `terminating` set.
            if last && !p.terminating.swap(true, Ordering::AcqRel) {
                p.exit_status.store(status, Ordering::Release);
            }
            last
        };
        if last {
            finish_process(&p, p.exit_status.load(Ordering::Acquire));
        } else if !p.is_terminating() {
            let _ = p.aspace.free(u.stack.0, 0, MEM_RELEASE);
            let _ = p.aspace.free(u.teb, 0, MEM_RELEASE);
        }
    }
    sched::exit_current();
}

/// Releases everything a process owns once its last thread is gone.
fn finish_process(p: &Arc<Process>, status: NtStatus) {
    p.aspace.teardown();
    let objects = p.handles.lock().take_all();
    drop(objects);
    PROCESSES.lock().retain(|x| !Arc::ptr_eq(x, p));
    // Logged before anyone waiting for the exit can run.
    kprintln!("process {} ({}) exited: {:#010x} {}", p.pid, p.name, status as u32, crate::ntstatus::name(status));
    p.exit_status.store(status, Ordering::Release);
    p.exited.store(true, Ordering::Release);
    p.exit_waiters.wake_all();
}

/// Asks a user thread to exit with `status` as soon as it can. The first
/// status a thread is killed with is the one it exits with.
pub fn kill_thread(t: &Arc<Thread>, status: NtStatus) {
    let Some(u) = t.user.as_ref() else { return };
    if !u.kill.load(Ordering::Acquire) {
        u.kill_status.store(status, Ordering::Release);
    }
    u.kill.store(true, Ordering::Release);
    // Pairs with the fences in wait_timeout and start_user_thread: either
    // the thread sees the flag, or we see it blocked or on a CPU below.
    fence(Ordering::SeqCst);
    sched::wake(t); // if it is blocked or sleeping
    sched::kick(t); // if it runs in user mode on another CPU
}

/// Terminates every thread of `p`; the first termination status wins.
/// Every call kills every thread again, so a repeated call also reaches a
/// thread that an earlier one could not.
pub fn terminate(p: &Arc<Process>, status: NtStatus) {
    let threads = {
        let threads = p.threads.lock();
        if !p.terminating.swap(true, Ordering::AcqRel) {
            test_hold();
            p.exit_status.store(status, Ordering::Release);
        }
        threads.clone()
    };
    let status = p.exit_status.load(Ordering::Acquire);
    for t in &threads {
        kill_thread(t, status);
    }
}

/// Self-test hook: microseconds `terminate` waits between deciding that it
/// is the first termination and storing the status (0 = none). The test
/// uses it to make the race with a process's own exit happen every time.
static TEST_TERMINATE_HOLD_US: AtomicU64 = AtomicU64::new(0);

pub fn set_test_terminate_hold(us: u64) {
    TEST_TERMINATE_HOLD_US.store(us, Ordering::Relaxed);
}

fn test_hold() {
    let us = TEST_TERMINATE_HOLD_US.load(Ordering::Relaxed);
    if us != 0 {
        let end = cpu::rdtsc().saturating_add(crate::time::us_to_ticks(us));
        while cpu::rdtsc() < end {
            core::hint::spin_loop();
        }
    }
}

/// Called with interrupts off right before every return to user mode: a
/// thread asked to die does so here instead.
pub fn on_return_to_user() {
    let killed = {
        let t = sched::current();
        t.user.as_ref().filter(|u| u.kill.load(Ordering::Acquire)).map(|u| u.kill_status.load(Ordering::Acquire))
    };
    if let Some(status) = killed {
        exit_current_thread(status);
    }
}

/// True if the running user thread has been asked to exit.
pub fn current_killed() -> bool {
    sched::current().user.as_ref().is_some_and(|u| u.kill.load(Ordering::Acquire))
}

// ------------------------------------------------------------- faults ----

/// A page fault from user mode.
pub fn user_page_fault(frame: &InterruptFrame, cr2: u64) {
    let Some(p) = current_process() else { return };
    let status = match p.aspace.handle_fault(cr2, frame.error_code) {
        Fault::Handled => return,
        Fault::AccessViolation => ACCESS_VIOLATION,
        Fault::StackOverflow => STACK_OVERFLOW,
        Fault::NoMemory => NO_MEMORY,
    };
    drop(p);
    kill_on_exception(frame, status, cr2);
}

/// Any other CPU exception from user mode (no SEH yet: the process dies).
pub fn user_exception(frame: &InterruptFrame) {
    let status = match frame.vector {
        0 => INTEGER_DIVIDE_BY_ZERO,
        1 => SINGLE_STEP,
        3 => BREAKPOINT,
        4 => INTEGER_OVERFLOW,
        6 | 7 => ILLEGAL_INSTRUCTION,
        13 => classify_gp(frame),
        16 | 19 => FLOAT_MULTIPLE_TRAPS,
        17 => DATATYPE_MISALIGNMENT,
        _ => ACCESS_VIOLATION,
    };
    kill_on_exception(frame, status, 0);
}

/// A #GP from user mode: privileged instructions get their own status, the
/// rest (e.g. non-canonical addresses) are access violations.
fn classify_gp(frame: &InterruptFrame) -> NtStatus {
    let mut code = [0u8; 15];
    if uaccess::copy_from_user(&mut code[..4], frame.rip).is_err() {
        return ACCESS_VIOLATION;
    }
    let _ = uaccess::copy_from_user(&mut code[4..], frame.rip + 4);
    let mut i = 0;
    while i < code.len() && matches!(code[i], 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x40..=0x4F) {
        i += 1;
    }
    let privileged = match code.get(i) {
        Some(0xFA | 0xFB | 0xF4 | 0xE4..=0xE7 | 0xEC..=0xEF | 0x6C..=0x6F) => true,
        Some(0x0F) => matches!(code.get(i + 1), Some(0x00 | 0x01 | 0x06 | 0x07 | 0x08 | 0x09 | 0x20..=0x23 | 0x30 | 0x32 | 0x35)),
        _ => false,
    };
    if privileged { PRIVILEGED_INSTRUCTION } else { ACCESS_VIOLATION }
}

fn kill_on_exception(frame: &InterruptFrame, status: NtStatus, address: u64) -> ! {
    if let Some(t) = current_user() {
        let p = &t.user.as_ref().unwrap().process;
        kprintln!(
            "process {} ({}) thread {}: {} at rip {:#x}, address {:#x}",
            p.pid,
            p.name,
            t.id,
            crate::ntstatus::name(status),
            frame.rip,
            address
        );
        terminate(p, status);
    }
    exit_current_thread(status);
}

/// Waits up to `timeout_ms` for `p` to exit; returns its exit status.
pub fn wait_exit(p: &Arc<Process>, timeout_ms: u64) -> Option<NtStatus> {
    let deadline = crate::arch::cpu::rdtsc().saturating_add(crate::time::us_to_ticks(timeout_ms.saturating_mul(1000)));
    p.exit_waiters.wait_timeout(|| p.has_exited(), Some(deadline), || false);
    p.has_exited().then(|| p.exit_status())
}

/// Live threads of `p`.
pub fn threads_of(p: &Process) -> Vec<Arc<Thread>> {
    p.threads.lock().clone()
}

/// Reserved user stack size per thread when the image does not say.
pub const DEFAULT_STACK: u64 = 1 << 20;
const _: () = assert!(DEFAULT_STACK >= aspace::GRANULARITY);
