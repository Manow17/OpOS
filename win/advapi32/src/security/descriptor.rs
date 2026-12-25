//! Security descriptors, absolute and self-relative ones: ntdll's functions
//! with Win32 errors.

use super::*;
use crate::fail;
use opos_rtl::security::descriptor::SELF_RELATIVE;
use opos_rtl::security::raw::{Absolute, read};

const ERROR_BAD_DESCRIPTOR_FORMAT: u32 = 1361;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlCreateSecurityDescriptor(sd: *mut Absolute, revision: u32) -> i32;
    fn RtlLengthSecurityDescriptor(sd: *const u8) -> u32;
    fn RtlGetControlSecurityDescriptor(sd: *const u8, control: *mut u16, revision: *mut u32) -> i32;
    fn RtlSetControlSecurityDescriptor(sd: *mut Absolute, which: u16, bits: u16) -> i32;
    fn RtlGetOwnerSecurityDescriptor(sd: *const u8, owner: *mut *mut u8, defaulted: *mut u8) -> i32;
    fn RtlGetGroupSecurityDescriptor(sd: *const u8, group: *mut *mut u8, defaulted: *mut u8) -> i32;
    fn RtlGetDaclSecurityDescriptor(sd: *const u8, present: *mut u8, dacl: *mut *mut u8, defaulted: *mut u8) -> i32;
    fn RtlGetSaclSecurityDescriptor(sd: *const u8, present: *mut u8, sacl: *mut *mut u8, defaulted: *mut u8) -> i32;
    fn RtlSetOwnerSecurityDescriptor(sd: *mut Absolute, owner: *mut u8, defaulted: u8) -> i32;
    fn RtlSetGroupSecurityDescriptor(sd: *mut Absolute, group: *mut u8, defaulted: u8) -> i32;
    fn RtlSetDaclSecurityDescriptor(sd: *mut Absolute, present: u8, dacl: *mut u8, defaulted: u8) -> i32;
    fn RtlSetSaclSecurityDescriptor(sd: *mut Absolute, present: u8, sacl: *mut u8, defaulted: u8) -> i32;
    fn RtlAbsoluteToSelfRelativeSD(sd: *const u8, out: *mut u8, size: *mut u32) -> i32;
}

/// # Safety
/// `sd` has room for a SECURITY_DESCRIPTOR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSecurityDescriptor(sd: *mut Absolute, revision: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlCreateSecurityDescriptor(sd, revision) })
}

/// # Safety
/// `sd` is null or points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidSecurityDescriptor(sd: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    if unsafe { read(sd) }.is_some() { 1 } else { fail(ERROR_INVALID_SECURITY_DESCR) }
}

/// # Safety
/// `sd` points at a valid descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorLength(sd: *const u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { RtlLengthSecurityDescriptor(sd) }
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorControl(sd: *const u8, control: *mut u16, revision: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlGetControlSecurityDescriptor(sd, control, revision) })
}

/// # Safety
/// `sd` points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorControl(sd: *mut Absolute, which: u16, bits: u16) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlSetControlSecurityDescriptor(sd, which, bits) })
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorOwner(sd: *const u8, owner: *mut *mut u8, defaulted: *mut i32) -> i32 {
    let mut by_default = 0;
    // SAFETY: the caller's contract.
    unsafe {
        let status = RtlGetOwnerSecurityDescriptor(sd, owner, &mut by_default);
        if status >= 0 {
            *defaulted = by_default.into();
        }
        done(status)
    }
}

/// # Safety
/// `sd` points at a descriptor, `owner` is null or a SID that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorOwner(sd: *mut Absolute, owner: *mut u8, defaulted: i32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlSetOwnerSecurityDescriptor(sd, owner, (defaulted != 0).into()) })
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorGroup(sd: *const u8, group: *mut *mut u8, defaulted: *mut i32) -> i32 {
    let mut by_default = 0;
    // SAFETY: the caller's contract.
    unsafe {
        let status = RtlGetGroupSecurityDescriptor(sd, group, &mut by_default);
        if status >= 0 {
            *defaulted = by_default.into();
        }
        done(status)
    }
}

