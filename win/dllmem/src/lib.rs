//! `memcpy`, `memmove`, `memset`, `memcmp`, `strlen` and `wcslen` for OpOS
//! system DLLs that
//! do not export them (the compiler calls these implicitly). They are
//! defined in assembly so that they stay private to the DLL. ntdll and the
//! C runtimes export their own instead and do not use this crate.
//!
//! [`no_unwinding`] defines the personality routine that nobody calls.
//!
//! [`ProcessHeap`] is the process heap as a DLL's `#[global_allocator]`.

#![no_std]

mod heap;

use core::arch::global_asm;

pub use heap::ProcessHeap;

global_asm!(
    ".globl memcpy",
    "memcpy:",
    "mov rax, rcx",
    "mov r9, rdi",
    "mov r10, rsi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "rep movsb",
    "mov rdi, r9",
    "mov rsi, r10",
    "ret",
    ".globl memmove",
    "memmove:",
    "mov rax, rcx",
    "mov r9, rdi",
    "mov r10, rsi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "cmp rdi, rsi",
    "jbe 3f",
    "lea r11, [rsi + rcx]",
    "cmp rdi, r11",
    "jae 3f",
    "lea rdi, [rdi + rcx - 1]",
    "lea rsi, [rsi + rcx - 1]",
    "std",
    "rep movsb",
    "cld",
    "jmp 4f",
    "3:",
    "rep movsb",
    "4:",
    "mov rdi, r9",
    "mov rsi, r10",
    "ret",
    ".globl memset",
    "memset:",
    "mov r9, rdi",
    "mov r10, rcx",
    "mov rdi, rcx",
    "movzx eax, dl",
    "mov rcx, r8",
    "rep stosb",
    "mov rdi, r9",
    "mov rax, r10",
    "ret",
    ".globl memcmp",
    "memcmp:",
    "xor eax, eax",
    "test r8, r8",
    "jz 6f",
    "5:",
    "movzx eax, byte ptr [rcx]",
    "movzx r9d, byte ptr [rdx]",
    "sub eax, r9d",
    "jnz 6f",
    "inc rcx",
    "inc rdx",
    "dec r8",
    "jnz 5b",
    "6:",
    "ret",
    ".globl strlen",
    "strlen:",
    "xor eax, eax",
    "7:",
    "cmp byte ptr [rcx + rax], 0",
    "je 8f",
    "inc rax",
    "jmp 7b",
    "8:",
    "ret",
    ".globl wcslen",
    "wcslen:",
    "xor eax, eax",
    "9:",
    "cmp word ptr [rcx + rax * 2], 0",
    "je 10f",
    "inc rax",
    "jmp 9b",
    "10:",
    "ret",
);

/// Defines `__CxxFrameHandler3`, the personality routine that the prebuilt
/// `alloc` and `compiler_builtins` name in their unwind data (they were
/// built for unwinding). A DLL that links them needs it once; it is built
/// with panic=abort, so nothing ever unwinds and it is never called.
///
/// In assembly because LLVM must not see it: it merges functions with the
/// same body, and crashes when one of them is the personality.
#[macro_export]
macro_rules! no_unwinding {
    () => {
        core::arch::global_asm!(".globl __CxxFrameHandler3", "__CxxFrameHandler3:", "ud2");
    };
}
