//! Per-CPU data, reached through the GS base register (`gs:[0]` holds a
//! pointer to the current CPU's [`PerCpu`]).

use crate::acpi::MAX_CPUS;
use crate::arch::cpu;
use crate::arch::gdt::CpuTables;
use crate::mm::kstack::KernelStack;
use crate::sched::CpuSched;
use crate::sync::RacyCell;
use alloc::boxed::Box;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};


#[derive(Default)]
pub struct Stats {
    pub interrupts: AtomicU64,
    pub timer_interrupts: AtomicU64,
    pub ipis: AtomicU64,
    pub context_switches: AtomicU64,
    /// TSC ticks spent halted in the idle loop.
    pub idle_tsc: AtomicU64,
    /// TSC when the CPU last halted, or 0 while it is running.
    pub idle_since: AtomicU64,
    /// TSC when the CPU came online.
    pub online_tsc: AtomicU64,
    /// TSC ticks this CPU spent running user code (counted when a thread
    /// enters the kernel from user mode).
    pub user_tsc: AtomicU64,
    /// TSC when this CPU last went to user mode, 0 while it is in the
    /// kernel.
    pub user_since: AtomicU64,
}

impl Stats {
    /// User time so far, including a stretch in user mode still going on.
    pub fn user_ticks(&self) -> u64 {
        let done = self.user_tsc.load(Ordering::Relaxed);
        match self.user_since.load(Ordering::Relaxed) {
            0 => done,
            since => done + cpu::rdtsc().saturating_sub(since),
        }
    }

    /// Idle time so far, including a halt that is still in progress.
    pub fn idle_ticks(&self) -> u64 {
        let idle = self.idle_tsc.load(Ordering::Relaxed);
        match self.idle_since.load(Ordering::Relaxed) {
            0 => idle,
            since => idle + cpu::rdtsc().saturating_sub(since),
        }
    }
}

#[repr(C)]
pub struct PerCpu {
    /// Must stay the first field: `gs:[0]`.
    self_ptr: u64,
    /// `gs:[8]`: top of the running thread's kernel stack (syscall entry).
    syscall_kernel_rsp: AtomicU64,
    /// `gs:[16]`: scratch slot for the user stack pointer on syscall entry.
    syscall_user_rsp: AtomicU64,
    pub index: usize,
    pub apic_id: u32,
    pub online: AtomicBool,
    pub sched: CpuSched,
    pub stats: Stats,
    pub(crate) tlb_pending: AtomicBool,
    /// Descriptor tables and stacks owned by this CPU (APs only).
    pub(crate) tables: RacyCell<*mut CpuTables>,
    pub(crate) ist_stacks: RacyCell<[Option<KernelStack>; 3]>,
    pub(crate) boot_stack: RacyCell<Option<KernelStack>>,
}

// SAFETY: fields shared between CPUs are atomics or lock-protected; the
// RacyCell fields are only touched by the owning CPU (or during bring-up).
unsafe impl Sync for PerCpu {}
unsafe impl Send for PerCpu {}

static CPUS: [AtomicPtr<PerCpu>; MAX_CPUS] = [const { AtomicPtr::new(null_mut()) }; MAX_CPUS];
static COUNT: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);

/// Allocates the per-CPU block for CPU `index`.
pub fn create(index: usize, apic_id: u32) -> &'static PerCpu {
    assert!(index < MAX_CPUS);
    let p: &'static mut PerCpu = Box::leak(Box::new(PerCpu {
        self_ptr: 0,
        syscall_kernel_rsp: AtomicU64::new(0),
        syscall_user_rsp: AtomicU64::new(0),
        index,
        apic_id,
        online: AtomicBool::new(false),
        sched: CpuSched::new(),
        stats: Stats::default(),
        tlb_pending: AtomicBool::new(false),
        tables: RacyCell::new(null_mut()),
        ist_stacks: RacyCell::new([None, None, None]),
        boot_stack: RacyCell::new(None),
    }));
    p.self_ptr = p as *const PerCpu as u64;
    CPUS[index].store(p, Ordering::Release);
    COUNT.fetch_max(index + 1, Ordering::AcqRel);
    p
}

/// Points this CPU's GS base at `p`.
pub fn install(p: &'static PerCpu) {
    // SAFETY: IA32_GS_BASE exists on every x86-64 CPU.
    unsafe { cpu::wrmsr(cpu::MSR_GS_BASE, p as *const PerCpu as u64) };
    READY.store(true, Ordering::Release);
}

/// True once the boot CPU has installed its per-CPU block.
#[inline]
pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// The current CPU's block. Callers that keep using the result must have
/// interrupts disabled (or be pinned), or they may migrate to another CPU.
#[inline]
pub fn this() -> &'static PerCpu {
    let p: u64;
    // SAFETY: GS base points at this CPU's PerCpu, whose first field is a
    // pointer to itself.
    unsafe {
        core::arch::asm!("mov {}, qword ptr gs:[0]", out(reg) p, options(nostack, readonly, preserves_flags));
        &*(p as *const PerCpu)
    }
}

impl PerCpu {
    /// Makes `top` the stack used when this CPU enters the kernel from user
    /// mode (both the syscall entry and the TSS). Interrupts must be off.
    pub fn set_kernel_stack(&self, top: u64) {
        self.syscall_kernel_rsp.store(top, Ordering::Relaxed);
        // SAFETY: own CPU; `tables` is set before any user thread runs.
        unsafe {
            let t = *self.tables.get();
            if !t.is_null() {
                crate::arch::gdt::set_rsp0(t, top);
            }
        }
    }
}

pub fn get(index: usize) -> Option<&'static PerCpu> {
    let p = CPUS.get(index)?.load(Ordering::Acquire);
    // SAFETY: blocks are leaked and never freed.
    (!p.is_null()).then(|| unsafe { &*p })
}

pub fn all() -> impl Iterator<Item = &'static PerCpu> {
    (0..COUNT.load(Ordering::Acquire)).filter_map(get)
}

pub fn online() -> impl Iterator<Item = &'static PerCpu> {
    all().filter(|p| p.online.load(Ordering::Acquire))
}

pub fn online_count() -> usize {
    online().count()
}
