//! GetAdaptersAddresses, GetAdaptersInfo and GetNetworkParams.
//!
//! Measured on Windows 11 (`iphlpadapt.c`): a null size pointer is
//! ERROR_INVALID_PARAMETER, as is a family other than AF_UNSPEC, AF_INET
//! and AF_INET6; a buffer too small (or none) is ERROR_BUFFER_OVERFLOW
//! with the size needed. The loopback interface is in
//! GetAdaptersAddresses's list (its addresses IPv6 first, an MTU of
//! 0xFFFFFFFF, flags 0x181, metrics 75, the site-local DNS servers
//! fec0:0:0:ffff::1-3 in zone 1), never in GetAdaptersInfo's.

use crate::nt::{self, State};
use crate::*;
use alloc::vec::Vec;
use opos_winabi::afd::{self as abi, NetInterface};

const GAA_FLAG_SKIP_UNICAST: u32 = 0x1;
const GAA_FLAG_SKIP_DNS_SERVER: u32 = 0x8;
const GAA_FLAG_INCLUDE_PREFIX: u32 = 0x10;
const GAA_FLAG_INCLUDE_GATEWAYS: u32 = 0x80;
const GAA_FLAG_SKIP_DNS_INFO: u32 = 0x800;

/// The adapters in Windows's order: the network adapters, then the
/// loopback interface.
fn ordered(s: &State) -> Vec<&NetInterface> {
    let mut v: Vec<&NetInterface> = s.interfaces.iter().filter(|i| !is_loopback(i)).collect();
    v.sort_by_key(|i| i.index);
    v.extend(s.interfaces.iter().filter(|i| is_loopback(i)));
    v
}

fn takes(family: u32, f: u16) -> bool {
    family == AF_UNSPEC || u32::from(f) == family
}

/// A SOCKET_ADDRESS at offset `o` pointing at a sockaddr placed after it.
fn socket_address(l: &mut Layout, o: usize, family: u16, addr: &[u8; 16], scope: u32) {
    let (sa, len) = sockaddr(family, addr, scope);
    let so = l.take(len, 4);
    l.put(so, &sa[..len]);
    let p = l.ptr(so);
    l.put_u64(o, p);
    l.put_u32(o + 8, len as u32);
}

