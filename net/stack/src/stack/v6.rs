//! IPv6 in the stack (Phase 6 piece 8): an interface's addresses and their
//! autoconfiguration, neighbour discovery, MLD, routing, source address
//! selection, ICMPv6, and IPv6 in and out.
//!
//! * **Addresses.** Each Ethernet interface with IPv6 on forms a link-local
//!   address and, from router advertisements' prefixes with the A flag,
//!   one address per prefix (RFC 4862). Interface identifiers are RFC
//!   7217's: a keyed hash of the prefix, the interface's MAC and a counter
//!   under a secret the kernel keeps, so an address is the same on every
//!   boot and differs from prefix to prefix (Windows randomises its
//!   identifiers too). Every address is tentative until duplicate address
//!   detection's three solicitations (Windows's "DAD transmits") go
//!   unanswered; a duplicate gets a new identifier (the counter, three
//!   times at most: RFC 7217's IDGEN_RETRIES). Addresses keep their valid
//!   and preferred lifetimes (RFC 4862 5.5.3's two-hour rule); a
//!   deprecated one is used only when nothing better is there.
//! * **Neighbour discovery** (RFC 4861): the cache of [`crate::nd`],
//!   solicitations and advertisements both ways, router solicitations
//!   once the link-local address is ready, router advertisements (hop
//!   limit, reachable time, retransmission time, MTU, prefixes, routers,
//!   RFC 8106's DNS servers), redirects from the router in use.
//! * **MLDv2** (RFC 3810): reports for the solicited-node groups the
//!   addresses join (twice, a second apart, and when a query asks); never
//!   for all-nodes.
//! * **Routing** (RFC 4861 5.2's next-hop choice): a redirect, else the
//!   longest on-link prefix, else a default router (one whose neighbour
//!   entry is not known to fail first). **Source addresses** by RFC 6724's
//!   rules and default policy table (Windows's).
//! * **ICMPv6** (RFC 4443): echo, errors sent (rate-limited, never about an
//!   error or to multicast but where the RFC allows) and received (passed
//!   to the socket the quote names, packet too big to path MTU discovery,
//!   RFC 8201, at least 1280).

use super::*;
use crate::addr::{SCOPE_GLOBAL, SCOPE_LINK};
use crate::ip6::{self, Header as H6, Icmp6};
use crate::nd;

