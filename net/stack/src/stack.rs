//! The stack: interfaces and their addresses, the routing table, ARP,
//! IPv4 in and out (fragmentation and reassembly), ICMP, UDP sockets, the
//! DHCP client's glue and the loopback interface.
//!
//! Everything comes in through calls that carry the time (µs on the
//! caller's monotonic clock) and a [`Driver`] for frames out; nothing
//! blocks, nothing reads a clock. After each call the caller asks for
//! [`Stack::next_deadline`] and calls [`Stack::poll`] then.

use crate::addr::{BROADCAST_MAC, Ipv4, Mac};
use crate::arp::{Cache, Resolve, Work};
use crate::dhcp::{self, Action, Client};
use crate::frag::{self, Outcome, Reassembly};
use crate::timer::{Kind, Timers};
use crate::wire::{self, Arp, ArpError, ETHER_HEADER, Ether, IP_HEADER, Icmp, IcmpError, IpError, IpHeader, Udp, UdpError};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use opos_crypto::rng::Generator;

/// Where frames go out.
pub trait Driver {
    /// Sends a frame of `len` bytes (14 to 1514) on the Ethernet interface
    /// with index `iface`; `fill` writes it. False if it was not sent (the
    /// ring is full, the link is down).
    fn transmit(&mut self, iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool;
}

/// The loopback interface's index, as on Windows.
pub const LOOPBACK: u32 = 1;
/// The loopback interface carries whole datagrams.
pub const LOOPBACK_MTU: usize = wire::MAX_DATAGRAM;
pub const ETHERNET_MTU: usize = 1500;
/// Addresses one interface may have.
pub const MAX_ADDRESSES: usize = 16;
/// Routes in the table.
pub const MAX_ROUTES: usize = 256;
/// Datagrams waiting on the loopback interface, and their bytes.
pub const LOOPBACK_QUEUE: usize = 1024;
pub const LOOPBACK_BYTES: usize = 8 << 20;
/// Events kept for the caller.
pub const MAX_EVENTS: usize = 256;
/// Ephemeral ports, as Windows's dynamic range.
pub const EPHEMERAL: core::ops::RangeInclusive<u16> = 49152..=65535;

/// Timing and limits; the defaults are Windows's values where it has one
/// (`netsh interface ipv4 show interface`: retransmission 1000 ms, base
/// reachable time 30000 ms, DAD transmits 3; `show global`: hop limit 128).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub ttl: u8,
    /// ARP requests for an address before giving up, and their interval.
    pub arp_tries: u8,
    pub arp_retry_us: u64,
    /// An answered entry stays reachable for a random time between half
    /// and one and a half times this.
    pub reachable_us: u64,
    /// Address conflict probes (RFC 5227) before an address is used, and
    /// their interval (the address is used one interval after the last).
    pub probes: u8,
    pub probe_interval_us: u64,
    /// Announcements once an address is used, and their interval.
    pub announcements: u8,
    pub announce_interval_us: u64,
    /// An address in use is defended at most once in this time.
    pub defend_interval_us: u64,
    /// ICMP errors: a bucket of this many, refilled one per interval.
    pub icmp_burst: u32,
    pub icmp_interval_us: u64,
    /// Bytes a UDP socket queues before it drops datagrams.
    pub udp_rcvbuf: usize,
    /// Sockets of all kinds.
    pub max_sockets: usize,
    /// Loopback datagrams handled per poll.
    pub loopback_budget: usize,
    pub dhcp: dhcp::Timing,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            ttl: 128,
            arp_tries: 3,
            arp_retry_us: 1_000_000,
            reachable_us: 30_000_000,
            probes: 3,
            probe_interval_us: 1_000_000,
            announcements: 2,
            announce_interval_us: 2_000_000,
            defend_interval_us: 10_000_000,
            icmp_burst: 10,
            icmp_interval_us: 100_000,
            udp_rcvbuf: 65_536,
            max_sockets: 1024,
            loopback_budget: 64,
            dhcp: dhcp::Timing::default(),
        }
    }
}

/// Why a packet was dropped (each is counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Drop {
    /// Shorter than an Ethernet header.
    EtherShort,
    /// For another MAC, or a multicast group not joined.
    EtherNotForUs,
    EtherUnknownType,
    /// Sent with our own MAC as its source (a reflection).
    EtherOwnSource,
    ArpShort,
    ArpUnsupported,
    /// A sender address that no host may have.
    ArpBadSender,
    IpShort,
    IpVersion,
    IpHeaderLength,
    IpTotalLength,
    IpChecksum,
    IpReservedFlag,
    IpFragmentTooLong,
    IpBadOption,
    IpSourceRoute,
    /// A source address no host may have (or loopback on a wire).
    IpMartianSource,
    /// For an address that is not this interface's.
    IpNotForUs,
    IpUnknownProtocol,
    ReassemblyOverlap,
    ReassemblyTooBig,
    ReassemblyDead,
    ReassemblyBadLength,
    ReassemblyTimeout,
    IcmpShort,
    IcmpChecksum,
    /// An error that quotes nothing of ours.
    IcmpUnmatched,
    /// A broadcast echo request (Windows answers none).
    IcmpBroadcastEcho,
    UdpShort,
    UdpLength,
    UdpChecksum,
    UdpNoPort,
    UdpBufferFull,
    /// A DHCP message the client did not take.
    DhcpIgnored,
    /// Held for an ARP answer that never came, or pushed out of the hold.
    ArpUnresolved,
    ArpHoldFull,
    NoRoute,
    /// The driver refused the frame.
    TxRefused,
    /// The datagram does not fit the MTU and may not be fragmented.
    TooBigDf,
    IcmpRateLimited,
    LoopbackFull,
    /// Dropped because its interface went down.
    LinkDown,
}

pub const DROP_KINDS: usize = Drop::LinkDown as usize + 1;

/// Counters of the whole stack.
#[derive(Clone, Debug)]
pub struct Stats {
    pub drops: [u64; DROP_KINDS],
    pub frames_in: u64,
    pub frames_out: u64,
    pub ip_in: u64,
    pub ip_delivered: u64,
    pub ip_out: u64,
    pub fragments_in: u64,
    pub reassembled: u64,
    pub fragments_out: u64,
    pub arp_in: u64,
    pub arp_requests_out: u64,
    pub arp_replies_out: u64,
    pub arp_probes_out: u64,
    pub arp_announcements_out: u64,
    pub icmp_in: u64,
    pub icmp_out: u64,
    pub icmp_errors_out: u64,
    pub echo_replies_out: u64,
    pub udp_in: u64,
    pub udp_out: u64,
    pub loopback_packets: u64,
    pub conflicts: u64,
}

impl Default for Stats {
    fn default() -> Stats {
        Stats {
            drops: [0; DROP_KINDS],
            frames_in: 0,
            frames_out: 0,
            ip_in: 0,
            ip_delivered: 0,
            ip_out: 0,
            fragments_in: 0,
            reassembled: 0,
            fragments_out: 0,
            arp_in: 0,
            arp_requests_out: 0,
            arp_replies_out: 0,
            arp_probes_out: 0,
            arp_announcements_out: 0,
            icmp_in: 0,
            icmp_out: 0,
            icmp_errors_out: 0,
            echo_replies_out: 0,
            udp_in: 0,
            udp_out: 0,
            loopback_packets: 0,
            conflicts: 0,
        }
    }
}

impl Stats {
    pub fn dropped(&self, why: Drop) -> u64 {
        self.drops[why as usize]
    }

