//! Fault-tolerant memory access.
//!
//! `read_u64` / `write_u64` touch memory with instructions whose addresses
//! are known to the page-fault handler. If one of them faults, the handler
//! resumes at `opos_probe_fixup`, which reports the failure instead of
//! crashing. Used for self-tests and backtraces now, and for copying from
//! user memory later.

use crate::arch::idt::InterruptFrame;
use core::arch::global_asm;
use core::sync::atomic::{AtomicU64, Ordering};

global_asm!(
    r#"
    .pushsection .text.opos_probe, "ax", @progbits
    .balign 16
    .global opos_probe_read_u64
opos_probe_read_u64:
    xorl %edx, %edx
    .global opos_probe_read_insn
opos_probe_read_insn:
    movq (%rdi), %rax
    ret

    .balign 16
    .global opos_probe_write_u64
opos_probe_write_u64:
    xorl %edx, %edx
    .global opos_probe_write_insn
opos_probe_write_insn:
    movq %rsi, (%rdi)
    xorl %eax, %eax
    ret

    .balign 16
    .global opos_probe_fixup
opos_probe_fixup:
    xorl %eax, %eax
    movl $1, %edx
    ret
    .popsection
"#,
    options(att_syntax)
);

#[repr(C)]
struct ProbeResult {
    value: u64,
    faulted: u64,
}

unsafe extern "C" {
    fn opos_probe_read_u64(addr: u64) -> ProbeResult;
    fn opos_probe_write_u64(addr: u64, value: u64) -> ProbeResult;
    static opos_probe_read_insn: u8;
    static opos_probe_write_insn: u8;
    static opos_probe_fixup: u8;
}

static LAST_FAULT_ADDRESS: AtomicU64 = AtomicU64::new(0);

/// Reads a u64; `Err(fault address)` if the access faulted.
pub fn read_u64(addr: u64) -> Result<u64, u64> {
    // SAFETY: faults inside the probe are recovered by `try_fixup`.
    let r = unsafe { opos_probe_read_u64(addr) };
    if r.faulted == 0 { Ok(r.value) } else { Err(LAST_FAULT_ADDRESS.load(Ordering::Relaxed)) }
}

/// Writes a u64; `Err(fault address)` if the access faulted.
///
/// # Safety
/// A successful write changes memory at `addr`.
pub unsafe fn write_u64(addr: u64, value: u64) -> Result<(), u64> {
    let r = unsafe { opos_probe_write_u64(addr, value) };
    if r.faulted == 0 { Ok(()) } else { Err(LAST_FAULT_ADDRESS.load(Ordering::Relaxed)) }
}

/// Called by the #PF/#GP handler. Returns true if the fault came from a
/// probe instruction and execution was redirected to the fixup.
#[allow(unused_unsafe)]
pub fn try_fixup(frame: &mut InterruptFrame, fault_addr: u64) -> bool {
    // SAFETY: only symbol addresses are taken.
    let (read, write, fixup) = unsafe {
        (
            &raw const opos_probe_read_insn as u64,
            &raw const opos_probe_write_insn as u64,
            &raw const opos_probe_fixup as u64,
        )
    };
    if frame.rip == read || frame.rip == write {
        LAST_FAULT_ADDRESS.store(fault_addr, Ordering::Relaxed);
        frame.rip = fixup;
        true
    } else {
        false
    }
}