/// How many times a duplicate gets a new identifier (RFC 7217's
/// IDGEN_RETRIES).
pub const IDGEN_RETRIES: u8 = 3;
/// Most default routers, on-link prefixes, redirects and multicast
/// groups an interface keeps.
pub const MAX_ROUTERS: usize = 8;
pub const MAX_PREFIXES: usize = 16;
pub const MAX_REDIRECTS: usize = 256;
pub const MAX_GROUPS: usize = 32;
/// The longest reachable time and retransmission interval an
/// advertisement may set (RFC 4861 6.2.1's bound on the first).
const MAX_REACHABLE_MS: u32 = 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin6 {
    Loopback,
    LinkLocal,
    /// Formed from a router advertisement's prefix.
    Slaac,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addr6 {
    pub ip: Ipv6,
    pub prefix: u8,
    pub origin: Origin6,
    pub state: AddrState,
    /// When it stops being valid, and preferred (µs; u64::MAX: never).
    pub valid_until: u64,
    pub preferred_until: u64,
    /// RFC 7217's DAD_Counter.
    pub dad_count: u8,
}

impl Addr6 {
    pub fn usable(&self) -> bool {
        self.state == AddrState::Preferred
    }

    pub fn deprecated(&self, now: u64) -> bool {
        now >= self.preferred_until
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Router6 {
    pub addr: Ipv6,
    pub until: u64,
    /// Unreachability detection gave up on it: ranked below the others
    /// until it is heard from again (RFC 4861 6.3.6).
    pub unreachable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix6 {
    pub prefix: Ipv6,
    pub len: u8,
    pub until: u64,
}

/// A multicast group the interface listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub addr: Ipv6,
    users: u16,
    /// Unsolicited reports still to send, and when the next is due.
    reports_left: u8,
    next_report: u64,
    /// When the answer to a query for this group is due.
    query_report: Option<u64>,
}

/// An interface's IPv6 state.
pub struct V6 {
    pub enabled: bool,
    secret: [u8; 32],
    pub addrs: Vec<Addr6>,
    /// Packets wait here (whole, not yet fragmented) for their next hop.
    pub nd: nd::Cache<Vec<u8>>,
    pub routers: Vec<Router6>,
    pub prefixes: Vec<Prefix6>,
    /// DNS servers from router advertisements, and until when.
    pub rdnss: Vec<(Ipv6, u64)>,
    /// The link's MTU for IPv6 (an advertisement may lower the device's).
    pub mtu: usize,
    device_mtu: usize,
    pub hop_limit: u8,
    pub base_reachable_us: u64,
    pub reachable_us: u64,
    pub retrans_us: u64,
    rs_left: u8,
    rs_next: u64,
    pub groups: Vec<Group>,
    general_report: Option<u64>,
    /// Destinations a redirect sent elsewhere: their next hop.
    pub redirects: BTreeMap<Ipv6, Ipv6>,
}

impl V6 {
    pub(super) fn new(mtu: usize, hop_limit: u8) -> V6 {
        V6 {
            enabled: false,
            secret: [0; 32],
            addrs: Vec::new(),
            nd: nd::Cache::default(),
            routers: Vec::new(),
            prefixes: Vec::new(),
            rdnss: Vec::new(),
            mtu,
            device_mtu: mtu,
            hop_limit,
            base_reachable_us: 30_000_000,
            reachable_us: 30_000_000,
            retrans_us: 1_000_000,
            rs_left: 0,
            rs_next: u64::MAX,
            groups: Vec::new(),
            general_report: None,
            redirects: BTreeMap::new(),
        }
    }

    /// A usable address of ours.
    pub fn is_local(&self, ip: Ipv6) -> bool {
        self.addrs.iter().any(|a| a.ip == ip && a.usable())
    }

    /// Frames to this Ethernet multicast address are for us: all-nodes
    /// and the groups joined.
    pub(super) fn listens(&self, mac: Mac) -> bool {
        self.enabled && (mac == Ipv6::ALL_NODES.multicast_mac() || self.groups.iter().any(|g| g.addr.multicast_mac() == mac))
    }

    fn joined(&self, group: Ipv6) -> bool {
        group == Ipv6::ALL_NODES || self.groups.iter().any(|g| g.addr == group)
    }

    pub fn link_local(&self) -> Option<Ipv6> {
        self.addrs.iter().find(|a| a.origin == Origin6::LinkLocal && a.usable()).map(|a| a.ip)
    }

    /// The DNS servers advertised and still valid.
    pub fn dns_servers(&self) -> Vec<Ipv6> {
        self.rdnss.iter().map(|r| r.0).collect()
    }
}

/// Where a packet is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum To {
    /// One of our usable addresses (or anything, on loopback).
    Local,
    /// A group we listen to.
    Multicast,
    /// A tentative address of ours: only neighbour discovery may use it.
    Tentative,
}

/// Seconds to microseconds from now; u32::MAX is infinity.
fn until(now: u64, secs: u32) -> u64 {
    if secs == u32::MAX { u64::MAX } else { now.saturating_add(u64::from(secs) * 1_000_000) }
}

/// RFC 6724's default policy table (Windows's): precedence and label.
fn policy(a: Ipv6) -> (u8, u8) {
    let in_prefix = |p: &str, len: u8| a.same_prefix(Ipv6::parse(p).unwrap_or_default(), len);
    if a.is_loopback() {
        (50, 0)
    } else if a.to_v4_mapped().is_some() {
        (35, 4)
    } else if in_prefix("2002::", 16) {
        (30, 2)
    } else if in_prefix("2001::", 32) {
        (5, 5)
    } else if a.is_unique_local() {
        (3, 13)
    } else if in_prefix("::", 96) {
        (1, 3)
    } else if a.is_site_local() {
        (1, 11)
    } else if in_prefix("3ffe::", 16) {
        (1, 12)
    } else {
        (40, 1)
    }
}

/// An address of either family as RFC 6724 sees it (IPv4 as IPv4-mapped).
fn as6(a: IpAddr) -> Ipv6 {
    match a {
        IpAddr::V4(v) => Ipv6::v4_mapped(v),
        IpAddr::V6(v) => v,
    }
}

/// RFC 6724 3.2's scope of an IPv4 address (as IPv4-mapped): link-local
/// for 169.254/16 and loopback, global otherwise.
fn scope_of(a: IpAddr) -> u8 {
    match a {
        IpAddr::V4(v) if v.is_loopback() || v.0[0] == 169 && v.0[1] == 254 => SCOPE_LINK,
        IpAddr::V4(_) => SCOPE_GLOBAL,
        IpAddr::V6(v) => v.scope(),
    }
}

impl Stack {
    // -------------------------------------------------------- set-up ----

    /// The loopback interface's ::1.
    pub(super) fn loopback6(&mut self) {
        let v6 = &mut self.ifaces[0].v6;
        v6.enabled = true;
        v6.mtu = LOOPBACK_MTU;
        v6.addrs.push(Addr6 { ip: Ipv6::LOCALHOST, prefix: 128, origin: Origin6::Loopback, state: AddrState::Preferred, valid_until: u64::MAX, preferred_until: u64::MAX, dad_count: 0 });
    }

    /// Turns IPv6 on for an Ethernet interface: `secret` keys its
    /// interface identifiers (the kernel keeps it, so addresses stay the
    /// same from boot to boot). Starts at once if the link is up.
    pub fn enable_ipv6(&mut self, now: u64, drv: &mut dyn Driver, index: u32, secret: [u8; 32]) {
        let Some(i) = self.ifi(index).filter(|&i| self.ifaces[i].kind == IfKind::Ethernet) else { return };
        let v6 = &mut self.ifaces[i].v6;
        if v6.enabled {
            return;
        }
        v6.enabled = true;
        v6.secret = secret;
        if self.ifaces[i].up {
            self.start6(now, drv, i);
        }
    }

    /// The link is up: a link-local address, then router solicitations.
    pub(super) fn start6(&mut self, now: u64, _drv: &mut dyn Driver, i: usize) {
        let t = self.timing;
        let f = &mut self.ifaces[i];
        if !f.v6.enabled || f.kind != IfKind::Ethernet || !f.up {
            return;
        }
        f.v6.mtu = f.v6.device_mtu.max(ip6::MIN_MTU);
        f.v6.hop_limit = t.ttl;
        f.v6.base_reachable_us = t.reachable_us;
        f.v6.retrans_us = t.nd_retrans_us;
        f.v6.rs_left = t.router_solicits;
        f.v6.rs_next = u64::MAX;
        let reach = self.reachable_time();
        self.ifaces[i].v6.reachable_us = reach;
        let ll = self.iid(i, Ipv6::new([0xFE80, 0, 0, 0, 0, 0, 0, 0]), 0);
        if !self.ifaces[i].v6.addrs.iter().any(|a| a.origin == Origin6::LinkLocal) {
            self.add_addr6(now, i, ll, 64, Origin6::LinkLocal, u64::MAX, u64::MAX, 0);
        }
        // Addresses given by hand are checked again.
        let manual: Vec<Ipv6> = self.ifaces[i].v6.addrs.iter().filter(|a| a.origin == Origin6::Manual).map(|a| a.ip).collect();
        for ip in manual {
            self.retry_addr6(now, i, ip);
        }
    }

    fn retry_addr6(&mut self, now: u64, i: usize, ip: Ipv6) {
        let delay = self.rng.below(self.timing.max_start_delay_us.max(1));
        let dad = self.timing.dad_transmits;
        if let Some(a) = self.ifaces[i].v6.addrs.iter_mut().find(|a| a.ip == ip) {
            a.state = if dad == 0 { AddrState::Preferred } else { AddrState::Tentative { sent: 0, next: now + delay } };
        }
        self.join6(now, i, ip.solicited_node());
        if dad == 0 {
            self.addr6_ready(now, i, ip);
        }
        self.timers.arm(Kind::Addr6(self.ifaces[i].index), now + delay);
    }

    /// The link went down: what was learnt goes; addresses given by hand
    /// wait to be checked again.
    pub(super) fn link_down6(&mut self, i: usize) {
        let index = self.ifaces[i].index;
        let v6 = &mut self.ifaces[i].v6;
        if !v6.enabled {
            return;
        }
        let held = v6.nd.flush();
        self.stats.drops[Drop::LinkDown as usize] += held.len() as u64;
        let gone: Vec<Ipv6> = v6.addrs.iter().filter(|a| a.origin != Origin6::Manual && a.usable()).map(|a| a.ip).collect();
        v6.addrs.retain(|a| a.origin == Origin6::Manual);
        for a in v6.addrs.iter_mut() {
            a.state = AddrState::Tentative { sent: 0, next: u64::MAX };
        }
        v6.routers.clear();
        v6.prefixes.clear();
        v6.redirects.clear();
        v6.groups.clear();
        v6.general_report = None;
        v6.rs_left = 0;
        let had_dns = !v6.rdnss.is_empty();
        v6.rdnss.clear();
        v6.mtu = v6.device_mtu;
        for addr in gone {
            self.event(Event::Address6Gone { iface: index, addr });
        }
        if had_dns {
            self.event(Event::Dns6 { iface: index, servers: Vec::new() });
        }
    }

    /// RFC 7217's interface identifier for `prefix` (its first 64 bits)
    /// on interface `i`: F(prefix, the MAC, DAD_Counter, the secret),
    /// never one RFC 5453 reserves.
    fn iid(&self, i: usize, prefix: Ipv6, counter: u8) -> Ipv6 {
        let f = &self.ifaces[i];
        let mut c = counter;
        loop {
            let mut id = Vec::with_capacity(15);
            id.extend_from_slice(&prefix.0[..8]);
            id.extend_from_slice(&f.mac);
            id.push(c);
            let h = tcp::keyed_hash(&f.v6.secret, &id);
            let mut b = prefix.0;
            b[8..].copy_from_slice(&h[..8]);
            let iid = &b[8..];
            let reserved = iid == [0; 8] || (iid[..7] == [0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF] && iid[7] >= 0x80);
            if !reserved || c == u8::MAX {
                return Ipv6(b);
            }
            c += 1;
        }
    }

    /// Adds an address, tentative until duplicate address detection is
    /// done (it starts after a random delay of up to a second, RFC 4862
    /// 5.4.2).
    #[allow(clippy::too_many_arguments)]
    fn add_addr6(&mut self, now: u64, i: usize, ip: Ipv6, prefix: u8, origin: Origin6, valid_until: u64, preferred_until: u64, dad_count: u8) {
        if self.ifaces[i].v6.addrs.len() >= MAX_ADDRESSES || self.ifaces[i].v6.addrs.iter().any(|a| a.ip == ip) {
            return;
        }
        self.ifaces[i].v6.addrs.push(Addr6 { ip, prefix, origin, state: AddrState::Tentative { sent: 0, next: u64::MAX }, valid_until, preferred_until, dad_count });
        self.retry_addr6(now, i, ip);
    }

    /// Adds an IPv6 address by hand (checked for duplicates first); its
    /// prefix is on-link.
    pub fn add_address6(&mut self, now: u64, index: u32, ip: Ipv6, prefix: u8) -> Result<(), Error> {
        let i = self.ifi(index).ok_or(Error::Invalid)?;
        if !ip.is_unicast() || !(1..=128).contains(&prefix) || self.ifaces[i].kind != IfKind::Ethernet || !self.ifaces[i].v6.enabled {
            return Err(Error::Invalid);
        }
        if self.ifaces.iter().any(|f| f.v6.addrs.iter().any(|a| a.ip == ip)) {
            return Err(Error::AddrInUse);
        }
        if self.ifaces[i].v6.addrs.len() >= MAX_ADDRESSES {
            return Err(Error::NoBuffers);
        }
        self.add_addr6(now, i, ip, prefix, Origin6::Manual, u64::MAX, u64::MAX, 0);
        Ok(())
    }

    /// A neighbour that never ages.
    pub fn add_neighbour6(&mut self, index: u32, ip: Ipv6, mac: Mac) {
        if let Some(i) = self.ifi(index) {
            let _ = self.ifaces[i].v6.nd.add_static(ip, mac);
        }
    }

    fn join6(&mut self, now: u64, i: usize, group: Ipv6) {
        let robustness = self.timing.mld_robustness;
        let v6 = &mut self.ifaces[i].v6;
        if let Some(g) = v6.groups.iter_mut().find(|g| g.addr == group) {
            g.users += 1;
            return;
        }
        if v6.groups.len() >= MAX_GROUPS {
            return;
        }
        v6.groups.push(Group { addr: group, users: 1, reports_left: robustness, next_report: now, query_report: None });
        self.timers.arm(Kind::Addr6(self.ifaces[i].index), now);
    }

    fn leave6(&mut self, drv: &mut dyn Driver, i: usize, group: Ipv6) {
        let v6 = &mut self.ifaces[i].v6;
        let Some(k) = v6.groups.iter().position(|g| g.addr == group) else { return };
        v6.groups[k].users -= 1;
        if v6.groups[k].users == 0 {
            v6.groups.remove(k);
            if self.ifaces[i].up {
                self.send_mld(drv, i, &[(ip6::CHANGE_TO_INCLUDE, group)]);
            }
        }
    }

    fn addr6_ready(&mut self, now: u64, i: usize, ip: Ipv6) {
        let index = self.ifaces[i].index;
        let Some(a) = self.ifaces[i].v6.addrs.iter().find(|a| a.ip == ip).copied() else { return };
        if a.origin == Origin6::LinkLocal && self.ifaces[i].v6.rs_left > 0 {
            let delay = self.rng.below(self.timing.max_start_delay_us.max(1));
            self.ifaces[i].v6.rs_next = now + delay;
            self.timers.arm(Kind::Addr6(index), now + delay);
        }
        if a.origin == Origin6::Manual && a.prefix < 128 && !self.ifaces[i].v6.prefixes.iter().any(|p| p.prefix == ip.network(a.prefix) && p.len == a.prefix) {
            self.ifaces[i].v6.prefixes.push(Prefix6 { prefix: ip.network(a.prefix), len: a.prefix, until: u64::MAX });
        }
        self.event(Event::Address6Ready { iface: index, addr: ip });
    }

    /// Another node has (or is trying for) a tentative address of ours.
    fn dad_failed(&mut self, now: u64, drv: &mut dyn Driver, i: usize, ip: Ipv6) {
        let index = self.ifaces[i].index;
        let Some(k) = self.ifaces[i].v6.addrs.iter().position(|a| a.ip == ip) else { return };
        let a = self.ifaces[i].v6.addrs[k];
        self.stats.dad_conflicts += 1;
        self.event(Event::Duplicate6 { iface: index, addr: ip, in_use: false });
        self.leave6(drv, i, ip.solicited_node());
        let regenerate = matches!(a.origin, Origin6::Slaac | Origin6::LinkLocal) && a.dad_count < IDGEN_RETRIES;
        if regenerate {
            self.ifaces[i].v6.addrs.remove(k);
            let next = self.iid(i, ip.network(64), a.dad_count + 1);
            self.add_addr6(now, i, next, a.prefix, a.origin, a.valid_until, a.preferred_until, a.dad_count + 1);
        } else {
            self.ifaces[i].v6.addrs[k].state = AddrState::Duplicate;
        }
    }

    // --------------------------------------------------------- timers ----

    pub(super) fn addr6_timer(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        if !self.ifaces[i].v6.enabled || !self.ifaces[i].up {
            return;
        }
        let t = self.timing;
        // Duplicate address detection.
        let mut probes = Vec::new();
        let mut ready = Vec::new();
        let retrans = self.ifaces[i].v6.retrans_us;
        for a in self.ifaces[i].v6.addrs.iter_mut() {
            if let AddrState::Tentative { sent, next } = a.state {
                if next <= now {
                    if sent < t.dad_transmits {
                        probes.push(a.ip);
                        a.state = AddrState::Tentative { sent: sent + 1, next: now + retrans };
                    } else {
                        a.state = AddrState::Preferred;
                        ready.push(a.ip);
                    }
                }
            }
        }
        // MLD reports due (before the probes: RFC 4862 5.4.2 has the
        // group joined before the first solicitation).
        let mut records = Vec::new();
        let interval = t.mld_interval_us;
        let general = self.ifaces[i].v6.general_report.is_some_and(|g| g <= now);
        for g in self.ifaces[i].v6.groups.iter_mut() {
            let queried = g.query_report.is_some_and(|q| q <= now);
            if general || queried {
                records.push((ip6::MODE_IS_EXCLUDE, g.addr));
            } else if g.reports_left > 0 && g.next_report <= now {
                records.push((ip6::CHANGE_TO_EXCLUDE, g.addr));
            }
            if general || queried {
                g.query_report = None;
            }
            if g.reports_left > 0 && g.next_report <= now {
                g.reports_left -= 1;
                g.next_report = now + interval;
            }
        }
        if general {
            self.ifaces[i].v6.general_report = None;
        }
        if !records.is_empty() {
            self.send_mld(drv, i, &records);
        }
        for ip in probes {
            self.send_ns(drv, i, ip, None, true);
        }
        for ip in ready {
            self.addr6_ready(now, i, ip);
        }
        // Lifetimes.
        let expired: Vec<Ipv6> = self.ifaces[i].v6.addrs.iter().filter(|a| a.valid_until <= now).map(|a| a.ip).collect();
        for ip in expired {
            let was = self.ifaces[i].v6.addrs.iter().any(|a| a.ip == ip && a.usable());
            self.ifaces[i].v6.addrs.retain(|a| a.ip != ip);
            self.leave6(drv, i, ip.solicited_node());
            if was {
                self.event(Event::Address6Gone { iface: index, addr: ip });
            }
        }
        let v6 = &mut self.ifaces[i].v6;
        let gone_routers: Vec<Ipv6> = v6.routers.iter().filter(|r| r.until <= now).map(|r| r.addr).collect();
        v6.routers.retain(|r| r.until > now);
        v6.redirects.retain(|_, hop| !gone_routers.contains(hop));
        v6.prefixes.retain(|p| p.until > now);
        let dns_before = v6.rdnss.len();
        v6.rdnss.retain(|r| r.1 > now);
        if v6.rdnss.len() != dns_before {
            let servers = v6.dns_servers();
            self.event(Event::Dns6 { iface: index, servers });
        }
        // Router solicitations, until an advertisement comes.
        let v6 = &mut self.ifaces[i].v6;
        if v6.rs_left > 0 && v6.rs_next <= now && v6.routers.is_empty() {
            v6.rs_left -= 1;
            v6.rs_next = if v6.rs_left > 0 { now + t.router_solicit_interval_us } else { u64::MAX };
            self.send_rs(drv, i);
        }
        self.arm_addr6(i);
    }

    fn arm_addr6(&mut self, i: usize) {
        let v6 = &self.ifaces[i].v6;
        let mut next = u64::MAX;
        for a in &v6.addrs {
            if let AddrState::Tentative { next: n, .. } = a.state {
                next = next.min(n);
            }
            next = next.min(a.valid_until);
        }
        for r in &v6.routers {
            next = next.min(r.until);
        }
        for p in &v6.prefixes {
            next = next.min(p.until);
        }
        for r in &v6.rdnss {
            next = next.min(r.1);
        }
        if v6.rs_left > 0 {
            next = next.min(v6.rs_next);
        }
        for g in &v6.groups {
            if g.reports_left > 0 {
                next = next.min(g.next_report);
            }
            if let Some(q) = g.query_report {
                next = next.min(q);
            }
        }
        if let Some(g) = v6.general_report {
            next = next.min(g);
        }
        if next != u64::MAX {
            self.timers.arm(Kind::Addr6(self.ifaces[i].index), next);
        }
    }

    pub(super) fn nd_timer(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        let retrans = self.ifaces[i].v6.retrans_us;
        let work = self.ifaces[i].v6.nd.timer(now, retrans);
        for w in work {
            match w {
                nd::Work::Solicit(ip, mac) => self.send_ns(drv, i, ip, mac, false),
                nd::Work::Failed(ip, held, _) => {
                    // A router stays on the list, ranked lower (RFC 4861
                    // 6.3.6); redirects to the neighbour are forgotten.
                    let v6 = &mut self.ifaces[i].v6;
                    for r in v6.routers.iter_mut().filter(|r| r.addr == ip) {
                        r.unreachable = true;
                    }
                    v6.redirects.retain(|_, hop| *hop != ip);
                    for p in held {
                        self.stats.drops[Drop::NdUnresolved as usize] += 1;
                        // RFC 4861 7.2.2: address unreachable, to the
                        // packet's sender (here, one of our sockets).
                        let src = Ipv6(p.get(8..24).and_then(|s| s.try_into().ok()).unwrap_or([0; 16]));
                        self.icmp6_error_input(now, drv, src, ip6::UNREACHABLE, ip6::UNREACH_ADDRESS, [0; 4], &p);
                    }
                }
            }
        }
        if let Some(t) = self.ifaces[i].v6.nd.next_deadline() {
            self.timers.arm(Kind::Nd(index), t);
        }
    }

    pub(super) fn reassembly6_timer(&mut self, now: u64, drv: &mut dyn Driver) {
        for e in self.reasm6.expire(now) {
            self.stats.drops[Drop::ReassemblyTimeout as usize] += 1;
            if let (Some(first), Some(i)) = (e.first, self.ifi(e.iface)) {
                self.icmp6_error(now, drv, i, ip6::TIME_EXCEEDED, ip6::EXCEEDED_REASSEMBLY, [0; 4], &first, false, false);
            }
        }
        if let Some(t) = self.reasm6.next_deadline() {
            self.timers.arm(Kind::Reassembly6, t);
        }
    }

    // -------------------------------------------------------- routing ----

    /// The interface positions IPv6 may leave by.
    fn eligible6(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.ifaces.len()).filter(|&i| {
            let f = &self.ifaces[i];
            f.kind == IfKind::Ethernet && f.up && f.v6.enabled && f.v6.addrs.iter().any(|a| a.usable())
        })
    }

    /// The route to `dst`: (interface position, next hop, source address).
    /// `from` is a source the caller chose (it must be ours).
    pub(super) fn route6(&self, dst: Ipv6, from: Option<Ipv6>) -> Result<(usize, Ipv6, Ipv6), Error> {
        let from = from.filter(|a| !a.is_unspecified());
        let owner = |a: Ipv6| self.ifaces.iter().position(|f| f.v6.is_local(a));
        if dst.is_loopback() || self.ifaces.iter().any(|f| f.v6.is_local(dst)) {
            if let Some(a) = from {
                owner(a).ok_or(Error::AddrNotAvailable)?;
            }
            let src = from.unwrap_or(if dst.is_loopback() { Ipv6::LOCALHOST } else { dst });
            return Ok((0, dst, src));
        }
        if dst.is_unspecified() || dst.to_v4_mapped().is_some() {
            return Err(Error::AddrNotAvailable);
        }
        let pinned = match from {
            Some(a) if a.is_loopback() => return Err(Error::NoRoute),
            Some(a) => Some(owner(a).ok_or(Error::AddrNotAvailable)?),
            None => None,
        };
        let candidates: Vec<usize> = self.eligible6().filter(|&i| pinned.is_none_or(|p| p == i)).collect();
        // Best: (rank, interface, next hop).
        let mut best: Option<(u32, usize, Ipv6)> = None;
        let mut offer = |rank: u32, i: usize, hop: Ipv6| {
            if best.is_none_or(|b| rank > b.0) {
                best = Some((rank, i, hop));
            }
        };
        for &i in &candidates {
            let v6 = &self.ifaces[i].v6;
            if dst.is_multicast() || dst.is_link_local() {
                // The interface that knows the neighbour, else the first.
                let knows = v6.nd.get(dst).is_some() || dst.is_multicast();
                offer(if knows { 2 } else { 1 }, i, dst);
                continue;
            }
            if let Some(&hop) = v6.redirects.get(&dst) {
                offer(1000, i, hop);
            }
            if let Some(p) = v6.prefixes.iter().filter(|p| dst.same_prefix(p.prefix, p.len)).map(|p| p.len).max() {
                offer(100 + u32::from(p), i, dst);
            }
            // Reachable or probably so first, then any not being resolved
            // now, then the first (RFC 4861 6.3.6).
            let failing = |r: &Router6| v6.nd.get(r.addr).is_some_and(|e| matches!(e.state, nd::State::Incomplete { .. }));
            let known = |r: &Router6| v6.nd.get(r.addr).is_some_and(|e| !matches!(e.state, nd::State::Incomplete { .. }));
            let good = |r: &&Router6| known(r) || (!r.unreachable && !failing(r));
            if let Some(r) = v6.routers.iter().find(good).or_else(|| v6.routers.iter().find(|r| !failing(r))).or_else(|| v6.routers.first()) {
                // Default routers on several interfaces: the one whose
                // interface has the address closest to the destination
                // (the source RFC 6724's rule 8 would pick), so the packet
                // leaves where its source lives.
                let near = v6.addrs.iter().filter(|a| a.usable() && !a.ip.is_link_local()).map(|a| a.ip.common_prefix(dst).min(64) as u32).max().unwrap_or(0);
                offer(10 + near, i, r.addr);
            }
        }
        let (_, i, hop) = best.ok_or(Error::NoRoute)?;
        let src = match from {
            Some(a) => a,
            None => self.select_source6(dst, Some(i)).ok_or(Error::NoRoute)?,
        };
        Ok((i, hop, src))
    }

    /// RFC 6724 section 5's choice of a source for `dst`, among the usable
    /// addresses (those of interface `out` only for a link-local or
    /// multicast destination of link scope).
    fn select_source6(&self, dst: Ipv6, out: Option<usize>) -> Option<Ipv6> {
        let now = self.now_hint;
        let link_only = dst.scope() <= SCOPE_LINK;
        let mut cands: Vec<(Ipv6, bool, bool, u8)> = Vec::new();
        for (k, f) in self.ifaces.iter().enumerate() {
            if f.kind != IfKind::Ethernet || !f.v6.enabled {
                continue;
            }
            if link_only && out.is_some_and(|o| o != k) {
                continue;
            }
            for a in f.v6.addrs.iter().filter(|a| a.usable()) {
                cands.push((a.ip, a.deprecated(now), out == Some(k), a.prefix));
            }
        }
        let ds = dst.scope();
        let dl = policy(dst).1;
        cands
            .into_iter()
            .max_by(|a, b| {
                use core::cmp::Ordering;
                // Rule 1: the same address.
                let r1 = (a.0 == dst).cmp(&(b.0 == dst));
                if r1 != Ordering::Equal {
                    return r1;
                }
                // Rule 2: the appropriate scope.
                let (sa, sb) = (a.0.scope(), b.0.scope());
                if sa != sb {
                    return if sa < sb { if sa < ds { Ordering::Less } else { Ordering::Greater } } else if sb < ds { Ordering::Greater } else { Ordering::Less };
                }
                // Rule 3: avoid deprecated addresses.
                let r3 = (!a.1).cmp(&!b.1);
                if r3 != Ordering::Equal {
                    return r3;
                }
                // Rule 5: the outgoing interface.
                let r5 = a.2.cmp(&b.2);
                if r5 != Ordering::Equal {
                    return r5;
                }
                // Rule 6: a matching label.
                let r6 = (policy(a.0).1 == dl).cmp(&(policy(b.0).1 == dl));
                if r6 != Ordering::Equal {
                    return r6;
                }
                // Rule 8: the longest matching prefix (within the
                // address's prefix).
                let la = a.0.common_prefix(dst).min(a.3.max(64));
                let lb = b.0.common_prefix(dst).min(b.3.max(64));
                la.cmp(&lb)
            })
            .map(|c| c.0)
    }

    /// The source address the stack would use toward `dst` (either
    /// family), if it can reach it.
    pub fn source_address(&self, dst: IpAddr) -> Option<IpAddr> {
        match dst {
            IpAddr::V4(d) => self.route(d, None).ok().map(|r| IpAddr::V4(r.2)),
            IpAddr::V6(d) => self.route6(d, None).ok().map(|r| IpAddr::V6(r.2)),
        }
    }

    /// Sorts destinations by RFC 6724 section 6's rules (Windows's order
    /// for getaddrinfo and SIO_ADDRESS_LIST_SORT): usable first, matching
    /// scope, not deprecated, matching label, higher precedence, smaller
    /// scope, longest matching prefix; otherwise as they were.
    pub fn sort_destinations(&self, list: &mut [IpAddr]) {
        let now = self.now_hint;
        let info = |d: IpAddr| {
            let src = self.source_address(d);
            let deprecated = match src {
                Some(IpAddr::V6(s)) => self.ifaces.iter().flat_map(|f| f.v6.addrs.iter()).any(|a| a.ip == s && a.deprecated(now)),
                _ => false,
            };
            (src, deprecated)
        };
        let keyed: Vec<(IpAddr, Option<IpAddr>, bool)> = list.iter().map(|&d| {
            let (s, dep) = info(d);
            (d, s, dep)
        }).collect();
        let mut order: Vec<usize> = (0..keyed.len()).collect();
        order.sort_by(|&x, &y| {
            use core::cmp::Ordering;
            let (da, sa, depa) = keyed[x];
            let (db, sb, depb) = keyed[y];
            // Rule 1: avoid unusable destinations.
            let r = sa.is_none().cmp(&sb.is_none());
            if r != Ordering::Equal {
                return r;
            }
            let pref = |a: bool, b: bool| if a == b { Ordering::Equal } else if a { Ordering::Less } else { Ordering::Greater };
            // Rule 2: matching scope.
            let r = pref(sa.is_some_and(|s| scope_of(s) == scope_of(da)), sb.is_some_and(|s| scope_of(s) == scope_of(db)));
            if r != Ordering::Equal {
                return r;
            }
            // Rule 3: avoid deprecated sources.
            let r = pref(!depa, !depb);
            if r != Ordering::Equal {
                return r;
            }
            // Rule 5: matching label.
            let r = pref(sa.is_some_and(|s| policy(as6(s)).1 == policy(as6(da)).1), sb.is_some_and(|s| policy(as6(s)).1 == policy(as6(db)).1));
            if r != Ordering::Equal {
                return r;
            }
            // Rule 6: higher precedence.
            let r = policy(as6(db)).0.cmp(&policy(as6(da)).0);
            if r != Ordering::Equal {
                return r;
            }
            // Rule 8: smaller scope.
            let r = scope_of(da).cmp(&scope_of(db));
            if r != Ordering::Equal {
                return r;
            }
            // Rule 9: longest matching prefix (IPv6 only).
            if let (IpAddr::V6(a), IpAddr::V6(b), Some(IpAddr::V6(s1)), Some(IpAddr::V6(s2))) = (da, db, sa, sb) {
                return s2.common_prefix(b).min(64).cmp(&s1.common_prefix(a).min(64));
            }
            Ordering::Equal
        });
        let sorted: Vec<IpAddr> = order.into_iter().map(|k| keyed[k].0).collect();
        list.copy_from_slice(&sorted);
    }

    /// Every DNS server known: DHCP's, then router advertisements'.
    pub fn dns_servers(&self) -> Vec<IpAddr> {
        let mut out: Vec<IpAddr> = Vec::new();
        for f in &self.ifaces {
            if let Some(l) = &f.lease {
                for d in &l.dns {
                    out.push(IpAddr::V4(*d));
                }
            }
        }
        for f in &self.ifaces {
            for d in f.v6.dns_servers() {
                out.push(IpAddr::V6(d));
            }
        }
        out.dedup();
        out
    }

    /// The interface index of a local IPv6 address (a link-local
    /// address's scope id), 0 if none.
    pub fn scope_of(&self, a: Ipv6) -> u32 {
        self.ifaces.iter().find(|f| f.kind == IfKind::Ethernet && f.v6.addrs.iter().any(|x| x.ip == a)).map_or(0, |f| f.index)
    }

    /// A usable address of ours on the interface with `index` (a
    /// link-local destination's zone): the link-local one.
    pub fn link_local_of(&self, index: u32) -> Option<Ipv6> {
        self.interface(index).and_then(|f| f.v6.link_local())
    }

    // ---------------------------------------------------------- input ----

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ip6_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, packet: &[u8], src_mac: Mac, link_multicast: bool, l4_ok: bool) {
        self.now_hint = now;
        self.stats.ip6_in += 1;
        let (h, payload) = match H6::parse(packet) {
            Ok(x) => x,
            Err(ip6::HeaderError::TooShort) => return self.dropped(Drop::Ip6Short),
            Err(ip6::HeaderError::Version) => return self.dropped(Drop::Ip6Version),
            Err(ip6::HeaderError::PayloadLength) => return self.dropped(Drop::Ip6Length),
        };
        let raw = &packet[..ip6::HEADER + h.payload_len];
        let wire = self.ifaces[i].kind == IfKind::Ethernet;
        if wire && (h.src.is_multicast() || h.src.is_loopback() || h.src.to_v4_mapped().is_some() || h.dst.is_loopback()) {
            return self.dropped(Drop::Ip6MartianSource);
        }
        let v6 = &self.ifaces[i].v6;
        let to = if !wire {
            To::Local
        } else if h.dst.is_multicast() {
            if !v6.joined(h.dst) {
                return self.dropped(Drop::Ip6NotForUs);
            }
            To::Multicast
        } else {
            match v6.addrs.iter().find(|a| a.ip == h.dst).map(|a| a.state) {
                Some(AddrState::Preferred) => To::Local,
                Some(AddrState::Tentative { .. }) => To::Tentative,
                _ => return self.dropped(Drop::Ip6NotForUs),
            }
        };
        let chain = match ip6::walk(h.next, payload, h.dst.is_multicast()) {
            Ok(c) => c,
            Err(ip6::ChainError::Problem { code, pointer, multicast_too }) => {
                self.dropped(Drop::Ip6Problem);
                if to != To::Tentative {
                    self.icmp6_error(now, drv, i, ip6::PARAMETER_PROBLEM, code, (pointer as u32).to_be_bytes(), raw, link_multicast, multicast_too);
                }
                return;
            }
            Err(ip6::ChainError::Discard) => return self.dropped(Drop::Ip6Option),
            Err(_) => return self.dropped(Drop::Ip6Chain),
        };
        if let Some(f) = chain.frag {
            self.stats.fragments6_in += 1;
            if to == To::Tentative {
                return self.dropped(Drop::Ip6Tentative);
            }
            let index = self.ifaces[i].index;
            match self.reasm6.add(now, index, &h, payload, &f, raw) {
                crate::frag6::Outcome::Pending | crate::frag6::Outcome::Duplicate => {}
                crate::frag6::Outcome::Complete(h2, p2) => {
                    self.stats.reassembled6 += 1;
                    let mut whole = alloc::vec![0u8; ip6::HEADER];
                    h2.write(&mut whole);
                    whole.extend_from_slice(&p2);
                    match ip6::walk(h2.next, &p2, h2.dst.is_multicast()) {
                        // Neighbour discovery is never taken in fragments
                        // (RFC 6980).
                        Ok(c) if c.frag.is_none() && c.proto == ip6::NH_ICMP6 && p2.get(c.offset).is_some_and(|&t| (ip6::ROUTER_SOLICIT..=ip6::REDIRECT).contains(&t)) => self.dropped(Drop::NdInvalid),
                        Ok(c) if c.frag.is_none() => self.deliver6(now, drv, i, &h2, &p2, &c, to, src_mac, link_multicast, false, &whole),
                        _ => self.dropped(Drop::Ip6Chain),
                    }
                }
                crate::frag6::Outcome::Problem(pointer) => {
                    self.dropped(Drop::Ip6Problem);
                    self.icmp6_error(now, drv, i, ip6::PARAMETER_PROBLEM, ip6::PP_HEADER, (pointer as u32).to_be_bytes(), raw, link_multicast, false);
                }
                crate::frag6::Outcome::Dropped(why) => self.dropped(match why {
                    frag::Why::Overlap => Drop::ReassemblyOverlap,
                    frag::Why::TooBig => Drop::ReassemblyTooBig,
                    frag::Why::Dead => Drop::ReassemblyDead,
                    frag::Why::BadLength => Drop::ReassemblyBadLength,
                }),
            }
            if let Some(t) = self.reasm6.next_deadline() {
                self.timers.arm(Kind::Reassembly6, t);
            }
            return;
        }
        self.deliver6(now, drv, i, &h, payload, &chain, to, src_mac, link_multicast, l4_ok, raw);
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver6(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, payload: &[u8], chain: &ip6::Chain, to: To, src_mac: Mac, link_multicast: bool, l4_ok: bool, raw: &[u8]) {
        let upper = payload.get(chain.offset..).unwrap_or(&[]);
        match chain.proto {
            ip6::NH_ICMP6 => self.icmp6_input(now, drv, i, h, upper, to, src_mac, chain.router_alert),
            _ if to == To::Tentative => self.dropped(Drop::Ip6Tentative),
            ip6::NH_UDP => self.udp6_input(now, drv, i, h, upper, to, link_multicast, raw),
            ip6::NH_TCP => self.tcp_input(now, drv, IpAddr::V6(h.src), IpAddr::V6(h.dst), upper, to == To::Local, l4_ok),
            ip6::NH_NONE => self.stats.ip6_delivered += 1,
            _ => {
                self.dropped(Drop::Ip6Problem);
                if to == To::Local {
                    self.icmp6_error(now, drv, i, ip6::PARAMETER_PROBLEM, ip6::PP_NEXT_HEADER, (chain.named as u32).to_be_bytes(), raw, link_multicast, false);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn udp6_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, p: &[u8], to: To, link_multicast: bool, raw: &[u8]) {
        self.stats.udp_in += 1;
        if p.len() < wire::UDP_HEADER {
            return self.dropped(Drop::UdpShort);
        }
        let len = usize::from(u16::from_be_bytes([p[4], p[5]]));
        if len < wire::UDP_HEADER || len > p.len() {
            return self.dropped(Drop::UdpLength);
        }
        let p = &p[..len];
        if p[6] == 0 && p[7] == 0 {
            return self.dropped(Drop::Udp6NoChecksum);
        }
        if wire::finish(wire::sum(p, ip6::pseudo_sum(h.src, h.dst, ip6::NH_UDP, len))) != 0 {
            return self.dropped(Drop::UdpChecksum);
        }
        let (sport, dport) = (u16::from_be_bytes([p[0], p[1]]), u16::from_be_bytes([p[2], p[3]]));
        let index = self.ifaces[i].index;
        if !self.udp_deliver(i, index, IpAddr::V6(h.src), sport, IpAddr::V6(h.dst), dport, &p[wire::UDP_HEADER..], false) {
            self.dropped(Drop::UdpNoPort);
            if to == To::Local {
                self.icmp6_error(now, drv, i, ip6::UNREACHABLE, ip6::UNREACH_PORT, [0; 4], raw, link_multicast, false);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn icmp6_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, msg: &[u8], to: To, src_mac: Mac, router_alert: bool) {
        self.stats.icmp6_in += 1;
        let m = match Icmp6::parse(msg, h.src, h.dst) {
            Ok(m) => m,
            Err(ip6::IcmpError::TooShort) => return self.dropped(Drop::Icmp6Short),
            Err(ip6::IcmpError::Checksum) => return self.dropped(Drop::Icmp6Checksum),
        };
        if to == To::Tentative && !matches!(m.kind, ip6::NEIGHBOR_SOLICIT | ip6::NEIGHBOR_ADVERT) {
            return self.dropped(Drop::Ip6Tentative);
        }
        // Neighbour discovery's checks (RFC 4861 6.1, 7.1, 8.1): hop limit
        // 255 (so it came from the link), code 0.
        let nd_ok = h.hop_limit == 255 && m.code == 0;
        self.stats.ip6_delivered += 1;
        match m.kind {
            ip6::ECHO_REQUEST if m.code == 0 => {
                if to != To::Local || h.src.is_unspecified() {
                    return self.dropped(Drop::IcmpBroadcastEcho);
                }
                let data = m.data.to_vec();
                let rest = m.rest;
                let (src, dst) = (h.dst, h.src);
                if let Ok((k, hop, src)) = self.route6(dst, Some(src)) {
                    let msg = ip6::icmp6(src, dst, ip6::ECHO_REPLY, 0, rest, &data);
                    self.stats.echo_replies_out += 1;
                    self.stats.icmp6_out += 1;
                    let head = H6::new(src, dst, ip6::NH_ICMP6, self.hop_limit6(k), msg.len());
                    let _ = self.send6_on(now, drv, k, hop, head, &|off, buf| copy_parts(&[&msg], off, buf), true);
                }
            }
            ip6::ECHO_REPLY => {
                let ev = EchoEvent::Reply { from: IpAddr::V6(h.src), seq: m.seq(), ttl: h.hop_limit, data: m.data.to_vec() };
                if !self.echo_event(m.ident(), ev) {
                    self.dropped(Drop::IcmpUnmatched);
                }
            }
            ip6::UNREACHABLE | ip6::TOO_BIG | ip6::TIME_EXCEEDED | ip6::PARAMETER_PROBLEM => {
                if !self.icmp6_error_input(now, drv, h.src, m.kind, m.code, m.rest, m.data) {
                    self.dropped(Drop::IcmpUnmatched);
                }
            }
            ip6::ROUTER_ADVERT if nd_ok => self.ra_input(now, drv, i, h, &m),
            ip6::NEIGHBOR_SOLICIT if nd_ok => self.ns_input(now, drv, i, h, &m, src_mac),
            ip6::NEIGHBOR_ADVERT if nd_ok => self.na_input(now, drv, i, h, &m),
            ip6::REDIRECT if nd_ok => self.redirect_input(now, drv, i, h, &m),
            ip6::MLD_QUERY => self.mld_query_input(now, i, h, &m, router_alert),
            ip6::ROUTER_ADVERT | ip6::NEIGHBOR_SOLICIT | ip6::NEIGHBOR_ADVERT | ip6::REDIRECT => self.dropped(Drop::NdInvalid),
            // Router solicitations (a host ignores them), MLD reports and
            // the rest.
            _ => {}
        }
    }

    /// Packets the neighbour cache let go: out to `mac`.
    fn flush_held6(&mut self, drv: &mut dyn Driver, i: usize, mac: Mac, held: Vec<Vec<u8>>) {
        for p in held {
            let Ok((head, payload)) = H6::parse(&p) else { continue };
            let mtu = self.ifaces[i].v6.mtu;
            let mtu = self.pmtu.get(&IpAddr::V6(head.dst)).map_or(mtu, |m| (m.0 as usize).min(mtu));
            self.emit6(drv, i, mac, head, &|off, buf| copy_parts(&[payload], off, buf), mtu, true);
        }
    }

    fn ra_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, m: &Icmp6) {
        let (Some(ra), Some(opts)) = (ip6::RouterAdvert::parse(m), m.data.get(8..).and_then(ip6::nd_options)) else { return self.dropped(Drop::NdInvalid) };
        if !h.src.is_link_local() {
            return self.dropped(Drop::NdInvalid);
        }
        self.stats.router_adverts_in += 1;
        let index = self.ifaces[i].index;
        let router = h.src;
        // The link's parameters.
        if ra.hop_limit != 0 {
            self.ifaces[i].v6.hop_limit = ra.hop_limit;
        }
        if ra.reachable != 0 {
            let base = u64::from(ra.reachable.min(MAX_REACHABLE_MS)) * 1000;
            if base != self.ifaces[i].v6.base_reachable_us {
                self.ifaces[i].v6.base_reachable_us = base;
                self.ifaces[i].v6.reachable_us = base / 2 + self.rng.below(base.max(1));
            }
        }
        if ra.retrans != 0 {
            self.ifaces[i].v6.retrans_us = u64::from(ra.retrans.min(MAX_REACHABLE_MS)) * 1000;
        }
        if let Some(mtu) = opts.mtu {
            let mtu = mtu as usize;
            if (ip6::MIN_MTU..=self.ifaces[i].v6.device_mtu).contains(&mtu) {
                self.ifaces[i].v6.mtu = mtu;
            }
        }
        // The router's link-layer address, and its being a router.
        if let Some(mac) = opts.source_ll {
            let held = self.ifaces[i].v6.nd.learn(now, router, mac, Some(true));
            self.flush_held6(drv, i, mac, held);
        } else if let Some(e) = self.ifaces[i].v6.nd.get(router) {
            let mac = e.mac;
            if !matches!(e.state, nd::State::Incomplete { .. }) {
                self.ifaces[i].v6.nd.learn(now, router, mac, Some(true));
            }
        }
        // The default router list.
        let v6 = &mut self.ifaces[i].v6;
        if ra.lifetime == 0 {
            v6.routers.retain(|r| r.addr != router);
            v6.redirects.retain(|_, hop| *hop != router);
        } else {
            let u = until(now, u32::from(ra.lifetime));
            if let Some(r) = v6.routers.iter_mut().find(|r| r.addr == router) {
                r.until = u;
                r.unreachable = false;
            } else if v6.routers.len() < MAX_ROUTERS {
                v6.routers.push(Router6 { addr: router, until: u, unreachable: false });
            }
        }
        v6.rs_left = 0;
        // Prefixes: on-link, and addresses (RFC 4862 5.5.3).
        for p in &opts.prefixes {
            if p.prefix.is_link_local() || p.prefix.is_multicast() {
                continue;
            }
            let net = p.prefix.network(p.len);
            if p.on_link {
                // (A prefix an address set by hand holds, for ever, stays.)
                let v6 = &mut self.ifaces[i].v6;
                if p.valid == 0 {
                    v6.prefixes.retain(|x| !(x.prefix == net && x.len == p.len && x.until != u64::MAX));
                } else {
                    let u = until(now, p.valid);
                    if let Some(x) = v6.prefixes.iter_mut().find(|x| x.prefix == net && x.len == p.len) {
                        if x.until != u64::MAX {
                            x.until = u;
                        }
                    } else if v6.prefixes.len() < MAX_PREFIXES {
                        v6.prefixes.push(Prefix6 { prefix: net, len: p.len, until: u });
                    }
                }
            }
            // A preferred lifetime above the valid one voids the address
            // part only (RFC 4862 5.5.3 c).
            if p.autonomous && p.len == 64 && p.preferred <= p.valid {
                let existing = self.ifaces[i].v6.addrs.iter().position(|a| a.origin == Origin6::Slaac && a.ip.network(64) == net);
                match existing {
                    None if p.valid > 0 => {
                        let ip = self.iid(i, net, 0);
                        self.add_addr6(now, i, ip, 64, Origin6::Slaac, until(now, p.valid), until(now, p.preferred), 0);
                    }
                    None => {}
                    Some(k) => {
                        let a = &mut self.ifaces[i].v6.addrs[k];
                        a.preferred_until = until(now, p.preferred);
                        // The two-hour rule, against a forged short
                        // lifetime.
                        const TWO_HOURS: u64 = 7_200_000_000;
                        let remaining = a.valid_until.saturating_sub(now);
                        let advertised = until(now, p.valid).saturating_sub(now);
                        if advertised > TWO_HOURS || advertised > remaining {
                            a.valid_until = until(now, p.valid);
                        } else if remaining > TWO_HOURS {
                            a.valid_until = now + TWO_HOURS;
                        }
                    }
                }
            }
        }
        // DNS servers (RFC 8106).
        if !opts.rdnss.is_empty() {
            let v6 = &mut self.ifaces[i].v6;
            let before = v6.dns_servers();
            for &(addr, life) in &opts.rdnss {
                if !addr.is_unicast() {
                    continue;
                }
                if life == 0 {
                    v6.rdnss.retain(|r| r.0 != addr);
                } else if let Some(r) = v6.rdnss.iter_mut().find(|r| r.0 == addr) {
                    r.1 = until(now, life);
                } else if v6.rdnss.len() < ip6::MAX_RDNSS {
                    v6.rdnss.push((addr, until(now, life)));
                } else if let Some(r) = v6.rdnss.iter_mut().min_by_key(|r| r.1).filter(|r| r.1 < until(now, life)) {
                    // Full: the new one takes the place of the one that
                    // would expire first (RFC 8106 5.3.1).
                    *r = (addr, until(now, life));
                }
            }
            let after = v6.dns_servers();
            if after != before {
                self.event(Event::Dns6 { iface: index, servers: after });
            }
        }
        self.arm_addr6(i);
    }

    fn ns_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, m: &Icmp6, src_mac: Mac) {
        let Some(target) = m.data.get(..16).map(|t| Ipv6(t.try_into().unwrap_or([0; 16]))) else { return self.dropped(Drop::NdInvalid) };
        let Some(opts) = ip6::nd_options(&m.data[16..]) else { return self.dropped(Drop::NdInvalid) };
        let dad = h.src.is_unspecified();
        if target.is_multicast() || (dad && (h.dst != target.solicited_node() || opts.source_ll.is_some())) {
            return self.dropped(Drop::NdInvalid);
        }
        let Some(state) = self.ifaces[i].v6.addrs.iter().find(|a| a.ip == target).map(|a| a.state) else { return };
        match state {
            AddrState::Tentative { .. } => {
                // Someone else is trying for it too (RFC 4862 5.4.3).
                if dad {
                    self.dad_failed(now, drv, i, target);
                }
            }
            AddrState::Duplicate => {}
            AddrState::Preferred => {
                if dad {
                    // Defend it: to all nodes, not solicited.
                    self.send_na(drv, i, target, Ipv6::ALL_NODES, Ipv6::ALL_NODES.multicast_mac(), false);
                    return;
                }
                if let Some(mac) = opts.source_ll {
                    let held = self.ifaces[i].v6.nd.learn(now, h.src, mac, None);
                    self.flush_held6(drv, i, mac, held);
                    self.arm_nd(i);
                }
                let mac = opts.source_ll.unwrap_or(src_mac);
                self.send_na(drv, i, target, h.src, mac, true);
            }
        }
    }

    fn na_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, m: &Icmp6) {
        let Some(target) = m.data.get(..16).map(|t| Ipv6(t.try_into().unwrap_or([0; 16]))) else { return self.dropped(Drop::NdInvalid) };
        let Some(opts) = ip6::nd_options(&m.data[16..]) else { return self.dropped(Drop::NdInvalid) };
        let flags = m.rest[0];
        let solicited = flags & ip6::NA_SOLICITED != 0;
        if target.is_multicast() || (h.dst.is_multicast() && solicited) {
            return self.dropped(Drop::NdInvalid);
        }
        let index = self.ifaces[i].index;
        if let Some(a) = self.ifaces[i].v6.addrs.iter().find(|a| a.ip == target).copied() {
            match a.state {
                AddrState::Tentative { .. } => self.dad_failed(now, drv, i, target),
                AddrState::Preferred => self.event(Event::Duplicate6 { iface: index, addr: target, in_use: true }),
                AddrState::Duplicate => {}
            }
            return;
        }
        let reach = self.ifaces[i].v6.reachable_us;
        let adv = self.ifaces[i].v6.nd.advert(now, target, opts.target_ll, flags & ip6::NA_ROUTER != 0, solicited, flags & ip6::NA_OVERRIDE != 0, reach);
        if adv.no_longer_router {
            self.ifaces[i].v6.routers.retain(|r| r.addr != target);
        }
        if !adv.held.is_empty() {
            if let Some(mac) = self.ifaces[i].v6.nd.get(target).map(|e| e.mac) {
                self.flush_held6(drv, i, mac, adv.held);
            }
        }
        self.arm_nd(i);
    }

    fn redirect_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &H6, m: &Icmp6) {
        let (Some(target), Some(dest)) = (m.data.get(..16), m.data.get(16..32)) else { return self.dropped(Drop::NdInvalid) };
        let (target, dest) = (Ipv6(target.try_into().unwrap_or([0; 16])), Ipv6(dest.try_into().unwrap_or([0; 16])));
        let Some(opts) = ip6::nd_options(&m.data[32..]) else { return self.dropped(Drop::NdInvalid) };
        if !h.src.is_link_local() || dest.is_multicast() || !(target.is_link_local() || target == dest) {
            return self.dropped(Drop::NdInvalid);
        }
        // Only from the router we would send `dest`'s packets to (RFC 4861
        // 8.1).
        let index = self.ifaces[i].index;
        match self.route6(dest, None) {
            Ok((k, hop, _)) if k == i && hop == h.src => {}
            _ => return self.dropped(Drop::NdRedirectRefused),
        }
        self.stats.redirects_in += 1;
        let v6 = &mut self.ifaces[i].v6;
        if v6.redirects.len() >= MAX_REDIRECTS && !v6.redirects.contains_key(&dest) {
            if let Some(&k) = v6.redirects.keys().next() {
                v6.redirects.remove(&k);
            }
        }
        v6.redirects.insert(dest, target);
        if let Some(mac) = opts.target_ll {
            let router = (target != dest).then_some(true);
            let held = self.ifaces[i].v6.nd.learn(now, target, mac, router);
            self.flush_held6(drv, i, mac, held);
            self.arm_nd(i);
        }
        let _ = index;
    }

    fn mld_query_input(&mut self, now: u64, i: usize, h: &H6, m: &Icmp6, router_alert: bool) {
        // RFC 3810 5.1.14: from a link-local address, hop limit 1, with a
        // Router Alert.
        if !h.src.is_link_local() || h.hop_limit != 1 || !router_alert {
            return self.dropped(Drop::NdInvalid);
        }
        let Some((group, max_ms)) = ip6::mld_query(m) else { return self.dropped(Drop::NdInvalid) };
        let delay = self.rng.below((max_ms * 1000).max(1));
        let v6 = &mut self.ifaces[i].v6;
        if group.is_unspecified() {
            let at = now + delay;
            v6.general_report = Some(v6.general_report.map_or(at, |g| g.min(at)));
        } else if let Some(g) = v6.groups.iter_mut().find(|g| g.addr == group) {
            // The current state, after a random delay (RFC 3810 6.2).
            let at = now + delay;
            g.query_report = Some(g.query_report.map_or(at, |q| q.min(at)));
        }
        self.arm_addr6(i);
    }

    /// An ICMPv6 error that quotes one of our packets: passed to the
    /// socket that sent it (RFC 4443 2.4 (b)); packet too big also teaches
    /// the path MTU (RFC 8201, never below the minimum).
    #[allow(clippy::too_many_arguments)]
    fn icmp6_error_input(&mut self, now: u64, drv: &mut dyn Driver, from: Ipv6, kind: u8, code: u8, rest: [u8; 4], quote: &[u8]) -> bool {
        let Ok((qh, _)) = H6::parse(quote).or_else(|_| {
            // The quote is cut short: its header still names the packet.
            if quote.len() >= ip6::HEADER && quote[0] >> 4 == 6 {
                let mut hh = H6::new(Ipv6(quote[8..24].try_into().unwrap_or([0; 16])), Ipv6(quote[24..40].try_into().unwrap_or([0; 16])), quote[6], quote[7], 0);
                hh.payload_len = usize::from(u16::from_be_bytes([quote[4], quote[5]]));
                Ok((hh, &quote[ip6::HEADER..]))
            } else {
                Err(())
            }
        }) else {
            return false;
        };
        if !(qh.src.is_loopback() || self.ifaces.iter().any(|f| f.v6.is_local(qh.src))) {
            return false;
        }
        let body = &quote[ip6::HEADER..];
        let Ok(chain) = ip6::walk(qh.next, body, false) else { return false };
        if chain.frag.is_some_and(|f| f.offset != 0) {
            return false;
        }
        let Some(t) = body.get(chain.offset..chain.offset + 8) else { return false };
        let mtu = u32::from_be_bytes(rest);
        let fromip = IpAddr::V6(from);
        let too_big = kind == ip6::TOO_BIG;
        let min = self.timing.pmtu6_min;
        let learn = |s: &mut Stack| {
            let cur = s.pmtu.get(&IpAddr::V6(qh.dst)).map_or(s.ifaces.iter().map(|f| f.v6.mtu as u32).max().unwrap_or(1500), |m| m.0);
            if mtu >= min && mtu < cur {
                s.learn_pmtu(now, IpAddr::V6(qh.dst), mtu);
                s.stats.tcp.pmtu_updates += 1;
            }
        };
        match chain.proto {
            ip6::NH_UDP => {
                let (sport, dport) = (u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]));
                if too_big {
                    // Only about a datagram a socket of ours could have
                    // sent (RFC 8201 5.2's caution).
                    if !self.udp_sender(IpAddr::V6(qh.src), sport, IpAddr::V6(qh.dst), dport) {
                        return false;
                    }
                    learn(self);
                    return true;
                }
                let err = if kind == ip6::UNREACHABLE && code == ip6::UNREACH_PORT { Error::ConnectionReset { from: fromip } } else { Error::Unreachable { from: fromip, kind, code } };
                self.udp_error(IpAddr::V6(qh.src), sport, IpAddr::V6(qh.dst), dport, err)
            }
            ip6::NH_TCP => {
                let (sport, dport) = (u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]));
                let seq = u32::from_be_bytes([t[4], t[5], t[6], t[7]]);
                let key = (SockAddr::v6(qh.src, sport), SockAddr::v6(qh.dst, dport));
                let Some(&slot) = self.tcp_conns.get(&key) else { return false };
                if too_big {
                    return self.pmtu_input(now, drv, slot as usize, IpAddr::V6(qh.dst), seq, mtu, ip6::HEADER + qh.payload_len, true);
                }
                // RFC 5461: administratively prohibited and port
                // unreachable end a connection being opened.
                let hard = kind == ip6::UNREACHABLE && (code == ip6::UNREACH_ADMIN || code == ip6::UNREACH_PORT);
                let err = Error::Unreachable { from: fromip, kind, code };
                self.with_conn(now, drv, slot as usize, |c, _| c.icmp_error(seq, err, hard)).unwrap_or(false)
            }
            ip6::NH_ICMP6 if t[0] == ip6::ECHO_REQUEST => {
                let (ident, seq) = (u16::from_be_bytes([t[4], t[5]]), u16::from_be_bytes([t[6], t[7]]));
                if too_big && self.echo_socket(ident) {
                    learn(self);
                }
                self.echo_event(ident, EchoEvent::Error { from: fromip, kind, code, seq })
            }
            _ => false,
        }
    }

    // --------------------------------------------------------- output ----

    fn hop_limit6(&self, i: usize) -> u8 {
        self.ifaces[i].v6.hop_limit
    }

    fn arm_nd(&mut self, i: usize) {
        if let Some(t) = self.ifaces[i].v6.nd.next_deadline() {
            self.timers.arm(Kind::Nd(self.ifaces[i].index), t);
        }
    }

    /// Sends an ICMPv6 error about `offending` (a packet as it came), with
    /// RFC 4443 2.4's restraints and the rate limit. `link_multicast`: it
    /// came in a link-layer multicast or broadcast frame; `multicast_ok`:
    /// the error may answer a multicast packet (packet too big, or an
    /// unknown option whose high bits are 10).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn icmp6_error(&mut self, now: u64, drv: &mut dyn Driver, i: usize, kind: u8, code: u8, rest: [u8; 4], offending: &[u8], link_multicast: bool, multicast_ok: bool) {
        if offending.len() < ip6::HEADER {
            return;
        }
        let src = Ipv6(offending[8..24].try_into().unwrap_or([0; 16]));
        let dst = Ipv6(offending[24..40].try_into().unwrap_or([0; 16]));
        if (dst.is_multicast() || link_multicast) && !multicast_ok {
            return;
        }
        if src.is_unspecified() || src.is_multicast() {
            return;
        }
        // Never about an error (or a redirect).
        if let Some((ip6::NH_ICMP6, at)) = ip6::upper(offending[6], &offending[ip6::HEADER..]) {
            match offending.get(ip6::HEADER + at) {
                Some(&t) if !Icmp6::is_error(t) && t != ip6::REDIRECT => {}
                // An error, a redirect, or a message cut before its type.
                _ => return,
            }
        }
        let (burst, every) = (self.timing.icmp_burst, self.timing.icmp_interval_us.max(1));
        let b = &mut self.ifaces[i].bucket;
        let refill = now.saturating_sub(b.at) / every;
        if refill > 0 {
            b.tokens = (u64::from(b.tokens) + refill).min(u64::from(burst)) as u32;
            b.at += refill * every;
        }
        if b.tokens == 0 {
            return self.dropped(Drop::IcmpRateLimited);
        }
        b.tokens -= 1;
        let quote = &offending[..offending.len().min(crate::frag6::QUOTE)];
        let from = (!dst.is_multicast() && self.ifaces.iter().any(|f| f.v6.is_local(dst))).then_some(dst);
        let Ok((k, hop, s)) = self.route6(src, from) else { return };
        let msg = ip6::icmp6(s, src, kind, code, rest, quote);
        self.stats.icmp6_errors_out += 1;
        self.stats.icmp6_out += 1;
        let head = H6::new(s, src, ip6::NH_ICMP6, self.hop_limit6(k), msg.len());
        let _ = self.send6_on(now, drv, k, hop, head, &|off, buf| copy_parts(&[&msg], off, buf), true);
    }

    /// The path MTU toward `dst` out of interface `i`.
    fn path_mtu6(&mut self, now: u64, i: usize, dst: Ipv6) -> usize {
        let link = self.ifaces[i].v6.mtu;
        self.path_mtu_for(now, IpAddr::V6(dst)).map_or(link, |m| (m as usize).min(link))
    }

    /// Sends a packet out of interface `i` toward `hop` (resolving it),
    /// in fragments if it is longer than the path MTU and `frag_ok`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send6_on(&mut self, now: u64, drv: &mut dyn Driver, i: usize, hop: Ipv6, head: H6, fill: Fill, frag_ok: bool) -> Result<(), Error> {
        if head.payload_len > 65_535 {
            return Err(Error::MessageSize);
        }
        self.stats.ip6_out += 1;
        if self.ifaces[i].kind == IfKind::Loopback {
            let total = ip6::HEADER + head.payload_len;
            if self.loopback.len() >= LOOPBACK_QUEUE || self.loopback_bytes + total > LOOPBACK_BYTES {
                self.dropped(Drop::LoopbackFull);
                return Ok(());
            }
            let mut p = alloc::vec![0u8; total];
            head.write(&mut p);
            fill(0, &mut p[ip6::HEADER..]);
            self.loopback_bytes += p.len();
            self.loopback.push_back(p);
            return Ok(());
        }
        let mtu = self.path_mtu6(now, i, head.dst);
        if ip6::HEADER + head.payload_len > mtu && !frag_ok {
            self.dropped(Drop::TooBigDf);
            return Err(Error::MessageSize);
        }
        if hop.is_multicast() {
            self.emit6(drv, i, hop.multicast_mac(), head, fill, mtu, frag_ok);
            return Ok(());
        }
        let retry = now + self.ifaces[i].v6.retrans_us;
        match self.ifaces[i].v6.nd.resolve(now, hop, retry) {
            nd::Resolve::Known(mac) => {
                self.emit6(drv, i, mac, head, fill, mtu, frag_ok);
                self.arm_nd(i);
            }
            r @ (nd::Resolve::Pending | nd::Resolve::Start) => {
                let mut p = alloc::vec![0u8; ip6::HEADER + head.payload_len];
                head.write(&mut p);
                fill(0, &mut p[ip6::HEADER..]);
                if self.ifaces[i].v6.nd.hold(hop, p).is_some() {
                    self.dropped(Drop::NdHoldFull);
                }
                if matches!(r, nd::Resolve::Start) {
                    self.send_ns(drv, i, hop, None, false);
                }
                self.arm_nd(i);
            }
        }
        Ok(())
    }

    /// Puts a packet on the wire to `mac`, in fragments (RFC 8200 4.5,
    /// a random identification: RFC 7739) if it does not fit `mtu`.
    #[allow(clippy::too_many_arguments)]
    fn emit6(&mut self, drv: &mut dyn Driver, i: usize, mac: Mac, head: H6, fill: Fill, mtu: usize, frag_ok: bool) {
        let f = &self.ifaces[i];
        let (index, src_mac) = (f.index, f.mac);
        let len = head.payload_len;
        if ip6::HEADER + len <= mtu {
            let ok = drv.transmit(index, ETHER_HEADER + ip6::HEADER + len, &mut |b| {
                wire::write_ether(b, mac, src_mac, ip6::ETHERTYPE_IPV6);
                head.write(&mut b[ETHER_HEADER..]);
                fill(0, &mut b[ETHER_HEADER + ip6::HEADER..]);
            });
            if ok {
                self.stats.frames_out += 1;
            } else {
                self.dropped(Drop::TxRefused);
            }
            return;
        }
        if !frag_ok {
            return self.dropped(Drop::TooBigDf);
        }
        let id = self.rng.next_u32();
        let chunk = (mtu - ip6::HEADER - 8) & !7;
        let mut off = 0;
        while off < len {
            let n = chunk.min(len - off);
            let more = off + n < len;
            let mut h = head;
            h.next = ip6::NH_FRAGMENT;
            h.payload_len = 8 + n;
            let w = ((off / 8) as u16) << 3 | u16::from(more);
            let ok = drv.transmit(index, ETHER_HEADER + ip6::HEADER + 8 + n, &mut |b| {
                wire::write_ether(b, mac, src_mac, ip6::ETHERTYPE_IPV6);
                h.write(&mut b[ETHER_HEADER..]);
                let fh = &mut b[ETHER_HEADER + ip6::HEADER..ETHER_HEADER + ip6::HEADER + 8];
                fh[0] = head.next;
                fh[1] = 0;
                fh[2..4].copy_from_slice(&w.to_be_bytes());
                fh[4..8].copy_from_slice(&id.to_be_bytes());
                fill(off, &mut b[ETHER_HEADER + ip6::HEADER + 8..]);
            });
            if !ok {
                return self.dropped(Drop::TxRefused);
            }
            self.stats.frames_out += 1;
            self.stats.fragments6_out += 1;
            off += n;
        }
    }

    /// A neighbour discovery or MLD message straight onto the link.
    #[allow(clippy::too_many_arguments)]
    fn send_link6(&mut self, drv: &mut dyn Driver, i: usize, mac: Mac, src: Ipv6, dst: Ipv6, hop_limit: u8, hbh: bool, msg: &[u8]) {
        let f = &self.ifaces[i];
        let (index, src_mac) = (f.index, f.mac);
        let extra = if hbh { 8 } else { 0 };
        let head = H6::new(src, dst, if hbh { ip6::NH_HOP } else { ip6::NH_ICMP6 }, hop_limit, extra + msg.len());
        self.stats.ip6_out += 1;
        self.stats.icmp6_out += 1;
        let ok = drv.transmit(index, ETHER_HEADER + ip6::HEADER + extra + msg.len(), &mut |b| {
            wire::write_ether(b, mac, src_mac, ip6::ETHERTYPE_IPV6);
            head.write(&mut b[ETHER_HEADER..]);
            let at = ETHER_HEADER + ip6::HEADER;
            if hbh {
                b[at..at + 8].copy_from_slice(&ip6::router_alert_header(ip6::NH_ICMP6));
            }
            b[at + extra..at + extra + msg.len()].copy_from_slice(msg);
        });
        if ok {
            self.stats.frames_out += 1;
        } else {
            self.dropped(Drop::TxRefused);
        }
    }

    /// A neighbour solicitation for `target`: multicast to its
    /// solicited-node group, or unicast to `unicast` (a probe); from the
    /// unspecified address when `dad`.
    fn send_ns(&mut self, drv: &mut dyn Driver, i: usize, target: Ipv6, unicast: Option<Mac>, dad: bool) {
        let mac = self.ifaces[i].mac;
        let src = if dad {
            Ipv6::UNSPECIFIED
        } else {
            let v6 = &self.ifaces[i].v6;
            let same = v6.addrs.iter().filter(|a| a.usable()).find(|a| a.ip.same_prefix(target, a.prefix.min(64))).map(|a| a.ip);
            match same.or_else(|| v6.link_local()).or_else(|| v6.addrs.iter().find(|a| a.usable()).map(|a| a.ip)) {
                Some(s) => s,
                None => return,
            }
        };
        let dst = if unicast.is_some() { target } else { target.solicited_node() };
        let mut data = target.0.to_vec();
        if !dad {
            data.extend_from_slice(&ip6::ll_option(ip6::OPT_SOURCE_LL, mac));
        }
        let msg = ip6::icmp6(src, dst, ip6::NEIGHBOR_SOLICIT, 0, [0; 4], &data);
        self.stats.solicits_out += 1;
        self.send_link6(drv, i, unicast.unwrap_or(dst.multicast_mac()), src, dst, 255, false, &msg);
    }

    fn send_na(&mut self, drv: &mut dyn Driver, i: usize, target: Ipv6, dst: Ipv6, dst_mac: Mac, solicited: bool) {
        let mac = self.ifaces[i].mac;
        let flags = ip6::NA_OVERRIDE | if solicited { ip6::NA_SOLICITED } else { 0 };
        let mut data = target.0.to_vec();
        data.extend_from_slice(&ip6::ll_option(ip6::OPT_TARGET_LL, mac));
        let msg = ip6::icmp6(target, dst, ip6::NEIGHBOR_ADVERT, 0, [flags, 0, 0, 0], &data);
        self.stats.adverts_out += 1;
        self.send_link6(drv, i, dst_mac, target, dst, 255, false, &msg);
    }

    fn send_rs(&mut self, drv: &mut dyn Driver, i: usize) {
        let Some(src) = self.ifaces[i].v6.link_local() else { return };
        let mac = self.ifaces[i].mac;
        let msg = ip6::icmp6(src, Ipv6::ALL_ROUTERS, ip6::ROUTER_SOLICIT, 0, [0; 4], &ip6::ll_option(ip6::OPT_SOURCE_LL, mac));
        self.stats.router_solicits_out += 1;
        self.send_link6(drv, i, Ipv6::ALL_ROUTERS.multicast_mac(), src, Ipv6::ALL_ROUTERS, 255, false, &msg);
    }

    /// An MLDv2 report (RFC 3810 5.2): from the link-local address, or the
    /// unspecified address while there is none yet (RFC 3590).
    fn send_mld(&mut self, drv: &mut dyn Driver, i: usize, records: &[(u8, Ipv6)]) {
        let src = self.ifaces[i].v6.link_local().unwrap_or(Ipv6::UNSPECIFIED);
        let dst = Ipv6::MLDV2_ROUTERS;
        let mut msg = ip6::mld2_report(records);
        ip6::set_checksum(src, dst, &mut msg);
        self.stats.mld_reports_out += 1;
        self.send_link6(drv, i, dst.multicast_mac(), src, dst, 1, true, &msg);
    }

    // ------------------------------------------------------- sockets ----

    /// A UDP datagram to an IPv6 destination (see [`Stack::udp_send_to`]).
    pub(super) fn udp6_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: Ipv6, port: u16, data: &[u8]) -> Result<usize, Error> {
        if data.len() > 65_535 - wire::UDP_HEADER {
            return Err(Error::MessageSize);
        }
        if dst.is_unspecified() {
            return Err(Error::Invalid);
        }
        if dst.is_multicast() && !self.udp(id)?.broadcast {
            // Multicast for programs is not built yet.
            return Err(Error::Access);
        }
        if self.udp(id)?.local.is_none() {
            self.udp_bind(id, SockAddr { addr: IpAddr::UNSPECIFIED_V6, port: 0 })?;
        }
        let Some(l) = self.udp(id)?.local else { return Err(Error::Invalid) };
        let from = l.addr.v6().filter(|a| !a.is_unspecified());
        let (i, hop, src) = match self.route6(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        let len = wire::UDP_HEADER + data.len();
        let mut hdr = [0u8; wire::UDP_HEADER];
        hdr[0..2].copy_from_slice(&l.port.to_be_bytes());
        hdr[2..4].copy_from_slice(&port.to_be_bytes());
        hdr[4..6].copy_from_slice(&(len as u16).to_be_bytes());
        let mut c = wire::finish(wire::sum(data, wire::sum(&hdr, ip6::pseudo_sum(src, dst, ip6::NH_UDP, len))));
        if c == 0 {
            c = 0xFFFF;
        }
        hdr[6..8].copy_from_slice(&c.to_be_bytes());
        let parts: [&[u8]; 2] = [&hdr, data];
        let head = H6::new(src, dst, ip6::NH_UDP, self.hop_limit6(i), len);
        self.stats.udp_out += 1;
        self.send6_on(now, drv, i, hop, head, &|off, buf| copy_parts(&parts, off, buf), true)?;
        Ok(data.len())
    }

    /// An ICMPv6 echo request (see [`Stack::echo_send`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn echo6_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: Ipv6, seq: u16, data: &[u8], o: super::EchoOptions) -> Result<(), Error> {
        if data.len() > 65_535 - 8 {
            return Err(Error::MessageSize);
        }
        let from = match o.src {
            None => None,
            Some(IpAddr::V6(a)) => Some(a),
            Some(IpAddr::V4(_)) => return Err(Error::Invalid),
        };
        let ident = match self.slot(id)? {
            Sock::Echo(e) => e.ident,
            _ => return Err(Error::BadSocket),
        };
        let (i, hop, src) = match self.route6(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        let mut rest = [0u8; 4];
        rest[..2].copy_from_slice(&ident.to_be_bytes());
        rest[2..].copy_from_slice(&seq.to_be_bytes());
        let msg = ip6::icmp6(src, dst, ip6::ECHO_REQUEST, 0, rest, data);
        self.stats.icmp6_out += 1;
        let head = H6::new(src, dst, ip6::NH_ICMP6, o.ttl.unwrap_or_else(|| self.hop_limit6(i)), msg.len());
        self.send6_on(now, drv, i, hop, head, &|off, buf| copy_parts(&[&msg], off, buf), true)
    }

    /// A TCP segment over IPv6 (its checksum computed here; segments are
    /// never fragmented: TCP's MSS follows the path MTU).
    pub(super) fn tcp6_send(&mut self, now: u64, drv: &mut dyn Driver, src: Ipv6, dst: Ipv6, s: &tcp::Seg) {
        let Ok((i, hop, _)) = self.route6(dst, Some(src)) else { return self.dropped(Drop::NoRoute) };
        let hl = s.head.len();
        let mut hdr = [0u8; tseg::MAX_HEADER];
        s.head.write_with(&mut hdr[..hl], s.src.addr, s.dst.addr, &s.data, true);
        let parts: [&[u8]; 2] = [&hdr[..hl], &s.data];
        let head = H6::new(src, dst, ip6::NH_TCP, self.hop_limit6(i), hl + s.data.len());
        let _ = self.send6_on(now, drv, i, hop, head, &|off, buf| copy_parts(&parts, off, buf), false);
    }
}
