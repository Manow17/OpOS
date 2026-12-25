//! OpOS's bcryptprimitives.dll: ProcessPrng, where Rust's, Go's and
//! Chromium's programs get their random bytes.

#![no_std]

use core::arch::asm;
use opos_dllmem as _;
use opos_dllrt::syscall4;
use opos_winabi::sys::OP_GEN_RANDOM;

/// The most the kernel fills in one call.
const MOST: usize = 1 << 30;

/// FAST_FAIL_CRYPTO_LIBRARY.
const CRYPTO_LIBRARY: u32 = 22;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Fills the buffer from the kernel's generator and returns TRUE, always:
/// callers do not look. So a failure must not come back to them with bytes
/// that are not random; it ends the process, as on Windows.
///
/// # Safety
/// `to` takes `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessPrng(to: *mut u8, size: usize) -> i32 {
    let mut done = 0;
    while done < size {
        let part = (size - done).min(MOST);
        // SAFETY: a part of the caller's buffer.
        let status = unsafe { syscall4(OP_GEN_RANDOM, to.add(done) as usize, part, 0, 0) };
        if status != 0 {
            // SAFETY: ends the process.
            unsafe { asm!("int 0x29", in("ecx") CRYPTO_LIBRARY, options(noreturn)) };
        }
        done += part;
    }
    1
}