/// Lays out the list (both passes); the number of adapters.
fn lay_out(s: &State, family: u32, flags: u32, l: &mut Layout) -> usize {
    let mut prev: Option<usize> = None;
    let mut n = 0;
    for i in ordered(s) {
        let v4 = i.flags & abi::IF_IPV4 != 0;
        let v6 = i.flags & abi::IF_IPV6 != 0;
        if (family == AF_INET && !v4) || (family == AF_INET6 && !v6) {
            continue;
        }
        let lo = is_loopback(i);
        let a = l.take(448, 8);
        if let Some(p) = prev {
            let ptr = l.ptr(a);
            l.put_u64(p + 8, ptr);
        }
        prev = Some(a);
        n += 1;
        l.put_u32(a, 448);
        l.put_u32(a + 4, i.index);
        let guid = guid_text(&i.guid);
        let name = l.ansi_string(guid.as_bytes());
        l.put_u64(a + 16, name);
        // Unicast addresses: IPv6 first.
        if flags & GAA_FLAG_SKIP_UNICAST == 0 {
            let mut list: Vec<&abi::NetAddress> = s.addresses.iter().filter(|x| x.iface == i.index && takes(family, x.family) && x.family == AF_INET6 as u16).collect();
            list.extend(s.addresses.iter().filter(|x| x.iface == i.index && takes(family, x.family) && x.family == AF_INET as u16));
            let mut link = a + 24;
            for x in list {
                let u = l.take(64, 8);
                let p = l.ptr(u);
                l.put_u64(link, p);
                link = u + 8;
                l.put_u32(u, 64);
                let link_local = x.family == AF_INET6 as u16 && x.addr[0] == 0xFE && x.addr[1] & 0xC0 == 0x80;
                let dns_eligible = !lo && !link_local;
                l.put_u32(u + 4, u32::from(dns_eligible));
                socket_address(l, u + 16, x.family, &x.addr, scope_of(x));
                l.put_u32(u + 32, u32::from(x.prefix_origin));
                l.put_u32(u + 36, u32::from(x.suffix_origin));
                l.put_u32(u + 40, u32::from(x.dad));
                l.put_u32(u + 44, x.valid);
                l.put_u32(u + 48, x.preferred);
                l.put_u32(u + 52, x.valid);
                l.put(u + 56, &[x.prefix]);
            }
        }
        // DNS servers: IPv6 first; the loopback interface has Windows's
        // site-local defaults.
        if flags & GAA_FLAG_SKIP_DNS_SERVER == 0 {
            let mut list: Vec<(u16, [u8; 16], u32)> = Vec::new();
            if lo && v6 {
                for k in 1..=3u8 {
                    let mut ad = [0u8; 16];
                    ad[0] = 0xFE;
                    ad[1] = 0xC0;
                    ad[6] = 0xFF;
                    ad[7] = 0xFF;
                    ad[15] = k;
                    list.push((AF_INET6 as u16, ad, 1));
                }
            }
            for want in [AF_INET6 as u16, AF_INET as u16] {
                for d in s.servers.iter().filter(|d| d.iface == i.index && d.family == want) {
                    list.push((d.family, d.addr, 0));
                }
            }
            let mut link = a + 48;
            for (f, ad, scope) in list.into_iter().filter(|x| takes(family, x.0)) {
                let d = l.take(32, 8);
                let p = l.ptr(d);
                l.put_u64(link, p);
                link = d + 8;
                l.put_u32(d, 32);
                socket_address(l, d + 16, f, &ad, scope);
            }
        }
        let suffix = l.wide_string(&wide(if flags & GAA_FLAG_SKIP_DNS_INFO != 0 { b"" } else { i.suffix() }));
        l.put_u64(a + 56, suffix);
        let desc = l.wide_string(&wide(i.description()));
        l.put_u64(a + 64, desc);
        // GAA_FLAG_SKIP_FRIENDLY_NAME is not heeded (measured: Windows 11
        // gives every adapter its name with it).
        let friendly = l.wide_string(&wide(i.name()));
        l.put_u64(a + 72, friendly);
        l.put(a + 80, &i.mac);
        l.put_u32(a + 88, i.mac_len);
        // DdnsEnabled, RegisterAdapterSuffix, Dhcpv4Enabled,
        // NetbiosOverTcpipEnabled, Ipv4Enabled, Ipv6Enabled.
        let mut f = 0x1;
        if !lo {
            f |= 0x2 | 0x40;
            if i.flags & abi::IF_DHCP != 0 {
                f |= 0x4;
            }
        }
        if v4 {
            f |= 0x80;
        }
        if v6 {
            f |= 0x100;
        }
        l.put_u32(a + 92, f);
        l.put_u32(a + 96, if lo { u32::MAX } else { i.mtu });
        l.put_u32(a + 100, i.if_type);
        let up = i.flags & abi::IF_UP != 0;
        l.put_u32(a + 104, if up { 1 } else { 2 });
        l.put_u32(a + 108, if v6 { i.index } else { 0 });
        for k in 0..16 {
            l.put_u32(a + 112 + 4 * k, if k == 14 { 0 } else if lo { 1 } else { i.index });
        }
        if flags & GAA_FLAG_INCLUDE_PREFIX != 0 {
            let mut link = a + 176;
            for want in [AF_INET6 as u16, AF_INET as u16] {
                for r in s.routes.iter().filter(|r| r.iface == i.index && r.family == want && takes(family, want) && r.next_hop == [0; 16] && (r.prefix > 0)) {
                    let p = l.take(40, 8);
                    let pp = l.ptr(p);
                    l.put_u64(link, pp);
                    link = p + 8;
                    l.put_u32(p, 40);
                    let scope = if r.family == AF_INET6 as u16 && r.dest[0] == 0xFF { i.index } else { 0 };
                    socket_address(l, p + 16, r.family, &r.dest, scope);
                    l.put_u32(p + 32, u32::from(r.prefix));
                }
            }
        }
        l.put_u64(a + 184, link_speed(i));
        l.put_u64(a + 192, link_speed(i));
        if flags & GAA_FLAG_INCLUDE_GATEWAYS != 0 {
            let mut link = a + 208;
            for want in [AF_INET6 as u16, AF_INET as u16] {
                for r in s.routes.iter().filter(|r| r.iface == i.index && r.family == want && takes(family, want) && r.prefix == 0 && r.next_hop != [0; 16]) {
                    let g = l.take(32, 8);
                    let gp = l.ptr(g);
                    l.put_u64(link, gp);
                    link = g + 8;
                    l.put_u32(g, 32);
                    let scope = if r.family == AF_INET6 as u16 { i.index } else { 0 };
                    socket_address(l, g + 16, r.family, &r.next_hop, scope);
                }
            }
        }
        let metric = interface_metric(i);
        l.put_u32(a + 216, metric);
        l.put_u32(a + 220, metric);
        l.put_u64(a + 224, i.luid);
        if i.dhcp_server != [0; 4] && takes(family, AF_INET as u16) {
            let mut ad = [0u8; 16];
            ad[..4].copy_from_slice(&i.dhcp_server);
            socket_address(l, a + 232, AF_INET as u16, &ad, 0);
        }
        l.put_u32(a + 248, 1);
        l.put_u32(a + 268, 1);
    }
    n
}

