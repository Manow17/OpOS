//! Multiprocessor support: starting the application processors (APs),
//! TLB shootdowns and stopping all CPUs on panic.
//!
//! AP start-up: the BSP copies a small trampoline below 1 MiB and sends
//! INIT then STARTUP IPIs. The AP begins in 16-bit real mode at that page,
//! loads a temporary GDT, enables PAE, long mode and paging in one step
//! (with temporary page tables that identity-map the low 2 MiB and share
//! the kernel half), far-jumps into 64-bit code and calls `opos_ap_entry`.

use crate::arch::{apic, cpu, gdt, idt, vectors};
use crate::mm::{HHDM, kstack, vmm};
use crate::percpu::{self, PerCpu};
use crate::sync::SpinLock;
use crate::{acpi, boot, sched, time, timer};
use alloc::boxed::Box;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use opos_bootinfo::MemoryKind;

global_asm!(
    r#"
    .pushsection .rodata.opos_trampoline, "a", @progbits
    .balign 16
    .global opos_trampoline_start
opos_trampoline_start:
    .code16
    cli
    cld
    movw %cs, %ax
    movw %ax, %ds
    lgdtl opos_tr_gdtr - opos_trampoline_start
    movl %cr4, %eax
    orl $0xA0, %eax                     # PAE | PGE
    movl %eax, %cr4
    movl opos_tr_cr3 - opos_trampoline_start, %eax
    movl %eax, %cr3
    movl $0xC0000080, %ecx              # IA32_EFER
    rdmsr
    orl opos_tr_efer - opos_trampoline_start, %eax
    wrmsr
    movl %cr0, %eax
    andl $0x9FFFFFFF, %eax              # caches on (clear CD, NW)
    orl $0x80010001, %eax               # PG | WP | PE
    movl %eax, %cr0
    .byte 0x66, 0xEA                    # ljmpl $0x08, $target (patched)
    .global opos_tr_jmp_target
opos_tr_jmp_target:
    .long 0
    .word 0x08

    .code64
    .global opos_tr_long
opos_tr_long:
    movw $0x10, %ax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    xorl %eax, %eax
    movw %ax, %fs
    movw %ax, %gs
    # Read the start-up data first, then claim it. The claim succeeds only
    # if the BSP prepared it for this processor's APIC ID and has not given
    # up on it, so a late AP can never run on another AP's stack.
    movq opos_tr_stack(%rip), %r8
    movq opos_tr_arg(%rip), %r9
    movq opos_tr_entry(%rip), %r10
    # APIC ID: x2APIC ID from CPUID leaf 0xB if implemented, else leaf 1.
    xorl %eax, %eax
    cpuid
    cmpl $0xB, %eax
    jb 1f
    movl $0xB, %eax
    xorl %ecx, %ecx
    cpuid
    testl %ebx, %ebx
    jz 1f
    movl %edx, %esi
    jmp 2f
1:
    movl $1, %eax
    cpuid
    shrl $24, %ebx
    movl %ebx, %esi
2:
    movl %esi, %eax
    movl $0xFFFFFFFF, %edx
    lock cmpxchgl %edx, opos_tr_owner(%rip)
    jne 3f
    movq %r8, %rsp
    movq %r9, %rdi
    pushq $0
    jmpq *%r10
3:
    cli
    hlt
    jmp 3b

    .balign 16
    .global opos_tr_gdt
opos_tr_gdt:
    .quad 0
    .quad 0x00AF9A000000FFFF
    .quad 0x00CF92000000FFFF
    .global opos_tr_gdtr
opos_tr_gdtr:
    .word 23
    .global opos_tr_gdt_base
opos_tr_gdt_base:
    .long 0
    .balign 8
    .global opos_tr_cr3
opos_tr_cr3:
    .long 0
    .global opos_tr_efer
opos_tr_efer:
    .long 0
    .global opos_tr_stack
opos_tr_stack:
    .quad 0
    .global opos_tr_arg
opos_tr_arg:
    .quad 0
    .global opos_tr_entry
opos_tr_entry:
    .quad 0
    .global opos_tr_owner
opos_tr_owner:
    .long 0xFFFFFFFE
    .global opos_trampoline_end
opos_trampoline_end:
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    static opos_trampoline_start: u8;
    static opos_trampoline_end: u8;
    static opos_tr_jmp_target: u8;
    static opos_tr_long: u8;
    static opos_tr_gdt: u8;
    static opos_tr_gdt_base: u8;
    static opos_tr_cr3: u8;
    static opos_tr_efer: u8;
    static opos_tr_stack: u8;
    static opos_tr_arg: u8;
    static opos_tr_entry: u8;
    static opos_tr_owner: u8;
}

/// `opos_tr_owner` values besides an APIC ID.
const OWNER_CLAIMED: u32 = 0xFFFF_FFFF;
const OWNER_NONE: u32 = 0xFFFF_FFFE;

