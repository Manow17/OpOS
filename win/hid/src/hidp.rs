//! The HidP_* functions: the callers' pointers become slices, `opos-hidp`
//! does the rest.
//!
//! Every function looks at the preparsed data first, and if that is none
//! touches nothing else. A null list or report counts as one of no
//! length; other pointers are written through as they are, as on Windows.

use opos_hidp::caps::{Caps, FieldCaps, Filter, LinkNode};
use opos_hidp::preparsed::{HEADER_BYTES, MAGIC, Preparsed};
use opos_hidp::query::{self, ButtonData, Data, Place, UsageAndPage};
use opos_hidp::{Status, scan};

/// HIDP_STATUS_SUCCESS, which is not 0.
const SUCCESS: u32 = 0x0011_0000;
/// What HidP_GetVersionInternal tells.
const VERSION: u32 = 2;

// ------------------------------------------------- the callers' memory ----

fn status(result: Result<(), Status>) -> u32 {
    result.map_or_else(|s| s.0, |()| SUCCESS)
}

/// # Safety
/// `p` is null or points at `n` values nobody changes meanwhile.
unsafe fn list<'a, T>(p: *const T, n: usize) -> &'a [T] {
    // SAFETY: the caller's promise.
    if p.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(p, n) } }
}

/// # Safety
/// `p` is null or points at `n` values that are the caller's alone.
unsafe fn list_mut<'a, T>(p: *mut T, n: usize) -> &'a mut [T] {
    // SAFETY: the caller's promise.
    if p.is_null() { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(p, n) } }
}

/// The block at `p`. It says itself how long it is, so its first bytes are
/// read alone: whatever else a program passes need not be longer.
///
/// # Safety
/// `p` is null or points at preparsed data, or at some other 8 bytes that
/// do not begin like it.
unsafe fn preparsed<'a>(p: *const u8) -> Option<Preparsed<'a>> {
    // SAFETY: 8 bytes; with the mark, a header; with that, a whole block.
    unsafe {
        if list(p, MAGIC.len()) != MAGIC {
            return None;
        }
        Preparsed::from_bytes(list(p, Preparsed::size(list(p, HEADER_BYTES))?))
    }
}

/// `f` on the block at `p`, or HIDP_STATUS_INVALID_PREPARSED_DATA.
///
/// # Safety
/// As [`preparsed`]'s.
unsafe fn with(p: *const u8, f: impl FnOnce(&Preparsed) -> Result<(), Status>) -> u32 {
    // SAFETY: the caller's promise.
    status(unsafe { preparsed(p) }.ok_or(Status::INVALID_PREPARSED_DATA).and_then(|p| f(&p)))
}

