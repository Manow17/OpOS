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
//! never be lost. Suspending a thread works the same way: at that check a
//! thread whose suspend count is not 0 sleeps until it is (or until it is
//! killed), so a suspended thread runs no user code.

pub mod apc;
pub mod context;
pub mod directory;
pub mod dispatcher;
pub mod event;
pub mod except;
pub mod handle;
pub mod image;
pub mod job;
pub mod names;
pub mod params;
mod priority;
pub mod sync;

use crate::arch::fpu::FpuState;
use crate::arch::idt::InterruptFrame;
use crate::arch::{cpu, syscall};
use crate::mm::aspace::{self, AddressSpace, Fault, Kind, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, prot};
use crate::mm::{PAGE_SIZE, kstack, pmm, uaccess};
use crate::ntstatus::*;
use crate::sched::{self, Thread, WaitQueue, class};
use crate::sync::SpinLock;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI8, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};
use handle::HandleTable;
use image::Image;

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
    /// Where every thread of a Windows process enters user mode
    /// (`ntdll!LdrInitializeThunk`); 0 for boot programs.
    pub thread_entry: u64,
    /// Where exceptions are handed to user mode
    /// (`ntdll!KiUserExceptionDispatcher`); 0 for boot programs (and while ntdll has none), whose
    /// exceptions end them.
    pub exception_dispatcher: u64,
    /// Where user APCs run (`ntdll!KiUserApcDispatcher`); 0 for boot
    /// programs, which cannot be sent any.
    pub apc_dispatcher: u64,
    pub handles: SpinLock<HandleTable>,
    threads: SpinLock<Vec<Arc<Thread>>>,
    live: AtomicUsize,
    exit_status: AtomicI32,
    terminating: AtomicBool,
    exited: AtomicBool,
    /// Woken when the process has exited.
    pub exit_waiters: WaitQueue,
    /// Dispatcher state: signaled once the process has exited.
    pub signal: dispatcher::DCell<dispatcher::Header>,
    /// kernel32's control routine (`CtrlRoutine(event)`), started in a new
    /// thread on Ctrl+C; 0 if none was registered.
    pub ctrl_routine: AtomicU64,
    /// Held while the kernel writes into the TEBs of the process's threads
    /// (TLS services); an exiting thread frees its TEB under it, so a TEB
    /// found in `threads` stays mapped while the lock is held.
    pub teb_lock: sched::Mutex<()>,
    /// ProcessDefaultHardErrorMode (SetErrorMode's flags, the first one the
    /// other way round).
    pub hard_error_mode: AtomicU32,
    /// Its priority class and what goes with it.
    priority: priority::Priority,
    /// The jobs it is in.
    pub job: job::Membership,
    /// I/O requests of the process's threads that have not completed.
    pub io: SpinLock<Vec<Arc<crate::io::Irp>>>,
    /// The console the process is attached to (see `wincon`).
    pub console: SpinLock<Option<Arc<crate::wincon::Console>>>,
    /// Its console process group: the id of the process that started the
    /// group (CREATE_NEW_PROCESS_GROUP), its own for programs the kernel
    /// starts.
    pub group: AtomicU64,
    /// The id of the process that created it (0 for the kernel).
    pub parent: u64,
    /// When it was made and when it ended (UTC FILETIMEs; 0 while it runs).
    pub created: u64,
    pub exit_time: AtomicU64,
    /// Kernel and user time (TSC ticks) and context switches of its
    /// threads that have ended (changed under the threads lock, as the
    /// list of live threads is).
    dead_kernel: AtomicU64,
    dead_user: AtomicU64,
    dead_switches: AtomicU64,
    /// Most threads it had at once.
    peak_threads: AtomicUsize,
}

/// What a process has used of the processor: (kernel, user) TSC ticks
/// and context switches of all its threads, live and ended.
pub struct ProcessTimes {
    pub kernel: u64,
    pub user: u64,
    pub switches: u64,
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

    /// Most threads the process had at once.
    pub fn peak_threads(&self) -> usize {
        self.peak_threads.load(Ordering::Relaxed)
    }

    /// The live threads, in the order they were made.
    pub fn threads(&self) -> Vec<Arc<Thread>> {
        self.threads.lock().clone()
    }

    /// Processor time of all the process's threads, live and ended.
    pub fn times(&self) -> ProcessTimes {
        let threads = self.threads.lock();
        let mut t = ProcessTimes {
            kernel: self.dead_kernel.load(Ordering::Relaxed),
            user: self.dead_user.load(Ordering::Relaxed),
            switches: self.dead_switches.load(Ordering::Relaxed),
        };
        for th in threads.iter() {
            let (k, u) = th.times();
            t.kernel += k;
            t.user += u;
            t.switches += th.switches.load(Ordering::Relaxed);
        }
        t
    }

