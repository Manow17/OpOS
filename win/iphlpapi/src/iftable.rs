//! The interface table (GetIfTable2, GetIfEntry2) and the interface names
//! (if_nametoindex, if_indextoname and the ConvertInterface* calls).
//!
//! Measured on Windows 11 (`iphlpif.c`):
//!
//! * an interface's name is its LUID's type and index, `loopback_0`,
//!   `ethernet_32768`, made from the LUID alone (a LUID no interface has
//!   still has one); types without a name are `iftypeN`; names are read
//!   back case-sensitively, the number as far as it is digits;
//! * a name buffer too small gets what fits and ERROR_NOT_ENOUGH_MEMORY;
//! * an index or LUID that names no interface is ERROR_FILE_NOT_FOUND
//!   (the LUID or index out zeroed), an alias or GUID none has
//!   ERROR_INVALID_PARAMETER; aliases compare without case;
//! * GetIfEntry2 finds the row by its LUID if set, else by its index (both
//!   zero: ERROR_INVALID_PARAMETER); the loopback row has an MTU of 1500,
//!   media type 17 (loopback), access type loopback, no hardware flags.

use crate::nt::{self, State};
use crate::*;
use alloc::vec::Vec;
use opos_winabi::afd::{self as abi, NetInterface};

pub const ROW: usize = 1352;

/// Writes interface `i`'s MIB_IF_ROW2 at `p`.
///
/// # Safety
/// `p` is writable for [`ROW`] bytes.
unsafe fn write_row(i: &NetInterface, p: *mut u8) {
    let mut b = alloc::vec![0u8; ROW];
    let lo = is_loopback(i);
    let up = i.flags & abi::IF_UP != 0;
    b[0..8].copy_from_slice(&i.luid.to_le_bytes());
    b[8..12].copy_from_slice(&i.index.to_le_bytes());
    b[12..28].copy_from_slice(&i.guid);
    for (k, &c) in i.name().iter().take(256).enumerate() {
        b[28 + 2 * k] = c;
    }
    for (k, &c) in i.description().iter().take(256).enumerate() {
        b[542 + 2 * k] = c;
    }
    b[1056..1060].copy_from_slice(&i.mac_len.to_le_bytes());
    b[1060..1068].copy_from_slice(&i.mac);
    b[1092..1100].copy_from_slice(&i.mac);
    b[1124..1128].copy_from_slice(&1500u32.to_le_bytes());
    b[1128..1132].copy_from_slice(&i.if_type.to_le_bytes());
    // NdisMediumLoopback 17, NdisMedium802_3 0; NdisPhysicalMedium802_3
    // 14; NET_IF_ACCESS_LOOPBACK 1, _BROADCAST 2.
    let (media, physical, access) = if lo { (17u32, 0u32, 1u32) } else { (0, 14, 2) };
    b[1136..1140].copy_from_slice(&media.to_le_bytes());
    b[1140..1144].copy_from_slice(&physical.to_le_bytes());
    b[1144..1148].copy_from_slice(&access.to_le_bytes());
    // HardwareInterface, ConnectorPresent, NotMediaConnected.
    let flags: u8 = if lo { 0 } else { 0x1 | 0x4 | if up { 0 } else { 0x10 } };
    b[1152] = flags;
    let oper: u32 = if up { 1 } else { 2 };
    b[1156..1160].copy_from_slice(&oper.to_le_bytes());
    b[1160..1164].copy_from_slice(&1u32.to_le_bytes());
    let connected: u32 = if up { 1 } else { 2 };
    b[1164..1168].copy_from_slice(&connected.to_le_bytes());
    b[1184..1188].copy_from_slice(&1u32.to_le_bytes());
    let speed = link_speed(i);
    b[1192..1200].copy_from_slice(&speed.to_le_bytes());
    b[1200..1208].copy_from_slice(&speed.to_le_bytes());
    let q = |b: &mut [u8], at: usize, v: u64| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    q(&mut b, 1208, i.rx_bytes);
    q(&mut b, 1216, i.rx_frames);
    q(&mut b, 1240, i.rx_errors);
    q(&mut b, 1256, i.rx_bytes);
    q(&mut b, 1280, i.tx_bytes);
    q(&mut b, 1288, i.tx_frames);
    q(&mut b, 1304, i.tx_discards);
    q(&mut b, 1312, i.tx_errors);
    q(&mut b, 1320, i.tx_bytes);
    // SAFETY: the caller's word.
    unsafe { write_bytes(p, &b) };
}

