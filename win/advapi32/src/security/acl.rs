//! Access control lists: ntdll's functions with Win32 errors.

use super::*;
use crate::fail;

const ERROR_INVALID_FLAGS: u32 = 1004;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlCreateAcl(acl: *mut u8, size: u32, revision: u32) -> i32;
    fn RtlQueryInformationAcl(acl: *const u8, out: *mut u32, size: u32, class: u32) -> i32;
    fn RtlAddAccessAllowedAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8) -> i32;
    fn RtlAddAccessAllowedAceEx(acl: *mut u8, revision: u32, flags: u32, mask: u32, sid: *const u8) -> i32;
    fn RtlAddAccessDeniedAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8) -> i32;
    fn RtlAddAccessDeniedAceEx(acl: *mut u8, revision: u32, flags: u32, mask: u32, sid: *const u8) -> i32;
    fn RtlAddAuditAccessAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8, success: u8, failure: u8) -> i32;
    fn RtlAddMandatoryAce(acl: *mut u8, revision: u32, flags: u32, sid: *const u8, kind: u8, policy: u32) -> i32;
    fn RtlAddAce(acl: *mut u8, revision: u32, index: u32, entries: *const u8, size: u32) -> i32;
    fn RtlDeleteAce(acl: *mut u8, index: u32) -> i32;
    fn RtlGetAce(acl: *mut u8, index: u32, out: *mut *mut u8) -> i32;
    fn RtlFirstFreeAce(acl: *mut u8, out: *mut *mut u8) -> u8;
}

/// # Safety
/// `acl` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeAcl(acl: *mut u8, size: u32, revision: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlCreateAcl(acl, size, revision) })
}

/// # Safety
/// `acl` is null or points at an ACL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidAcl(acl: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    if unsafe { acl_at(acl) }.is_some() { 1 } else { fail(ERROR_INVALID_ACL) }
}

/// # Safety
/// `acl` points at an ACL, `out` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAclInformation(acl: *const u8, out: *mut u32, size: u32, class: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlQueryInformationAcl(acl, out, size, class) })
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessAllowedAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAccessAllowedAce(acl, revision, mask, sid) })
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessDeniedAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAccessDeniedAce(acl, revision, mask, sid) })
}

/// Whether the flags of an entry are the known ones, which have an error of
/// their own here.
fn are_flags(flags: u32) -> bool {
    const FLAGS: u32 = 0x1F;
    flags & !FLAGS == 0
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessAllowedAceEx(acl: *mut u8, revision: u32, flags: u32, mask: u32, sid: *const u8) -> i32 {
    if !are_flags(flags) {
        return fail(ERROR_INVALID_FLAGS);
    }
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAccessAllowedAceEx(acl, revision, flags, mask, sid) })
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessDeniedAceEx(acl: *mut u8, revision: u32, flags: u32, mask: u32, sid: *const u8) -> i32 {
    if !are_flags(flags) {
        return fail(ERROR_INVALID_FLAGS);
    }
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAccessDeniedAceEx(acl, revision, flags, mask, sid) })
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAuditAccessAce(acl: *mut u8, revision: u32, mask: u32, sid: *const u8, success: i32, failure: i32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAuditAccessAce(acl, revision, mask, sid, (success != 0).into(), (failure != 0).into()) })
}

/// # Safety
/// `acl` points at an ACL, `sid` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddMandatoryAce(acl: *mut u8, revision: u32, flags: u32, policy: u32, sid: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddMandatoryAce(acl, revision, flags, sid, opos_rtl::security::acl::LABEL, policy) })
}

/// # Safety
/// `acl` points at an ACL, `entries` at `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAce(acl: *mut u8, revision: u32, index: u32, entries: *const u8, size: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlAddAce(acl, revision, index, entries, size) })
}

/// # Safety
/// `acl` points at an ACL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteAce(acl: *mut u8, index: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlDeleteAce(acl, index) })
}

/// # Safety
/// `acl` points at an ACL, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAce(acl: *mut u8, index: u32, out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { RtlGetAce(acl, index, out) })
}

/// # Safety
/// `acl` points at an ACL, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFreeAce(acl: *mut u8, out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    if unsafe { RtlFirstFreeAce(acl, out) } != 0 { 1 } else { fail(ERROR_INVALID_ACL) }
}