    /// The program's Win32 path.
    pub fn image_path(&self) -> String {
        self.image.path()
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
    /// Set by NtAlertThreadByThreadId, consumed by NtWaitForAlertByThreadId.
    pub alerted: AtomicBool,
    /// Where the thread sleeps in NtWaitForAlertByThreadId.
    pub alert_waiters: WaitQueue,
    /// Set once the thread was handed to the scheduler (a thread created
    /// suspended is not, until it is resumed or killed).
    started: AtomicBool,
    /// The suspend count: the thread runs user code only while it is 0
    /// (NtSuspendThread raises it, NtResumeThread lowers it; a thread
    /// created suspended starts at 1), with what `context` keeps above it.
    suspend_count: AtomicU32,
    /// Where a suspended thread sleeps until its count is back at 0.
    resume_waiters: WaitQueue,
    /// Registers another thread gave it, to be taken over before it next
    /// enters user mode.
    pending_context: SpinLock<Option<alloc::boxed::Box<context::Context>>>,
    /// What programs note about the thread.
    pub notes: crate::syscall::ThreadNotes,
    /// User APCs queued to the thread, oldest first (see [`apc`]).
    pub apcs: SpinLock<alloc::collections::VecDeque<apc::Apc>>,
    /// The thread's message queue, once it uses the window manager (set by
    /// the thread itself, kept as long as the thread object).
    pub queue: crate::sync::SetOnce<Arc<crate::gui::queue::Queue>>,
    /// The level a thread in background mode goes back to when it ends
    /// (`priority::NO_LEVEL`: not in that mode).
    foreground_level: AtomicI8,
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

static PROCESSES: SpinLock<Vec<Arc<Process>>> = SpinLock::new(Vec::new());
/// Every process that still exists as an object: the live ones and those
/// that have exited while something (a handle) still holds them.
/// Kept with their ids, so a lookup upgrades only the one it returns (an
/// Arc dropped under the lock could be a process's last).
static ALL: SpinLock<Vec<(u64, alloc::sync::Weak<Process>)>> = SpinLock::new(Vec::new());

/// Live processes.
pub fn processes() -> Vec<Arc<Process>> {
    PROCESSES.lock().clone()
}

pub fn find(pid: u64) -> Option<Arc<Process>> {
    PROCESSES.lock().iter().find(|p| p.pid == pid).cloned()
}

/// The process with id `pid`, live or exited, as long as it exists (what
/// NtOpenProcess can open).
pub fn find_any(pid: u64) -> Option<Arc<Process>> {
    ALL.lock().iter().find(|(id, _)| *id == pid).and_then(|(_, w)| w.upgrade())
}

/// Starts boot program `name` with `arg` as the entry argument.
pub fn spawn(name: &str, arg: u64) -> Result<Arc<Process>, NtStatus> {
    spawn_inner(name, arg, true).map(|(p, _)| p)
}

/// Like [`spawn`], with arguments: a Windows program gets `args` after its
/// name on its command line; a boot program gets the first word of `args`
/// as a number (0 if it is none).
pub fn spawn_args(name: &str, args: &str) -> Result<Arc<Process>, NtStatus> {
    create_with(name, args, true).map(|(p, _)| p)
}

/// Like [`spawn_args`], with the first thread at `priority` from its first
/// instruction on.
pub fn spawn_at(name: &str, args: &str, priority: u8) -> Result<Arc<Process>, NtStatus> {
    let (p, t) = create_with(name, args, false)?;
    sched::set_base_priority(&t, priority);
    resume_new_thread(t);
    Ok(p)
}

fn create_with(name: &str, args: &str, run: bool) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    let image = image::get(name)?;
    if !image.imports {
        let arg = args.split_whitespace().next().and_then(|a| a.parse().ok()).unwrap_or(0);
        return create(image, None, arg, run, None);
    }
    let mut params = default_params(name);
    if !args.is_empty() {
        let quoted = if name.contains(' ') { alloc::format!("\"{name}\" {args}") } else { alloc::format!("{name} {args}") };
        params.command_line = params::utf16(&quoted);
    }
    create(image, Some(params), 0, run, None)
}

/// Like [`spawn`], but the first thread is not started until
/// [`resume_new_thread`]. (The self-tests use this to kill a thread before
/// it ever runs; the process cannot exit while that thread is held.)
pub fn spawn_suspended(name: &str, arg: u64) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    spawn_inner(name, arg, false)
}

/// Starts a thread created suspended (unless it was started already),
/// whatever its suspend count.
pub fn resume_new_thread(t: Arc<Thread>) {
    if let Some(u) = t.user.as_ref() {
        u.suspend_count.fetch_and(!context::COUNT, Ordering::AcqRel);
    }
    start_once(&t);
}

/// Hands a user thread to the scheduler the first time only.
fn start_once(t: &Arc<Thread>) {
    if let Some(u) = t.user.as_ref() {
        if !u.started.swap(true, Ordering::AcqRel) {
            sched::start(t.clone());
        }
    }
}

/// Most times a thread can be suspended (MAXIMUM_SUSPEND_COUNT).
pub const MAX_SUSPEND_COUNT: u32 = 127;