/// The interfaces in index order.
fn sorted(s: &State) -> Vec<&NetInterface> {
    let mut v: Vec<&NetInterface> = s.interfaces.iter().collect();
    v.sort_by_key(|i| i.index);
    v
}

/// GetIfTable2: every interface, in a table FreeMibTable frees.
///
/// # Safety
/// `table` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2(table: *mut *mut u8) -> u32 {
    if table.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let list = sorted(&s);
    let t = nt::heap_alloc(8 + list.len().max(1) * ROW);
    if t.is_null() {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: our block, big enough.
    unsafe {
        (t as *mut u32).write(list.len() as u32);
        for (k, i) in list.iter().enumerate() {
            write_row(i, t.add(8 + k * ROW));
        }
        table.write_unaligned(t);
    }
    NO_ERROR
}

/// GetIfTable2Ex: the same (the level only says whether statistics are
/// wanted).
///
/// # Safety
/// As GetIfTable2.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2Ex(level: u32, table: *mut *mut u8) -> u32 {
    if level > 1 {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: passed on.
    unsafe { GetIfTable2(table) }
}

/// GetIfEntry2: the row of the interface its LUID (or, with none, its
/// index) names.
///
/// # Safety
/// `row` is the caller's MIB_IF_ROW2.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry2(row: *mut u8) -> u32 {
    if row.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's row.
    let (luid, index) = unsafe { ((row as *const u64).read_unaligned(), (row.add(8) as *const u32).read_unaligned()) };
    if luid == 0 && index == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let found = if luid != 0 { s.by_luid(luid) } else { s.by_index(index) };
    match found {
        Some(i) => {
            // SAFETY: the caller's row.
            unsafe { write_row(i, row) };
            NO_ERROR
        }
        None => ERROR_FILE_NOT_FOUND,
    }
}

/// GetIfEntry2Ex.
///
/// # Safety
/// As GetIfEntry2.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry2Ex(level: u32, row: *mut u8) -> u32 {
    if level > 1 {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: passed on.
    unsafe { GetIfEntry2(row) }
}

/// FreeMibTable: a table iphlpapi gave.
#[unsafe(no_mangle)]
pub extern "system" fn FreeMibTable(table: *mut u8) {
    nt::heap_free(table);
}

// -------------------------------------------------------------- names ----

/// The names of the interface types Windows names (others are
/// `iftypeN`).
const TYPE_NAMES: &[(u32, &str)] = &[(1, "other"), (6, "ethernet"), (9, "tokenring"), (23, "ppp"), (24, "loopback"), (37, "atm"), (71, "wireless"), (131, "tunnel"), (144, "ieee1394")];

fn luid_type(luid: u64) -> u32 {
    (luid >> 48) as u32
}

fn luid_index(luid: u64) -> u32 {
    ((luid >> 24) & 0xFF_FFFF) as u32
}

/// An interface's name, from its LUID alone.
pub fn name_of(luid: u64) -> Vec<u8> {
    let t = luid_type(luid);
    let n = luid_index(luid);
    match TYPE_NAMES.iter().find(|x| x.0 == t) {
        Some((_, name)) => alloc::format!("{name}_{n}").into_bytes(),
        None => alloc::format!("iftype{t}_{n}").into_bytes(),
    }
}

/// The digits at the start of `t` as a number (none: 0), as wcstoul reads.
fn leading_number(t: &[u8]) -> Option<u32> {
    let mut v: u64 = 0;
    for &c in t.iter().take_while(|c| c.is_ascii_digit()) {
        v = (v * 10 + u64::from(c - b'0')).min(u64::from(u32::MAX));
    }
    Some(v as u32)
}

/// A LUID from a name (`loopback_0`, `iftype24_0`).
pub fn luid_of_name(t: &[u8]) -> Option<u64> {
    let make = |ty: u32, n: u32| (u64::from(ty) << 48) | (u64::from(n & 0xFF_FFFF) << 24);
    for (ty, name) in TYPE_NAMES {
        if let Some(rest) = t.strip_prefix(name.as_bytes()).and_then(|r| r.strip_prefix(b"_")) {
            return Some(make(*ty, leading_number(rest)?));
        }
    }
    let rest = t.strip_prefix(b"iftype")?;
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let ty = leading_number(rest)?;
    let after = rest[digits..].strip_prefix(b"_")?;
    Some(make(ty, leading_number(after)?))
}

