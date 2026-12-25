//! GetIpForwardTable2 and GetBestRoute2.
//!
//! Measured on Windows 11 (`iphlproute.c`): the table is IPv4's routes
//! then IPv6's, by destination; the loopback interface's are 127.0.0.0/8,
//! 127.0.0.1/32 and 127.255.255.255/32 (the last two loopback routes),
//! 224.0.0.0/4 (well known), 255.255.255.255/32, ::1/128 and ff00::/8, all
//! metric 256, protocol "local", lifetimes for ever. GetBestRoute2 takes
//! the longest prefix, then the smallest metric with the interface's; its
//! source is the interface's address (127.0.0.1 for any 127.x); a source
//! the caller names must be the route's interface's (ERROR_NOT_FOUND if
//! not); an interface that does not exist is ERROR_FILE_NOT_FOUND; a
//! null pointer or another family is ERROR_INVALID_PARAMETER.

use crate::nt::{self, State};
use crate::*;
use alloc::vec::Vec;
use opos_winabi::afd::{self as abi, NetAddress, NetRoute};

pub const ROW: usize = 104;

/// A SOCKADDR_INET (28 bytes).
fn sockaddr_inet(family: u16, addr: &[u8; 16], scope: u32) -> [u8; 28] {
    let (b, _) = sockaddr(family, addr, scope);
    b
}

fn row(s: &State, r: &NetRoute, age: u32) -> [u8; ROW] {
    let mut b = [0u8; ROW];
    let luid = s.by_index(r.iface).map_or(0, |i| i.luid);
    b[0..8].copy_from_slice(&luid.to_le_bytes());
    b[8..12].copy_from_slice(&r.iface.to_le_bytes());
    b[12..40].copy_from_slice(&sockaddr_inet(r.family, &r.dest, 0));
    b[40] = r.prefix;
    b[44..72].copy_from_slice(&sockaddr_inet(r.family, &r.next_hop, 0));
    b[76..80].copy_from_slice(&r.valid.to_le_bytes());
    b[80..84].copy_from_slice(&r.preferred.to_le_bytes());
    b[84..88].copy_from_slice(&r.metric.to_le_bytes());
    b[88..92].copy_from_slice(&r.protocol.to_le_bytes());
    b[92] = u8::from(r.flags & abi::ROUTE_LOOPBACK != 0);
    b[93] = u8::from(r.flags & abi::ROUTE_AUTOCONF != 0);
    b[95] = u8::from(r.flags & abi::ROUTE_IMMORTAL != 0);
    b[96..100].copy_from_slice(&age.to_le_bytes());
    b[100..104].copy_from_slice(&u32::from(r.origin).to_le_bytes());
    b
}

fn age() -> u32 {
    // SAFETY: a plain call.
    (unsafe { nt::GetTickCount64() } / 1000) as u32
}

