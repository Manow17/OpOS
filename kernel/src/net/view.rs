//! What iphlpapi.dll reads of the stack (Phase 6 piece 11): the
//! interfaces, their addresses, routes and DNS servers, the sockets with
//! their owners, echoes, changes, and applying an interface's
//! configuration from the registry. The answers are the records of
//! `opos_winabi::afd` (`NET_STATE`, `NET_SOCKETS`, `NET_ECHO`,
//! `NET_WAIT_CHANGE`, `NET_CONFIGURE`).
//!
//! The routes are listed as Windows lists them (`route print`,
//! GetIpForwardTable2, measured on Windows 11): for every IPv4 address its
//! subnet, the address itself and the subnet's broadcast address (the
//! last two as loopback routes); for every interface with IPv4 224.0.0.0/4
//! (well known) and 255.255.255.255/32; the default route through the
//! gateway (network management, metric 0); and for IPv6 each address as a
//! /128 loopback route, fe80::/64, the advertised prefixes and default
//! routers (router advertisement), and ff00::/8. The loopback interface
//! has 127.0.0.0/8, 127.0.0.1/32, 127.255.255.255/32, 224.0.0.0/4,
//! 255.255.255.255/32, ::1/128 and ff00::/8. Metrics are 256, as Windows
//! gives each route before adding the interface's metric.

use super::{config, with};
use crate::drivers::net as dev;
use crate::ntstatus::*;
use crate::time;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_net::stack::{AddrState, EchoEvent, EchoOptions, Error, Family, IfKind, Origin, SocketId};
use opos_net::tcp::State;
use opos_net::{IpAddr, Ipv4, Ipv6};
use opos_winabi::afd::{self as abi, NetAddress, NetHeader, NetInterface, NetRoute, NetServer, NetSocket, ip_status};

const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;
const FOREVER: u32 = u32::MAX;

// ------------------------------------------------------------ changes ----

/// Bumped whenever an interface or its addresses may have changed.
static CHANGE: AtomicU64 = AtomicU64::new(1);
static CHANGE_WAIT: crate::sched::WaitQueue = crate::sched::WaitQueue::new();

/// Something changed (an event of the stack, a link, a configuration).
pub fn changed() {
    CHANGE.fetch_add(1, Ordering::AcqRel);
    CHANGE_WAIT.wake_all();
}

pub fn change() -> u64 {
    CHANGE.load(Ordering::Acquire)
}

/// Waits up to `ms` (at most a minute) for a change after `seen`; returns
/// the change number then.
pub fn wait_change(seen: u64, ms: u32) -> u64 {
    let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(u64::from(ms.min(60_000)) * 1000));
    CHANGE_WAIT.wait_timeout(|| change() != seen, Some(deadline), crate::proc::current_killed);
    change()
}

// -------------------------------------------------------------- state ----

fn v4(a: Ipv4) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&a.0);
    b
}

/// Seconds from `now` to `until` (both µs), u32::MAX for never.
fn seconds_left(now: u64, until: u64) -> u32 {
    if until == u64::MAX { FOREVER } else { (until.saturating_sub(now) / 1_000_000).min(u64::from(FOREVER - 1)) as u32 }
}

/// A FILETIME for a time on the stack's clock (µs).
fn filetime_of(now_us: u64, at_us: u64) -> u64 {
    let now = time::now_filetime();
    if at_us >= now_us { now.saturating_add((at_us - now_us).saturating_mul(10)) } else { now.saturating_sub((now_us - at_us).saturating_mul(10)) }
}

/// What one interface looked like under the stack's lock.
struct Seen {
    index: u32,
    loopback: bool,
    mac: [u8; 6],
    mtu: usize,
    up: bool,
    dhcp: bool,
    v6: bool,
    gateway: Option<Ipv4>,
    lease: Option<(Ipv4, u64, u64, Vec<Ipv4>, Vec<u8>)>,
    addrs: Vec<NetAddress>,
    routes: Vec<NetRoute>,
    rdnss: Vec<Ipv6>,
}

