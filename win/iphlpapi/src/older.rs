//! IP Helper's older questions about interfaces and addresses: GetIfEntry,
//! GetInterfaceInfo, IpReleaseAddress, IpRenewAddress, and next to them
//! GetUnicastIpAddressTable, ConvertLengthToIpv4Mask and the thread's
//! network compartment.
//!
//! Measured on Windows 11 (`iphlpold.c`): an interface that is not there is
//! ERROR_FILE_NOT_FOUND to GetIfEntry and ERROR_INVALID_PARAMETER to the
//! lease calls; a prefix over 32 has the mask of ones and
//! ERROR_INVALID_PARAMETER; every thread is in compartment 1 and may not
//! leave it.

use crate::nt::{self, State};
use crate::*;
use opos_winabi::afd::IF_UP;

const ERROR_ACCESS_DENIED: u32 = 5;

/// `\DEVICE\TCPIP_{GUID}`, as the older calls name an interface, in 128 or
/// 256 characters.
fn device_name(i: &NetInterface) -> Vec<u8> {
    let name = alloc::format!("\\DEVICE\\TCPIP_{}\0", guid_text(&i.guid));
    name.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

// ------------------------------------------------------ interfaces ----

/// A MIB_IFROW.
fn if_row(i: &NetInterface) -> [u8; 860] {
    const ADMIN_UP: u32 = 1;
    const DISCONNECTED: u32 = 2;
    const OPERATIONAL: u32 = 5;
    let mut b = [0u8; 860];
    let name = device_name(i);
    b[..name.len()].copy_from_slice(&name);
    let state = if i.flags & IF_UP != 0 { OPERATIONAL } else { DISCONNECTED };
    let speed = u32::try_from(link_speed(i)).unwrap_or(u32::MAX);
    let description = i.description();
    // (Counters of 32 bits: they wrap.)
    let words = [
        (512, i.index),
        (516, i.if_type),
        (520, 1500),
        (524, speed),
        (528, i.mac_len),
        (540, ADMIN_UP),
        (544, state),
        (552, i.rx_bytes as u32),
        (556, i.rx_frames as u32),
        (568, i.rx_errors as u32),
        (576, i.tx_bytes as u32),
        (580, i.tx_frames as u32),
        (588, i.tx_discards as u32),
        (592, i.tx_errors as u32),
        (600, description.len() as u32 + 1),
    ];
    for (at, v) in words {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b[532..540].copy_from_slice(&i.mac);
    b[604..604 + description.len()].copy_from_slice(description);
    b
}

/// GetIfEntry: the MIB_IFROW of the interface its index names.
///
/// # Safety
/// `row` is null or the caller's MIB_IFROW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry(row: *mut u8) -> u32 {
    if row.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's row.
    let index = unsafe { (row.add(512) as *const u32).read_unaligned() };
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let Some(i) = s.by_index(index) else { return ERROR_FILE_NOT_FOUND };
    // SAFETY: as above.
    unsafe { write_bytes(row, &if_row(i)) };
    NO_ERROR
}

/// GetInterfaceInfo: index and name of every interface but the loopback one.
///
/// # Safety
/// `info` has room for `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetInterfaceInfo(info: *mut u8, size: *mut u32) -> u32 {
    const ROW: usize = 4 + 2 * 128;
    if size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let list: Vec<&NetInterface> = s.interfaces.iter().filter(|i| !is_loopback(i)).collect();
    if list.is_empty() {
        return ERROR_NO_DATA;
    }
    let need = 4 + list.len() * ROW;
    // SAFETY: the caller's size and, if that is enough, block.
    unsafe {
        let room = size.read_unaligned() as usize;
        size.write_unaligned(need as u32);
        if info.is_null() || room < need {
            return ERROR_INSUFFICIENT_BUFFER;
        }
        write_bytes(info, &alloc::vec![0; need]);
        write_bytes(info, &(list.len() as u32).to_le_bytes());
        for (k, i) in list.into_iter().enumerate() {
            write_bytes(info.add(4 + k * ROW), &i.index.to_le_bytes());
            write_bytes(info.add(8 + k * ROW), &device_name(i));
        }
    }
    NO_ERROR
}

