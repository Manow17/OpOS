//! A certificate's key for CryptoAPI, and memory.

use crate::layout::{self, PublicKeyInfo};
use crate::sys::*;
use core::ffi::c_void;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptImportKey(provider: usize, data: *const u8, len: u32, public: usize, flags: u32, out: *mut usize) -> i32;
}

/// # Safety
/// `provider` is CryptAcquireContext's, `info` a program's, `out` the
/// caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptImportPublicKeyInfoEx(provider: usize, _encoding: u32, info: *const PublicKeyInfo, algorithm: u32, _flags: u32, _para: *mut c_void, out: *mut usize) -> i32 {
    // SAFETY: the caller's word, for all of it.
    let make = || unsafe {
        let encoded = layout::encoded_key(info).ok_or(E_INVALIDARG)?;
        let mut blob = crate::decode::rsa_blob(&layout::parse_key(&encoded)?)?;
        if algorithm != 0 {
            blob[4..8].copy_from_slice(&algorithm.to_le_bytes());
        }
        if CryptImportKey(provider, blob.as_ptr(), blob.len() as u32, 0, 0, out) != 0 { Ok(()) } else { Err(GetLastError()) }
    };
    done(make())
}

/// # Safety
/// As [`CryptImportPublicKeyInfoEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptImportPublicKeyInfo(provider: usize, encoding: u32, info: *const PublicKeyInfo, out: *mut usize) -> i32 {
    // SAFETY: passed on.
    unsafe { CryptImportPublicKeyInfoEx(provider, encoding, info, 0, 0, core::ptr::null_mut(), out) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptMemAlloc(bytes: u32) -> *mut c_void {
    // SAFETY: a plain call.
    unsafe { LocalAlloc(0, bytes as usize) }
}

/// # Safety
/// `p` is null or from CryptMemAlloc.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMemRealloc(p: *mut c_void, bytes: u32) -> *mut c_void {
    const MOVEABLE: u32 = 2;
    // SAFETY: the caller's word.
    unsafe { if p.is_null() { LocalAlloc(0, bytes as usize) } else { LocalReAlloc(p, bytes as usize, MOVEABLE) } }
}

/// # Safety
/// `p` is null or from CryptMemAlloc, and the caller gives it up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMemFree(p: *mut c_void) {
    // SAFETY: the caller's word.
    unsafe { LocalFree(p) };
}