    pub fn total_drops(&self) -> u64 {
        self.drops.iter().sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IfKind {
    Loopback,
    Ethernet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Loopback,
    Manual,
    Dhcp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrState {
    /// Being probed: `sent` probes so far, the next step at `next`.
    Tentative { sent: u8, next: u64 },
    Preferred,
    /// Another host has it.
    Duplicate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub ip: Ipv4,
    pub prefix: u8,
    pub origin: Origin,
    pub state: AddrState,
    announce_left: u8,
    announce_next: u64,
    last_defended: Option<u64>,
}

impl Address {
    pub fn usable(&self) -> bool {
        self.state == AddrState::Preferred
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub dest: Ipv4,
    pub prefix: u8,
    pub gateway: Option<Ipv4>,
    pub iface: u32,
    pub metric: u32,
    pub origin: Origin,
    /// A connected route, there because an address is.
    pub connected: bool,
}

/// A datagram waiting for its next hop's MAC.
#[derive(Debug)]
pub struct Held {
    head: IpHeader,
    payload: Vec<u8>,
}

/// An ICMP error rate limiter.
struct Bucket {
    tokens: u32,
    at: u64,
}

pub struct Interface {
    pub index: u32,
    pub kind: IfKind,
    pub mac: Mac,
    pub mtu: usize,
    pub up: bool,
    pub addrs: Vec<Address>,
    /// A gateway given by hand (static configuration).
    pub gateway: Option<Ipv4>,
    pub arp: Cache<Held>,
    pub dhcp: Option<Client>,
    /// The DHCP client's lease, once bound.
    pub lease: Option<dhcp::Lease>,
    bucket: Bucket,
}

impl Interface {
    /// The interface's address to send from towards `dst`: one on the
    /// same subnet, else the first usable.
    pub fn source_for(&self, dst: Ipv4) -> Option<Ipv4> {
        let usable = || self.addrs.iter().filter(|a| a.usable());
        usable().find(|a| a.ip.same_prefix(dst, a.prefix)).or_else(|| usable().next()).map(|a| a.ip)
    }

    fn is_local(&self, ip: Ipv4) -> bool {
        self.addrs.iter().any(|a| a.usable() && a.ip == ip)
    }

    fn is_subnet_broadcast(&self, ip: Ipv4) -> bool {
        self.addrs.iter().any(|a| a.usable() && a.ip.subnet_broadcast(a.prefix) == Some(ip))
    }
}

/// Things the caller may want to know of (the kernel keeps leases in the
/// registry and wakes whoever waits).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A DHCP lease was obtained (or renewed).
    Leased { iface: u32, lease: dhcp::Lease, renewed: bool },
    /// An address was taken away (lease ended, NAK, link down).
    Unbound { iface: u32, addr: Ipv4 },
    /// Another host claims one of our addresses.
    Conflict { iface: u32, addr: Ipv4, mac: Mac, defended: bool },
    /// A DHCP address was in use: DECLINE sent.
    Declined { iface: u32, addr: Ipv4 },
    /// A static address passed its probes.
    AddressReady { iface: u32, addr: Ipv4 },
}

/// Errors of the socket calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing to receive.
    WouldBlock,
    /// No route to the destination.
    NoRoute,
    /// The address and port are taken.
    AddrInUse,
    /// Not one of this host's addresses.
    AddrNotAvailable,
    /// Bad arguments (an unbound socket, a port of 0 to send to, ...).
    Invalid,
    /// Too long for a datagram, or for the MTU when fragmenting is off.
    MessageSize,
    /// A broadcast from a socket without the broadcast option.
    Access,
    /// The socket does not exist (closed, or never was).
    BadSocket,
    /// Too many sockets.
    NoBuffers,
    /// An earlier datagram drew ICMP port unreachable from `from`
    /// (Windows's WSAECONNRESET on UDP).
    ConnectionReset { from: Ipv4 },
    /// Another ICMP error about an earlier datagram.
    Unreachable { from: Ipv4, kind: u8, code: u8 },
}

/// A socket's handle: a slot and its generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SocketId {
    slot: u32,
    generation: u32,
}

/// A received UDP datagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Datagram {
    pub from: Ipv4,
    pub port: u16,
    /// The address it was sent to (one of ours, or a broadcast).
    pub to: Ipv4,
    pub iface: u32,
    pub data: Vec<u8>,
}

/// What an echo socket hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoEvent {
    Reply { from: Ipv4, seq: u16, ttl: u8, data: Vec<u8> },
    /// An ICMP error about one of its requests (destination unreachable,
    /// time exceeded, parameter problem), or a request that could not be
    /// sent on (the next hop's address never resolved: host unreachable
    /// from this host).
    Error { from: Ipv4, kind: u8, code: u8, seq: u16 },
}

struct UdpSock {
    local: Option<(Ipv4, u16)>,
    remote: Option<(Ipv4, u16)>,
    broadcast: bool,
    queue: VecDeque<Datagram>,
    queued: usize,
    error: Option<Error>,
    dropped: u64,
}

struct EchoSock {
    ident: u16,
    events: VecDeque<EchoEvent>,
}

enum Sock {
    Udp(UdpSock),
    Echo(EchoSock),
}

struct Slot {
    generation: u32,
    sock: Option<Sock>,
}

/// A summary of one socket, for listings.
#[derive(Clone, Debug)]
pub struct SocketInfo {
    pub udp: bool,
    pub local: Option<(Ipv4, u16)>,
    pub remote: Option<(Ipv4, u16)>,
    pub queued: usize,
    pub dropped: u64,
}

/// Where a received datagram may go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// To one of the interface's addresses (or anything, on loopback).
    Local,
    /// A broadcast.
    Broadcast,
    /// To an address not ours yet, while DHCP is acquiring one: only DHCP
    /// may take it.
    DhcpOnly,
}

/// What a payload writer is: bytes `[offset, offset + buf.len())` of the
/// payload into `buf`.
type Fill<'a> = &'a dyn Fn(usize, &mut [u8]);

fn copy_parts(parts: &[&[u8]], mut off: usize, buf: &mut [u8]) {
    let mut done = 0;
    for p in parts {
        if done == buf.len() {
            return;
        }
        if off >= p.len() {
            off -= p.len();
            continue;
        }
        let n = (p.len() - off).min(buf.len() - done);
        buf[done..done + n].copy_from_slice(&p[off..off + n]);
        done += n;
        off = 0;
    }
}

fn materialize(len: usize, fill: Fill) -> Vec<u8> {
    let mut v = alloc::vec![0u8; len];
    fill(0, &mut v);
    v
}

pub struct Stack {
    pub timing: Timing,
    rng: Generator,
    ifaces: Vec<Interface>,
    routes: Vec<Route>,
    reasm: Reassembly,
    timers: Timers,
    loopback: VecDeque<Vec<u8>>,
    loopback_bytes: usize,
    sockets: Vec<Slot>,
    events: VecDeque<Event>,
    ip_id: u16,
    readable: bool,
    pub stats: Stats,
}

impl Stack {
    /// A stack with the loopback interface (127.0.0.1/8), its generator
    /// seeded with `seed` (the kernel's random numbers; a fixed seed on
    /// the host makes every run the same).
    pub fn new(seed: [u8; 32], timing: Timing) -> Stack {
        let mut rng = Generator::new(&seed);
        let ip_id = rng.next_u32() as u16;
        let mut s = Stack {
            timing,
            rng,
            ifaces: Vec::new(),
            routes: Vec::new(),
            reasm: Reassembly::default(),
            timers: Timers::default(),
            loopback: VecDeque::new(),
            loopback_bytes: 0,
            sockets: Vec::new(),
            events: VecDeque::new(),
            ip_id,
            readable: false,
            stats: Stats::default(),
        };
        let mut lo = s.new_iface(LOOPBACK, IfKind::Loopback, [0; 6], LOOPBACK_MTU, true);
        lo.addrs.push(Address { ip: Ipv4::LOCALHOST, prefix: 8, origin: Origin::Loopback, state: AddrState::Preferred, announce_left: 0, announce_next: 0, last_defended: None });
        s.ifaces.push(lo);
        s.routes.push(Route { dest: Ipv4::new(127, 0, 0, 0), prefix: 8, gateway: None, iface: LOOPBACK, metric: 75, origin: Origin::Loopback, connected: false });
        s
    }

    fn new_iface(&self, index: u32, kind: IfKind, mac: Mac, mtu: usize, up: bool) -> Interface {
        Interface { index, kind, mac, mtu, up, addrs: Vec::new(), gateway: None, arp: Cache::default(), dhcp: None, lease: None, bucket: Bucket { tokens: self.timing.icmp_burst, at: 0 } }
    }

    // ------------------------------------------------------ interfaces ----

    /// Adds an Ethernet interface (index from 2, as the kernel numbers them).
    pub fn add_ethernet(&mut self, index: u32, mac: Mac, up: bool) {
        if self.ifi(index).is_none() && index != LOOPBACK {
            let i = self.new_iface(index, IfKind::Ethernet, mac, ETHERNET_MTU, up);
            self.ifaces.push(i);
        }
    }

    fn ifi(&self, index: u32) -> Option<usize> {
        self.ifaces.iter().position(|i| i.index == index)
    }

    pub fn interface(&self, index: u32) -> Option<&Interface> {
        self.ifaces.iter().find(|i| i.index == index)
    }

