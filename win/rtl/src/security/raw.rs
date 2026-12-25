//! SIDs, lists and descriptors in the programs' memory. A descriptor has
//! two forms: "absolute", a structure with pointers, and "self-relative",
//! one block with offsets.

use super::descriptor::{DACL_PRESENT, Descriptor, SACL_PRESENT, SELF_RELATIVE};
use super::{acl, sid};
use core::ptr::null_mut;

/// SECURITY_DESCRIPTOR_REVISION.
pub const REVISION: u8 = 1;

/// The SID at an address; None if there is none.
///
/// # Safety
/// `p` is null or points at a SID or at 2 readable bytes that start none.
pub unsafe fn sid_at<'a>(p: *const u8) -> Option<&'a [u8]> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller's contract; the second byte says how long it is.
    unsafe {
        let subs = usize::from(p.add(1).read());
        if p.read() != 1 || subs > sid::MAX_SUBS {
            return None;
        }
        sid::view(core::slice::from_raw_parts(p, sid::length(subs)))
    }
}

/// The bytes of the list at an address, by the size it says it has.
///
/// # Safety
/// `p` points at an ACL that nobody else uses meanwhile.
pub unsafe fn acl_bytes<'a>(p: *mut u8) -> &'a mut [u8] {
    // SAFETY: the caller's contract.
    unsafe {
        let size = acl::size(&p.cast::<[u8; acl::HEADER]>().read());
        core::slice::from_raw_parts_mut(p, size.max(acl::HEADER))
    }
}

/// The list at an address; None if there is none that is valid.
///
/// # Safety
/// `p` is null or points at an ACL.
pub unsafe fn acl_at<'a>(p: *const u8) -> Option<&'a [u8]> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    acl::view(unsafe {
        let size = acl::size(&p.cast::<[u8; acl::HEADER]>().read());
        core::slice::from_raw_parts(p, size.max(acl::HEADER))
    })
}

/// An absolute SECURITY_DESCRIPTOR.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Absolute {
    pub revision: u8,
    pub zero: u8,
    pub control: u16,
    pub owner: *mut u8,
    pub group: *mut u8,
    pub sacl: *mut u8,
    pub dacl: *mut u8,
}

impl Absolute {
    pub const EMPTY: Absolute = Absolute { revision: REVISION, zero: 0, control: 0, owner: null_mut(), group: null_mut(), sacl: null_mut(), dacl: null_mut() };
}

/// The parts of a descriptor of either form; None for another revision.
///
/// # Safety
/// `sd` is null or points at a descriptor.
pub unsafe fn parts(sd: *const u8) -> Option<Absolute> {
    // SAFETY: the caller's contract; offsets stay within the descriptor.
    unsafe {
        if sd.is_null() || sd.read() != REVISION {
            return None;
        }
        let control = sd.add(2).cast::<u16>().read_unaligned();
        if control & SELF_RELATIVE == 0 {
            return Some(sd.cast::<Absolute>().read_unaligned());
        }
        let part = |field: usize| match sd.add(field).cast::<u32>().read_unaligned() {
            0 => null_mut(),
            at => sd.add(at as usize).cast_mut(),
        };
        Some(Absolute { control, owner: part(4), group: part(8), sacl: part(12), dacl: part(16), ..Absolute::EMPTY })
    }
}

/// Whether a descriptor has a list of who may do what that is none.
///
/// # Safety
/// `sd` is null or points at a descriptor.
pub unsafe fn has_broken_dacl(sd: *const u8) -> bool {
    // SAFETY: the parts of the caller's descriptor.
    unsafe { parts(sd).is_some_and(|p| p.control & DACL_PRESENT != 0 && !p.dacl.is_null() && acl_at(p.dacl).is_none()) }
}

/// A copy of a descriptor of either form; None if it is not valid. A list
/// without its "present" bit is not there.
///
/// # Safety
/// `sd` is null or points at a descriptor.
pub unsafe fn read(sd: *const u8) -> Option<Descriptor> {
    // SAFETY: the parts of the caller's descriptor.
    unsafe {
        let p = parts(sd)?;
        let sid = |s: *mut u8| if s.is_null() { Some(None) } else { sid_at(s).map(|s| Some(s.to_vec())) };
        let list = |a: *mut u8, present| if a.is_null() || p.control & present == 0 { Some(None) } else { acl_at(a).map(|a| Some(a.to_vec())) };
        Some(Descriptor { control: p.control, owner: sid(p.owner)?, group: sid(p.group)?, sacl: list(p.sacl, SACL_PRESENT)?, dacl: list(p.dacl, DACL_PRESENT)? })
    }
}
