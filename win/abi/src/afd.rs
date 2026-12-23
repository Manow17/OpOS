//! Sockets between ws2_32 and the kernel (Phase 6 piece 5): OpOS's own
//! AFD interface. Windows's AFD control codes are private to its Winsock
//! DLLs, so these need not match them; the file object, the system calls
//! and the NTSTATUS values are Windows's.
//!
//! * A socket is a file object opened with `NtCreateFile` on
//!   [`ENDPOINT`], with an extended attribute named [`EA_NAME`] whose value
//!   is an [`OpenPacket`] (family, type, protocol). It is opened for
//!   asynchronous I/O (Winsock's sockets are overlapped).
//! * Every call is `NtDeviceIoControlFile` with one of the codes below.
//!   Buffers are read and written by the kernel, which checks every length
//!   before reading anything. Requests that cannot finish at once return
//!   STATUS_PENDING and complete later like any other I/O on the file
//!   (event, APC, completion port); on a non-blocking socket
//!   ([`OPT_NONBLOCKING`]) they fail at once with
//!   STATUS_DEVICE_NOT_READY instead.
//! * `NtReadFile` and `NtWriteFile` on a socket are [`RECV`] and [`SEND`]
//!   without flags.
//! * Addresses are SOCKADDR_IN on an AF_INET socket (16 bytes: family,
//!   port in network order, address, zeros) and SOCKADDR_IN6 on an
//!   AF_INET6 one (28 bytes: family, port, flow information, address,
//!   scope id), as Windows lays them out. An AF_INET6 socket with
//!   [`OPT_V6ONLY`] off gives and takes IPv4 addresses as IPv4-mapped
//!   IPv6 addresses (`::ffff:a.b.c.d`).
//!
//! [`wsa_error`] is the table that turns the statuses the kernel returns
//! into Winsock's errors.

/// The device a socket is opened on.
pub const ENDPOINT: &str = "\\Device\\Afd\\Endpoint";
/// The name of the extended attribute that carries the [`OpenPacket`].
pub const EA_NAME: &[u8] = b"OpOSAfdOpenPacket";

/// What a socket is (the value of the [`EA_NAME`] attribute).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenPacket {
    /// AF_INET (2) or AF_INET6 (23).
    pub family: i32,
    /// SOCK_STREAM (1) or SOCK_DGRAM (2).
    pub kind: i32,
    /// IPPROTO_TCP (6) or IPPROTO_UDP (17).
    pub protocol: i32,
    pub flags: u32,
}

pub const AF_INET: i32 = 2;
pub const AF_INET6: i32 = 23;
pub const SOCK_STREAM: i32 = 1;
pub const SOCK_DGRAM: i32 = 2;
pub const IPPROTO_TCP: i32 = 6;
pub const IPPROTO_UDP: i32 = 17;

/// FILE_DEVICE_NETWORK, the device type of the codes.
pub const DEVICE_TYPE: u32 = 0x12;

const fn code(function: u32) -> u32 {
    (DEVICE_TYPE << 16) | (function << 2) | 3
}

/// in: a SOCKADDR (at least the socket's address length, at most
/// [`MAX_ADDRESS`]). out: the address bound (the socket's address
/// length). Port 0 picks one.
pub const BIND: u32 = code(1);
/// in: a SOCKADDR. TCP: pending until connected (STATUS_DEVICE_NOT_READY
/// on a non-blocking socket, the connection under way). UDP: sets the peer
/// at once; family AF_UNSPEC (0) forgets it.
pub const CONNECT: u32 = code(2);
/// in: u32 backlog.
pub const LISTEN: u32 = code(3);
/// out: [`AcceptReply`]. Pending until a connection comes.
pub const ACCEPT: u32 = code(4);
/// in: [`Transfer`]. Information: bytes received. A datagram longer than
/// the buffer: STATUS_BUFFER_OVERFLOW, the part that fits given.
pub const RECV: u32 = code(5);
/// in: [`Transfer`]. Information: bytes sent.
pub const SEND: u32 = code(6);
/// in: u32 how (0 receive, 1 send, 2 both).
pub const SHUTDOWN: u32 = code(7);
/// out: the socket's own address (its address length).
pub const GET_NAME: u32 = code(8);
/// out: the peer's.
pub const GET_PEER: u32 = code(9);
/// in: u32 option ([`OPT_REUSEADDR`] and the others). out: i32 value.
pub const GET_OPTION: u32 = code(10);
/// in: [`OptionRequest`].
pub const SET_OPTION: u32 = code(11);
/// in: [`PollRequest`] then `count` [`PollEntry`]s; out: the same, with
/// each entry's `revents`. Information: entries with events. Pending
/// until one has (unless `wait` is 0); a cancel ends it with
/// STATUS_CANCELLED.
pub const POLL: u32 = code(12);
/// No buffers. Before closesocket: with SO_LINGER on and a timeout, waits
/// up to that long for queued data to be sent (the close is abortive if it
/// is not).
pub const CLOSE: u32 = code(13);
/// out: [`Info`].
pub const INFO: u32 = code(14);
/// out: [`ResolverInfo`] (Phase 6 piece 7): what dnsapi's resolver needs
/// from the stack: the DNS servers of the interfaces (static ones from the
/// registry, else DHCP's), every usable address, the host name and the
/// first DNS suffix. Works on any socket. Numbered apart from the
/// sockets' own codes, which grow from 15.
pub const RESOLVER: u32 = code(64);

// Piece 11: iphlpapi. These work on any socket, as RESOLVER does, and are
// numbered apart from the sockets' own codes (1-20) and RESOLVER (64).

/// out: [`NetHeader`], then its interfaces ([`NetInterface`]), addresses
/// ([`NetAddress`]), routes ([`NetRoute`]) and DNS servers
/// ([`NetServer`]), each record [`NetHeader::RECORD`]-aligned at its own
/// size. The header always fits (the buffer must hold it); records that
/// do not fit are left out, and `needed` says how many bytes all of them
/// take. Routes are as Windows lists them (connected, host and broadcast
/// routes of every address, multicast and limited broadcast routes of
/// every interface, default routes).
pub const NET_STATE: u32 = code(80);
/// out: [`NetHeader`] (only `needed` and `sockets`), then the TCP
/// connections and listeners and the bound UDP sockets
/// ([`NetSocket`]), with their owners' process ids.
pub const NET_SOCKETS: u32 = code(81);
/// in: [`EchoRequest`]. out: [`EchoReply`], then the reply's data (as much
/// as fits). Waits in the call for the reply, an error or the timeout.
pub const NET_ECHO: u32 = code(82);
/// in: u64, the last change number seen, then u32 milliseconds to wait at
/// most. out: u64, the change number now (the same: nothing changed in
/// that time). A change is an address coming or going, a lease, a link,
/// a configuration applied.
pub const NET_WAIT_CHANGE: u32 = code(83);
/// in: u32, an interface index: applies the interface's TCP/IP
/// configuration as the registry now has it (`EnableDHCP`, `IPAddress`,
/// `SubnetMask`, `DefaultGateway`; `NameServer` is read when used), as
/// Windows does when its adapter's settings are changed.
pub const NET_CONFIGURE: u32 = code(84);