// ---------------------------------------------------------- leases ----

/// The index in an IP_ADAPTER_INDEX_MAP, if that interface has a lease.
///
/// # Safety
/// `map` is null or the caller's IP_ADAPTER_INDEX_MAP.
unsafe fn leased(map: *const u32) -> Option<u32> {
    if map.is_null() {
        return None;
    }
    // SAFETY: the caller's structure.
    let index = unsafe { map.read_unaligned() };
    let s = State::read()?;
    s.by_index(index).filter(|i| !is_loopback(i)).map(|i| i.index)
}

/// IpReleaseAddress. The kernel cannot give a lease back early.
///
/// # Safety
/// `map` is null or the caller's IP_ADAPTER_INDEX_MAP.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IpReleaseAddress(map: *const u32) -> u32 {
    // SAFETY: passed on.
    if unsafe { leased(map) }.is_some() { ERROR_NOT_SUPPORTED } else { ERROR_INVALID_PARAMETER }
}

/// IpRenewAddress: the interface's configuration is applied anew, which
/// asks the DHCP server again.
///
/// # Safety
/// `map` is null or the caller's IP_ADAPTER_INDEX_MAP.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IpRenewAddress(map: *const u32) -> u32 {
    // SAFETY: passed on.
    match unsafe { leased(map) } {
        Some(index) if nt::configure(index) >= 0 => NO_ERROR,
        Some(_) => ERROR_GEN_FAILURE,
        None => ERROR_INVALID_PARAMETER,
    }
}

// ------------------------------------------------------- addresses ----

/// A MIB_UNICASTIPADDRESS_ROW.
fn address_row(s: &State, a: &NetAddress) -> [u8; 80] {
    let mut b = [0u8; 80];
    let scope = scope_of(a);
    let (address, _) = sockaddr(a.family, &a.addr, scope);
    b[..28].copy_from_slice(&address);
    b[32..40].copy_from_slice(&s.by_index(a.iface).map_or(0, |i| i.luid).to_le_bytes());
    let words = [(40, a.iface), (44, u32::from(a.prefix_origin)), (48, u32::from(a.suffix_origin)), (52, a.valid), (56, a.preferred), (64, u32::from(a.dad)), (68, scope)];
    for (at, v) in words {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b[60] = a.prefix;
    b
}

/// GetUnicastIpAddressTable: every address, IPv4's first, in a table
/// FreeMibTable frees.
///
/// # Safety
/// `table` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUnicastIpAddressTable(family: u16, table: *mut *mut u8) -> u32 {
    if table.is_null() || !matches!(u32::from(family), AF_UNSPEC | AF_INET | AF_INET6) {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let mut list: Vec<&NetAddress> = s.addresses.iter().filter(|a| family == 0 || a.family == family).collect();
    list.sort_by_key(|a| a.family);
    let t = nt::heap_alloc(8 + list.len().max(1) * 80);
    if t.is_null() {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: our block, big enough; the caller's pointer.
    unsafe {
        (t as *mut u32).write(list.len() as u32);
        for (k, a) in list.iter().enumerate() {
            write_bytes(t.add(8 + k * 80), &address_row(&s, a));
        }
        table.write_unaligned(t);
    }
    NO_ERROR
}

/// ConvertLengthToIpv4Mask: the mask in network order.
///
/// # Safety
/// `mask` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertLengthToIpv4Mask(length: u32, mask: *mut [u8; 4]) -> u32 {
    if mask.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's word.
    unsafe { mask.write_unaligned(mask_of(length.min(32) as u8)) };
    if length > 32 { ERROR_INVALID_PARAMETER } else { NO_ERROR }
}

// ---------------------------------------------------- compartments ----

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThreadCompartmentId() -> u32 {
    1
}

/// SetCurrentThreadCompartmentId: that is for administrators.
#[unsafe(no_mangle)]
pub extern "system" fn SetCurrentThreadCompartmentId(_id: u32) -> u32 {
    ERROR_ACCESS_DENIED
}
