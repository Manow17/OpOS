//! `BCryptGenRandom`: bytes from the kernel's ChaCha20 generator
//! (`OpGenRandom`).
//!
//! * With BCRYPT_USE_SYSTEM_PREFERRED_RNG and no handle, with a handle of
//!   the algorithm "RNG", or with its pseudo-handle.
//!   BCRYPT_RNG_USE_ENTROPY_IN_BUFFER is accepted and ignored, as Windows 8
//!   and later ignore it.
//! * Errors as measured on Windows (`win/tests/c/bcryptrng.c`): no handle
//!   without the preferred flag, or another algorithm's, is
//!   STATUS_INVALID_HANDLE; a handle with it, no buffer (even for 0 bytes)
//!   or other flags STATUS_INVALID_PARAMETER.

use crate::code;
use crate::provider::{Kind, Provider, resolve};
use crate::require;
use crate::status::INVALID_HANDLE;

const USE_ENTROPY_IN_BUFFER: u32 = 1;
const USE_SYSTEM_PREFERRED_RNG: u32 = 2;

/// # Safety
/// `buffer` has `length` writable bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenRandom(h: usize, buffer: *mut u8, length: u32, flags: u32) -> i32 {
    let fill = || {
        if flags & USE_SYSTEM_PREFERRED_RNG != 0 {
            require(h == 0)?;
        } else if !matches!(resolve(h), Ok(Provider { kind: Kind::Rng, .. })) {
            return Err(INVALID_HANDLE);
        }
        require(!buffer.is_null() && flags & !(USE_SYSTEM_PREFERRED_RNG | USE_ENTROPY_IN_BUFFER) == 0)?;
        // SAFETY: the caller's buffer.
        opos_dllrt::gen_random(unsafe { core::slice::from_raw_parts_mut(buffer, length as usize) });
        Ok(())
    };
    code(fill())
}