/// Little-endian fields of the records below, read and written at fixed
/// offsets (the records cross the system call as bytes).
fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}
fn get<const N: usize>(b: &[u8], at: usize) -> [u8; N] {
    let mut o = [0u8; N];
    o.copy_from_slice(&b[at..at + N]);
    o
}
fn get_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(get(b, at))
}
fn get_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(get(b, at))
}
fn get_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(get(b, at))
}
/// ASCII text in a fixed field, zero-padded (cut to the field).
fn put_text(b: &mut [u8], at: usize, len: usize, t: &[u8]) {
    let n = t.len().min(len);
    b[at..at + n].copy_from_slice(&t[..n]);
    b[at + n..at + len].fill(0);
}
fn get_text<const N: usize>(b: &[u8], at: usize) -> ([u8; N], usize) {
    let t: [u8; N] = get(b, at);
    let n = t.iter().position(|&c| c == 0).unwrap_or(N);
    (t, n)
}

/// [`NET_STATE`]'s and [`NET_SOCKETS`]'s header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetHeader {
    /// Bytes the whole answer takes.
    pub needed: u32,
    pub interfaces: u32,
    pub addresses: u32,
    pub routes: u32,
    pub servers: u32,
    pub sockets: u32,
    /// The change number now (as [`NET_WAIT_CHANGE`] gives it).
    pub change: u64,
}

impl NetHeader {
    pub const SIZE: usize = 32;
    pub fn encode(&self, b: &mut [u8]) {
        for (k, v) in [self.needed, self.interfaces, self.addresses, self.routes, self.servers, self.sockets].iter().enumerate() {
            put(b, 4 * k, &v.to_le_bytes());
        }
        put(b, 24, &self.change.to_le_bytes());
    }
    pub fn decode(b: &[u8]) -> NetHeader {
        NetHeader { needed: get_u32(b, 0), interfaces: get_u32(b, 4), addresses: get_u32(b, 8), routes: get_u32(b, 12), servers: get_u32(b, 16), sockets: get_u32(b, 20), change: get_u64(b, 24) }
    }
}

/// An interface ([`NET_STATE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetInterface {
    pub index: u32,
    /// IF_TYPE_* (6 Ethernet, 24 loopback).
    pub if_type: u32,
    pub luid: u64,
    /// The interface's GUID as Windows lays one out in memory.
    pub guid: [u8; 16],
    pub mac: [u8; 8],
    pub mac_len: u32,
    pub mtu: u32,
    /// [`IF_UP`] and the others.
    pub flags: u32,
    /// The link's speed in megabits a second (0: unknown).
    pub mbps: u32,
    /// The IPv4 default gateway (static, or the lease's router; zeros:
    /// none).
    pub gateway: [u8; 4],
    /// The DHCP server of the lease (zeros: none).
    pub dhcp_server: [u8; 4],
    /// When the lease was obtained and when it ends (FILETIME; 0: no
    /// lease, u64::MAX: never ends).
    pub lease_obtained: u64,
    pub lease_expires: u64,
    pub rx_bytes: u64,
    pub rx_frames: u64,
    pub tx_bytes: u64,
    pub tx_frames: u64,
    pub rx_errors: u64,
    pub tx_errors: u64,
    pub tx_discards: u64,
    /// The connection's name ("Ethernet"), ASCII.
    pub name: [u8; 64],
    pub name_len: usize,
    /// What the device is ("virtio-net 00:03.0").
    pub description: [u8; 96],
    pub description_len: usize,
    /// The interface's DNS suffix (static `Domain`, else DHCP's).
    pub suffix: [u8; 88],
    pub suffix_len: usize,
}

/// [`NetInterface::flags`]: the link is up.
pub const IF_UP: u32 = 1;
/// DHCP is on (the registry's `EnableDHCP`).
pub const IF_DHCP: u32 = 2;
/// IPv4 runs on it.
pub const IF_IPV4: u32 = 4;
/// IPv6 runs on it.
pub const IF_IPV6: u32 = 8;
/// The DNS servers are static (the registry's `NameServer`).
pub const IF_STATIC_DNS: u32 = 16;

impl NetInterface {
    pub const SIZE: usize = 384;
    pub const fn zeroed() -> NetInterface {
        NetInterface {
            index: 0,
            if_type: 0,
            luid: 0,
            guid: [0; 16],
            mac: [0; 8],
            mac_len: 0,
            mtu: 0,
            flags: 0,
            mbps: 0,
            gateway: [0; 4],
            dhcp_server: [0; 4],
            lease_obtained: 0,
            lease_expires: 0,
            rx_bytes: 0,
            rx_frames: 0,
            tx_bytes: 0,
            tx_frames: 0,
            rx_errors: 0,
            tx_errors: 0,
            tx_discards: 0,
            name: [0; 64],
            name_len: 0,
            description: [0; 96],
            description_len: 0,
            suffix: [0; 88],
            suffix_len: 0,
        }
    }
    pub fn set_name(&mut self, t: &[u8]) {
        let n = t.len().min(self.name.len());
        self.name = [0; 64];
        self.name[..n].copy_from_slice(&t[..n]);
        self.name_len = n;
    }
    pub fn set_description(&mut self, t: &[u8]) {
        let n = t.len().min(self.description.len());
        self.description = [0; 96];
        self.description[..n].copy_from_slice(&t[..n]);
        self.description_len = n;
    }
    pub fn set_suffix(&mut self, t: &[u8]) {
        let n = t.len().min(self.suffix.len());
        self.suffix = [0; 88];
        self.suffix[..n].copy_from_slice(&t[..n]);
        self.suffix_len = n;
    }
    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
    pub fn description(&self) -> &[u8] {
        &self.description[..self.description_len]
    }
    pub fn suffix(&self) -> &[u8] {
        &self.suffix[..self.suffix_len]
    }
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.index.to_le_bytes());
        put(b, 4, &self.if_type.to_le_bytes());
        put(b, 8, &self.luid.to_le_bytes());
        put(b, 16, &self.guid);
        put(b, 32, &self.mac);
        put(b, 40, &self.mac_len.to_le_bytes());
        put(b, 44, &self.mtu.to_le_bytes());
        put(b, 48, &self.flags.to_le_bytes());
        put(b, 52, &self.mbps.to_le_bytes());
        put(b, 56, &self.gateway);
        put(b, 60, &self.dhcp_server);
        for (k, v) in [self.lease_obtained, self.lease_expires, self.rx_bytes, self.rx_frames, self.tx_bytes, self.tx_frames, self.rx_errors, self.tx_errors, self.tx_discards].iter().enumerate() {
            put(b, 64 + 8 * k, &v.to_le_bytes());
        }
        put_text(b, 136, 64, self.name());
        put_text(b, 200, 96, self.description());
        put_text(b, 296, 88, self.suffix());
    }
    pub fn decode(b: &[u8]) -> NetInterface {
        let (name, name_len) = get_text::<64>(b, 136);
        let (description, description_len) = get_text::<96>(b, 200);
        let (suffix, suffix_len) = get_text::<88>(b, 296);
        let q = |k: usize| get_u64(b, 64 + 8 * k);
        NetInterface {
            index: get_u32(b, 0),
            if_type: get_u32(b, 4),
            luid: get_u64(b, 8),
            guid: get(b, 16),
            mac: get(b, 32),
            mac_len: get_u32(b, 40).min(8),
            mtu: get_u32(b, 44),
            flags: get_u32(b, 48),
            mbps: get_u32(b, 52),
            gateway: get(b, 56),
            dhcp_server: get(b, 60),
            lease_obtained: q(0),
            lease_expires: q(1),
            rx_bytes: q(2),
            rx_frames: q(3),
            tx_bytes: q(4),
            tx_frames: q(5),
            rx_errors: q(6),
            tx_errors: q(7),
            tx_discards: q(8),
            name,
            name_len,
            description,
            description_len,
            suffix,
            suffix_len,
        }
    }
}