    pub fn interfaces(&self) -> &[Interface] {
        &self.ifaces
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    pub fn reassembly(&self) -> &Reassembly {
        &self.reasm
    }

    /// Uses DHCP on the interface (starting it if the link is up), with the
    /// host name for option 12 and the address of the last lease (for
    /// INIT-REBOOT).
    pub fn enable_dhcp(&mut self, now: u64, drv: &mut dyn Driver, index: u32, hostname: &[u8], last: Option<Ipv4>) {
        let Some(i) = self.ifi(index) else { return };
        if self.ifaces[i].kind != IfKind::Ethernet {
            return;
        }
        let mut c = Client::new(self.ifaces[i].mac, hostname, self.timing.dhcp);
        c.last_addr = last.filter(|a| a.is_unicast());
        self.ifaces[i].dhcp = Some(c);
        if self.ifaces[i].up {
            self.restart_dhcp(now, drv, index);
        }
    }

    /// Starts the interface's DHCP client again (INIT-REBOOT if it knows an
    /// address).
    pub fn restart_dhcp(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        let Some(c) = self.ifaces[i].dhcp.as_mut() else { return };
        let actions = c.start(now, &mut self.rng);
        self.dhcp_actions(now, drv, i, actions);
    }

    /// Forgets the address the DHCP client would ask for again.
    pub fn forget_dhcp_address(&mut self, index: u32) {
        if let Some(c) = self.ifi(index).and_then(|i| self.ifaces[i].dhcp.as_mut()) {
            c.last_addr = None;
        }
    }

    /// Adds an address by hand; it is probed before it is used. `gateway`
    /// becomes the default route through this interface.
    pub fn add_address(&mut self, now: u64, index: u32, ip: Ipv4, prefix: u8, gateway: Option<Ipv4>) -> Result<(), Error> {
        let i = self.ifi(index).ok_or(Error::Invalid)?;
        if !ip.is_unicast() || !(1..=32).contains(&prefix) || self.ifaces[i].kind != IfKind::Ethernet {
            return Err(Error::Invalid);
        }
        if self.ifaces.iter().any(|f| f.addrs.iter().any(|a| a.ip == ip)) {
            return Err(Error::AddrInUse);
        }
        if self.ifaces[i].addrs.len() >= MAX_ADDRESSES {
            return Err(Error::NoBuffers);
        }
        self.ifaces[i].gateway = gateway.filter(|g| g.is_unicast());
        self.add_tentative(now, i, ip, prefix, Origin::Manual);
        Ok(())
    }

    /// Removes an address and its routes.
    pub fn remove_address(&mut self, index: u32, ip: Ipv4) {
        if let Some(i) = self.ifi(index) {
            self.drop_address(i, ip);
        }
    }

    fn add_tentative(&mut self, now: u64, i: usize, ip: Ipv4, prefix: u8, origin: Origin) {
        let f = &mut self.ifaces[i];
        f.addrs.retain(|a| a.ip != ip);
        f.addrs.push(Address { ip, prefix, origin, state: AddrState::Tentative { sent: 0, next: now }, announce_left: 0, announce_next: 0, last_defended: None });
        self.timers.arm(Kind::Addr(f.index), now);
    }

    fn drop_address(&mut self, i: usize, ip: Ipv4) {
        let index = self.ifaces[i].index;
        self.ifaces[i].addrs.retain(|a| a.ip != ip);
        // Connected routes no address stands for any more, and routes
        // through gateways no longer on a subnet of ours.
        let left: Vec<(Ipv4, u8)> = self.ifaces[i].addrs.iter().filter(|a| a.usable()).map(|a| (a.ip, a.prefix)).collect();
        self.routes.retain(|r| {
            r.iface != index
                || match r.gateway {
                    None => !r.connected || left.iter().any(|&(a, p)| p == r.prefix && a.network(p) == r.dest),
                    Some(g) => left.iter().any(|&(a, p)| a.same_prefix(g, p)),
                }
        });
    }

    /// The link went up or down. Down: dynamic addresses and neighbours
    /// go, held packets are dropped, DHCP stops (keeping its address for
    /// INIT-REBOOT). Up: DHCP starts again, static addresses are probed.
    pub fn set_link(&mut self, now: u64, drv: &mut dyn Driver, index: u32, up: bool) {
        let Some(i) = self.ifi(index) else { return };
        if self.ifaces[i].up == up || self.ifaces[i].kind != IfKind::Ethernet {
            return;
        }
        self.ifaces[i].up = up;
        if !up {
            let held = self.ifaces[i].arp.flush();
            self.stats.drops[Drop::LinkDown as usize] += held.len() as u64;
            if let Some(c) = self.ifaces[i].dhcp.as_mut() {
                let actions = c.stop();
                self.dhcp_actions(now, drv, i, actions);
            }
            self.ifaces[i].lease = None;
            let addrs: Vec<(Ipv4, u8, Origin)> = self.ifaces[i].addrs.iter().map(|a| (a.ip, a.prefix, a.origin)).collect();
            for (ip, _, _) in &addrs {
                self.drop_address(i, *ip);
            }
            // Static addresses come back (probed) when the link does.
            for (ip, prefix, origin) in addrs {
                if origin == Origin::Manual {
                    self.ifaces[i].addrs.push(Address { ip, prefix, origin, state: AddrState::Tentative { sent: 0, next: u64::MAX }, announce_left: 0, announce_next: 0, last_defended: None });
                }
            }
        } else {
            for a in self.ifaces[i].addrs.iter_mut() {
                a.state = AddrState::Tentative { sent: 0, next: now };
            }
            if !self.ifaces[i].addrs.is_empty() {
                self.timers.arm(Kind::Addr(index), now);
            }
            if self.ifaces[i].dhcp.is_some() {
                self.restart_dhcp(now, drv, index);
            }
        }
    }

    /// Adds a route by hand (a host route has prefix 32).
    pub fn add_route(&mut self, dest: Ipv4, prefix: u8, gateway: Option<Ipv4>, iface: u32, metric: u32) -> Result<(), Error> {
        if prefix > 32 || self.ifi(iface).is_none() || self.routes.len() >= MAX_ROUTES {
            return Err(Error::Invalid);
        }
        self.routes.retain(|r| !(r.dest == dest.network(prefix) && r.prefix == prefix && r.iface == iface && r.origin == Origin::Manual && !r.connected));
        self.routes.push(Route { dest: dest.network(prefix), prefix, gateway, iface, metric, origin: Origin::Manual, connected: false });
        Ok(())
    }

    /// Adds a neighbour that never ages.
    pub fn add_neighbour(&mut self, index: u32, ip: Ipv4, mac: Mac) {
        if let Some(i) = self.ifi(index) {
            let _ = self.ifaces[i].arp.add_static(ip, mac);
        }
    }

    /// Forgets a neighbour (as `netsh ... delete neighbors`).
    pub fn remove_neighbour(&mut self, index: u32, ip: Ipv4) {
        if let Some(i) = self.ifi(index) {
            self.ifaces[i].arp.remove(ip);
        }
    }

    pub fn take_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    fn event(&mut self, e: Event) {
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(e);
    }

    /// Whether a socket became readable since the last call.
    pub fn take_readable(&mut self) -> bool {
        core::mem::take(&mut self.readable)
    }

    /// Memory the stack holds for packets (reassembly, held packets, the
    /// loopback queue, socket queues), in bytes.
    pub fn buffered(&self) -> usize {
        let held: usize = self.ifaces.iter().flat_map(|f| f.arp.iter()).flat_map(|(_, e)| e.held.iter()).map(|h| h.payload.len()).sum();
        let socks: usize = self
            .sockets
            .iter()
            .filter_map(|s| match &s.sock {
                Some(Sock::Udp(u)) => Some(u.queued),
                Some(Sock::Echo(e)) => Some(e.events.iter().map(|e| if let EchoEvent::Reply { data, .. } = e { data.len() } else { 0 }).sum()),
                None => None,
            })
            .sum();
        self.reasm.bytes() + held + self.loopback_bytes + socks
    }

    // ------------------------------------------------------------ time ----

    /// The earliest time the stack needs [`poll`](Self::poll) (now, when
    /// the loopback interface has datagrams waiting).
    pub fn next_deadline(&mut self) -> Option<u64> {
        if !self.loopback.is_empty() {
            return Some(0);
        }
        self.timers.next()
    }

    /// Runs the timers due at `now` and the loopback queue.
    pub fn poll(&mut self, now: u64, drv: &mut dyn Driver) {
        while let Some(kind) = self.timers.pop_due(now) {
            match kind {
                Kind::Arp(index) => self.arp_timer(now, drv, index),
                Kind::Addr(index) => self.addr_timer(now, drv, index),
                Kind::Dhcp(index) => {
                    if let Some(i) = self.ifi(index) {
                        if let Some(c) = self.ifaces[i].dhcp.as_mut() {
                            let a = c.timer(now, &mut self.rng);
                            self.dhcp_actions(now, drv, i, a);
                        }
                    }
                }
                Kind::Reassembly => {
                    for e in self.reasm.expire(now) {
                        self.stats.drops[Drop::ReassemblyTimeout as usize] += 1;
                        if let Some(first) = e.first {
                            // RFC 792: time exceeded, fragment reassembly.
                            let i = self.ifi(e.iface).unwrap_or(0);
                            self.icmp_error(now, drv, i, wire::ICMP_TIME_EXCEEDED, wire::EXCEEDED_REASSEMBLY, [0; 4], &first, false);
                        }
                    }
                    if let Some(t) = self.reasm.next_deadline() {
                        self.timers.arm(Kind::Reassembly, t);
                    }
                }
            }
        }
        for _ in 0..self.timing.loopback_budget {
            let Some(p) = self.loopback.pop_front() else { break };
            self.loopback_bytes -= p.len();
            self.stats.loopback_packets += 1;
            self.ip_input(now, drv, 0, &p, false);
        }
    }

    fn arm_dhcp(&mut self, i: usize) {
        let f = &self.ifaces[i];
        if let Some(t) = f.dhcp.as_ref().and_then(|c| c.deadline()) {
            self.timers.arm(Kind::Dhcp(f.index), t);
        }
    }

    fn arp_timer(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        let (tries, retry) = (self.timing.arp_tries, self.timing.arp_retry_us);
        let work = self.ifaces[i].arp.timer(now, tries, retry);
        for w in work {
            match w {
                Work::Request(ip, mac) => self.send_arp_request(drv, i, ip, mac),
                Work::Failed(_, held) => {
                    for h in held {
                        self.stats.drops[Drop::ArpUnresolved as usize] += 1;
                        // Tell our own echo sockets (ping's "Destination
                        // host unreachable").
                        if h.head.protocol == wire::PROTO_ICMP && self.ifaces[i].is_local(h.head.src) {
                            if let Ok(icmp) = Icmp::parse(&h.payload) {
                                if icmp.kind == wire::ICMP_ECHO_REQUEST {
                                    let ev = EchoEvent::Error { from: h.head.src, kind: wire::ICMP_UNREACHABLE, code: wire::UNREACH_HOST, seq: icmp.seq() };
                                    self.echo_event(icmp.ident(), ev);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(t) = self.ifaces[i].arp.next_deadline() {
            self.timers.arm(Kind::Arp(index), t);
        }
    }

    fn addr_timer(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        let t = self.timing;
        let mut next = None::<u64>;
        let mut ready = Vec::new();
        let mut sends = Vec::new();
        for a in self.ifaces[i].addrs.iter_mut() {
            if let AddrState::Tentative { sent, next: due } = a.state {
                if due <= now {
                    if sent < t.probes {
                        sends.push((a.ip, true));
                        a.state = AddrState::Tentative { sent: sent + 1, next: now + t.probe_interval_us };
                    } else {
                        a.state = AddrState::Preferred;
                        a.announce_left = t.announcements;
                        a.announce_next = now;
                        ready.push((a.ip, a.prefix, a.origin));
                    }
                }
            }
            if a.state == AddrState::Preferred && a.announce_left > 0 && a.announce_next <= now {
                sends.push((a.ip, false));
                a.announce_left -= 1;
                a.announce_next = now + t.announce_interval_us;
            }
            match a.state {
                AddrState::Tentative { next: n, .. } if n != u64::MAX => next = Some(next.map_or(n, |x| x.min(n))),
                AddrState::Preferred if a.announce_left > 0 => next = Some(next.map_or(a.announce_next, |x| x.min(a.announce_next))),
                _ => {}
            }
        }
        // An address that is ready is announced at once.
        for (ip, probe) in sends {
            self.send_arp_claim(drv, i, ip, probe);
        }
        for (ip, prefix, origin) in ready {
            self.address_ready(now, drv, i, ip, prefix, origin);
        }
        if let Some(n) = next {
            self.timers.arm(Kind::Addr(index), n);
        }
        // Announcements of addresses that just became ready.
        if self.ifaces[i].addrs.iter().any(|a| a.announce_left > 0 && a.announce_next <= now) {
            self.timers.arm(Kind::Addr(index), now);
        }
    }

    fn address_ready(&mut self, now: u64, drv: &mut dyn Driver, i: usize, ip: Ipv4, prefix: u8, origin: Origin) {
        let index = self.ifaces[i].index;
        let net = ip.network(prefix);
        if prefix < 32 && !self.routes.iter().any(|r| r.iface == index && r.dest == net && r.prefix == prefix && r.gateway.is_none()) {
            self.routes.push(Route { dest: net, prefix, gateway: None, iface: index, metric: 25, origin, connected: true });
        }
        match origin {
            Origin::Dhcp => {
                if let Some(c) = self.ifaces[i].dhcp.as_mut() {
                    let a = c.checked(now, true, &mut self.rng);
                    self.dhcp_actions(now, drv, i, a);
                }
            }
            Origin::Manual => {
                if let Some(g) = self.ifaces[i].gateway.filter(|g| g.same_prefix(ip, prefix)) {
                    self.set_default(index, g, Origin::Manual);
                }
                self.event(Event::AddressReady { iface: index, addr: ip });
            }
            Origin::Loopback => {}
        }
    }

    fn set_default(&mut self, index: u32, gateway: Ipv4, origin: Origin) {
        self.routes.retain(|r| !(r.iface == index && r.prefix == 0 && r.origin == origin));
        self.routes.push(Route { dest: Ipv4::UNSPECIFIED, prefix: 0, gateway: Some(gateway), iface: index, metric: 25, origin, connected: false });
    }

    // ------------------------------------------------------------ DHCP ----

    fn dhcp_actions(&mut self, now: u64, drv: &mut dyn Driver, i: usize, actions: Vec<Action>) {
        let index = self.ifaces[i].index;
        for a in actions {
            match a {
                Action::Send { msg, to, from } => {
                    let hdr = wire::udp_header(from, dhcp::CLIENT_PORT, to, dhcp::SERVER_PORT, &msg);
                    let parts: [&[u8]; 2] = [&hdr, &msg];
                    let fill = |off: usize, buf: &mut [u8]| copy_parts(&parts, off, buf);
                    let len = hdr.len() + msg.len();
                    if to.is_broadcast() {
                        let head = IpHeader::new(from, to, wire::PROTO_UDP, self.timing.ttl, len);
                        self.emit(now, drv, i, BROADCAST_MAC, head, &fill);
                    } else {
                        let _ = self.send(now, drv, Some(from), to, wire::PROTO_UDP, false, len, &fill);
                    }
                    self.stats.udp_out += 1;
                }
                Action::Check(ip) => {
                    let prefix = self.ifaces[i].dhcp.as_ref().and_then(|c| c.lease.as_ref()).map_or(24, |l| l.prefix);
                    self.add_tentative(now, i, ip, prefix, Origin::Dhcp);
                }
                Action::Bind(lease) => {
                    let renewed = self.ifaces[i].lease.as_ref().is_some_and(|l| l.addr == lease.addr);
                    if !self.ifaces[i].addrs.iter().any(|a| a.ip == lease.addr && a.usable()) {
                        // Bound without a check (should not happen): use it.
                        self.ifaces[i].addrs.retain(|a| a.ip != lease.addr);
                        self.ifaces[i].addrs.push(Address { ip: lease.addr, prefix: lease.prefix, origin: Origin::Dhcp, state: AddrState::Preferred, announce_left: 0, announce_next: 0, last_defended: None });
                        self.routes.push(Route { dest: lease.addr.network(lease.prefix), prefix: lease.prefix, gateway: None, iface: index, metric: 25, origin: Origin::Dhcp, connected: true });
                    }
                    self.routes.retain(|r| !(r.iface == index && r.prefix == 0 && r.origin == Origin::Dhcp));
                    if let Some(g) = lease.gateway() {
                        self.set_default(index, g, Origin::Dhcp);
                    }
                    self.ifaces[i].lease = Some(lease.clone());
                    self.event(Event::Leased { iface: index, lease, renewed });
                }
                Action::Unbind(ip) => {
                    let had = self.ifaces[i].addrs.iter().any(|a| a.ip == ip && a.usable());
                    self.drop_address(i, ip);
                    self.routes.retain(|r| !(r.iface == index && r.origin == Origin::Dhcp && r.prefix == 0));
                    self.ifaces[i].lease = None;
                    if had {
                        self.event(Event::Unbound { iface: index, addr: ip });
                    }
                }
                Action::Declined(ip) => {
                    self.drop_address(i, ip);
                    self.event(Event::Declined { iface: index, addr: ip });
                }
            }
        }
        self.arm_dhcp(i);
    }

    // ------------------------------------------------------------- ARP ----

    fn send_arp(&mut self, drv: &mut dyn Driver, i: usize, dst: Mac, a: Arp) {
        let f = &self.ifaces[i];
        let (index, mac) = (f.index, f.mac);
        let ok = drv.transmit(index, ETHER_HEADER + wire::ARP_LEN, &mut |b| {
            wire::write_ether(b, dst, mac, wire::ETHERTYPE_ARP);
            a.write(&mut b[ETHER_HEADER..]);
        });
        if ok {
            self.stats.frames_out += 1;
        } else {
            self.stats.drops[Drop::TxRefused as usize] += 1;
        }
    }

    /// A request for `ip` (broadcast, or unicast to `to` when refreshing).
    fn send_arp_request(&mut self, drv: &mut dyn Driver, i: usize, ip: Ipv4, to: Option<Mac>) {
        let f = &self.ifaces[i];
        let spa = f.source_for(ip).unwrap_or(Ipv4::UNSPECIFIED);
        let a = Arp { op: wire::ARP_REQUEST, sha: f.mac, spa, tha: [0; 6], tpa: ip };
        self.stats.arp_requests_out += 1;
        self.send_arp(drv, i, to.unwrap_or(BROADCAST_MAC), a);
    }

    /// A probe (sender address 0) or an announcement (sender and target
    /// the address) for one of our addresses (RFC 5227).
    fn send_arp_claim(&mut self, drv: &mut dyn Driver, i: usize, ip: Ipv4, probe: bool) {
        let mac = self.ifaces[i].mac;
        let a = Arp { op: wire::ARP_REQUEST, sha: mac, spa: if probe { Ipv4::UNSPECIFIED } else { ip }, tha: [0; 6], tpa: ip };
        if probe {
            self.stats.arp_probes_out += 1;
        } else {
            self.stats.arp_announcements_out += 1;
        }
        self.send_arp(drv, i, BROADCAST_MAC, a);
    }

    fn arp_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, payload: &[u8]) {
        self.stats.arp_in += 1;
        let a = match Arp::parse(payload) {
            Ok(a) => a,
            Err(ArpError::TooShort) => return self.dropped(Drop::ArpShort),
            Err(ArpError::Unsupported) => return self.dropped(Drop::ArpUnsupported),
        };
        let f = &self.ifaces[i];
        if a.sha == f.mac {
            return self.dropped(Drop::EtherOwnSource);
        }
        if a.sha[0] & 1 != 0 || !(a.spa.is_unspecified() || a.spa.is_unicast()) {
            return self.dropped(Drop::ArpBadSender);
        }
        let index = f.index;
        // Conflicts (RFC 5227 2.1.1 and 2.4).
        let mut conflicts = Vec::new();
        for (k, addr) in f.addrs.iter().enumerate() {
            match addr.state {
                AddrState::Tentative { .. } => {
                    let probe_for_it = a.spa.is_unspecified() && a.tpa == addr.ip && a.op == wire::ARP_REQUEST;
                    if a.spa == addr.ip || probe_for_it {
                        conflicts.push((k, addr.ip, false));
                    }
                }
                AddrState::Preferred if a.spa == addr.ip => conflicts.push((k, addr.ip, true)),
                _ => {}
            }
        }
        for (_, ip, in_use) in conflicts.iter().rev().copied() {
            self.stats.conflicts += 1;
            let Some(k) = self.ifaces[i].addrs.iter().position(|x| x.ip == ip) else { continue };
            if in_use {
                let defend = self.ifaces[i].addrs[k].last_defended.is_none_or(|t| now >= t + self.timing.defend_interval_us);
                if defend {
                    self.ifaces[i].addrs[k].last_defended = Some(now);
                    self.send_arp_claim(drv, i, ip, false);
                }
                self.event(Event::Conflict { iface: index, addr: ip, mac: a.sha, defended: defend });
            } else {
                let origin = self.ifaces[i].addrs[k].origin;
                self.event(Event::Conflict { iface: index, addr: ip, mac: a.sha, defended: false });
                match origin {
                    Origin::Dhcp => {
                        self.ifaces[i].addrs.remove(k);
                        if let Some(c) = self.ifaces[i].dhcp.as_mut() {
                            let acts = c.checked(now, false, &mut self.rng);
                            self.dhcp_actions(now, drv, i, acts);
                        }
                    }
                    _ => self.ifaces[i].addrs[k].state = AddrState::Duplicate,
                }
            }
        }
        // Probes, and packets that claim one of our addresses, teach
        // nothing and are not answered.
        if a.spa.is_unspecified() || !conflicts.is_empty() || self.ifaces.iter().any(|f| f.addrs.iter().any(|x| x.ip == a.spa)) {
            return;
        }
        // RFC 826: update an entry for the sender; make one only when the
        // request is for us (no entries from replies nobody asked for).
        // An announcement (sender and target the same) asks nothing.
        let for_us = self.ifaces[i].is_local(a.tpa) && a.spa != a.tpa;
        let reach = self.reachable_time();
        let held = self.ifaces[i].arp.learn(now, a.spa, a.sha, for_us && a.op == wire::ARP_REQUEST, reach);
        if let Some(t) = self.ifaces[i].arp.next_deadline() {
            self.timers.arm(Kind::Arp(index), t);
        }
        for h in held {
            self.emit(now, drv, i, a.sha, h.head, &|off, buf| copy_parts(&[&h.payload], off, buf));
        }
        if for_us && a.op == wire::ARP_REQUEST {
            let mac = self.ifaces[i].mac;
            let reply = Arp { op: wire::ARP_REPLY, sha: mac, spa: a.tpa, tha: a.sha, tpa: a.spa };
            self.stats.arp_replies_out += 1;
            self.send_arp(drv, i, a.sha, reply);
        }
    }

    fn reachable_time(&mut self) -> u64 {
        let base = self.timing.reachable_us;
        base / 2 + self.rng.below(base.max(1))
    }

    // ----------------------------------------------------------- input ----

    fn dropped(&mut self, why: Drop) {
        self.stats.drops[why as usize] += 1;
    }

    /// A frame received on the Ethernet interface `index`.
    pub fn receive(&mut self, now: u64, drv: &mut dyn Driver, index: u32, frame: &[u8]) {
        self.stats.frames_in += 1;
        let Some(i) = self.ifi(index).filter(|&i| self.ifaces[i].kind == IfKind::Ethernet && self.ifaces[i].up) else {
            return self.dropped(Drop::LinkDown);
        };
        let Some(e) = Ether::parse(frame) else { return self.dropped(Drop::EtherShort) };
        let mac = self.ifaces[i].mac;
        let link_broadcast = e.dst == BROADCAST_MAC;
        if e.dst != mac && !link_broadcast {
            return self.dropped(Drop::EtherNotForUs);
        }
        if e.src == mac {
            return self.dropped(Drop::EtherOwnSource);
        }
        match e.ethertype {
            wire::ETHERTYPE_ARP => self.arp_input(now, drv, i, e.payload),
            wire::ETHERTYPE_IPV4 => self.ip_input(now, drv, i, e.payload, link_broadcast),
            _ => self.dropped(Drop::EtherUnknownType),
        }
    }

    fn ip_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, packet: &[u8], link_broadcast: bool) {
        self.stats.ip_in += 1;
        let (h, payload) = match IpHeader::parse(packet) {
            Ok(x) => x,
            Err(e) => {
                let why = match e {
                    IpError::TooShort => Drop::IpShort,
                    IpError::Version => Drop::IpVersion,
                    IpError::HeaderLength => Drop::IpHeaderLength,
                    IpError::TotalLength => Drop::IpTotalLength,
                    IpError::Checksum => Drop::IpChecksum,
                    IpError::ReservedFlag => Drop::IpReservedFlag,
                    IpError::FragmentTooLong => Drop::IpFragmentTooLong,
                    IpError::BadOption(at) => {
                        // RFC 1122 3.2.2.5: a parameter problem pointing at it.
                        let ptr = [at.min(255) as u8, 0, 0, 0];
                        let whole = &packet[..packet.len().min(usize::from(u16::from_be_bytes([packet[2], packet[3]])))];
                        self.icmp_error(now, drv, i, wire::ICMP_PARAMETER_PROBLEM, 0, ptr, whole, link_broadcast);
                        Drop::IpBadOption
                    }
                    IpError::SourceRoute => Drop::IpSourceRoute,
                };
                return self.dropped(why);
            }
        };
        let header = &packet[..h.header_len];
        let f = &self.ifaces[i];
        let wire_side = f.kind == IfKind::Ethernet;
        let src = h.src;
        if wire_side && (src.is_this_network() || src.is_loopback() || src.is_multicast() || src.is_broadcast() || src.is_reserved() || f.is_subnet_broadcast(src)) {
            return self.dropped(Drop::IpMartianSource);
        }
        let scope = if !wire_side {
            Scope::Local
        } else if f.is_local(h.dst) {
            Scope::Local
        } else if h.dst.is_broadcast() || f.is_subnet_broadcast(h.dst) {
            Scope::Broadcast
        } else if h.protocol == wire::PROTO_UDP && h.dst.is_unicast() && !link_broadcast && f.dhcp.as_ref().is_some_and(|c| !matches!(c.state, dhcp::State::Stopped | dhcp::State::Bound)) {
            Scope::DhcpOnly
        } else {
            return self.dropped(Drop::IpNotForUs);
        };
        if h.is_fragment() {
            self.stats.fragments_in += 1;
            let index = self.ifaces[i].index;
            match self.reasm.add(now, index, &h, header, payload) {
                Outcome::Pending | Outcome::Duplicate => {}
                Outcome::Complete(h2, data) => {
                    self.stats.reassembled += 1;
                    let mut hb = [0u8; IP_HEADER];
                    let mut hh = h2;
                    hh.header_len = IP_HEADER;
                    hh.total_len = IP_HEADER + data.len();
                    hh.write(&mut hb);
                    self.deliver(now, drv, i, &hh, &hb, &data, link_broadcast, scope);
                }
                Outcome::Dropped(why) => self.dropped(match why {
                    frag::Why::Overlap => Drop::ReassemblyOverlap,
                    frag::Why::TooBig => Drop::ReassemblyTooBig,
                    frag::Why::Dead => Drop::ReassemblyDead,
                    frag::Why::BadLength => Drop::ReassemblyBadLength,
                }),
            }
            if let Some(t) = self.reasm.next_deadline() {
                self.timers.arm(Kind::Reassembly, t);
            }
            return;
        }
        self.deliver(now, drv, i, &h, header, payload, link_broadcast, scope);
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &IpHeader, header: &[u8], payload: &[u8], link_broadcast: bool, scope: Scope) {
        match h.protocol {
            wire::PROTO_UDP => self.udp_input(now, drv, i, h, header, payload, link_broadcast, scope),
            wire::PROTO_ICMP if scope != Scope::DhcpOnly => self.icmp_input(now, drv, i, h, payload, scope),
            _ if scope == Scope::Local => {
                self.dropped(Drop::IpUnknownProtocol);
                let whole = [header, payload].concat();
                self.icmp_error(now, drv, i, wire::ICMP_UNREACHABLE, wire::UNREACH_PROTOCOL, [0; 4], &whole, link_broadcast);
            }
            _ => self.dropped(Drop::IpUnknownProtocol),
        }
    }

    fn icmp_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &IpHeader, payload: &[u8], scope: Scope) {
        self.stats.icmp_in += 1;
        let m = match Icmp::parse(payload) {
            Ok(m) => m,
            Err(IcmpError::TooShort) => return self.dropped(Drop::IcmpShort),
            Err(IcmpError::Checksum) => return self.dropped(Drop::IcmpChecksum),
        };
        self.stats.ip_delivered += 1;
        match m.kind {
            wire::ICMP_ECHO_REQUEST if m.code == 0 => {
                if scope != Scope::Local {
                    return self.dropped(Drop::IcmpBroadcastEcho);
                }
                let mut hdr = [0u8; 8];
                wire::write_icmp_header(&mut hdr, wire::ICMP_ECHO_REPLY, 0, m.rest);
                let c = wire::finish(wire::sum(m.data, wire::sum(&hdr, 0)));
                hdr[2..4].copy_from_slice(&c.to_be_bytes());
                let parts: [&[u8]; 2] = [&hdr, m.data];
                let len = 8 + m.data.len();
                self.stats.echo_replies_out += 1;
                self.stats.icmp_out += 1;
                let _ = self.send(now, drv, Some(h.dst), h.src, wire::PROTO_ICMP, false, len, &|off, buf| copy_parts(&parts, off, buf));
            }
            wire::ICMP_ECHO_REPLY => {
                let ev = EchoEvent::Reply { from: h.src, seq: m.seq(), ttl: h.ttl, data: m.data.to_vec() };
                if !self.echo_event(m.ident(), ev) {
                    self.dropped(Drop::IcmpUnmatched);
                }
            }
            wire::ICMP_UNREACHABLE | wire::ICMP_TIME_EXCEEDED | wire::ICMP_PARAMETER_PROBLEM => {
                if !self.icmp_error_input(h.src, m.kind, m.code, m.data) {
                    self.dropped(Drop::IcmpUnmatched);
                }
            }
            // Redirects, timestamps, address masks and the rest are not
            // acted on.
            _ => {}
        }
        let _ = i;
    }

    /// An ICMP error that quotes one of our datagrams: passed to the
    /// socket it came from (RFC 1122 3.2.2; RFC 5927's check that the
    /// quote matches a socket and came from our address).
    fn icmp_error_input(&mut self, from: Ipv4, kind: u8, code: u8, quote: &[u8]) -> bool {
        // The quoted header need not be whole or checksummed right (a
        // router may have changed it); its length and addresses must hold.
        let Some(&first) = quote.first() else { return false };
        let hl = usize::from(first & 0x0F) * 4;
        if first >> 4 != 4 || hl < IP_HEADER || quote.len() < hl + 8 {
            return false;
        }
        let src = Ipv4([quote[12], quote[13], quote[14], quote[15]]);
        let dst = Ipv4([quote[16], quote[17], quote[18], quote[19]]);
        if !self.ifaces.iter().any(|f| f.is_local(src)) {
            return false;
        }
        let t = &quote[hl..];
        match quote[9] {
            wire::PROTO_UDP => {
                let (sport, dport) = (u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]));
                let err = if kind == wire::ICMP_UNREACHABLE && code == wire::UNREACH_PORT { Error::ConnectionReset { from } } else { Error::Unreachable { from, kind, code } };
                for s in self.sockets.iter_mut() {
                    if let Some(Sock::Udp(u)) = &mut s.sock {
                        let local_ok = u.local.is_some_and(|(a, p)| p == sport && (a.is_unspecified() || a == src));
                        let remote_ok = u.remote.is_none_or(|r| r == (dst, dport));
                        if local_ok && remote_ok {
                            u.error = Some(err);
                            self.readable = true;
                            return true;
                        }
                    }
                }
                false
            }
            wire::PROTO_ICMP if t[0] == wire::ICMP_ECHO_REQUEST => {
                let (ident, seq) = (u16::from_be_bytes([t[4], t[5]]), u16::from_be_bytes([t[6], t[7]]));
                self.echo_event(ident, EchoEvent::Error { from, kind, code, seq })
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn udp_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &IpHeader, header: &[u8], payload: &[u8], link_broadcast: bool, scope: Scope) {
        self.stats.udp_in += 1;
        let u = match Udp::parse(payload, h.src, h.dst) {
            Ok(u) => u,
            Err(UdpError::TooShort) => return self.dropped(Drop::UdpShort),
            Err(UdpError::Length) => return self.dropped(Drop::UdpLength),
            Err(UdpError::Checksum) => return self.dropped(Drop::UdpChecksum),
        };
        // DHCP replies to the client.
        if u.dst_port == dhcp::CLIENT_PORT && u.src_port == dhcp::SERVER_PORT {
            if let Some(c) = self.ifaces[i].dhcp.as_mut() {
                self.stats.ip_delivered += 1;
                let before = c.ignored;
                let acts = c.receive(now, u.data, &mut self.rng);
                if self.ifaces[i].dhcp.as_ref().is_some_and(|c| c.ignored > before) {
                    self.dropped(Drop::DhcpIgnored);
                }
                self.dhcp_actions(now, drv, i, acts);
                return;
            }
        }
        if scope == Scope::DhcpOnly {
            return self.dropped(Drop::IpNotForUs);
        }
        // The most specific socket: connected, then bound to the address,
        // then bound to the wildcard address.
        let mut best: Option<(usize, u8)> = None;
        for (k, s) in self.sockets.iter().enumerate() {
            let Some(Sock::Udp(sock)) = &s.sock else { continue };
            let Some((la, lp)) = sock.local else { continue };
            if lp != u.dst_port {
                continue;
            }
            let addr_ok = la.is_unspecified() || la == h.dst || (scope == Scope::Broadcast && self.ifaces[i].is_local(la));
            if !addr_ok {
                continue;
            }
            let score = match sock.remote {
                Some(r) if r == (h.src, u.src_port) => 3,
                Some(_) => continue,
                None if !la.is_unspecified() => 2,
                None => 1,
            };
            if best.is_none_or(|(_, b)| score > b) {
                best = Some((k, score));
            }
        }
        let Some((k, _)) = best else {
            self.dropped(Drop::UdpNoPort);
            if scope == Scope::Local {
                let whole = [header, payload].concat();
                self.icmp_error(now, drv, i, wire::ICMP_UNREACHABLE, wire::UNREACH_PORT, [0; 4], &whole, link_broadcast);
            }
            return;
        };
        let rcvbuf = self.timing.udp_rcvbuf;
        let index = self.ifaces[i].index;
        if let Some(Sock::Udp(sock)) = &mut self.sockets[k].sock {
            if sock.queued + u.data.len() > rcvbuf {
                sock.dropped += 1;
                self.stats.drops[Drop::UdpBufferFull as usize] += 1;
                return;
            }
            sock.queued += u.data.len();
            sock.queue.push_back(Datagram { from: h.src, port: u.src_port, to: h.dst, iface: index, data: u.data.to_vec() });
            self.readable = true;
            self.stats.ip_delivered += 1;
        }
    }

    // ---------------------------------------------------------- output ----

    /// Sends an ICMP error about `offending` (a datagram as it came: header
    /// and payload), with RFC 1122's restraints and the rate limit.
    #[allow(clippy::too_many_arguments)]
    fn icmp_error(&mut self, now: u64, drv: &mut dyn Driver, i: usize, kind: u8, code: u8, rest: [u8; 4], offending: &[u8], link_broadcast: bool) {
        let Ok((h, payload)) = IpHeader::parse(offending).or_else(|_| {
            // A header whose options are bad still has its addresses.
            if offending.len() >= IP_HEADER {
                let mut hh = IpHeader::new(Ipv4([offending[12], offending[13], offending[14], offending[15]]), Ipv4([offending[16], offending[17], offending[18], offending[19]]), offending[9], 0, 0);
                hh.header_len = usize::from(offending[0] & 0x0F) * 4;
                hh.frag_offset = usize::from(u16::from_be_bytes([offending[6], offending[7]]) & 0x1FFF) * 8;
                Ok((hh, &offending[hh.header_len.min(offending.len())..]))
            } else {
                Err(())
            }
        }) else {
            return;
        };
        if link_broadcast || h.dst.is_broadcast() || h.dst.is_multicast() || self.ifaces[i].is_subnet_broadcast(h.dst) || h.frag_offset != 0 || !h.src.is_unicast() && !(h.src.is_loopback() && self.ifaces[i].kind == IfKind::Loopback) {
            return;
        }
        if h.protocol == wire::PROTO_ICMP && payload.first().is_none_or(|&t| Icmp::is_error(t)) {
            return;
        }
        // The rate limit.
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
        let quote = &offending[..offending.len().min(frag::QUOTE)];
        let mut hdr = [0u8; 8];
        wire::write_icmp_header(&mut hdr, kind, code, rest);
        let c = wire::finish(wire::sum(quote, wire::sum(&hdr, 0)));
        hdr[2..4].copy_from_slice(&c.to_be_bytes());
        let parts: [&[u8]; 2] = [&hdr, quote];
        // From the address it was sent to, if that is ours.
        let from = self.ifaces.iter().any(|f| f.is_local(h.dst)).then_some(h.dst);
        self.stats.icmp_errors_out += 1;
        self.stats.icmp_out += 1;
        let _ = self.send(now, drv, from, h.src, wire::PROTO_ICMP, false, 8 + quote.len(), &|off, buf| copy_parts(&parts, off, buf));
    }

    /// The route to `dst`: (interface position, next hop, source address).
    /// `from` is a source the caller chose (it must be ours).
    fn route(&self, dst: Ipv4, from: Option<Ipv4>) -> Result<(usize, Ipv4, Ipv4), Error> {
        // Our own addresses go through the loopback interface.
        if self.ifaces.iter().any(|f| f.is_local(dst)) || dst.is_loopback() {
            let src = from.unwrap_or(if dst.is_loopback() { Ipv4::LOCALHOST } else { dst });
            return Ok((0, dst, src));
        }
        let owner = |a: Ipv4| self.ifaces.iter().position(|f| f.is_local(a));
        if dst.is_broadcast() {
            // The interface of the source address, else the first one up
            // with an address.
            let i = match from.filter(|a| !a.is_unspecified()) {
                Some(a) => owner(a).ok_or(Error::AddrNotAvailable)?,
                None => self.ifaces.iter().position(|f| f.kind == IfKind::Ethernet && f.up && f.addrs.iter().any(|a| a.usable())).ok_or(Error::NoRoute)?,
            };
            let src = from.filter(|a| !a.is_unspecified()).or_else(|| self.ifaces[i].source_for(dst)).ok_or(Error::NoRoute)?;
            return Ok((i, dst, src));
        }
        let pinned = match from.filter(|a| !a.is_unspecified()) {
            Some(a) => Some(owner(a).ok_or(Error::AddrNotAvailable)?),
            None => None,
        };
        let mut best: Option<(&Route, usize)> = None;
        for r in &self.routes {
            if !dst.same_prefix(r.dest, r.prefix) {
                continue;
            }
            let Some(i) = self.ifi(r.iface) else { continue };
            let f = &self.ifaces[i];
            if !f.up || f.kind == IfKind::Loopback || !f.addrs.iter().any(|a| a.usable()) || pinned.is_some_and(|p| p != i) {
                continue;
            }
            let better = match best {
                None => true,
                Some((b, _)) => r.prefix > b.prefix || (r.prefix == b.prefix && (r.metric, r.iface) < (b.metric, b.iface)),
            };
            if better {
                best = Some((r, i));
            }
        }
        let (r, i) = best.ok_or(Error::NoRoute)?;
        let hop = r.gateway.unwrap_or(dst);
        let src = from.filter(|a| !a.is_unspecified()).or_else(|| self.ifaces[i].source_for(hop)).ok_or(Error::NoRoute)?;
        Ok((i, hop, src))
    }

    /// Sends a datagram of `len` payload bytes (written by `fill`) to
    /// `dst`, routed.
    #[allow(clippy::too_many_arguments)]
    fn send(&mut self, now: u64, drv: &mut dyn Driver, from: Option<Ipv4>, dst: Ipv4, proto: u8, df: bool, len: usize, fill: Fill) -> Result<(), Error> {
        let (i, hop, src) = match self.route(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        let mut head = IpHeader::new(src, dst, proto, self.timing.ttl, len);
        head.df = df;
        self.send_on(now, drv, i, hop, head, fill)
    }

    /// Sends on interface `i` towards `hop`, resolving its MAC.
    fn send_on(&mut self, now: u64, drv: &mut dyn Driver, i: usize, hop: Ipv4, mut head: IpHeader, fill: Fill) -> Result<(), Error> {
        if IP_HEADER + (head.total_len - IP_HEADER) > wire::MAX_DATAGRAM {
            return Err(Error::MessageSize);
        }
        if head.df && head.total_len > self.ifaces[i].mtu {
            self.dropped(Drop::TooBigDf);
            return Err(Error::MessageSize);
        }
        head.id = self.ip_id;
        self.ip_id = self.ip_id.wrapping_add(1);
        self.stats.ip_out += 1;
        let payload_len = head.total_len - IP_HEADER;
        if self.ifaces[i].kind == IfKind::Loopback {
            if self.loopback.len() >= LOOPBACK_QUEUE || self.loopback_bytes + head.total_len > LOOPBACK_BYTES {
                self.dropped(Drop::LoopbackFull);
                return Ok(());
            }
            let mut p = alloc::vec![0u8; head.total_len];
            head.write(&mut p);
            fill(0, &mut p[IP_HEADER..]);
            self.loopback_bytes += p.len();
            self.loopback.push_back(p);
            return Ok(());
        }
        let f = &self.ifaces[i];
        if hop.is_broadcast() || f.is_subnet_broadcast(hop) {
            self.emit(now, drv, i, BROADCAST_MAC, head, fill);
            return Ok(());
        }
        let retry = now + self.timing.arp_retry_us;
        let index = f.index;
        match self.ifaces[i].arp.resolve(now, hop, retry) {
            Resolve::Known(mac) => self.emit(now, drv, i, mac, head, fill),
            Resolve::KnownProbe(mac) => {
                self.emit(now, drv, i, mac, head, fill);
                self.send_arp_request(drv, i, hop, Some(mac));
                self.timers.arm(Kind::Arp(index), retry);
            }
            r @ (Resolve::Pending | Resolve::Start) => {
                let start = matches!(r, Resolve::Start);
                let held = Held { head, payload: materialize(payload_len, fill) };
                if self.ifaces[i].arp.hold(hop, held).is_some() {
                    self.dropped(Drop::ArpHoldFull);
                }
                if start {
                    self.send_arp_request(drv, i, hop, None);
                    self.timers.arm(Kind::Arp(index), retry);
                }
            }
        }
        Ok(())
    }

    /// Puts a datagram on the wire to `mac`, in fragments if it is longer
    /// than the MTU.
    fn emit(&mut self, _now: u64, drv: &mut dyn Driver, i: usize, mac: Mac, head: IpHeader, fill: Fill) {
        let f = &self.ifaces[i];
        let (index, src_mac, mtu) = (f.index, f.mac, f.mtu);
        let payload_len = head.total_len - IP_HEADER;
        let mut send = |h: IpHeader, off: usize, n: usize| -> bool {
            drv.transmit(index, ETHER_HEADER + IP_HEADER + n, &mut |b| {
                wire::write_ether(b, mac, src_mac, wire::ETHERTYPE_IPV4);
                h.write(&mut b[ETHER_HEADER..]);
                fill(off, &mut b[ETHER_HEADER + IP_HEADER..ETHER_HEADER + IP_HEADER + n]);
            })
        };
        if head.total_len <= mtu {
            if send(head, 0, payload_len) {
                self.stats.frames_out += 1;
            } else {
                self.stats.drops[Drop::TxRefused as usize] += 1;
            }
            return;
        }
        if head.df {
            self.stats.drops[Drop::TooBigDf as usize] += 1;
            return;
        }
        // Fragments of the largest multiple of 8 that fits.
        let chunk = (mtu - IP_HEADER) & !7;
        let mut off = 0;
        while off < payload_len {
            let n = chunk.min(payload_len - off);
            let mut h = head;
            h.frag_offset = off;
            h.mf = off + n < payload_len;
            h.total_len = IP_HEADER + n;
            if send(h, off, n) {
                self.stats.frames_out += 1;
                self.stats.fragments_out += 1;
            } else {
                self.stats.drops[Drop::TxRefused as usize] += 1;
                return;
            }
            off += n;
        }
    }

    // --------------------------------------------------------- sockets ----

    fn new_socket(&mut self, sock: Sock) -> Result<SocketId, Error> {
        if let Some(k) = self.sockets.iter().position(|s| s.sock.is_none()) {
            let s = &mut self.sockets[k];
            s.generation = s.generation.wrapping_add(1);
            s.sock = Some(sock);
            return Ok(SocketId { slot: k as u32, generation: s.generation });
        }
        if self.sockets.len() >= self.timing.max_sockets {
            return Err(Error::NoBuffers);
        }
        self.sockets.push(Slot { generation: 1, sock: Some(sock) });
        Ok(SocketId { slot: self.sockets.len() as u32 - 1, generation: 1 })
    }

    fn slot(&mut self, id: SocketId) -> Result<&mut Sock, Error> {
        self.sockets.get_mut(id.slot as usize).filter(|s| s.generation == id.generation).and_then(|s| s.sock.as_mut()).ok_or(Error::BadSocket)
    }

    fn udp(&mut self, id: SocketId) -> Result<&mut UdpSock, Error> {
        match self.slot(id)? {
            Sock::Udp(u) => Ok(u),
            Sock::Echo(_) => Err(Error::BadSocket),
        }
    }

    pub fn close(&mut self, id: SocketId) {
        if let Some(s) = self.sockets.get_mut(id.slot as usize).filter(|s| s.generation == id.generation) {
            s.sock = None;
        }
    }

    pub fn sockets(&self) -> Vec<SocketInfo> {
        self.sockets
            .iter()
            .filter_map(|s| match &s.sock {
                Some(Sock::Udp(u)) => Some(SocketInfo { udp: true, local: u.local, remote: u.remote, queued: u.queued, dropped: u.dropped }),
                Some(Sock::Echo(e)) => Some(SocketInfo { udp: false, local: None, remote: None, queued: e.events.len(), dropped: u64::from(e.ident) }),
                None => None,
            })
            .collect()
    }

    pub fn udp_open(&mut self) -> Result<SocketId, Error> {
        self.new_socket(Sock::Udp(UdpSock { local: None, remote: None, broadcast: false, queue: VecDeque::new(), queued: 0, error: None, dropped: 0 }))
    }

    fn port_taken(&self, addr: Ipv4, port: u16) -> bool {
        self.sockets.iter().any(|s| match &s.sock {
            Some(Sock::Udp(u)) => u.local.is_some_and(|(a, p)| p == port && (a == addr || a.is_unspecified() || addr.is_unspecified())),
            _ => false,
        })
    }

    /// Binds to `addr` (0.0.0.0 for any) and `port` (0 for an ephemeral
    /// port, chosen at random as RFC 6056's first algorithm does); returns
    /// the address and port bound.
    pub fn udp_bind(&mut self, id: SocketId, addr: Ipv4, port: u16) -> Result<(Ipv4, u16), Error> {
        if self.udp(id)?.local.is_some() {
            return Err(Error::Invalid);
        }
        if !addr.is_unspecified() && !self.ifaces.iter().any(|f| f.is_local(addr)) {
            return Err(Error::AddrNotAvailable);
        }
        let port = if port == 0 {
            let span = u64::from(EPHEMERAL.end() - EPHEMERAL.start()) + 1;
            let mut found = None;
            for _ in 0..span.min(4096) {
                let p = EPHEMERAL.start() + self.rng.below(span) as u16;
                if !self.port_taken(addr, p) {
                    found = Some(p);
                    break;
                }
            }
            found.or_else(|| EPHEMERAL.clone().find(|&p| !self.port_taken(addr, p))).ok_or(Error::AddrInUse)?
        } else {
            if self.port_taken(addr, port) {
                return Err(Error::AddrInUse);
            }
            port
        };
        self.udp(id)?.local = Some((addr, port));
        Ok((addr, port))
    }

    /// Fixes the peer: only its datagrams are received, and sends without
    /// an address go to it.
    pub fn udp_connect(&mut self, id: SocketId, addr: Ipv4, port: u16) -> Result<(), Error> {
        if port == 0 || addr.is_unspecified() {
            return Err(Error::Invalid);
        }
        if self.udp(id)?.local.is_none() {
            self.udp_bind(id, Ipv4::UNSPECIFIED, 0)?;
        }
        self.udp(id)?.remote = Some((addr, port));
        Ok(())
    }

    pub fn udp_set_broadcast(&mut self, id: SocketId, on: bool) -> Result<(), Error> {
        self.udp(id)?.broadcast = on;
        Ok(())
    }

    pub fn udp_local(&mut self, id: SocketId) -> Result<Option<(Ipv4, u16)>, Error> {
        Ok(self.udp(id)?.local)
    }

    /// Sends a datagram (binding the socket to an ephemeral port first if
    /// it is not bound).
    pub fn udp_send_to(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: Ipv4, port: u16, data: &[u8]) -> Result<usize, Error> {
        if data.len() > wire::MAX_DATAGRAM - IP_HEADER - wire::UDP_HEADER {
            return Err(Error::MessageSize);
        }
        if port == 0 || dst.is_unspecified() {
            return Err(Error::Invalid);
        }
        let sock = self.udp(id)?;
        if (dst.is_broadcast() || dst.is_multicast()) && !sock.broadcast {
            return Err(Error::Access);
        }
        if sock.local.is_none() {
            self.udp_bind(id, Ipv4::UNSPECIFIED, 0)?;
        }
        let Some((la, lp)) = self.udp(id)?.local else { return Err(Error::Invalid) };
        let from = (!la.is_unspecified()).then_some(la);
        let (i, hop, src) = match self.route(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        if self.ifaces[i].is_subnet_broadcast(dst) && !self.udp(id)?.broadcast {
            return Err(Error::Access);
        }
        let hdr = wire::udp_header(src, lp, dst, port, data);
        let parts: [&[u8]; 2] = [&hdr, data];
        let len = hdr.len() + data.len();
        let head = IpHeader::new(src, dst, wire::PROTO_UDP, self.timing.ttl, len);
        self.stats.udp_out += 1;
        self.send_on(now, drv, i, hop, head, &|off, buf| copy_parts(&parts, off, buf))?;
        Ok(data.len())
    }

    pub fn udp_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, data: &[u8]) -> Result<usize, Error> {
        let (a, p) = self.udp(id)?.remote.ok_or(Error::Invalid)?;
        self.udp_send_to(now, drv, id, a, p, data)
    }

    /// The next datagram, or the error an ICMP message left (reported
    /// once, before any datagram, as Windows does).
    pub fn udp_recv(&mut self, id: SocketId) -> Result<Datagram, Error> {
        let u = self.udp(id)?;
        if let Some(e) = u.error.take() {
            return Err(e);
        }
        let d = u.queue.pop_front().ok_or(Error::WouldBlock)?;
        u.queued -= d.data.len();
        Ok(d)
    }

    pub fn udp_readable(&mut self, id: SocketId) -> bool {
        self.udp(id).is_ok_and(|u| u.error.is_some() || !u.queue.is_empty())
    }

    /// An echo socket: its requests carry a random identifier no other
    /// echo socket has, and it hears the replies and errors for them.
    pub fn echo_open(&mut self) -> Result<SocketId, Error> {
        let ident = loop {
            let id = self.rng.next_u32() as u16;
            if !self.sockets.iter().any(|s| matches!(&s.sock, Some(Sock::Echo(e)) if e.ident == id)) {
                break id;
            }
        };
        self.new_socket(Sock::Echo(EchoSock { ident, events: VecDeque::new() }))
    }

    fn echo_event(&mut self, ident: u16, ev: EchoEvent) -> bool {
        for s in self.sockets.iter_mut() {
            if let Some(Sock::Echo(e)) = &mut s.sock {
                if e.ident == ident {
                    if e.events.len() >= 64 {
                        e.events.pop_front();
                    }
                    e.events.push_back(ev);
                    self.readable = true;
                    return true;
                }
            }
        }
        false
    }

    /// Sends an echo request with `data` (at most 65,507 bytes; fragmented
    /// as needed).
    #[allow(clippy::too_many_arguments)]
    pub fn echo_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: Ipv4, seq: u16, data: &[u8], df: bool) -> Result<(), Error> {
        if data.len() > wire::MAX_DATAGRAM - IP_HEADER - 8 {
            return Err(Error::MessageSize);
        }
        let ident = match self.slot(id)? {
            Sock::Echo(e) => e.ident,
            Sock::Udp(_) => return Err(Error::BadSocket),
        };
        let mut rest = [0u8; 4];
        rest[..2].copy_from_slice(&ident.to_be_bytes());
        rest[2..].copy_from_slice(&seq.to_be_bytes());
        let mut hdr = [0u8; 8];
        wire::write_icmp_header(&mut hdr, wire::ICMP_ECHO_REQUEST, 0, rest);
        let c = wire::finish(wire::sum(data, wire::sum(&hdr, 0)));
        hdr[2..4].copy_from_slice(&c.to_be_bytes());
        let parts: [&[u8]; 2] = [&hdr, data];
        self.stats.icmp_out += 1;
        self.send(now, drv, None, dst, wire::PROTO_ICMP, df, 8 + data.len(), &|off, buf| copy_parts(&parts, off, buf))
    }

    pub fn echo_recv(&mut self, id: SocketId) -> Result<EchoEvent, Error> {
        match self.slot(id)? {
            Sock::Echo(e) => e.events.pop_front().ok_or(Error::WouldBlock),
            Sock::Udp(_) => Err(Error::BadSocket),
        }
    }

    pub fn echo_ident(&mut self, id: SocketId) -> Result<u16, Error> {
        match self.slot(id)? {
            Sock::Echo(e) => Ok(e.ident),
            Sock::Udp(_) => Err(Error::BadSocket),
        }
    }
}
