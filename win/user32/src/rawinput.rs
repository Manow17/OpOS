//! Raw input: RegisterRawInputDevices, the device list with names and
//! information, and reading WM_INPUT's data (GetRawInputData,
//! GetRawInputBuffer).
//!
//! The kernel (kernel/src/gui/rawinput.rs) keeps the registrations and
//! makes the input; here are the checks of sizes and flags, and what
//! Windows tells about a device. The rules and errors are those measured
//! on Windows 11 (win/tests/c/rawreg.c and rawinput.c). Controllers are
//! `rawhid.rs`'s.

use crate::input::call;
use crate::rawhid as hid;
use crate::sys::{ERROR_INVALID_PARAMETER, set_error};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;
use opos_winabi::gui::DEVICE_USB;
use opos_winabi::rawinput::*;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOACCESS: u32 = 998;
const ERROR_INVALID_FLAGS: u32 = 1004;

/// (UINT)-1: a call failed.
const FAILED: u32 = u32::MAX;

fn fail(error: u32) -> u32 {
    set_error(error);
    FAILED
}

// ----------------------------------------------------- registrations ----

/// A flag Windows takes and forgets.
const RIDEV_IGNORED: u32 = 0x800;
const RIDEV_KNOWN: u32 = RIDEV_REMOVE
    | RIDEV_NOLEGACY
    | RIDEV_INPUTSINK
    | RIDEV_CAPTUREMOUSE
    | RIDEV_APPKEYS
    | RIDEV_IGNORED
    | RIDEV_EXINPUTSINK
    | RIDEV_DEVNOTIFY;