fn route(iface: u32, family: u16, dest: [u8; 16], prefix: u8, hop: [u8; 16], origin: u8, protocol: u32, metric: u32, flags: u32, valid: u32) -> NetRoute {
    NetRoute { iface, family, prefix, origin, protocol, metric, flags: flags | abi::ROUTE_AUTOCONF, valid, preferred: valid, dest, next_hop: hop }
}

const LOCAL: u32 = 2;
const NETMGMT: u32 = 3;

fn seen_interfaces() -> Vec<Seen> {
    with(|s, _, now| {
        let mut out = Vec::new();
        for i in s.interfaces() {
            let loopback = i.kind == IfKind::Loopback;
            let mut addrs = Vec::new();
            let mut routes = Vec::new();
            let lease = i.lease.as_ref().map(|l| (l.server, l.obtained, l.expires_at(), l.dns.clone(), l.domain.clone()));
            for a in &i.addrs {
                let dad = match a.state {
                    AddrState::Tentative { .. } => 1,
                    AddrState::Duplicate => 2,
                    AddrState::Preferred => 4,
                };
                let (po, so) = match a.origin {
                    Origin::Loopback => (2, 2),
                    Origin::Manual => (1, 1),
                    Origin::Dhcp => (3, 3),
                };
                let life = match (&a.origin, &lease) {
                    (Origin::Dhcp, Some(l)) => seconds_left(now, l.2),
                    _ => FOREVER,
                };
                addrs.push(NetAddress { iface: i.index, family: AF_INET, prefix: a.prefix, dad, prefix_origin: po, suffix_origin: so, valid: life, preferred: life, addr: v4(a.ip) });
            }
            for a in &i.v6.addrs {
                let dad = match a.state {
                    AddrState::Tentative { .. } => 1,
                    AddrState::Duplicate => 2,
                    AddrState::Preferred if a.deprecated(now) => 3,
                    AddrState::Preferred => 4,
                };
                use opos_net::stack::v6::Origin6;
                let (po, so) = match a.origin {
                    Origin6::Loopback => (2, 2),
                    Origin6::LinkLocal => (2, 5),
                    Origin6::Slaac => (4, 5),
                    Origin6::Manual => (1, 1),
                };
                addrs.push(NetAddress { iface: i.index, family: AF_INET6, prefix: a.prefix, dad, prefix_origin: po, suffix_origin: so, valid: seconds_left(now, a.valid_until), preferred: seconds_left(now, a.preferred_until), addr: a.ip.0 });
            }
            let usable4: Vec<(Ipv4, u8)> = i.addrs.iter().filter(|a| a.usable()).map(|a| (a.ip, a.prefix)).collect();
            let gateway = i.gateway.or_else(|| i.lease.as_ref().and_then(|l| l.gateway()));
            if loopback {
                for (d, p, f) in [(Ipv4::new(127, 0, 0, 0), 8, 0), (Ipv4::LOCALHOST, 32, abi::ROUTE_LOOPBACK), (Ipv4::new(127, 255, 255, 255), 32, abi::ROUTE_LOOPBACK)] {
                    routes.push(route(i.index, AF_INET, v4(d), p, [0; 16], 0, LOCAL, 256, f, FOREVER));
                }
            } else {
                for &(a, p) in &usable4 {
                    routes.push(route(i.index, AF_INET, v4(a.network(p)), p, [0; 16], 0, LOCAL, 256, 0, FOREVER));
                    routes.push(route(i.index, AF_INET, v4(a), 32, [0; 16], 0, LOCAL, 256, abi::ROUTE_LOOPBACK, FOREVER));
                    if let Some(b) = a.subnet_broadcast(p) {
                        routes.push(route(i.index, AF_INET, v4(b), 32, [0; 16], 0, LOCAL, 256, abi::ROUTE_LOOPBACK, FOREVER));
                    }
                }
            }
            if loopback || (i.up && !usable4.is_empty()) {
                routes.push(route(i.index, AF_INET, v4(Ipv4::new(224, 0, 0, 0)), 4, [0; 16], 1, LOCAL, 256, 0, FOREVER));
                routes.push(route(i.index, AF_INET, v4(Ipv4::BROADCAST), 32, [0; 16], 0, LOCAL, 256, abi::ROUTE_LOOPBACK, FOREVER));
            }
            if let Some(g) = gateway.filter(|g| i.up && usable4.iter().any(|&(a, p)| a.same_prefix(*g, p))) {
                let (flags, valid) = match &lease {
                    Some(l) if i.gateway.is_none() => (abi::ROUTE_IMMORTAL, seconds_left(now, l.2)),
                    _ => (0, FOREVER),
                };
                routes.push(route(i.index, AF_INET, [0; 16], 0, v4(g), 0, NETMGMT, 0, flags, valid));
            }
            if i.v6.enabled || loopback {
                let usable6: Vec<&opos_net::stack::v6::Addr6> = i.v6.addrs.iter().filter(|a| a.usable()).collect();
                if loopback {
                    routes.push(route(i.index, AF_INET6, Ipv6::LOCALHOST.0, 128, [0; 16], 0, LOCAL, 256, abi::ROUTE_LOOPBACK, FOREVER));
                    routes.push(route(i.index, AF_INET6, Ipv6::new([0xFF00, 0, 0, 0, 0, 0, 0, 0]).0, 8, [0; 16], 1, LOCAL, 256, 0, FOREVER));
                } else if i.up && !usable6.is_empty() {
                    routes.push(route(i.index, AF_INET6, Ipv6::new([0xFE80, 0, 0, 0, 0, 0, 0, 0]).0, 64, [0; 16], 0, LOCAL, 256, 0, FOREVER));
                    for a in &usable6 {
                        routes.push(route(i.index, AF_INET6, a.ip.0, 128, [0; 16], 0, LOCAL, 256, abi::ROUTE_LOOPBACK, FOREVER));
                    }
                    for p in &i.v6.prefixes {
                        routes.push(route(i.index, AF_INET6, p.prefix.network(p.len).0, p.len, [0; 16], 3, NETMGMT, 256, 0, seconds_left(now, p.until)));
                    }
                    for r in &i.v6.routers {
                        routes.push(route(i.index, AF_INET6, [0; 16], 0, r.addr.0, 3, NETMGMT, 256, 0, seconds_left(now, r.until)));
                    }
                    routes.push(route(i.index, AF_INET6, Ipv6::new([0xFF00, 0, 0, 0, 0, 0, 0, 0]).0, 8, [0; 16], 1, LOCAL, 256, 0, FOREVER));
                }
            }
            out.push(Seen {
                index: i.index,
                loopback,
                mac: i.mac,
                mtu: i.mtu,
                up: i.up || loopback,
                dhcp: i.dhcp.is_some(),
                v6: i.v6.enabled || loopback,
                gateway,
                lease,
                addrs,
                routes,
                rdnss: i.v6.dns_servers(),
            });
        }
        out
    })
    .unwrap_or_default()
}

