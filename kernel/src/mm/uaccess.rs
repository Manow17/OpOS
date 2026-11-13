//! Copying data between the kernel and user memory.
//!
//! Every user pointer is range-checked (the whole buffer must lie below the
//! user limit, without wrapping). The copy itself is a single `rep movsb`
//! whose address the page-fault handler knows: a fault there first gets a
//! chance to be resolved normally (demand paging, copy-on-write); if the
//! address is really invalid, execution resumes at a fixup that reports the
//! failure. With SMAP the copy runs inside `stac`/`clac`.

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
    .global opos_copy_user_insn
opos_copy_user_insn:
    rep movsb
    xorl %eax, %eax
    ret
    .global opos_copy_user_fixup
opos_copy_user_fixup:
    movq %rcx, %rax
    ret
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    /// Copies `len` bytes; returns how many were NOT copied.
    fn opos_copy_user(dst: *mut u8, src: *const u8, len: usize) -> usize;
    static opos_copy_user_insn: u8;
    static opos_copy_user_fixup: u8;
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

/// True if the fault happened inside the user-copy instruction.
#[allow(unused_unsafe)]
pub fn is_copy_fault(frame: &InterruptFrame) -> bool {
    // SAFETY: only the symbol address is taken.
    frame.rip == unsafe { &raw const opos_copy_user_insn } as u64
}

/// Resumes a failed user copy at its fixup (reports the bytes left).
#[allow(unused_unsafe)]
pub fn apply_fixup(frame: &mut InterruptFrame) {
    // SAFETY: only the symbol address is taken.
    frame.rip = unsafe { &raw const opos_copy_user_fixup } as u64;
}
