//! The computer's name: GetComputerName and GetComputerNameEx.
//!
//! The name is the host name the network uses, the registry value `Hostname`
//! of `Tcpip\Parameters`; the NetBIOS name is that in capitals, at most 15
//! letters long. The computer belongs to no domain.
//!
//! Measured on Windows 11 (k32name.c): a buffer that is too short gives the
//! length with the NUL, and ERROR_BUFFER_OVERFLOW from GetComputerName but
//! ERROR_MORE_DATA from GetComputerNameEx.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, refuse};
use crate::nls::to_ansi;
use crate::nt::{self, ObjectAttributes, UnicodeString};
use crate::out::sized;
use alloc::vec::Vec;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_BUFFER_OVERFLOW: u32 = 111;
const ERROR_MORE_DATA: u32 = 234;

const KEY: &str = "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters";
const VALUE: &str = "Hostname";
/// What the kernel calls a computer without a name.
const UNNAMED: &str = "OPOS";
const KEY_QUERY_VALUE: u32 = 1;
const KEY_VALUE_PARTIAL_INFORMATION: u32 = 2;
/// The longest name of a DNS host, in letters, and of a NetBIOS one.
const MAX_HOST: usize = 63;
const MAX_NETBIOS: usize = 15;

/// KEY_VALUE_PARTIAL_INFORMATION with room for a name.
#[repr(C)]
struct Value {
    title_index: u32,
    kind: u32,
    /// In bytes.
    length: u32,
    data: [u16; MAX_HOST + 1],
}

fn registry_name() -> Option<Vec<u16>> {
    let path: Vec<u16> = KEY.encode_utf16().collect();
    let value: Vec<u16> = VALUE.encode_utf16().collect();
    let path = UnicodeString::new(&path);
    let value = UnicodeString::new(&value);
    let mut info = Value { title_index: 0, kind: 0, length: 0, data: [0; MAX_HOST + 1] };
    let mut key = 0usize;
    let mut length = 0u32;
    // SAFETY: plain calls with valid pointers; the key is closed again.
    let status = unsafe {
        if nt::NtOpenKey(&mut key, KEY_QUERY_VALUE, &ObjectAttributes::new(&path, false)) < 0 {
            return None;
        }
        let s = nt::NtQueryValueKey(key, &value, KEY_VALUE_PARTIAL_INFORMATION, &raw mut info as *mut u8, size_of::<Value>() as u32, &mut length);
        nt::NtClose(key);
        s
    };
    if status < 0 {
        return None;
    }
    let name = info.data.iter().take(info.length as usize / 2).take_while(|&&c| c != 0).copied().collect::<Vec<u16>>();
    (!name.is_empty()).then_some(name)
}

fn host_name() -> Vec<u16> {
    registry_name().unwrap_or_else(|| UNNAMED.encode_utf16().collect())
}

fn netbios_name() -> Vec<u16> {
    host_name().iter().take(MAX_NETBIOS).map(|&c| crate::path::upper(c)).collect()
}

/// The name of COMPUTER_NAME_FORMAT `kind`.
fn name(kind: u32) -> Option<Vec<u16>> {
    match kind {
        // ComputerNameNetBIOS, ComputerNamePhysicalNetBIOS
        0 | 4 => Some(netbios_name()),
        // ...DnsHostname and ...DnsFullyQualified, without a domain the same
        1 | 3 | 5 | 7 => Some(host_name()),
        // ...DnsDomain
        2 | 6 => Some(Vec::new()),
        _ => {
            SetLastError(ERROR_INVALID_PARAMETER);
            None
        }
    }
}

/// # Safety
/// `size` is writable; `buf` is null or has `*size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameW(buf: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { sized(&netbios_name(), buf, size, ERROR_BUFFER_OVERFLOW) }
}

/// # Safety
/// `size` is writable; `buf` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameA(buf: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { sized(&to_ansi(&netbios_name()), buf, size, ERROR_BUFFER_OVERFLOW) }
}

/// # Safety
/// `size` is writable; `buf` is null or has `*size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameExW(kind: u32, buf: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    name(kind).map_or(0, |n| unsafe { sized(&n, buf, size, ERROR_MORE_DATA) })
}

/// # Safety
/// `size` is writable; `buf` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameExA(kind: u32, buf: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    name(kind).map_or(0, |n| unsafe { sized(&to_ansi(&n), buf, size, ERROR_MORE_DATA) })
}

/// The name is the administrator's to set, in the settings; Windows refuses a
/// program without those rights in the same way.
///
/// # Safety
/// `name` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetComputerNameExW(kind: u32, name: *const u16) -> i32 {
    // The physical names are the ones that can be set, but for the full one.
    refuse(if name.is_null() || !(4..=6).contains(&kind) { ERROR_INVALID_PARAMETER } else { ERROR_ACCESS_DENIED })
}