/// A unicast address ([`NET_STATE`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetAddress {
    pub iface: u32,
    /// AF_INET (2) or AF_INET6 (23); an IPv4 address is in `addr[..4]`.
    pub family: u16,
    pub prefix: u8,
    /// NL_DAD_STATE: 1 tentative, 2 duplicate, 3 deprecated, 4 preferred.
    pub dad: u8,
    /// NL_PREFIX_ORIGIN and NL_SUFFIX_ORIGIN (Windows's numbers).
    pub prefix_origin: u8,
    pub suffix_origin: u8,
    /// Seconds left (u32::MAX: for ever).
    pub valid: u32,
    pub preferred: u32,
    pub addr: [u8; 16],
}

impl NetAddress {
    pub const SIZE: usize = 40;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.iface.to_le_bytes());
        put(b, 4, &self.family.to_le_bytes());
        put(b, 6, &[self.prefix, self.dad, self.prefix_origin, self.suffix_origin, 0, 0]);
        put(b, 12, &self.valid.to_le_bytes());
        put(b, 16, &self.preferred.to_le_bytes());
        put(b, 20, &self.addr);
        put(b, 36, &[0; 4]);
    }
    pub fn decode(b: &[u8]) -> NetAddress {
        NetAddress { iface: get_u32(b, 0), family: get_u16(b, 4), prefix: b[6], dad: b[7], prefix_origin: b[8], suffix_origin: b[9], valid: get_u32(b, 12), preferred: get_u32(b, 16), addr: get(b, 20) }
    }
}

/// A route ([`NET_STATE`]), as MIB_IPFORWARD_ROW2 has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetRoute {
    pub iface: u32,
    pub family: u16,
    pub prefix: u8,
    /// NL_ROUTE_ORIGIN: 0 manual, 1 well known, 2 DHCP, 3 router
    /// advertisement.
    pub origin: u8,
    /// NL_ROUTE_PROTOCOL (MIB_IPPROTO_*: 2 local, 3 network management).
    pub protocol: u32,
    pub metric: u32,
    /// [`ROUTE_LOOPBACK`] and the others.
    pub flags: u32,
    pub valid: u32,
    pub preferred: u32,
    pub dest: [u8; 16],
    pub next_hop: [u8; 16],
}

/// [`NetRoute::flags`]: the route's packets stay on this host.
pub const ROUTE_LOOPBACK: u32 = 1;
pub const ROUTE_IMMORTAL: u32 = 2;
pub const ROUTE_AUTOCONF: u32 = 4;

impl NetRoute {
    pub const SIZE: usize = 64;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.iface.to_le_bytes());
        put(b, 4, &self.family.to_le_bytes());
        put(b, 6, &[self.prefix, self.origin]);
        for (k, v) in [self.protocol, self.metric, self.flags, self.valid, self.preferred].iter().enumerate() {
            put(b, 8 + 4 * k, &v.to_le_bytes());
        }
        put(b, 28, &self.dest);
        put(b, 44, &self.next_hop);
        put(b, 60, &[0; 4]);
    }
    pub fn decode(b: &[u8]) -> NetRoute {
        NetRoute {
            iface: get_u32(b, 0),
            family: get_u16(b, 4),
            prefix: b[6],
            origin: b[7],
            protocol: get_u32(b, 8),
            metric: get_u32(b, 12),
            flags: get_u32(b, 16),
            valid: get_u32(b, 20),
            preferred: get_u32(b, 24),
            dest: get(b, 28),
            next_hop: get(b, 44),
        }
    }
}

/// A DNS server of an interface ([`NET_STATE`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetServer {
    pub iface: u32,
    pub family: u16,
    /// [`SERVER_STATIC`] and the others.
    pub origin: u16,
    pub addr: [u8; 16],
}

pub const SERVER_STATIC: u16 = 0;
pub const SERVER_DHCP: u16 = 1;
pub const SERVER_ROUTER: u16 = 2;

impl NetServer {
    pub const SIZE: usize = 24;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.iface.to_le_bytes());
        put(b, 4, &self.family.to_le_bytes());
        put(b, 6, &self.origin.to_le_bytes());
        put(b, 8, &self.addr);
    }
    pub fn decode(b: &[u8]) -> NetServer {
        NetServer { iface: get_u32(b, 0), family: get_u16(b, 4), origin: get_u16(b, 6), addr: get(b, 8) }
    }
}

/// A TCP connection or listener, or a bound UDP socket ([`NET_SOCKETS`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetSocket {
    /// IPPROTO_TCP or IPPROTO_UDP.
    pub protocol: u8,
    /// AF_INET or AF_INET6.
    pub family: u8,
    /// MIB_TCP_STATE (TCP only): 2 listen, 5 established, ...
    pub state: u8,
    pub pid: u32,
    pub local: [u8; 16],
    pub remote: [u8; 16],
    pub local_port: u16,
    pub remote_port: u16,
    pub local_scope: u32,
    pub remote_scope: u32,
    /// When the socket was made (FILETIME; 0: unknown).
    pub created: u64,
}

