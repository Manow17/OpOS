//! SIDs, access control lists and security descriptors: the `Rtl`
//! functions, on `opos_rtl::security`. advapi32 has its functions from
//! here, as on Windows.

use crate::heap::{RtlAllocateHeap, RtlFreeHeap};
use crate::ldr::UnicodeString;
use crate::teb::process_heap;
use alloc::vec::Vec;
use opos_rtl::security::access::{Mapping, map};
use opos_rtl::security::acl::{self, ALLOWED, AUDIT, DENIED, Error, HEADER, LABEL};
use opos_rtl::security::descriptor::{
    DACL_DEFAULTED, DACL_PRESENT, GROUP_DEFAULTED, OWNER_DEFAULTED, SACL_DEFAULTED, SACL_PRESENT, SELF_RELATIVE,
};
use opos_rtl::security::raw::{Absolute, REVISION, acl_at, acl_bytes, parts, read, sid_at};
use opos_rtl::security::sid;

const STATUS_SUCCESS: i32 = 0;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const STATUS_INVALID_INFO_CLASS: i32 = 0xC000_0003u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_UNKNOWN_REVISION: i32 = 0xC000_0058u32 as i32;
const STATUS_REVISION_MISMATCH: i32 = 0xC000_0059u32 as i32;
const STATUS_INVALID_ACL: i32 = 0xC000_0077u32 as i32;
const STATUS_INVALID_SID: i32 = 0xC000_0078u32 as i32;
const STATUS_INVALID_SECURITY_DESCR: i32 = 0xC000_0079u32 as i32;
const STATUS_ALLOTTED_SPACE_EXCEEDED: i32 = 0xC000_0099u32 as i32;
const STATUS_BAD_DESCRIPTOR_FORMAT: i32 = 0xC000_00E7u32 as i32;

/// A SID_IDENTIFIER_AUTHORITY.
type Authority = [u8; 6];

// ----------------------------------------------------------------- SIDs ----

/// # Safety
/// `p` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidSid(p: *const u8) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { sid_at(p) }.is_some().into()
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlLengthRequiredSid(subs: u32) -> u32 {
    sid::length(subs as usize) as u32
}

/// # Safety
/// `p` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLengthSid(p: *const u8) -> u32 {
    // SAFETY: the caller's contract.
    RtlLengthRequiredSid(unsafe { p.add(1).read() }.into())
}

/// # Safety
/// `p` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIdentifierAuthoritySid(p: *const u8) -> *const u8 {
    // SAFETY: a field of the caller's SID.
    unsafe { p.add(2) }
}

/// # Safety
/// `p` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSubAuthorityCountSid(p: *const u8) -> *const u8 {
    // SAFETY: a field of the caller's SID.
    unsafe { p.add(1) }
}

/// # Safety
/// `p` points at a SID with that sub-authority.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSubAuthoritySid(p: *const u8, index: u32) -> *const u32 {
    // SAFETY: a field of the caller's SID.
    unsafe { p.add(sid::length(index as usize)).cast() }
}

/// The sub-authorities stay what they are; the program sets them.
///
/// # Safety
/// `p` has room for a SID with `subs` sub-authorities, `authority` is
/// readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeSid(p: *mut u8, authority: *const Authority, subs: u8) -> i32 {
    if usize::from(subs) > sid::MAX_SUBS {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's memory.
    unsafe {
        p.write(1);
        p.add(1).write(subs);
        p.add(2).cast::<Authority>().write(*authority);
    }
    STATUS_SUCCESS
}

/// # Safety
/// `authority` is readable, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAllocateAndInitializeSid(
    authority: *const Authority,
    count: u8,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    out: *mut *mut u8,
) -> i32 {
    let all = [a, b, c, d, e, f, g, h];
    let Some(subs) = all.get(..count.into()) else { return STATUS_INVALID_SID };
    let length = sid::length(subs.len());
    let new = RtlAllocateHeap(process_heap(), 0, length);
    if new.is_null() {
        return STATUS_NO_MEMORY;
    }
    // SAFETY: new memory of a SID's length, and the caller's variables.
    unsafe {
        RtlInitializeSid(new, authority, count);
        new.add(sid::length(0)).cast::<u32>().copy_from_nonoverlapping(subs.as_ptr(), subs.len());
        *out = new;
    }
    STATUS_SUCCESS
}