/// GetIpForwardTable2.
///
/// # Safety
/// `table` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpForwardTable2(family: u16, table: *mut *mut u8) -> u32 {
    if table.is_null() || !matches!(u32::from(family), AF_UNSPEC | AF_INET | AF_INET6) {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let list: Vec<&NetRoute> = s.routes.iter().filter(|r| family == 0 || r.family == family).collect();
    let t = nt::heap_alloc(8 + list.len().max(1) * ROW);
    if t.is_null() {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    let a = age();
    // SAFETY: our block, big enough.
    unsafe {
        (t as *mut u32).write(list.len() as u32);
        for (k, r) in list.iter().enumerate() {
            write_bytes(t.add(8 + k * ROW), &row(&s, r, a));
        }
        table.write_unaligned(t);
    }
    NO_ERROR
}

fn contains(r: &NetRoute, dst: &[u8; 16]) -> bool {
    let bits = usize::from(r.prefix);
    let full = bits / 8;
    if r.dest[..full] != dst[..full] {
        return false;
    }
    let rest = bits % 8;
    rest == 0 || (r.dest[full] ^ dst[full]) & (0xFFu8 << (8 - rest)) == 0
}

/// The source the interface uses towards `dst` along `r`.
fn source(s: &State, r: &NetRoute, dst: &[u8; 16]) -> Option<NetAddress> {
    let mine = || s.addresses.iter().filter(|a| a.iface == r.iface && a.family == r.family && a.dad == 4);
    let lo = s.by_index(r.iface).is_some_and(is_loopback);
    if r.family == AF_INET as u16 {
        if lo {
            return mine().find(|a| a.addr[..4] == [127, 0, 0, 1]).copied();
        }
        let toward = if r.next_hop != [0; 16] { r.next_hop } else { *dst };
        let same = |a: &&NetAddress| {
            let p = NetRoute { prefix: a.prefix, dest: a.addr, ..NetRoute::default() };
            contains(&p, &toward)
        };
        mine().find(same).or_else(|| mine().next()).copied()
    } else {
        if lo {
            return mine().next().copied();
        }
        let link = |a: &NetAddress| a.addr[0] == 0xFE && a.addr[1] & 0xC0 == 0x80;
        if dst[0] == 0xFE && dst[1] & 0xC0 == 0x80 {
            mine().find(|a| link(a)).copied()
        } else {
            mine().filter(|a| !link(a)).max_by_key(|a| a.addr.iter().zip(dst).take_while(|(x, y)| x == y).count()).or_else(|| mine().next()).copied()
        }
    }
}

/// GetBestRoute2.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestRoute2(luid: *const u64, index: u32, src: *const u8, dst: *const u8, _options: u32, best: *mut u8, best_src: *mut u8) -> u32 {
    if dst.is_null() || best.is_null() || best_src.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's SOCKADDR_INET.
    let d = unsafe { core::slice::from_raw_parts(dst, 28) };
    let family = u16::from_le_bytes([d[0], d[1]]);
    let addr_of = |b: &[u8], f: u16| -> [u8; 16] {
        let mut a = [0u8; 16];
        if f == AF_INET as u16 {
            a[..4].copy_from_slice(&b[4..8]);
        } else {
            a.copy_from_slice(&b[8..24]);
        }
        a
    };
    if !matches!(u32::from(family), AF_INET | AF_INET6) {
        return ERROR_INVALID_PARAMETER;
    }
    let dst_addr = addr_of(d, family);
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    // SAFETY: the caller's.
    let luid = if luid.is_null() { 0 } else { unsafe { luid.read_unaligned() } };
    let only = if luid != 0 {
        match s.by_luid(luid) {
            Some(i) => Some(i.index),
            None => return ERROR_FILE_NOT_FOUND,
        }
    } else if index != 0 {
        match s.by_index(index) {
            Some(i) => Some(i.index),
            None => return ERROR_FILE_NOT_FOUND,
        }
    } else {
        None
    };
    let want_src = if src.is_null() {
        None
    } else {
        // SAFETY: the caller's SOCKADDR_INET.
        let b = unsafe { core::slice::from_raw_parts(src, 28) };
        let f = u16::from_le_bytes([b[0], b[1]]);
        let a = addr_of(b, family);
        (f == family && a != [0; 16]).then_some(a)
    };
    if dst_addr == [0; 16] {
        return ERROR_NOT_FOUND;
    }
    let metric = |r: &NetRoute| r.metric + s.by_index(r.iface).map_or(0, interface_metric);
    let mut best_route: Option<&NetRoute> = None;
    for r in s.routes.iter().filter(|r| r.family == family && only.is_none_or(|o| o == r.iface) && contains(r, &dst_addr)) {
        if let Some(w) = want_src {
            if !s.addresses.iter().any(|a| a.iface == r.iface && a.family == family && a.addr == w) {
                continue;
            }
        }
        let better = match best_route {
            None => true,
            Some(b) => r.prefix > b.prefix || (r.prefix == b.prefix && metric(r) < metric(b)),
        };
        if better {
            best_route = Some(r);
        }
    }
    let Some(r) = best_route else { return ERROR_NOT_FOUND };
    let chosen = match want_src {
        Some(w) => s.addresses.iter().find(|a| a.iface == r.iface && a.family == family && a.addr == w).copied(),
        None => source(&s, r, &dst_addr),
    };
    let Some(a) = chosen else { return ERROR_NOT_FOUND };
    let out = row(&s, r, age());
    // SAFETY: the caller's row and SOCKADDR_INET.
    unsafe {
        write_bytes(best, &out);
        write_bytes(best_src, &sockaddr_inet(family, &a.addr, scope_of(&a)));
    }
    NO_ERROR
}

/// GetBestInterface: the interface on the way to an IPv4 address (in
/// network order).
///
/// # Safety
/// `index` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestInterface(address: u32, index: *mut u32) -> u32 {
    if index.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let mut to = [0; 16];
    to[..4].copy_from_slice(&address.to_le_bytes());
    let to = sockaddr_inet(AF_INET as u16, &to, 0);
    let (mut best, mut source) = ([0u8; ROW], [0u8; 28]);
    // SAFETY: our own structures; the caller's word.
    unsafe {
        let r = GetBestRoute2(core::ptr::null(), 0, core::ptr::null(), to.as_ptr(), 0, best.as_mut_ptr(), source.as_mut_ptr());
        if r == NO_ERROR {
            index.write_unaligned(u32::from_le_bytes([best[8], best[9], best[10], best[11]]));
        }
        r
    }
}
