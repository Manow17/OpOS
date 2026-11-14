//! User APCs: `KiUserApcDispatcher`, where the kernel continues a thread to
//! run an APC (see the kernel's `proc::apc`).
//!
//! The kernel writes the thread's registers (a CONTEXT) and a machine frame
//! below its stack pointer (`opos_winabi::apc`) and puts the APC in the
//! CONTEXT's home area: P1Home..P3Home the arguments, P4Home the routine.
//! The dispatcher calls `routine(argument 1, argument 2, argument 3,
//! context)` and then `NtContinue(context, TRUE)`, which runs the next
//! queued APC the same way or, when none is left, returns the thread to
//! the system call it was in (an alertable wait, which then returns
//! STATUS_USER_APC).
//!
//! As on Windows, the unwind information describes the kernel's frame: the
//! nonvolatile registers are in the CONTEXT and a machine frame follows it,
//! so a stack walk from inside an APC routine (an exception raised there,
//! for one) goes on into the code that was waiting.

use crate::except::raise_status;
use crate::nt::NtContinue;
use core::arch::global_asm;
use opos_winabi::apc as A;
use opos_winabi::context as cx;

/// The APC dispatcher's `NtContinue` failed (the CONTEXT on the stack was
/// damaged by the routine).
extern "system" fn continue_failed(status: i32) -> ! {
    raise_status(status)
}

// The CONTEXT's first 0x20 bytes (P1Home..P4Home), read before the call,
// are the call's home area. `continue_failed` does not return; the `int3`
// after it keeps the return address from looking like an epilogue.
global_asm!(
    ".text",
    ".globl KiUserApcDispatcher",
    ".def KiUserApcDispatcher; .scl 2; .type 32; .endef",
    ".seh_proc KiUserApcDispatcher",
    "KiUserApcDispatcher:",
    ".seh_pushframe",
    ".seh_stackalloc {machine}",
    ".seh_savereg rbx, {rbx}",
    ".seh_savereg rbp, {rbp}",
    ".seh_savereg rsi, {rsi}",
    ".seh_savereg rdi, {rdi}",
    ".seh_savereg r12, {r12}",
    ".seh_savereg r13, {r13}",
    ".seh_savereg r14, {r14}",
    ".seh_savereg r15, {r15}",
    ".seh_savexmm xmm6, {xmm} + 6 * 16",
    ".seh_savexmm xmm7, {xmm} + 7 * 16",
    ".seh_savexmm xmm8, {xmm} + 8 * 16",
    ".seh_savexmm xmm9, {xmm} + 9 * 16",
    ".seh_savexmm xmm10, {xmm} + 10 * 16",
    ".seh_savexmm xmm11, {xmm} + 11 * 16",
    ".seh_savexmm xmm12, {xmm} + 12 * 16",
    ".seh_savexmm xmm13, {xmm} + 13 * 16",
    ".seh_savexmm xmm14, {xmm} + 14 * 16",
    ".seh_savexmm xmm15, {xmm} + 15 * 16",
    ".seh_endprologue",
    "mov rcx, [rsp + {a1}]",
    "mov rdx, [rsp + {a2}]",
    "mov r8, [rsp + {a3}]",
    "mov rax, [rsp + {routine}]",
    "mov r9, rsp",
    "call rax",
    "mov rcx, rsp",
    "mov edx, 1",
    "call {cont}",
    "mov ecx, eax",
    "call {failed}",
    "int3",
    ".seh_endproc",
    machine = const A::FRAME_MACHINE,
    a1 = const A::FRAME_CONTEXT + cx::P1_HOME + A::ARGUMENT_1,
    a2 = const A::FRAME_CONTEXT + cx::P1_HOME + A::ARGUMENT_2,
    a3 = const A::FRAME_CONTEXT + cx::P1_HOME + A::ARGUMENT_3,
    routine = const A::FRAME_CONTEXT + cx::P1_HOME + A::ROUTINE,
    rbx = const cx::RBX,
    rbp = const cx::RBP,
    rsi = const cx::RSI,
    rdi = const cx::RDI,
    r12 = const cx::R12,
    r13 = const cx::R13,
    r14 = const cx::R14,
    r15 = const cx::R15,
    xmm = const cx::XMM0,
    cont = sym NtContinue,
    failed = sym continue_failed,
);

// The CONTEXT is where the stack pointer points.
const _: () = assert!(A::FRAME_CONTEXT == 0);