impl NetSocket {
    pub const SIZE: usize = 64;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &[self.protocol, self.family, self.state, 0]);
        put(b, 4, &self.pid.to_le_bytes());
        put(b, 8, &self.local);
        put(b, 24, &self.remote);
        put(b, 40, &self.local_port.to_le_bytes());
        put(b, 42, &self.remote_port.to_le_bytes());
        put(b, 44, &self.local_scope.to_le_bytes());
        put(b, 48, &self.remote_scope.to_le_bytes());
        put(b, 52, &[0; 4]);
        put(b, 56, &self.created.to_le_bytes());
    }
    pub fn decode(b: &[u8]) -> NetSocket {
        NetSocket {
            protocol: b[0],
            family: b[1],
            state: b[2],
            pid: get_u32(b, 4),
            local: get(b, 8),
            remote: get(b, 24),
            local_port: get_u16(b, 40),
            remote_port: get_u16(b, 42),
            local_scope: get_u32(b, 44),
            remote_scope: get_u32(b, 48),
            created: get_u64(b, 56),
        }
    }
}

/// [`NET_ECHO`]'s request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EchoRequest {
    /// AF_INET or AF_INET6.
    pub family: u32,
    pub timeout_ms: u32,
    /// The TTL or hop limit (0: the system's).
    pub ttl: u8,
    pub tos: u8,
    /// IP_FLAG_DF (2): don't fragment.
    pub flags: u8,
    pub data_len: u32,
    /// The data to send (the caller's memory).
    pub data: u64,
    pub dst: [u8; 16],
    /// The source (zeros: the route's).
    pub src: [u8; 16],
    pub scope: u32,
}

/// [`EchoRequest::flags`]: don't fragment.
pub const ECHO_DF: u8 = 2;
/// Most data one echo carries.
pub const MAX_ECHO: usize = 65_535;

impl EchoRequest {
    pub const SIZE: usize = 64;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.family.to_le_bytes());
        put(b, 4, &self.timeout_ms.to_le_bytes());
        put(b, 8, &[self.ttl, self.tos, self.flags, 0]);
        put(b, 12, &self.data_len.to_le_bytes());
        put(b, 16, &self.data.to_le_bytes());
        put(b, 24, &self.dst);
        put(b, 40, &self.src);
        put(b, 56, &self.scope.to_le_bytes());
        put(b, 60, &[0; 4]);
    }
    pub fn decode(b: &[u8]) -> EchoRequest {
        EchoRequest { family: get_u32(b, 0), timeout_ms: get_u32(b, 4), ttl: b[8], tos: b[9], flags: b[10], data_len: get_u32(b, 12), data: get_u64(b, 16), dst: get(b, 24), src: get(b, 40), scope: get_u32(b, 56) }
    }
}

/// [`NET_ECHO`]'s answer (the reply's data follows it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EchoReply {
    /// IP_STATUS: 0 success, 11010 timed out, 11003 host unreachable, ...
    pub status: u32,
    /// Milliseconds from the request to the reply.
    pub rtt_ms: u32,
    /// The reply's TTL (hop limit), TOS and flags.
    pub ttl: u8,
    pub tos: u8,
    pub flags: u8,
    /// Bytes of data in the reply (of which as many as fit follow).
    pub data_len: u32,
    /// Who answered (the destination, or the router that sent an error).
    pub from: [u8; 16],
    pub scope: u32,
}

impl EchoReply {
    pub const SIZE: usize = 40;
    pub fn encode(&self, b: &mut [u8]) {
        put(b, 0, &self.status.to_le_bytes());
        put(b, 4, &self.rtt_ms.to_le_bytes());
        put(b, 8, &[self.ttl, self.tos, self.flags, 0]);
        put(b, 12, &self.data_len.to_le_bytes());
        put(b, 16, &self.from);
        put(b, 32, &self.scope.to_le_bytes());
        put(b, 36, &[0; 4]);
    }
    pub fn decode(b: &[u8]) -> EchoReply {
        EchoReply { status: get_u32(b, 0), rtt_ms: get_u32(b, 4), ttl: b[8], tos: b[9], flags: b[10], data_len: get_u32(b, 12), from: get(b, 16), scope: get_u32(b, 32) }
    }
}

/// IP_STATUS values (ipexport.h).
pub mod ip_status {
    pub const SUCCESS: u32 = 0;
    pub const BUF_TOO_SMALL: u32 = 11001;
    pub const DEST_NET_UNREACHABLE: u32 = 11002;
    pub const DEST_HOST_UNREACHABLE: u32 = 11003;
    pub const DEST_PROT_UNREACHABLE: u32 = 11004;
    pub const DEST_PORT_UNREACHABLE: u32 = 11005;
    pub const NO_RESOURCES: u32 = 11006;
    pub const BAD_OPTION: u32 = 11007;
    pub const HW_ERROR: u32 = 11008;
    pub const PACKET_TOO_BIG: u32 = 11009;
    pub const REQ_TIMED_OUT: u32 = 11010;
    pub const BAD_REQ: u32 = 11011;
    pub const BAD_ROUTE: u32 = 11012;
    pub const TTL_EXPIRED_TRANSIT: u32 = 11013;
    pub const TTL_EXPIRED_REASSEM: u32 = 11014;
    pub const PARAM_PROBLEM: u32 = 11015;
    pub const SOURCE_QUENCH: u32 = 11016;
    pub const BAD_DESTINATION: u32 = 11018;
    /// IPv6's "destination unreachable" (no further detail), "time
    /// exceeded" and a header error.
    pub const DEST_UNREACHABLE: u32 = 11040;
    pub const TIME_EXCEEDED: u32 = 11041;
    pub const BAD_HEADER: u32 = 11042;
    pub const GENERAL_FAILURE: u32 = 11050;
}

// Piece 6: Winsock's asynchronous calls and mswsock.

/// in: [`EventSelect`]. WSAEventSelect (and WSAAsyncSelect's part in the
/// kernel: the socket made non-blocking, and inherited by accepted
/// sockets). A mask of 0 ends the selection; the socket stays
/// non-blocking. While a socket is selected, FIONBIO 0 is refused.
pub const EVENT_SELECT: u32 = code(15);
/// in: u64, an event handle to reset, or 0. out: [`NetworkEvents`]: the
/// network events recorded of those selected (each reported once).
pub const ENUM_EVENTS: u32 = code(16);
/// AcceptEx, on the listener. in: [`AcceptInto`]. Pending (always) until a
/// connection comes for the accept socket, and with `recv_len` until its
/// first data (or its end) came too. Information: bytes received. The
/// buffer gets the data, then the local address in a slot of `local_len`
/// bytes, then the peer's in one of `remote_len`.
pub const ACCEPT_INTO: u32 = code(17);
/// ConnectEx, on a bound socket. in: [`ConnectData`] followed by the
/// SOCKADDR. Pending (always) until connected and the data handed to the
/// connection. Information: bytes of data sent.
pub const CONNECT_EX: u32 = code(18);
/// DisconnectEx. in: [`Disconnect`]. Ends sending; with
/// [`TF_REUSE_SOCKET`] waits until the connection has closed at both ends,
/// then the socket can be given to AcceptEx or ConnectEx again.
/// Information: [`Disconnect::info`].
pub const DISCONNECT: u32 = code(19);
/// SIO_KEEPALIVE_VALS. in: [`KeepAlive`].
pub const KEEPALIVE_VALS: u32 = code(20);