const PAGE: u64 = 4096;

/// Finds `pages` contiguous usable pages in [4 KiB, 1 MiB). The frame
/// allocator never hands out memory below 1 MiB, so these are free.
fn find_low_pages(pages: u64) -> Option<u64> {
    let need = pages * PAGE;
    boot::data()
        .regions()
        .iter()
        .filter(|r| r.kind == MemoryKind::USABLE)
        .find_map(|r| {
            let start = r.base.max(PAGE).next_multiple_of(PAGE);
            let end = r.end().min(0x10_0000);
            (end >= start + need).then_some(start)
        })
}

#[allow(unused_unsafe)]
fn offset(sym: *const u8) -> u64 {
    // SAFETY: only symbol addresses are taken.
    sym as u64 - unsafe { &raw const opos_trampoline_start } as u64
}

/// Starts every enabled processor listed in the MADT. Returns how many
/// came online.
pub fn start_aps() -> usize {
    let Some(info) = acpi::info() else { return 0 };
    let bsp = apic::id();
    let targets: alloc::vec::Vec<u32> = info.cpu_apic_ids().iter().copied().filter(|&id| id != bsp).collect();
    if targets.is_empty() {
        return 0;
    }
    let Some(low) = find_low_pages(4) else {
        kwarn!("SMP: no free memory below 1 MiB for the start-up trampoline");
        return 0;
    };
    let (code, pml4, pdpt, pd) = (low, low + PAGE, low + 2 * PAGE, low + 3 * PAGE);
    #[allow(unused_unsafe)]
    // SAFETY: the pages are free RAM in the direct map; the kernel PML4 is valid.
    unsafe {
        let virt = |p: u64| (HHDM + p) as *mut u64;
        core::ptr::write_bytes(virt(pml4) as *mut u8, 0, 3 * PAGE as usize);
        virt(pml4).write(pdpt | 0b11);
        virt(pdpt).write(pd | 0b11);
        virt(pd).write(0b1000_0011); // 2 MiB identity page at 0
        let kernel = (HHDM + vmm::kernel_pml4()) as *const u64;
        for i in 256..512 {
            virt(pml4).add(i).write(kernel.add(i).read());
        }
        let start = &raw const opos_trampoline_start;
        let len = (&raw const opos_trampoline_end as u64 - start as u64) as usize;
        assert!(len <= PAGE as usize, "SMP trampoline larger than a page");
        core::ptr::copy_nonoverlapping(start, virt(code) as *mut u8, len);
        let patch32 = |sym: *const u8, value: u64| ((HHDM + code + offset(sym)) as *mut u32).write_unaligned(value as u32);
        patch32(&raw const opos_tr_jmp_target, code + offset(&raw const opos_tr_long));
        patch32(&raw const opos_tr_gdt_base, code + offset(&raw const opos_tr_gdt));
        patch32(&raw const opos_tr_cr3, pml4);
        let nxe = if cpu::features().nx { 1 << 11 } else { 0 };
        patch32(&raw const opos_tr_efer, (1 << 8) | nxe); // LME
    }

    // INIT every AP, wait the 10 ms the MP specification asks for once.
    for &id in &targets {
        apic::send_init(id);
    }
    time::busy_wait_us(10_000);

    let mut started = 0;
    for (n, &apic_id) in targets.iter().enumerate() {
        let index = n + 1;
        if index >= acpi::MAX_CPUS {
            kwarn!("SMP: more than {} CPUs; the rest stay off", acpi::MAX_CPUS);
            break;
        }
        if start_one(index, apic_id, code) {
            started += 1;
        } else {
            kwarn!("SMP: CPU {} (APIC ID {}) did not start", index, apic_id);
        }
    }
    // Any AP that starts even later finds no data for itself and parks.
    owner_slot(code).store(OWNER_NONE, Ordering::SeqCst);
    started
}

fn owner_slot(code: u64) -> &'static AtomicU32 {
    // SAFETY: the trampoline page stays reserved (below 1 MiB) forever.
    unsafe { &*((HHDM + code + offset(&raw const opos_tr_owner)) as *const AtomicU32) }
}

