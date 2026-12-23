//! The screen's modes: EnumDisplaySettings, ChangeDisplaySettings and
//! EnumDisplayDevices, over win32u's `OpListModes` and `OpSetMode`. Until
//! Phase 8's piece 23 they refuse: no mode, no device, no change.

const DISP_CHANGE_FAILED: i32 = -1;

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsA(device: usize, mode: u32, out: usize) -> i32 {
    let _ = (device, mode, out);
    0
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsW(device: usize, mode: u32, out: usize) -> i32 {
    let _ = (device, mode, out);
    0
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExA(device: usize, mode: u32, out: usize, flags: u32) -> i32 {
    let _ = (device, mode, out, flags);
    0
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExW(device: usize, mode: u32, out: usize, flags: u32) -> i32 {
    let _ = (device, mode, out, flags);
    0
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsA(mode: usize, flags: u32) -> i32 {
    let _ = (mode, flags);
    DISP_CHANGE_FAILED
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsW(mode: usize, flags: u32) -> i32 {
    let _ = (mode, flags);
    DISP_CHANGE_FAILED
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExA(device: usize, mode: usize, window: usize, flags: u32, param: usize) -> i32 {
    let _ = (device, mode, window, flags, param);
    DISP_CHANGE_FAILED
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExW(device: usize, mode: usize, window: usize, flags: u32, param: usize) -> i32 {
    let _ = (device, mode, window, flags, param);
    DISP_CHANGE_FAILED
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesA(device: usize, number: u32, out: usize, flags: u32) -> i32 {
    let _ = (device, number, out, flags);
    0
}

/// # Safety
/// None: nothing is read or written yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesW(device: usize, number: u32, out: usize, flags: u32) -> i32 {
    let _ = (device, number, out, flags);
    0
}
