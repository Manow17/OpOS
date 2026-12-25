//! The stack: interfaces and their addresses, the routing table, ARP,
//! IPv4 in and out (fragmentation and reassembly), ICMP, UDP sockets, TCP
//! sockets (listeners, connections and their demultiplexing; the
//! protocol itself is [`crate::tcp`]), the DHCP client's glue and the
//! loopback interface. IPv6 (neighbour discovery, autoconfiguration, MLD,
//! ICMPv6, its routing and source address selection) is in [`v6`]; the
//! sockets take addresses of either family, and an IPv6 socket that is
//! not IPV6_V6ONLY also takes IPv4's (a dual-stack socket).
//!
//! Everything comes in through calls that carry the time (µs on the
//! caller's monotonic clock) and a [`Driver`] for frames out; nothing
//! blocks, nothing reads a clock. After each call the caller asks for
//! [`Stack::next_deadline`] and calls [`Stack::poll`] then.

pub mod v6;

use crate::addr::{BROADCAST_MAC, IpAddr, Ipv4, Ipv6, Mac, SockAddr};
use crate::arp::{Cache, Resolve, Work};
use crate::dhcp::{self, Action, Client};
use crate::frag::{self, Outcome, Reassembly};
use crate::tcp::seg::{self as tseg, SegError, Segment};
use crate::tcp::{self, Conn, State as TcpState};
use crate::timer::{Kind, Timers};
use crate::wire::{self, Arp, ArpError, ETHER_HEADER, Ether, IP_HEADER, Icmp, IcmpError, IpError, IpHeader, Udp, UdpError};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec::Vec;
use opos_crypto::rng::Generator;

/// Where frames go out.
pub trait Driver {
    /// Sends a frame of `len` bytes (14 to 1514) on the Ethernet interface
    /// with index `iface`; `fill` writes it. False if it was not sent (the
    /// ring is full, the link is down).
    fn transmit(&mut self, iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool;

    /// [`transmit`](Self::transmit) of a frame whose TCP or UDP checksum is
    /// left to finish: the ones'-complement sum of the frame from byte
    /// `start` to its end, written at `start + offset`, where the frame
    /// holds the pseudo-header's sum beforehand (what checksum offload in
    /// Intel's and virtio's devices does). The default finishes it here.
    fn transmit_l4(&mut self, iface: u32, len: usize, start: usize, offset: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        self.transmit(iface, len, &mut |b| {
            fill(b);
            finish_l4(b, start, offset);
        })
    }
}

/// Finishes a checksum left to the device (see [`Driver::transmit_l4`]) in
/// software.
pub fn finish_l4(frame: &mut [u8], start: usize, offset: usize) {
    if start + offset + 2 <= frame.len() {
        let c = wire::finish(wire::sum(&frame[start..], 0));
        frame[start + offset..start + offset + 2].copy_from_slice(&c.to_be_bytes());
    }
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
/// Most sockets [`Stack::take_ready`] lists.
pub const READY_MAX: usize = 1024;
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
    /// A new UDP socket's receive buffer ([`Stack::udp_set_rcvbuf`]), and
    /// the bytes an echo socket keeps.
    pub udp_rcvbuf: usize,
    /// Sockets of all kinds.
    pub max_sockets: usize,
    /// Loopback datagrams handled per poll.
    pub loopback_budget: usize,
    /// Path MTUs learned from ICMP (RFC 1191): the smallest taken (RFC
    /// 5927's caution; below it the message is ignored), how long one is
    /// kept before the interface's MTU is tried again, and how many
    /// destinations are remembered.
    pub pmtu_min: u32,
    pub pmtu_age_us: u64,
    pub pmtu_entries: usize,
    /// IPv6: duplicate address detection's solicitations (Windows's "DAD
    /// transmits" is 3), the retransmission interval of solicitations
    /// (RFC 4861's RetransTimer), router solicitations and their interval
    /// (RFC 4861 10), the most random delay before the first of each,
    /// MLD's unsolicited reports (its robustness) and their interval, the
    /// smallest path MTU taken (RFC 8201: the minimum MTU).
    pub dad_transmits: u8,
    pub nd_retrans_us: u64,
    pub router_solicits: u8,
    pub router_solicit_interval_us: u64,
    pub max_start_delay_us: u64,
    pub mld_robustness: u8,
    pub mld_interval_us: u64,
    pub pmtu6_min: u32,
    pub dhcp: dhcp::Timing,
    pub tcp: tcp::Timing,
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
            pmtu_min: 576,
            pmtu_age_us: 600_000_000,
            pmtu_entries: 256,
            dad_transmits: 3,
            nd_retrans_us: 1_000_000,
            router_solicits: 3,
            router_solicit_interval_us: 4_000_000,
            max_start_delay_us: 1_000_000,
            mld_robustness: 2,
            mld_interval_us: 1_000_000,
            pmtu6_min: 1280,
            dhcp: dhcp::Timing::default(),
            tcp: tcp::Timing::default(),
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
    TcpShort,
    TcpOffset,
    TcpChecksum,
    TcpBadOption,
    TcpBadPort,
    /// TCP to a broadcast address.
    TcpBroadcast,
    /// For no connection or listener (answered with a RST).
    TcpNoSocket,
    /// A SYN for a listener whose backlog is full (answered with a RST).
    TcpBacklogFull,
    /// A half-open connection dropped for a newer one (the limit).
    TcpHalfOpenDropped,
    /// No socket left for a new connection.
    TcpNoMemory,
    Ip6Short,
    Ip6Version,
    /// A payload length beyond the packet, or a jumbogram.
    Ip6Length,
    /// A source no host may have on a link (multicast, loopback,
    /// IPv4-mapped).
    Ip6MartianSource,
    Ip6NotForUs,
    /// For a tentative address of ours (RFC 4862 5.4: only neighbour
    /// discovery may use it).
    Ip6Tentative,
    /// An extension header beyond the packet, or too many.
    Ip6Chain,
    /// Answered with a parameter problem (a bad header field, an unknown
    /// next header or option, an incomplete first fragment).
    Ip6Problem,
    /// An unknown option whose high bits say to drop silently.
    Ip6Option,
    Icmp6Short,
    Icmp6Checksum,
    /// A neighbour discovery or MLD message that fails RFC 4861's or RFC
    /// 3810's checks (hop limit, code, length, options, addresses).
    NdInvalid,
    /// A redirect not from the router in use for its destination.
    NdRedirectRefused,
    /// Held for neighbour discovery's answer that never came, or pushed
    /// out of the hold.
    NdUnresolved,
    NdHoldFull,
    /// A UDP datagram without a checksum (RFC 8200 8.1 requires one).
    Udp6NoChecksum,
}

pub const DROP_KINDS: usize = Drop::Udp6NoChecksum as usize + 1;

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
    pub ip6_in: u64,
    pub ip6_delivered: u64,
    pub ip6_out: u64,
    pub fragments6_in: u64,
    pub reassembled6: u64,
    pub fragments6_out: u64,
    pub icmp6_in: u64,
    pub icmp6_out: u64,
    pub icmp6_errors_out: u64,
    pub solicits_out: u64,
    pub adverts_out: u64,
    pub router_solicits_out: u64,
    pub router_adverts_in: u64,
    pub redirects_in: u64,
    pub mld_reports_out: u64,
    pub dad_conflicts: u64,
    pub tcp: tcp::Stats,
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
            ip6_in: 0,
            ip6_delivered: 0,
            ip6_out: 0,
            fragments6_in: 0,
            reassembled6: 0,
            fragments6_out: 0,
            icmp6_in: 0,
            icmp6_out: 0,
            icmp6_errors_out: 0,
            solicits_out: 0,
            adverts_out: 0,
            router_solicits_out: 0,
            router_adverts_in: 0,
            redirects_in: 0,
            mld_reports_out: 0,
            dad_conflicts: 0,
            tcp: tcp::Stats::default(),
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
    /// The offset of a TCP checksum left to finish (see
    /// [`Driver::transmit_l4`]).
    l4: Option<usize>,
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
    /// IPv6 on this interface.
    pub v6: v6::V6,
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
    /// An IPv6 address passed duplicate address detection.
    Address6Ready { iface: u32, addr: Ipv6 },
    /// Another host has an IPv6 address we tried (or holds one we use:
    /// `in_use`).
    Duplicate6 { iface: u32, addr: Ipv6, in_use: bool },
    /// An IPv6 address's valid lifetime ran out, or its link went down.
    Address6Gone { iface: u32, addr: Ipv6 },
    /// The DNS servers router advertisements gave the interface changed
    /// (RFC 8106).
    Dns6 { iface: u32, servers: Vec<Ipv6> },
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
    ConnectionReset { from: IpAddr },
    /// Another ICMP error about an earlier datagram (ICMPv6's types and
    /// codes when `from` is an IPv6 address).
    Unreachable { from: IpAddr, kind: u8, code: u8 },
    /// TCP: the peer answered the SYN with a RST (WSAECONNREFUSED).
    Refused,
    /// TCP: the peer reset the connection (WSAECONNRESET).
    Reset,
    /// TCP: SYNs, data or keep-alives went unanswered (WSAETIMEDOUT).
    TimedOut,
    /// TCP: this side ended the connection with a RST.
    Aborted,
    /// TCP: not connected (yet, or any more).
    NotConnected,
    /// TCP: already connected, or connecting.
    IsConnected,
    /// TCP: the write side was shut down.
    Shutdown,
}

/// A socket's handle: a slot and its generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SocketId {
    slot: u32,
    generation: u32,
}

impl SocketId {
    /// Whether `now` is this socket's id now: the same, or the one a
    /// connection has after its program closed it (`tcp_close` gives it
    /// the next generation while it finishes). A socket made later in the
    /// slot has a later generation still.
    pub fn is_or_closed(self, now: SocketId) -> bool {
        now == self || now == self.closed()
    }

    /// The id a connection has once its program closed it.
    pub fn closed(self) -> SocketId {
        SocketId { slot: self.slot, generation: self.generation.wrapping_add(1) }
    }

    /// The slot: one socket at a time has it, and a socket made in it
    /// later has a later generation.
    pub fn slot(self) -> u32 {
        self.slot
    }
}

/// A received UDP datagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Datagram {
    pub from: IpAddr,
    pub port: u16,
    /// The address it was sent to (one of ours, or a broadcast).
    pub to: IpAddr,
    pub iface: u32,
    pub data: Vec<u8>,
}

/// What an echo socket hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoEvent {
    /// `ttl`: the hop limit, for an IPv6 reply.
    Reply { from: IpAddr, seq: u16, ttl: u8, data: Vec<u8> },
    /// An ICMP error about one of its requests (destination unreachable,
    /// time exceeded, parameter problem), or a request that could not be
    /// sent on (the next hop's address never resolved: host unreachable
    /// from this host). ICMPv6's types and codes for IPv6.
    Error { from: IpAddr, kind: u8, code: u8, seq: u16 },
}

/// Options of an echo request (IcmpSendEcho's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EchoOptions {
    /// The TTL or hop limit (None: the stack's own).
    pub ttl: Option<u8>,
    /// IPv4's "don't fragment".
    pub df: bool,
    /// The source address (None: the route's); it must be one of ours.
    pub src: Option<IpAddr>,
}

/// A socket's address family: IPv4, or IPv6 with or without IPv4 (a
/// dual-stack socket, IPV6_V6ONLY off; Windows has it on by default).
/// A dual-stack socket's IPv4 addresses are IPv4 addresses here: the
/// socket layer shows them as IPv4-mapped ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    V4,
    V6 { only: bool },
}

impl Family {
    /// Whether a socket of this family may use `a`.
    pub fn takes(self, a: IpAddr) -> bool {
        matches!((self, a), (Family::V4, IpAddr::V4(_)) | (Family::V6 { .. }, IpAddr::V6(_)) | (Family::V6 { only: false }, IpAddr::V4(_)))
    }

    /// The address a socket bound to `local` takes datagrams and
    /// connections for: `dst`.
    fn accepts(self, local: IpAddr, dst: IpAddr) -> bool {
        if local.is_unspecified() {
            match local {
                IpAddr::V4(_) => matches!(dst, IpAddr::V4(_)),
                IpAddr::V6(_) => self.takes(dst),
            }
        } else {
            local == dst
        }
    }

