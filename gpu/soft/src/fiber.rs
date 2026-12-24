//! Changing stacks: how the bundles of a compute group wait for each other
//! on one thread.
//!
//! A stack that rests holds, from its lowest used address on, what a called
//! function must keep (Windows' x64 convention), the control word of SSE and
//! the thread block's three words about the stack, which the probes of large
//! frames and the exception handling read.

use core::arch::naked_asm;
use core::ops::Range;

/// Bytes `switch` puts below the return address: xmm6 to xmm15, MXCSR, the
/// thread block's words and eight registers.
const KEPT: usize = 0xB0 + (3 + 8) * 8;
/// MXCSR as a thread starts with it.
const MXCSR: u32 = 0x1F80;

/// Lets this stack rest, keeping its place in `*rests`, and goes on with the
/// one that rests at `next`.
///
/// # Safety
/// `next` was written by `switch` or comes from [`prepare`], has not been gone
/// on with since, and its stack is still there.
#[unsafe(naked)]
pub unsafe extern "C" fn switch(rests: *mut usize, next: usize) {
    naked_asm!(
        "push rbp",
        "push rbx",
        "push rdi",
        "push rsi",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "push qword ptr gs:[0x08]",   // the stack's upper end
        "push qword ptr gs:[0x10]",   // its lowest page in use
        "push qword ptr gs:[0x1478]", // its lowest page at all
        "sub rsp, 0xB0",
        "movaps [rsp + 0x00], xmm6",
        "movaps [rsp + 0x10], xmm7",
        "movaps [rsp + 0x20], xmm8",
        "movaps [rsp + 0x30], xmm9",
        "movaps [rsp + 0x40], xmm10",
        "movaps [rsp + 0x50], xmm11",
        "movaps [rsp + 0x60], xmm12",
        "movaps [rsp + 0x70], xmm13",
        "movaps [rsp + 0x80], xmm14",
        "movaps [rsp + 0x90], xmm15",
        "stmxcsr [rsp + 0xA0]",
        "mov [rcx], rsp",
        "mov rsp, rdx",
        "ldmxcsr [rsp + 0xA0]",
        "movaps xmm6, [rsp + 0x00]",
        "movaps xmm7, [rsp + 0x10]",
        "movaps xmm8, [rsp + 0x20]",
        "movaps xmm9, [rsp + 0x30]",
        "movaps xmm10, [rsp + 0x40]",
        "movaps xmm11, [rsp + 0x50]",
        "movaps xmm12, [rsp + 0x60]",
        "movaps xmm13, [rsp + 0x70]",
        "movaps xmm14, [rsp + 0x80]",
        "movaps xmm15, [rsp + 0x90]",
        "add rsp, 0xB0",
        "pop qword ptr gs:[0x1478]",
        "pop qword ptr gs:[0x10]",
        "pop qword ptr gs:[0x08]",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rsi",
        "pop rdi",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

/// Where a new stack begins: calls the function in r12 with rbx.
#[unsafe(naked)]
unsafe extern "C" fn begin() {
    naked_asm!("mov rcx, rbx", "call r12", "ud2")
}

/// Makes an empty stack rest so that `switch` to the result calls
/// `run(what)`, which must not return.
///
/// # Safety
/// `stack` is writable memory nobody else uses, its end a multiple of 16.
pub unsafe fn prepare(stack: Range<usize>, run: unsafe extern "C" fn(usize) -> !, what: usize) -> usize {
    // `begin` runs with rsp a multiple of 16 and the 32 bytes above it that a
    // called function may use.
    let back = stack.end - 64 - 8;
    let rests = back - KEPT;
    let words = rests as *mut u64;
    // The words behind the vectors, in the order `switch` takes them.
    let kept = [stack.start, stack.start, stack.end, 0, 0, 0, run as usize, 0, 0, what, 0, begin as *const () as usize];
    // SAFETY: inside the stack, which has at least a page.
    unsafe {
        words.write_bytes(0, KEPT / 8);
        (rests as *mut u8).add(0xA0).cast::<u32>().write(MXCSR);
        for (i, word) in kept.into_iter().enumerate() {
            words.add(0xB0 / 8 + i).write(word as u64);
        }
    }
    rests
}
