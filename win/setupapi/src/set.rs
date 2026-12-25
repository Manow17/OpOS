//! Lists of devices. They are always empty.

use crate::sys::{
    ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_ITEMS, INVALID_HANDLE_VALUE, Table, or, status,
};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_shelltext::{Lock, Unit};

pub type Guid = [u8; 16];

/// SetupAPI's own errors.
const ERROR_NO_ASSOCIATED_CLASS: u32 = 0xE000_0200;
const ERROR_INVALID_DEVINST_NAME: u32 = 0xE000_0205;
const ERROR_NO_SUCH_DEVINST: u32 = 0xE000_020B;
const ERROR_MACHINE_UNAVAILABLE: u32 = 0xE000_0222;
const ERROR_NO_SUCH_DEVICE_INTERFACE: u32 = 0xE000_0225;

/// DIGCF_ALLCLASSES and DIGCF_DEVICEINTERFACE.
const ALL_CLASSES: u32 = 4;
const INTERFACES: u32 = 0x10;

struct Set {
    /// The class all its devices would have.
    class: Option<Guid>,
}

static SETS: Lock<Table<Set>> = Lock::new(Table::new(0x0D1_0010));

/// Whether a handle is a list's.
pub fn known(set: usize) -> Result<(), u32> {
    SETS.lock().get(set).map(|_| ())
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(node: *mut u32, id: *const u16, flags: u32) -> u32;
}

/// Whether a text has the form of a device's identifier.
fn is_id(id: &[u16]) -> bool {
    const INVALID_DEVICE_ID: u32 = 0x1E;
    let mut node = 0;
    // SAFETY: a writable place, a NUL-terminated text.
    unsafe { CM_Locate_DevNodeW(&mut node, opos_shelltext::zero_ended(id).as_ptr(), 0) != INVALID_DEVICE_ID }
}

/// The list of the devices that are asked for: a new one, or `into`.
fn devices(class: Option<Guid>, enumerator: Vec<u16>, flags: u32, into: usize) -> Result<usize, u32> {
    if class.is_none() && flags & ALL_CLASSES == 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if into != 0 {
        return known(into).map(|()| into);
    }
    // Interfaces are asked of one device, not of an enumerator.
    if flags & INTERFACES != 0 && !enumerator.is_empty() && !is_id(&enumerator) {
        return Err(ERROR_INVALID_DATA);
    }
    let class = class.filter(|_| flags & (ALL_CLASSES | INTERFACES) == 0);
    Ok(SETS.lock().add(Set { class }))
}

/// Other computers cannot be asked.
///
/// # Safety
/// `machine` is null or NUL-terminated.
unsafe fn here<T: Unit>(machine: *const T) -> Result<(), u32> {
    // SAFETY: the caller's word.
    if unsafe { T::read(machine) }.is_empty() { Ok(()) } else { Err(ERROR_MACHINE_UNAVAILABLE) }
}

/// # Safety
/// `class` is null or a GUID; `enumerator` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsA(class: *const Guid, enumerator: *const u8, _window: usize, flags: u32) -> usize {
    // SAFETY: the caller's word.
    or(unsafe { devices(class.as_ref().copied(), Unit::read(enumerator), flags, 0) }, INVALID_HANDLE_VALUE)
}

/// # Safety
/// As [`SetupDiGetClassDevsA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsW(class: *const Guid, enumerator: *const u16, _window: usize, flags: u32) -> usize {
    // SAFETY: the caller's word.
    or(unsafe { devices(class.as_ref().copied(), Unit::read(enumerator), flags, 0) }, INVALID_HANDLE_VALUE)
}

/// # Safety
/// As [`SetupDiGetClassDevsA`]; `machine` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsExA(
    class: *const Guid,
    enumerator: *const u8,
    _window: usize,
    flags: u32,
    into: usize,
    machine: *const u8,
    _reserved: usize,
) -> usize {
    // SAFETY: the caller's word.
    let set = unsafe { here(machine).and_then(|()| devices(class.as_ref().copied(), Unit::read(enumerator), flags, into)) };
    or(set, INVALID_HANDLE_VALUE)
}

/// # Safety
/// As [`SetupDiGetClassDevsExA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsExW(
    class: *const Guid,
    enumerator: *const u16,
    _window: usize,
    flags: u32,
    into: usize,
    machine: *const u16,
    _reserved: usize,
) -> usize {
    // SAFETY: the caller's word.
    let set = unsafe { here(machine).and_then(|()| devices(class.as_ref().copied(), Unit::read(enumerator), flags, into)) };
    or(set, INVALID_HANDLE_VALUE)
}

/// # Safety
/// `class` is null or a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoList(class: *const Guid, _window: usize) -> usize {
    // SAFETY: the caller's word.
    let class = unsafe { class.as_ref().copied() };
    or(Ok(SETS.lock().add(Set { class })), INVALID_HANDLE_VALUE)
}

/// # Safety
/// `class` is null or a GUID; `machine` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoListExW(
    class: *const Guid,
    _window: usize,
    machine: *const u16,
    _reserved: usize,
) -> usize {
    // SAFETY: the caller's word.
    let class = unsafe { here(machine).map(|()| class.as_ref().copied()) };
    or(class.map(|class| SETS.lock().add(Set { class })), INVALID_HANDLE_VALUE)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiDestroyDeviceInfoList(set: usize) -> i32 {
    status(SETS.lock().remove(set))
}

/// # Safety
/// `class` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInfoListClass(set: usize, class: *mut Guid) -> i32 {
    let found = SETS.lock().get(set).and_then(|set| set.class.ok_or(ERROR_NO_ASSOCIATED_CLASS));
    status(found.and_then(|found| {
        if class.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe { class.write(found) };
        Ok(())
    }))
}

/// The list is at its end from the start.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDiEnumDeviceInfo(set: usize, _index: u32, _device: *mut c_void) -> i32 {
    status(known(set).and(Err(ERROR_NO_MORE_ITEMS)))
}

/// Also at its end; a device to look at cannot be one of the list's.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDiEnumDeviceInterfaces(
    set: usize,
    device: *const c_void,
    _class: *const Guid,
    _index: u32,
    _interface: *mut c_void,
) -> i32 {
    status(known(set).and(Err(if device.is_null() { ERROR_NO_MORE_ITEMS } else { ERROR_INVALID_PARAMETER })))
}

/// Takes a device into the list: there is none with that name.
fn open_device(set: usize, id: &[u16]) -> i32 {
    status(known(set).and(Err(if is_id(id) { ERROR_NO_SUCH_DEVINST } else { ERROR_INVALID_DEVINST_NAME })))
}

/// # Safety
/// `id` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInfoA(set: usize, id: *const u8, _window: usize, _flags: u32, _device: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    open_device(set, &unsafe { Unit::read(id) })
}

/// # Safety
/// `id` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInfoW(set: usize, id: *const u16, _window: usize, _flags: u32, _device: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    open_device(set, &unsafe { Unit::read(id) })
}

fn open_interface(set: usize, no_path: bool) -> i32 {
    status(known(set).and(Err(if no_path { ERROR_INVALID_PARAMETER } else { ERROR_NO_SUCH_DEVICE_INTERFACE })))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenDeviceInterfaceA(set: usize, path: *const u8, _flags: u32, _interface: *mut c_void) -> i32 {
    open_interface(set, path.is_null())
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenDeviceInterfaceW(set: usize, path: *const u16, _flags: u32, _interface: *mut c_void) -> i32 {
    open_interface(set, path.is_null())
}
