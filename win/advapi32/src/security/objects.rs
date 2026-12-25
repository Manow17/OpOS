//! The security of files, registry keys and kernel objects.
//!
//! OpOS keeps none: everyone may do everything, and that is what these
//! functions answer. A program can ask for just that; what would restrict
//! somebody, or name another owner, fails with ERROR_NOT_SUPPORTED, so that
//! no program takes something for protected that is not.

use super::*;
use crate::nt::{GetFileAttributesW, GetHandleInformation, GetLastError};
use crate::text::{astr, wstr};
use crate::{fail, reg};
use alloc::vec::Vec;
use opos_rtl::security::descriptor::{DACL_PRESENT, Descriptor};
use opos_rtl::security::sddl::{DACL, GROUP, OWNER, SACL};
use opos_rtl::security::{accounts, acl, raw};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;

/// PROTECTED_DACL_SECURITY_INFORMATION and its opposite: whether what the
/// object lies in may add to its list, which nothing in OpOS does.
const PROTECTED: u32 = 0x8000_0000;
const UNPROTECTED: u32 = 0x2000_0000;

/// SE_OBJECT_TYPE.
const SE_FILE_OBJECT: u32 = 1;
const SE_REGISTRY_KEY: u32 = 4;
const SE_KERNEL_OBJECT: u32 = 6;
const LAST_TYPE: u32 = 13;

/// Every right to an object of a type.
fn all_access(kind: u32) -> u32 {
    match kind {
        SE_FILE_OBJECT => 0x1F_01FF,
        SE_REGISTRY_KEY => 0xF_003F,
        _ => 0x1F_FFFF,
    }
}

/// The parts of an object's descriptor that `what` asks for.
fn descriptor_of(kind: u32, what: u32) -> Result<Descriptor, u32> {
    if what & SACL != 0 {
        return Err(ERROR_PRIVILEGE_NOT_HELD);
    }
    let asked = |bit, part: fn() -> Vec<u8>| (what & bit != 0).then(part);
    let everyone = acl::ace(acl::ALLOWED, 0, all_access(kind), &sids::new(1, &[0]));
    Ok(Descriptor {
        control: if what & DACL != 0 { DACL_PRESENT } else { 0 },
        owner: asked(OWNER, accounts::user),
        group: asked(GROUP, accounts::primary_group),
        sacl: None,
        dacl: if what & DACL != 0 { acl::build(&[everyone]) } else { None },
    })
}

/// Whether the parts `what` names of a descriptor are what the object has.
fn accept(kind: u32, what: u32, wanted: &Descriptor) -> Result<(), u32> {
    if what & SACL != 0 {
        return Err(ERROR_PRIVILEGE_NOT_HELD);
    }
    // The integrity label, attributes, scopes, a backup of all: OpOS has none.
    if what & !(OWNER | GROUP | DACL | PROTECTED | UNPROTECTED) != 0 {
        return Err(ERROR_NOT_SUPPORTED);
    }
    let missing = what & OWNER != 0 && wanted.owner.is_none() || what & GROUP != 0 && wanted.group.is_none();
    if missing {
        return Err(ERROR_INVALID_SECURITY_DESCR);
    }
    let same = |bit, part: &Option<Vec<u8>>, is: fn() -> Vec<u8>| what & bit == 0 || part.as_deref() == Some(&is()[..]);
    let as_is = same(OWNER, &wanted.owner, accounts::user) && same(GROUP, &wanted.group, accounts::primary_group);
    let open = what & DACL == 0 || wanted.is_open(all_access(kind));
    if as_is && open { Ok(()) } else { Err(ERROR_NOT_SUPPORTED) }
}

fn last_error() -> u32 {
    // SAFETY: plain call.
    unsafe { GetLastError() }
}

/// `text` with a NUL.
fn terminated(text: &[u16]) -> Vec<u16> {
    text.iter().copied().chain([0]).collect()
}

fn check_file(name: &[u16]) -> Result<(), u32> {
    // SAFETY: a NUL-terminated name.
    if unsafe { GetFileAttributesW(terminated(name).as_ptr()) } == u32::MAX { Err(last_error()) } else { Ok(()) }
}

fn check_handle(handle: usize) -> Result<(), u32> {
    let mut flags = 0;
    // SAFETY: valid out pointer.
    let known = handle != 0 && unsafe { GetHandleInformation(handle, &mut flags) } != 0;
    if known { Ok(()) } else { Err(ERROR_INVALID_HANDLE) }
}