    /// Whether two sockets bound to `a` (of family `self`) and `b` (of
    /// `fb`) take some address in common.
    fn overlaps(self, a: IpAddr, fb: Family, b: IpAddr) -> bool {
        match (a.is_unspecified(), b.is_unspecified()) {
            (false, false) => a == b,
            (true, false) => self.accepts(a, b),
            (false, true) => fb.accepts(b, a),
            (true, true) => {
                let all = |f: Family, x: IpAddr| match x {
                    IpAddr::V4(_) => (true, false),
                    IpAddr::V6(_) => (f == Family::V6 { only: false }, true),
                };
                let (a4, a6) = all(self, a);
                let (b4, b6) = all(fb, b);
                (a4 && b4) || (a6 && b6)
            }
        }
    }
}

struct UdpSock {
    family: Family,
    local: Option<SockAddr>,
    remote: Option<SockAddr>,
    broadcast: bool,
    queue: VecDeque<Datagram>,
    /// The bytes in `queue`, and how many datagrams there have none.
    queued: usize,
    empty: usize,
    /// SO_RCVBUF, and the receives that wait for a datagram.
    rcvbuf: usize,
    waiting: usize,
    /// Errors ICMP messages left, each reported once (before any
    /// datagram), as Windows reports one for each message.
    errors: VecDeque<Error>,
    dropped: u64,
    share: Share,
}

impl UdpSock {
    /// The memory the queue takes: each datagram's bytes and its record.
    fn memory(&self) -> usize {
        self.queued + self.queue.len() * DATAGRAM_COST
    }

    /// Whether a datagram of `len` bytes is taken. Windows's rule
    /// (measured by `win/tests/c/sockudp.c`): whole, however large, while
    /// what the socket holds is less than SO_RCVBUF or nothing; what goes
    /// to the receives that wait is not held. An empty datagram counts as
    /// its record, so they cannot queue without end. The memory of what is
    /// held stays within [`udp_memory`] of the buffer, that of everything
    /// queued within the largest buffer's.
    fn takes(&self, len: usize) -> bool {
        let fits = |memory: usize, rcvbuf: usize| memory + DATAGRAM_COST + len <= udp_memory(rcvbuf);
        if !fits(self.memory(), UDP_RCVBUF_MAX) {
            return false;
        }
        if self.queue.len() <= self.waiting {
            return true;
        }
        let (mut held, mut memory) = (self.queued + self.empty * DATAGRAM_COST, self.memory());
        for d in self.queue.iter().take(self.waiting) {
            held -= if d.data.is_empty() { DATAGRAM_COST } else { d.data.len() };
            memory -= d.data.len() + DATAGRAM_COST;
        }
        held < self.rcvbuf && fits(memory, self.rcvbuf)
    }

    fn push(&mut self, d: Datagram) {
        self.queued += d.data.len();
        self.empty += usize::from(d.data.is_empty());
        self.queue.push_back(d);
    }

    fn pop(&mut self) -> Option<Datagram> {
        let d = self.queue.pop_front()?;
        self.uncount(&d);
        Some(d)
    }

    /// Takes `d`, no longer in the queue, out of the counts.
    fn uncount(&mut self, d: &Datagram) {
        self.queued -= d.data.len();
        self.empty -= usize::from(d.data.is_empty());
    }

    /// Drops the newest datagrams the socket would not take now; how many.
    fn drop_excess(&mut self) -> u64 {
        let mut lost = 0;
        while let Some(d) = self.queue.pop_back() {
            self.uncount(&d);
            if self.takes(d.data.len()) {
                self.push(d);
                break;
            }
            lost += 1;
        }
        self.dropped += lost;
        lost
    }
}

/// The largest receive buffer a UDP socket gets, whatever is asked for.
pub const UDP_RCVBUF_MAX: usize = 4 << 20;

/// The most memory the datagrams of a UDP socket with this receive buffer
/// take: the buffer, as much again for the records, and room for one more
/// datagram of the largest size (65,507 bytes; the last one taken may
/// start just below the limit). Windows counts the bytes alone, however
/// small the datagrams; here a full buffer of ones smaller than their
/// records ([`DATAGRAM_COST`]) may hold fewer than there.
pub const fn udp_memory(rcvbuf: usize) -> usize {
    const ROOM: usize = 68 << 10;
    ROOM + 2 * if rcvbuf < UDP_RCVBUF_MAX { rcvbuf } else { UDP_RCVBUF_MAX }
}

/// Most ICMP errors a UDP socket keeps for its next receives.
pub const UDP_ERRORS: usize = 16;

/// What a queued datagram costs a UDP socket's receive buffer besides its
/// data (about what its record takes).
pub const DATAGRAM_COST: usize = 64;

/// How a socket shares its address and port with others bound to them
/// (Windows's SO_REUSEADDR and SO_EXCLUSIVEADDRUSE): a second socket may
/// bind to an address and port in use only if both have `reuse`; if the
/// second has `reuse` and the first does not, it is refused with
/// [`Error::Access`], otherwise with [`Error::AddrInUse`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub reuse: bool,
    pub exclusive: bool,
}

impl Share {
    /// Why a socket with `self` may not bind where one with `first` is.
    fn conflict(self, first: Share) -> Option<Error> {
        match (self.reuse, first.reuse) {
            (true, true) => None,
            (true, false) => Some(Error::Access),
            _ => Some(Error::AddrInUse),
        }
    }
}

struct EchoSock {
    ident: u16,
    events: VecDeque<EchoEvent>,
}

/// A listener's queues.
struct Listener {
    backlog: usize,
    /// Established connections not yet accepted.
    queue: VecDeque<SocketId>,
    /// Its half-open connections.
    pending: usize,
}

enum TcpKind {
    /// Opened (and perhaps bound), neither connecting nor listening.
    Fresh,
    Listen(Listener),
    /// A connection; `parent` is the listener of one not yet accepted,
    /// `queued` once it is in that listener's queue.
    Conn { conn: Conn, parent: Option<SocketId>, queued: bool },
}

struct TcpSock {
    family: Family,
    /// The address and port bound (or the connection's).
    local: Option<SockAddr>,
    share: Share,
    kind: TcpKind,
    nodelay: bool,
    keepalive: bool,
    rcvbuf: usize,
    sndbuf: usize,
    /// SO_RCVBUF or SO_SNDBUF was set: the buffers do not grow.
    fixed: bool,
    /// Closed by [`Stack::close`], which has no driver to send with: the
    /// next poll does it.
    close_pending: bool,
}

enum Sock {
    Udp(UdpSock),
    Echo(EchoSock),
    Tcp(Box<TcpSock>),
}

struct Slot {
    generation: u32,
    sock: Option<Sock>,
}

/// A summary of one socket, for listings.
#[derive(Clone, Debug)]
pub struct SocketInfo {
    pub udp: bool,
    pub local: Option<SockAddr>,
    pub remote: Option<SockAddr>,
    pub queued: usize,
    pub dropped: u64,
}

/// A TCP socket, for listings (as `netstat` shows them).
#[derive(Clone, Debug)]
pub struct TcpInfo {
    pub id: SocketId,
    pub family: Family,
    pub local: Option<SockAddr>,
    pub remote: Option<SockAddr>,
    pub state: TcpState,
    /// Closed by its owner, finishing on its own.
    pub orphan: bool,
    pub unread: usize,
    pub unsent: usize,
    /// Out-of-order data kept: bytes and separate ranges.
    pub out_of_order: usize,
    pub ooo_ranges: usize,
    pub accept_queue: usize,
    pub mss: u32,
    pub cwnd: u32,
    pub ssthresh: u32,
    /// The controller's name and where it is (slow start, recovery...).
    pub congestion: &'static str,
    pub phase: &'static str,
    pub snd_wnd: u32,
    pub rcv_wnd: u32,
    /// The buffers' sizes now (auto-tuning grows them).
    pub rcvbuf: usize,
    pub sndbuf: usize,
    /// Window shifts (ours, theirs), SACK and timestamps, as agreed.
    pub wscale: Option<(u8, u8)>,
    pub sack: bool,
    pub timestamps: bool,
    pub srtt_us: Option<u64>,
    pub rto_us: u64,
    pub retransmitted: u64,
    pub error: Option<Error>,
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
    reasm6: crate::frag6::Reassembly,
    timers: Timers,
    loopback: VecDeque<Vec<u8>>,
    loopback_bytes: usize,
    sockets: Vec<Slot>,
    /// Empty slots, to reuse without a search.
    free: Vec<u32>,
    /// Bound UDP and TCP sockets by local port (a TCP listener's
    /// connections too), so binding and demultiplexing look at one port's
    /// sockets rather than all of them.
    udp_ports: BTreeMap<u16, BTreeSet<u32>>,
    tcp_ports: BTreeMap<u16, BTreeSet<u32>>,
    events: VecDeque<Event>,
    ip_id: u16,
    readable: bool,
    /// Sockets whose state changed (something to read or accept, room to
    /// send, connected, closed, an error), for whoever waits on them; at
    /// most [`READY_MAX`], beyond which `ready_overflow` says that any
    /// socket may have changed.
    ready: Vec<SocketId>,
    ready_overflow: bool,
    /// RFC 6528's secret for initial sequence numbers.
    tcp_secret: [u8; 32],
    challenge: tcp::GlobalLimiter,
    /// Connections by (local, remote), listeners by local address.
    tcp_conns: BTreeMap<(SockAddr, SockAddr), u32>,
    tcp_listeners: BTreeMap<SockAddr, u32>,
    /// Half-open connections of listeners, oldest first (stale entries
    /// are skipped).
    half_open: VecDeque<SocketId>,
    /// Buffer growth auto-tuning has given connections (bytes).
    tcp_tuned: u64,
    /// Path MTUs by destination: (MTU, when learned).
    pmtu: BTreeMap<IpAddr, (u32, u64)>,
    /// The time of the last call that carried one (for choices made
    /// without it, such as whether an address is deprecated).
    now_hint: u64,
    pub stats: Stats,
}

impl Stack {
    /// A stack with the loopback interface (127.0.0.1/8), its generator
    /// seeded with `seed` (the kernel's random numbers; a fixed seed on
    /// the host makes every run the same).
    pub fn new(seed: [u8; 32], timing: Timing) -> Stack {
        let mut rng = Generator::new(&seed);
        let ip_id = rng.next_u32() as u16;
        let mut tcp_secret = [0u8; 32];
        rng.fill(&mut tcp_secret);
        let mut challenge_key = [0u8; 32];
        rng.fill(&mut challenge_key);
        let mut s = Stack {
            timing,
            rng,
            ifaces: Vec::new(),
            routes: Vec::new(),
            reasm: Reassembly::default(),
            reasm6: Default::default(),
            timers: Timers::default(),
            loopback: VecDeque::new(),
            loopback_bytes: 0,
            sockets: Vec::new(),
            free: Vec::new(),
            udp_ports: BTreeMap::new(),
            tcp_ports: BTreeMap::new(),
            events: VecDeque::new(),
            ip_id,
            readable: false,
            ready: Vec::new(),
            ready_overflow: false,
            tcp_secret,
            challenge: tcp::GlobalLimiter::new(challenge_key),
            tcp_conns: BTreeMap::new(),
            tcp_listeners: BTreeMap::new(),
            tcp_tuned: 0,
            pmtu: BTreeMap::new(),
            now_hint: 0,
            half_open: VecDeque::new(),
            stats: Stats::default(),
        };
        let mut lo = s.new_iface(LOOPBACK, IfKind::Loopback, [0; 6], LOOPBACK_MTU, true);
        lo.addrs.push(Address { ip: Ipv4::LOCALHOST, prefix: 8, origin: Origin::Loopback, state: AddrState::Preferred, announce_left: 0, announce_next: 0, last_defended: None });
        s.ifaces.push(lo);
        s.routes.push(Route { dest: Ipv4::new(127, 0, 0, 0), prefix: 8, gateway: None, iface: LOOPBACK, metric: 75, origin: Origin::Loopback, connected: false });
        s.loopback6();
        s
    }