/// The GUID text the registry keeps (`{XXXXXXXX-XXXX-...}`) as Windows
/// lays a GUID out in memory.
fn guid_bytes(t: &str) -> [u8; 16] {
    let hex: Vec<u8> = t.bytes().filter(u8::is_ascii_hexdigit).collect();
    let mut b = [0u8; 16];
    if hex.len() != 32 {
        return b;
    }
    let nib = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    let mut raw = [0u8; 16];
    for (k, r) in raw.iter_mut().enumerate() {
        *r = (nib(hex[2 * k]) << 4) | nib(hex[2 * k + 1]);
    }
    // Data1, Data2 and Data3 are little-endian in memory.
    b[0..4].copy_from_slice(&[raw[3], raw[2], raw[1], raw[0]]);
    b[4..6].copy_from_slice(&[raw[5], raw[4]]);
    b[6..8].copy_from_slice(&[raw[7], raw[6]]);
    b[8..16].copy_from_slice(&raw[8..16]);
    b
}

/// The answer to `NET_STATE`, cut to `room` bytes (the header always).
pub fn state(room: usize) -> Vec<u8> {
    let seen = seen_interfaces();
    let ids = super::identities();
    let devs = dev::interfaces();
    let mut ifaces = Vec::new();
    let mut addrs = Vec::new();
    let mut routes = Vec::new();
    let mut servers = Vec::new();
    for s in &seen {
        let id = ids.iter().find(|i| i.index == s.index);
        let guid = id.map(|i| i.guid.clone()).unwrap_or_default();
        let mut r = NetInterface::zeroed();
        r.index = s.index;
        r.if_type = if s.loopback { config::IF_TYPE_LOOPBACK as u32 } else { config::IF_TYPE_ETHERNET as u32 };
        r.luid = id.map_or(0, |i| i.luid);
        r.guid = guid_bytes(&guid);
        r.mtu = s.mtu.min(1500) as u32;
        r.flags = abi::IF_IPV4 | if s.up { abi::IF_UP } else { 0 } | if s.dhcp { abi::IF_DHCP } else { 0 } | if s.v6 { abi::IF_IPV6 } else { 0 };
        r.gateway = s.gateway.map_or([0; 4], |g| g.0);
        let name = id.map(|i| config::connection_name(&i.guid).unwrap_or_else(|| i.name.clone())).unwrap_or_default();
        r.set_name(name.as_bytes());
        let (static_dns, static_domain) = if s.loopback { (Vec::new(), Vec::new()) } else { config::name_servers(&guid) };
        if !static_dns.is_empty() {
            r.flags |= abi::IF_STATIC_DNS;
        }
        let now_us = time::now_us();
        if let Some((server, obtained, expires, dns, domain)) = &s.lease {
            r.dhcp_server = server.0;
            r.lease_obtained = filetime_of(now_us, *obtained);
            r.lease_expires = if *expires == u64::MAX { u64::MAX } else { filetime_of(now_us, *expires) };
            r.set_suffix(if static_domain.is_empty() { domain } else { &static_domain });
            if static_dns.is_empty() {
                servers.extend(dns.iter().map(|d| NetServer { iface: s.index, family: AF_INET, origin: abi::SERVER_DHCP, addr: v4(*d) }));
            }
        } else {
            r.set_suffix(&static_domain);
        }
        servers.extend(static_dns.iter().map(|d| NetServer { iface: s.index, family: AF_INET, origin: abi::SERVER_STATIC, addr: v4(*d) }));
        servers.extend(s.rdnss.iter().map(|d| NetServer { iface: s.index, family: AF_INET6, origin: abi::SERVER_ROUTER, addr: d.0 }));
        if s.loopback {
            r.set_description(b"Software Loopback Interface 1");
        } else if let Some(d) = devs.iter().find(|d| d.index == s.index) {
            r.mac[..6].copy_from_slice(&s.mac);
            r.mac_len = 6;
            r.set_description(d.dev.describe().as_bytes());
            r.mbps = d.dev.link().mbps;
            let c = d.dev.counters().snapshot();
            (r.rx_bytes, r.rx_frames, r.tx_bytes, r.tx_frames, r.rx_errors, r.tx_errors, r.tx_discards) = (c.rx_bytes, c.rx_frames, c.tx_bytes, c.tx_frames, c.rx_errors, c.tx_errors, c.tx_full);
        }
        ifaces.push(r);
        addrs.extend(s.addrs.iter().copied());
        routes.extend(s.routes.iter().copied());
    }
    // Windows's order: IPv4 before IPv6, by destination, then prefix.
    routes.sort_by(|a, b| (a.family, a.dest, a.prefix, a.iface).cmp(&(b.family, b.dest, b.prefix, b.iface)));
    let needed = NetHeader::SIZE + ifaces.len() * NetInterface::SIZE + addrs.len() * NetAddress::SIZE + routes.len() * NetRoute::SIZE + servers.len() * NetServer::SIZE;
    let mut out = alloc::vec![0u8; needed.min(room.max(NetHeader::SIZE))];
    let mut at = NetHeader::SIZE;
    let mut h = NetHeader { needed: needed as u32, change: change(), ..NetHeader::default() };
    macro_rules! records {
        ($list:expr, $ty:ty, $count:expr) => {
            for r in &$list {
                if at + <$ty>::SIZE > out.len() {
                    break;
                }
                r.encode(&mut out[at..at + <$ty>::SIZE]);
                at += <$ty>::SIZE;
                $count += 1;
            }
        };
    }
    records!(ifaces, NetInterface, h.interfaces);
    records!(addrs, NetAddress, h.addresses);
    records!(routes, NetRoute, h.routes);
    records!(servers, NetServer, h.servers);
    h.encode(&mut out[..NetHeader::SIZE]);
    out.truncate(at);
    out
}

