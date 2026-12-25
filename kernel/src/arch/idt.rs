//! Interrupt descriptor table, entry stubs and the common dispatcher.
//!
//! All 256 vectors get a 16-byte stub that pushes a uniform frame
//! (dummy error code when the CPU does not push one, then the vector number)
//! and jumps to `opos_isr_common`, which saves the general-purpose registers
//! and calls [`opos_interrupt_dispatch`].

use super::gdt::{self, DescriptorPointer, KERNEL_CS};
use super::{apic, cpu, vectors};
use crate::sync::RacyCell;
use crate::{percpu, sched, smp, timer};
use core::arch::{asm, global_asm};
use core::mem::size_of;
use core::sync::atomic::{AtomicU64, Ordering};

global_asm!(
    r#"
    .pushsection .text.opos_isr, "ax", @progbits
    .balign 16
    .global opos_isr_stubs
opos_isr_stubs:
    .set opos_vec, 0
    .rept 256
        .balign 16
        .if (opos_vec == 8) | (opos_vec == 10) | (opos_vec == 11) | (opos_vec == 12) | (opos_vec == 13) | (opos_vec == 14) | (opos_vec == 17) | (opos_vec == 21) | (opos_vec == 29) | (opos_vec == 30)
        .else
            pushq $0
        .endif
        pushq $opos_vec
        jmp opos_isr_common
        .set opos_vec, opos_vec + 1
    .endr

    .balign 16
opos_isr_common:
    # Coming from user mode: switch GS to the per-CPU block. (CS of the
    # interrupted context sits above the vector, error code and RIP.)
    testb $3, 24(%rsp)
    jz 1f
    swapgs
1:
    # Interrupt delivery does not clear RFLAGS.AC. If the interrupted code
    # had it set (user mode can, and so does a user copy inside stac), clear
    # it so SMAP protects the handler too. iretq restores the saved flags.
    btl $18, 32(%rsp)
    jnc 3f
    pushfq
    btrl $18, (%rsp)
    popfq
3:
    pushq %rax
    pushq %rbx
    pushq %rcx
    pushq %rdx
    pushq %rsi
    pushq %rdi
    pushq %rbp
    pushq %r8
    pushq %r9
    pushq %r10
    pushq %r11
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    cld
    movq %rsp, %rdi
    call opos_interrupt_dispatch
    .global opos_isr_exit
opos_isr_exit:
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %r11
    popq %r10
    popq %r9
    popq %r8
    popq %rbp
    popq %rdi
    popq %rsi
    popq %rdx
    popq %rcx
    popq %rbx
    popq %rax
    addq $16, %rsp
    # Returning to user mode: give user mode its GS base back.
    testb $3, 8(%rsp)
    jz 2f
    swapgs
2:
    iretq
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    static opos_isr_stubs: u8;
}

/// Register state saved on interrupt entry (lowest address first).
#[repr(C)]
#[derive(Debug)]
pub struct InterruptFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl Entry {
    const MISSING: Self =
        Self { offset_low: 0, selector: 0, ist: 0, type_attr: 0, offset_mid: 0, offset_high: 0, reserved: 0 };

    fn interrupt_gate(handler: u64, ist: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector: KERNEL_CS,
            ist,
            type_attr: 0x8E, // present, DPL 0, 64-bit interrupt gate
            offset_mid: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C, align(16))]
struct Idt([Entry; 256]);

static IDT: RacyCell<Idt> = RacyCell::new(Idt([Entry::MISSING; 256]));

static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);
static NMIS: AtomicU64 = AtomicU64::new(0);
/// RFLAGS inside the handler of the last kernel-mode breakpoint (for the
/// self-test that checks AC is cleared on entry).
static HANDLER_RFLAGS: AtomicU64 = AtomicU64::new(0);

pub fn last_breakpoint_handler_rflags() -> u64 {
    HANDLER_RFLAGS.load(Ordering::Relaxed)
}
static UNEXPECTED_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    #[allow(unused_unsafe)]
    // SAFETY: only the address of the stub table is taken.
    let stubs = unsafe { &raw const opos_isr_stubs } as u64;
    // SAFETY: single-threaded early boot.
    let idt = unsafe { &mut *IDT.get() };
    for (vector, entry) in idt.0.iter_mut().enumerate() {
        let ist = match vector {
            2 => gdt::IST_NMI,
            8 => gdt::IST_DOUBLE_FAULT,
            18 => gdt::IST_MACHINE_CHECK,
            _ => 0,
        };
        *entry = Entry::interrupt_gate(stubs + vector as u64 * 16, ist);
        if vector == 3 {
            // `int3` must work from user mode (debuggers, __debugbreak), as on
            // Windows; every other software interrupt from ring 3 is a #GP.
            entry.type_attr = 0xEE;
        }
    }
    load();
}