/// GetAdaptersAddresses.
///
/// # Safety
/// The pointers are the caller's, as Windows takes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAdaptersAddresses(family: u32, flags: u32, _reserved: usize, out: *mut u8, size: *mut u32) -> u32 {
    if size.is_null() || !matches!(family, AF_UNSPEC | AF_INET | AF_INET6) {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let mut m = Layout::measure();
    let n = lay_out(&s, family, flags, &mut m);
    if n == 0 {
        return ERROR_NO_DATA;
    }
    // SAFETY: the caller's size.
    let have = unsafe { size.read_unaligned() } as usize;
    if out.is_null() || have < m.at {
        // SAFETY: as above.
        unsafe { size.write_unaligned(m.at as u32) };
        return ERROR_BUFFER_OVERFLOW;
    }
    // SAFETY: `have` bytes at `out` are the caller's; zeroed, then laid out.
    unsafe { core::ptr::write_bytes(out, 0, m.at) };
    let mut w = Layout::write_to(out);
    lay_out(&s, family, flags, &mut w);
    NO_ERROR
}

/// The adapters GetAdaptersInfo lists: those with IPv4, not loopback.
fn info_adapters(s: &State) -> Vec<&NetInterface> {
    ordered(s).into_iter().filter(|i| !is_loopback(i) && i.flags & abi::IF_IPV4 != 0).collect()
}

/// Writes an IP_ADDR_STRING's text fields at `o`.
fn addr_string(l: &mut Layout, o: usize, ip: &str, mask: &str, context: u32) {
    let mut b = [0u8; 16];
    b[..ip.len().min(15)].copy_from_slice(&ip.as_bytes()[..ip.len().min(15)]);
    l.put(o + 8, &b);
    let mut b = [0u8; 16];
    b[..mask.len().min(15)].copy_from_slice(&mask.as_bytes()[..mask.len().min(15)]);
    l.put(o + 24, &b);
    l.put_u32(o + 40, context);
}

/// A FILETIME as a time_t.
fn time_t(ft: u64) -> u64 {
    if ft == 0 {
        0
    } else if ft == u64::MAX {
        0x7FFF_FFFF
    } else {
        (ft.saturating_sub(116_444_736_000_000_000) / 10_000_000) as i64 as u64
    }
}