/// Frees a SID of `RtlAllocateAndInitializeSid`; the result is null.
#[unsafe(no_mangle)]
pub extern "system" fn RtlFreeSid(p: *mut u8) -> usize {
    RtlFreeHeap(process_heap(), 0, p);
    0
}

/// # Safety
/// `from` points at a SID, `to` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopySid(size: u32, to: *mut u8, from: *const u8) -> i32 {
    // SAFETY: the caller's memory; the room is checked.
    unsafe {
        let length = RtlLengthSid(from);
        if length > size {
            return STATUS_BUFFER_TOO_SMALL;
        }
        from.copy_to(to, length as usize);
    }
    STATUS_SUCCESS
}

/// # Safety
/// Both point at SIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualSid(a: *const u8, b: *const u8) -> u8 {
    // SAFETY: the caller's SIDs.
    unsafe { sid_at(a).is_some_and(|a| Some(a) == sid_at(b)).into() }
}

/// Whether two SIDs differ in the last sub-authority at most.
///
/// # Safety
/// Both point at SIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualPrefixSid(a: *const u8, b: *const u8) -> u8 {
    // SAFETY: the caller's SIDs.
    let (Some(a), Some(b)) = (unsafe { sid_at(a) }, unsafe { sid_at(b) }) else { return 0 };
    let prefix = |sid: &[u8]| sid.len().saturating_sub(4).max(sid::length(0));
    (a.len() == b.len() && a[..prefix(a)] == b[..prefix(b)]).into()
}

/// The text of a SID; into the program's buffer, or a new one that
/// `RtlFreeUnicodeString` frees. A buffer needs room for a NUL as well.
///
/// # Safety
/// `out` points at a UNICODE_STRING (with a buffer if none is wanted), `p`
/// is null or points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertSidToUnicodeString(out: *mut UnicodeString, p: *const u8, allocate: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let Some(sid) = sid_at(p) else { return STATUS_INVALID_SID };
        let text: Vec<u16> = sid::format(sid).encode_utf16().chain([0]).collect();
        let bytes = size_of_val(&text[..]) as u16;
        if allocate != 0 {
            let buffer = RtlAllocateHeap(process_heap(), 0, bytes.into()).cast::<u16>();
            if buffer.is_null() {
                return STATUS_NO_MEMORY;
            }
            (*out).maximum = bytes;
            (*out).buffer = buffer;
        } else if (*out).maximum < bytes {
            return STATUS_BUFFER_OVERFLOW;
        }
        (*out).buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        (*out).length = bytes - 2;
    }
    STATUS_SUCCESS
}

// ----------------------------------------------------------------- ACLs ----

/// ACE flags a program may give; the two for audits are apart.
const FLAGS: u32 = 0x1F;
const AUDITS: u32 = 0xC0;

fn status(result: Result<(), Error>) -> i32 {
    match result {
        Ok(()) => STATUS_SUCCESS,
        Err(Error::Invalid) => STATUS_INVALID_ACL,
        Err(Error::Full) => STATUS_ALLOTTED_SPACE_EXCEEDED,
        Err(Error::Parameter) => STATUS_INVALID_PARAMETER,
    }
}

fn is_revision(revision: u32) -> bool {
    (acl::REVISION.into()..=acl::REVISION_DS.into()).contains(&revision)
}

/// # Safety
/// `p` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateAcl(p: *mut u8, size: u32, revision: u32) -> i32 {
    if (size as usize) < HEADER {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let Ok(size) = u16::try_from(size) else { return STATUS_INVALID_PARAMETER };
    if !is_revision(revision) {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's memory, at least a header.
    unsafe { p.cast::<[u8; HEADER]>().write(acl::header(size & !3, revision as u8)) };
    STATUS_SUCCESS
}

/// # Safety
/// `p` is null or points at an ACL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidAcl(p: *const u8) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { acl_at(p) }.is_some().into()
}