fn start_one(index: usize, apic_id: u32, code: u64) -> bool {
    let pc = percpu::create(index, apic_id);
    let (Some(stack), Some(ist0), Some(ist1), Some(ist2)) =
        (kstack::alloc(), kstack::alloc(), kstack::alloc(), kstack::alloc())
    else {
        return false;
    };
    let stack_top = stack.top();
    // SAFETY: the AP is not running yet, so nobody else touches these cells.
    unsafe {
        *pc.tables.get() = Box::leak(Box::new(gdt::CpuTables::new()));
        *pc.ist_stacks.get() = [Some(ist0), Some(ist1), Some(ist2)];
        *pc.boot_stack.get() = Some(stack);
        let field = |sym: *const u8| (HHDM + code + offset(sym)) as *mut u64;
        field(&raw const opos_tr_stack).write_unaligned(stack_top);
        field(&raw const opos_tr_arg).write_unaligned(pc as *const PerCpu as u64);
        field(&raw const opos_tr_entry).write_unaligned(opos_ap_entry as *const () as usize as u64);
    }
    // Publish the data for this APIC ID last.
    let owner = owner_slot(code);
    owner.store(apic_id, Ordering::SeqCst);
    let page = (code >> 12) as u8;
    apic::send_startup(apic_id, page);
    if wait_online(pc, 2_000) {
        return true;
    }
    apic::send_startup(apic_id, page);
    if wait_online(pc, 1_000_000) {
        return true;
    }
    // Give up on this AP, unless it already claimed its data (then it is
    // running on its own stack and only slow to finish).
    match owner.compare_exchange(apic_id, OWNER_NONE, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(_) => false,
        Err(OWNER_CLAIMED) => wait_online(pc, 5_000_000),
        Err(_) => false,
    }
}

