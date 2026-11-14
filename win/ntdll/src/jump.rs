//! `setjmp` and `longjmp` (exported as `_setjmp`, `_setjmpex` and
//! `longjmp`; the C runtimes forward theirs here).
//!
//! The jump buffer is the SDK's `_JUMP_BUFFER` (setjmp.h): the frame
//! `setjmp` was called from, the nonvolatile integer registers, rsp and rip
//! after the return, MXCSR, the x87 control word and XMM6-15. The compiler
//! passes the caller's establisher frame as `_setjmp`'s second argument.
//! `longjmp` with a frame unwinds to it (`RtlUnwind` with a STATUS_LONGJUMP
//! record whose argument is the buffer), so `__finally` blocks and C++
//! destructors in between run, and `RtlRestoreContext` then takes the
//! registers from the buffer; without a frame (0) it restores them
//! directly. `longjmp(buf, 0)` makes `setjmp` return 1, as on Windows.

use crate::unwinding::RtlUnwind;
use core::arch::naked_asm;
use opos_rtl::unwind::Context;
use opos_winabi::context as cx;
use opos_winabi::exception::{self as ex, Record};

const FRAME: usize = 0x00;
const RBX: usize = 0x08;
const RSP: usize = 0x10;
const RBP: usize = 0x18;
const RSI: usize = 0x20;
const RDI: usize = 0x28;
const R12: usize = 0x30;
const R13: usize = 0x38;
const R14: usize = 0x40;
const R15: usize = 0x48;
const RIP: usize = 0x50;
const MX_CSR: usize = 0x58;
const FP_CSR: usize = 0x5C;
const XMM6: usize = 0x60;

/// FXSAVE layout: the x87 control word and MXCSR.
const FX_CONTROL_WORD: usize = 0;
const FX_MX_CSR: usize = 24;

/// Saves the caller's registers in `buf` with `frame`; returns 0 (and,
/// after a `longjmp` to `buf`, the value passed to it).
///
/// # Safety
/// `buf` is a writable jump buffer (256 bytes).
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _setjmp(buf: *mut u8, frame: u64) -> i32 {
    naked_asm!(
        "mov [rcx + {frame}], rdx",
        "mov [rcx + {rbx}], rbx",
        "mov [rcx + {rbp}], rbp",
        "mov [rcx + {rsi}], rsi",
        "mov [rcx + {rdi}], rdi",
        "mov [rcx + {r12}], r12",
        "mov [rcx + {r13}], r13",
        "mov [rcx + {r14}], r14",
        "mov [rcx + {r15}], r15",
        "lea rdx, [rsp + 8]",
        "mov [rcx + {rsp}], rdx",
        "mov rdx, [rsp]",
        "mov [rcx + {rip}], rdx",
        "stmxcsr [rcx + {mxcsr}]",
        "fnstcw [rcx + {fpcsr}]",
        "movdqu [rcx + {xmm} + 0x00], xmm6",
        "movdqu [rcx + {xmm} + 0x10], xmm7",
        "movdqu [rcx + {xmm} + 0x20], xmm8",
        "movdqu [rcx + {xmm} + 0x30], xmm9",
        "movdqu [rcx + {xmm} + 0x40], xmm10",
        "movdqu [rcx + {xmm} + 0x50], xmm11",
        "movdqu [rcx + {xmm} + 0x60], xmm12",
        "movdqu [rcx + {xmm} + 0x70], xmm13",
        "movdqu [rcx + {xmm} + 0x80], xmm14",
        "movdqu [rcx + {xmm} + 0x90], xmm15",
        "xor eax, eax",
        "ret",
        frame = const FRAME,
        rbx = const RBX,
        rsp = const RSP,
        rbp = const RBP,
        rsi = const RSI,
        rdi = const RDI,
        r12 = const R12,
        r13 = const R13,
        r14 = const R14,
        r15 = const R15,
        rip = const RIP,
        mxcsr = const MX_CSR,
        fpcsr = const FP_CSR,
        xmm = const XMM6,
    )
}

/// The same as [`_setjmp`] (on x64 both unwind).
///
/// # Safety
/// As for [`_setjmp`].
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _setjmpex(buf: *mut u8, frame: u64) -> i32 {
    naked_asm!("jmp {}", sym _setjmp)
}

