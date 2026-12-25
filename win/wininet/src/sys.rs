//! What wininet calls in other DLLs, its own errors, answers to the caller.

/// Errors only WinINet has, by the names of wininet.h.
pub const FILE_NOT_FOUND: u32 = 2;
pub const IO_PENDING: u32 = 997;
pub const BAD_OPTION_LENGTH: u32 = 12010;
pub const REDIRECT_NEEDS_CONFIRMATION: u32 = 12168;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn GetSystemTimeAsFileTime(time: *mut u64);
}

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetBestInterface(address: u32, index: *mut u32) -> u32;
}

/// FALSE (or no handle) with this last error.
pub fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
}

/// The answer of a function that went well: the last error is 0 then,
/// whatever it was before (measured).
pub fn done<T>(value: T) -> T {
    // SAFETY: a plain call.
    unsafe { SetLastError(0) };
    value
}

/// TRUE, or FALSE with the error.
pub fn answer(r: Result<(), u32>) -> i32 {
    r.map_or_else(fail, |()| done(1))
}

/// The time as a FILETIME.
pub fn now() -> u64 {
    let mut t = 0;
    // SAFETY: a place for a FILETIME.
    unsafe { GetSystemTimeAsFileTime(&mut t) };
    t
}

/// Whether there is a way out of this computer: a route to an address of
/// the Internet. Nothing is sent.
pub fn connected() -> bool {
    const SOMEWHERE: u32 = u32::from_le_bytes([8, 8, 8, 8]);
    let mut index = 0;
    // SAFETY: a place for the number.
    unsafe { GetBestInterface(SOMEWHERE, &mut index) == 0 }
}