// ------------------------------------------------------------ sockets ----

fn mib_state(s: State) -> u8 {
    match s {
        State::Closed => 1,
        State::Listen => 2,
        State::SynSent => 3,
        State::SynReceived => 4,
        State::Established => 5,
        State::FinWait1 => 6,
        State::FinWait2 => 7,
        State::CloseWait => 8,
        State::Closing => 9,
        State::LastAck => 10,
        State::TimeWait => 11,
    }
}

/// An address as a socket row has it: (family, bytes, scope id).
fn row_addr(a: IpAddr, family: Family, scopes: &dyn Fn(Ipv6) -> u32) -> (u8, [u8; 16], u32) {
    match (a, family) {
        (IpAddr::V4(v), Family::V4) => (AF_INET as u8, v4(v), 0),
        (IpAddr::V4(v), Family::V6 { .. }) => (AF_INET6 as u8, Ipv6::v4_mapped(v).0, 0),
        (IpAddr::V6(v), _) => (AF_INET6 as u8, v.0, scopes(v)),
    }
}

/// The answer to `NET_SOCKETS`, cut to `room` bytes: TCP connections and
/// listeners (not sockets only bound, which Windows does not list) and
/// bound UDP sockets, with their owners (none for a connection in
/// TIME_WAIT, as on Windows).
pub fn sockets(room: usize) -> Vec<u8> {
    let (tcp, udp, scopes) = with(|s, _, _| {
        let scopes: Vec<(Ipv6, u32)> = s.interfaces().iter().flat_map(|i| i.v6.addrs.iter().filter(|a| a.ip.is_link_local()).map(move |a| (a.ip, i.index))).collect();
        (s.tcp_sockets(), s.udp_bound(), scopes)
    })
    .unwrap_or_default();
    let scope = |a: Ipv6| if a.is_link_local() { scopes.iter().find(|x| x.0 == a).map_or(0, |x| x.1) } else { 0 };
    let live: Vec<SocketId> = tcp.iter().map(|t| t.id).chain(udp.iter().map(|u| u.0)).collect();
    let owners = super::afd::owners(&live);
    let owner = |id: SocketId| owners.iter().find(|o| o.0.is_or_closed(id)).map_or((super::afd::SYSTEM_PID, 0), |o| (o.1, o.2));
    let mut rows = Vec::new();
    for t in &tcp {
        let (Some(local), state) = (t.local, t.state) else { continue };
        if state == State::Closed {
            continue;
        }
        let (family, l, ls) = row_addr(local.addr, t.family, &scope);
        let (r, rs, rport) = match t.remote {
            Some(r) => {
                let (_, a, sc) = row_addr(r.addr, t.family, &scope);
                (a, sc, r.port)
            }
            None => ([0; 16], 0, 0),
        };
        let (pid, created) = owner(t.id);
        let pid = if state == State::TimeWait { 0 } else { pid };
        rows.push(NetSocket { protocol: 6, family, state: mib_state(state), pid, local: l, remote: r, local_port: local.port, remote_port: rport, local_scope: ls, remote_scope: rs, created });
    }
    for (id, fam, local) in &udp {
        let (family, l, ls) = row_addr(local.addr, *fam, &scope);
        let (pid, created) = owner(*id);
        rows.push(NetSocket { protocol: 17, family, state: 0, pid, local: l, remote: [0; 16], local_port: local.port, remote_port: 0, local_scope: ls, remote_scope: 0, created });
    }
    let needed = NetHeader::SIZE + rows.len() * NetSocket::SIZE;
    let mut out = alloc::vec![0u8; needed.min(room.max(NetHeader::SIZE))];
    let mut h = NetHeader { needed: needed as u32, change: change(), ..NetHeader::default() };
    let mut at = NetHeader::SIZE;
    for r in &rows {
        if at + NetSocket::SIZE > out.len() {
            break;
        }
        r.encode(&mut out[at..at + NetSocket::SIZE]);
        at += NetSocket::SIZE;
        h.sockets += 1;
    }
    h.encode(&mut out[..NetHeader::SIZE]);
    out.truncate(at);
    out
}