/// Loads the registers in `buf` and continues at its rip with eax =
/// `value`: a jump without unwinding.
///
/// # Safety
/// `buf` was filled by `_setjmp` and its frame is still live.
#[unsafe(naked)]
unsafe extern "C" fn jump(buf: *const u8, value: i32) -> ! {
    naked_asm!(
        "mov eax, edx",
        "mov rbx, [rcx + {rbx}]",
        "mov rbp, [rcx + {rbp}]",
        "mov rsi, [rcx + {rsi}]",
        "mov rdi, [rcx + {rdi}]",
        "mov r12, [rcx + {r12}]",
        "mov r13, [rcx + {r13}]",
        "mov r14, [rcx + {r14}]",
        "mov r15, [rcx + {r15}]",
        "ldmxcsr [rcx + {mxcsr}]",
        "fldcw [rcx + {fpcsr}]",
        "movdqu xmm6, [rcx + {xmm} + 0x00]",
        "movdqu xmm7, [rcx + {xmm} + 0x10]",
        "movdqu xmm8, [rcx + {xmm} + 0x20]",
        "movdqu xmm9, [rcx + {xmm} + 0x30]",
        "movdqu xmm10, [rcx + {xmm} + 0x40]",
        "movdqu xmm11, [rcx + {xmm} + 0x50]",
        "movdqu xmm12, [rcx + {xmm} + 0x60]",
        "movdqu xmm13, [rcx + {xmm} + 0x70]",
        "movdqu xmm14, [rcx + {xmm} + 0x80]",
        "movdqu xmm15, [rcx + {xmm} + 0x90]",
        "mov rsp, [rcx + {rsp}]",
        "jmp qword ptr [rcx + {rip}]",
        rbx = const RBX,
        rsp = const RSP,
        rbp = const RBP,
        rsi = const RSI,
        rdi = const RDI,
        r12 = const R12,
        r13 = const R13,
        r14 = const R14,
        r15 = const R15,
        rip = const RIP,
        mxcsr = const MX_CSR,
        fpcsr = const FP_CSR,
        xmm = const XMM6,
    )
}

fn u64_at(buf: *const u8, at: usize) -> u64 {
    // SAFETY: callers pass a jump buffer and an offset inside it.
    unsafe { (buf.add(at) as *const u64).read_unaligned() }
}

/// Returns to where `setjmp` filled `buf`, making it return `value` (1 for
/// 0), unwinding the frames in between if `setjmp` was given a frame.
///
/// # Safety
/// `buf` was filled by `_setjmp` in a function that has not returned since.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn longjmp(buf: *const u8, value: i32) -> ! {
    let value = if value == 0 { 1 } else { value };
    let frame = u64_at(buf, FRAME);
    if frame == 0 {
        // SAFETY: the caller's contract.
        unsafe { jump(buf, value) }
    }
    let mut r = Record::new(ex::STATUS_LONGJUMP, 0);
    r.number_parameters = 1;
    r.information[0] = buf as usize;
    // SAFETY: the caller's contract: the frame is on this thread's stack.
    unsafe { RtlUnwind(frame, u64_at(buf, RIP), &mut r, value as u32 as u64) };
    // RtlUnwind resumes the target frame; if it ever came back, there
    // would be nowhere to go.
    crate::except::end_process(ex::STATUS_INVALID_UNWIND_TARGET)
}

/// Replaces the registers of `c` with those saved in the jump buffer at
/// `buf` (for `RtlRestoreContext`); rax is left alone (it is `longjmp`'s
/// value).
///
/// # Safety
/// `buf` points to a jump buffer.
pub(crate) unsafe fn load(c: &mut Context, buf: usize) {
    let buf = buf as *const u8;
    for (at, from) in [
        (cx::RBX, RBX),
        (cx::RSP, RSP),
        (cx::RBP, RBP),
        (cx::RSI, RSI),
        (cx::RDI, RDI),
        (cx::R12, R12),
        (cx::R13, R13),
        (cx::R14, R14),
        (cx::R15, R15),
        (cx::RIP, RIP),
    ] {
        crate::except::put(c, at, u64_at(buf, from));
    }
    // SAFETY: inside the jump buffer.
    let (mx, fp, xmm) = unsafe {
        (
            (buf.add(MX_CSR) as *const [u8; 4]).read(),
            (buf.add(FP_CSR) as *const [u8; 2]).read(),
            (buf.add(XMM6) as *const [u8; 160]).read(),
        )
    };
    c[cx::MX_CSR..cx::MX_CSR + 4].copy_from_slice(&mx);
    c[cx::FLT_SAVE + FX_MX_CSR..cx::FLT_SAVE + FX_MX_CSR + 4].copy_from_slice(&mx);
    c[cx::FLT_SAVE + FX_CONTROL_WORD..cx::FLT_SAVE + FX_CONTROL_WORD + 2].copy_from_slice(&fp);
    c[cx::XMM0 + 6 * 16..cx::XMM0 + 16 * 16].copy_from_slice(&xmm);
}