/// Largest address buffer accepted.
pub const MAX_ADDRESS: usize = 128;
/// Size of SOCKADDR_IN.
pub const SOCKADDR_IN: usize = 16;
/// Size of SOCKADDR_IN6.
pub const SOCKADDR_IN6: usize = 28;

/// A socket's address length: SOCKADDR_IN's or SOCKADDR_IN6's.
pub const fn address_len(family: i32) -> usize {
    if family == AF_INET6 { SOCKADDR_IN6 } else { SOCKADDR_IN }
}
/// Most entries in one poll.
pub const MAX_POLL: usize = 1024;
/// Most bytes one send hands the kernel at once.
pub const MAX_SEND: usize = 64 << 20;

/// [`ACCEPT`]'s answer: the new socket's handle in the caller's process,
/// and its peer's address (the listener's address length, zeros after).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AcceptReply {
    pub handle: u64,
    pub addr: [u8; 32],
}

/// [`RECV`] and [`SEND`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Transfer {
    /// MSG_OOB 1, MSG_PEEK 2, MSG_DONTROUTE 4, MSG_WAITALL 8.
    pub flags: u32,
    /// The length of the address at `addr` (send), or 0.
    pub addr_len: u32,
    pub buffer: u64,
    pub length: u64,
    /// Send: the destination's SOCKADDR, or 0. Receive: where the
    /// sender's address goes (the socket's address length), or 0.
    pub addr: u64,
    /// Receive: an i32 that holds the size of the buffer at `addr` and
    /// gets the length written there, or 0.
    pub addr_len_ptr: u64,
}

pub const MSG_OOB: u32 = 1;
pub const MSG_PEEK: u32 = 2;
pub const MSG_DONTROUTE: u32 = 4;
pub const MSG_WAITALL: u32 = 8;
/// [`Transfer::flags`]: `buffer` is an array of `length` WSABUFs (16 bytes
/// each on x64: u32 length, padding, u64 pointer), at most [`MAX_BUFFERS`].
pub const XFER_VECTOR: u32 = 0x1000_0000;
/// [`Transfer::flags`]: an overlapped call: it waits (STATUS_PENDING) even
/// on a non-blocking socket, as Windows's overlapped calls do.
pub const XFER_OVERLAPPED: u32 = 0x2000_0000;
/// [`RECV`]'s output buffer: none, or on a datagram socket the caller's
/// WSAMSG (WSARecvMsg; its layout on x64). With the datagram, whether it
/// is there at once or comes later, the kernel writes the length of the
/// control data (a u32, 0: OpOS has none to give) and the message's flags
/// (a u32, [`message_flags`]); a request that fails or is cancelled leaves
/// both as they were (measured by `win/tests/c/sockmsx.c`).
pub const WSAMSG: usize = 56;
pub const WSAMSG_CONTROL_LEN: usize = 32;
pub const WSAMSG_FLAGS: usize = 48;
/// WSAMSG's flag for a datagram cut short.
pub const MSG_TRUNC: u32 = 0x100;

/// A WSAMSG's flags for a datagram received with `status`; None when the
/// status says that none was.
pub fn message_flags(status: i32) -> Option<u32> {
    match status {
        status::SUCCESS => Some(0),
        status::BUFFER_OVERFLOW => Some(MSG_TRUNC),
        _ => None,
    }
}

/// Most WSABUFs in one transfer.
pub const MAX_BUFFERS: usize = 1024;

/// [`SET_OPTION`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct OptionRequest {
    pub option: u32,
    pub value: i32,
}

/// The options the kernel keeps (ws2_32 maps Winsock's names, levels and
/// lengths onto these). BOOL options are 0 or 1.
pub const OPT_REUSEADDR: u32 = 1;
pub const OPT_EXCLUSIVEADDRUSE: u32 = 2;
/// l_onoff in the low 16 bits, l_linger in the high 16.
pub const OPT_LINGER: u32 = 3;
pub const OPT_RCVBUF: u32 = 4;
pub const OPT_SNDBUF: u32 = 5;
/// Milliseconds (ws2_32 does the waiting).
pub const OPT_RCVTIMEO: u32 = 6;
pub const OPT_SNDTIMEO: u32 = 7;
pub const OPT_KEEPALIVE: u32 = 8;
pub const OPT_BROADCAST: u32 = 9;
pub const OPT_NODELAY: u32 = 10;
/// The socket's pending error (a Winsock error number).
pub const OPT_ERROR: u32 = 11;
pub const OPT_OOBINLINE: u32 = 12;
pub const OPT_DEBUG: u32 = 13;
pub const OPT_DONTROUTE: u32 = 14;
/// FIONBIO.
pub const OPT_NONBLOCKING: u32 = 15;
/// Get only: FIONREAD.
pub const OPT_READABLE: u32 = 16;
/// Get only: SIOCATMARK (1: no urgent data waits).
pub const OPT_ATMARK: u32 = 17;
/// Get only: listening.
pub const OPT_ACCEPTCONN: u32 = 18;
/// IPV6_V6ONLY of an AF_INET6 socket (on by default; set only before
/// the socket is bound).
pub const OPT_V6ONLY: u32 = 19;
/// Set only: SO_UPDATE_ACCEPT_CONTEXT (the value is ignored): a socket
/// AcceptEx connected reports its names from now on.
pub const OPT_UPDATE_ACCEPT_CONTEXT: u32 = 20;
/// Set only: SO_UPDATE_CONNECT_CONTEXT, the same after ConnectEx.
pub const OPT_UPDATE_CONNECT_CONTEXT: u32 = 21;
/// Get only: SO_CONNECT_TIME, whole seconds connected, or -1.
pub const OPT_CONNECT_TIME: u32 = 22;
pub const OPT_LAST: u32 = 22;

/// [`POLL`]'s header.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PollRequest {
    /// 0: report what is ready now and never wait.
    pub wait: u32,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PollEntry {
    /// A socket of the caller's.
    pub handle: u64,
    /// The events asked for.
    pub events: u32,
    /// The events that happened (of those asked for).
    pub revents: u32,
}

/// Data to receive (or an error to report: a datagram's ICMP error).
pub const EV_RECEIVE: u32 = 0x1;
/// Urgent data (never: OpOS keeps no urgent data).
pub const EV_OOB: u32 = 0x2;
/// Room to send.
pub const EV_SEND: u32 = 0x4;
/// The peer's FIN.
pub const EV_DISCONNECT: u32 = 0x8;
/// The connection was reset or aborted.
pub const EV_ABORT: u32 = 0x10;
/// The socket was closed while the poll waited.
pub const EV_CLOSE: u32 = 0x20;
/// Connected.
pub const EV_CONNECT: u32 = 0x40;
/// A connection to accept.
pub const EV_ACCEPT: u32 = 0x80;
/// The connection failed.
pub const EV_CONNECT_FAIL: u32 = 0x100;
pub const EV_ALL: u32 = 0x1FF;
/// The entry names no socket (with [`POLL_INVALID`]; never asked for).
pub const EV_INVALID: u32 = 0x200;

