//! What a program may ask to be told of: devices that come and go
//! (RegisterDeviceNotification: controllers, as WM_DEVICECHANGE), the power's
//! settings and sleep.
//!
//! Measured on Windows 11 (win/tests/c/usrmisc.c). A registration for power
//! settings or sleep is kept and nothing more: the machine neither sleeps
//! nor runs on a battery, and the screen is not turned off, so there is
//! nothing to tell.

use crate::sys::*;
use alloc::vec::Vec;

const WM_DEVICECHANGE: u32 = 0x0219;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
const DBT_DEVTYP_DEVICEINTERFACE: u32 = 5;
/// The longest a window may keep the thread that tells it.
const PATIENCE_MS: u32 = 5000;
const SMTO_ABORTIFHUNG: u32 = 2;

const DEVICE_NOTIFY_SERVICE_HANDLE: u32 = 1;
const DEVICE_NOTIFY_ALL_INTERFACE_CLASSES: u32 = 4;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_DATA: u32 = 13;
const ERROR_NOT_SUPPORTED: u32 = 50;

/// GUID_DEVINTERFACE_HID.
pub const HID: [u8; 16] = [0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30];
/// DEV_BROADCAST_DEVICEINTERFACE before the name.
const HEAD: usize = 28;

#[derive(Clone, Copy, PartialEq)]
enum What {
    /// Controllers.
    Devices { ansi: bool },
    Power,
    Sleep,
    /// Devices there are none of here.
    Nothing,
}

#[derive(Clone, Copy)]
struct Registration {
    handle: usize,
    window: usize,
    what: What,
}

static TABLE: Lock<(Vec<Registration>, usize)> = Lock::new((Vec::new(), 0));
const HANDLES: usize = 0x1000_0000;

fn add(window: usize, what: What) -> usize {
    TABLE.with(|(t, last)| {
        *last += 4;
        let handle = HANDLES + *last;
        t.push(Registration { handle, window, what });
        handle
    })
}

fn remove(handle: usize, is: impl Fn(What) -> bool) -> i32 {
    let found = TABLE.with(|(t, _)| {
        let i = t.iter().position(|r| r.handle == handle && is(r.what));
        i.map(|i| t.remove(i)).is_some()
    });
    if !found {
        set_error(ERROR_INVALID_HANDLE);
    }
    i32::from(found)
}

/// Tells who asked that the HID device `name` came or went.
pub fn hid_changed(name: &[u16], came: bool) {
    let asked: Vec<_> = TABLE.with(|(t, _)| t.iter().filter_map(|r| if let What::Devices { ansi } = r.what { Some((r.window, ansi)) } else { None }).collect());
    for (window, ansi) in asked {
        let text: Vec<u8> = if ansi { to_ansi_z(name) } else { name.iter().copied().chain([0]).flat_map(u16::to_le_bytes).collect() };
        // (Of 8-byte words, as the structure's place must be a multiple of
        // 4.)
        let bytes: Vec<u8> = [(HEAD + text.len()) as u32, DBT_DEVTYP_DEVICEINTERFACE, 0].into_iter().flat_map(u32::to_le_bytes).chain(HID).chain(text).collect();
        let data: Vec<u64> = bytes.chunks(8).map(|c| c.iter().rev().fold(0, |w, &b| w << 8 | u64::from(b))).collect();
        let what = if came { DBT_DEVICEARRIVAL } else { DBT_DEVICEREMOVECOMPLETE };
        let mut answer = 0;
        // SAFETY: the structure lives until the window has answered.
        unsafe { crate::message::SendMessageTimeoutW(window, WM_DEVICECHANGE, what, data.as_ptr() as isize, SMTO_ABORTIFHUNG, PATIENCE_MS, &mut answer) };
    }
}

/// RegisterDeviceNotification.
///
/// # Safety
/// `filter` is null or points at a DEV_BROADCAST_HDR and what follows it.
unsafe fn devices(window: usize, filter: *const u32, flags: u32, ansi: bool) -> usize {
    if filter.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if flags & DEVICE_NOTIFY_SERVICE_HANDLE != 0 {
        set_error(ERROR_NOT_SUPPORTED);
        return 0;
    }
    // SAFETY: the caller's structure: its size and its type, and for an
    // interface its class.
    let (size, kind) = unsafe { (filter.read_unaligned(), filter.add(1).read_unaligned()) };
    if kind != DBT_DEVTYP_DEVICEINTERFACE || (size as usize) < HEAD {
        set_error(ERROR_INVALID_DATA);
        return 0;
    }
    // SAFETY: as above.
    let class = unsafe { (filter.add(3) as *const [u8; 16]).read_unaligned() };
    let hid = class == HID || flags & DEVICE_NOTIFY_ALL_INTERFACE_CLASSES != 0;
    let h = add(window, if hid { What::Devices { ansi } } else { What::Nothing });
    if hid {
        crate::rawhid::watch_devices();
    }
    set_error(0);
    h
}

/// # Safety
/// `filter` is null or points at a DEV_BROADCAST_HDR and what follows it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterDeviceNotificationW(window: usize, filter: *const u32, flags: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { devices(window, filter, flags, false) }
}

/// # Safety
/// `filter` is null or points at a DEV_BROADCAST_HDR and what follows it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterDeviceNotificationA(window: usize, filter: *const u32, flags: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { devices(window, filter, flags, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterDeviceNotification(h: usize) -> i32 {
    let gone = remove(h, |w| matches!(w, What::Devices { .. } | What::Nothing));
    if gone != 0 {
        set_error(0);
    }
    gone
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterPowerSettingNotification(window: usize, setting: *const [u8; 16], _flags: u32) -> usize {
    if setting.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    set_error(0);
    add(window, What::Power)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterPowerSettingNotification(h: usize) -> i32 {
    remove(h, |w| w == What::Power)
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterSuspendResumeNotification(window: usize, _flags: u32) -> usize {
    add(window, What::Sleep)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterSuspendResumeNotification(h: usize) -> i32 {
    remove(h, |w| w == What::Sleep)
}
