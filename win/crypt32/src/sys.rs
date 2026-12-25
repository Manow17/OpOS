//! What crypt32 uses from the other DLLs, its lock and its errors.

use alloc::vec::Vec;
use core::ffi::c_void;

pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_INVALID_DATA: u32 = 13;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_MORE_DATA: u32 = 234;
pub const E_ACCESSDENIED: u32 = 0x8007_0005;
pub const E_OUTOFMEMORY: u32 = 0x8007_000E;
pub const E_INVALIDARG: u32 = 0x8007_0057;
pub const NTE_BAD_ALGID: u32 = 0x8009_0008;
pub const CRYPT_E_NOT_FOUND: u32 = 0x8009_2004;
pub const CRYPT_E_EXISTS: u32 = 0x8009_2005;
pub const CRYPT_E_SELF_SIGNED: u32 = 0x8009_2007;
pub const CRYPT_E_NO_MATCH: u32 = 0x8009_2009;
pub const CRYPT_E_NO_KEY_PROPERTY: u32 = 0x8009_200B;
pub const CRYPT_E_PENDING_CLOSE: u32 = 0x8009_200F;
pub const CRYPT_E_INVALID_X500_STRING: u32 = 0x8009_2023;
pub const CRYPT_E_ASN1_EOD: u32 = 0x8009_3102;
pub const CRYPT_E_ASN1_LARGE: u32 = 0x8009_3104;
pub const CRYPT_E_ASN1_BADTAG: u32 = 0x8009_310B;
/// What Windows 11 gives for a hash that nobody has (a status).
pub const STATUS_NOT_FOUND: u32 = 0xC000_0225;
/// What it gives for a signature that is wrong (a status as well).
pub const STATUS_INVALID_SIGNATURE: u32 = 0xC000_A000;

/// X509_ASN_ENCODING.
pub const X509: u32 = 1;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    pub fn GetLastError() -> u32;
    pub fn LocalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    pub fn LocalReAlloc(p: *mut c_void, bytes: usize, flags: u32) -> *mut c_void;
    pub fn LocalFree(p: *mut c_void) -> *mut c_void;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, out: *mut u16, room: i32) -> i32;
    fn WideCharToMultiByte(cp: u32, flags: u32, s: *const u16, n: i32, out: *mut u8, room: i32, default: *const u8, used: *mut i32) -> i32;
    pub fn GetSystemTimeAsFileTime(out: *mut u64);
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(file: usize, out: *mut u8, n: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn GetFileSizeEx(file: usize, out: *mut u64) -> i32;
    pub fn CloseHandle(handle: usize) -> i32;
}

pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) }
}

/// A BOOL of `r`; its error becomes the last error.
pub fn done(r: Result<(), u32>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => {
            set_error(e);
            0
        }
    }
}

/// Runs `f` while no other thread is in here: contexts and stores point at
/// one another, so one lock guards all of them. `f` calls no other DLL's
/// function that could come back.
pub fn locked<R>(f: impl FnOnce() -> R) -> R {
    struct Lock(core::cell::UnsafeCell<usize>);
    // SAFETY: an SRW lock is made to be shared.
    unsafe impl Sync for Lock {}
    static LOCK: Lock = Lock(core::cell::UnsafeCell::new(0));
    // SAFETY: a static lock, released by the same thread (nothing unwinds).
    unsafe {
        AcquireSRWLockExclusive(LOCK.0.get());
        let r = f();
        ReleaseSRWLockExclusive(LOCK.0.get());
        r
    }
}

/// Now, as a FILETIME.
pub fn now() -> u64 {
    let mut t = 0;
    // SAFETY: a local.
    unsafe { GetSystemTimeAsFileTime(&mut t) };
    t
}

/// The bytes at `p`; null has none.
///
/// # Safety
/// `p` is null or has `n` readable bytes.
pub unsafe fn bytes<'a>(p: *const u8, n: u32) -> &'a [u8] {
    // SAFETY: the caller's word.
    if p.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(p, n as usize) } }
}

/// The characters before the NUL; null has none.
///
/// # Safety
/// `p` is null or a NUL-terminated string.
pub unsafe fn wide_z<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { core::slice::from_raw_parts(p, (0..).take_while(|&i| *p.add(i) != 0).count()) }
}

/// [`wide_z`] for bytes.
///
/// # Safety
/// The same.
pub unsafe fn bytes_z<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { core::ffi::CStr::from_ptr(p.cast()).to_bytes() }
}

/// Text in the program's code page as UTF-16.
pub fn to_wide(s: &[u8]) -> Vec<u16> {
    // No character is longer in UTF-16 than in a code page.
    let mut out = alloc::vec![0u16; s.len()];
    // SAFETY: both slices.
    let n = if s.is_empty() { 0 } else { unsafe { MultiByteToWideChar(0, 0, s.as_ptr(), s.len() as i32, out.as_mut_ptr(), out.len() as i32) } };
    out.truncate(n.max(0) as usize);
    out
}

/// UTF-16 in the program's code page.
pub fn to_narrow(s: &[u16]) -> Vec<u8> {
    let mut out = alloc::vec![0u8; s.len() * 4];
    // SAFETY: both slices.
    let n = if s.is_empty() { 0 } else { unsafe { WideCharToMultiByte(0, 0, s.as_ptr(), s.len() as i32, out.as_mut_ptr(), out.len() as i32, core::ptr::null(), core::ptr::null_mut()) } };
    out.truncate(n.max(0) as usize);
    out
}