/// # Safety
/// `p` points at an ACL, `out` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryInformationAcl(p: *const u8, out: *mut u32, size: u32, class: u32) -> i32 {
    const REVISION_INFORMATION: u32 = 1;
    const SIZE_INFORMATION: u32 = 2;
    // SAFETY: the caller's list.
    let Some(list) = (unsafe { acl_at(p) }) else { return STATUS_INVALID_PARAMETER };
    let used = acl::used(list).unwrap_or(HEADER);
    let sizes = [acl::aces(list).count() as u32, used as u32, (list.len() - used) as u32];
    let info: &[u32] = match class {
        REVISION_INFORMATION => &[list[0].into()],
        SIZE_INFORMATION => &sizes,
        _ => return STATUS_INVALID_INFO_CLASS,
    };
    if (size as usize) < size_of_val(info) {
        return STATUS_BUFFER_TOO_SMALL;
    }
    // SAFETY: the caller's buffer, which is large enough.
    unsafe { out.copy_from_nonoverlapping(info.as_ptr(), info.len()) };
    STATUS_SUCCESS
}

/// Puts an entry with a mask and a SID at the end.
///
/// # Safety
/// `p` points at an ACL, `who` is null or points at a SID.
unsafe fn add(p: *mut u8, revision: u32, kind: u8, flags: u32, mask: u32, who: *const u8) -> i32 {
    let audits = if kind == AUDIT { AUDITS } else { 0 };
    // SAFETY: the caller's contract.
    unsafe {
        let Some(who) = sid_at(who) else { return STATUS_INVALID_SID };
        if !is_revision(revision) {
            return STATUS_REVISION_MISMATCH;
        }
        if flags & !(FLAGS | audits) != 0 {
            return STATUS_INVALID_PARAMETER;
        }
        status(acl::insert(acl_bytes(p), usize::MAX, revision as u8, &acl::ace(kind, flags as u8, mask, who)))
    }
}

/// # Safety
/// `p` points at an ACL, `who` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAccessAllowedAce(p: *mut u8, revision: u32, mask: u32, who: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { add(p, revision, ALLOWED, 0, mask, who) }
}

/// # Safety
/// `p` points at an ACL, `who` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAccessAllowedAceEx(p: *mut u8, revision: u32, flags: u32, mask: u32, who: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { add(p, revision, ALLOWED, flags, mask, who) }
}

/// # Safety
/// `p` points at an ACL, `who` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAccessDeniedAce(p: *mut u8, revision: u32, mask: u32, who: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { add(p, revision, DENIED, 0, mask, who) }
}

/// # Safety
/// `p` points at an ACL, `who` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAccessDeniedAceEx(p: *mut u8, revision: u32, flags: u32, mask: u32, who: *const u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { add(p, revision, DENIED, flags, mask, who) }
}

/// # Safety
/// `p` points at an ACL, `who` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAuditAccessAce(p: *mut u8, revision: u32, mask: u32, who: *const u8, success: u8, failure: u8) -> i32 {
    let flags = u32::from(success != 0) << 6 | u32::from(failure != 0) << 7;
    // SAFETY: the caller's contract.
    unsafe { add(p, revision, AUDIT, flags, mask, who) }
}

/// An integrity level with what lower ones may not do.
///
/// # Safety
/// `p` points at an ACL, `level` at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddMandatoryAce(p: *mut u8, revision: u32, flags: u32, level: *const u8, kind: u8, policy: u32) -> i32 {
    const NO_WRITE_READ_EXECUTE_UP: u32 = 7;
    const MANDATORY_LABEL_AUTHORITY: u64 = 16;
    // SAFETY: the caller's contract.
    unsafe {
        let is_level = sid_at(level).is_some_and(|s| sid::authority(s) == MANDATORY_LABEL_AUTHORITY);
        if !is_level || kind != LABEL || policy & !NO_WRITE_READ_EXECUTE_UP != 0 {
            return STATUS_INVALID_PARAMETER;
        }
        add(p, revision, LABEL, flags, policy, level)
    }
}

/// Puts whole entries before entry `index`.
///
/// # Safety
/// `p` points at an ACL, `entries` at `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAce(p: *mut u8, revision: u32, index: u32, entries: *const u8, size: u32) -> i32 {
    if !is_revision(revision) {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's contract.
    unsafe { status(acl::insert(acl_bytes(p), index as usize, revision as u8, core::slice::from_raw_parts(entries, size as usize))) }
}