// --------------------------------------------------------------- echo ----

/// IP_STATUS for an ICMP error about an echo request.
fn error_status(v6: bool, kind: u8, code: u8) -> u32 {
    use ip_status::*;
    if v6 {
        match (kind, code) {
            (1, 0) => DEST_NET_UNREACHABLE,
            (1, 1) => DEST_PROT_UNREACHABLE,
            (1, 3) => DEST_HOST_UNREACHABLE,
            (1, 4) => DEST_PORT_UNREACHABLE,
            (1, _) => DEST_UNREACHABLE,
            (2, _) => PACKET_TOO_BIG,
            (3, 0) => TTL_EXPIRED_TRANSIT,
            (3, _) => TTL_EXPIRED_REASSEM,
            (4, _) => PARAM_PROBLEM,
            _ => GENERAL_FAILURE,
        }
    } else {
        match (kind, code) {
            (3, 0) => DEST_NET_UNREACHABLE,
            (3, 2) => DEST_PROT_UNREACHABLE,
            (3, 3) => DEST_PORT_UNREACHABLE,
            (3, 4) => PACKET_TOO_BIG,
            (3, _) => DEST_HOST_UNREACHABLE,
            (4, _) => SOURCE_QUENCH,
            (11, 0) => TTL_EXPIRED_TRANSIT,
            (11, _) => TTL_EXPIRED_REASSEM,
            (12, _) => PARAM_PROBLEM,
            _ => GENERAL_FAILURE,
        }
    }
}

