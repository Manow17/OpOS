//! Lists of devices and of their interfaces: strings one behind the other,
//! an empty one at the end.

use crate::cr;
use crate::node::{ROOT_ID, locate};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_shelltext::{Unit, same, utf16};

/// CM_GETIDLIST_FILTER_*: what the filter names.
const ENUMERATOR: u32 = 1;
const SERVICE: u32 = 2;
/// The devices that go, are powered or are carried with one.
const RELATIONS: u32 = 0x7C;
const CLASS: u32 = 0x200;
const PRESENT: u32 = 0x100;
const ALL: u32 = 0x1000_0040 | ENUMERATOR | SERVICE | RELATIONS | CLASS | PRESENT;

/// Whether a text is a GUID in braces.
fn is_guid(s: &[u16]) -> bool {
    const FORM: &str = "{00000000-0000-0000-0000-000000000000}";
    let digit = |c: u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_hexdigit());
    s.len() == FORM.len() && s.iter().zip(FORM.bytes()).all(|(&c, form)| if form == b'0' { digit(c) } else { c == u16::from(form) })
}

/// The devices that fit, as a list.
fn devices(filter: &[u16], flags: u32) -> Result<Vec<u16>, u32> {
    if flags & !ALL != 0 {
        return Err(cr::INVALID_FLAG);
    }
    let wants = flags & (ENUMERATOR | SERVICE | RELATIONS | CLASS);
    if wants != 0 && filter.is_empty() {
        return Err(cr::INVALID_POINTER);
    }
    let root = utf16(ROOT_ID);
    let enumerator = root.split(|&c| c == u16::from(b'\\')).next().unwrap_or_default();
    let fits = match wants {
        0 => true,
        ENUMERATOR => same(filter, enumerator),
        // The root has neither service nor class.
        SERVICE => false,
        CLASS if is_guid(filter) => false,
        CLASS => return Err(cr::INVALID_DATA),
        _ => locate(filter).map_err(|_| cr::NO_SUCH_VALUE).map(|_| false)?,
    };
    Ok(if fits { [root.as_slice(), &[0, 0]].concat() } else { alloc::vec![0] })
}

/// # Safety
/// `size` is null or writable; `filter` is null or NUL-terminated.
unsafe fn devices_size<T: Unit>(size: *mut u32, filter: *const T, flags: u32) -> Result<(), u32> {
    if size.is_null() {
        return Err(cr::INVALID_POINTER);
    }
    // SAFETY: the caller's word.
    unsafe {
        size.write(0);
        size.write(devices(&T::read(filter), flags)?.len() as u32);
    }
    Ok(())
}

/// # Safety
/// `to` is null or has `room` units; `filter` is null or NUL-terminated.
unsafe fn devices_list<T: Unit>(filter: *const T, to: *mut T, room: u32, flags: u32) -> Result<(), u32> {
    if to.is_null() || room == 0 {
        return Err(cr::INVALID_POINTER);
    }
    // SAFETY: the caller's word.
    let (filter, to) = unsafe { (T::read(filter), core::slice::from_raw_parts_mut(to, room as usize)) };
    let list = T::of(&devices(&filter, flags)?);
    to[0] = T::default();
    to.get_mut(..list.len()).ok_or(cr::BUFFER_SMALL)?.copy_from_slice(&list);
    Ok(())
}

/// How long the list is, the last NUL with it.
///
/// # Safety
/// `size` is null or writable; `filter` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_List_SizeA(size: *mut u32, filter: *const u8, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { devices_size(size, filter, flags) })
}

/// # Safety
/// As [`CM_Get_Device_ID_List_SizeA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_List_SizeW(size: *mut u32, filter: *const u16, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { devices_size(size, filter, flags) })
}

/// The identifiers of all devices, or of those that fit the filter.
///
/// # Safety
/// `to` is null or has `room` bytes; `filter` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_ListA(filter: *const u8, to: *mut u8, room: u32, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { devices_list(filter, to, room, flags) })
}

/// # Safety
/// `to` is null or has `room` units; `filter` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_ListW(filter: *const u16, to: *mut u16, room: u32, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { devices_list(filter, to, room, flags) })
}

/// No device has an interface: the list is its end.
///
/// # Safety
/// `size` is null or writable.
unsafe fn interfaces_size(size: *mut u32, class: *const c_void) -> u32 {
    if size.is_null() || class.is_null() {
        return cr::INVALID_POINTER;
    }
    // SAFETY: the caller's word.
    unsafe { size.write(1) };
    cr::SUCCESS
}

/// # Safety
/// `to` is null or has `room` units.
unsafe fn interfaces<T: Unit>(class: *const c_void, to: *mut T, room: u32) -> u32 {
    if class.is_null() || to.is_null() || room == 0 {
        return cr::INVALID_POINTER;
    }
    // SAFETY: the caller's word.
    unsafe { to.write(T::default()) };
    cr::SUCCESS
}

/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_List_SizeA(
    size: *mut u32,
    class: *const c_void,
    _device: *const u8,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    unsafe { interfaces_size(size, class) }
}

/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_List_SizeW(
    size: *mut u32,
    class: *const c_void,
    _device: *const u16,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    unsafe { interfaces_size(size, class) }
}

/// # Safety
/// `to` is null or has `room` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_ListA(
    class: *const c_void,
    _device: *const u8,
    to: *mut u8,
    room: u32,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    unsafe { interfaces(class, to, room) }
}

/// # Safety
/// `to` is null or has `room` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_ListW(
    class: *const c_void,
    _device: *const u16,
    to: *mut u16,
    room: u32,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    unsafe { interfaces(class, to, room) }
}

/// Every interface is one that is not there.
///
/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_PropertyW(
    interface: *const u16,
    key: *const c_void,
    _kind: *mut u32,
    _to: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if interface.is_null() || key.is_null() || size.is_null() {
        return cr::INVALID_POINTER;
    }
    cr::NO_SUCH_INTERFACE
}

/// Whether a text is an interface's path: `\\?\`, a name, `#{class}`.
fn is_path(path: &[u16]) -> bool {
    /// Units of `#{class}`.
    const CLASS: usize = 39;
    let at = |i: usize| path.get(i).and_then(|&c| u8::try_from(c).ok()).unwrap_or(0);
    let Some(class) = path.len().checked_sub(CLASS) else { return false };
    let begins = at(0) == b'\\' && matches!(at(1), b'\\' | b'?') && at(2) == b'?' && at(3) == b'\\';
    begins && class > 4 && at(class) == b'#' && at(class + 1) == b'{' && at(path.len() - 1) == b'}'
}

/// The key of an interface: it has none, for it is not there.
///
/// # Safety
/// `interface` is null or NUL-terminated, `key` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Open_Device_Interface_KeyW(interface: *const u16, _access: u32, _how: u32, key: *mut usize, flags: u32) -> u32 {
    if interface.is_null() || key.is_null() {
        return cr::INVALID_POINTER;
    }
    if flags != 0 {
        return cr::INVALID_FLAG;
    }
    // SAFETY: the caller's word.
    unsafe {
        key.write(0);
        if is_path(opos_shelltext::wide(interface)) { cr::NO_SUCH_KEY } else { cr::INVALID_DATA }
    }
}