/// ConvertInterfaceIndexToLuid.
///
/// # Safety
/// `luid` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceIndexToLuid(index: u32, luid: *mut u64) -> u32 {
    if luid.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let found = State::read().and_then(|s| s.by_index(index).map(|i| i.luid));
    // SAFETY: the caller's.
    unsafe { luid.write_unaligned(found.unwrap_or(0)) };
    if found.is_some() { NO_ERROR } else { ERROR_FILE_NOT_FOUND }
}

/// ConvertInterfaceLuidToIndex.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToIndex(luid: *const u64, index: *mut u32) -> u32 {
    if luid.is_null() || index.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let l = unsafe { luid.read_unaligned() };
    let found = State::read().and_then(|s| s.by_luid(l).map(|i| i.index));
    // SAFETY: the caller's.
    unsafe { index.write_unaligned(found.unwrap_or(0)) };
    if found.is_some() { NO_ERROR } else { ERROR_FILE_NOT_FOUND }
}

/// Copies `t` and a NUL into `len` units at `out` (units of `unit` bytes);
/// what fits, and ERROR_NOT_ENOUGH_MEMORY, when it does not.
///
/// # Safety
/// `out` is writable for `len` units.
unsafe fn copy_name(t: &[u8], out: *mut u8, len: usize, unit: usize) -> u32 {
    if len == 0 {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    let n = t.len().min(len - 1);
    for (k, &c) in t[..n].iter().enumerate() {
        // SAFETY: inside the caller's buffer.
        unsafe {
            if unit == 2 {
                (out.add(2 * k) as *mut u16).write_unaligned(u16::from(c));
            } else {
                out.add(k).write(c);
            }
        }
    }
    // SAFETY: as above.
    unsafe {
        if unit == 2 {
            (out.add(2 * n) as *mut u16).write_unaligned(0);
        } else {
            out.add(n).write(0);
        }
    }
    if n < t.len() { ERROR_NOT_ENOUGH_MEMORY } else { NO_ERROR }
}

/// ConvertInterfaceLuidToNameW.
///
/// # Safety
/// The pointers are the caller's; `name` holds `len` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToNameW(luid: *const u64, name: *mut u16, len: usize) -> u32 {
    if luid.is_null() || name.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let t = name_of(unsafe { luid.read_unaligned() });
    // SAFETY: the caller's buffer.
    unsafe { copy_name(&t, name.cast(), len, 2) }
}

/// ConvertInterfaceLuidToNameA.
///
/// # Safety
/// As ConvertInterfaceLuidToNameW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToNameA(luid: *const u64, name: *mut u8, len: usize) -> u32 {
    if luid.is_null() || name.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let t = name_of(unsafe { luid.read_unaligned() });
    // The 8-bit name is written whole or not at all (measured).
    if len < t.len() + 1 {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: the caller's buffer.
    unsafe { copy_name(&t, name, len, 1) }
}

fn name_to_luid(t: Option<Vec<u8>>, luid: *mut u64) -> u32 {
    if luid.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // No name is ERROR_INVALID_NAME, as a name that names nothing (measured).
    let found = t.and_then(|t| luid_of_name(&t));
    // SAFETY: the caller's.
    unsafe { luid.write_unaligned(found.unwrap_or(0)) };
    if found.is_some() { NO_ERROR } else { ERROR_INVALID_NAME }
}

/// ConvertInterfaceNameToLuidW.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceNameToLuidW(name: *const u16, luid: *mut u64) -> u32 {
    // SAFETY: the caller's string; anything outside ASCII names nothing.
    let t = unsafe { read_wide(name) }.map(|w| w.iter().map(|&c| if c < 128 { c as u8 } else { 0xFF }).collect());
    name_to_luid(t, luid)
}

/// ConvertInterfaceNameToLuidA.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceNameToLuidA(name: *const u8, luid: *mut u64) -> u32 {
    // SAFETY: the caller's string.
    name_to_luid(unsafe { read_ansi(name) }, luid)
}

