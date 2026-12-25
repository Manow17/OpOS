//! The `syscall` entry point and the way into user mode.
//!
//! On `syscall` the CPU loads the kernel CS/SS from STAR, jumps to LSTAR and
//! masks the flags in SFMASK (interrupts off). The entry code swaps GS to the
//! per-CPU block, switches to the current thread's kernel stack (`gs:[8]`),
//! and builds the same frame an interrupt would (vector 0x100), so system
//! calls, interrupts and the first entry to user mode share one exit path.
//!
//! The return uses `sysretq` only when the return address is a canonical
//! user address; anything else goes through `iretq`, which avoids the
//! well-known SYSRET #GP-in-ring-0 problem with non-canonical addresses.
//!
//! User code cannot reach compatibility mode (the GDT has no 32-bit user
//! code segment), so the CSTAR entry is unreachable. It still points at a
//! stub that returns STATUS_INVALID_SYSTEM_SERVICE without touching the
//! stack or GS, and SYSENTER is disabled (SYSENTER_CS = 0 makes it #GP).

use super::cpu;
use super::gdt::{KERNEL_CS, USER_CS32};
use super::idt::InterruptFrame;
use core::arch::global_asm;

const MSR_STAR: u32 = 0xC000_0081;
const MSR_LSTAR: u32 = 0xC000_0082;
const MSR_CSTAR: u32 = 0xC000_0083;
const MSR_SFMASK: u32 = 0xC000_0084;
const MSR_SYSENTER_CS: u32 = 0x174;
const MSR_SYSENTER_ESP: u32 = 0x175;
const MSR_SYSENTER_EIP: u32 = 0x176;
const EFER_SCE: u64 = 1;

global_asm!(
    r#"
    .pushsection .text.opos_syscall, "ax", @progbits
    .balign 16
    .global opos_syscall_entry
opos_syscall_entry:
    swapgs
    movq %rsp, %gs:16
    movq %gs:8, %rsp
    pushq $0x23
    pushq %gs:16
    pushq %r11
    pushq $0x2B
    pushq %rcx
    pushq $0
    pushq $0x100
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
    # Interrupts stay off until the dispatcher has charged the time spent
    # in user mode (it enables them).
    call opos_syscall_dispatch
    cli
    # A call that loaded a whole context returns with iretq, which keeps
    # RCX and R11 (sysretq would overwrite them).
    cmpq $0x100, 120(%rsp)
    jne opos_isr_exit
    # Fast path only for a canonical user return address (< 2^47).
    movq 136(%rsp), %rcx
    movq %rcx, %r11
    shrq $47, %r11
    jnz opos_isr_exit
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
    movq (%rsp), %rcx
    movq 16(%rsp), %r11
    movq 24(%rsp), %rsp
    swapgs
    sysretq

    # Compatibility-mode `syscall` (unreachable, see above): fail it at once.
    .balign 16
    .global opos_syscall_compat
opos_syscall_compat:
    movl $0xC000001C, %eax
    sysretl

    .balign 16
    .global opos_enter_user
opos_enter_user:
    cli
    movq %rdi, %rsp
    jmp opos_isr_exit
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    fn opos_syscall_entry();
    fn opos_syscall_compat();
    fn opos_enter_user(frame: *const InterruptFrame) -> !;
}

/// Programs this CPU's syscall MSRs.
pub fn init_cpu() {
    // STAR[47:32]: kernel CS (SS = +8). STAR[63:48]: base for SYSRET, which
    // loads SS = base + 8 and CS = base + 16 (user data 0x20, user code 0x28).
    let star = (u64::from(USER_CS32 & !3) << 48) | (u64::from(KERNEL_CS) << 32);
    // SAFETY: architectural MSRs on every x86-64 CPU.
    unsafe {
        cpu::wrmsr(cpu::MSR_EFER, cpu::rdmsr(cpu::MSR_EFER) | EFER_SCE);
        cpu::wrmsr(MSR_STAR, star);
        cpu::wrmsr(MSR_LSTAR, opos_syscall_entry as *const () as u64);
        cpu::wrmsr(MSR_CSTAR, opos_syscall_compat as *const () as u64);
        cpu::wrmsr(MSR_SYSENTER_CS, 0);
        cpu::wrmsr(MSR_SYSENTER_ESP, 0);
        cpu::wrmsr(MSR_SYSENTER_EIP, 0);
        // Mask IF, TF, DF, AC and NT on entry.
        cpu::wrmsr(MSR_SFMASK, (1 << 9) | (1 << 8) | (1 << 10) | (1 << 18) | (1 << 14));
    }
}

/// The registers a thread starts with: user code at `rip` with stack `rsp`
/// and the first two Windows x64 arguments in rcx/rdx.
pub fn user_frame(rip: u64, rsp: u64, arg1: u64, arg2: u64) -> InterruptFrame {
    InterruptFrame {
        r15: 0,
        r14: 0,
        r13: 0,
        r12: 0,
        r11: 0,
        r10: 0,
        r9: 0,
        r8: 0,
        rbp: 0,
        rdi: 0,
        rsi: 0,
        rdx: arg2,
        rcx: arg1,
        rbx: 0,
        rax: 0,
        vector: 0,
        error_code: 0,
        rip,
        cs: u64::from(super::gdt::USER_CS),
        rflags: 0x202,
        rsp,
        ss: u64::from(super::gdt::USER_DS),
    }
}

/// Starts executing user code with the registers of `frame`, which is one of
/// [`user_frame`]. The caller must have set up the user GS base
/// (KERNEL_GS_BASE) and the FPU state.
pub fn enter_user(frame: &InterruptFrame) -> ! {
    // SAFETY: the frame describes a valid ring-3 context.
    unsafe { opos_enter_user(frame) }
}

/// (LSTAR, CSTAR, SYSENTER_CS) of this CPU, for the self-tests.
pub fn entry_msrs() -> (u64, u64, u64) {
    // SAFETY: architectural MSRs.
    unsafe { (cpu::rdmsr(MSR_LSTAR), cpu::rdmsr(MSR_CSTAR), cpu::rdmsr(MSR_SYSENTER_CS)) }
}

/// Address of the compatibility-mode stub.
pub fn compat_entry() -> u64 {
    opos_syscall_compat as *const () as u64
}