/// [`EVENT_SELECT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct EventSelect {
    /// An event handle (0 with [`SELECT_ASYNC`]).
    pub event: u64,
    /// FD_* bits.
    pub mask: u32,
    pub flags: u32,
}

/// [`EventSelect::flags`]: WSAAsyncSelect (ws2_32's helper thread posts the
/// messages; the kernel only keeps the socket selected).
pub const SELECT_ASYNC: u32 = 1;

/// FD_READ and the other network events (Winsock's bits).
pub const FD_READ: u32 = 0x01;
pub const FD_WRITE: u32 = 0x02;
pub const FD_OOB: u32 = 0x04;
pub const FD_ACCEPT: u32 = 0x08;
pub const FD_CONNECT: u32 = 0x10;
pub const FD_CLOSE: u32 = 0x20;
/// Every bit WSAEventSelect takes (FD_MAX_EVENTS is 10).
pub const FD_ALL: u32 = 0x3FF;

/// [`ENUM_EVENTS`]'s answer: WSANETWORKEVENTS's layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkEvents {
    pub events: u32,
    /// The error of each event, by its bit's number.
    pub errors: [i32; 10],
}

/// [`ACCEPT_INTO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AcceptInto {
    /// The accept socket (a handle of the caller's, new and unbound).
    pub socket: u64,
    pub buffer: u64,
    pub recv_len: u32,
    pub local_len: u32,
    pub remote_len: u32,
    pub reserved: u32,
}

/// [`CONNECT_EX`]'s header (the SOCKADDR follows it).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ConnectData {
    pub data: u64,
    pub length: u64,
}

/// [`DISCONNECT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Disconnect {
    /// [`TF_REUSE_SOCKET`].
    pub flags: u32,
    pub reserved: u32,
    /// The information the request completes with (TransmitFile's bytes).
    pub info: u64,
}

/// TF_DISCONNECT and TF_REUSE_SOCKET (Windows's values).
pub const TF_DISCONNECT: u32 = 1;
pub const TF_REUSE_SOCKET: u32 = 2;

/// [`KEEPALIVE_VALS`]: struct tcp_keepalive.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct KeepAlive {
    pub on: u32,
    /// Milliseconds idle before the first probe.
    pub time: u32,
    /// Milliseconds between probes.
    pub interval: u32,
}

/// [`POLL`]'s `wait` field: bit 0 waits; with [`POLL_INVALID`] an entry
/// that names no socket reports [`EV_INVALID`] instead of failing the call
/// (WSAPoll's POLLNVAL), unless none names one.
pub const POLL_WAIT: u32 = 1;
pub const POLL_INVALID: u32 = 2;

/// [`INFO`]: what the socket is and where it stands.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub family: i32,
    pub kind: i32,
    pub protocol: i32,
    /// [`STATE_OPEN`] and the others.
    pub state: u32,
}

/// Servers and addresses [`RESOLVER`] reports at most.
pub const RESOLVER_SERVERS: usize = 8;
pub const RESOLVER_ADDRESSES: usize = 32;

/// A DNS server of an interface.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ResolverServer {
    pub iface: u32,
    /// AF_INET (2) or AF_INET6 (23); an IPv4 address is in `addr[..4]`.
    pub family: u32,
    pub addr: [u8; 16],
}

/// A usable address of an interface.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ResolverAddress {
    pub iface: u32,
    pub family: u16,
    pub prefix: u8,
    /// [`ADDRESS_LOOPBACK`].
    pub flags: u8,
    pub addr: [u8; 16],
}

/// The address is the loopback interface's.
pub const ADDRESS_LOOPBACK: u8 = 1;

/// [`RESOLVER`]'s answer. Text is ASCII, not terminated.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ResolverInfo {
    pub servers: u32,
    pub addresses: u32,
    pub host_len: u32,
    pub suffix_len: u32,
    pub server: [ResolverServer; RESOLVER_SERVERS],
    pub address: [ResolverAddress; RESOLVER_ADDRESSES],
    pub host: [u8; 64],
    pub suffix: [u8; 256],
}

impl ResolverInfo {
    pub const fn zeroed() -> ResolverInfo {
        ResolverInfo {
            servers: 0,
            addresses: 0,
            host_len: 0,
            suffix_len: 0,
            server: [ResolverServer { iface: 0, family: 0, addr: [0; 16] }; RESOLVER_SERVERS],
            address: [ResolverAddress { iface: 0, family: 0, prefix: 0, flags: 0, addr: [0; 16] }; RESOLVER_ADDRESSES],
            host: [0; 64],
            suffix: [0; 256],
        }
    }

    /// The bytes as they cross the system call (the struct has no
    /// padding).
    pub fn to_bytes(&self) -> [u8; core::mem::size_of::<ResolverInfo>()] {
        let mut b = [0u8; core::mem::size_of::<ResolverInfo>()];
        let mut at = 0;
        let mut put = |x: &[u8]| {
            b[at..at + x.len()].copy_from_slice(x);
            at += x.len();
        };
        for v in [self.servers, self.addresses, self.host_len, self.suffix_len] {
            put(&v.to_le_bytes());
        }
        for s in &self.server {
            put(&s.iface.to_le_bytes());
            put(&s.family.to_le_bytes());
            put(&s.addr);
        }
        for a in &self.address {
            put(&a.iface.to_le_bytes());
            put(&a.family.to_le_bytes());
            put(&[a.prefix, a.flags]);
            put(&a.addr);
        }
        put(&self.host);
        put(&self.suffix);
        b
    }

    pub fn from_bytes(b: &[u8; core::mem::size_of::<ResolverInfo>()]) -> ResolverInfo {
        let mut r = ResolverInfo::zeroed();
        let mut at = 0;
        let mut take = |n: usize| {
            let s = &b[at..at + n];
            at += n;
            s
        };
        let u32_of = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        r.servers = u32_of(take(4));
        r.addresses = u32_of(take(4));
        r.host_len = u32_of(take(4));
        r.suffix_len = u32_of(take(4));
        for s in r.server.iter_mut() {
            s.iface = u32_of(take(4));
            s.family = u32_of(take(4));
            s.addr.copy_from_slice(take(16));
        }
        for a in r.address.iter_mut() {
            a.iface = u32_of(take(4));
            let f = take(2);
            a.family = u16::from_le_bytes([f[0], f[1]]);
            let pf = take(2);
            a.prefix = pf[0];
            a.flags = pf[1];
            a.addr.copy_from_slice(take(16));
        }
        r.host.copy_from_slice(take(64));
        r.suffix.copy_from_slice(take(256));
        r
    }
}

