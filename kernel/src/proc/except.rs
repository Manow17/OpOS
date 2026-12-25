//! Structured exception handling: the kernel's half.
//!
//! When code in a process that has ntdll causes a CPU exception, the
//! kernel does not end the process. It writes what happened (an
//! EXCEPTION_RECORD) and the thread's registers (a CONTEXT) onto the
//! thread's stack, with a machine frame after them, and continues the
//! thread at `ntdll!KiUserExceptionDispatcher`, which looks for a handler.
//! Layout of that frame (`opos_winabi::exception`): CONTEXT at the new
//! stack pointer, EXCEPTION_RECORD at +0x4F0, machine frame at +0x590.
//!
//! `NtContinue` loads a CONTEXT back (after a handler fixed things up, or
//! to jump to an `__except` block), and `NtRaiseException` either starts
//! dispatch for a software exception or, as the "second chance" after no
//! handler took it, ends the process with the exception code.

use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess;
use crate::ntstatus::*;
use opos_winabi::{context as C, exception as E};

/// Set in `InterruptFrame::vector` by a system call that loaded a whole
/// context: the return to user mode then keeps every register (it uses
/// `iretq`, and the call's status does not overwrite RAX).
pub const CONTEXT_LOADED: u64 = 0xC0_7E;

pub(super) const USER_TOP: u64 = 0x0000_8000_0000_0000;
const RFLAGS_TF: u64 = 1 << 8;
const RFLAGS_DF: u64 = 1 << 10;
const RFLAGS_IF: u64 = 1 << 9;
/// Flags a context may set: CF, PF, AF, ZF, SF, TF, DF, OF, AC, ID.
const RFLAGS_USER: u64 = 0x0000_0CD5 | RFLAGS_TF | RFLAGS_DF | (1 << 18) | (1 << 21);

#[repr(C, align(16))]
struct FxArea([u8; 512]);

/// The current CPU's FPU/SSE state (it is the thread's: the kernel never
/// uses these registers).
fn fxsave() -> FxArea {
    let mut a = FxArea([0; 512]);
    // SAFETY: a 16-byte aligned 512-byte area.
    unsafe { core::arch::asm!("fxsave64 [{}]", in(reg) a.0.as_mut_ptr(), options(nostack, preserves_flags)) };
    a
}

/// The bits of MXCSR this CPU has.
pub(super) fn mxcsr_mask() -> u32 {
    match u32::from_le_bytes(fxsave().0[28..32].try_into().unwrap()) {
        0 => 0xFFBF,
        mask => mask,
    }
}

/// What a context's EFLAGS become in user mode.
pub(super) fn user_flags(flags: u32) -> u32 {
    (flags & RFLAGS_USER as u32) | RFLAGS_IF as u32
}

/// Loads `a` into the FPU/SSE registers, with MXCSR's reserved bits
/// cleared (they would fault).
fn fxrstor(a: &mut FxArea) {
    let mx = u32::from_le_bytes(a.0[24..28].try_into().unwrap()) & mxcsr_mask();
    a.0[24..28].copy_from_slice(&mx.to_le_bytes());
    // SAFETY: a sanitised FXSAVE image of the right size and alignment.
    unsafe { core::arch::asm!("fxrstor64 [{}]", in(reg) a.0.as_ptr(), options(nostack, preserves_flags)) };
}