/// # Safety
/// `p` points at an ACL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteAce(p: *mut u8, index: u32) -> i32 {
    // SAFETY: the caller's contract.
    status(acl::remove(unsafe { acl_bytes(p) }, index as usize))
}

/// # Safety
/// `p` points at an ACL, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetAce(p: *mut u8, index: u32, out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's contract; the entry is within the list.
    unsafe {
        let found = acl::offset(acl_bytes(p), index as usize);
        status(found.map(|at| *out = p.add(at)))
    }
}

/// Where the next entry would go (null in a full list); FALSE if the list
/// is not valid.
///
/// # Safety
/// `p` points at an ACL, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFirstFreeAce(p: *mut u8, out: *mut *mut u8) -> u8 {
    // SAFETY: the caller's contract; the entries end within the list.
    unsafe {
        let list = acl_bytes(p);
        let used = acl::used(list);
        *out = used.filter(|&used| used < list.len()).map_or(core::ptr::null_mut(), |used| p.add(used));
        used.is_some().into()
    }
}

/// # Safety
/// Both are readable, the mask is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMapGenericMask(mask: *mut u32, mapping: *const Mapping) {
    // SAFETY: the caller's contract.
    unsafe { *mask = map(*mask, &*mapping) };
}

// ---------------------------------------------------------- descriptors ----

/// The control bits about inheritance, the ones a program may set.
const INHERITANCE: u16 = 0x3F00;

/// # Safety
/// `sd` has room for a SECURITY_DESCRIPTOR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateSecurityDescriptor(sd: *mut Absolute, revision: u32) -> i32 {
    if revision != REVISION.into() {
        return STATUS_UNKNOWN_REVISION;
    }
    // SAFETY: the caller's memory.
    unsafe { sd.write(Absolute::EMPTY) };
    STATUS_SUCCESS
}

/// # Safety
/// `sd` is null or points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidSecurityDescriptor(sd: *const u8) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { read(sd) }.is_some().into()
}

/// The bytes of all parts and of the header of the descriptor's form.
///
/// # Safety
/// `sd` points at a valid descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLengthSecurityDescriptor(sd: *const u8) -> u32 {
    use opos_rtl::security::descriptor::HEADER;
    // SAFETY: the caller's contract.
    unsafe {
        let is_absolute = parts(sd).is_some_and(|p| p.control & SELF_RELATIVE == 0);
        let header = if is_absolute { size_of::<Absolute>() } else { HEADER };
        read(sd).map_or(header, |d| d.to_bytes().len() - HEADER + header) as u32
    }
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetControlSecurityDescriptor(sd: *const u8, control: *mut u16, revision: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let Some(p) = parts(sd) else { return STATUS_UNKNOWN_REVISION };
        *revision = p.revision.into();
        *control = p.control;
    }
    STATUS_SUCCESS
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
unsafe fn get_sid(sd: *const u8, part: fn(&Absolute) -> *mut u8, bit: u16, out: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let Some(p) = parts(sd) else { return STATUS_UNKNOWN_REVISION };
        *out = part(&p);
        *defaulted = (p.control & bit != 0).into();
    }
    STATUS_SUCCESS
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetOwnerSecurityDescriptor(sd: *const u8, owner: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_sid(sd, |p| p.owner, OWNER_DEFAULTED, owner, defaulted) }
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetGroupSecurityDescriptor(sd: *const u8, group: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_sid(sd, |p| p.group, GROUP_DEFAULTED, group, defaulted) }
}

/// Without a list the program's pointer stays as it is.
///
/// # Safety
/// `sd` points at a descriptor, the others are writable.
unsafe fn get_acl(sd: *const u8, part: fn(&Absolute) -> *mut u8, bits: (u16, u16), present: *mut u8, out: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let Some(p) = parts(sd) else { return STATUS_UNKNOWN_REVISION };
        let is_there = p.control & bits.0 != 0;
        *present = is_there.into();
        *defaulted = (is_there && p.control & bits.1 != 0).into();
        if is_there {
            *out = part(&p);
        }
    }
    STATUS_SUCCESS
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetDaclSecurityDescriptor(sd: *const u8, present: *mut u8, dacl: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_acl(sd, |p| p.dacl, (DACL_PRESENT, DACL_DEFAULTED), present, dacl, defaulted) }
}

