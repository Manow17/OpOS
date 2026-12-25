//! Small things that belong to no other module: random bytes, identifiers,
//! error codes, shutting down, time zones over the years.

use crate::fail;
use crate::nt::teb;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::teb::CLIENT_ID_PROCESS;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_NOACCESS: u32 = 998;

/// `SystemFunction036`, better known as `RtlGenRandom`: fills the buffer
/// with random bytes from the kernel's ChaCha20 generator (the C runtime's
/// `rand_s` asks for it). FALSE if there are none.
///
/// # Safety
/// `buffer` has `length` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemFunction036(buffer: *mut u8, length: u32) -> u8 {
    if buffer.is_null() {
        return u8::from(length == 0);
    }
    // SAFETY: the caller's buffer.
    opos_dllrt::gen_random(unsafe { core::slice::from_raw_parts_mut(buffer, length as usize) }).is_ok().into()
}

/// A LUID: the high half is the process, the low half counts.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Luid {
    pub low: u32,
    pub high: i32,
}

/// An identifier nobody else gets while this process runs.
pub fn new_luid() -> Luid {
    /// The first ones are those of privileges and known logons.
    static NEXT: AtomicU32 = AtomicU32::new(0x1_0000);
    // SAFETY: a field of this thread's TEB.
    let process = unsafe { teb().add(CLIENT_ID_PROCESS).cast::<usize>().read() };
    Luid { low: NEXT.fetch_add(1, Ordering::Relaxed), high: process as i32 }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateLocallyUniqueId(out: *mut Luid) -> i32 {
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's variable.
    unsafe { *out = new_luid() };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaNtStatusToWinError(status: i32) -> u32 {
    opos_rtl::error::from_status(status)
}

/// Shutting down is for the desktop; a program would need a right nobody
/// has enabled.
#[unsafe(no_mangle)]
pub extern "system" fn InitiateSystemShutdownExW(_machine: *const u16, _message: *const u16, _timeout: u32, _force: i32, _reboot: i32, _reason: u32) -> i32 {
    fail(ERROR_ACCESS_DENIED)
}

/// The registry has no list of time zones.
#[unsafe(no_mangle)]
pub extern "system" fn EnumDynamicTimeZoneInformation(_index: u32, _zone: *mut u8) -> u32 {
    ERROR_NO_MORE_ITEMS
}

/// Nor the years in which the rules of one changed.
#[unsafe(no_mangle)]
pub extern "system" fn GetDynamicTimeZoneInformationEffectiveYears(_zone: *const u8, _first: *mut u32, _last: *mut u32) -> u32 {
    ERROR_FILE_NOT_FOUND
}