/// NtSuspendThread: raises the suspend count of `t`; returns the previous
/// count. The thread stops before it next enters user mode (one running in
/// user mode on another CPU is interrupted at once) and goes on once the
/// count is back at 0. The caller may suspend itself: it stops on its way
/// back from this call.
pub fn suspend_thread(t: &Arc<Thread>) -> Result<u32, NtStatus> {
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    if u.kill.load(Ordering::Acquire) {
        return Err(THREAD_IS_TERMINATING);
    }
    let previous = u
        .suspend_count
        .try_update(Ordering::AcqRel, Ordering::Acquire, |c| (c & context::COUNT < MAX_SUSPEND_COUNT).then_some(c + 1))
        .map_err(|_| SUSPEND_COUNT_EXCEEDED)?
        & context::COUNT;
    // Pairs with the fence in start_user_thread (see kill_thread).
    fence(Ordering::SeqCst);
    sched::kick(t);
    Ok(previous)
}

/// NtResumeThread: lowers the suspend count of `t` (if it is not 0); at 0
/// the thread goes on, or starts if it was created suspended. Returns the
/// previous count.
pub fn resume_thread(t: &Arc<Thread>) -> u32 {
    let Some(u) = t.user.as_ref() else { return 0 };
    let lower = |c: u32| (c & context::COUNT != 0).then(|| c - 1);
    let previous = u.suspend_count.try_update(Ordering::AcqRel, Ordering::Acquire, lower).unwrap_or(0) & context::COUNT;
    if previous == 1 {
        start_once(t);
        u.resume_waiters.wake_all();
        // A thread suspended in a wait looks at its objects again (see
        // dispatcher::wait_locked); the fence pairs with the one it passes
        // before it blocks.
        fence(Ordering::SeqCst);
        sched::wake(t);
    }
    previous
}

/// True if `t` was created suspended and has not been started yet.
pub fn never_started(t: &Thread) -> bool {
    t.user.as_ref().is_some_and(|u| !u.started.load(Ordering::Acquire))
}

/// The suspend count of `t` (0 for kernel threads).
pub fn suspend_count(t: &Thread) -> u32 {
    t.user.as_ref().map_or(0, |u| u.suspend_count.load(Ordering::Acquire) & context::COUNT)
}

/// True if `t` is suspended (its suspend count is not 0).
#[inline]
pub fn is_suspended(t: &Thread) -> bool {
    t.user.as_ref().is_some_and(|u| u.suspend_count.load(Ordering::Acquire) & context::COUNT != 0)
}

fn spawn_inner(name: &str, arg: u64, run: bool) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    let image = image::get(name)?;
    let params = if image.imports { Some(default_params(name)) } else { None };
    create(image, params, arg, run, None)
}

/// The handles a child inherits, at the values they have in its parent.
pub enum Inherited<'a> {
    None,
    /// Every inheritable one.
    All,
    /// Of these the inheritable ones (PROC_THREAD_ATTRIBUTE_HANDLE_LIST).
    Only(&'a [u64]),
}

/// What a child is born into.
pub struct Family<'a> {
    pub parent: &'a Arc<Process>,
    pub handles: Inherited<'a>,
    /// It is to leave its parent's jobs (CREATE_BREAKAWAY_FROM_JOB).
    pub breakaway: bool,
    /// Jobs it joins besides (PROC_THREAD_ATTRIBUTE_JOB_LIST).
    pub jobs: &'a [Arc<job::JobHandle>],
}

/// Which console a child gets (see [`spawn_child`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConsoleChoice {
    /// Its parent's (a new one if the parent has none).
    Parent,
    /// One of its own (CREATE_NEW_CONSOLE, CREATE_NO_WINDOW).
    New,
    /// None (DETACHED_PROCESS).
    Detached,
}

/// Starts the Windows program at DOS path `path` for process `parent`
/// (OpCreateUserProcess), a child as `family` says.
/// With `std_from`, the creator and its standard handles (input, output,
/// error), the child gets them too, as Windows gives a console program its
/// parent's when CreateProcess is not told others: an inherited one keeps
/// its value, any other is copied into the child.
/// A console program is attached to a console as `console` says (a
/// program of another subsystem to none); with `new_group` it starts a
/// process group of its own, else it is in its parent's.
/// With `suspended` the child's first thread waits for NtResumeThread.
/// Returns the id of the console made for the child too (0 if none was).
#[allow(clippy::too_many_arguments)]
pub fn spawn_child(
    family: &Family,
    path: &str,
    mut params: params::Params,
    std_from: Option<(&Arc<Process>, [u64; 3])>,
    suspended: bool,
    console: ConsoleChoice,
    new_group: bool,
) -> Result<(Arc<Process>, Arc<Thread>, u64), NtStatus> {
    let image = image::get(path)?;
    let parent = family.parent;
    if let Some((creator, std)) = std_from {
        let all = matches!(family.handles, Inherited::All) && Arc::ptr_eq(creator, parent);
        params.copy_std = Some((creator.clone(), std, all));
    }
    params.parent = parent.pid;
    if params.class == 0 {
        params.class = class::inherited(parent.priority_class());
    }
    params.group = if new_group { 0 } else { parent.group.load(Ordering::Acquire) };
    let mut made = 0;
    params.console = if image.subsystem != image::SUBSYSTEM_CONSOLE || console == ConsoleChoice::Detached {
        None
    } else {
        match (console == ConsoleChoice::Parent).then(|| crate::wincon::of(parent)).flatten() {
            Some(c) => Some(c),
            None => {
                let title = if params.window_title.is_empty() { params.image_path.clone() } else { params.window_title.clone() };
                let c = crate::wincon::create(&title)?;
                made = c.id;
                Some(c)
            }
        }
    };
    create(image, Some(params), 0, !suspended, Some(family)).map(|(p, t)| (p, t, made))
}