fn wait_online(pc: &PerCpu, us: u64) -> bool {
    let end = cpu::rdtsc() + us * time::tsc_hz() / 1_000_000;
    while cpu::rdtsc() < end {
        if pc.online.load(Ordering::Acquire) {
            return true;
        }
        core::hint::spin_loop();
    }
    pc.online.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
extern "C" fn opos_ap_entry(pc: *const PerCpu) -> ! {
    // SAFETY: the BSP passes this CPU's leaked PerCpu block.
    let pc: &'static PerCpu = unsafe { &*pc };
    // SAFETY: the kernel page tables map everything this code touches.
    unsafe { cpu::write_cr3(vmm::kernel_pml4()) };
    // SAFETY: once per CPU, before any WC mapping is used here.
    unsafe {
        cpu::enable_protection_features();
        let ist = &*pc.ist_stacks.get();
        let tops = [0, 1, 2].map(|i| ist[i].as_ref().map_or(0, kstack::KernelStack::top));
        gdt::init_ap(*pc.tables.get(), tops);
    }
    idt::load();
    // Only now: loading the GDT reloads GS with the null selector, which
    // clears the GS base.
    percpu::install(pc);
    crate::arch::syscall::init_cpu();
    apic::init_local();
    timer::init_local();
    sched::init_ap(pc);
    pc.stats.online_tsc.store(cpu::rdtsc(), Ordering::Relaxed);
    pc.online.store(true, Ordering::Release);
    sched::idle_loop();
}

// ------------------------------------------------------------ shootdown ----

static SHOOTDOWN: SpinLock<()> = SpinLock::new(());
static SHOOTDOWN_ADDR: AtomicU64 = AtomicU64::new(0);
static SHOOTDOWN_ACKS: AtomicUsize = AtomicUsize::new(0);
static SHOOTDOWNS: AtomicU64 = AtomicU64::new(0);

/// Handles a pending shootdown request for this CPU, if any.
/// Shootdown "address" meaning: flush every non-global translation.
pub const FLUSH_ALL: u64 = u64::MAX;

fn flush_local(addr: u64) {
    if addr == FLUSH_ALL {
        // SAFETY: reloading CR3 with its own value only flushes the TLB.
        unsafe { cpu::write_cr3(cpu::read_cr3()) };
    } else {
        cpu::invlpg(addr);
    }
}

fn service_shootdown() {
    let me = percpu::this();
    if me.tlb_pending.swap(false, Ordering::AcqRel) {
        flush_local(SHOOTDOWN_ADDR.load(Ordering::Acquire));
        SHOOTDOWN_ACKS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn on_tlb_ipi() {
    service_shootdown();
}

/// Invalidates `addr` in every other online CPU's TLB and waits until all
/// of them have done so. Must not be called with spinlocks held.
pub fn tlb_shootdown(addr: u64) {
    tlb_shootdown_mask(addr, u64::MAX);
}

/// How long (in seconds) the others may take. Interrupts are never off for
/// long, but a virtual machine's host may leave a processor without time
/// for more than a second when it is busy.
const SHOOTDOWN_LIMIT: u64 = 10;

/// Where the CPU that was asked last by [`whereabouts`] was: its `rip`, once
/// it has answered.
static WHERE: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);

/// Called by a CPU that takes an NMI at `rip` while nobody panics.
pub fn on_nmi(rip: u64) {
    if ASKED.swap(false, Ordering::AcqRel) {
        WHERE.store(rip, Ordering::Release);
    }
}

/// Where the first CPU of `mask` is, whatever it does; None if it does not
/// even take an NMI (it gets no time).
fn whereabouts(mask: u64) -> Option<u64> {
    let p = percpu::online().find(|p| mask & (1 << p.index) != 0)?;
    WHERE.store(0, Ordering::Release);
    ASKED.store(true, Ordering::Release);
    apic::send_nmi(p.apic_id);
    let end = cpu::rdtsc() + time::us_to_ticks(100_000);
    while cpu::rdtsc() < end {
        let rip = WHERE.load(Ordering::Acquire);
        if rip != 0 {
            return Some(rip);
        }
        core::hint::spin_loop();
    }
    None
}

/// Like [`tlb_shootdown`], but only for the CPUs in `mask` (bit = CPU index)
/// plus the current one. `addr` may be [`FLUSH_ALL`].
pub fn tlb_shootdown_mask(addr: u64, mask: u64) {
    let irq = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    // The caller may have moved to another CPU since its own invlpg, so
    // flush wherever we run now; the IPIs cover every other CPU.
    flush_local(addr);
    let me = if percpu::ready() { percpu::this().index } else { 0 };
    let others_in_mask = percpu::ready() && percpu::online().any(|p| p.index != me && mask & (1 << p.index) != 0);
    if !others_in_mask {
        if irq {
            cpu::enable_interrupts();
        }
        return;
    }
    // Serve other CPUs' shootdowns while waiting, so two CPUs that start
    // one at the same time cannot deadlock.
    let guard = loop {
        if let Some(g) = SHOOTDOWN.try_lock() {
            break g;
        }
        service_shootdown();
        core::hint::spin_loop();
    };
    // No allocation on this path: it runs when memory may be exhausted.
    let me = percpu::this().index;
    // Taken once, so that the count and the requests agree while CPUs come
    // online.
    let targets = percpu::online().filter(|p| p.index != me && mask & (1 << p.index) != 0).fold(0u64, |m, p| m | 1 << p.index);
    let is_target = |p: &PerCpu| targets & (1 << p.index) != 0;
    SHOOTDOWN_ADDR.store(addr, Ordering::Release);
    SHOOTDOWN_ACKS.store(targets.count_ones() as usize, Ordering::Release);
    for p in percpu::online().filter(|p| is_target(p)) {
        p.tlb_pending.store(true, Ordering::Release);
        apic::send_ipi(p.apic_id, vectors::TLB_SHOOTDOWN);
    }
    let give_up = cpu::rdtsc() + SHOOTDOWN_LIMIT * time::tsc_hz();
    while SHOOTDOWN_ACKS.load(Ordering::Acquire) != 0 {
        if cpu::rdtsc() > give_up {
            let stuck = percpu::online()
                .filter(|p| is_target(p) && p.tlb_pending.load(Ordering::Relaxed))
                .fold(0u64, |m, p| m | 1 << p.index);
            match whereabouts(stuck) {
                Some(rip) => panic!("TLB shootdown of {addr:#x} timed out; CPUs (mask) {stuck:#x} did not respond, the first is at {rip:#x}"),
                None => panic!("TLB shootdown of {addr:#x} timed out; CPUs (mask) {stuck:#x} did not respond, the first not even to an NMI"),
            }
        }
        core::hint::spin_loop();
    }
    SHOOTDOWNS.fetch_add(1, Ordering::Relaxed);
    drop(guard);
    if irq {
        cpu::enable_interrupts();
    }
}

/// Makes every other online CPU take an interrupt, and waits until each
/// has (NtFlushProcessWriteBuffers: an interrupt drains a CPU's store
/// buffer). Must not be called with spinlocks held.
pub fn serialize_all_cpus() {
    // A shootdown of page 0, which is never mapped.
    tlb_shootdown(0);
}

pub fn shootdown_count() -> u64 {
    SHOOTDOWNS.load(Ordering::Relaxed)
}

static STOPPED: AtomicUsize = AtomicUsize::new(0);

/// Called by a CPU that halts because another CPU panicked.
pub fn note_stopped() {
    STOPPED.fetch_add(1, Ordering::AcqRel);
}

/// Stops every other online CPU (panic path) and waits up to `wait_us` for
/// them to halt. They halt in their NMI handler. Only CPUs that are fully
/// online get an NMI: one still starting up has no usable IDT yet.
pub fn stop_other_cpus(wait_us: u64) {
    if apic::mode() == apic::Mode::Disabled || !percpu::ready() {
        return;
    }
    let me = percpu::this().index;
    let mut asked = 0;
    for p in percpu::online().filter(|p| p.index != me) {
        apic::send_nmi(p.apic_id);
        asked += 1;
    }
    let end = cpu::rdtsc() + time::us_to_ticks(wait_us).max(1);
    while STOPPED.load(Ordering::Acquire) < asked && cpu::rdtsc() < end {
        core::hint::spin_loop();
    }
}