// ------------------------------------------------------ what there is ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetCaps(pp: *const u8, caps: *mut Caps) -> u32 {
    // SAFETY: the caller's block and HIDP_CAPS.
    unsafe {
        with(pp, |p| {
            p.get_caps(&mut *caps);
            Ok(())
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetLinkCollectionNodes(nodes: *mut LinkNode, length: *mut u32, pp: *const u8) -> u32 {
    // SAFETY: the caller's block, and list of `length` nodes.
    unsafe { with(pp, |p| p.link_nodes(list_mut(nodes, *length as usize), &mut *length)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetSpecificButtonCaps(kind: u32, page: u16, collection: u16, usage: u16, caps: *mut FieldCaps, length: *mut u16, pp: *const u8) -> u32 {
    // SAFETY: the caller's block, and list of `length` caps.
    unsafe { with(pp, |p| p.field_caps(true, kind, Filter { page, collection, usage }, list_mut(caps, usize::from(*length)), &mut *length)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetSpecificValueCaps(kind: u32, page: u16, collection: u16, usage: u16, caps: *mut FieldCaps, length: *mut u16, pp: *const u8) -> u32 {
    // SAFETY: the caller's block, and list of `length` caps.
    unsafe { with(pp, |p| p.field_caps(false, kind, Filter { page, collection, usage }, list_mut(caps, usize::from(*length)), &mut *length)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetButtonCaps(kind: u32, caps: *mut FieldCaps, length: *mut u16, pp: *const u8) -> u32 {
    // SAFETY: the same pointers.
    unsafe { HidP_GetSpecificButtonCaps(kind, 0, 0, 0, caps, length, pp) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetValueCaps(kind: u32, caps: *mut FieldCaps, length: *mut u16, pp: *const u8) -> u32 {
    // SAFETY: the same pointers.
    unsafe { HidP_GetSpecificValueCaps(kind, 0, 0, 0, caps, length, pp) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetExtendedAttributes(kind: u32, index: u16, pp: *const u8, attributes: *mut u8, length: *mut u32) -> u32 {
    // SAFETY: the caller's block, and buffer of `length` bytes.
    unsafe { with(pp, |p| p.extended_attributes(kind, index, list_mut(attributes, *length as usize))) }
}

/// 0 for what is no preparsed data. (Windows's crashes if it is null.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_MaxUsageListLength(kind: u32, page: u16, pp: *const u8) -> u32 {
    // SAFETY: the caller's block.
    unsafe { preparsed(pp) }.map_or(0, |p| p.max_usages(kind, page))
}

/// 0 for what is no preparsed data. (Windows's crashes if it is null.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_MaxDataListLength(kind: u32, pp: *const u8) -> u32 {
    // SAFETY: the caller's block.
    unsafe { preparsed(pp) }.map_or(0, |p| p.max_data(kind))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetVersionInternal(version: *mut u32) -> u32 {
    // SAFETY: the caller's variable.
    unsafe { version.write(VERSION) };
    SUCCESS
}

// ------------------------------------------------------------ buttons ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsages(kind: u32, page: u16, collection: u16, usages: *mut u16, length: *mut u32, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    if page == 0 {
        // All pages: the list is one of usages with their pages then.
        // SAFETY: the same pointers.
        return unsafe { HidP_GetUsagesEx(kind, collection, usages.cast(), length, pp, report, bytes) };
    }
    // SAFETY: the caller's block, report, and list of `length` usages.
    unsafe { with(pp, |p| p.get_usages(Place { kind, page, collection }, list_mut(usages, *length as usize), &mut *length, list(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsagesEx(kind: u32, collection: u16, usages: *mut UsageAndPage, length: *mut u32, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` usages.
    unsafe { with(pp, |p| p.get_usages_ex(Place { kind, page: 0, collection }, list_mut(usages, *length as usize), &mut *length, list(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetUsages(kind: u32, page: u16, collection: u16, usages: *const u16, length: *mut u32, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` usages.
    unsafe { with(pp, |p| p.change_usages(true, Place { kind, page, collection }, list(usages, *length as usize), &mut *length, list_mut(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_UnsetUsages(kind: u32, page: u16, collection: u16, usages: *const u16, length: *mut u32, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` usages.
    unsafe { with(pp, |p| p.change_usages(false, Place { kind, page, collection }, list(usages, *length as usize), &mut *length, list_mut(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetButtonArray(kind: u32, page: u16, collection: u16, usage: u16, data: *mut ButtonData, length: *mut u16, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` buttons.
    unsafe { with(pp, |p| p.get_button_array(Place { kind, page, collection }, usage, list_mut(data, usize::from(*length)), &mut *length, list(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetButtonArray(kind: u32, page: u16, collection: u16, usage: u16, data: *const ButtonData, length: u16, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` buttons.
    unsafe { with(pp, |p| p.set_button_array(Place { kind, page, collection }, usage, list(data, usize::from(length)), list_mut(report, bytes as usize))) }
}

/// `count` usages in each of the four lists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_UsageListDifference(before: *const u16, now: *const u16, gone: *mut u16, new: *mut u16, count: u32) -> u32 {
    let n = count as usize;
    // SAFETY: the caller's lists.
    unsafe { query::usage_list_difference(list(before, n), list(now, n), list_mut(gone, n), list_mut(new, n)) };
    SUCCESS
}

/// PHIDP_INSERT_SCANCODES. What it returns is ignored, as on Windows.
type InsertScanCodes = unsafe extern "system" fn(context: usize, codes: *const u8, length: u32) -> u8;

/// `action`: 0 the keys are released, else pressed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_TranslateUsagesToI8042ScanCodes(usages: *const u16, count: u32, action: u32, modifiers: *mut u32, insert: InsertScanCodes, context: usize) -> u32 {
    // SAFETY: the caller's list, state and function, which takes the codes
    // before it returns.
    unsafe {
        status(scan::translate(list(usages, count as usize), action != 0, &mut *modifiers, |codes| {
            insert(context, codes.as_ptr(), codes.len() as u32);
        }))
    }
}

// ------------------------------------------------------------- values ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsageValue(kind: u32, page: u16, collection: u16, usage: u16, value: *mut u32, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report and variable.
    unsafe {
        with(pp, |p| {
            *value = p.get_value(Place { kind, page, collection }, usage, list(report, bytes as usize))?;
            Ok(())
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetUsageValue(kind: u32, page: u16, collection: u16, usage: u16, value: u32, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block and report.
    unsafe { with(pp, |p| p.set_value(Place { kind, page, collection }, usage, value, list_mut(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetScaledUsageValue(kind: u32, page: u16, collection: u16, usage: u16, value: *mut i32, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report and variable.
    unsafe { with(pp, |p| p.get_scaled(Place { kind, page, collection }, usage, &mut *value, list(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetScaledUsageValue(kind: u32, page: u16, collection: u16, usage: u16, value: i32, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block and report.
    unsafe { with(pp, |p| p.set_scaled(Place { kind, page, collection }, usage, value, list_mut(report, bytes as usize))) }
}

/// `values` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsageValueArray(kind: u32, page: u16, collection: u16, usage: u16, values: *mut u8, size: u16, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report and buffer.
    unsafe { with(pp, |p| p.get_value_array(Place { kind, page, collection }, usage, list_mut(values, usize::from(size)), list(report, bytes as usize))) }
}

/// `values` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetUsageValueArray(kind: u32, page: u16, collection: u16, usage: u16, values: *const u8, size: u16, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report and buffer.
    unsafe { with(pp, |p| p.set_value_array(Place { kind, page, collection }, usage, list(values, usize::from(size)), list_mut(report, bytes as usize))) }
}

// ------------------------------------------------------ whole reports ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetData(kind: u32, data: *mut Data, length: *mut u32, pp: *const u8, report: *const u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` data.
    unsafe { with(pp, |p| p.get_data(kind, list_mut(data, *length as usize), &mut *length, list(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetData(kind: u32, data: *const Data, length: *mut u32, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block, report, and list of `length` data.
    unsafe { with(pp, |p| p.set_data(kind, list(data, *length as usize), &mut *length, list_mut(report, bytes as usize))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_InitializeReportForID(kind: u32, id: u8, pp: *const u8, report: *mut u8, bytes: u32) -> u32 {
    // SAFETY: the caller's block and report.
    unsafe { with(pp, |p| p.initialize(kind, id, list_mut(report, bytes as usize))) }
}