/// Parameters for a program the kernel starts: its path as command line,
/// its directory as current directory, the default environment, whose
/// folder for temporary files is made if it is missing.
pub fn default_params(path: &str) -> params::Params {
    let dir = path.rfind('\\').map_or("", |i| &path[..=i]);
    let drive = path.chars().next().filter(|c| c.is_ascii_alphabetic() && path[1..].starts_with(':')).unwrap_or('C');
    params::make_system_dirs(drive);
    let quoted = if path.contains(' ') { alloc::format!("\"{path}\"") } else { String::from(path) };
    params::Params {
        image_path: params::utf16(path),
        command_line: params::utf16(&quoted),
        current_directory: params::utf16(if dir.is_empty() { "C:\\" } else { dir }),
        environment: params::default_environment(drive),
        show_window: 1,
        console: Some(crate::wincon::system()),
        class: class::NORMAL,
        ..Default::default()
    }
}

/// Creates a process for `image`. With `params` it is a Windows process:
/// ntdll is mapped, the PEB, process parameters and console handles are set
/// up and the first thread enters `ntdll!LdrInitializeThunk(entry, peb)`.
/// Without, it is a boot program entered at `entry(arg)`.
fn create(image: Arc<Image>, params: Option<params::Params>, arg: u64, run: bool, family: Option<&Family>) -> Result<(Arc<Process>, Arc<Thread>), NtStatus> {
    if PROCESSES.lock().len() >= MAX_PROCESSES {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let aspace = AddressSpace::new().ok_or(NO_MEMORY)?;
    aspace.map_image(&image)?;
    // ntdll's template stays alive in the image cache (system DLLs are
    // cached for the kernel's lifetime), so the process keeps no reference.
    let (thread_entry, exception_dispatcher, apc_dispatcher) = if params.is_some() {
        let ntdll = image::known_dll("ntdll.dll")?;
        aspace.map_image(&ntdll)?;
        let entry = ntdll.export("LdrInitializeThunk").ok_or(INVALID_IMAGE_FORMAT)?;
        // Optional: without it, an exception ends the process.
        let dispatcher = ntdll.export("KiUserExceptionDispatcher").unwrap_or(0);
        // Optional: without it, the process cannot be sent APCs.
        let apc = ntdll.export("KiUserApcDispatcher").unwrap_or(0);
        (entry, dispatcher, apc)
    } else {
        (0, 0, 0)
    };
    let (peb, _) = aspace.allocate(0, PAGE_SIZE, MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private)?;
    let p = Arc::new(Process {
        pid: sched::new_client_id(),
        name: String::from(image.name.rsplit('\\').next().unwrap_or(&image.name)),
        aspace,
        image: image.clone(),
        peb,
        thread_entry,
        exception_dispatcher,
        apc_dispatcher,
        handles: SpinLock::new(HandleTable::new()),
        threads: SpinLock::new(Vec::new()),
        live: AtomicUsize::new(0),
        exit_status: AtomicI32::new(STILL_ACTIVE),
        terminating: AtomicBool::new(false),
        exited: AtomicBool::new(false),
        exit_waiters: WaitQueue::new(),
        signal: dispatcher::DCell::new(dispatcher::Header::new(0)),
        ctrl_routine: AtomicU64::new(0),
        teb_lock: sched::Mutex::new(()),
        hard_error_mode: AtomicU32::new(params.as_ref().and_then(|pp| pp.error_mode).unwrap_or(params::HARD_ERROR_MODE)),
        priority: priority::Priority::new(params.as_ref().map_or(class::NORMAL, |pp| pp.class)),
        job: job::Membership::new(),
        io: SpinLock::new(Vec::new()),
        console: SpinLock::new(None),
        group: AtomicU64::new(0),
        parent: params.as_ref().map_or(0, |pp| pp.parent),
        created: crate::time::now_filetime(),
        exit_time: AtomicU64::new(0),
        dead_kernel: AtomicU64::new(0),
        dead_user: AtomicU64::new(0),
        dead_switches: AtomicU64::new(0),
        peak_threads: AtomicUsize::new(0),
    });
    // Its own group unless it joins its parent's; attached before it runs.
    let group = params.as_ref().map_or(0, |pp| pp.group);
    p.group.store(if group == 0 { p.pid } else { group }, Ordering::Release);
    if let Some(c) = params.as_ref().and_then(|pp| pp.console.as_ref()) {
        let _ = crate::wincon::attach(&p, c);
    }
    let fail = |p: &Arc<Process>, e: NtStatus| {
        PROCESSES.lock().retain(|x| !Arc::ptr_eq(x, p));
        p.terminating.store(true, Ordering::Release);
        finish_process(p, e);
        e
    };
    let only = match family.map(|f| &f.handles) {
        None | Some(Inherited::None) => None,
        Some(Inherited::All) => Some(None),
        Some(Inherited::Only(list)) => Some(Some(*list)),
    };
    if let Some((family, only)) = family.zip(only) {
        // Built under the parent's lock only; the child is not running yet.
        let table = family.parent.handles.lock().inherited(only);
        match table {
            Ok(t) => *p.handles.lock() = t,
            Err(e) => return Err(fail(&p, e)),
        }
    }
    if let Err(e) = setup_peb(&p, params) {
        return Err(fail(&p, e));
    }
    if let Some(f) = family
        && let Err(e) = job::join_as_child(&p, f.parent, f.breakaway, f.jobs)
    {
        return Err(fail(&p, e));
    }
    // Others find it from here on, when it is in its jobs; they may start
    // threads in it once it has its first one (NtCreateThreadEx).
    PROCESSES.lock().push(p.clone());
    {
        let mut all = ALL.lock();
        all.retain(|(_, w)| w.strong_count() > 0);
        all.push((p.pid, Arc::downgrade(&p)));
    }
    let (start, a1, a2) = if p.thread_entry != 0 { (p.thread_entry, image.entry, p.peb) } else { (image.entry, arg, 0) };
    match new_thread(&p, start, a1, a2, image.stack_reserve, run) {
        Ok(t) => Ok((p, t)),
        Err(e) => Err(fail(&p, e)),
    }
}

/// Fills the PEB; for a Windows process also writes the process
/// parameters, with console handles as the standard handles unless the
/// parameters give others.
fn setup_peb(p: &Arc<Process>, params: Option<params::Params>) -> Result<(), NtStatus> {
    use opos_winabi::peb as off;
    let mut b = [0u8; off::SIZE];
    let put32 = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let put64 = |b: &mut [u8], at: usize, v: u64| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    let image = &p.image;
    put64(&mut b, off::IMAGE_BASE_ADDRESS, image.base);
    if let Some(mut params) = params {
        let cpus = crate::percpu::online().count() as u32;
        put32(&mut b, off::NUMBER_OF_PROCESSORS, cpus);
        put64(&mut b, off::HEAP_SEGMENT_RESERVE, image.heap_reserve.max(0x10_0000));
        put64(&mut b, off::HEAP_SEGMENT_COMMIT, image.heap_commit.max(0x1000));
        put32(&mut b, off::MAXIMUM_NUMBER_OF_HEAPS, 16);
        put32(&mut b, off::OS_MAJOR_VERSION, off::OS_MAJOR);
        put32(&mut b, off::OS_MINOR_VERSION, off::OS_MINOR);
        b[off::OS_BUILD_NUMBER..off::OS_BUILD_NUMBER + 2].copy_from_slice(&off::OS_BUILD.to_le_bytes());
        put32(&mut b, off::OS_PLATFORM_ID, off::VER_PLATFORM_WIN32_NT);
        put32(&mut b, off::IMAGE_SUBSYSTEM, u32::from(image.subsystem));
        put32(&mut b, off::IMAGE_SUBSYSTEM_MAJOR_VERSION, u32::from(image.subsystem_version.0));
        put32(&mut b, off::IMAGE_SUBSYSTEM_MINOR_VERSION, u32::from(image.subsystem_version.1));
        put64(&mut b, off::ACTIVE_PROCESS_AFFINITY_MASK, if cpus >= 64 { u64::MAX } else { (1u64 << cpus) - 1 });
        put32(&mut b, off::SESSION_ID, 1);
        if let Some((parent, std, inherited)) = params.copy_std.take() {
            params.std_handles = parent_std_handles(p, &parent, std, inherited);
        }
        if params.std_handles == [0; 3] {
            params.std_handles = console_handles(p)?;
            params.console_handle = params.std_handles[0];
        }
        let block = params::write(&p.aspace, &params)?;
        put64(&mut b, off::PROCESS_PARAMETERS, block);
    }
    p.aspace.write_bytes(p.peb, &b)
}

/// The child `p`'s values for its parent's standard handles `std` (0
/// where the parent has none, or the copy fails).
fn parent_std_handles(p: &Arc<Process>, parent: &Arc<Process>, std: [u64; 3], inherited: bool) -> [u64; 3] {
    let mut out = [0u64; 3];
    for (i, &h) in std.iter().enumerate() {
        if h == 0 {
            continue;
        }
        let (object, flags) = {
            let t = parent.handles.lock();
            (t.get_with_access(h), t.flags(h).unwrap_or(0))
        };
        let Some((object, access)) = object else { continue };
        out[i] = if inherited && flags & handle::INHERIT != 0 {
            h
        } else {
            match p.handles.lock().insert_access(object, flags & handle::INHERIT, access) {
                Ok(v) => v,
                Err((_, o)) => {
                    drop(o);
                    0
                }
            }
        };
    }
    out
}

/// Standard input, output and error handles on the process's console
/// (none if it has none).
fn console_handles(p: &Arc<Process>) -> Result<[u64; 3], NtStatus> {
    let Some(console) = crate::wincon::of(p) else { return Ok([0; 3]) };
    let mut out = [0u64; 3];
    for (i, input) in [true, false, false].into_iter().enumerate() {
        let e = Arc::new(crate::wincon::Endpoint::new(console.clone(), input));
        let r = p.handles.lock().insert(handle::Object::Console(e));
        out[i] = r.map_err(|(s, o)| {
            drop(o);
            s
        })?;
    }
    Ok(out)
}

/// Creates a user thread in `p` that starts at `start(arg1, arg2)`.
pub fn create_thread(p: &Arc<Process>, start: u64, arg1: u64, arg2: u64, stack_size: u64) -> Result<Arc<Thread>, NtStatus> {
    new_thread(p, start, arg1, arg2, stack_size, true)
}

/// [`create_thread`], held until [`resume_thread`] unless `run`.
pub fn create_thread_with(p: &Arc<Process>, start: u64, arg1: u64, arg2: u64, stack_size: u64, run: bool) -> Result<Arc<Thread>, NtStatus> {
    new_thread(p, start, arg1, arg2, stack_size, run)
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
    let teb = match p.aspace.allocate(0, opos_winabi::teb::MAPPED as u64, MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private) {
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
        alerted: AtomicBool::new(false),
        alert_waiters: WaitQueue::new(),
        started: AtomicBool::new(run),
        suspend_count: AtomicU32::new(u32::from(!run)),
        resume_waiters: WaitQueue::new(),
        pending_context: SpinLock::new(None),
        notes: crate::syscall::ThreadNotes::new(),
        apcs: SpinLock::new(alloc::collections::VecDeque::new()),
        queue: crate::sync::SetOnce::new(),
        foreground_level: AtomicI8::new(priority::NO_LEVEL),
    };
    let index = p.thread_count();
    let Some(t) = sched::new_user_thread(&format!("{}#{}", p.name, index), p.base_priority(), user) else {
        release();
        return Err(NO_MEMORY);
    };
    // TEB fields that Windows code and our runtime read.
    use opos_winabi::teb as off;
    let mut tib = alloc::vec![0u8; off::DEALLOCATION_STACK + 8];
    let mut put = |at: usize, v: u64| tib[at..at + 8].copy_from_slice(&v.to_le_bytes());
    put(off::STACK_BASE, stack_top);
    put(off::STACK_LIMIT, stack_base + PAGE_SIZE); // above the guard page
    put(off::FIBER_DATA, off::NO_FIBER);
    put(off::SELF, teb);
    put(off::CLIENT_ID_PROCESS, p.pid);
    put(off::CLIENT_ID_THREAD, t.id);
    put(off::PEB, p.peb);
    put(off::DEALLOCATION_STACK, stack_base);
    // StaticUnicodeString: empty, over the TEB's own 261-character buffer.
    let max = (off::STATIC_UNICODE_BUFFER_LEN * 2) as u64;
    put(off::STATIC_UNICODE_STRING, max << 16);
    put(off::STATIC_UNICODE_STRING + 8, teb + off::STATIC_UNICODE_BUFFER as u64);
    tib[off::CURRENT_LOCALE..off::CURRENT_LOCALE + 4].copy_from_slice(&0x409u32.to_le_bytes());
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
        p.adopt(&t);
        threads.push(t.clone());
        let live = p.live.fetch_add(1, Ordering::AcqRel) + 1;
        p.peak_threads.fetch_max(live, Ordering::Relaxed);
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
    let user = |f: &mut dyn FnMut(&UserThread) -> bool| {
        let t = sched::current();
        f(t.user.as_ref().expect("start_user_thread on a kernel thread"))
    };
    let mut start = (0, 0, 0, 0);
    user(&mut |u| {
        start = u.start;
        true
    });
    let mut frame = syscall::user_frame(start.0, start.1, start.2, start.3);
    loop {
        on_return_to_user(&mut frame);
        if user(&mut context::enters) {
            syscall::enter_user(&frame)
        }
    }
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
        // APCs still queued never run, and no more can be queued (that
        // checks `kill` under the queue's lock).
        u.kill.store(true, Ordering::Release);
        let apcs = core::mem::take(&mut *u.apcs.lock());
        drop(apcs);
        sync::thread_ending(&t);
        // Its I/O requests are cancelled (those on files bound to a
        // completion port belong to no thread and go on).
        crate::io::thread_ending(&p, &t);
        // Its windows go, and messages sent to it are answered.
        crate::gui::thread_ending(&t);
        t.exit_time.store(crate::time::now_filetime(), Ordering::Relaxed);
        let last = {
            let mut threads = p.threads.lock();
            // Its time so far stays the process's (the little it runs
            // from here on is not counted).
            let (k, us) = t.times();
            p.dead_kernel.fetch_add(k, Ordering::Relaxed);
            p.dead_user.fetch_add(us, Ordering::Relaxed);
            p.dead_switches.fetch_add(t.switches.load(Ordering::Relaxed), Ordering::Relaxed);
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
            let _teb = p.teb_lock.lock();
            let _ = p.aspace.free(u.teb, 0, MEM_RELEASE);
        }
    }
    sched::exit_current();
}