fn put(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn get(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// The registers of `f`, the running thread's frame, as a CONTEXT.
pub fn context_of(f: &InterruptFrame) -> [u8; C::SIZE] {
    registers(f, &fxsave().0)
}

/// The registers of `f` and `fx` (an FXSAVE image) as a CONTEXT
/// (CONTEXT_FULL | CONTEXT_SEGMENTS).
pub(super) fn registers(f: &InterruptFrame, fx: &[u8; 512]) -> [u8; C::SIZE] {
    let mut c = [0u8; C::SIZE];
    c[C::CONTEXT_FLAGS..C::CONTEXT_FLAGS + 4].copy_from_slice(&(C::CONTEXT_FULL | C::CONTEXT_SEGMENTS).to_le_bytes());
    c[C::MX_CSR..C::MX_CSR + 4].copy_from_slice(&fx[24..28]);
    c[C::FLT_SAVE..C::FLT_SAVE + 512].copy_from_slice(fx);
    for (at, v) in [(C::SEG_CS, f.cs), (C::SEG_SS, f.ss), (C::SEG_DS, f.ss), (C::SEG_ES, f.ss), (C::SEG_FS, f.ss), (C::SEG_GS, f.ss)] {
        c[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    c[C::EFLAGS..C::EFLAGS + 4].copy_from_slice(&(f.rflags as u32).to_le_bytes());
    for (at, v) in [
        (C::RAX, f.rax),
        (C::RCX, f.rcx),
        (C::RDX, f.rdx),
        (C::RBX, f.rbx),
        (C::RSP, f.rsp),
        (C::RBP, f.rbp),
        (C::RSI, f.rsi),
        (C::RDI, f.rdi),
        (C::R8, f.r8),
        (C::R9, f.r9),
        (C::R10, f.r10),
        (C::R11, f.r11),
        (C::R12, f.r12),
        (C::R13, f.r13),
        (C::R14, f.r14),
        (C::R15, f.r15),
        (C::RIP, f.rip),
    ] {
        put(&mut c, at, v);
    }
    c
}

/// Writes the dispatcher frame for `record` and `context` below
/// `context`'s stack pointer and points `f` at the dispatcher. False if the
/// stack cannot take it (the caller then ends the process).
fn enter_dispatcher(f: &mut InterruptFrame, record: &[u8; E::SIZE], context: &[u8; C::SIZE]) -> bool {
    let Some(p) = super::current_process() else { return false };
    let dispatcher = p.exception_dispatcher;
    if dispatcher == 0 {
        return false;
    }
    let mut frame = [0u8; E::FRAME_SIZE];
    frame[E::FRAME_CONTEXT..E::FRAME_CONTEXT + C::SIZE].copy_from_slice(context);
    frame[E::FRAME_RECORD..E::FRAME_RECORD + E::SIZE].copy_from_slice(record);
    enter_user_frame(f, &mut frame, E::FRAME_MACHINE, context, dispatcher)
}

/// Writes `frame` below `context`'s stack pointer (16-byte aligned), with
/// the machine frame at `machine` filled in from `context`, and continues
/// `f` at `entry` with the stack pointer at the frame. False if the stack
/// cannot take it.
pub(super) fn enter_user_frame(f: &mut InterruptFrame, frame: &mut [u8], machine: usize, context: &[u8; C::SIZE], entry: u64) -> bool {
    let sp = get(context, C::RSP);
    let Some(base) = sp.checked_sub(frame.len() as u64).map(|b| b & !15) else { return false };
    if base < crate::mm::aspace::USER_BASE || sp > USER_TOP {
        return false;
    }
    // The machine frame: what the unwinder pops to get back to the code
    // the thread was running.
    let m = machine;
    put(frame, m, get(context, C::RIP));
    put(frame, m + 8, f.cs);
    put(frame, m + 16, u64::from(u32::from_le_bytes(context[C::EFLAGS..C::EFLAGS + 4].try_into().unwrap())));
    put(frame, m + 24, sp);
    put(frame, m + 32, f.ss);
    if uaccess::copy_to_user(base, frame).is_err() {
        return false;
    }
    f.rip = entry;
    f.rsp = base;
    f.rflags = (f.rflags & !(RFLAGS_TF | RFLAGS_DF)) | RFLAGS_IF;
    true
}

/// Starts exception dispatch in user mode for a CPU exception: `code` at
/// `address`, with up to two parameters. Returns false if the process has
/// no dispatcher or the frame cannot be written.
pub fn deliver(f: &mut InterruptFrame, code: NtStatus, address: u64, params: &[u64]) -> bool {
    let mut r = [0u8; E::SIZE];
    r[E::CODE..E::CODE + 4].copy_from_slice(&code.to_le_bytes());
    put(&mut r, E::ADDRESS, address);
    let n = params.len().min(E::MAXIMUM_PARAMETERS);
    r[E::NUMBER_PARAMETERS..E::NUMBER_PARAMETERS + 4].copy_from_slice(&(n as u32).to_le_bytes());
    for (i, &v) in params.iter().take(n).enumerate() {
        put(&mut r, E::INFORMATION + 8 * i, v);
    }
    let c = context_of(f);
    enter_dispatcher(f, &r, &c)
}

/// Loads user CONTEXT `c` into `f` (and the FPU), as NtContinue does.
pub fn load_context(f: &mut InterruptFrame, c: &[u8; C::SIZE]) -> Result<(), NtStatus> {
    let flags = u32::from_le_bytes(c[C::CONTEXT_FLAGS..C::CONTEXT_FLAGS + 4].try_into().unwrap());
    if flags & C::CONTEXT_AMD64 == 0 {
        return Err(INVALID_PARAMETER);
    }
    if flags & C::CONTEXT_CONTROL & 0xFF != 0 {
        let (rip, rsp) = (get(c, C::RIP), get(c, C::RSP));
        if rip >= USER_TOP || rsp >= USER_TOP {
            return Err(INVALID_PARAMETER);
        }
        f.rip = rip;
        f.rsp = rsp;
        let fl = u32::from_le_bytes(c[C::EFLAGS..C::EFLAGS + 4].try_into().unwrap());
        f.rflags = u64::from(user_flags(fl)) | 2;
    }
    if flags & C::CONTEXT_INTEGER & 0xFF != 0 {
        f.rax = get(c, C::RAX);
        f.rcx = get(c, C::RCX);
        f.rdx = get(c, C::RDX);
        f.rbx = get(c, C::RBX);
        f.rbp = get(c, C::RBP);
        f.rsi = get(c, C::RSI);
        f.rdi = get(c, C::RDI);
        f.r8 = get(c, C::R8);
        f.r9 = get(c, C::R9);
        f.r10 = get(c, C::R10);
        f.r11 = get(c, C::R11);
        f.r12 = get(c, C::R12);
        f.r13 = get(c, C::R13);
        f.r14 = get(c, C::R14);
        f.r15 = get(c, C::R15);
    }
    if flags & C::CONTEXT_FLOATING_POINT & 0xFF != 0 {
        let mut a = FxArea([0; 512]);
        a.0.copy_from_slice(&c[C::FLT_SAVE..C::FLT_SAVE + 512]);
        let mx = &c[C::MX_CSR..C::MX_CSR + 4];
        a.0[24..28].copy_from_slice(mx);
        fxrstor(&mut a);
    }
    f.vector = CONTEXT_LOADED;
    Ok(())
}

/// NtContinue(CONTEXT*, test alert).
pub fn nt_continue(f: &mut InterruptFrame, ctx: u64) -> Result<NtStatus, NtStatus> {
    let mut c = [0u8; C::SIZE];
    uaccess::copy_from_user(&mut c, ctx)?;
    load_context(f, &c)?;
    Ok(SUCCESS)
}

/// NtRaiseException(EXCEPTION_RECORD*, CONTEXT*, first chance).
pub fn nt_raise(f: &mut InterruptFrame, record: u64, ctx: u64, first_chance: bool) -> Result<NtStatus, NtStatus> {
    let mut r = [0u8; E::SIZE];
    uaccess::copy_from_user(&mut r, record)?;
    let code = i32::from_le_bytes(r[E::CODE..E::CODE + 4].try_into().unwrap());
    let p = super::current_process().ok_or(INVALID_PARAMETER)?;
    if !first_chance {
        // No handler took it: the process ends with the exception code,
        // as on Windows.
        kprintln!(
            "process {} ({}): unhandled exception {:#010x} {} at {:#x}",
            p.pid,
            p.name,
            code as u32,
            crate::ntstatus::name(code),
            get(&r, E::ADDRESS)
        );
        super::terminate(&p, code);
        return Ok(SUCCESS);
    }
    let mut c = [0u8; C::SIZE];
    uaccess::copy_from_user(&mut c, ctx)?;
    if !enter_dispatcher(f, &r, &c) {
        return Err(INVALID_PARAMETER);
    }
    f.vector = CONTEXT_LOADED;
    Ok(SUCCESS)
}