/// # Safety
/// `sd` points at a descriptor, `group` is null or a SID that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorGroup(sd: *mut Absolute, group: *mut u8, defaulted: i32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlSetGroupSecurityDescriptor(sd, group, (defaulted != 0).into()) })
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorDacl(sd: *const u8, present: *mut i32, dacl: *mut *mut u8, defaulted: *mut i32) -> i32 {
    let (mut is_there, mut by_default) = (0, 0);
    // SAFETY: the caller's contract.
    unsafe {
        let status = RtlGetDaclSecurityDescriptor(sd, &mut is_there, dacl, &mut by_default);
        if status >= 0 {
            *present = is_there.into();
            *defaulted = by_default.into();
        }
        done(status)
    }
}

/// # Safety
/// `sd` points at a descriptor, `dacl` is null or an ACL that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorDacl(sd: *mut Absolute, present: i32, dacl: *mut u8, defaulted: i32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlSetDaclSecurityDescriptor(sd, (present != 0).into(), dacl, (defaulted != 0).into()) })
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorSacl(sd: *const u8, present: *mut i32, sacl: *mut *mut u8, defaulted: *mut i32) -> i32 {
    let (mut is_there, mut by_default) = (0, 0);
    // SAFETY: the caller's contract.
    unsafe {
        let status = RtlGetSaclSecurityDescriptor(sd, &mut is_there, sacl, &mut by_default);
        if status >= 0 {
            *present = is_there.into();
            *defaulted = by_default.into();
        }
        done(status)
    }
}

/// # Safety
/// `sd` points at a descriptor, `sacl` is null or an ACL that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorSacl(sd: *mut Absolute, present: i32, sacl: *mut u8, defaulted: i32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlSetSaclSecurityDescriptor(sd, (present != 0).into(), sacl, (defaulted != 0).into()) })
}

/// # Safety
/// `sd` points at an absolute descriptor, `out` has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeSelfRelativeSD(sd: *const u8, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAbsoluteToSelfRelativeSD(sd, out, size) })
}

/// Takes a self-relative descriptor apart, each part into a buffer of its
/// own.
///
/// # Safety
/// `sd` points at a self-relative descriptor; the buffers have room for as
/// many bytes as their sizes say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeAbsoluteSD(
    sd: *const u8,
    out: *mut Absolute,
    size: *mut u32,
    dacl: *mut u8,
    dacl_size: *mut u32,
    sacl: *mut u8,
    sacl_size: *mut u32,
    owner: *mut u8,
    owner_size: *mut u32,
    group: *mut u8,
    group_size: *mut u32,
) -> i32 {
    // SAFETY: the caller's contract; nothing is written that has no room.
    unsafe {
        let Some(d) = read(sd) else { return fail(ERROR_INVALID_SECURITY_DESCR) };
        if d.control & SELF_RELATIVE == 0 {
            return fail(ERROR_BAD_DESCRIPTOR_FORMAT);
        }
        let parts = [(&d.dacl, dacl, dacl_size), (&d.sacl, sacl, sacl_size), (&d.owner, owner, owner_size), (&d.group, group, group_size)];
        let length = |part: &Option<alloc::vec::Vec<u8>>| part.as_ref().map_or(0, |p| p.len()) as u32;
        let fits = *size as usize >= size_of::<Absolute>() && parts.iter().all(|(part, _, size)| **size >= length(part));
        *size = size_of::<Absolute>() as u32;
        parts.iter().for_each(|(part, _, size)| **size = length(part));
        if !fits || out.is_null() {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        let [dacl, sacl, owner, group] = parts.map(|(part, buffer, _)| match part {
            Some(part) => {
                buffer.copy_from_nonoverlapping(part.as_ptr(), part.len());
                buffer
            }
            None => core::ptr::null_mut(),
        });
        out.write(Absolute { control: d.control & !SELF_RELATIVE, owner, group, sacl, dacl, ..Absolute::EMPTY });
    }
    1
}