fn lay_out_info(s: &State, l: &mut Layout) -> usize {
    let list = info_adapters(s);
    let starts: Vec<usize> = list.iter().map(|_| l.take(704, 8)).collect();
    for (k, (i, &a)) in list.iter().zip(&starts).enumerate() {
        if let Some(&next) = starts.get(k + 1) {
            let p = l.ptr(next);
            l.put_u64(a, p);
        }
        l.put_u32(a + 8, i.index);
        let guid = guid_text(&i.guid);
        l.put(a + 12, guid.as_bytes());
        let d = i.description();
        l.put(a + 272, &d[..d.len().min(131)]);
        l.put_u32(a + 404, i.mac_len);
        l.put(a + 408, &i.mac);
        l.put_u32(a + 416, i.index);
        l.put_u32(a + 420, 6);
        l.put_u32(a + 424, u32::from(i.flags & abi::IF_DHCP != 0));
        let addrs: Vec<&abi::NetAddress> = s.addresses.iter().filter(|x| x.iface == i.index && x.family == AF_INET as u16 && x.dad == 4).collect();
        let mut link = a + 440;
        if addrs.is_empty() {
            addr_string(l, link, "0.0.0.0", "0.0.0.0", 0);
        }
        for (n, x) in addrs.iter().enumerate() {
            let o = if n == 0 {
                link
            } else {
                let e = l.take(48, 8);
                let p = l.ptr(e);
                l.put_u64(link, p);
                e
            };
            addr_string(l, o, &ipv4_text(&x.addr), &ipv4_text(&mask_of(x.prefix)), (i.index << 8) | n as u32);
            link = o;
        }
        if i.gateway != [0; 4] {
            addr_string(l, a + 488, &ipv4_text(&i.gateway), "255.255.255.255", 0);
        } else {
            addr_string(l, a + 488, "0.0.0.0", "0.0.0.0", 0);
        }
        if i.dhcp_server != [0; 4] {
            addr_string(l, a + 536, &ipv4_text(&i.dhcp_server), "255.255.255.255", 0);
        } else if i.flags & abi::IF_DHCP != 0 {
            addr_string(l, a + 536, "255.255.255.255", "", 0);
        }
        l.put_u64(a + 688, time_t(i.lease_obtained));
        l.put_u64(a + 696, time_t(i.lease_expires));
    }
    list.len()
}

/// GetAdaptersInfo: the IPv4 adapters (not the loopback interface).
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAdaptersInfo(out: *mut u8, size: *mut u32) -> u32 {
    if size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(s) = State::read() else { return ERROR_NOT_ENOUGH_MEMORY };
    let mut m = Layout::measure();
    if lay_out_info(&s, &mut m) == 0 {
        return ERROR_NO_DATA;
    }
    // SAFETY: the caller's size.
    let have = unsafe { size.read_unaligned() } as usize;
    if out.is_null() || have < m.at {
        // SAFETY: as above.
        unsafe { size.write_unaligned(m.at as u32) };
        return ERROR_BUFFER_OVERFLOW;
    }
    // SAFETY: the caller's buffer, `m.at` bytes of it.
    unsafe { core::ptr::write_bytes(out, 0, m.at) };
    lay_out_info(&s, &mut Layout::write_to(out));
    NO_ERROR
}

/// GetNetworkParams: FIXED_INFO, the host name, the primary DNS suffix and
/// the IPv4 DNS servers (each IP_ADDR_STRING after the first adds 48
/// bytes).
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNetworkParams(out: *mut u8, size: *mut u32) -> u32 {
    if size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(r) = nt::resolver() else { return ERROR_NOT_ENOUGH_MEMORY };
    let mut servers: Vec<[u8; 4]> = Vec::new();
    for v in r.server.iter().take(r.servers as usize).filter(|v| v.family == AF_INET) {
        let a = [v.addr[0], v.addr[1], v.addr[2], v.addr[3]];
        if !servers.contains(&a) {
            servers.push(a);
        }
    }
    let need = 600 + 48 * servers.len().saturating_sub(1);
    // SAFETY: the caller's size.
    let have = unsafe { size.read_unaligned() } as usize;
    if out.is_null() || have < need {
        // SAFETY: as above.
        unsafe { size.write_unaligned(need as u32) };
        return ERROR_BUFFER_OVERFLOW;
    }
    // SAFETY: the caller's buffer, `need` bytes of it.
    unsafe { core::ptr::write_bytes(out, 0, need) };
    let mut l = Layout::write_to(out);
    l.take(600, 8);
    let host = &r.host[..(r.host_len as usize).min(128)];
    l.put(0, host);
    let suffix = &r.suffix[..(r.suffix_len as usize).min(128)];
    l.put(132, suffix);
    let mut link = 272;
    for (k, a) in servers.iter().enumerate() {
        let o = if k == 0 {
            272
        } else {
            let e = l.take(48, 8);
            let p = l.ptr(e);
            l.put_u64(link, p);
            e
        };
        addr_string(&mut l, o, &ipv4_text(a), "", 0);
        link = o;
    }
    l.put_u32(320, 8);
    NO_ERROR
}