/// # Safety
/// `sd` points at a descriptor, the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetSaclSecurityDescriptor(sd: *const u8, present: *mut u8, sacl: *mut *mut u8, defaulted: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_acl(sd, |p| p.sacl, (SACL_PRESENT, SACL_DEFAULTED), present, sacl, defaulted) }
}

/// Changes an absolute descriptor.
///
/// # Safety
/// `sd` is null or points at a descriptor nobody else uses.
unsafe fn change(sd: *mut Absolute, change: impl FnOnce(&mut Absolute)) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        match parts(sd.cast()) {
            None => STATUS_UNKNOWN_REVISION,
            Some(p) if p.control & SELF_RELATIVE != 0 => STATUS_INVALID_SECURITY_DESCR,
            Some(_) => {
                change(&mut *sd);
                STATUS_SUCCESS
            }
        }
    }
}

/// `control` with some bits set or not.
fn with(control: u16, bits: u16, on: bool) -> u16 {
    if on { control | bits } else { control & !bits }
}

/// # Safety
/// `sd` points at a descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetControlSecurityDescriptor(sd: *mut Absolute, which: u16, bits: u16) -> i32 {
    if which & !INHERITANCE != 0 || bits & !which != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's contract; both forms have the bits here.
    unsafe {
        let control = &raw mut (*sd).control;
        control.write_unaligned(control.read_unaligned() & !which | bits);
    }
    STATUS_SUCCESS
}

/// # Safety
/// `sd` points at a descriptor, `owner` is null or a SID that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetOwnerSecurityDescriptor(sd: *mut Absolute, owner: *mut u8, defaulted: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        change(sd, |d| {
            d.owner = owner;
            d.control = with(d.control, OWNER_DEFAULTED, defaulted != 0);
        })
    }
}

/// # Safety
/// `sd` points at a descriptor, `group` is null or a SID that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetGroupSecurityDescriptor(sd: *mut Absolute, group: *mut u8, defaulted: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        change(sd, |d| {
            d.group = group;
            d.control = with(d.control, GROUP_DEFAULTED, defaulted != 0);
        })
    }
}

/// # Safety
/// `sd` points at a descriptor, `dacl` is null or an ACL that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetDaclSecurityDescriptor(sd: *mut Absolute, present: u8, dacl: *mut u8, defaulted: u8) -> i32 {
    let is_there = present != 0;
    // SAFETY: the caller's contract.
    unsafe {
        change(sd, |d| {
            d.dacl = if is_there { dacl } else { core::ptr::null_mut() };
            d.control = with(with(d.control, DACL_PRESENT, is_there), DACL_DEFAULTED, is_there && defaulted != 0);
        })
    }
}

/// # Safety
/// `sd` points at a descriptor, `sacl` is null or an ACL that stays.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetSaclSecurityDescriptor(sd: *mut Absolute, present: u8, sacl: *mut u8, defaulted: u8) -> i32 {
    let is_there = present != 0;
    // SAFETY: the caller's contract.
    unsafe {
        change(sd, |d| {
            d.sacl = if is_there { sacl } else { core::ptr::null_mut() };
            d.control = with(with(d.control, SACL_PRESENT, is_there), SACL_DEFAULTED, is_there && defaulted != 0);
        })
    }
}

/// # Safety
/// `sd` points at an absolute descriptor, `out` has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAbsoluteToSelfRelativeSD(sd: *const u8, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let Some(d) = read(sd) else { return STATUS_INVALID_SECURITY_DESCR };
        if d.control & SELF_RELATIVE != 0 {
            return STATUS_BAD_DESCRIPTOR_FORMAT;
        }
        let bytes = d.to_bytes();
        let room = core::mem::replace(&mut *size, bytes.len() as u32);
        if (room as usize) < bytes.len() || out.is_null() {
            return STATUS_BUFFER_TOO_SMALL;
        }
        out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    STATUS_SUCCESS
}
