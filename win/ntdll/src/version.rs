//! The system's version and its timers' resolution.
//!
//! Measured on Windows 11 (k32nt.c): RtlGetVersion tells every program the
//! truth, whatever its manifest says, and fills in the part that only
//! OSVERSIONINFOEX has if the size is exactly that. The service
//! pack's name is empty: only its zero is written.

use crate::teb::set;
use opos_rtl::condition;
use opos_winabi::peb as P;

/// Set in the build number of a release (not a checked build).
const RELEASE: u32 = 0xF000_0000;
const VER_PLATFORM_WIN32_NT: u32 = 2;
const VER_SUITE_SINGLEUSERTS: u16 = 0x100;
const VER_NT_WORKSTATION: u8 = 1;

/// OSVERSIONINFOW.
#[repr(C)]
pub struct OsVersionInfo {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}

/// OSVERSIONINFOEXW.
#[repr(C)]
struct OsVersionInfoEx {
    info: OsVersionInfo,
    service_pack: [u16; 2],
    suite: u16,
    product_type: u8,
    reserved: u8,
}

/// # Safety
/// `out` is an OSVERSIONINFOW or OSVERSIONINFOEXW, as its size says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetVersion(out: *mut OsVersionInfo) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        (*out).major = P::OS_MAJOR;
        (*out).minor = P::OS_MINOR;
        (*out).build = P::OS_BUILD.into();
        (*out).platform = VER_PLATFORM_WIN32_NT;
        (*out).csd[0] = 0;
        if (*out).size as usize == size_of::<OsVersionInfoEx>() {
            let out = out.cast::<OsVersionInfoEx>();
            (*out).service_pack = [0; 2];
            (*out).suite = VER_SUITE_SINGLEUSERTS;
            (*out).product_type = VER_NT_WORKSTATION;
        }
    }
    0
}

/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNtVersionNumbers(major: *mut u32, minor: *mut u32, build: *mut u32) {
    for (out, value) in [(major, P::OS_MAJOR), (minor, P::OS_MINOR), (build, RELEASE | u32::from(P::OS_BUILD))] {
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { set(out.cast(), 0, value) };
        }
    }
}

/// The version as one number, the device family (a desktop) and its form
/// (unknown).
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetDeviceFamilyInfoEnum(version: *mut u64, family: *mut u32, form: *mut u32) {
    const FAMILY_DESKTOP: u32 = 3;
    const FORM_UNKNOWN: u32 = 0;
    // SAFETY: the caller's contract.
    unsafe {
        if !version.is_null() {
            version.write(u64::from(P::OS_MAJOR) << 48 | u64::from(P::OS_MINOR) << 32 | u64::from(P::OS_BUILD) << 16);
        }
        for (out, value) in [(family, FAMILY_DESKTOP), (form, FORM_UNKNOWN)] {
            if !out.is_null() {
                out.write(value);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn VerSetConditionMask(mask: u64, part: u32, condition: u8) -> u64 {
    condition::add(mask, part, condition)
}

/// The timers' coarsest, finest and present period, in 100 ns. OpOS's timers
/// are always as precise as they can be, so the last two are the same.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryTimerResolution(coarsest: *mut u32, finest: *mut u32, present: *mut u32) -> i32 {
    const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
    const COARSEST: u32 = 156_250;
    const FINEST: u32 = 5_000;
    if coarsest.is_null() || finest.is_null() || present.is_null() {
        return STATUS_ACCESS_VIOLATION;
    }
    // SAFETY: the caller's contract.
    unsafe {
        coarsest.write(COARSEST);
        finest.write(FINEST);
        present.write(FINEST);
    }
    0
}
