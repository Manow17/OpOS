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
        let all = [BIND, CONNECT, LISTEN, ACCEPT, RECV, SEND, SHUTDOWN, GET_NAME, GET_PEER, GET_OPTION, SET_OPTION, POLL, CLOSE, INFO, EVENT_SELECT, ENUM_EVENTS, ACCEPT_INTO, CONNECT_EX, DISCONNECT, KEEPALIVE_VALS];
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
}