    fn new_iface(&self, index: u32, kind: IfKind, mac: Mac, mtu: usize, up: bool) -> Interface {
        Interface { index, kind, mac, mtu, up, addrs: Vec::new(), gateway: None, arp: Cache::default(), dhcp: None, lease: None, bucket: Bucket { tokens: self.timing.icmp_burst, at: 0 }, v6: v6::V6::new(mtu, self.timing.ttl) }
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

    pub fn reassembly6(&self) -> &crate::frag6::Reassembly {
        &self.reasm6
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

    /// Stops using DHCP on the interface (a static address replaces it):
    /// the client stops, and the lease's address (bound or still being
    /// checked), its routes and the lease go.
    pub fn disable_dhcp(&mut self, now: u64, drv: &mut dyn Driver, index: u32) {
        let Some(i) = self.ifi(index) else { return };
        let Some(mut c) = self.ifaces[i].dhcp.take() else { return };
        let actions = c.stop();
        self.dhcp_actions(now, drv, i, actions);
        let tentative: Vec<Ipv4> = self.ifaces[i].addrs.iter().filter(|a| a.origin == Origin::Dhcp).map(|a| a.ip).collect();
        for ip in tentative {
            self.drop_address(i, ip);
        }
        self.routes.retain(|r| !(r.iface == index && r.origin == Origin::Dhcp));
        self.ifaces[i].lease = None;
    }

    /// Adds an address by hand; it is probed before it is used. `gateway`
    /// becomes the default route through this interface (None keeps the
    /// one an earlier address brought).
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
        if let Some(g) = gateway.filter(|g| g.is_unicast()) {
            self.ifaces[i].gateway = Some(g);
        }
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
            self.link_down6(i);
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
            self.start6(now, drv, i);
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

    /// The sockets whose state changed since the last call (each at most
    /// once), and whether more changed than were listed (then any socket
    /// may have).
    pub fn take_ready(&mut self) -> (Vec<SocketId>, bool) {
        (core::mem::take(&mut self.ready), core::mem::take(&mut self.ready_overflow))
    }

    /// Datagrams waiting on the loopback interface (the next poll
    /// delivers them).
    pub fn loopback_queued(&self) -> usize {
        self.loopback.len()
    }

    /// Whether [`Stack::take_ready`] has anything to give.
    pub fn has_ready(&self) -> bool {
        !self.ready.is_empty() || self.ready_overflow
    }

    /// [`Stack::take_ready`] without allocating: adds to `out` the sockets
    /// it lacks and returns whether more changed than were listed. Both
    /// lists keep their memory.
    pub fn take_ready_into(&mut self, out: &mut Vec<SocketId>) -> bool {
        for id in self.ready.drain(..) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        core::mem::take(&mut self.ready_overflow)
    }

    fn mark_ready(&mut self, id: SocketId) {
        self.readable = true;
        if self.ready.contains(&id) {
            return;
        }
        if self.ready.len() >= READY_MAX {
            self.ready_overflow = true;
        } else {
            self.ready.push(id);
        }
    }

    fn id_of(&self, slot: usize) -> SocketId {
        SocketId { slot: slot as u32, generation: self.sockets.get(slot).map_or(0, |s| s.generation) }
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
                Some(Sock::Tcp(t)) => match &t.kind {
                    TcpKind::Conn { conn, .. } => Some(conn.unread() + conn.unsent() + conn.out_of_order_bytes()),
                    _ => None,
                },
                None => None,
            })
            .sum();
        let held6: usize = self.ifaces.iter().flat_map(|f| f.v6.nd.iter()).flat_map(|(_, e)| e.held.iter()).map(|h| h.len()).sum();
        self.reasm.bytes() + self.reasm6.bytes() + held + held6 + self.loopback_bytes + socks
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
        self.now_hint = now;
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
                Kind::Tcp(slot) => self.tcp_timer(now, drv, slot as usize),
                Kind::Nd(index) => self.nd_timer(now, drv, index),
                Kind::Addr6(index) => self.addr6_timer(now, drv, index),
                Kind::Reassembly6 => self.reassembly6_timer(now, drv),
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
            // Loopback's TCP checksums are never computed (nothing but
            // this stack sees them), so they are not checked either.
            if p.first().is_some_and(|b| b >> 4 == 6) {
                self.ip6_input(now, drv, 0, &p, [0; 6], false, true);
            } else {
                self.ip_input(now, drv, 0, &p, false, true);
            }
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
                                    let ev = EchoEvent::Error { from: IpAddr::V4(h.head.src), kind: wire::ICMP_UNREACHABLE, code: wire::UNREACH_HOST, seq: icmp.seq() };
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
                        self.emit(now, drv, i, BROADCAST_MAC, head, &fill, None);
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
                    // A renewal with a new mask: the prefix and its route.
                    let (ip, prefix) = (lease.addr, lease.prefix);
                    if let Some(a) = self.ifaces[i].addrs.iter_mut().find(|a| a.ip == ip && a.prefix != prefix) {
                        let old = core::mem::replace(&mut a.prefix, prefix);
                        self.routes.retain(|r| !(r.iface == index && r.connected && r.origin == Origin::Dhcp && r.prefix == old && r.dest == ip.network(old)));
                        if prefix < 32 && !self.routes.iter().any(|r| r.iface == index && r.dest == ip.network(prefix) && r.prefix == prefix && r.gateway.is_none()) {
                            self.routes.push(Route { dest: ip.network(prefix), prefix, gateway: None, iface: index, metric: 25, origin: Origin::Dhcp, connected: true });
                        }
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
        // A probe for an address we hold is answered, so the prober finds
        // it taken (RFC 5227 2.1.1).
        if a.spa.is_unspecified() && a.op == wire::ARP_REQUEST && conflicts.is_empty() && self.ifaces[i].addrs.iter().any(|x| x.ip == a.tpa && x.usable()) {
            let mac = self.ifaces[i].mac;
            let reply = Arp { op: wire::ARP_REPLY, sha: mac, spa: a.tpa, tha: a.sha, tpa: Ipv4::UNSPECIFIED };
            self.stats.arp_replies_out += 1;
            self.send_arp(drv, i, a.sha, reply);
            return;
        }
        // Probes, and packets that claim one of our addresses, teach
        // nothing and are not answered otherwise.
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
            self.emit(now, drv, i, a.sha, h.head, &|off, buf| copy_parts(&[&h.payload], off, buf), h.l4);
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
        self.receive_checked(now, drv, index, frame, false);
    }

    /// [`receive`](Self::receive) of a frame whose TCP or UDP checksum the
    /// device has verified (`l4_ok`), so TCP does not sum it again.
    pub fn receive_checked(&mut self, now: u64, drv: &mut dyn Driver, index: u32, frame: &[u8], l4_ok: bool) {
        self.stats.frames_in += 1;
        let Some(i) = self.ifi(index).filter(|&i| self.ifaces[i].kind == IfKind::Ethernet && self.ifaces[i].up) else {
            return self.dropped(Drop::LinkDown);
        };
        let Some(e) = Ether::parse(frame) else { return self.dropped(Drop::EtherShort) };
        let mac = self.ifaces[i].mac;
        let link_broadcast = e.dst == BROADCAST_MAC;
        let link_multicast = !link_broadcast && e.dst[0] & 1 != 0;
        let joined = link_multicast && e.ethertype == crate::ip6::ETHERTYPE_IPV6 && self.ifaces[i].v6.listens(e.dst);
        if e.dst != mac && !link_broadcast && !joined {
            return self.dropped(Drop::EtherNotForUs);
        }
        if e.src == mac {
            return self.dropped(Drop::EtherOwnSource);
        }
        match e.ethertype {
            wire::ETHERTYPE_ARP => self.arp_input(now, drv, i, e.payload),
            wire::ETHERTYPE_IPV4 => self.ip_input(now, drv, i, e.payload, link_broadcast, l4_ok),
            crate::ip6::ETHERTYPE_IPV6 if self.ifaces[i].v6.enabled => self.ip6_input(now, drv, i, e.payload, e.src, link_broadcast || link_multicast, l4_ok),
            _ => self.dropped(Drop::EtherUnknownType),
        }
    }

    fn ip_input(&mut self, now: u64, drv: &mut dyn Driver, i: usize, packet: &[u8], link_broadcast: bool, l4_ok: bool) {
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
                    self.deliver(now, drv, i, &hh, &hb, &data, link_broadcast, scope, false);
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
        self.deliver(now, drv, i, &h, header, payload, link_broadcast, scope, l4_ok);
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver(&mut self, now: u64, drv: &mut dyn Driver, i: usize, h: &IpHeader, header: &[u8], payload: &[u8], link_broadcast: bool, scope: Scope, l4_ok: bool) {
        match h.protocol {
            wire::PROTO_UDP => self.udp_input(now, drv, i, h, header, payload, link_broadcast, scope),
            tseg::PROTO_TCP => self.tcp_input(now, drv, IpAddr::V4(h.src), IpAddr::V4(h.dst), payload, scope == Scope::Local, l4_ok),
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
                let ev = EchoEvent::Reply { from: IpAddr::V4(h.src), seq: m.seq(), ttl: h.ttl, data: m.data.to_vec() };
                if !self.echo_event(m.ident(), ev) {
                    self.dropped(Drop::IcmpUnmatched);
                }
            }
            wire::ICMP_UNREACHABLE | wire::ICMP_TIME_EXCEEDED | wire::ICMP_PARAMETER_PROBLEM => {
                if !self.icmp_error_input(now, drv, h.src, m.kind, m.code, m.rest, m.data) {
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
    #[allow(clippy::too_many_arguments)]
    fn icmp_error_input(&mut self, now: u64, drv: &mut dyn Driver, from: Ipv4, kind: u8, code: u8, rest: [u8; 4], quote: &[u8]) -> bool {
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
                let from = IpAddr::V4(from);
                let err = if kind == wire::ICMP_UNREACHABLE && code == wire::UNREACH_PORT { Error::ConnectionReset { from } } else { Error::Unreachable { from, kind, code } };
                self.udp_error(IpAddr::V4(src), sport, IpAddr::V4(dst), dport, err)
            }
            tseg::PROTO_TCP => {
                let (sport, dport) = (u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]));
                let seq = u32::from_be_bytes([t[4], t[5], t[6], t[7]]);
                let key = (SockAddr::v4(src, sport), SockAddr::v4(dst, dport));
                let Some(&slot) = self.tcp_conns.get(&key) else { return false };
                if kind == wire::ICMP_UNREACHABLE && code == wire::UNREACH_FRAG_NEEDED {
                    let total = usize::from(u16::from_be_bytes([quote[2], quote[3]]));
                    let df = quote[6] & 0x40 != 0;
                    let mtu = u32::from(u16::from_be_bytes([rest[2], rest[3]]));
                    return self.pmtu_input(now, drv, slot as usize, IpAddr::V4(dst), seq, mtu, total, df);
                }
                // Protocol and port unreachable are hard errors (RFC 1122
                // 4.2.3.9).
                let hard = kind == wire::ICMP_UNREACHABLE && (code == wire::UNREACH_PROTOCOL || code == wire::UNREACH_PORT);
                let err = Error::Unreachable { from: IpAddr::V4(from), kind, code };
                self.with_conn(now, drv, slot as usize, |c, _| c.icmp_error(seq, err, hard)).unwrap_or(false)
            }
            wire::PROTO_ICMP if t[0] == wire::ICMP_ECHO_REQUEST => {
                let (ident, seq) = (u16::from_be_bytes([t[4], t[5]]), u16::from_be_bytes([t[6], t[7]]));
                self.echo_event(ident, EchoEvent::Error { from: IpAddr::V4(from), kind, code, seq })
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
        let index = self.ifaces[i].index;
        if !self.udp_deliver(i, index, IpAddr::V4(h.src), u.src_port, IpAddr::V4(h.dst), u.dst_port, u.data, scope == Scope::Broadcast) {
            self.dropped(Drop::UdpNoPort);
            if scope == Scope::Local {
                let whole = [header, payload].concat();
                self.icmp_error(now, drv, i, wire::ICMP_UNREACHABLE, wire::UNREACH_PORT, [0; 4], &whole, link_broadcast);
            }
        }
    }

    /// Queues a datagram on the most specific socket bound to `dport`:
    /// connected to the sender, then bound to `dst`, then bound to the
    /// unspecified address (of `dst`'s family, or a dual-stack socket's
    /// [::]). False when there is none.
    #[allow(clippy::too_many_arguments)]
    fn udp_deliver(&mut self, i: usize, index: u32, src: IpAddr, sport: u16, dst: IpAddr, dport: u16, data: &[u8], broadcast: bool) -> bool {
        let mut best: Option<(usize, u8)> = None;
        for (k, sock) in self.udp_on(dport) {
            let Some(l) = sock.local else { continue };
            let addr_ok = sock.family.accepts(l.addr, dst) || (broadcast && l.addr.v4().is_some_and(|a| self.ifaces[i].is_local(a)));
            if !addr_ok {
                continue;
            }
            let score = match sock.remote {
                Some(r) if r == (SockAddr { addr: src, port: sport }) => 3,
                Some(_) => continue,
                None if !l.addr.is_unspecified() => 2,
                None => 1,
            };
            if best.is_none_or(|(_, b)| score > b) {
                best = Some((k, score));
            }
        }
        let Some((k, _)) = best else { return false };
        if let Some(Sock::Udp(sock)) = &mut self.sockets[k].sock {
            if !sock.takes(data.len()) {
                sock.dropped += 1;
                self.stats.drops[Drop::UdpBufferFull as usize] += 1;
                return true;
            }
            sock.push(Datagram { from: src, port: sport, to: dst, iface: index, data: data.to_vec() });
            let id = self.id_of(k);
            self.mark_ready(id);
            if src.is_v6() {
                self.stats.ip6_delivered += 1;
            } else {
                self.stats.ip_delivered += 1;
            }
        }
        true
    }

    /// The UDP socket that may have sent a datagram from `src`:`sport` to
    /// `dst`:`dport`.
    fn udp_sender_slot(&self, src: IpAddr, sport: u16, dst: IpAddr, dport: u16) -> Option<usize> {
        self.udp_on(sport).find(|(_, u)| u.local.is_some_and(|l| u.family.accepts(l.addr, src)) && u.remote.is_none_or(|r| r == SockAddr { addr: dst, port: dport })).map(|(k, _)| k)
    }

    /// A UDP socket of ours may have sent that datagram.
    pub(crate) fn udp_sender(&self, src: IpAddr, sport: u16, dst: IpAddr, dport: u16) -> bool {
        self.udp_sender_slot(src, sport, dst, dport).is_some()
    }

    /// An echo socket of `ident` is open.
    pub(crate) fn echo_socket(&self, ident: u16) -> bool {
        self.sockets.iter().any(|s| matches!(&s.sock, Some(Sock::Echo(e)) if e.ident == ident))
    }

    /// An ICMP or ICMPv6 error (`err`) about a UDP datagram we sent from
    /// `src`:`sport` to `dst`:`dport`: kept for the socket that sent it.
    fn udp_error(&mut self, src: IpAddr, sport: u16, dst: IpAddr, dport: u16, err: Error) -> bool {
        let found = self.udp_sender_slot(src, sport, dst, dport);
        let Some(k) = found else { return false };
        if let Some(Sock::Udp(u)) = &mut self.sockets[k].sock {
            if u.errors.len() >= UDP_ERRORS {
                u.errors.pop_front();
            }
            u.errors.push_back(err);
        }
        let id = self.id_of(k);
        self.mark_ready(id);
        true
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
        if link_broadcast || h.dst.is_broadcast() || h.dst.is_multicast() || self.ifaces[i].is_subnet_broadcast(h.dst) || h.frag_offset != 0 || self.ifaces[i].is_subnet_broadcast(h.src) || !h.src.is_unicast() && !(h.src.is_loopback() && self.ifaces[i].kind == IfKind::Loopback) {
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
        if dst.is_broadcast() || dst.is_multicast() {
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
        self.send_l4(now, drv, from, dst, proto, df, len, fill, None)
    }

    /// [`send`](Self::send) of a payload whose TCP checksum, at offset
    /// `l4` in it, holds only the pseudo-header's sum: the device (or
    /// [`Driver::transmit_l4`]'s default) finishes it; on loopback it is
    /// never needed.
    #[allow(clippy::too_many_arguments)]
    fn send_l4(&mut self, now: u64, drv: &mut dyn Driver, from: Option<Ipv4>, dst: Ipv4, proto: u8, df: bool, len: usize, fill: Fill, l4: Option<usize>) -> Result<(), Error> {
        self.send_ttl(now, drv, from, dst, proto, df, len, fill, l4, self.timing.ttl)
    }

    /// [`send_l4`](Self::send_l4) with the TTL given.
    #[allow(clippy::too_many_arguments)]
    fn send_ttl(&mut self, now: u64, drv: &mut dyn Driver, from: Option<Ipv4>, dst: Ipv4, proto: u8, df: bool, len: usize, fill: Fill, l4: Option<usize>, ttl: u8) -> Result<(), Error> {
        let (i, hop, src) = match self.route(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        let mut head = IpHeader::new(src, dst, proto, ttl, len);
        head.df = df;
        self.send_on(now, drv, i, hop, head, fill, l4)
    }

    /// Sends on interface `i` towards `hop`, resolving its MAC.
    #[allow(clippy::too_many_arguments)]
    fn send_on(&mut self, now: u64, drv: &mut dyn Driver, i: usize, hop: Ipv4, mut head: IpHeader, fill: Fill, l4: Option<usize>) -> Result<(), Error> {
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
            self.emit(now, drv, i, BROADCAST_MAC, head, fill, l4);
            return Ok(());
        }
        if hop.is_multicast() {
            // The group's MAC: 01:00:5e and its low 23 bits (RFC 1112 6.4).
            let g = hop.0;
            self.emit(now, drv, i, [0x01, 0x00, 0x5e, g[1] & 0x7F, g[2], g[3]], head, fill, l4);
            return Ok(());
        }
        let retry = now + self.timing.arp_retry_us;
        let index = f.index;
        match self.ifaces[i].arp.resolve(now, hop, retry) {
            Resolve::Known(mac) => self.emit(now, drv, i, mac, head, fill, l4),
            Resolve::KnownProbe(mac) => {
                self.emit(now, drv, i, mac, head, fill, l4);
                self.send_arp_request(drv, i, hop, Some(mac));
                self.timers.arm(Kind::Arp(index), retry);
            }
            r @ (Resolve::Pending | Resolve::Start) => {
                let start = matches!(r, Resolve::Start);
                let held = Held { head, payload: materialize(payload_len, fill), l4 };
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
    #[allow(clippy::too_many_arguments)]
    fn emit(&mut self, _now: u64, drv: &mut dyn Driver, i: usize, mac: Mac, head: IpHeader, fill: Fill, l4: Option<usize>) {
        let f = &self.ifaces[i];
        let (index, src_mac, mtu) = (f.index, f.mac, f.mtu);
        let payload_len = head.total_len - IP_HEADER;
        if let Some(off) = l4 {
            // A checksum for the device to finish: never in fragments.
            if head.total_len > mtu {
                self.stats.drops[Drop::TooBigDf as usize] += 1;
                return;
            }
            let ok = drv.transmit_l4(index, ETHER_HEADER + head.total_len, ETHER_HEADER + IP_HEADER, off, &mut |b| {
                wire::write_ether(b, mac, src_mac, wire::ETHERTYPE_IPV4);
                head.write(&mut b[ETHER_HEADER..]);
                fill(0, &mut b[ETHER_HEADER + IP_HEADER..ETHER_HEADER + IP_HEADER + payload_len]);
            });
            if ok {
                self.stats.frames_out += 1;
            } else {
                self.stats.drops[Drop::TxRefused as usize] += 1;
            }
            return;
        }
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
        while let Some(k) = self.free.pop() {
            let k = k as usize;
            let Some(s) = self.sockets.get_mut(k).filter(|s| s.sock.is_none()) else { continue };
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
            _ => Err(Error::BadSocket),
        }
    }

    /// Closes a socket. A TCP socket's connection closes gracefully on its
    /// own afterwards (the next poll starts it; [`tcp_close`](Self::tcp_close)
    /// does it at once).
    pub fn close(&mut self, id: SocketId) {
        let Some(s) = self.sockets.get_mut(id.slot as usize).filter(|s| s.generation == id.generation) else { return };
        match &mut s.sock {
            Some(Sock::Tcp(t)) => {
                t.close_pending = true;
                s.generation = s.generation.wrapping_add(1);
                self.timers.arm(Kind::Tcp(id.slot), 0);
            }
            other => {
                let port = match other {
                    Some(Sock::Udp(u)) => u.local.map(|l| l.port),
                    _ => None,
                };
                s.sock = None;
                self.free.push(id.slot);
                if let Some(p) = port {
                    self.port_index(false, p, id.slot, false);
                }
            }
        }
    }

    pub fn sockets(&self) -> Vec<SocketInfo> {
        self.sockets
            .iter()
            .filter_map(|s| match &s.sock {
                Some(Sock::Udp(u)) => Some(SocketInfo { udp: true, local: u.local, remote: u.remote, queued: u.queued, dropped: u.dropped }),
                Some(Sock::Echo(e)) => Some(SocketInfo { udp: false, local: None, remote: None, queued: e.events.len(), dropped: u64::from(e.ident) }),
                Some(Sock::Tcp(_)) | None => None,
            })
            .collect()
    }

    /// Every bound UDP socket: its id, family and address (netstat,
    /// GetExtendedUdpTable).
    pub fn udp_bound(&self) -> Vec<(SocketId, Family, SockAddr)> {
        self.sockets
            .iter()
            .enumerate()
            .filter_map(|(k, s)| match &s.sock {
                Some(Sock::Udp(u)) => u.local.map(|l| (SocketId { slot: k as u32, generation: s.generation }, u.family, l)),
                _ => None,
            })
            .collect()
    }

    /// An IPv4 UDP socket.
    pub fn udp_open(&mut self) -> Result<SocketId, Error> {
        self.udp_open_in(Family::V4)
    }

    /// A UDP socket of `family`.
    pub fn udp_open_in(&mut self, family: Family) -> Result<SocketId, Error> {
        let rcvbuf = self.timing.udp_rcvbuf;
        self.new_socket(Sock::Udp(UdpSock { family, local: None, remote: None, broadcast: false, queue: VecDeque::new(), queued: 0, empty: 0, rcvbuf, waiting: 0, errors: VecDeque::new(), dropped: 0, share: Share::default() }))
    }

    /// IPV6_V6ONLY of an IPv6 socket that is not bound yet (UDP or TCP).
    pub fn set_v6only(&mut self, id: SocketId, only: bool) -> Result<(), Error> {
        let (family, bound) = match self.slot(id)? {
            Sock::Udp(u) => (&mut u.family, u.local.is_some()),
            Sock::Tcp(t) => (&mut t.family, t.local.is_some() || !matches!(t.kind, TcpKind::Fresh)),
            Sock::Echo(_) => return Err(Error::BadSocket),
        };
        if *family == Family::V4 || bound {
            return Err(Error::Invalid);
        }
        *family = Family::V6 { only };
        Ok(())
    }

    /// A socket's family.
    pub fn family(&mut self, id: SocketId) -> Result<Family, Error> {
        match self.slot(id)? {
            Sock::Udp(u) => Ok(u.family),
            Sock::Tcp(t) => Ok(t.family),
            Sock::Echo(_) => Err(Error::BadSocket),
        }
    }

    /// Whether `a` is one of this host's addresses a socket may bind to
    /// (usable, on an interface; or the unspecified address).
    pub fn is_bindable(&self, a: IpAddr) -> bool {
        match a {
            IpAddr::V4(v) => v.is_unspecified() || self.ifaces.iter().any(|f| f.is_local(v)),
            IpAddr::V6(v) => v.is_unspecified() || self.ifaces.iter().any(|f| f.v6.is_local(v)),
        }
    }

    fn port_index(&mut self, tcp: bool, port: u16, slot: u32, add: bool) {
        let map = if tcp { &mut self.tcp_ports } else { &mut self.udp_ports };
        if add {
            map.entry(port).or_default().insert(slot);
        } else if let Some(set) = map.get_mut(&port) {
            set.remove(&slot);
            if set.is_empty() {
                map.remove(&port);
            }
        }
    }

    /// The UDP sockets bound to `port`.
    fn udp_on(&self, port: u16) -> impl Iterator<Item = (usize, &UdpSock)> {
        self.udp_ports.get(&port).into_iter().flatten().filter_map(|&k| match &self.sockets.get(k as usize)?.sock {
            Some(Sock::Udp(u)) => Some((k as usize, u)),
            _ => None,
        })
    }

    fn port_taken(&self, family: Family, addr: IpAddr, port: u16) -> bool {
        self.udp_on(port).any(|(_, u)| u.local.is_some_and(|l| family.overlaps(addr, u.family, l.addr)))
    }

    /// Why a UDP socket sharing as `share` may not bind to `addr` and
    /// `port` (None: it may).
    fn udp_conflict(&self, me: SocketId, family: Family, addr: IpAddr, port: u16, share: Share) -> Option<Error> {
        self.udp_on(port).filter(|(k, _)| *k != me.slot as usize).find_map(|(_, u)| match u.local {
            Some(l) if family.overlaps(addr, u.family, l.addr) => share.conflict(u.share),
            _ => None,
        })
    }

    /// SO_REUSEADDR and SO_EXCLUSIVEADDRUSE of a UDP or TCP socket, before
    /// it binds.
    pub fn set_share(&mut self, id: SocketId, share: Share) -> Result<(), Error> {
        match self.slot(id)? {
            Sock::Udp(u) => u.share = share,
            Sock::Tcp(t) => t.share = share,
            Sock::Echo(_) => return Err(Error::BadSocket),
        }
        Ok(())
    }

    /// A port from the dynamic range at random (RFC 6056's first
    /// algorithm) that `free` accepts.
    fn ephemeral(&mut self, free: impl Fn(&Stack, u16) -> bool) -> Result<u16, Error> {
        let span = u64::from(EPHEMERAL.end() - EPHEMERAL.start()) + 1;
        for _ in 0..span.min(4096) {
            let p = EPHEMERAL.start() + self.rng.below(span) as u16;
            if free(self, p) {
                return Ok(p);
            }
        }
        EPHEMERAL.clone().find(|&p| free(self, p)).ok_or(Error::AddrInUse)
    }

    /// Binds to `local`: an address of ours or the unspecified address of
    /// the socket's family (or 0.0.0.0 on a dual-stack socket), and a port
    /// (0: an ephemeral one); returns what was bound.
    pub fn udp_bind(&mut self, id: SocketId, local: SockAddr) -> Result<SockAddr, Error> {
        let u = self.udp(id)?;
        if u.local.is_some() {
            return Err(Error::Invalid);
        }
        let family = u.family;
        if !family.takes(local.addr) || !self.is_bindable(local.addr) {
            return Err(Error::AddrNotAvailable);
        }
        let port = if local.port == 0 {
            self.ephemeral(|s, p| !s.port_taken(family, local.addr, p))?
        } else {
            let share = self.udp(id)?.share;
            if let Some(e) = self.udp_conflict(id, family, local.addr, local.port, share) {
                return Err(e);
            }
            local.port
        };
        let bound = SockAddr { addr: local.addr, port };
        self.udp(id)?.local = Some(bound);
        self.port_index(false, port, id.slot, true);
        Ok(bound)
    }

    /// The unspecified address a socket of `family` binds to on its own.
    fn any_of(family: Family, toward: IpAddr) -> IpAddr {
        match (family, toward) {
            (Family::V4, _) => IpAddr::UNSPECIFIED_V4,
            // A dual-stack socket sending to IPv4 first is bound to [::],
            // as Windows binds it, and takes both families.
            (Family::V6 { .. }, _) => IpAddr::UNSPECIFIED_V6,
        }
    }

    /// Fixes the peer: only its datagrams are received, and sends without
    /// an address go to it.
    pub fn udp_connect(&mut self, id: SocketId, remote: SockAddr) -> Result<(), Error> {
        if remote.port == 0 || remote.addr.is_unspecified() {
            return Err(Error::Invalid);
        }
        let u = self.udp(id)?;
        let family = u.family;
        if !family.takes(remote.addr) || u.local.is_some_and(|l| !l.addr.is_unspecified() && l.addr.is_v6() != remote.addr.is_v6()) {
            return Err(Error::AddrNotAvailable);
        }
        if u.local.is_none() {
            self.udp_bind(id, SockAddr { addr: Self::any_of(family, remote.addr), port: 0 })?;
        }
        self.udp(id)?.remote = Some(remote);
        Ok(())
    }

    /// Forgets the peer (connect to AF_UNSPEC).
    pub fn udp_disconnect(&mut self, id: SocketId) -> Result<(), Error> {
        self.udp(id)?.remote = None;
        Ok(())
    }

    pub fn udp_remote(&mut self, id: SocketId) -> Result<Option<SockAddr>, Error> {
        Ok(self.udp(id)?.remote)
    }

    /// The next datagram, left where it is (MSG_PEEK), or the error an
    /// ICMP message left (then taken, as a receive takes it).
    pub fn udp_peek(&mut self, id: SocketId) -> Result<Datagram, Error> {
        let u = self.udp(id)?;
        if let Some(e) = u.errors.pop_front() {
            return Err(e);
        }
        u.queue.front().cloned().ok_or(Error::WouldBlock)
    }

    /// Bytes queued in all datagrams (FIONREAD).
    pub fn udp_queued(&mut self, id: SocketId) -> Result<usize, Error> {
        Ok(self.udp(id)?.queued)
    }

    /// SO_RCVBUF of a UDP socket, bound or not: at most [`UDP_RCVBUF_MAX`].
    /// A smaller one drops nothing that is queued (as on Windows).
    pub fn udp_set_rcvbuf(&mut self, id: SocketId, bytes: usize) -> Result<(), Error> {
        self.udp(id)?.rcvbuf = bytes.min(UDP_RCVBUF_MAX);
        Ok(())
    }

    /// How many receives wait for a datagram: the next ones are theirs and
    /// do not count against the receive buffer. When some no longer wait
    /// and left their datagrams (cancelled, or a peek), these count again,
    /// and what the buffer has no room for is dropped: otherwise a program
    /// could keep more than it is charged for.
    pub fn udp_set_waiting(&mut self, id: SocketId, receives: usize) -> Result<(), Error> {
        let u = self.udp(id)?;
        let fewer = receives < u.waiting;
        u.waiting = receives;
        let lost = if fewer { u.drop_excess() } else { 0 };
        self.stats.drops[Drop::UdpBufferFull as usize] += lost;
        Ok(())
    }

    /// The memory the queued datagrams take: at most [`udp_memory`] of the
    /// receive buffer, more only while receives wait for some of them or
    /// what was queued before the buffer was made smaller is left.
    pub fn udp_held(&mut self, id: SocketId) -> Result<usize, Error> {
        Ok(self.udp(id)?.memory())
    }

    pub fn udp_set_broadcast(&mut self, id: SocketId, on: bool) -> Result<(), Error> {
        self.udp(id)?.broadcast = on;
        Ok(())
    }

    pub fn udp_local(&mut self, id: SocketId) -> Result<Option<SockAddr>, Error> {
        Ok(self.udp(id)?.local)
    }

    /// Sends a datagram (binding the socket to an ephemeral port first if
    /// it is not bound).
    pub fn udp_send_to(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, to: SockAddr, data: &[u8]) -> Result<usize, Error> {
        let sock = self.udp(id)?;
        let family = sock.family;
        if !family.takes(to.addr) {
            return Err(Error::AddrNotAvailable);
        }
        if let Some(l) = sock.local {
            if !l.addr.is_unspecified() && l.addr.is_v6() != to.addr.is_v6() {
                return Err(Error::AddrNotAvailable);
            }
        }
        let dst = match to.addr {
            IpAddr::V4(d) => d,
            IpAddr::V6(d) => return self.udp6_send(now, drv, id, d, to.port, data),
        };
        let port = to.port;
        if data.len() > wire::MAX_DATAGRAM - IP_HEADER - wire::UDP_HEADER {
            return Err(Error::MessageSize);
        }
        if dst.is_unspecified() {
            return Err(Error::Invalid);
        }
        let sock = self.udp(id)?;
        if dst.is_broadcast() && !sock.broadcast {
            return Err(Error::Access);
        }
        if sock.local.is_none() {
            self.udp_bind(id, SockAddr { addr: Self::any_of(family, to.addr), port: 0 })?;
        }
        let Some(l) = self.udp(id)?.local else { return Err(Error::Invalid) };
        let lp = l.port;
        let from = l.addr.v4().filter(|a| !a.is_unspecified());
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
        // Multicast stays on the link unless asked (RFC 1112 6.1).
        let ttl = if dst.is_multicast() { 1 } else { self.timing.ttl };
        let head = IpHeader::new(src, dst, wire::PROTO_UDP, ttl, len);
        self.stats.udp_out += 1;
        self.send_on(now, drv, i, hop, head, &|off, buf| copy_parts(&parts, off, buf), None)?;
        Ok(data.len())
    }

    pub fn udp_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, data: &[u8]) -> Result<usize, Error> {
        let to = self.udp(id)?.remote.ok_or(Error::Invalid)?;
        self.udp_send_to(now, drv, id, to, data)
    }

    /// The next datagram, or the error an ICMP message left (reported
    /// once, before any datagram, as Windows does).
    pub fn udp_recv(&mut self, id: SocketId) -> Result<Datagram, Error> {
        let u = self.udp(id)?;
        if let Some(e) = u.errors.pop_front() {
            return Err(e);
        }
        u.pop().ok_or(Error::WouldBlock)
    }

    pub fn udp_readable(&mut self, id: SocketId) -> bool {
        self.udp(id).is_ok_and(|u| !u.errors.is_empty() || !u.queue.is_empty())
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

    /// Keeps an event for the echo socket of `ident`: at most 64, and
    /// within a UDP socket's receive buffer in bytes (the oldest go).
    fn echo_event(&mut self, ident: u16, ev: EchoEvent) -> bool {
        let cost = |ev: &EchoEvent| DATAGRAM_COST + if let EchoEvent::Reply { data, .. } = ev { data.len() } else { 0 };
        let limit = self.timing.udp_rcvbuf;
        for s in self.sockets.iter_mut() {
            if let Some(Sock::Echo(e)) = &mut s.sock {
                if e.ident == ident {
                    if e.events.len() >= 64 {
                        e.events.pop_front();
                    }
                    let mut held = e.events.iter().map(cost).sum::<usize>() + cost(&ev);
                    while held > limit {
                        let Some(old) = e.events.pop_front() else { break };
                        held -= cost(&old);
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
    pub fn echo_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: IpAddr, seq: u16, data: &[u8], df: bool) -> Result<(), Error> {
        self.echo_send_with(now, drv, id, dst, seq, data, EchoOptions { df, ..EchoOptions::default() })
    }

    /// [`echo_send`](Self::echo_send) with IcmpSendEcho's options: the TTL
    /// (hop limit), "don't fragment" (IPv4) and the source address, which
    /// must be one of ours.
    #[allow(clippy::too_many_arguments)]
    pub fn echo_send_with(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, dst: IpAddr, seq: u16, data: &[u8], o: EchoOptions) -> Result<(), Error> {
        if o.ttl == Some(0) {
            return Err(Error::Invalid);
        }
        let dst = match dst {
            IpAddr::V4(d) => d,
            IpAddr::V6(d) => return self.echo6_send(now, drv, id, d, seq, data, o),
        };
        let src = match o.src {
            None => None,
            Some(IpAddr::V4(a)) if a.is_unspecified() => None,
            Some(IpAddr::V4(a)) => {
                if !a.is_loopback() && !self.ifaces.iter().any(|f| f.is_local(a)) {
                    return Err(Error::AddrNotAvailable);
                }
                Some(a)
            }
            Some(IpAddr::V6(_)) => return Err(Error::Invalid),
        };
        if data.len() > wire::MAX_DATAGRAM - IP_HEADER - 8 {
            return Err(Error::MessageSize);
        }
        let ident = match self.slot(id)? {
            Sock::Echo(e) => e.ident,
            _ => return Err(Error::BadSocket),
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
        let ttl = o.ttl.unwrap_or(self.timing.ttl);
        self.send_ttl(now, drv, src, dst, wire::PROTO_ICMP, o.df, 8 + data.len(), &|off, buf| copy_parts(&parts, off, buf), None, ttl)
    }

    pub fn echo_recv(&mut self, id: SocketId) -> Result<EchoEvent, Error> {
        match self.slot(id)? {
            Sock::Echo(e) => e.events.pop_front().ok_or(Error::WouldBlock),
            _ => Err(Error::BadSocket),
        }
    }

    pub fn echo_ident(&mut self, id: SocketId) -> Result<u16, Error> {
        match self.slot(id)? {
            Sock::Echo(e) => Ok(e.ident),
            _ => Err(Error::BadSocket),
        }
    }
}

// ---------------------------------------------------------------- TCP ----

/// What a TCP call on a socket may need from a [`Stack`]'s settings.
#[derive(Clone, Copy)]
struct TcpOpts {
    nodelay: bool,
    keepalive: bool,
    rcvbuf: usize,
    sndbuf: usize,
    /// The program set the buffers: no auto-tuning.
    fixed: bool,
}

impl Stack {
    fn tcp_sock(&mut self, id: SocketId) -> Result<&mut TcpSock, Error> {
        match self.slot(id)? {
            Sock::Tcp(t) => Ok(t),
            _ => Err(Error::BadSocket),
        }
    }

    fn has_room(&self) -> bool {
        self.sockets.len() < self.timing.max_sockets || !self.free.is_empty()
    }

    /// Frees the closed connection that has waited longest in TIME-WAIT,
    /// when the socket table is full.
    fn reclaim_time_wait(&mut self) -> bool {
        let victim = self
            .sockets
            .iter()
            .enumerate()
            .filter_map(|(k, s)| match &s.sock {
                Some(Sock::Tcp(t)) => match &t.kind {
                    TcpKind::Conn { conn, .. } if conn.state == TcpState::TimeWait && (conn.orphan || t.close_pending) => Some((conn.deadline().unwrap_or(0), k)),
                    _ => None,
                },
                _ => None,
            })
            .min();
        match victim {
            Some((_, k)) => {
                self.tcp_free(k);
                true
            }
            None => false,
        }
    }

    /// The TCP sockets bound to `port` (a listener's connections too).
    fn tcp_on(&self, port: u16) -> impl Iterator<Item = (usize, &TcpSock)> {
        self.tcp_ports.get(&port).into_iter().flatten().filter_map(|&k| match &self.sockets.get(k as usize)?.sock {
            Some(Sock::Tcp(t)) => Some((k as usize, &**t)),
            _ => None,
        })
    }

    /// Why a TCP socket of `family` sharing as `share` may not bind to
    /// `addr` and `port` (None: it may). A connection in TIME-WAIT holds
    /// nothing, whether its program closed the socket or not (measured:
    /// Windows 11 binds beside either).
    fn tcp_conflict(&self, me: SocketId, family: Family, addr: IpAddr, port: u16, share: Share) -> Option<Error> {
        let lingering = |t: &TcpSock| matches!(&t.kind, TcpKind::Conn { conn, .. } if conn.state == TcpState::TimeWait);
        self.tcp_on(port).filter(|(k, t)| *k != me.slot as usize && !lingering(t)).find_map(|(_, t)| match t.local {
            Some(l) if family.overlaps(addr, t.family, l.addr) => share.conflict(t.share),
            _ => None,
        })
    }

    /// An IPv4 TCP socket.
    pub fn tcp_open(&mut self) -> Result<SocketId, Error> {
        self.tcp_open_in(Family::V4)
    }

    /// A TCP socket of `family`.
    pub fn tcp_open_in(&mut self, family: Family) -> Result<SocketId, Error> {
        if !self.has_room() {
            self.reclaim_time_wait();
        }
        let t = self.timing.tcp;
        self.new_socket(Sock::Tcp(Box::new(TcpSock { family, local: None, share: Share::default(), kind: TcpKind::Fresh, nodelay: false, keepalive: false, rcvbuf: t.rcvbuf, sndbuf: t.sndbuf, fixed: false, close_pending: false })))
    }

    /// Binds to an address of ours (or the unspecified address of the
    /// socket's family) and a port (0: one from the dynamic range).
    pub fn tcp_bind(&mut self, id: SocketId, local: SockAddr) -> Result<SockAddr, Error> {
        let t = self.tcp_sock(id)?;
        if t.local.is_some() || !matches!(t.kind, TcpKind::Fresh) {
            return Err(Error::Invalid);
        }
        let family = t.family;
        if !family.takes(local.addr) || !self.is_bindable(local.addr) {
            return Err(Error::AddrNotAvailable);
        }
        let port = if local.port == 0 {
            self.ephemeral(|s, p| !s.tcp_ports.contains_key(&p))?
        } else {
            let share = self.tcp_sock(id)?.share;
            if let Some(e) = self.tcp_conflict(id, family, local.addr, local.port, share) {
                return Err(e);
            }
            local.port
        };
        let bound = SockAddr { addr: local.addr, port };
        self.tcp_sock(id)?.local = Some(bound);
        self.port_index(true, port, id.slot, true);
        Ok(bound)
    }

    /// Listens, with a backlog of `backlog` connections (at most the
    /// design's cap) waiting to be accepted.
    pub fn tcp_listen(&mut self, id: SocketId, backlog: usize) -> Result<(), Error> {
        let max = self.timing.tcp.backlog_max;
        let t = self.tcp_sock(id)?;
        let local = match &mut t.kind {
            TcpKind::Listen(l) => {
                l.backlog = backlog.clamp(1, max);
                return Ok(());
            }
            TcpKind::Conn { .. } => return Err(Error::IsConnected),
            TcpKind::Fresh => t.local.ok_or(Error::Invalid)?,
        };
        t.kind = TcpKind::Listen(Listener { backlog: backlog.clamp(1, max), queue: VecDeque::new(), pending: 0 });
        self.tcp_listeners.insert(local, id.slot);
        Ok(())
    }

    /// The next connection a listener has established, and its peer.
    pub fn tcp_accept(&mut self, id: SocketId) -> Result<(SocketId, SockAddr), Error> {
        loop {
            let t = self.tcp_sock(id)?;
            let TcpKind::Listen(l) = &mut t.kind else { return Err(Error::Invalid) };
            let child = l.queue.pop_front().ok_or(Error::WouldBlock)?;
            if let Ok(Sock::Tcp(c)) = self.slot(child) {
                if let TcpKind::Conn { conn, parent, queued } = &mut c.kind {
                    *parent = None;
                    *queued = false;
                    return Ok((child, conn.remote));
                }
            }
        }
    }

    fn tcp_opts(t: &TcpSock) -> TcpOpts {
        TcpOpts { nodelay: t.nodelay, keepalive: t.keepalive, rcvbuf: t.rcvbuf, sndbuf: t.sndbuf, fixed: t.fixed }
    }

    /// The timing a new connection gets: the socket's buffers, fixed when
    /// the program set them.
    fn conn_timing(&self, opts: &TcpOpts) -> tcp::Timing {
        let mut tt = self.timing.tcp;
        tt.rcvbuf = opts.rcvbuf;
        tt.sndbuf = opts.sndbuf;
        if opts.fixed {
            tt.rcvbuf_max = opts.rcvbuf;
            tt.sndbuf_max = opts.sndbuf;
        }
        tt
    }

    /// The path MTU known for `dst`, if one was learned and has not aged.
    fn path_mtu_for(&mut self, now: u64, dst: IpAddr) -> Option<u32> {
        let age = self.timing.pmtu_age_us;
        match self.pmtu.get(&dst) {
            Some(&(m, at)) if now.saturating_sub(at) < age => Some(m),
            Some(_) => {
                self.pmtu.remove(&dst);
                None
            }
            None => None,
        }
    }

    /// ICMP "fragmentation needed" quoting one of our TCP segments (RFC
    /// 1191, with RFC 5927's checks: the quote names a connection and a
    /// sequence number in flight, was sent with DF, and the MTU is smaller
    /// than the datagram and not below the minimum). The MTU is kept for
    /// the destination and every connection to it shrinks its segments.
    #[allow(clippy::too_many_arguments)]
    fn pmtu_input(&mut self, now: u64, drv: &mut dyn Driver, slot: usize, dst: IpAddr, seq: u32, mtu: u32, total: usize, df: bool) -> bool {
        let in_flight = matches!(self.sockets.get(slot).and_then(|s| s.sock.as_ref()), Some(Sock::Tcp(t)) if matches!(&t.kind, TcpKind::Conn { conn, .. } if conn.in_flight(seq)));
        if !in_flight {
            return false;
        }
        // An MTU of zero comes from routers older than RFC 1191: the next
        // plateau below the datagram (its section 7).
        let mtu = if mtu == 0 {
            const PLATEAUS: [u32; 10] = [32_000, 17_914, 8166, 4352, 2002, 1492, 1006, 508, 296, 68];
            PLATEAUS.iter().copied().find(|&p| (p as usize) < total).unwrap_or(68)
        } else {
            mtu
        };
        let min = if dst.is_v6() { self.timing.pmtu6_min } else { self.timing.pmtu_min };
        if !df || mtu < min || mtu as usize >= total {
            self.stats.tcp.pmtu_refused += 1;
            return true;
        }
        self.learn_pmtu(now, dst, mtu);
        self.stats.tcp.pmtu_updates += 1;
        let slots: Vec<usize> = self.tcp_conns.iter().filter(|((_, r), _)| r.addr == dst).map(|(_, &k)| k as usize).collect();
        for k in slots {
            self.with_conn(now, drv, k, |c, ctx| c.path_mtu(mtu, ctx));
        }
        true
    }

    /// Keeps a path MTU for `dst` (the oldest goes when the table is full).
    fn learn_pmtu(&mut self, now: u64, dst: IpAddr, mtu: u32) {
        if self.pmtu.len() >= self.timing.pmtu_entries && !self.pmtu.contains_key(&dst) {
            if let Some(old) = self.pmtu.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| *k) {
                self.pmtu.remove(&old);
            }
        }
        self.pmtu.insert(dst, (mtu, now));
    }

    /// The interface, its MTU and the source address to reach `dst` from
    /// (`from`, if the caller chose one).
    fn route_any(&self, dst: IpAddr, from: Option<IpAddr>) -> Result<(usize, usize, IpAddr), Error> {
        match dst {
            IpAddr::V4(d) => {
                let (i, _, src) = self.route(d, from.and_then(|a| a.v4()).filter(|a| !a.is_unspecified()))?;
                Ok((i, self.ifaces[i].mtu, IpAddr::V4(src)))
            }
            IpAddr::V6(d) => {
                let (i, _, src) = self.route6(d, from.and_then(|a| a.v6()).filter(|a| !a.is_unspecified()))?;
                Ok((i, self.ifaces[i].v6.mtu, IpAddr::V6(src)))
            }
        }
    }

    /// The MSS a connection over an interface of `mtu` offers.
    fn mss_for(mtu: usize, v6: bool) -> u16 {
        (mtu - if v6 { crate::ip6::HEADER } else { IP_HEADER } - tseg::HEADER).min(65_535) as u16
    }

    /// Starts an active open (the SYN goes now); the connection is
    /// established when [`tcp_state`](Self::tcp_state) says so.
    pub fn tcp_connect(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, remote: SockAddr) -> Result<(), Error> {
        let t = self.tcp_sock(id)?;
        match &t.kind {
            TcpKind::Fresh => {}
            TcpKind::Conn { .. } => return Err(Error::IsConnected),
            TcpKind::Listen(_) => return Err(Error::Invalid),
        }
        let (bound, opts, family) = (t.local, Self::tcp_opts(t), t.family);
        let dst = remote.addr;
        let bad = match dst {
            IpAddr::V4(d) => d.is_unspecified() || d.is_broadcast() || d.is_multicast(),
            IpAddr::V6(d) => d.is_unspecified() || d.is_multicast(),
        };
        if remote.port == 0 || bad || !family.takes(dst) || bound.is_some_and(|l| !l.addr.is_unspecified() && l.addr.is_v6() != dst.is_v6()) {
            return Err(Error::AddrNotAvailable);
        }
        let from = bound.map(|l| l.addr).filter(|a| !a.is_unspecified());
        let (i, mtu, src) = match self.route_any(dst, from) {
            Ok(r) => r,
            Err(e) => {
                self.dropped(Drop::NoRoute);
                return Err(e);
            }
        };
        let port = match bound {
            Some(l) => l.port,
            // (Not the port it goes to at the same address: it would reach itself.)
            None => self.ephemeral(|s, p| !s.tcp_ports.contains_key(&p) && (src != remote.addr || p != remote.port))?,
        };
        let local = SockAddr { addr: src, port };
        if self.tcp_conns.contains_key(&(local, remote)) {
            return Err(Error::AddrInUse);
        }
        let loopback = self.ifaces[i].kind == IfKind::Loopback;
        let mss = Self::mss_for(mtu, dst.is_v6());
        let iss = tcp::isn(&self.tcp_secret, local, remote, now);
        let tt = self.conn_timing(&opts);
        let pmtu = self.path_mtu_for(now, dst);
        let mut out = Vec::new();
        let mut conn = {
            let mut ctx = tcp::Ctx { now, t: &tt, out: &mut out, challenge: &mut self.challenge, stats: &mut self.stats.tcp, tuned: &mut self.tcp_tuned };
            let mut c = Conn::connect(local, remote, iss, mss, &mut ctx);
            if let Some(m) = pmtu {
                c.path_mtu(m, &mut ctx);
            }
            c
        };
        conn.nodelay = opts.nodelay;
        conn.keepalive = opts.keepalive;
        conn.loopback = loopback;
        let t = self.tcp_sock(id)?;
        t.local = Some(local);
        t.kind = TcpKind::Conn { conn, parent: None, queued: false };
        if bound.is_none() {
            self.port_index(true, port, id.slot, true);
        }
        self.tcp_conns.insert((local, remote), id.slot);
        self.tcp_flush(now, drv, out);
        self.tcp_after(id.slot as usize);
        Ok(())
    }

    /// Runs `f` on the connection in `slot`, then sends what it left and
    /// looks after it (wake-ups, its timer, a listener's queue, freeing).
    fn with_conn<R>(&mut self, now: u64, drv: &mut dyn Driver, slot: usize, f: impl FnOnce(&mut Conn, &mut tcp::Ctx) -> R) -> Option<R> {
        let mut out = Vec::new();
        let r = {
            let Some(Some(Sock::Tcp(t))) = self.sockets.get_mut(slot).map(|s| &mut s.sock) else { return None };
            let TcpKind::Conn { conn, .. } = &mut t.kind else { return None };
            let mut ctx = tcp::Ctx { now, t: &self.timing.tcp, out: &mut out, challenge: &mut self.challenge, stats: &mut self.stats.tcp, tuned: &mut self.tcp_tuned };
            f(conn, &mut ctx)
        };
        self.tcp_flush(now, drv, out);
        self.tcp_after(slot);
        Some(r)
    }

    fn tcp_after(&mut self, slot: usize) {
        let Some(s) = self.sockets.get_mut(slot) else { return };
        let generation = s.generation;
        let Some(Sock::Tcp(t)) = &mut s.sock else { return };
        let TcpKind::Conn { conn, parent, queued } = &mut t.kind else { return };
        let notify = core::mem::take(&mut conn.notify);
        let (state, deadline, orphan, key, parent, was_queued) = (conn.state, conn.deadline(), conn.orphan, (conn.local, conn.remote), *parent, *queued);
        let promote = parent.is_some() && !was_queued && !matches!(state, TcpState::SynReceived | TcpState::Closed);
        if promote {
            *queued = true;
        }
        let me = SocketId { slot: slot as u32, generation };
        if notify {
            self.mark_ready(me);
        }
        if let Some(d) = deadline {
            self.timers.arm(Kind::Tcp(slot as u32), d);
        }
        if let Some(p) = parent {
            if state == TcpState::Closed {
                // It ended before it was accepted.
                self.listener_forget(p, me, was_queued);
                self.tcp_free(slot);
                return;
            }
            if promote {
                if let Ok(Sock::Tcp(l)) = self.slot(p) {
                    if let TcpKind::Listen(l) = &mut l.kind {
                        l.pending = l.pending.saturating_sub(1);
                        l.queue.push_back(me);
                    }
                }
                self.mark_ready(p);
            }
        }
        if state == TcpState::Closed {
            if self.tcp_conns.get(&key) == Some(&(slot as u32)) {
                self.tcp_conns.remove(&key);
            }
            if orphan {
                self.tcp_free(slot);
            }
        }
    }

    fn listener_forget(&mut self, listener: SocketId, child: SocketId, queued: bool) {
        if let Ok(Sock::Tcp(l)) = self.slot(listener) {
            if let TcpKind::Listen(l) = &mut l.kind {
                if queued {
                    l.queue.retain(|&c| c != child);
                } else {
                    l.pending = l.pending.saturating_sub(1);
                }
            }
        }
    }

    fn tcp_free(&mut self, slot: usize) {
        let Some(s) = self.sockets.get_mut(slot) else { return };
        let port = match &s.sock {
            Some(Sock::Tcp(t)) => t.local.map(|l| l.port),
            _ => None,
        };
        if s.sock.is_some() {
            self.free.push(slot as u32);
        }
        if let Some(p) = port {
            self.port_index(true, p, slot as u32, false);
        }
        let mut vacated = None;
        let s = &mut self.sockets[slot];
        if let Some(Sock::Tcp(t)) = &s.sock {
            match &t.kind {
                TcpKind::Conn { conn, .. } => {
                    let key = (conn.local, conn.remote);
                    if self.tcp_conns.get(&key) == Some(&(slot as u32)) {
                        self.tcp_conns.remove(&key);
                    }
                    self.tcp_tuned = self.tcp_tuned.saturating_sub(conn.tuned);
                }
                TcpKind::Listen(_) => {
                    if let Some(l) = t.local {
                        if self.tcp_listeners.get(&l) == Some(&(slot as u32)) {
                            self.tcp_listeners.remove(&l);
                            vacated = Some(l);
                        }
                    }
                }
                TcpKind::Fresh => {}
            }
        }
        s.sock = None;
        s.generation = s.generation.wrapping_add(1);
        self.timers.cancel(Kind::Tcp(slot as u32));
        // Another listener sharing the address (both with SO_REUSEADDR)
        // takes over.
        if let Some(l) = vacated {
            let other = self.tcp_on(l.port).find(|(_, o)| o.local == Some(l) && matches!(o.kind, TcpKind::Listen(_))).map(|(k, _)| k as u32);
            if let Some(k) = other {
                self.tcp_listeners.insert(l, k);
            }
        }
    }

    /// Puts segments in datagrams, with DF set (path MTU discovery, RFC
    /// 1191) and the checksum left for the device to finish.
    fn tcp_flush(&mut self, now: u64, drv: &mut dyn Driver, segs: Vec<tcp::Seg>) {
        for s in segs {
            let (IpAddr::V4(src), IpAddr::V4(dst)) = (s.src.addr, s.dst.addr) else {
                if let (IpAddr::V6(src), IpAddr::V6(dst)) = (s.src.addr, s.dst.addr) {
                    self.tcp6_send(now, drv, src, dst, &s);
                }
                continue;
            };
            let hl = s.head.len();
            let mut hdr = [0u8; tseg::MAX_HEADER];
            s.head.write_with(&mut hdr[..hl], s.src.addr, s.dst.addr, &s.data, false);
            let parts: [&[u8]; 2] = [&hdr[..hl], &s.data];
            let _ = self.send_l4(now, drv, Some(src), dst, tseg::PROTO_TCP, true, hl + s.data.len(), &|off, buf| copy_parts(&parts, off, buf), Some(16));
        }
    }

    fn tcp_timer(&mut self, now: u64, drv: &mut dyn Driver, slot: usize) {
        let pending = matches!(self.sockets.get(slot).and_then(|s| s.sock.as_ref()), Some(Sock::Tcp(t)) if t.close_pending);
        if pending {
            self.tcp_close_slot(now, drv, slot);
        } else {
            self.with_conn(now, drv, slot, |c, ctx| c.timer(ctx));
        }
    }

    /// The answer of a closed port (RFC 9293 3.10.7.1).
    fn tcp_reset(&mut self, now: u64, drv: &mut dyn Driver, local: SockAddr, remote: SockAddr, s: &Segment) {
        if s.has(tseg::RST) {
            return;
        }
        let (seq, ack, flags) = if s.has(tseg::ACK) { (s.ack, 0, tseg::RST) } else { (0, s.seq.wrapping_add(s.len()), tseg::RST | tseg::ACK) };
        let head = tseg::Header { src_port: local.port, dst_port: remote.port, seq, ack, flags, window: 0, ..tseg::Header::default() };
        self.stats.tcp.resets_out += 1;
        self.stats.tcp.segs_out += 1;
        self.tcp_flush(now, drv, alloc::vec![tcp::Seg { src: local, dst: remote, head, data: Vec::new() }]);
    }

    /// A segment from `src` to `dst`; `local`: sent to an address of ours
    /// (not a broadcast or multicast).
    #[allow(clippy::too_many_arguments)]
    fn tcp_input(&mut self, now: u64, drv: &mut dyn Driver, src: IpAddr, dst: IpAddr, payload: &[u8], local: bool, l4_ok: bool) {
        if !local {
            return self.dropped(Drop::TcpBroadcast);
        }
        let s = match Segment::parse_checked(payload, src, dst, l4_ok) {
            Ok(s) => s,
            Err(e) => {
                return self.dropped(match e {
                    SegError::TooShort => Drop::TcpShort,
                    SegError::Offset => Drop::TcpOffset,
                    SegError::Checksum => Drop::TcpChecksum,
                    SegError::BadOption => Drop::TcpBadOption,
                    SegError::Port => Drop::TcpBadPort,
                });
            }
        };
        self.stats.tcp.segs_in += 1;
        if dst.is_v6() {
            self.stats.ip6_delivered += 1;
        } else {
            self.stats.ip_delivered += 1;
        }
        let local = SockAddr { addr: dst, port: s.dst_port };
        let remote = SockAddr { addr: src, port: s.src_port };
        let mut iss_floor = None;
        if let Some(&slot) = self.tcp_conns.get(&(local, remote)) {
            // A newer SYN for a connection in TIME-WAIT ends it and goes
            // to the listener (RFC 9293 3.10.7.4, RFC 6191), the new
            // connection's numbers above the old one's.
            let reopen = matches!(self.sockets.get(slot as usize).and_then(|x| x.sock.as_ref()), Some(Sock::Tcp(t)) if matches!(&t.kind, TcpKind::Conn { conn, .. } if conn.reopens(&s)));
            if !reopen || self.tcp_listener_for(local).is_none() {
                self.with_conn(now, drv, slot as usize, |c, ctx| c.input(&s, ctx));
                return;
            }
            iss_floor = self.with_conn(now, drv, slot as usize, |c, _| {
                c.forget();
                c.snd_max
            });
        }
        if let Some(slot) = self.tcp_listener_for(local) {
            return self.tcp_listen_input(now, drv, slot as usize, local, remote, &s, iss_floor);
        }
        self.dropped(Drop::TcpNoSocket);
        self.tcp_reset(now, drv, local, remote, &s);
    }

    /// The listener for a segment to `local`: one on the address, then on
    /// the unspecified address of its family, then (for IPv4) a
    /// dual-stack listener on [::].
    fn tcp_listener_for(&self, local: SockAddr) -> Option<u32> {
        let wild = SockAddr { addr: local.addr.unspecified_like(), port: local.port };
        let dual = SockAddr { addr: IpAddr::UNSPECIFIED_V6, port: local.port };
        let dual_ok = |k: u32| matches!(self.sockets.get(k as usize).and_then(|x| x.sock.as_ref()), Some(Sock::Tcp(t)) if t.family == Family::V6 { only: false });
        self.tcp_listeners.get(&local).or_else(|| self.tcp_listeners.get(&wild)).copied().or_else(|| self.tcp_listeners.get(&dual).copied().filter(|&k| !local.addr.is_v6() && dual_ok(k)))
    }

    /// RFC 9293 3.10.7.2, LISTEN: a SYN makes a half-open connection.
    /// `iss_floor`: the last sequence number of a connection in TIME-WAIT
    /// this one replaces (its ISN must be above it).
    #[allow(clippy::too_many_arguments)]
    fn tcp_listen_input(&mut self, now: u64, drv: &mut dyn Driver, slot: usize, local: SockAddr, remote: SockAddr, s: &Segment, iss_floor: Option<u32>) {
        if s.has(tseg::RST) {
            return;
        }
        if s.has(tseg::ACK) {
            return self.tcp_reset(now, drv, local, remote, s);
        }
        if !s.has(tseg::SYN) {
            return;
        }
        let generation = self.sockets[slot].generation;
        let lid = SocketId { slot: slot as u32, generation };
        let Ok(Sock::Tcp(t)) = self.slot(lid) else { return };
        let (opts, family) = (Self::tcp_opts(t), t.family);
        let TcpKind::Listen(l) = &t.kind else { return };
        if l.queue.len() + l.pending >= l.backlog {
            // Windows refuses a full backlog with a RST.
            self.dropped(Drop::TcpBacklogFull);
            return self.tcp_reset(now, drv, local, remote, s);
        }
        // The limit on half-open connections: the oldest goes.
        let max = self.timing.tcp.half_open_max;
        loop {
            self.half_open.retain(|&c| matches!(self.sockets.get(c.slot as usize), Some(Slot { generation, sock: Some(Sock::Tcp(t)) }) if *generation == c.generation && matches!(&t.kind, TcpKind::Conn { conn, .. } if conn.state == TcpState::SynReceived)));
            if self.half_open.len() < max {
                break;
            }
            let Some(old) = self.half_open.pop_front() else { break };
            self.dropped(Drop::TcpHalfOpenDropped);
            self.with_conn(now, drv, old.slot as usize, |c, _| c.forget());
        }
        if !self.has_room() && !self.reclaim_time_wait() {
            return self.dropped(Drop::TcpNoMemory);
        }
        let Ok((i, mtu, _)) = self.route_any(remote.addr, Some(local.addr)) else { return self.dropped(Drop::NoRoute) };
        let loopback = self.ifaces[i].kind == IfKind::Loopback;
        let mss = Self::mss_for(mtu, remote.addr.is_v6());
        let mut iss = tcp::isn(&self.tcp_secret, local, remote, now);
        if let Some(f) = iss_floor.filter(|&f| !tseg::gt(iss, f)) {
            iss = f.wrapping_add(1 << 16);
        }
        let tt = self.conn_timing(&opts);
        let pmtu = self.path_mtu_for(now, remote.addr);
        let mut out = Vec::new();
        let mut conn = {
            let mut ctx = tcp::Ctx { now, t: &tt, out: &mut out, challenge: &mut self.challenge, stats: &mut self.stats.tcp, tuned: &mut self.tcp_tuned };
            let mut c = Conn::accept(local, remote, s, iss, mss, &mut ctx);
            if let Some(m) = pmtu {
                c.path_mtu(m, &mut ctx);
            }
            c
        };
        conn.nodelay = opts.nodelay;
        conn.keepalive = opts.keepalive;
        conn.loopback = loopback;
        let sock = TcpSock { family, local: Some(local), share: Share::default(), kind: TcpKind::Conn { conn, parent: Some(lid), queued: false }, nodelay: opts.nodelay, keepalive: opts.keepalive, rcvbuf: opts.rcvbuf, sndbuf: opts.sndbuf, fixed: opts.fixed, close_pending: false };
        let Ok(id) = self.new_socket(Sock::Tcp(Box::new(sock))) else { return self.dropped(Drop::TcpNoMemory) };
        self.port_index(true, local.port, id.slot, true);
        self.tcp_conns.insert((local, remote), id.slot);
        if let Ok(Sock::Tcp(t)) = self.slot(lid) {
            if let TcpKind::Listen(l) = &mut t.kind {
                l.pending += 1;
            }
        }
        self.half_open.push_back(id);
        self.tcp_flush(now, drv, out);
        self.tcp_after(id.slot as usize);
    }

    fn conn_slot(&mut self, id: SocketId) -> Result<usize, Error> {
        match &self.tcp_sock(id)?.kind {
            TcpKind::Conn { .. } => Ok(id.slot as usize),
            _ => Err(Error::NotConnected),
        }
    }

    /// Queues data; returns how much the send buffer took (WouldBlock when
    /// it is full).
    pub fn tcp_send(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, data: &[u8]) -> Result<usize, Error> {
        let k = self.conn_slot(id)?;
        self.with_conn(now, drv, k, |c, ctx| c.send(data, ctx)).unwrap_or(Err(Error::BadSocket))
    }

    /// Reads received data; Ok(0) at the end of the stream.
    pub fn tcp_recv(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId, buf: &mut [u8]) -> Result<usize, Error> {
        let k = self.conn_slot(id)?;
        self.with_conn(now, drv, k, |c, ctx| c.recv(buf, ctx)).unwrap_or(Err(Error::BadSocket))
    }

    /// Copies received data into `buf` and leaves it there (MSG_PEEK).
    pub fn tcp_peek(&mut self, id: SocketId, buf: &mut [u8]) -> Result<usize, Error> {
        match &self.tcp_sock(id)?.kind {
            TcpKind::Conn { conn, .. } => Ok(conn.peek(buf)),
            _ => Err(Error::NotConnected),
        }
    }

    /// Shuts the write side (a FIN after the data).
    pub fn tcp_shutdown(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId) -> Result<(), Error> {
        let k = self.conn_slot(id)?;
        self.with_conn(now, drv, k, |c, ctx| c.shutdown(ctx)).unwrap_or(Err(Error::BadSocket))
    }

    /// Resets the connection (a RST now; SO_LINGER of zero).
    pub fn tcp_abort(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId) -> Result<(), Error> {
        let k = self.conn_slot(id)?;
        self.with_conn(now, drv, k, |c, ctx| c.abort(ctx));
        Ok(())
    }

    /// Closes a TCP socket now: a listener resets the connections it has
    /// not handed out; a connection closes gracefully (or is reset when
    /// data was left unread) and finishes on its own.
    pub fn tcp_close(&mut self, now: u64, drv: &mut dyn Driver, id: SocketId) -> Result<(), Error> {
        self.tcp_sock(id)?;
        let s = &mut self.sockets[id.slot as usize];
        s.generation = s.generation.wrapping_add(1);
        self.tcp_close_slot(now, drv, id.slot as usize);
        Ok(())
    }

    fn tcp_close_slot(&mut self, now: u64, drv: &mut dyn Driver, slot: usize) {
        let what = {
            let Some(Some(Sock::Tcp(t))) = self.sockets.get_mut(slot).map(|s| &mut s.sock) else { return };
            t.close_pending = false;
            match &t.kind {
                TcpKind::Fresh => 0,
                TcpKind::Listen(_) => 1,
                TcpKind::Conn { .. } => 2,
            }
        };
        match what {
            0 => self.tcp_free(slot),
            1 => {
                let children: Vec<usize> = self
                    .sockets
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| matches!(&s.sock, Some(Sock::Tcp(t)) if matches!(&t.kind, TcpKind::Conn { parent: Some(p), .. } if p.slot as usize == slot)))
                    .map(|(k, _)| k)
                    .collect();
                for c in children {
                    self.with_conn(now, drv, c, |conn, ctx| {
                        conn.orphan = true;
                        conn.abort(ctx)
                    });
                }
                self.tcp_free(slot);
            }
            _ => {
                self.with_conn(now, drv, slot, |c, ctx| c.close(ctx));
            }
        }
    }

    pub fn tcp_state(&mut self, id: SocketId) -> Result<TcpState, Error> {
        Ok(match &self.tcp_sock(id)?.kind {
            TcpKind::Fresh => TcpState::Closed,
            TcpKind::Listen(_) => TcpState::Listen,
            TcpKind::Conn { conn, .. } => conn.state,
        })
    }

    /// Something to read, a connection to accept, the end of the stream or
    /// an error.
    pub fn tcp_readable(&mut self, id: SocketId) -> bool {
        match self.tcp_sock(id).map(|t| &t.kind) {
            Ok(TcpKind::Listen(l)) => !l.queue.is_empty(),
            Ok(TcpKind::Conn { conn, .. }) => conn.unread() > 0 || conn.at_eof() || conn.error.is_some() || conn.state == TcpState::Closed,
            _ => false,
        }
    }

    /// Room to send, or an error (connected, or the connect failed).
    pub fn tcp_writable(&mut self, id: SocketId) -> bool {
        match self.tcp_sock(id).map(|t| &t.kind) {
            Ok(TcpKind::Conn { conn, .. }) => conn.error.is_some() || conn.state == TcpState::Closed || (matches!(conn.state, TcpState::Established | TcpState::CloseWait) && conn.send_space() > 0),
            _ => false,
        }
    }

    /// TCP_NODELAY: Nagle off.
    pub fn tcp_set_nodelay(&mut self, id: SocketId, on: bool) -> Result<(), Error> {
        let t = self.tcp_sock(id)?;
        t.nodelay = on;
        if let TcpKind::Conn { conn, .. } = &mut t.kind {
            conn.nodelay = on;
        }
        Ok(())
    }

    /// SO_KEEPALIVE.
    pub fn tcp_set_keepalive(&mut self, now: u64, id: SocketId, on: bool) -> Result<(), Error> {
        let timing = self.timing.tcp;
        let t = self.tcp_sock(id)?;
        t.keepalive = on;
        if let TcpKind::Conn { conn, .. } = &mut t.kind {
            conn.set_keepalive(on, now, &timing);
            if let Some(d) = conn.deadline() {
                self.timers.arm(Kind::Tcp(id.slot), d);
            }
        }
        Ok(())
    }

    /// SIO_KEEPALIVE_VALS: keep-alives on or off, with this connection's
    /// idle time and probe interval (microseconds).
    pub fn tcp_set_keepalive_times(&mut self, now: u64, id: SocketId, on: bool, idle_us: u64, interval_us: u64) -> Result<(), Error> {
        let timing = self.timing.tcp;
        let t = self.tcp_sock(id)?;
        t.keepalive = on;
        if let TcpKind::Conn { conn, .. } = &mut t.kind {
            conn.set_keepalive_times(idle_us, interval_us);
            conn.set_keepalive(on, now, &timing);
            if let Some(d) = conn.deadline() {
                self.timers.arm(Kind::Tcp(id.slot), d);
            }
        }
        Ok(())
    }

    /// SO_RCVBUF and SO_SNDBUF, before the socket connects or listens.
    pub fn tcp_set_buffers(&mut self, id: SocketId, rcvbuf: usize, sndbuf: usize) -> Result<(), Error> {
        let t = self.tcp_sock(id)?;
        if !matches!(t.kind, TcpKind::Fresh) || rcvbuf == 0 || sndbuf == 0 {
            return Err(Error::Invalid);
        }
        t.rcvbuf = rcvbuf.min(1 << 24);
        t.sndbuf = sndbuf.min(1 << 24);
        t.fixed = true;
        Ok(())
    }

    fn tcp_info_of(id: SocketId, t: &TcpSock) -> TcpInfo {
        let mut i = TcpInfo {
            id,
            family: t.family,
            local: t.local,
            remote: None,
            state: TcpState::Closed,
            orphan: t.close_pending,
            unread: 0,
            unsent: 0,
            out_of_order: 0,
            ooo_ranges: 0,
            accept_queue: 0,
            mss: 0,
            cwnd: 0,
            ssthresh: 0,
            congestion: "",
            phase: "",
            snd_wnd: 0,
            rcv_wnd: 0,
            rcvbuf: t.rcvbuf,
            sndbuf: t.sndbuf,
            wscale: None,
            sack: false,
            timestamps: false,
            srtt_us: None,
            rto_us: 0,
            retransmitted: 0,
            error: None,
        };
        match &t.kind {
            TcpKind::Fresh => {}
            TcpKind::Listen(l) => {
                i.state = TcpState::Listen;
                i.accept_queue = l.queue.len();
            }
            TcpKind::Conn { conn: c, .. } => {
                i.remote = Some(c.remote);
                i.state = c.state;
                i.orphan |= c.orphan;
                i.unread = c.unread();
                i.unsent = c.unsent();
                i.out_of_order = c.out_of_order_bytes();
                i.ooo_ranges = c.out_of_order_ranges();
                i.mss = c.mss;
                i.cwnd = c.cwnd();
                i.ssthresh = c.ssthresh();
                i.congestion = c.congestion();
                i.phase = c.phase();
                i.snd_wnd = c.snd_wnd;
                i.rcv_wnd = c.rcv_wnd();
                i.rcvbuf = c.rcvbuf_cap;
                i.sndbuf = c.sndbuf_cap;
                i.wscale = c.wscale;
                i.sack = c.sack_ok;
                i.timestamps = c.ts_ok;
                i.srtt_us = c.srtt;
                i.rto_us = c.rto;
                i.retransmitted = c.retransmitted;
                i.error = c.error;
            }
        }
        i
    }

    pub fn tcp_info(&mut self, id: SocketId) -> Result<TcpInfo, Error> {
        let t = self.tcp_sock(id)?;
        Ok(Self::tcp_info_of(id, t))
    }

    /// Every TCP socket, with connections still closing.
    pub fn tcp_sockets(&self) -> Vec<TcpInfo> {
        self.sockets
            .iter()
            .enumerate()
            .filter_map(|(k, s)| match &s.sock {
                Some(Sock::Tcp(t)) => Some(Self::tcp_info_of(SocketId { slot: k as u32, generation: s.generation }, t)),
                _ => None,
            })
            .collect()
    }

    /// The connection of a socket, for tests that look inside.
    pub fn tcp_conn(&mut self, id: SocketId) -> Option<&Conn> {
        match &self.tcp_sock(id).ok()?.kind {
            TcpKind::Conn { conn, .. } => Some(conn),
            _ => None,
        }
    }
}