/// Whether a key of the form `CURRENT_USER\...` is there.
fn check_key(name: &[u16]) -> Result<(), u32> {
    const ROOTS: [(&str, usize); 4] = [("CLASSES_ROOT", 0x8000_0000), ("CURRENT_USER", 0x8000_0001), ("MACHINE", 0x8000_0002), ("USERS", 0x8000_0003)];
    const KEY_READ: u32 = 0x2_0019;
    let end = name.iter().position(|&c| c == u16::from(b'\\')).unwrap_or(name.len());
    let (root, rest) = name.split_at(end);
    let root = ROOTS.iter().find(|r| r.0.encode_utf16().eq(root.iter().copied())).ok_or(ERROR_INVALID_PARAMETER)?.1;
    let path = terminated(rest.get(1..).unwrap_or(&[]));
    let mut key = 0;
    // SAFETY: a NUL-terminated name and a valid out pointer.
    match unsafe { reg::RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) } {
        0 => {
            reg::RegCloseKey(key);
            Ok(())
        }
        error => Err(error),
    }
}

/// Whether an object of that name is there. Services, printers, shares and
/// others are not looked up.
fn check_name(name: &[u16], kind: u32) -> Result<(), u32> {
    match kind {
        _ if name.is_empty() => Err(ERROR_INVALID_PARAMETER),
        SE_FILE_OBJECT => check_file(name),
        SE_REGISTRY_KEY => check_key(name),
        1..=LAST_TYPE => Err(ERROR_NOT_SUPPORTED),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}

fn check_open(handle: usize, kind: u32) -> Result<(), u32> {
    match kind {
        SE_FILE_OBJECT | SE_KERNEL_OBJECT => check_handle(handle),
        SE_REGISTRY_KEY => check_handle(reg::real(handle)?),
        1..=LAST_TYPE => Err(ERROR_NOT_SUPPORTED),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}

// ------------------------------------- with a descriptor in a buffer ----

/// # Safety
/// `out` is null or has `size` bytes, `needed` is null or writable.
unsafe fn give(kind: u32, what: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    if needed.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let bytes = match descriptor_of(kind, what) {
        Ok(d) => d.to_bytes(),
        Err(error) => return fail(error),
    };
    // SAFETY: the caller's contract.
    unsafe {
        *needed = bytes.len() as u32;
        if out.is_null() || (size as usize) < bytes.len() {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    1
}

/// # Safety
/// As for `GetFileSecurityW`.
unsafe fn get_file(name: &[u16], what: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    match check_file(name) {
        Err(error) => fail(error),
        Ok(()) if what == 0 => fail(ERROR_ACCESS_DENIED),
        // SAFETY: the caller's contract.
        Ok(()) => unsafe { give(SE_FILE_OBJECT, what, out, size, needed) },
    }
}

/// # Safety
/// `name` is null or NUL-terminated, `out` is null or has `size` bytes,
/// `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityW(name: *const u16, what: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_file(wstr(name), what, out, size, needed) }
}

/// # Safety
/// As for `GetFileSecurityW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityA(name: *const u8, what: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_file(&astr(name), what, out, size, needed) }
}

/// # Safety
/// `out` is null or has `size` bytes, `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKernelObjectSecurity(handle: usize, what: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    match check_handle(handle) {
        // SAFETY: the caller's contract.
        Ok(()) => unsafe { give(SE_KERNEL_OBJECT, what, out, size, needed) },
        Err(error) => fail(error),
    }
}

/// # Safety
/// `sd` is null or points at a descriptor.
unsafe fn set(found: Result<(), u32>, kind: u32, what: u32, sd: *const u8) -> i32 {
    let accepted = found.and_then(|()| {
        if sd.is_null() {
            return Err(ERROR_NOACCESS);
        }
        // SAFETY: the caller's contract.
        accept(kind, what, &unsafe { raw::read(sd) }.ok_or(ERROR_INVALID_SECURITY_DESCR)?)
    });
    accepted.map_or_else(fail, |()| 1)
}

/// # Safety
/// `name` is null or NUL-terminated, `sd` is null or points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityW(name: *const u16, what: u32, sd: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { set(check_file(wstr(name)), SE_FILE_OBJECT, what, sd) }
}

/// # Safety
/// As for `SetFileSecurityW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityA(name: *const u8, what: u32, sd: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { set(check_file(&astr(name)), SE_FILE_OBJECT, what, sd) }
}

