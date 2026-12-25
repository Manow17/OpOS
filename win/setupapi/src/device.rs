//! What is asked of one device or interface of a list. The lists are empty,
//! so whatever a program passes is none of theirs: ERROR_INVALID_PARAMETER,
//! as on Windows for a device of another list.

use crate::set::known;
use crate::sys::{ERROR_INVALID_PARAMETER, ERROR_INVALID_USER_BUFFER, INVALID_HANDLE_VALUE, or, status};
use core::ffi::c_void;

/// The list's handle is wrong, or else the device.
fn no_device(set: usize) -> i32 {
    status(known(set).and(Err(ERROR_INVALID_PARAMETER)))
}

/// Functions that differ only in what they would do with the device.
macro_rules! none {
    ($($name:ident($($argument:ty),*);)*) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "system" fn $name(set: usize $(, _: $argument)*) -> i32 {
                no_device(set)
            }
        )*
    };
}

none! {
    SetupDiGetDeviceInterfaceDetailA(*const c_void, *mut c_void, u32, *mut u32, *mut c_void);
    SetupDiGetDeviceInterfaceDetailW(*const c_void, *mut c_void, u32, *mut u32, *mut c_void);
    SetupDiGetDeviceInstanceIdA(*const c_void, *mut u8, u32, *mut u32);
    SetupDiGetDeviceInstanceIdW(*const c_void, *mut u16, u32, *mut u32);
    SetupDiGetDeviceRegistryPropertyA(*const c_void, u32, *mut u32, *mut u8, u32, *mut u32);
    SetupDiGetDeviceRegistryPropertyW(*const c_void, u32, *mut u32, *mut u8, u32, *mut u32);
    SetupDiSetDeviceRegistryPropertyA(*mut c_void, u32, *const u8, u32);
    SetupDiSetDeviceRegistryPropertyW(*mut c_void, u32, *const u8, u32);
    SetupDiGetDevicePropertyW(*const c_void, *const c_void, *mut u32, *mut u8, u32, *mut u32, u32);
    SetupDiGetDeviceInterfacePropertyW(*const c_void, *const c_void, *mut u32, *mut u8, u32, *mut u32, u32);
    SetupDiSetClassInstallParamsA(*mut c_void, *const c_void, u32);
    SetupDiSetClassInstallParamsW(*mut c_void, *const c_void, u32);
    SetupDiRemoveDevice(*mut c_void);
}

/// The device's key in the registry.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenDevRegKey(
    set: usize,
    _device: *const c_void,
    _scope: u32,
    _profile: u32,
    _kind: u32,
    _access: u32,
) -> usize {
    or(known(set).and(Err(ERROR_INVALID_PARAMETER)), INVALID_HANDLE_VALUE)
}

/// Asks a class's installer to do something with a device.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDiCallClassInstaller(_what: u32, set: usize, _device: *const c_void) -> i32 {
    no_device(set)
}

/// SP_DEVINSTALL_PARAMS's sizes with paths in bytes and in UTF-16.
const PARAMS_A: usize = 320;
const PARAMS_W: usize = 584;

/// How the list's devices are installed: nothing is set.
///
/// # Safety
/// `to` is null or as many bytes as its first field says.
unsafe fn params(set: usize, device: *const c_void, to: *mut u32, size: usize) -> i32 {
    status(known(set).and_then(|()| {
        if !device.is_null() || to.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe {
            if to.read() as usize != size {
                return Err(ERROR_INVALID_USER_BUFFER);
            }
            to.cast::<u8>().add(size_of::<u32>()).write_bytes(0, size - size_of::<u32>());
        }
        Ok(())
    }))
}

/// # Safety
/// `to` is null or as many bytes as its first field says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInstallParamsA(set: usize, device: *const c_void, to: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { params(set, device, to, PARAMS_A) }
}

/// # Safety
/// `to` is null or as many bytes as its first field says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInstallParamsW(set: usize, device: *const c_void, to: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { params(set, device, to, PARAMS_W) }
}