/// Loads the shared IDT on the current CPU.
pub fn load() {
    let ptr = DescriptorPointer { limit: (size_of::<Idt>() - 1) as u16, base: IDT.get() as u64 };
    // SAFETY: the IDT is fully initialised and lives forever.
    unsafe { asm!("lidt [{}]", in(reg) &raw const ptr, options(readonly, nostack, preserves_flags)) };
}

pub fn breakpoint_count() -> u64 {
    BREAKPOINTS.load(Ordering::Relaxed)
}

/// NMIs that did not come from the panic path (hardware or firmware).
pub fn nmi_count() -> u64 {
    NMIS.load(Ordering::Relaxed)
}

pub fn unexpected_interrupt_count() -> u64 {
    UNEXPECTED_INTERRUPTS.load(Ordering::Relaxed)
}

const EXCEPTION_NAMES: [&str; 32] = [
    "divide error",
    "debug",
    "non-maskable interrupt",
    "breakpoint",
    "overflow",
    "bound range exceeded",
    "invalid opcode",
    "device not available",
    "double fault",
    "coprocessor segment overrun",
    "invalid TSS",
    "segment not present",
    "stack-segment fault",
    "general protection fault",
    "page fault",
    "reserved (15)",
    "x87 floating-point error",
    "alignment check",
    "machine check",
    "SIMD floating-point error",
    "virtualization exception",
    "control protection exception",
    "reserved (22)",
    "reserved (23)",
    "reserved (24)",
    "reserved (25)",
    "reserved (26)",
    "reserved (27)",
    "hypervisor injection exception",
    "VMM communication exception",
    "security exception",
    "reserved (31)",
];

const RFLAGS_IF: u64 = 1 << 9;

