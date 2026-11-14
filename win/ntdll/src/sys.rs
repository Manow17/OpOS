//! Calls into the OpOS kernel.
//!
//! ntdll uses OpOS's argument-block convention: the service number (with
//! [`ARGS_IN_BLOCK`] set) goes in `eax`, a pointer to the arguments in
//! `rdx` and their count in `r8`. The kernel copies the block, so callers
//! need no particular stack layout. The exported NT functions of ntdll
//! (in `nt.rs`) are ordinary Rust functions built on [`call`].

use opos_winabi::sys::ARGS_IN_BLOCK;

/// Calls kernel service `number` with `args`; returns its NTSTATUS.
///
/// # Safety
/// The arguments must be valid for the service (pointers it writes through
/// must point at writable memory of the right size).
#[inline]
pub unsafe fn call(number: u32, args: &[usize]) -> i32 {
    let status: u64;
    // SAFETY: the kernel's documented entry; it only reads `args` and the
    // memory the arguments describe. `syscall` clobbers rcx and r11.
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") u64::from(number | ARGS_IN_BLOCK) => status,
            in("rdx") args.as_ptr(),
            in("r8") args.len(),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    status as i32
}