const _: () = assert!(core::mem::size_of::<ResolverInfo>() == 16 + 24 * RESOLVER_SERVERS + 24 * RESOLVER_ADDRESSES + 64 + 256);

pub const STATE_OPEN: u32 = 0;
pub const STATE_BOUND: u32 = 1;
pub const STATE_LISTENING: u32 = 2;
pub const STATE_CONNECTING: u32 = 3;
pub const STATE_CONNECTED: u32 = 4;
/// A connection that failed or ended.
pub const STATE_CLOSED: u32 = 5;

/// The statuses the kernel's endpoints return (Windows's values).
pub mod status {
    pub const SUCCESS: i32 = 0;
    pub const PENDING: i32 = 0x103;
    pub const BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
    pub const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
    pub const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
    pub const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
    pub const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
    pub const BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
    pub const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
    pub const NO_MEMORY: i32 = 0xC000_0017u32 as i32;
    pub const INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
    pub const DEVICE_NOT_READY: i32 = 0xC000_00A3u32 as i32;
    pub const IO_TIMEOUT: i32 = 0xC000_00B5u32 as i32;
    pub const PIPE_DISCONNECTED: i32 = 0xC000_00B0u32 as i32;
    pub const NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
    pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
    pub const CANCELLED: i32 = 0xC000_0120u32 as i32;
    pub const CONNECTION_IN_USE: i32 = 0xC000_0108u32 as i32;
    pub const LOCAL_DISCONNECT: i32 = 0xC000_013Bu32 as i32;
    pub const REMOTE_DISCONNECT: i32 = 0xC000_013Cu32 as i32;
    pub const INVALID_CONNECTION: i32 = 0xC000_0140u32 as i32;
    pub const INVALID_BUFFER_SIZE: i32 = 0xC000_0206u32 as i32;
    pub const INVALID_ADDRESS_COMPONENT: i32 = 0xC000_0207u32 as i32;
    pub const ADDRESS_ALREADY_EXISTS: i32 = 0xC000_020Au32 as i32;
    pub const CONNECTION_RESET: i32 = 0xC000_020Du32 as i32;
    pub const CONNECTION_REFUSED: i32 = 0xC000_0236u32 as i32;
    pub const CONNECTION_ACTIVE: i32 = 0xC000_023Bu32 as i32;
    pub const NETWORK_UNREACHABLE: i32 = 0xC000_023Cu32 as i32;
    pub const HOST_UNREACHABLE: i32 = 0xC000_023Du32 as i32;
    pub const PROTOCOL_UNREACHABLE: i32 = 0xC000_023Eu32 as i32;
    pub const PORT_UNREACHABLE: i32 = 0xC000_023Fu32 as i32;
    pub const CONNECTION_ABORTED: i32 = 0xC000_0241u32 as i32;
    /// An address of a family other than AF_INET (OpOS's use: Winsock's
    /// WSAEAFNOSUPPORT).
    pub const INVALID_ADDRESS: i32 = 0xC000_0141u32 as i32;
}

/// Winsock's errors.
pub mod wsa {
    pub const WSAEINTR: i32 = 10004;
    pub const WSAEBADF: i32 = 10009;
    pub const WSAEACCES: i32 = 10013;
    pub const WSAEFAULT: i32 = 10014;
    pub const WSAEINVAL: i32 = 10022;
    pub const WSAEMFILE: i32 = 10024;
    pub const WSAEWOULDBLOCK: i32 = 10035;
    pub const WSAEINPROGRESS: i32 = 10036;
    pub const WSAEALREADY: i32 = 10037;
    pub const WSAENOTSOCK: i32 = 10038;
    pub const WSAEDESTADDRREQ: i32 = 10039;
    pub const WSAEMSGSIZE: i32 = 10040;
    pub const WSAEPROTOTYPE: i32 = 10041;
    pub const WSAENOPROTOOPT: i32 = 10042;
    pub const WSAEPROTONOSUPPORT: i32 = 10043;
    pub const WSAESOCKTNOSUPPORT: i32 = 10044;
    pub const WSAEOPNOTSUPP: i32 = 10045;
    pub const WSAEPFNOSUPPORT: i32 = 10046;
    pub const WSAEAFNOSUPPORT: i32 = 10047;
    pub const WSAEADDRINUSE: i32 = 10048;
    pub const WSAEADDRNOTAVAIL: i32 = 10049;
    pub const WSAENETDOWN: i32 = 10050;
    pub const WSAENETUNREACH: i32 = 10051;
    pub const WSAENETRESET: i32 = 10052;
    pub const WSAECONNABORTED: i32 = 10053;
    pub const WSAECONNRESET: i32 = 10054;
    pub const WSAENOBUFS: i32 = 10055;
    pub const WSAEISCONN: i32 = 10056;
    pub const WSAENOTCONN: i32 = 10057;
    pub const WSAESHUTDOWN: i32 = 10058;
    pub const WSAETIMEDOUT: i32 = 10060;
    pub const WSAECONNREFUSED: i32 = 10061;
    pub const WSAEHOSTUNREACH: i32 = 10065;
    pub const WSASYSNOTREADY: i32 = 10091;
    pub const WSAVERNOTSUPPORTED: i32 = 10092;
    pub const WSANOTINITIALISED: i32 = 10093;
    pub const WSA_IO_PENDING: i32 = 997;
    pub const WSA_IO_INCOMPLETE: i32 = 996;
    pub const WSA_OPERATION_ABORTED: i32 = 995;
    pub const WSA_INVALID_HANDLE: i32 = 6;
    pub const WSA_INVALID_PARAMETER: i32 = 87;
}

/// The Winsock error for the status of an overlapped request
/// (WSAGetOverlappedResult, completion routines): as [`wsa_error`], except
/// that a cancelled request is WSA_OPERATION_ABORTED (measured).
pub fn wsa_overlapped_error(st: i32) -> i32 {
    if st == status::CANCELLED { wsa::WSA_OPERATION_ABORTED } else { wsa_error(st) }
}