#[unsafe(no_mangle)]
extern "C" fn opos_interrupt_dispatch(frame: *mut InterruptFrame) {
    // SAFETY: the entry stub passes a pointer to the frame it just built.
    let frame = unsafe { &mut *frame };
    let vector = frame.vector;
    if vector == 2 {
        if crate::panic::is_panicking() {
            // Another CPU panicked and asked everyone to stop.
            smp::note_stopped();
            cpu::halt_forever();
        }
        // An NMI can arrive anywhere, including the instructions around
        // `swapgs` where GS still holds the user base, so it must not touch
        // per-CPU data. Nothing else is needed: OpOS only sends NMIs when it
        // panics or is about to, and a hardware NMI is counted and otherwise
        // ignored.
        NMIS.fetch_add(1, Ordering::Relaxed);
        smp::on_nmi(frame.rip);
        return;
    }
    let cpu = percpu::ready().then(percpu::this);
    let from_user = frame.cs & 3 == 3;
    if let Some(c) = cpu {
        c.stats.interrupts.fetch_add(1, Ordering::Relaxed);
        sched::end_idle(c);
        if from_user {
            sched::enter_from_user();
        }
    }
    match vector {
        14 if from_user => crate::proc::user_page_fault(frame, cpu::read_cr2()),
        // Double fault and machine check are never the program's fault.
        0..=31 if from_user && vector != 8 && vector != 18 => crate::proc::user_exception(frame),
        3 => {
            BREAKPOINTS.fetch_add(1, Ordering::Relaxed);
            HANDLER_RFLAGS.store(cpu::read_rflags(), Ordering::Relaxed);
        }
        13 | 14 => {
            let cr2 = if vector == 14 { cpu::read_cr2() } else { 0 };
            if crate::mm::uaccess::is_copy_fault(frame) {
                // A kernel copy from/to user memory: resolve demand paging
                // or copy-on-write if the address is legal, else report.
                // Code that ran with interrupts on holds no spinlock, so the
                // fault may sleep to read a page of a mapped file there.
                let can_sleep = frame.rflags & 0x200 != 0;
                let resolved = vector == 14
                    && crate::proc::current_process().is_some_and(|p| {
                        matches!(p.aspace.handle_fault(cr2, frame.error_code, can_sleep), crate::mm::aspace::Fault::Handled)
                    });
                if !resolved {
                    crate::mm::uaccess::apply_fixup(frame);
                }
                return;
            }
            if crate::probe::try_fixup(frame, cr2) {
                return;
            }
            fatal_exception(frame, cr2);
        }
        0..=31 => fatal_exception(frame, cpu::read_cr2()),
        v if v == u64::from(vectors::SPURIOUS) => {} // no EOI for spurious interrupts
        v => {
            let v = v as u8;
            match v {
                vectors::TIMER => timer::on_interrupt(),
                vectors::RESCHEDULE => {
                    if let Some(c) = cpu {
                        c.stats.ipis.fetch_add(1, Ordering::Relaxed);
                    }
                    sched::on_reschedule_ipi();
                }
                vectors::TLB_SHOOTDOWN => smp::on_tlb_ipi(),
                vectors::KEYBOARD | vectors::MOUSE => crate::drivers::ps2::on_interrupt(),
                vectors::SERIAL => crate::serial::on_interrupt(),
                vectors::APIC_ERROR => {
                    APIC_ERRORS.fetch_add(1, Ordering::Relaxed);
                }
                _ => {
                    if !crate::irq::dispatch(v) {
                        UNEXPECTED_INTERRUPTS.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            // Legacy-PIC vectors (0x20-0x2F) can only be spurious: the PIC
            // is masked and no APIC source uses them.
            if !(0x20..0x30).contains(&v) {
                apic::eoi();
            }
        }
    }
    // Preempt on the way out if the interrupted code was preemptible.
    if let Some(c) = cpu {
        if vector >= 32 && frame.rflags & RFLAGS_IF != 0 && c.sched.need_resched() {
            sched::schedule();
        }
        // Not on the IST stacks (double fault, machine check): those are
        // fatal anyway and must never block or switch threads.
        if from_user && vector != 8 && vector != 18 {
            crate::proc::on_return_to_user(frame);
        }
    }
}

static APIC_ERRORS: AtomicU64 = AtomicU64::new(0);

pub fn apic_error_count() -> u64 {
    APIC_ERRORS.load(Ordering::Relaxed)
}

/// Reports an unrecoverable exception. Everything goes into the panic
/// message, so it is printed only after the panic handler has stopped the
/// other CPUs and taken over the output locks (the exception may have hit
/// while this CPU held one of them).
fn fatal_exception(frame: &InterruptFrame, cr2: u64) -> ! {
    let name = EXCEPTION_NAMES[frame.vector as usize];
    let e = frame.error_code;
    let pf = if frame.vector == 14 {
        [
            "\n  page fault: ",
            if e & 1 != 0 { "protection violation on " } else { "non-present page on " },
            if e & 16 != 0 { "instruction fetch" } else if e & 2 != 0 { "write" } else { "read" },
            if e & 4 != 0 { " in user mode" } else { " in kernel mode" },
            if e & 8 != 0 { " (reserved bit set)" } else { "" },
        ]
    } else {
        [""; 5]
    };
    panic!(
        "CPU exception {} ({}), error code {:#x}\n  rip {:#018x}  cs {:#06x}  rflags {:#010x}\n  rsp {:#018x}  ss {:#06x}  cr2 {:#018x}\n  rax {:#018x}  rbx {:#018x}  rcx {:#018x}\n  rdx {:#018x}  rsi {:#018x}  rdi {:#018x}\n  rbp {:#018x}  r8  {:#018x}  r9  {:#018x}\n  r10 {:#018x}  r11 {:#018x}  r12 {:#018x}\n  r13 {:#018x}  r14 {:#018x}  r15 {:#018x}{}{}{}{}{}",
        frame.vector, name, e, frame.rip, frame.cs, frame.rflags, frame.rsp, frame.ss, cr2,
        frame.rax, frame.rbx, frame.rcx, frame.rdx, frame.rsi, frame.rdi, frame.rbp, frame.r8, frame.r9,
        frame.r10, frame.r11, frame.r12, frame.r13, frame.r14, frame.r15, pf[0], pf[1], pf[2], pf[3], pf[4]
    );
}
