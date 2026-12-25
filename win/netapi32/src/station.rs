//! The computer itself: its name, its version, that it is in a workgroup
//! and neither in a domain nor joined to a cloud directory.

use crate::buffer::give;
use crate::{Any, ERROR_BAD_NETPATH, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER};
use alloc::vec::Vec;
use opos_shelltext::{same, utf16, wide};

const ERROR_NO_SUCH_DOMAIN: u32 = 1355;
const NERR_DC_NOT_FOUND: u32 = 2453;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// The workgroup of a Windows that nobody has put into another.
const WORKGROUP: &str = "WORKGROUP";

/// Room for a computer's name.
const NAME: usize = 257;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetComputerNameW(to: *mut u16, size: *mut u32) -> i32;
}

fn computer() -> Vec<u16> {
    let mut name = [0; NAME];
    let mut size = NAME as u32;
    // SAFETY: a buffer of the size told.
    unsafe { GetComputerNameW(name.as_mut_ptr(), &mut size) };
    name[..size as usize].to_vec()
}

/// Whether `server` means this computer: no name, or its own, with or
/// without the two backslashes.
///
/// # Safety
/// `server` is null or a string with a NUL.
pub unsafe fn here(server: *const u16) -> Result<(), u32> {
    // SAFETY: the caller's word.
    let name = unsafe { wide(server) };
    let backslashes = [u16::from(b'\\'); 2];
    let name = name.strip_prefix(&backslashes).unwrap_or(name);
    if name.is_empty() || same(name, &computer()) { Ok(()) } else { Err(ERROR_BAD_NETPATH) }
}

/// WKSTA_INFO_102, which begins with WKSTA_INFO_101, and that with
/// WKSTA_INFO_100.
#[repr(C)]
struct Station {
    platform: u32,
    computer: *const u16,
    group: *const u16,
    major: u32,
    minor: u32,
    root: *const u16,
    users: u32,
}

const _: () = assert!(size_of::<Station>() == 48);

/// # Safety
/// `server` is null or a string with a NUL, `out` null or a place for a
/// pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetWkstaGetInfo(server: *const u16, level: u32, out: *mut *mut u8) -> u32 {
    const PLATFORM_ID_NT: u32 = 500;
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string.
    if let Err(e) = unsafe { here(server) } {
        return e;
    }
    if !(100..=102).contains(&level) {
        return ERROR_INVALID_LEVEL;
    }
    let (computer, group) = (computer(), utf16(WORKGROUP));
    // SAFETY: the caller's place.
    unsafe {
        give(out, [&computer, &group, &[]], |[computer, group, root]| {
            Station { platform: PLATFORM_ID_NT, computer, group, major: 10, minor: 0, root, users: 1 }
        })
    }
}

/// # Safety
/// `server` is null or a string with a NUL, `name` and `status` are null or
/// take a pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetGetJoinInformation(server: *const u16, name: *mut *mut u8, status: *mut i32) -> u32 {
    /// NetSetupWorkgroupName.
    const IN_A_WORKGROUP: i32 = 2;
    if name.is_null() || status.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string and places.
    unsafe {
        if let Err(e) = here(server) {
            return e;
        }
        status.write(IN_A_WORKGROUP);
        give(name, [&utf16(WORKGROUP)], |_| ())
    }
}

/// Not joined to a cloud directory: S_FALSE and nothing, as measured.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetGetAadJoinInformation(_tenant: *const u16, out: *mut Any) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's place.
    unsafe { out.write(core::ptr::null()) };
    S_FALSE
}

/// DSROLE_PRIMARY_DOMAIN_INFO_BASIC.
#[repr(C)]
struct Domain {
    role: i32,
    flags: u32,
    flat: *const u16,
    dns: *const u16,
    forest: *const u16,
    guid: [u8; 16],
}

const _: () = assert!(size_of::<Domain>() == 48);

/// # Safety
/// `server` is null or a string with a NUL, `out` null or a place for a
/// pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DsRoleGetPrimaryDomainInformation(server: *const u16, level: i32, out: *mut *mut u8) -> u32 {
    const BASIC: i32 = 1;
    const UPGRADE_STATUS: i32 = 2;
    const OPERATION_STATE: i32 = 3;
    /// DsRole_RoleStandaloneWorkstation.
    const STANDALONE: i32 = 0;
    const NONE: *const u16 = core::ptr::null();
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string and place.
    unsafe {
        if let Err(e) = here(server) {
            return e;
        }
        match level {
            BASIC => give(out, [&utf16(WORKGROUP)], |[flat]| Domain { role: STANDALONE, flags: 0, flat, dns: NONE, forest: NONE, guid: [0; 16] }),
            // Neither being upgraded nor changing its role.
            UPGRADE_STATUS => give(out, [], |[]| [0u32; 2]),
            OPERATION_STATE => give(out, [], |[]| 0u32),
            _ => ERROR_INVALID_PARAMETER,
        }
    }
}

// No domain has a controller here.
opos_shelltext::refused! {
    NERR_DC_NOT_FOUND => u32;
    NetGetDCName(*const u16, *const u16, Any);
}

opos_shelltext::refused! {
    ERROR_NO_SUCH_DOMAIN => u32;
    DsGetDcNameW(*const u16, *const u16, Any, *const u16, u32, Any);
}

/// NetBIOS is not there: the command fails, in its answer and its block.
///
/// # Safety
/// `block` is null or an NCB.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Netbios(block: *mut u8) -> u8 {
    const RETURN_CODE: usize = 1;
    const NRC_SYSTEM: u8 = 0x40;
    if !block.is_null() {
        // SAFETY: the caller's block, whose second byte is the return code.
        unsafe { block.add(RETURN_CODE).write(NRC_SYSTEM) };
    }
    NRC_SYSTEM
}

