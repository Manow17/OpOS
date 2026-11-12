//! Interrupt descriptor table, entry stubs and the common dispatcher.
//!
//! All 256 vectors get a 16-byte stub that pushes a uniform frame
//! (dummy error code when the CPU does not push one, then the vector number)
//! and jumps to `opos_isr_common`, which saves the general-purpose registers
//! and calls [`opos_interrupt_dispatch`].

use super::cpu;
use super::gdt::{self, DescriptorPointer, KERNEL_CS};
use crate::sync::RacyCell;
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

#[unsafe(no_mangle)]
extern "C" fn opos_interrupt_dispatch(frame: *mut InterruptFrame) {
    // SAFETY: the entry stub passes a pointer to the frame it just built.
    let frame = unsafe { &mut *frame };
    match frame.vector {
        3 => {
            BREAKPOINTS.fetch_add(1, Ordering::Relaxed);
        }
        13 | 14 => {
            let cr2 = if frame.vector == 14 { cpu::read_cr2() } else { 0 };
            if crate::probe::try_fixup(frame, cr2) {
                return;
            }
            fatal_exception(frame, cr2);
        }
        0..=31 => fatal_exception(frame, cpu::read_cr2()),
        _ => {
            // Every interrupt source is masked in Phase 0; count strays.
            UNEXPECTED_INTERRUPTS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn fatal_exception(frame: &InterruptFrame, cr2: u64) -> ! {
    let name = EXCEPTION_NAMES[frame.vector as usize];
    kprintln!(
        "\nCPU exception {} ({}), error code {:#x}\n  rip {:#018x}  cs {:#06x}  rflags {:#010x}\n  rsp {:#018x}  ss {:#06x}  cr2 {:#018x}\n  rax {:#018x}  rbx {:#018x}  rcx {:#018x}\n  rdx {:#018x}  rsi {:#018x}  rdi {:#018x}\n  rbp {:#018x}  r8  {:#018x}  r9  {:#018x}\n  r10 {:#018x}  r11 {:#018x}  r12 {:#018x}\n  r13 {:#018x}  r14 {:#018x}  r15 {:#018x}",
        frame.vector, name, frame.error_code, frame.rip, frame.cs, frame.rflags, frame.rsp, frame.ss, cr2,
        frame.rax, frame.rbx, frame.rcx, frame.rdx, frame.rsi, frame.rdi, frame.rbp, frame.r8, frame.r9,
        frame.r10, frame.r11, frame.r12, frame.r13, frame.r14, frame.r15
    );
    if frame.vector == 14 {
        let e = frame.error_code;
        kprintln!(
            "  page fault: {} {} in {} mode{}",
            if e & 1 != 0 { "protection violation on" } else { "non-present page on" },
            if e & 16 != 0 { "instruction fetch" } else if e & 2 != 0 { "write" } else { "read" },
            if e & 4 != 0 { "user" } else { "kernel" },
            if e & 8 != 0 { " (reserved bit set)" } else { "" }
        );
    }
    panic!("unhandled CPU exception: {}", name);
}