static ECHO_SEQ: AtomicU64 = AtomicU64::new(1);

/// One echo (`NET_ECHO`): sends `data` to `req.dst` and waits up to the
/// timeout for the reply or an error. Err: the request itself is wrong
/// (the call fails with that status).
pub fn echo(req: &abi::EchoRequest, data: &[u8]) -> Result<(abi::EchoReply, Vec<u8>), NtStatus> {
    let v6 = match req.family {
        2 => false,
        23 => true,
        _ => return Err(INVALID_PARAMETER),
    };
    let dst = if v6 {
        IpAddr::V6(Ipv6(req.dst))
    } else {
        IpAddr::V4(Ipv4([req.dst[0], req.dst[1], req.dst[2], req.dst[3]]))
    };
    let src = if v6 {
        let s = Ipv6(req.src);
        (!s.is_unspecified()).then_some(IpAddr::V6(s))
    } else {
        let s = Ipv4([req.src[0], req.src[1], req.src[2], req.src[3]]);
        (!s.is_unspecified()).then_some(IpAddr::V4(s))
    };
    let opts = EchoOptions { ttl: (req.ttl != 0).then_some(req.ttl), df: req.flags & abi::ECHO_DF != 0, src };
    let mut reply = abi::EchoReply { from: req.dst, ..abi::EchoReply::default() };
    let p = super::Pinger::open().map_err(|_| INSUFFICIENT_RESOURCES)?;
    let seq = ECHO_SEQ.fetch_add(1, Ordering::Relaxed) as u16;
    let t0 = time::now_us();
    match p.send_with(dst, seq, data, opts) {
        Ok(()) => {}
        Err(Error::MessageSize) => {
            reply.status = ip_status::PACKET_TOO_BIG;
            return Ok((reply, Vec::new()));
        }
        Err(Error::AddrNotAvailable) => return Err(abi::status::INVALID_ADDRESS_COMPONENT),
        Err(Error::Invalid) => return Err(INVALID_PARAMETER),
        Err(_) => {
            reply.status = ip_status::GENERAL_FAILURE;
            return Ok((reply, Vec::new()));
        }
    }
    let deadline = t0.saturating_add(u64::from(req.timeout_ms) * 1000);
    loop {
        let left_ms = deadline.saturating_sub(time::now_us()).div_ceil(1000);
        let ev = if left_ms == 0 { None } else { p.recv_killable(left_ms) };
        let rtt = ((time::now_us() - t0) / 1000).min(u64::from(u32::MAX)) as u32;
        match ev {
            None => {
                reply.status = ip_status::REQ_TIMED_OUT;
                return Ok((reply, Vec::new()));
            }
            Some(EchoEvent::Reply { from, seq: s, ttl, data }) if s == seq => {
                reply.status = ip_status::SUCCESS;
                reply.rtt_ms = rtt;
                reply.ttl = ttl;
                reply.from = match from {
                    IpAddr::V4(a) => v4(a),
                    IpAddr::V6(a) => a.0,
                };
                reply.data_len = data.len() as u32;
                return Ok((reply, data));
            }
            Some(EchoEvent::Error { from, kind, code, seq: s }) if s == seq => {
                reply.status = error_status(v6, kind, code);
                reply.rtt_ms = rtt;
                reply.from = match from {
                    IpAddr::V4(a) => v4(a),
                    IpAddr::V6(a) => a.0,
                };
                return Ok((reply, Vec::new()));
            }
            Some(_) => {}
        }
        if crate::proc::current_killed() {
            return Err(CANCELLED);
        }
    }
}