/// The Winsock error for a status an endpoint returned (WSAEINVAL for any
/// the table does not list). STATUS_CANCELLED is WSAEINTR, what a blocking
/// call that was cancelled reports.
pub fn wsa_error(st: i32) -> i32 {
    use status::*;
    use wsa::*;
    match st {
        SUCCESS => 0,
        PENDING => WSA_IO_PENDING,
        BUFFER_OVERFLOW | INVALID_BUFFER_SIZE => WSAEMSGSIZE,
        INVALID_HANDLE | OBJECT_TYPE_MISMATCH | INVALID_DEVICE_REQUEST => WSAENOTSOCK,
        ACCESS_VIOLATION | BUFFER_TOO_SMALL => WSAEFAULT,
        ACCESS_DENIED => WSAEACCES,
        NO_MEMORY | INSUFFICIENT_RESOURCES => WSAENOBUFS,
        DEVICE_NOT_READY => WSAEWOULDBLOCK,
        IO_TIMEOUT => WSAETIMEDOUT,
        PIPE_DISCONNECTED => WSAESHUTDOWN,
        NOT_SUPPORTED => WSAEOPNOTSUPP,
        CANCELLED => WSAEINTR,
        CONNECTION_IN_USE => WSAEALREADY,
        LOCAL_DISCONNECT | CONNECTION_ABORTED => WSAECONNABORTED,
        REMOTE_DISCONNECT | CONNECTION_RESET | PORT_UNREACHABLE => WSAECONNRESET,
        INVALID_CONNECTION => WSAENOTCONN,
        INVALID_ADDRESS_COMPONENT => WSAEADDRNOTAVAIL,
        ADDRESS_ALREADY_EXISTS => WSAEADDRINUSE,
        CONNECTION_REFUSED => WSAECONNREFUSED,
        CONNECTION_ACTIVE => WSAEISCONN,
        NETWORK_UNREACHABLE | PROTOCOL_UNREACHABLE => WSAENETUNREACH,
        HOST_UNREACHABLE => WSAEHOSTUNREACH,
        INVALID_ADDRESS => WSAEAFNOSUPPORT,
        _ => WSAEINVAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    /// The kernel copies these whole to user memory: no padding.
    #[test]
    fn the_structures_have_no_padding() {
        assert_eq!(size_of::<OpenPacket>(), 16);
        assert_eq!(size_of::<AcceptReply>(), 40);
        assert_eq!(size_of::<Transfer>(), 40);
        assert_eq!(size_of::<OptionRequest>(), 8);
        assert_eq!(size_of::<PollRequest>(), 8);
        assert_eq!(size_of::<PollEntry>(), 16);
        assert_eq!(size_of::<Info>(), 16);
        assert_eq!(size_of::<EventSelect>(), 16);
        assert_eq!(size_of::<NetworkEvents>(), 44);
        assert_eq!(size_of::<AcceptInto>(), 32);
        assert_eq!(size_of::<ConnectData>(), 16);
        assert_eq!(size_of::<Disconnect>(), 16);
        assert_eq!(size_of::<KeepAlive>(), 12);
    }

    #[test]
    fn codes_are_distinct_and_neither_method() {
        let all = [BIND, CONNECT, LISTEN, ACCEPT, RECV, SEND, SHUTDOWN, GET_NAME, GET_PEER, GET_OPTION, SET_OPTION, POLL, CLOSE, INFO, EVENT_SELECT, ENUM_EVENTS, ACCEPT_INTO, CONNECT_EX, DISCONNECT, KEEPALIVE_VALS, RESOLVER, NET_STATE, NET_SOCKETS, NET_ECHO, NET_WAIT_CHANGE, NET_CONFIGURE];
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a & 3, 3);
            assert_eq!(a >> 16, DEVICE_TYPE);
            assert!(all[i + 1..].iter().all(|b| b != a));
        }
    }

    #[test]
    fn statuses_map_to_winsock_errors() {
        assert_eq!(wsa_error(status::DEVICE_NOT_READY), wsa::WSAEWOULDBLOCK);
        assert_eq!(wsa_error(status::CONNECTION_REFUSED), wsa::WSAECONNREFUSED);
        assert_eq!(wsa_error(status::OBJECT_TYPE_MISMATCH), wsa::WSAENOTSOCK);
        assert_eq!(wsa_error(0x1234_5678), wsa::WSAEINVAL);
    }

    /// Every record reads back what was written, in exactly its size.
    #[test]
    fn records_round_trip() {
        let mut i = NetInterface::zeroed();
        i.index = 2;
        i.if_type = 6;
        i.luid = 0x0006_0080_0000_0000;
        i.guid = [7; 16];
        i.mac = [0x52, 0x54, 0, 0x12, 0x34, 0x56, 0, 0];
        i.mac_len = 6;
        i.mtu = 1500;
        i.flags = IF_UP | IF_DHCP;
        i.gateway = [10, 0, 2, 2];
        i.lease_expires = u64::MAX;
        i.tx_discards = 9;
        i.set_name(b"Ethernet");
        i.set_description(&[b'x'; 200]);
        i.set_suffix(b"example");
        let mut b = [0xEEu8; NetInterface::SIZE];
        i.encode(&mut b);
        assert_eq!(NetInterface::decode(&b), i);
        assert_eq!(i.description().len(), 96);
        let a = NetAddress { iface: 1, family: 23, prefix: 128, dad: 4, prefix_origin: 2, suffix_origin: 2, valid: u32::MAX, preferred: 5, addr: [1; 16] };
        let mut b = [0xEEu8; NetAddress::SIZE];
        a.encode(&mut b);
        assert_eq!(NetAddress::decode(&b), a);
        let r = NetRoute { iface: 1, family: 2, prefix: 8, origin: 1, protocol: 2, metric: 256, flags: ROUTE_LOOPBACK, valid: 1, preferred: 2, dest: [127; 16], next_hop: [3; 16] };
        let mut b = [0xEEu8; NetRoute::SIZE];
        r.encode(&mut b);
        assert_eq!(NetRoute::decode(&b), r);
        let v = NetServer { iface: 2, family: 2, origin: SERVER_DHCP, addr: [10, 0, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] };
        let mut b = [0xEEu8; NetServer::SIZE];
        v.encode(&mut b);
        assert_eq!(NetServer::decode(&b), v);
        let k = NetSocket { protocol: 6, family: 23, state: 5, pid: 44, local: [1; 16], remote: [2; 16], local_port: 80, remote_port: 50000, local_scope: 3, remote_scope: 4, created: 99 };
        let mut b = [0xEEu8; NetSocket::SIZE];
        k.encode(&mut b);
        assert_eq!(NetSocket::decode(&b), k);
        let e = EchoRequest { family: 2, timeout_ms: 4000, ttl: 128, tos: 0, flags: ECHO_DF, data_len: 32, data: 0x1234_5678_9ABC, dst: [9; 16], src: [8; 16], scope: 0 };
        let mut b = [0xEEu8; EchoRequest::SIZE];
        e.encode(&mut b);
        assert_eq!(EchoRequest::decode(&b), e);
        let e = EchoReply { status: 11010, rtt_ms: 3, ttl: 64, tos: 0, flags: 0, data_len: 32, from: [5; 16], scope: 1 };
        let mut b = [0xEEu8; EchoReply::SIZE];
        e.encode(&mut b);
        assert_eq!(EchoReply::decode(&b), e);
        let h = NetHeader { needed: 1000, interfaces: 2, addresses: 4, routes: 12, servers: 3, sockets: 0, change: 77 };
        let mut b = [0xEEu8; NetHeader::SIZE];
        h.encode(&mut b);
        assert_eq!(NetHeader::decode(&b), h);
    }
}
