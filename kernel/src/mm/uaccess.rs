//! Copying data between the kernel and user memory.
//!
//! Every user pointer is range-checked (the whole buffer must lie below the
//! user limit, without wrapping). The copy itself is a `rep movsq` for the
//! whole quadwords and a `rep movsb` for the rest, and a value of 8 bytes is
//! one `mov`; the page-fault handler knows the addresses of these
//! instructions: a fault there first gets a chance to be resolved normally
//! (demand paging, copy-on-write); if the address is really invalid,
//! execution resumes at a fixup that reports the failure. With SMAP the copy
//! runs inside `stac`/`clac`.
//!
//! Quadwords rather than bytes because under emulation (QEMU's TCG) each
//! step of a string instruction costs about the same whatever its width:
//! the 152-byte block of a message call took about 300 ns by bytes.

use super::aspace::USER_LIMIT;
use crate::arch::cpu;
use crate::arch::idt::InterruptFrame;
use crate::ntstatus::{ACCESS_VIOLATION, NtStatus};
use core::arch::{asm, global_asm};
use core::mem::{MaybeUninit, size_of};

global_asm!(
    r#"
    .pushsection .text.opos_uaccess, "ax", @progbits
    .balign 16
    .global opos_copy_user
opos_copy_user:
    movq %rdx, %rcx
    shrq $3, %rcx
    andl $7, %edx
    .global opos_copy_user_q
opos_copy_user_q:
    rep movsq
    movq %rdx, %rcx
    .global opos_copy_user_b
opos_copy_user_b:
    rep movsb
    xorl %eax, %eax
    ret
    .global opos_copy_user_fixup_q
opos_copy_user_fixup_q:
    leaq (%rdx,%rcx,8), %rax
    ret
    .global opos_copy_user_fixup_b
opos_copy_user_fixup_b:
    movq %rcx, %rax
    ret

    .balign 16
    .global opos_load_user_u64
opos_load_user_u64:
    xorl %edx, %edx
    .global opos_load_user_u64_insn
opos_load_user_u64_insn:
    movq (%rdi), %rax
    movq %rax, (%rsi)
    movl %edx, %eax
    ret
    .global opos_load_user_u64_fixup
opos_load_user_u64_fixup:
    movl $1, %eax
    ret
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    /// Copies `len` bytes; returns how many were NOT copied (0 if all were;
    /// after a fault the count may include up to 7 bytes that were).
    fn opos_copy_user(dst: *mut u8, src: *const u8, len: usize) -> usize;
    static opos_copy_user_q: u8;
    static opos_copy_user_b: u8;
    static opos_copy_user_fixup_q: u8;
    static opos_copy_user_fixup_b: u8;
    /// Stores the 8 bytes at user address `src` at `out`; returns 0, or 1
    /// if `src` could not be read.
    fn opos_load_user_u64(src: *const u64, out: *mut u64) -> u32;
    static opos_load_user_u64_insn: u8;
    static opos_load_user_u64_fixup: u8;
}

/// True if `[addr, addr + len)` lies entirely in user space.
pub fn range_ok(addr: u64, len: u64) -> bool {
    addr.checked_add(len).is_some_and(|end| end <= USER_LIMIT)
}

/// Runs `f` with SMAP temporarily lifted.
fn with_user_access<R>(f: impl FnOnce() -> R) -> R {
    let smap = cpu::features().smap;
    if smap {
        // SAFETY: STAC exists when SMAP is supported.
        unsafe { asm!("stac", options(nomem, nostack)) };
    }
    let r = f();
    if smap {
        // SAFETY: as above.
        unsafe { asm!("clac", options(nomem, nostack)) };
    }
    r
}

pub fn copy_from_user(dst: &mut [u8], src: u64) -> Result<(), NtStatus> {
    if !range_ok(src, dst.len() as u64) {
        return Err(ACCESS_VIOLATION);
    }
    // SAFETY: the destination is kernel memory we own; faults on the user
    // side are caught by the fixup.
    let left = with_user_access(|| unsafe { opos_copy_user(dst.as_mut_ptr(), src as *const u8, dst.len()) });
    if left == 0 { Ok(()) } else { Err(ACCESS_VIOLATION) }
}

pub fn copy_to_user(dst: u64, src: &[u8]) -> Result<(), NtStatus> {
    if !range_ok(dst, src.len() as u64) {
        return Err(ACCESS_VIOLATION);
    }
    // SAFETY: as above, in the other direction.
    let left = with_user_access(|| unsafe { opos_copy_user(dst as *mut u8, src.as_ptr(), src.len()) });
    if left == 0 { Ok(()) } else { Err(ACCESS_VIOLATION) }
}

/// Plain-old-data types that can be copied to and from user memory.
pub trait Pod: Copy {}
impl Pod for u8 {}
impl Pod for u16 {}
impl Pod for u32 {}
impl Pod for i32 {}
impl Pod for u64 {}
impl Pod for i64 {}

pub fn read<T: Pod>(addr: u64) -> Result<T, NtStatus> {
    if size_of::<T>() == 8 {
        // The common case (arguments, pointers): one load.
        if !range_ok(addr, 8) {
            return Err(ACCESS_VIOLATION);
        }
        let mut v = 0u64;
        // SAFETY: the out value is ours; a fault on the user address is
        // caught by the fixup.
        let failed = with_user_access(|| unsafe { opos_load_user_u64(addr as *const u64, &mut v) });
        if failed != 0 {
            return Err(ACCESS_VIOLATION);
        }
        // SAFETY: T is 8 bytes of plain data.
        return Ok(unsafe { core::mem::transmute_copy::<u64, T>(&v) });
    }
    let mut v = MaybeUninit::<T>::uninit();
    // SAFETY: the buffer is exactly size_of::<T>() bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, size_of::<T>()) };
    copy_from_user(bytes, addr)?;
    // SAFETY: fully initialised by the copy; T is plain data.
    Ok(unsafe { v.assume_init() })
}

pub fn write<T: Pod>(addr: u64, value: T) -> Result<(), NtStatus> {
    // SAFETY: viewing a plain-data value as bytes.
    let bytes = unsafe { core::slice::from_raw_parts(&raw const value as *const u8, size_of::<T>()) };
    copy_to_user(addr, bytes)
}

/// The user-access instructions and their fixups.
#[allow(unused_unsafe)]
fn fixups() -> [(u64, u64); 3] {
    // SAFETY: only the symbol addresses are taken.
    unsafe {
        [
            (&raw const opos_copy_user_q as u64, &raw const opos_copy_user_fixup_q as u64),
            (&raw const opos_copy_user_b as u64, &raw const opos_copy_user_fixup_b as u64),
            (&raw const opos_load_user_u64_insn as u64, &raw const opos_load_user_u64_fixup as u64),
        ]
    }
}

/// True if the fault happened inside a user-copy instruction.
pub fn is_copy_fault(frame: &InterruptFrame) -> bool {
    fixups().iter().any(|&(insn, _)| insn == frame.rip)
}

/// Resumes a failed user copy at its fixup (reports the bytes left).
pub fn apply_fixup(frame: &mut InterruptFrame) {
    if let Some(&(_, fix)) = fixups().iter().find(|&&(insn, _)| insn == frame.rip) {
        frame.rip = fix;
    }
}