// ------------------------------------------------------ configuration ----

/// Applies interface `index`'s configuration as the registry has it
/// (`NET_CONFIGURE`): DHCP on (static addresses go, the client starts) or
/// off (the client stops, its address goes, the static addresses are
/// probed and used).
pub fn configure(index: u32) -> Result<(), NtStatus> {
    let id = super::identities().into_iter().find(|i| i.index == index).ok_or(INVALID_PARAMETER)?;
    if index == opos_net::stack::LOOPBACK {
        return Err(INVALID_PARAMETER);
    }
    let set = config::settings(&id.guid);
    let host = config::hostname();
    let summary: Vec<String> = set.addresses.iter().map(|(a, p)| alloc::format!("{a}/{p}")).collect();
    with(|s, d, now| {
        let manual: Vec<Ipv4> = s.interface(index).map(|i| i.addrs.iter().filter(|a| a.origin == Origin::Manual).map(|a| a.ip).collect()).unwrap_or_default();
        for ip in manual {
            s.remove_address(index, ip);
        }
        if set.dhcp {
            if s.interface(index).is_some_and(|i| i.dhcp.is_none()) {
                s.enable_dhcp(now, d, index, host.as_bytes(), set.last_lease);
            }
        } else {
            s.disable_dhcp(now, d, index);
            for (k, (a, p)) in set.addresses.iter().enumerate() {
                let _ = s.add_address(now, index, *a, *p, if k == 0 { set.gateway } else { None });
            }
        }
    })
    .ok_or(INSUFFICIENT_RESOURCES)?;
    if set.dhcp {
        kprintln!("Network: {}: DHCP", id.name);
    } else {
        let gw = set.gateway.map(|g| alloc::format!(", gateway {g}")).unwrap_or_default();
        kprintln!("Network: {}: static {}{gw}", id.name, summary.join(", "));
    }
    changed();
    Ok(())
}
