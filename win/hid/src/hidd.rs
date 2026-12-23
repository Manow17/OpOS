//! The HidD_* functions: HidD_GetHidGuid, and the ones that need an open
//! HID device. No handle on OpOS is one, so those fail with the errors
//! measured on Windows 11 for other handles (win/tests/c/hidnone.c), and
//! leave the caller's buffers alone, but for HidD_GetConfiguration.

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFileType(handle: usize) -> u32;
    fn SetLastError(error: u32);
}

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;

const FILE_TYPE_UNKNOWN: u32 = 0;
const FILE_TYPE_DISK: u32 = 1;

/// HIDD_CONFIGURATION.
#[repr(C)]
pub struct Configuration {
    /// Says that HidD_GetConfiguration filled it.
    cookie: usize,
    size: u32,
    ring_buffer_size: u32,
}

/// GUID_DEVINTERFACE_HID, {4d1e55b2-f16f-11cf-88cb-001111000030}.
const HID_INTERFACE: [u8; 16] = [0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30];

/// Sets the last error and returns FALSE.
fn fail(error: u32) -> u8 {
    // SAFETY: a plain call.
    unsafe { SetLastError(error) };
    0
}

/// Fails as the driver of whatever `device` is does when it is asked
/// something only a HID device knows.
fn refuse(device: usize) -> u8 {
    // SAFETY: a plain call; any value may be asked about.
    fail(match unsafe { GetFileType(device) } {
        FILE_TYPE_UNKNOWN => ERROR_INVALID_HANDLE,
        FILE_TYPE_DISK => ERROR_INVALID_PARAMETER,
        _ => ERROR_INVALID_FUNCTION,
    })
}

/// Functions that ask the device in their first argument and have nothing
/// to do with the others. (The caller cleans those up on x64.)
macro_rules! refused {
    ($($name:ident)*) => {
        $(#[unsafe(no_mangle)]
        pub extern "system" fn $name(device: usize) -> u8 {
            refuse(device)
        })*
    };
}

refused! {
    HidD_FlushQueue
    HidD_GetAttributes
    HidD_GetFeature
    HidD_GetIndexedString
    HidD_GetInputReport
    HidD_GetManufacturerString
    HidD_GetMsGenreDescriptor
    HidD_GetNumInputBuffers
    HidD_GetPhysicalDescriptor
    HidD_GetPreparsedData
    HidD_GetProductString
    HidD_GetSerialNumberString
    HidD_SetFeature
    HidD_SetNumInputBuffers
    HidD_SetOutputReport
}

/// The cookie a configuration must have: as on Windows, the address of the
/// function that gives it.
fn cookie() -> usize {
    HidD_GetConfiguration as *const () as usize
}

/// The cookie is written before the device is asked for the rest.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetConfiguration(device: usize, configuration: *mut Configuration, length: u32) -> u8 {
    if (length as usize) < size_of::<Configuration>() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's structure of `length` bytes.
    unsafe { (&raw mut (*configuration).cookie).write_unaligned(cookie()) };
    refuse(device)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_SetConfiguration(device: usize, configuration: *const Configuration, length: u32) -> u8 {
    // SAFETY: the caller's structure of `length` bytes.
    let given = (length as usize) >= size_of::<Configuration>() && unsafe { (&raw const (*configuration).cookie).read_unaligned() } == cookie();
    if given { refuse(device) } else { fail(ERROR_INVALID_PARAMETER) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetHidGuid(guid: *mut [u8; 16]) {
    // SAFETY: the caller's GUID.
    unsafe { guid.write(HID_INTERFACE) };
}

/// Only HidD_GetPreparsedData's blocks are freed here, and it gives none.
/// (The last error stays, as on Windows for a block that is no such one.)
#[unsafe(no_mangle)]
pub extern "system" fn HidD_FreePreparsedData(_preparsed: usize) -> u8 {
    0
}