/// A handle of `p` is gone and named `o`. With the last one of a file object
/// go the locks that the process has through it, though another process may
/// have the file object too.
pub fn handle_closed(p: &Process, o: handle::Object) {
    if let handle::Object::File(file) = &o
        && file.has_locks_of(p.pid)
        && !p.handles.lock().names_file(file)
    {
        file.drop_locks_of(p.pid);
    }
}

/// Releases everything a process owns once its last thread is gone.
fn finish_process(p: &Arc<Process>, status: NtStatus) {
    crate::io::process_ending(p);
    crate::gui::wm::process_ending(p.pid);
    crate::wincon::detach(p);
    crate::gpu::process_ending(p.pid as u32); // (pids are small)
    p.aspace.teardown();
    let handles = p.handles.lock().take_all();
    for o in handles.objects() {
        // (Another process may have the file object too.)
        if let handle::Object::File(file) = o {
            file.drop_locks_of(p.pid);
        }
    }
    drop(handles);
    PROCESSES.lock().retain(|x| !Arc::ptr_eq(x, p));
    p.exit_time.store(crate::time::now_filetime(), Ordering::Relaxed);
    // Logged before anyone waiting for the exit can run.
    kprintln!("process {} ({}) exited: {:#010x} {}", p.pid, p.name, status as u32, crate::ntstatus::name(status));
    p.exit_status.store(status, Ordering::Release);
    p.exited.store(true, Ordering::Release);
    job::left(p, status);
    p.exit_waiters.wake_all();
    dispatcher::signal(&dispatcher::Waitable::Process(p.clone()));
}