/// # Safety
/// `sd` is null or points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetKernelObjectSecurity(handle: usize, what: u32, sd: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { set(check_handle(handle), SE_KERNEL_OBJECT, what, sd) }
}

// ------------------------------------------- with pointers to the parts ----

/// Where the parts of a descriptor go; each may be null.
struct Parts {
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
}

impl Parts {
    /// Hands the program a descriptor and pointers into it.
    ///
    /// # Safety
    /// The pointers are null or writable.
    unsafe fn give(&self, kind: u32, what: u32) -> Result<(), u32> {
        let bytes = descriptor_of(kind, what)?.to_bytes();
        let copy = local(&bytes);
        if copy.is_null() {
            return Err(ERROR_NOT_ENOUGH_MEMORY);
        }
        // SAFETY: a descriptor just made, and the caller's variables.
        unsafe {
            let parts = raw::parts(copy).ok_or(ERROR_INVALID_SECURITY_DESCR)?;
            for (out, part) in [(self.owner, parts.owner), (self.group, parts.group), (self.dacl, parts.dacl), (self.sacl, parts.sacl), (self.descriptor, copy)] {
                if !out.is_null() {
                    *out = part;
                }
            }
        }
        Ok(())
    }

    fn found(&self, check: impl FnOnce() -> Result<(), u32>) -> Result<(), u32> {
        if self.descriptor.is_null() { Err(ERROR_INVALID_PARAMETER) } else { check() }
    }
}

/// # Safety
/// `name` is null or NUL-terminated, the others are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    what: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
) -> u32 {
    let parts = Parts { owner, group, dacl, sacl, descriptor };
    // SAFETY: the caller's contract.
    unsafe { parts.found(|| check_name(wstr(name), kind)).and_then(|()| parts.give(kind, what)) }.err().unwrap_or(0)
}

/// # Safety
/// As for `GetNamedSecurityInfoW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedSecurityInfoA(
    name: *const u8,
    kind: u32,
    what: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
) -> u32 {
    let parts = Parts { owner, group, dacl, sacl, descriptor };
    // SAFETY: the caller's contract.
    unsafe { parts.found(|| check_name(&astr(name), kind)).and_then(|()| parts.give(kind, what)) }.err().unwrap_or(0)
}

/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityInfo(
    handle: usize,
    kind: u32,
    what: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
) -> u32 {
    let parts = Parts { owner, group, dacl, sacl, descriptor };
    // SAFETY: the caller's contract.
    unsafe { parts.found(|| check_open(handle, kind)).and_then(|()| parts.give(kind, what)) }.err().unwrap_or(0)
}

/// # Safety
/// The parts are null or valid.
unsafe fn set_parts(kind: u32, what: u32, owner: *const u8, group: *const u8, dacl: *const u8) -> Result<(), u32> {
    // SAFETY: the caller's contract.
    let (owner, group, list) = unsafe { (sid_at(owner), sid_at(group), acl_at(dacl)) };
    if list.is_none() && !dacl.is_null() {
        return Err(ERROR_INVALID_ACL);
    }
    let owned = |part: Option<&[u8]>| part.map(<[u8]>::to_vec);
    accept(kind, what, &Descriptor { control: DACL_PRESENT, owner: owned(owner), group: owned(group), sacl: None, dacl: owned(list) })
}

/// # Safety
/// `name` is null or NUL-terminated, the parts are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoW(name: *const u16, kind: u32, what: u32, owner: *const u8, group: *const u8, dacl: *const u8, _sacl: *const u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { check_name(wstr(name), kind).and_then(|()| set_parts(kind, what, owner, group, dacl)) }.err().unwrap_or(0)
}

/// # Safety
/// As for `SetNamedSecurityInfoW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoA(name: *const u8, kind: u32, what: u32, owner: *const u8, group: *const u8, dacl: *const u8, _sacl: *const u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { check_name(&astr(name), kind).and_then(|()| set_parts(kind, what, owner, group, dacl)) }.err().unwrap_or(0)
}

/// # Safety
/// The parts are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityInfo(handle: usize, kind: u32, what: u32, owner: *const u8, group: *const u8, dacl: *const u8, _sacl: *const u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { check_open(handle, kind).and_then(|()| set_parts(kind, what, owner, group, dacl)) }.err().unwrap_or(0)
}