/// Checks one registration as Windows does and returns it with the flags
/// that count, or the error. (Whether the window is the program's is the
/// kernel's to check.)
fn checked(r: RawRegistration) -> Result<RawRegistration, u32> {
    let is = |usage| r.page == PAGE_GENERIC && r.usage == usage;
    let (mouse, keyboard) = (is(USAGE_MOUSE), is(USAGE_KEYBOARD));
    let has = |flag| r.flags & flag != 0;
    // RIDEV_NOLEGACY is RIDEV_EXCLUDE and RIDEV_PAGEONLY together.
    let mode = r.flags & RIDEV_NOLEGACY;
    let (remove, window) = (has(RIDEV_REMOVE), r.target != 0);

    if r.page == 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let capture = keyboard || (mouse && mode == RIDEV_NOLEGACY && window);
    if has(!RIDEV_KNOWN)
        || (remove && has(RIDEV_EXCLUDE))
        || (has(RIDEV_APPKEYS) && !(keyboard && mode == RIDEV_NOLEGACY))
        || (has(RIDEV_CAPTUREMOUSE) && !capture)
    {
        return Err(ERROR_INVALID_FLAGS);
    }
    if (mode == RIDEV_PAGEONLY) != (r.usage == 0)
        || (mode == RIDEV_NOLEGACY && !mouse && !keyboard)
        || (window && (remove || mode == RIDEV_EXCLUDE))
        || (!window && has(RIDEV_INPUTSINK | RIDEV_EXINPUTSINK))
    {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let flags = if remove || mode == RIDEV_EXCLUDE {
        r.flags & (RIDEV_REMOVE | RIDEV_NOLEGACY)
    } else if has(RIDEV_EXINPUTSINK) {
        r.flags & !(RIDEV_IGNORED | RIDEV_INPUTSINK)
    } else {
        r.flags & !RIDEV_IGNORED
    };
    Ok(RawRegistration { flags, ..r })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterRawInputDevices(devices: *const RawRegistration, count: u32, size: u32) -> i32 {
    if devices.is_null() || count == 0 || size as usize != size_of::<RawRegistration>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's `count` structures.
    let devices = unsafe { core::slice::from_raw_parts(devices, count as usize) };
    let list: Vec<RawRegistration> = match devices.iter().map(|d| checked(*d)).collect() {
        Ok(list) => list,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    if call(IN_RAW_REGISTER, list.as_ptr() as usize, list.len(), 0).is_err() {
        return 0;
    }
    for r in &list {
        hid::register(r.page, r.usage, r.flags, r.target as usize);
    }
    1
}

/// All of a list the kernel copies out with `op`, or the last error set.
fn kernel_list<T: Copy + Default>(op: u32) -> Result<Vec<T>, ()> {
    let mut list = vec![T::default(); 8];
    loop {
        let n = call(op, list.as_mut_ptr() as usize, list.len(), 0)? as usize;
        let fits = n <= list.len();
        list.resize(n, T::default());
        if fits {
            return Ok(list);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRegisteredRawInputDevices(devices: *mut RawRegistration, count: *mut u32, size: u32) -> u32 {
    if size as usize != size_of::<RawRegistration>() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if count.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's count.
    let count = unsafe { &mut *count };
    if !devices.is_null() && *count == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let Ok(mut list) = kernel_list::<RawRegistration>(IN_RAW_REGISTERED) else { return FAILED };
    for r in &mut list {
        r.flags &= !RIDEV_DEVNOTIFY;
    }
    // SAFETY: the caller's buffer of `count` structures, or null.
    unsafe { copy_list(devices, count, &list) }
}

/// Answers a call that lists structures: their number into `count` if
/// `to` is null or too small, else the structures; returns how many were
/// copied.
///
/// # Safety
/// `to` is null or has room for `count` elements.
unsafe fn copy_list<T: Copy>(to: *mut T, count: &mut u32, list: &[T]) -> u32 {
    let n = list.len() as u32;
    if to.is_null() {
        *count = n;
        return 0;
    }
    if *count < n {
        *count = n;
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    // SAFETY: room for `count` elements, at least `n`.
    unsafe { core::ptr::copy_nonoverlapping(list.as_ptr(), to, list.len()) };
    n
}

// ----------------------------------------------------------- devices ----

const RIM_TYPEHID: u32 = 2;

/// RAWINPUTDEVICELIST.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceEntry {
    device: usize,
    kind: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceList(list: *mut DeviceEntry, count: *mut u32, size: u32) -> u32 {
    if size as usize != size_of::<DeviceEntry>() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if count.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let Ok(mut devices) = kernel_list::<RawDevice>(IN_RAW_DEVICES) else { return FAILED };
    // Windows lists controllers first, then mice, then keyboards.
    devices.sort_by_key(|d| d.kind);
    let mut all: Vec<DeviceEntry> = hid::devices().into_iter().map(|device| DeviceEntry { device, kind: RIM_TYPEHID }).collect();
    all.extend(devices.iter().map(|d| DeviceEntry { device: d.handle as usize, kind: d.kind }));
    // SAFETY: the caller's count, and buffer of that many structures or null.
    unsafe { copy_list(list, &mut *count, &all) }
}

const RIDI_PREPARSEDDATA: u32 = 0x2000_0005;
const RIDI_DEVICENAME: u32 = 0x2000_0007;
const RIDI_DEVICEINFO: u32 = 0x2000_000B;
/// RID_DEVICE_INFO's size.
const DEVICE_INFO: usize = 32;

/// GUID_DEVINTERFACE_MOUSE and GUID_DEVINTERFACE_KEYBOARD, which end the
/// devices' names.
const MOUSE_INTERFACE: &str = "{378de44c-56ef-11d1-bc8c-00a0c91405dd}";
const KEYBOARD_INTERFACE: &str = "{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";

/// A device's name: the path of its interface, in Windows's form. The
/// instance is told by the handle. (Windows writes `&MI_nn` for each
/// interface of a device with several; which devices have several is not
/// known here, so interface 0 goes without.)
///
/// (`format!` is not used: `alloc`'s compiled code for it needs a C++
/// frame handler to link with.)
fn device_name(d: &RawDevice) -> String {
    let mouse = d.kind == TYPE_MOUSE;
    let class = if mouse { MOUSE_INTERFACE } else { KEYBOARD_INTERFACE };
    let mut name = String::new();
    // (Writing to a String does not fail.)
    let _ = if d.bus == u32::from(DEVICE_USB) {
        let _ = write!(name, r"\\?\HID#VID_{:04X}&PID_{:04X}", d.vendor, d.product);
        if d.interface != 0 {
            let _ = write!(name, "&MI_{:02X}", d.interface);
        }
        write!(name, "#7&{:x}&0&0000#{class}", d.handle)
    } else {
        let id = if mouse { "PNP0F13" } else { "PNP0303" };
        write!(name, r"\\?\ACPI#{id}#4&{:x}&0#{class}", d.handle)
    };
    name
}

/// RID_DEVICE_INFO's mouse ids (ntddmou.h): a wheel mouse at the i8042
/// or a HID one; and the flag of a horizontal wheel.
const WHEELMOUSE_I8042: u32 = 0x20;
const WHEELMOUSE_HID: u32 = 0x100;
const HORIZONTAL_WHEEL_PRESENT: u32 = 0x8000;
/// Its keyboard types: a PS/2 one of 101 or 102 keys, and a HID one.
const KEYBOARD_PS2: u32 = 4;
const KEYBOARD_HID: u32 = 0x51;

/// RID_DEVICE_INFO.
fn device_info(d: &RawDevice) -> [u32; DEVICE_INFO / 4] {
    let usb = d.bus == u32::from(DEVICE_USB);
    let size = DEVICE_INFO as u32;
    if d.kind == TYPE_MOUSE {
        let id = if usb { WHEELMOUSE_HID } else { WHEELMOUSE_I8042 };
        let wide = if d.hwheel != 0 { HORIZONTAL_WHEEL_PRESENT } else { 0 };
        // The sample rate is 0: not known.
        [size, d.kind, id | wide, d.buttons.into(), 0, d.hwheel, 0, 0]
    } else {
        let (kind, keys) = if usb { (KEYBOARD_HID, 128) } else { (KEYBOARD_PS2, 101) };
        // Subtype 0, scan code mode 1, 12 function keys, 3 indicators.
        [size, d.kind, kind, 0, 1, 12, 3, keys]
    }
}

/// What GetRawInputDeviceInfo tells with `command` about a device (a name
/// as UTF-16 with its NUL), or the error.
fn information(device: usize, command: u32) -> Result<Vec<u8>, u32> {
    let known = kernel_list::<RawDevice>(IN_RAW_DEVICES).unwrap_or_default();
    let Some(d) = known.iter().find(|d| d.handle as usize == device) else {
        let mut data = vec![0; hid::info(device, command, &mut [])? as usize];
        hid::info(device, command, &mut data)?;
        return Ok(data);
    };
    match command {
        RIDI_DEVICENAME => Ok(device_name(d).encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()),
        RIDI_DEVICEINFO => Ok(device_info(d).into_iter().flat_map(u32::to_le_bytes).collect()),
        // Only controllers have any.
        RIDI_PREPARSEDDATA => Ok(Vec::new()),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceInfoW(device: usize, command: u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's pointers.
    unsafe { get_device_info(device, command, data, size, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceInfoA(device: usize, command: u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's pointers.
    unsafe { get_device_info(device, command, data, size, false) }
}

/// GetRawInputDeviceInfo. A name's size is in characters, but the ANSI
/// call asks for twice as many as it needs.
///
/// # Safety
/// `size` is null or valid; `data` is null or has room for `size` bytes
/// (characters for a name).
unsafe fn get_device_info(device: usize, command: u32, data: *mut u8, size: *mut u32, wide: bool) -> u32 {
    let info = match information(device, command) {
        Ok(info) => info,
        Err(e) => return fail(e),
    };
    if size.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's size.
    let size = unsafe { &mut *size };
    if command != RIDI_DEVICENAME {
        if command == RIDI_DEVICEINFO && !data.is_null() && *size as usize > DEVICE_INFO {
            return fail(ERROR_INVALID_PARAMETER);
        }
        // SAFETY: the caller's buffer of `size` bytes, or null.
        return unsafe { copy_data(data, size, &info) };
    }
    let units = (info.len() / 2) as u32;
    if data.is_null() || *size < units {
        *size = if wide { units } else { 2 * units };
        return if data.is_null() { 0 } else { fail(ERROR_INSUFFICIENT_BUFFER) };
    }
    if wide {
        // SAFETY: the caller's buffer of `size` UTF-16 units.
        unsafe { core::ptr::copy_nonoverlapping(info.as_ptr(), data, info.len()) };
    } else {
        for (i, unit) in info.chunks_exact(2).enumerate() {
            // SAFETY: the caller's buffer of `size` bytes. (The names are ASCII.)
            unsafe { data.add(i).write(unit[0]) };
        }
    }
    units
}

/// Answers a call for a block of data: its size into `size` if `to` is
/// null or too small, else the data; returns the bytes copied.
///
/// # Safety
/// `to` is null or has room for `size` bytes.
unsafe fn copy_data(to: *mut u8, size: &mut u32, data: &[u8]) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { copy_list(to, size, data) }
}

// ------------------------------------------------------------- input ----

const RID_INPUT: u32 = 0x1000_0003;
const RID_HEADER: u32 = 0x1000_0005;

/// The RAWINPUT of a WM_INPUT's handle.
fn input_of(handle: usize) -> Option<Vec<u8>> {
    let mut data = vec![0; RAW_MAX];
    if let Ok(n) = call(IN_RAW_DATA, handle, data.as_mut_ptr() as usize, 0) {
        data.truncate(n as usize);
        return Some(data);
    }
    let mut data = vec![0; hid::input(handle, RID_INPUT, &mut [])? as usize];
    hid::input(handle, RID_INPUT, &mut data)?;
    Some(data)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputData(handle: usize, command: u32, data: *mut u8, size: *mut u32, header: u32) -> u32 {
    if header as usize != RAW_HEADER {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let Some(input) = input_of(handle) else { return fail(ERROR_INVALID_HANDLE) };
    let part = match command {
        RID_INPUT => &input[..],
        RID_HEADER => &input[..RAW_HEADER],
        _ => return fail(ERROR_INVALID_PARAMETER),
    };
    if size.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's size, and buffer of that many bytes or null.
    unsafe { copy_data(data, &mut *size, part) }
}

/// The size of the first RAWINPUT that waits (0: none does).
fn first_waiting() -> u32 {
    call(IN_RAW_BUFFER, 0, 0, 0).unwrap_or(0) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputBuffer(data: *mut u8, size: *mut u32, header: u32) -> u32 {
    if size.is_null() || header as usize != RAW_HEADER {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's size.
    let size = unsafe { &mut *size };
    if data.is_null() {
        *size = first_waiting();
        return 0;
    }
    if !(data as usize).is_multiple_of(4) && first_waiting() != 0 {
        return fail(ERROR_NOACCESS);
    }
    loop {
        match call(IN_RAW_BUFFER, data as usize, *size as usize, 0) {
            Err(()) => return FAILED,
            Ok(0) => {}
            Ok(n) => return n as u32,
        }
        // Nothing waited, or the first did not fit.
        let first = first_waiting();
        if first == 0 {
            *size = 0;
            return 0;
        }
        if first > *size {
            *size = first;
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        // It came in between and fits.
    }
}

/// Does nothing, as on Windows, but check the header's size.
#[unsafe(no_mangle)]
pub extern "system" fn DefRawInputProc(_input: usize, _count: i32, header: u32) -> isize {
    if header as usize == RAW_HEADER { 0 } else { -1 }
}
