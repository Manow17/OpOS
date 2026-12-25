//! Floating-point control: `_controlfp`, `_statusfp`, `_clearfp` and their
//! kin, on the SSE control and status register (MXCSR).
//!
//! Measured on Windows: on x64 these functions leave the x87 unit alone and
//! know nothing of its status; precision and infinity control are accepted
//! and ignored. Only `_control87` changes the mask of the denormal
//! exception. The exception flags stay as they are when the control word
//! does not change and are cleared when it does.

use crate::misc::invalid;
use crate::state::EINVAL;
use core::arch::asm;

/// The exceptions: `_EM_...` (and `_SW_...`), its flag in MXCSR. The mask
/// is seven bits above the flag.
const EXCEPTIONS: [(u32, u32); 6] = [
    (EM_INVALID, 0x01),
    (EM_DENORMAL, 0x02),
    (EM_ZERODIVIDE, 0x04),
    (EM_OVERFLOW, 0x08),
    (EM_UNDERFLOW, 0x10),
    (EM_INEXACT, 0x20),
];
const EM_INEXACT: u32 = 0x1;
const EM_UNDERFLOW: u32 = 0x2;
const EM_OVERFLOW: u32 = 0x4;
const EM_ZERODIVIDE: u32 = 0x8;
const EM_INVALID: u32 = 0x10;
const EM_DENORMAL: u32 = 0x8_0000;
/// How far above the flags the masks are in MXCSR.
const MASKS: u32 = 7;

/// `_MCW_RC`: `_RC_DOWN`, `_RC_UP` or both (`_RC_CHOP`), in the order of
/// MXCSR's two bits.
const MCW_RC: u32 = 0x300;
const RC_SHIFT: u32 = 5;
/// `_MCW_DN` and its values.
const MCW_DN: u32 = 0x0300_0000;
const DN_FLUSH: u32 = 0x0100_0000;
const DN_FLUSH_OPERANDS: u32 = 0x0200_0000;
const DN_FLUSH_RESULTS: u32 = 0x0300_0000;
/// `_MCW_PC` and `_MCW_IC`.
const IGNORED: u32 = 0x3_0000 | 0x4_0000;
/// All bits a control word can have.
const VALID: u32 = 0x8_001F | MCW_RC | MCW_DN | IGNORED;

/// MXCSR: operands that are denormal count as zero, results that would be
/// become zero, and the state of a new thread.
const DAZ: u32 = 0x40;
const FTZ: u32 = 0x8000;
const START: u32 = 0x1F80;

fn mxcsr() -> u32 {
    let mut v = 0u32;
    // SAFETY: stores the register to our variable.
    unsafe { asm!("stmxcsr [{}]", in(reg) &raw mut v, options(nostack, preserves_flags)) };
    v
}

fn set_mxcsr(v: u32) {
    // SAFETY: loads a value without reserved bits.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &raw const v, options(nostack, preserves_flags, readonly)) };
}

/// The `_EM_...` bits whose flag is set in `flags`.
fn exceptions(flags: u32) -> u32 {
    EXCEPTIONS.iter().filter(|&&(_, flag)| flags & flag != 0).fold(0, |all, &(bit, _)| all | bit)
}

/// The control word MXCSR `csr` stands for.
fn control(csr: u32) -> u32 {
    let denormals = match (csr & DAZ != 0, csr & FTZ != 0) {
        (false, false) => 0,
        (true, true) => DN_FLUSH,
        (true, false) => DN_FLUSH_OPERANDS,
        (false, true) => DN_FLUSH_RESULTS,
    };
    exceptions(csr >> MASKS) | (csr >> RC_SHIFT) & MCW_RC | denormals
}

/// MXCSR for control word `word`, without exception flags.
fn register(word: u32) -> u32 {
    let masks = EXCEPTIONS.iter().filter(|&&(bit, _)| word & bit != 0).fold(0, |all, &(_, flag)| all | flag << MASKS);
    let denormals = match word & MCW_DN {
        0 => 0,
        DN_FLUSH => DAZ | FTZ,
        DN_FLUSH_OPERANDS => DAZ,
        _ => FTZ,
    };
    masks | (word & MCW_RC) << RC_SHIFT | denormals
}

/// Replaces the bits `mask` of the control word by those of `new`; returns
/// the control word then.
#[unsafe(no_mangle)]
pub extern "C" fn _control87(new: u32, mask: u32) -> u32 {
    let old = control(mxcsr());
    let word = old & !mask | new & mask & !IGNORED & VALID;
    if word != old {
        set_mxcsr(register(word));
    }
    word
}

/// `_control87` that leaves the denormal exception's mask alone.
#[unsafe(no_mangle)]
pub extern "C" fn _controlfp(new: u32, mask: u32) -> u32 {
    _control87(new, mask & !EM_DENORMAL)
}

/// `_controlfp` that refuses bits no control word has.
///
/// # Safety
/// `now` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _controlfp_s(now: *mut u32, new: u32, mask: u32) -> i32 {
    let refused = new & mask & !VALID != 0;
    let word = if refused { control(mxcsr()) } else { _controlfp(new, mask) };
    if !now.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { *now = word };
    }
    if refused { invalid(EINVAL) } else { 0 }
}

/// `_controlfp` without a result.
#[unsafe(no_mangle)]
pub extern "C" fn _set_controlfp(new: u32, mask: u32) {
    _controlfp(new, mask);
}

/// The exceptions since the flags were last cleared.
#[unsafe(no_mangle)]
pub extern "C" fn _statusfp() -> u32 {
    exceptions(mxcsr())
}

/// `_statusfp` that clears the flags.
#[unsafe(no_mangle)]
pub extern "C" fn _clearfp() -> u32 {
    let csr = mxcsr();
    set_mxcsr(csr & !0x3F);
    exceptions(csr)
}

/// Back to the state a thread starts with.
#[unsafe(no_mangle)]
pub extern "C" fn _fpreset() {
    set_mxcsr(START);
}