/// Asks a user thread to exit with `status` as soon as it can. The first
/// status a thread is killed with is the one it exits with.
pub fn kill_thread(t: &Arc<Thread>, status: NtStatus) {
    let Some(u) = t.user.as_ref() else { return };
    if !u.kill.load(Ordering::Acquire) {
        u.kill_status.store(status, Ordering::Release);
    }
    u.kill.store(true, Ordering::Release);
    // Termination resumes the thread: its suspend count is 0 from now on
    // (ResumeThread returns 0, as on Windows).
    u.suspend_count.fetch_and(!context::COUNT, Ordering::AcqRel);
    u.resume_waiters.wake_all();
    // Pairs with the fences in wait_timeout and start_user_thread: either
    // the thread sees the flag, or we see it blocked or on a CPU below.
    fence(Ordering::SeqCst);
    // A thread that never started (created suspended) starts now, only to
    // leave at once: otherwise it would never end.
    start_once(t);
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

/// NtTerminateProcess(NULL): ends every other thread of `p` with `status`
/// and waits until they have exited (signaled), as ExitProcess needs
/// before the DLLs are detached. Threads started meanwhile are ended too.
/// Gives up if the caller itself is killed (two threads exiting at once).
pub fn terminate_others(p: &Arc<Process>, status: NtStatus) {
    let me = sched::current();
    loop {
        let others: Vec<Arc<Thread>> = p.threads.lock().iter().filter(|t| !Arc::ptr_eq(t, &me)).cloned().collect();
        if others.is_empty() {
            return;
        }
        for t in &others {
            kill_thread(t, status);
        }
        for t in &others {
            if !t.join_interruptible(current_killed) {
                return;
            }
        }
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
/// thread asked to die does so here instead, and a suspended one sleeps
/// here until it is resumed (or killed). `frame` holds the registers it is
/// about to go on with.
pub fn on_return_to_user(frame: &mut InterruptFrame) {
    loop {
        let (killed, wanted) = {
            let t = sched::current();
            match t.user.as_ref() {
                Some(u) => (u.kill.load(Ordering::Acquire).then(|| u.kill_status.load(Ordering::Acquire)), u.suspend_count.load(Ordering::Acquire)),
                None => (None, 0),
            }
        };
        if let Some(status) = killed {
            exit_current_thread(status);
        }
        if wanted == 0 {
            sched::leave_to_user();
            return;
        }
        stop_or_change(frame);
    }
}

/// Sleeps until the running thread is neither suspended nor held, or is
/// killed; then it takes over the registers another thread gave it.
#[cold]
#[inline(never)]
fn stop_or_change(frame: &mut InterruptFrame) {
    let t = sched::current();
    let u = t.user.as_ref().expect("a kernel thread cannot be suspended");
    let may_go = || u.suspend_count.load(Ordering::Acquire) & !context::PENDING == 0;
    if may_go() {
        context::take_pending(u, frame);
    } else {
        u.resume_waiters.wait_timeout(may_go, None, current_killed);
    }
}

/// True if the running user thread has been asked to exit.
pub fn current_killed() -> bool {
    sched::current().user.as_ref().is_some_and(|u| u.kill.load(Ordering::Acquire))
}

// ------------------------------------------------------------- faults ----

/// A page fault from user mode.
pub fn user_page_fault(frame: &mut InterruptFrame, cr2: u64) {
    let Some(p) = current_process() else { return };
    // User code runs with interrupts on and holds no kernel lock, so the
    // fault may sleep to read a page of a mapped file.
    let mut io_status = None;
    let status = match p.aspace.handle_fault(cr2, frame.error_code, true) {
        Fault::Handled => return,
        Fault::AccessViolation => ACCESS_VIOLATION,
        Fault::StackOverflow => STACK_OVERFLOW,
        Fault::NoMemory => NO_MEMORY,
        Fault::InPageError(e) => {
            io_status = Some(e);
            IN_PAGE_ERROR
        }
    };
    drop(p);
    if status != NO_MEMORY {
        // ExceptionInformation: 0 read, 1 write, 8 execute; the address;
        // for an in-page error the status of the read.
        let kind = if frame.error_code & 16 != 0 {
            8
        } else {
            u64::from(frame.error_code & 2 != 0)
        };
        let rip = frame.rip;
        let delivered = match io_status {
            Some(e) => except::deliver(frame, status, rip, &[kind, cr2, e as u32 as u64]),
            None => except::deliver(frame, status, rip, &[kind, cr2]),
        };
        if delivered {
            return;
        }
    }
    kill_on_exception(frame, status, cr2);
}

/// Any other CPU exception from user mode: handed to the program's
/// exception handlers if it has ntdll, else the process ends.
pub fn user_exception(frame: &mut InterruptFrame) {
    let status = match frame.vector {
        0 => INTEGER_DIVIDE_BY_ZERO,
        1 => SINGLE_STEP,
        3 => BREAKPOINT,
        4 => INTEGER_OVERFLOW,
        5 => ARRAY_BOUNDS_EXCEEDED,
        6 | 7 => ILLEGAL_INSTRUCTION,
        13 => classify_gp(frame),
        16 => FLOAT_MULTIPLE_TRAPS,
        17 => DATATYPE_MISALIGNMENT,
        19 => simd_status(),
        _ => ACCESS_VIOLATION,
    };
    // __fastfail ends the process at once: no handler may run.
    if status != STACK_BUFFER_OVERRUN {
        let mut params: &[u64] = &[];
        let gp = [0u64, u64::MAX];
        match frame.vector {
            // int3 is a trap: report (and continue at) the int3 itself.
            // Windows gives it one parameter, BREAKPOINT_BREAK (0).
            3 => {
                frame.rip = frame.rip.wrapping_sub(1);
                params = &[0];
            }
            // A #GP access violation: the faulting address is unknown.
            13 if status == ACCESS_VIOLATION => params = &gp,
            // A single-step trap: the handlers see the trap flag clear, as
            // on Windows, so continuing does not step again.
            1 => frame.rflags &= !0x100,
            _ => {}
        }
        let address = frame.rip;
        if status == ASSERTION_FAILURE {
            // int 0x2c: continuing goes on after the instruction.
            frame.rip = frame.rip.wrapping_add(2);
        }
        if except::deliver(frame, status, address, params) {
            return;
        }
    }
    kill_on_exception(frame, status, 0);
}

/// The status of a SIMD floating-point exception, from the MXCSR flags.
fn simd_status() -> NtStatus {
    let mut mx = 0u32;
    // SAFETY: reads this CPU's MXCSR (the thread's own).
    unsafe { core::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mx, options(nostack, preserves_flags)) };
    let pending = mx & 0x3F & !(mx >> 7);
    match pending {
        0x01 => FLOAT_INVALID_OPERATION,
        0x02 => FLOAT_DENORMAL_OPERAND,
        0x04 => FLOAT_DIVIDE_BY_ZERO,
        0x08 => FLOAT_OVERFLOW,
        0x10 => FLOAT_UNDERFLOW,
        0x20 => FLOAT_INEXACT_RESULT,
        _ => FLOAT_MULTIPLE_TRAPS,
    }
}

/// A #GP from user mode: privileged instructions get their own status, the
/// rest (e.g. non-canonical addresses) are access violations. A software
/// interrupt that user mode may not raise reports its vector in the error
/// code: `int 0x29` is Windows's `__fastfail` (the process ends at once with
/// STATUS_STACK_BUFFER_OVERRUN), `int 0x2c` an assertion failure.
fn classify_gp(frame: &InterruptFrame) -> NtStatus {
    const IDT_REFERENCE: u64 = 2;
    match frame.error_code {
        e if e == (0x29 << 3) | IDT_REFERENCE => return STACK_BUFFER_OVERRUN,
        e if e == (0x2C << 3) | IDT_REFERENCE => return ASSERTION_FAILURE,
        _ => {}
    }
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

/// The live thread of `p` with id `tid`.
pub fn thread_of(p: &Process, tid: u64) -> Option<Arc<Thread>> {
    p.threads.lock().iter().find(|t| t.id == tid).cloned()
}

/// Live threads of `p`.
pub fn threads_of(p: &Process) -> Vec<Arc<Thread>> {
    p.threads.lock().clone()
}

/// Calls `f` with the (thread id, TEB address) of every live thread of `p`
/// while no TEB can be freed (`p.teb_lock`). The TEBs are in `p`'s address
/// space, which must be the current one.
pub fn with_tebs<R>(p: &Process, f: impl FnOnce(&[(u64, u64)]) -> R) -> R {
    let _g = p.teb_lock.lock();
    let tebs: Vec<(u64, u64)> = p.threads.lock().iter().filter_map(|t| t.user.as_ref().map(|u| (t.id, u.teb))).collect();
    f(&tebs)
}

/// Reserved user stack size per thread when the image does not say.
pub const DEFAULT_STACK: u64 = 1 << 20;
const _: () = assert!(DEFAULT_STACK >= aspace::GRANULARITY);