/// ConvertInterfaceLuidToGuid.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToGuid(luid: *const u64, guid: *mut [u8; 16]) -> u32 {
    if luid.is_null() || guid.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let l = unsafe { luid.read_unaligned() };
    match State::read().and_then(|s| s.by_luid(l).map(|i| i.guid)) {
        // SAFETY: the caller's.
        Some(g) => unsafe {
            guid.write_unaligned(g);
            NO_ERROR
        },
        None => ERROR_FILE_NOT_FOUND,
    }
}

/// ConvertInterfaceGuidToLuid.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceGuidToLuid(guid: *const [u8; 16], luid: *mut u64) -> u32 {
    if guid.is_null() || luid.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let g = unsafe { guid.read_unaligned() };
    let found = if g == [0; 16] { None } else { State::read().and_then(|s| s.interfaces.iter().find(|i| i.guid == g).map(|i| i.luid)) };
    // SAFETY: the caller's.
    unsafe { luid.write_unaligned(found.unwrap_or(0)) };
    if found.is_some() { NO_ERROR } else { ERROR_INVALID_PARAMETER }
}

/// ConvertInterfaceLuidToAlias: the connection's name ("Ethernet").
///
/// # Safety
/// The pointers are the caller's; `alias` holds `len` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToAlias(luid: *const u64, alias: *mut u16, len: usize) -> u32 {
    if luid.is_null() || alias.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's.
    let l = unsafe { luid.read_unaligned() };
    let Some(name) = State::read().and_then(|s| s.by_luid(l).map(|i| i.name().to_vec())) else { return ERROR_FILE_NOT_FOUND };
    if len < name.len() + 1 {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: the caller's buffer, which holds the name.
    unsafe { copy_name(&name, alias.cast(), len, 2) }
}

/// ConvertInterfaceAliasToLuid: the first interface whose alias begins
/// with `alias`, without case (measured: "Loop" and "loopback" find the
/// loopback interface, the empty alias the first interface); the
/// network adapters come before the loopback interface.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceAliasToLuid(alias: *const u16, luid: *mut u64) -> u32 {
    if alias.is_null() || luid.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string.
    let Some(a) = (unsafe { read_wide(alias) }) else { return ERROR_INVALID_PARAMETER };
    let found = State::read().and_then(|s| {
        let mut list: Vec<&NetInterface> = s.interfaces.iter().collect();
        list.sort_by_key(|i| (is_loopback(i), i.index));
        list.into_iter().find(|i| i.name().len() >= a.len() && i.name().iter().zip(&a).all(|(&x, &y)| y < 128 && x.eq_ignore_ascii_case(&(y as u8)))).map(|i| i.luid)
    });
    // SAFETY: the caller's.
    unsafe { luid.write_unaligned(found.unwrap_or(0)) };
    if found.is_some() { NO_ERROR } else { ERROR_INVALID_PARAMETER }
}

/// if_nametoindex: the index of the interface a name (`ethernet_32768`)
/// names, or 0.
///
/// # Safety
/// `name` is the caller's string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn if_nametoindex(name: *const u8) -> u32 {
    // SAFETY: the caller's string.
    let Some(l) = (unsafe { read_ansi(name) }).and_then(|t| luid_of_name(&t)) else { return 0 };
    let index = State::read().and_then(|s| s.by_luid(l).map(|i| i.index)).unwrap_or(0);
    // Found, the last error is cleared; not found, it is left (measured).
    if index != 0 {
        nt::set_error(NO_ERROR);
    }
    index
}

/// if_indextoname: the interface's name in `name` (IF_NAMESIZE, 256
/// bytes), or null.
///
/// # Safety
/// `name` is the caller's buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn if_indextoname(index: u32, name: *mut u8) -> *mut u8 {
    // The last error is cleared, found or not (measured).
    nt::set_error(NO_ERROR);
    if name.is_null() {
        return core::ptr::null_mut();
    }
    let Some(l) = State::read().and_then(|s| s.by_index(index).map(|i| i.luid)) else { return core::ptr::null_mut() };
    // SAFETY: the caller's buffer, IF_NAMESIZE bytes.
    if unsafe { copy_name(&name_of(l), name, 256, 1) } == NO_ERROR { name } else { core::ptr::null_mut() }
}
