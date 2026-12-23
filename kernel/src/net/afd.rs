//! AFD endpoints (Phase 6 piece 5): a socket is a file object, so a
//! SOCKET is an NT handle that works with CloseHandle, DuplicateHandle,
//! inheritance, waits, ReadFile and WriteFile and completion ports. The
//! control codes are OpOS's own (`opos_winabi::afd`); `syscall/socket.rs`
//! turns the system calls into the calls of this module, which work on
//! kernel buffers and I/O requests ([`Irp`]), so the self-tests drive them
//! with requests of their own.
//!
//! * An [`Endpoint`] holds its socket in the stack (an index with a
//!   generation: a stale one is never followed), its options, its state
//!   and the requests that wait on it. Requests that cannot finish at once
//!   (a receive with nothing there, a send beyond the buffer, an accept, a
//!   connect, a poll) are queued with the endpoint as their
//!   [`Owner`], so cancelling, completion ports, APCs and the end of a
//!   thread or process treat them as they treat a pipe's.
//! * Nothing that can wait for another process runs under the stack's
//!   lock: data is copied out under it into a kernel buffer, and requests
//!   are completed (the caller's memory written) after it is released. An
//!   endpoint's own lock (a sleeping mutex) is taken before the stack's,
//!   never after.
//! * The stack lists the sockets whose state changed; `net::with` moves
//!   them to [`note_ready`]'s list (`Stack::take_ready_into`, allocating
//!   nothing once the lists have grown), and [`service`] (run by the
//!   `net` thread after each poll and by every socket call when it is
//!   done) moves each such endpoint's requests on.
//!   An endpoint whose lock is held is left for the holder, which runs
//!   [`service`] after releasing it.
//! * A poll ([`poll`]) is one request over many endpoints: it registers on
//!   each and completes at the first change of what it waits for; a socket
//!   closed meanwhile reports EV_CLOSE.
//! * Closing: when the last handle goes the endpoint is dropped: its
//!   connection closes gracefully, or is reset with SO_LINGER {1, 0}, with
//!   data unread or with a receive still waiting (Windows resets then too,
//!   measured by `sockclose.c`); waiting receives complete with
//!   STATUS_CONNECTION_ABORTED, other requests are cancelled.
//! * Socket buffers (SO_RCVBUF and SO_SNDBUF, 64 KiB each by default, as
//!   Windows) are charged to the process that made the socket, and all
//!   sockets together to at most an eighth of memory. A UDP socket is
//!   charged what the stack lets its queue take (`udp_memory`).
//!
//! * Piece 6 adds what Winsock's asynchronous calls need ([`events`]:
//!   WSAEventSelect's network events; [`mswsock`]: AcceptEx, ConnectEx and
//!   DisconnectEx), receives and sends over several buffers, and overlapped
//!   calls, which wait even on a non-blocking socket.
//!
//! Windows's behaviour the C programs `win/tests/c/sock*.c` measured is
//! noted where it decides something.

mod events;
mod mswsock;

use crate::io::{FileIo, Irp, Owner};
use crate::mm::aspace::AddressSpace;
use crate::ntstatus::NtStatus;
use crate::proc::Process;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_net::stack::{Error, Share, SocketId, Stack, udp_memory};
use opos_net::tcp::State as Tcp;
use opos_net::stack::Family;
use opos_net::{IpAddr, Ipv4, Ipv6, SockAddr};
use opos_winabi::afd::{self as abi, status as st};

/// TCP or UDP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Open,
    Bound,
    Listening,
    /// A connect under way (a non-blocking one, or a blocking one's
    /// request is queued).
    Connecting,
    Connected,
    /// The last connect failed.
    Failed,
}

/// The options the endpoint keeps (Winsock's values, as set).
#[derive(Clone, Copy, Debug)]
struct Opts {
    reuse: bool,
    exclusive: bool,
    /// l_onoff | l_linger << 16.
    linger: u32,
    rcvbuf: i32,
    sndbuf: i32,
    rcvtimeo: i32,
    sndtimeo: i32,
    keepalive: bool,
    broadcast: bool,
    nodelay: bool,
    oobinline: bool,
    debug: bool,
    dontroute: bool,
    nonblocking: bool,
    /// SO_ERROR (a Winsock error number).
    error: i32,
    /// IPV6_V6ONLY of an AF_INET socket: kept, and nothing else
    /// (measured; an AF_INET6 socket's is the stack's).
    v6only: bool,
    /// SIO_KEEPALIVE_VALS's idle time and interval (milliseconds).
    keepalive_times: Option<(u32, u32)>,
}

/// SO_RCVBUF and SO_SNDBUF by default (measured: 65,536 each).
pub const DEFAULT_BUFFER: i32 = 65_536;
/// The most a socket's buffers count for, each.
const MAX_BUFFER: usize = 4 << 20;
/// Bytes copied out of the stack under its lock at a time.
const CHUNK: usize = 65_536;

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            reuse: false,
            exclusive: false,
            linger: 0,
            rcvbuf: DEFAULT_BUFFER,
            sndbuf: DEFAULT_BUFFER,
            rcvtimeo: 0,
            sndtimeo: 0,
            keepalive: false,
            broadcast: false,
            nodelay: false,
            oobinline: false,
            debug: false,
            dontroute: false,
            nonblocking: false,
            error: 0,
            v6only: true,
            keepalive_times: None,
        }
    }
}

impl Opts {
    fn linger_on(&self) -> bool {
        self.linger & 0xFFFF != 0
    }

    fn linger_secs(&self) -> u32 {
        self.linger >> 16
    }
}

/// What the readiness of an endpoint needs, readable without its lock.
#[derive(Clone, Copy, Debug)]
struct Flags {
    sock: Option<SocketId>,
    phase: Phase,
    shut_recv: bool,
    was_connected: bool,
    held: usize,
    /// Bytes of sends the endpoint holds for the stack, and how many it
    /// may hold before a send waits.
    queued: usize,
    limit: usize,
}

struct PendRecv {
    irp: Arc<Irp>,
    flags: u32,
    /// MSG_WAITALL: what was taken so far.
    got: Vec<u8>,
    /// Where the sender's address and its length go (UDP), or 0.
    addr: u64,
    addr_len: u64,
    /// WSARecvMsg's WSAMSG, or 0.
    message: u64,
    /// The caller's buffers (address, length) when there are several.
    vector: Option<Vec<(u64, usize)>>,
    /// AcceptEx's first receive: where the addresses go after the data.
    accept: Option<mswsock::AcceptAddrs>,
}

/// A receive's arguments (beyond its request).
pub struct RecvArgs {
    pub flags: u32,
    pub len: usize,
    /// Where a pending UDP receive's sender and its length go, or 0.
    pub addr: u64,
    pub addr_len: u64,
    /// WSARecvMsg's WSAMSG, whose control length and flags are written with
    /// the datagram, or 0.
    pub message: u64,
    pub vector: Option<Vec<(u64, usize)>>,
    /// An overlapped call: it waits even on a non-blocking socket.
    pub overlapped: bool,
}

/// What waits on a listener: an accept, or an AcceptEx.
enum PendAccept {
    Plain(Arc<Irp>),
    Into(alloc::boxed::Box<mswsock::Into>),
}

impl PendAccept {
    fn irp(&self) -> &Arc<Irp> {
        match self {
            PendAccept::Plain(irp) => irp,
            PendAccept::Into(x) => &x.irp,
        }
    }
}

/// A send the endpoint holds until the stack takes it: with its request
/// while that waits, without once the send was taken into the buffer
/// (the program was told it was sent).
struct PendSend {
    irp: Option<Arc<Irp>>,
    data: Vec<u8>,
    done: usize,
}

/// The bytes of sends held, not yet given to the stack.
fn queued(sends: &VecDeque<PendSend>) -> usize {
    sends.iter().map(|s| s.data.len() - s.done).sum()
}

/// How much the endpoint buffers: SO_SNDBUF (measured: a send is taken
/// whole, however large, while less than that is held; 4 MiB at most
/// here).
fn send_limit(o: &Opts) -> usize {
    if o.sndbuf > 0 { (o.sndbuf as usize).min(MAX_BUFFER) } else { 0 }
}

struct Inner {
    sock: Option<SocketId>,
    phase: Phase,
    /// The address an explicit bind gave (a connect after a failed one
    /// binds the new attempt there again).
    bound: Option<SockAddr>,
    opts: Opts,
    shut_recv: bool,
    shut_send: bool,
    was_connected: bool,
    connect: Option<Arc<Irp>>,
    recvs: VecDeque<PendRecv>,
    /// UDP: how many of them the stack knows of ([`Endpoint::tell_waiting`]).
    waiting: usize,
    sends: VecDeque<PendSend>,
    /// A shutdown of sending waits for the sends held.
    fin_pending: bool,
    accepts: VecDeque<PendAccept>,
    /// Connections taken from the stack that no accept took (its request
    /// was cancelled meanwhile).
    held: VecDeque<(SocketId, SockAddr)>,
    polls: Vec<Weak<PollWait>>,
    /// Pages charged for the buffers.
    pages: u64,
    /// WSAEventSelect or WSAAsyncSelect.
    select: Option<events::Select>,
    /// The network events recorded for WSAEventSelect.
    ev: events::Record,
    /// AcceptEx: the request that waits to connect this (accept) socket.
    accept_into: Option<Weak<Irp>>,
    /// A socket AcceptEx connected reports no names, and one ConnectEx
    /// connected no peer, until SO_UPDATE_ACCEPT_CONTEXT
    /// (SO_UPDATE_CONNECT_CONTEXT); measured.
    hide_name: bool,
    hide_peer: bool,
    /// ConnectEx's data, sent once connected.
    connect_data: Option<Vec<u8>>,
    /// DisconnectEx with TF_REUSE_SOCKET, waiting for both ends to close,
    /// and the information it completes with.
    disconnect: Option<(Arc<Irp>, u64)>,
    /// After DisconnectEx(TF_REUSE_SOCKET): the old peer (still reported,
    /// measured); the socket may be given to AcceptEx or ConnectEx again.
    reused: Option<SockAddr>,
    /// When the connection was made (microseconds), for SO_CONNECT_TIME.
    connected_at: Option<u64>,
}

/// A socket.
pub struct Endpoint {
    pub io: FileIo,
    pub proto: Proto,
    /// AF_INET or AF_INET6.
    pub family: i32,
    inner: Mutex<Inner>,
    flags: SpinLock<Flags>,
    me: Weak<Endpoint>,
    /// Whose commit the buffers are charged to.
    owner: Weak<AddressSpace>,
    /// The process that made it (netstat's and GetExtendedTcpTable's
    /// owner).
    pub pid: u32,
}

/// How a call on an endpoint ended.
pub enum Outcome {
    /// Done, with this status and information.
    Done(NtStatus, u64),
    /// A receive's data (and, for UDP, the sender's address).
    Data { status: NtStatus, data: Vec<u8>, from: Option<WireAddr> },
    /// A connection accepted: the new endpoint and its peer.
    Accepted(Arc<Endpoint>, WireAddr),
    /// A poll: each entry's events and how many had some.
    Polled(Vec<u32>, u32),
    /// Queued: the request completes later.
    Pending,
}

// --------------------------------------------------------- addresses ----

/// An address as a program sees it: SOCKADDR_IN or SOCKADDR_IN6.
#[derive(Clone, Copy, Debug)]
pub struct WireAddr {
    b: [u8; abi::SOCKADDR_IN6],
    len: usize,
}

impl WireAddr {
    pub fn bytes(&self) -> &[u8] {
        &self.b[..self.len]
    }
}

/// ACCEPT's answer: the handle and the peer's address.
pub fn accept_reply(handle: u64, peer: &WireAddr) -> [u8; core::mem::size_of::<abi::AcceptReply>()] {
    let mut r = [0u8; core::mem::size_of::<abi::AcceptReply>()];
    r[..8].copy_from_slice(&handle.to_le_bytes());
    r[8..8 + peer.len].copy_from_slice(peer.bytes());
    r
}

/// `a` for a socket of `family` (AF_INET or AF_INET6): SOCKADDR_IN, or
/// SOCKADDR_IN6 with an IPv4 address mapped and a link-local address's
/// interface as its scope id (`scope`).
pub fn sockaddr(a: SockAddr, family: i32, scope: u32) -> WireAddr {
    let mut b = [0u8; abi::SOCKADDR_IN6];
    b[0..2].copy_from_slice(&(family as u16).to_le_bytes());
    b[2..4].copy_from_slice(&a.port.to_be_bytes());
    if family == abi::AF_INET6 {
        let v6 = match a.addr {
            IpAddr::V4(v) => Ipv6::v4_mapped(v),
            IpAddr::V6(v) => v,
        };
        b[8..24].copy_from_slice(&v6.0);
        if v6.is_link_local() {
            b[24..28].copy_from_slice(&scope.to_le_bytes());
        }
        return WireAddr { b, len: abi::SOCKADDR_IN6 };
    }
    if let IpAddr::V4(v) = a.addr {
        b[4..8].copy_from_slice(&v.0);
    }
    WireAddr { b, len: abi::SOCKADDR_IN }
}

/// The address in a SOCKADDR buffer given to a socket of `family`: at
/// least its address length, of its family (another family:
/// STATUS_INVALID_ADDRESS, Winsock's WSAEAFNOSUPPORT). AF_UNSPEC (0)
/// gives None. An IPv4-mapped IPv6 address is the IPv4 address (a
/// dual-stack socket's).
pub fn parse_sockaddr(b: &[u8], family: i32) -> Result<Option<SockAddr>, NtStatus> {
    if b.len() > abi::MAX_ADDRESS {
        return Err(st::INVALID_PARAMETER);
    }
    if b.len() < abi::address_len(family) {
        return Err(st::BUFFER_TOO_SMALL);
    }
    let port = u16::from_be_bytes([b[2], b[3]]);
    match i32::from(u16::from_le_bytes([b[0], b[1]])) {
        0 => Ok(None),
        f if f != family => Err(st::INVALID_ADDRESS),
        abi::AF_INET => Ok(Some(SockAddr::v4(Ipv4([b[4], b[5], b[6], b[7]]), port))),
        _ => {
            let mut a = [0u8; 16];
            a.copy_from_slice(&b[8..24]);
            Ok(Some(SockAddr { addr: IpAddr::V6(Ipv6(a)).unmapped(), port }))
        }
    }
}

/// The status for a stack error. `eof`: the peer's FIN had come (a reset
/// after it is reported as an abort, as Windows does: sockclose.c).
fn status_of(e: Error, eof: bool) -> NtStatus {
    match e {
        Error::WouldBlock => st::DEVICE_NOT_READY,
        Error::NoRoute => st::NETWORK_UNREACHABLE,
        Error::AddrInUse => st::ADDRESS_ALREADY_EXISTS,
        Error::AddrNotAvailable => st::INVALID_ADDRESS_COMPONENT,
        Error::Invalid | Error::BadSocket => st::INVALID_PARAMETER,
        Error::MessageSize => st::INVALID_BUFFER_SIZE,
        Error::Access => st::ACCESS_DENIED,
        Error::NoBuffers => st::INSUFFICIENT_RESOURCES,
        Error::ConnectionReset { .. } => st::PORT_UNREACHABLE,
        Error::Unreachable { code, .. } => match code {
            0 => st::NETWORK_UNREACHABLE,
            2 => st::PROTOCOL_UNREACHABLE,
            3 => st::PORT_UNREACHABLE,
            _ => st::HOST_UNREACHABLE,
        },
        Error::Refused => st::CONNECTION_REFUSED,
        Error::Reset if eof => st::CONNECTION_ABORTED,
        Error::Reset => st::CONNECTION_RESET,
        Error::TimedOut => st::IO_TIMEOUT,
        Error::Aborted => st::CONNECTION_ABORTED,
        Error::NotConnected => st::INVALID_CONNECTION,
        Error::IsConnected => st::CONNECTION_ACTIVE,
        Error::Shutdown => st::PIPE_DISCONNECTED,
    }
}

/// The stack, or STATUS_INVALID_DEVICE_STATE's stand-in before it runs.
fn with<R>(f: impl FnOnce(&mut Stack, &mut dyn opos_net::Driver, u64) -> R) -> Result<R, NtStatus> {
    super::with(f).ok_or(st::INSUFFICIENT_RESOURCES)
}

// -------------------------------------------------------- registry ----

/// Every endpoint, by its socket in the stack.
static REGISTRY: SpinLock<Vec<(SocketId, Weak<Endpoint>)>> = SpinLock::new(Vec::new());
/// Sockets the stack said changed, not yet looked at; and whether it said
/// that any may have.
static READY: SpinLock<(Vec<SocketId>, bool)> = SpinLock::new((Vec::new(), false));
/// [`service`]'s copy of READY, kept for its memory (one service runs at a
/// time).
static TAKEN: SpinLock<Vec<SocketId>> = SpinLock::new(Vec::new());
static SERVICING: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);
/// Pages charged for all sockets' buffers.
static PAGES: AtomicU64 = AtomicU64::new(0);

fn register(id: SocketId, ep: &Weak<Endpoint>) {
    let pid = ep.upgrade().map_or(SYSTEM_PID, |e| e.pid);
    {
        let mut r = REGISTRY.lock();
        r.retain(|(_, w)| w.strong_count() > 0);
        r.push((id, ep.clone()));
    }
    OWNERS.lock().insert(id.slot(), (id, pid, crate::time::now_filetime()));
}

/// Who made the socket in each of the stack's slots that an endpoint has
/// had, and when (FILETIME): kept after the endpoint is closed, while its
/// connection finishes (Windows still lists a closed connection in
/// FIN_WAIT_2 under its process), until a socket made in the same slot
/// takes its place. At most one entry a slot, so making a socket costs a
/// lookup, however many have been made.
static OWNERS: SpinLock<BTreeMap<u32, (SocketId, u32, u64)>> = SpinLock::new(BTreeMap::new());

/// The owner and creation time of each socket in `live` (the stack's
/// sockets now) that an endpoint made. A socket is matched with
/// [`SocketId::is_or_closed`]: a connection its program closed is still
/// its program's while it finishes.
pub fn owners(live: &[SocketId]) -> Vec<(SocketId, u32, u64)> {
    let o = OWNERS.lock();
    live.iter().filter_map(|&id| o.get(&id.slot()).filter(|x| x.0.is_or_closed(id)).copied()).collect()
}

fn unregister(id: SocketId) {
    REGISTRY.lock().retain(|(i, w)| *i != id && w.strong_count() > 0);
}

fn lookup(id: SocketId) -> Option<Arc<Endpoint>> {
    REGISTRY.lock().iter().find(|(i, _)| *i == id).and_then(|(_, w)| w.upgrade())
}

/// Endpoints alive (for the shell and the tests).
pub fn count() -> usize {
    REGISTRY.lock().iter().filter(|(_, w)| w.strong_count() > 0).count()
}

/// Pages charged for socket buffers now.
pub fn charged_pages() -> u64 {
    PAGES.load(Ordering::Relaxed)
}

/// Takes the stack's list of changed sockets (from `net::with`, under the
/// stack's lock; no memory is allocated once the lists have grown).
pub fn note_ready(stack: &mut Stack) {
    let mut r = READY.lock();
    let overflow = stack.take_ready_into(&mut r.0);
    r.1 |= overflow;
}

fn note_one(id: SocketId) {
    let mut r = READY.lock();
    if !r.0.contains(&id) {
        r.0.push(id);
    }
}

/// Moves on the requests of the endpoints whose sockets changed. Safe to
/// call from anywhere that holds no endpoint's lock and not the stack's;
/// a call while another runs makes that one look again.
pub fn service() {
    // Sequentially consistent: each side stores one flag, then reads the
    // other (a releasing store may pass a later load, and a request to look
    // again would be lost).
    AGAIN.store(true, Ordering::SeqCst);
    loop {
        if SERVICING.swap(true, Ordering::SeqCst) {
            return;
        }
        drain();
        while AGAIN.swap(false, Ordering::SeqCst) {
            let mut ids = core::mem::take(&mut *TAKEN.lock());
            let all = {
                let mut r = READY.lock();
                core::mem::swap(&mut r.0, &mut ids);
                core::mem::take(&mut r.1)
            };
            let eps: Vec<Arc<Endpoint>> = if all {
                REGISTRY.lock().iter().filter_map(|(_, w)| w.upgrade()).collect()
            } else {
                ids.iter().filter_map(|&id| lookup(id)).collect()
            };
            ids.clear();
            *TAKEN.lock() = ids;
            for ep in eps {
                ep.progress();
            }
        }
        SERVICING.store(false, Ordering::SeqCst);
        // A call that came between the last look and the release.
        if !AGAIN.load(Ordering::SeqCst) {
            return;
        }
    }
}

/// Data of closed sockets the stack has yet to take (each closed once it
/// has).
struct Drain {
    sock: SocketId,
    data: Vec<u8>,
    at: usize,
}

static DRAINS: SpinLock<Vec<Drain>> = SpinLock::new(Vec::new());

/// Runs the loopback interface's queue (the `net` thread's work) before a
/// receive that found nothing waits or fails: Windows delivers on loopback
/// within the send (measured: an overlapped receive right after the
/// peer's send completes at once). Whether anything was delivered.
fn loopback_moved() -> bool {
    with(|s, d, now| {
        let queued = s.loopback_queued() > 0;
        if queued {
            s.poll(now, d);
        }
        queued
    })
    .unwrap_or(false)
}

/// Gives the stack more of the closed sockets' data.
fn drain() {
    let mut list = core::mem::take(&mut *DRAINS.lock());
    if list.is_empty() {
        return;
    }
    list.retain_mut(|dr| {
        let r = Endpoint::push(dr.sock, &dr.data, dr.at);
        match r {
            Ok(at) if at < dr.data.len() => {
                dr.at = at;
                true
            }
            _ => {
                let id = dr.sock;
                let _ = with(|s, d, now| s.tcp_close(now, d, id));
                false
            }
        }
    });
    DRAINS.lock().append(&mut list);
}

/// Bytes closed sockets still hold (the tests).
pub fn draining() -> usize {
    DRAINS.lock().iter().map(|d| d.data.len() - d.at).sum()
}

/// Asks [`service`] to look at `ep` again (its lock was held).
fn defer(ep: &Endpoint) {
    if let Some(id) = ep.flags.lock().sock {
        note_one(id);
    }
}

// ---------------------------------------------------------- charging ----

/// Pages a socket's buffers count for; `held` is what a UDP socket's
/// datagrams take now (more than its buffer after that was made smaller).
fn buffer_pages(proto: Proto, o: &Opts, held: usize) -> u64 {
    let size = |v: i32| if v > 0 { (v as usize).min(MAX_BUFFER) } else { 0 };
    let receive = match proto {
        Proto::Tcp => size(o.rcvbuf),
        Proto::Udp => udp_memory(udp_buffer(o.rcvbuf)).max(held),
    };
    (receive + size(o.sndbuf)).div_ceil(4096) as u64
}

/// The stack's buffer for a UDP socket's SO_RCVBUF: the size as set, 0 too
/// (one datagram at a time); a negative one is a very large one (measured),
/// which the stack bounds.
fn udp_buffer(v: i32) -> usize {
    v as u32 as usize
}

fn charge(owner: &Weak<AddressSpace>, pages: u64) -> Result<(), NtStatus> {
    let limit = crate::mm::pmm::stats().managed / 4096 / 8;
    PAGES
        .try_update(Ordering::AcqRel, Ordering::Acquire, |c| c.checked_add(pages).filter(|&n| n <= limit))
        .map_err(|_| st::INSUFFICIENT_RESOURCES)?;
    if let Some(a) = owner.upgrade() {
        if a.charge_kernel(pages).is_err() {
            PAGES.fetch_sub(pages, Ordering::AcqRel);
            return Err(st::INSUFFICIENT_RESOURCES);
        }
    }
    Ok(())
}

fn uncharge(owner: &Weak<AddressSpace>, pages: u64) {
    PAGES.fetch_sub(pages.min(PAGES.load(Ordering::Acquire)), Ordering::AcqRel);
    if let Some(a) = owner.upgrade() {
        a.uncharge_kernel(pages);
    }
}

/// The stack's buffer for a TCP socket's SO_RCVBUF or SO_SNDBUF: larger
/// sizes grow it; smaller ones are kept as set but leave the default (the
/// window Windows advertises does not shrink with them either).
fn stack_buffer(v: i32) -> usize {
    (v.max(DEFAULT_BUFFER) as usize).min(MAX_BUFFER)
}

// ---------------------------------------------------------- endpoints ----

/// Makes a socket of `packet`'s kind (the value of NtCreateFile's
/// extended attribute), charged to `owner`.
pub fn open(packet: abi::OpenPacket, synchronous: bool, owner: Option<&Arc<Process>>) -> Result<Arc<Endpoint>, NtStatus> {
    let proto = match (packet.family, packet.kind, packet.protocol) {
        (abi::AF_INET | abi::AF_INET6, abi::SOCK_STREAM, 0 | abi::IPPROTO_TCP) => Proto::Tcp,
        (abi::AF_INET | abi::AF_INET6, abi::SOCK_DGRAM, 0 | abi::IPPROTO_UDP) => Proto::Udp,
        _ => return Err(st::INVALID_PARAMETER),
    };
    if packet.flags != 0 {
        return Err(st::INVALID_PARAMETER);
    }
    // IPV6_V6ONLY is on by default, as on Windows.
    let family = if packet.family == abi::AF_INET6 { Family::V6 { only: true } } else { Family::V4 };
    let sock = with(|s, _, _| match proto {
        Proto::Tcp => s.tcp_open_in(family),
        Proto::Udp => s.udp_open_in(family),
    })?
    .map_err(|e| status_of(e, false))?;
    Endpoint::make(proto, packet.family, sock, Opts::default(), Phase::Open, synchronous, owner_of(owner))
}

/// Whose an endpoint made for `p` is: its address space (charged for the
/// buffers) and its process id.
fn owner_of(p: Option<&Arc<Process>>) -> (Weak<AddressSpace>, u32) {
    (p.map(|p| Arc::downgrade(&p.aspace)).unwrap_or_default(), p.map_or(SYSTEM_PID, |p| p.pid as u32))
}

/// The owner of the kernel's own sockets (Windows's System process).
pub const SYSTEM_PID: u32 = 4;

impl Endpoint {
    #[allow(clippy::too_many_arguments)]
    fn make(proto: Proto, family: i32, sock: SocketId, opts: Opts, phase: Phase, synchronous: bool, (owner, pid): (Weak<AddressSpace>, u32)) -> Result<Arc<Endpoint>, NtStatus> {
        let pages = buffer_pages(proto, &opts, 0);
        if let Err(e) = charge(&owner, pages) {
            let _ = with(|s, d, now| match proto {
                Proto::Tcp => {
                    let _ = s.tcp_abort(now, d, sock);
                    let _ = s.tcp_close(now, d, sock);
                }
                Proto::Udp => s.close(sock),
            });
            return Err(e);
        }
        let connected = phase == Phase::Connected;
        let ep = Arc::new_cyclic(|me| Endpoint {
            io: FileIo::new(synchronous),
            proto,
            family,
            inner: Mutex::new(Inner {
                sock: Some(sock),
                phase,
                bound: None,
                opts,
                shut_recv: false,
                shut_send: false,
                was_connected: connected,
                connect: None,
                recvs: VecDeque::new(),
                waiting: 0,
                sends: VecDeque::new(),
                fin_pending: false,
                accepts: VecDeque::new(),
                held: VecDeque::new(),
                polls: Vec::new(),
                pages,
                select: None,
                ev: events::Record::default(),
                accept_into: None,
                hide_name: false,
                hide_peer: false,
                connect_data: None,
                disconnect: None,
                reused: None,
                connected_at: connected.then(crate::time::now_us),
            }),
            flags: SpinLock::new(Flags { sock: Some(sock), phase, shut_recv: false, was_connected: connected, held: 0, queued: 0, limit: send_limit(&opts) }),
            me: me.clone(),
            owner,
            pid,
        });
        register(sock, &ep.me);
        Ok(ep)
    }

    fn sync(&self, i: &Inner) {
        let q = queued(&i.sends);
        *self.flags.lock() = Flags { sock: i.sock, phase: i.phase, shut_recv: i.shut_recv, was_connected: i.was_connected, held: i.held.len(), queued: q, limit: send_limit(&i.opts) };
    }

    fn owner_dyn(&self) -> Weak<dyn Owner> {
        let w: Weak<dyn Owner> = self.me.clone();
        w
    }

    /// The endpoint's state, with a connect under way brought up to date
    /// (a poll reads the stack directly, so the program may act on what
    /// it saw before the `net` thread's service came by).
    fn state(&self) -> crate::sched::MutexGuard<'_, Inner> {
        let mut i = self.inner.lock();
        if i.phase == Phase::Connecting && i.connect.is_none() {
            self.progress_connect(&mut i);
            self.sync(&i);
        }
        i
    }

    /// Tells the stack how many receives wait on a UDP socket: their
    /// datagrams do not count against SO_RCVBUF (measured: with 0, each
    /// waiting receive still gets one of a burst).
    fn tell_waiting(&self, i: &mut Inner) {
        let n = i.recvs.len();
        if let (Proto::Udp, Some(id)) = (self.proto, i.sock.filter(|_| i.waiting != n)) {
            i.waiting = n;
            let _ = with(|s, _, _| s.udp_set_waiting(id, n));
        }
    }

    /// Gives back what is charged beyond the buffers' sizes. A UDP socket
    /// keeps the datagrams it holds when SO_RCVBUF is made smaller
    /// (measured), and their charge until they are received.
    fn trim_charge(&self, i: &mut Inner) {
        if i.pages <= buffer_pages(self.proto, &i.opts, 0) {
            return;
        }
        let held = match (self.proto, i.sock) {
            (Proto::Udp, Some(id)) => with(|s, _, _| s.udp_held(id).unwrap_or(0)).unwrap_or(0),
            _ => 0,
        };
        let pages = buffer_pages(self.proto, &i.opts, held);
        if pages < i.pages {
            uncharge(&self.owner, i.pages - pages);
            i.pages = pages;
        }
    }

    /// The socket in the stack (there is always one while the endpoint
    /// lives).
    fn sock(i: &Inner) -> Result<SocketId, NtStatus> {
        i.sock.ok_or(st::INVALID_PARAMETER)
    }

    /// [`abi::Info`].
    pub fn info(&self) -> abi::Info {
        let f = *self.flags.lock();
        let state = match f.phase {
            Phase::Open => abi::STATE_OPEN,
            Phase::Bound => abi::STATE_BOUND,
            Phase::Listening => abi::STATE_LISTENING,
            Phase::Connecting => abi::STATE_CONNECTING,
            Phase::Connected => abi::STATE_CONNECTED,
            Phase::Failed => abi::STATE_CLOSED,
        };
        let (kind, protocol) = match self.proto {
            Proto::Tcp => (abi::SOCK_STREAM, abi::IPPROTO_TCP),
            Proto::Udp => (abi::SOCK_DGRAM, abi::IPPROTO_UDP),
        };
        abi::Info { family: self.family, kind, protocol, state }
    }

    /// The length of the socket's addresses (SOCKADDR_IN's or
    /// SOCKADDR_IN6's).
    pub fn address_len(&self) -> usize {
        abi::address_len(self.family)
    }

    /// `a` as the program sees it.
    fn wire(&self, a: SockAddr) -> Result<WireAddr, NtStatus> {
        let scope = match a.addr {
            IpAddr::V6(v) if v.is_link_local() => with(|s, _, _| s.scope_of(v)).unwrap_or(0),
            _ => 0,
        };
        Ok(sockaddr(a, self.family, scope))
    }

    /// A SOCKADDR the program gave.
    fn parse(&self, b: &[u8]) -> Result<Option<SockAddr>, NtStatus> {
        parse_sockaddr(b, self.family)
    }

    // ---------------------------------------------------------- bind ----

    /// BIND: the address bound.
    pub fn bind(&self, addr: &[u8]) -> Result<WireAddr, NtStatus> {
        let a = self.parse(addr)?.ok_or(st::INVALID_ADDRESS)?;
        let mut i = self.inner.lock();
        if i.phase != Phase::Open {
            return Err(st::INVALID_PARAMETER);
        }
        let id = Self::sock(&i)?;
        let share = Share { reuse: i.opts.reuse, exclusive: i.opts.exclusive };
        let proto = self.proto;
        let bound = with(|s, _, _| {
            s.set_share(id, share)?;
            match proto {
                Proto::Tcp => s.tcp_bind(id, a),
                Proto::Udp => s.udp_bind(id, a),
            }
        })?
        .map_err(|e| status_of(e, false))?;
        i.phase = Phase::Bound;
        i.bound = Some(bound);
        if proto == Proto::Udp {
            // Measured: a datagram socket's FD_WRITE comes with its bind.
            events::record(&mut i, abi::FD_WRITE, 0);
        }
        self.sync(&i);
        drop(i);
        self.wire(bound)
    }

    // -------------------------------------------------------- listen ----

    /// LISTEN with `backlog` (capped by the stack at SOMAXCONN's 200).
    pub fn listen(&self, backlog: u32) -> Result<(), NtStatus> {
        if self.proto == Proto::Udp {
            return Err(st::NOT_SUPPORTED);
        }
        let mut i = self.state();
        match i.phase {
            Phase::Bound | Phase::Listening => {}
            Phase::Connected | Phase::Connecting => return Err(st::CONNECTION_ACTIVE),
            Phase::Open | Phase::Failed => return Err(st::INVALID_PARAMETER),
        }
        let id = Self::sock(&i)?;
        let backlog = backlog.clamp(1, 0x7FFF_FFFF) as usize;
        with(|s, _, _| s.tcp_listen(id, backlog))?.map_err(|e| status_of(e, false))?;
        i.phase = Phase::Listening;
        self.sync(&i);
        Ok(())
    }

    // ------------------------------------------------------- connect ----

    /// CONNECT to the SOCKADDR in `addr`.
    pub fn connect(&self, irp: &Arc<Irp>, addr: &[u8]) -> Result<Outcome, NtStatus> {
        let to = self.parse(addr)?;
        let mut i = self.state();
        let id = Self::sock(&i)?;
        if self.proto == Proto::Udp {
            let r = with(|s, _, _| match to {
                None => s.udp_disconnect(id),
                Some(to) => {
                    if to.addr.is_unspecified() || to.port == 0 {
                        Err(Error::AddrNotAvailable)
                    } else {
                        s.udp_connect(id, to)
                    }
                }
            })?;
            r.map_err(|e| status_of(e, false))?;
            if i.phase == Phase::Open {
                i.phase = Phase::Bound;
                events::record(&mut i, abi::FD_WRITE, 0);
            }
            self.sync(&i);
            return Ok(Outcome::Done(st::SUCCESS, 0));
        }
        let to = to.ok_or(st::INVALID_ADDRESS)?;
        match i.phase {
            Phase::Listening => return Err(st::INVALID_PARAMETER),
            Phase::Connected => return Err(st::CONNECTION_ACTIVE),
            Phase::Connecting => return Err(st::CONNECTION_IN_USE),
            Phase::Open | Phase::Bound | Phase::Failed => {}
        }
        if to.addr.is_unspecified() || to.port == 0 {
            return Err(st::INVALID_ADDRESS_COMPONENT);
        }
        // A socket whose connect failed tries again with a new connection
        // (measured: the second connect is under way, WSAEWOULDBLOCK).
        let id = if i.phase == Phase::Failed { self.renew(&mut i)? } else { id };
        let o = i.opts;
        with(|s, d, now| {
            let _ = s.tcp_set_nodelay(id, o.nodelay);
            set_keepalive(s, now, id, &o);
            // Only sizes the program set (they end the stack's own tuning
            // of the buffers, as setting SO_RCVBUF does on Windows).
            if o.rcvbuf != DEFAULT_BUFFER || o.sndbuf != DEFAULT_BUFFER {
                let _ = s.tcp_set_buffers(id, stack_buffer(o.rcvbuf), stack_buffer(o.sndbuf));
            }
            s.tcp_connect(now, d, id, to)
        })?
        .map_err(|e| status_of(e, false))?;
        i.phase = Phase::Connecting;
        self.sync(&i);
        if i.opts.nonblocking {
            return Err(st::DEVICE_NOT_READY);
        }
        irp.set_owner(self.owner_dyn());
        i.connect = Some(irp.clone());
        drop(i);
        // It may have connected already (or failed).
        self.progress();
        Ok(Outcome::Pending)
    }

    /// A new connection in the stack in place of one that failed, bound
    /// where the old one was bound by the program.
    fn renew(&self, i: &mut Inner) -> Result<SocketId, NtStatus> {
        let old = Self::sock(i)?;
        let share = Share { reuse: i.opts.reuse, exclusive: i.opts.exclusive };
        let bound = i.bound;
        let id = with(|s, d, now| {
            let family = s.family(old)?;
            let _ = s.tcp_close(now, d, old);
            let id = s.tcp_open_in(family)?;
            let _ = s.set_share(id, share);
            if let Some(b) = bound {
                if let Err(e) = s.tcp_bind(id, b) {
                    s.close(id);
                    return Err(e);
                }
            }
            Ok(id)
        })?
        .map_err(|e| status_of(e, false))?;
        unregister(old);
        i.sock = Some(id);
        register(id, &self.me);
        Ok(id)
    }

    // -------------------------------------------------------- accept ----

    /// ACCEPT: a connection now, or a request that waits for one.
    pub fn accept(&self, irp: &Arc<Irp>, owner: Option<&Arc<Process>>) -> Result<Outcome, NtStatus> {
        if self.proto == Proto::Udp {
            return Err(st::NOT_SUPPORTED);
        }
        let mut i = self.inner.lock();
        if i.phase != Phase::Listening {
            return Err(st::INVALID_PARAMETER);
        }
        if i.accepts.is_empty() {
            let next = self.next_connection(&mut i);
            // An accept re-enables FD_ACCEPT (while more wait).
            events::after_accept(self, &mut i);
            if let Some((child, from)) = next? {
                let ep = self.child(&i, child, owner_of(owner))?;
                self.sync(&i);
                return Ok(Outcome::Accepted(ep, self.wire(from)?));
            }
        }
        if i.opts.nonblocking {
            return Err(st::DEVICE_NOT_READY);
        }
        irp.set_owner(self.owner_dyn());
        i.accepts.push_back(PendAccept::Plain(irp.clone()));
        Ok(Outcome::Pending)
    }

    /// The next connection from the listener's queue (one held back first).
    fn next_connection(&self, i: &mut Inner) -> Result<Option<(SocketId, SockAddr)>, NtStatus> {
        if let Some(c) = i.held.pop_front() {
            return Ok(Some(c));
        }
        let id = Self::sock(i)?;
        match with(|s, _, _| s.tcp_accept(id))? {
            Ok(c) => Ok(Some(c)),
            Err(Error::WouldBlock) => Ok(None),
            Err(e) => Err(status_of(e, false)),
        }
    }

    /// The endpoint of an accepted connection: the listener's options and
    /// selection (WSAEventSelect's or WSAAsyncSelect's, measured).
    fn child(&self, i: &Inner, sock: SocketId, owner: (Weak<AddressSpace>, u32)) -> Result<Arc<Endpoint>, NtStatus> {
        let mut o = i.opts;
        o.error = 0;
        let ep = Endpoint::make(Proto::Tcp, self.family, sock, o, Phase::Connected, false, owner)?;
        let _ = with(|s, _, now| {
            let _ = s.tcp_set_nodelay(sock, o.nodelay);
            set_keepalive(s, now, sock, &o);
        });
        if let Some(sel) = &i.select {
            let mut c = ep.inner.lock();
            c.select = Some(sel.clone());
            events::start(&ep, &mut c);
            ep.sync(&c);
        }
        Ok(ep)
    }

    // ------------------------------------------------------- receive ----

    /// RECV of up to `a.len` bytes into `irp`'s buffer (or `a.vector`'s).
    pub fn recv(&self, irp: &Arc<Irp>, a: RecvArgs) -> Result<Outcome, NtStatus> {
        let mut i = self.state();
        let r = self.recv_in(&mut i, irp, a);
        // Any receive re-enables FD_READ (and records it again while data
        // is left; measured, a peek too).
        events::after_read(self, &mut i);
        r
    }

    fn recv_in(&self, i: &mut Inner, irp: &Arc<Irp>, a: RecvArgs) -> Result<Outcome, NtStatus> {
        let (flags, len) = (a.flags, a.len);
        let known = abi::MSG_OOB | abi::MSG_PEEK | abi::MSG_WAITALL;
        if flags & !known != 0 {
            return Err(st::NOT_SUPPORTED);
        }
        let nonblocking = i.opts.nonblocking && !a.overlapped;
        let pend = |i: &mut Inner, got: Vec<u8>, a: RecvArgs| {
            irp.set_owner(self.owner_dyn());
            i.recvs.push_back(PendRecv { irp: irp.clone(), flags, got, addr: a.addr, addr_len: a.addr_len, message: a.message, vector: a.vector, accept: None });
            self.tell_waiting(i);
            Ok(Outcome::Pending)
        };
        match self.proto {
            Proto::Udp => {
                // Measured: MSG_OOB and MSG_WAITALL are refused on UDP.
                if flags & (abi::MSG_OOB | abi::MSG_WAITALL) != 0 {
                    return Err(st::NOT_SUPPORTED);
                }
                if i.phase == Phase::Open {
                    return Err(st::INVALID_PARAMETER);
                }
                if i.shut_recv {
                    return Err(st::PIPE_DISCONNECTED);
                }
                if i.recvs.is_empty() {
                    let mut taken = self.udp_take(i, flags, len)?;
                    if taken.is_none() && loopback_moved() {
                        taken = self.udp_take(i, flags, len)?;
                    }
                    match taken {
                        Some(o) => return Ok(o),
                        None if nonblocking => return Err(st::DEVICE_NOT_READY),
                        None => {}
                    }
                } else if nonblocking {
                    return Err(st::DEVICE_NOT_READY);
                }
            }
            Proto::Tcp => {
                if !matches!(i.phase, Phase::Connected) {
                    return Err(st::INVALID_CONNECTION);
                }
                if flags & abi::MSG_OOB != 0 {
                    return Err(st::INVALID_PARAMETER);
                }
                if i.recvs.is_empty() {
                    let mut taken = self.tcp_take(i, flags, len)?;
                    if matches!(taken, Taken::Block) && loopback_moved() {
                        taken = self.tcp_take(i, flags, len)?;
                    }
                    match taken {
                        Taken::Data(d) if flags & abi::MSG_WAITALL != 0 && d.len() < len && !nonblocking => return pend(i, d, a),
                        Taken::Data(d) => return Ok(Outcome::Data { status: st::SUCCESS, data: d, from: None }),
                        Taken::Eof => return Ok(Outcome::Data { status: st::SUCCESS, data: Vec::new(), from: None }),
                        Taken::Block if nonblocking => return Err(st::DEVICE_NOT_READY),
                        Taken::Block => {}
                    }
                } else if nonblocking {
                    return Err(st::DEVICE_NOT_READY);
                }
            }
        }
        pend(i, Vec::new(), a)
    }

    /// Takes (or peeks at) up to `len` bytes of a connection.
    fn tcp_take(&self, i: &mut Inner, flags: u32, len: usize) -> Result<Taken, NtStatus> {
        let shut = i.shut_recv;
        let id = Self::sock(i)?;
        let n = len.min(CHUNK);
        let mut buf = alloc::vec![0u8; n];
        let r = with(|s, d, now| {
            let Some(c) = s.tcp_conn(id) else { return Err(st::INVALID_CONNECTION) };
            let (unread, eof) = (c.unread(), c.at_eof());
            // A reset throws away what was not read (measured: the data
            // sent before a reset is never received).
            if let Some(e) = c.error {
                return Err(status_of(e, eof));
            }
            // Measured: after SD_RECEIVE a receive fails, unless data came
            // meanwhile (that aborted the connection: the error above).
            if shut {
                if unread > 0 {
                    let _ = s.tcp_abort(now, d, id);
                    return Err(st::CONNECTION_ABORTED);
                }
                return Err(st::PIPE_DISCONNECTED);
            }
            if unread == 0 {
                return Ok(if eof { Taken::Eof } else { Taken::Block });
            }
            if n == 0 {
                return Ok(Taken::Data(Vec::new()));
            }
            let got = if flags & abi::MSG_PEEK != 0 { s.tcp_peek(id, &mut buf) } else { s.tcp_recv(now, d, id, &mut buf) };
            match got {
                Ok(k) => {
                    buf.truncate(k);
                    Ok(Taken::Data(core::mem::take(&mut buf)))
                }
                Err(Error::WouldBlock) => Ok(Taken::Block),
                Err(e) => Err(status_of(e, eof)),
            }
        })?;
        r
    }

    /// The next datagram (or the ICMP error left for it), if any.
    fn udp_take(&self, i: &mut Inner, flags: u32, len: usize) -> Result<Option<Outcome>, NtStatus> {
        let id = Self::sock(i)?;
        let r = with(|s, _, _| if flags & abi::MSG_PEEK != 0 { s.udp_peek(id) } else { s.udp_recv(id) })?;
        self.trim_charge(i);
        match r {
            Ok(dg) => {
                let from = self.wire(SockAddr { addr: dg.from, port: dg.port })?;
                let mut data = dg.data;
                let status = if data.len() > len { st::BUFFER_OVERFLOW } else { st::SUCCESS };
                data.truncate(len);
                Ok(Some(Outcome::Data { status, data, from: Some(from) }))
            }
            Err(Error::WouldBlock) => Ok(None),
            // The address of the host that sent the error (measured: the
            // address is filled in).
            Err(e @ (Error::ConnectionReset { from } | Error::Unreachable { from, .. })) => {
                Ok(Some(Outcome::Data { status: status_of(e, false), data: Vec::new(), from: Some(self.wire(SockAddr { addr: from, port: 0 })?) }))
            }
            Err(e) => Err(status_of(e, false)),
        }
    }

    // ---------------------------------------------------------- send ----

    /// SEND of `data` (to `to`, a SOCKADDR, for UDP); `overlapped`: the
    /// request waits even on a non-blocking socket.
    pub fn send(&self, irp: &Arc<Irp>, flags: u32, data: Vec<u8>, to: Option<&[u8]>, overlapped: bool) -> Result<Outcome, NtStatus> {
        if flags & !(abi::MSG_OOB | abi::MSG_DONTROUTE) != 0 {
            return Err(st::NOT_SUPPORTED);
        }
        // OpOS sends no urgent data (measured: refused on UDP).
        if flags & abi::MSG_OOB != 0 {
            return Err(st::NOT_SUPPORTED);
        }
        let mut i = self.state();
        let r = self.send_in(&mut i, irp, data, to, overlapped);
        if matches!(r, Err(st::DEVICE_NOT_READY)) {
            // FD_WRITE comes again once there is room.
            events::send_blocked(&mut i);
        }
        r
    }

    fn send_in(&self, i: &mut Inner, irp: &Arc<Irp>, data: Vec<u8>, to: Option<&[u8]>, overlapped: bool) -> Result<Outcome, NtStatus> {
        let id = Self::sock(i)?;
        if self.proto == Proto::Udp {
            if i.shut_send {
                return Err(st::PIPE_DISCONNECTED);
            }
            let dst = to.map(|t| self.parse(t)).transpose()?.flatten();
            let n = with(|s, d, now| {
                let to = match dst {
                    Some(t) => t,
                    None => s.udp_remote(id)?.ok_or(Error::NotConnected)?,
                };
                if to.addr.is_unspecified() {
                    return Err(Error::AddrNotAvailable);
                }
                s.udp_send_to(now, d, id, to, &data)
            })?
            .map_err(|e| status_of(e, false))?;
            if i.phase == Phase::Open {
                i.phase = Phase::Bound;
                events::record(i, abi::FD_WRITE, 0);
                self.sync(i);
            }
            return Ok(Outcome::Done(st::SUCCESS, n as u64));
        }
        // Measured: while DisconnectEx(TF_REUSE_SOCKET) waits, the socket
        // is not connected.
        if i.phase != Phase::Connected || i.disconnect.is_some() {
            return Err(st::INVALID_CONNECTION);
        }
        if i.shut_send {
            return Err(st::PIPE_DISCONNECTED);
        }
        let total = data.len();
        let mut done = 0;
        if total == 0 {
            return Ok(Outcome::Done(st::SUCCESS, 0));
        }
        if i.sends.is_empty() {
            done = Self::push(id, &data, 0)?;
        }
        if done == total {
            return Ok(Outcome::Done(st::SUCCESS, total as u64));
        }
        // The rest is held for the stack while the endpoint holds less
        // than SO_SNDBUF (measured: a non-blocking send of 4,000,000 bytes
        // is taken whole, the next refused until the peer reads).
        let limit = send_limit(&i.opts);
        if queued(&i.sends) >= limit {
            self.settle(i);
            if i.sends.is_empty() {
                done = Self::push(id, &data, done)?;
                if done == total {
                    return Ok(Outcome::Done(st::SUCCESS, total as u64));
                }
            }
        }
        if queued(&i.sends) < limit && total - done <= MAX_BUFFER {
            i.sends.push_back(PendSend { irp: None, data, done });
            self.sync(i);
            return Ok(Outcome::Done(st::SUCCESS, total as u64));
        }
        if i.opts.nonblocking && !overlapped {
            if done > 0 {
                return Ok(Outcome::Done(st::SUCCESS, done as u64));
            }
            return Err(st::DEVICE_NOT_READY);
        }
        irp.set_owner(self.owner_dyn());
        i.sends.push_back(PendSend { irp: Some(irp.clone()), data, done });
        self.sync(i);
        Ok(Outcome::Pending)
    }

    /// Lets the loopback interface's queue run (it is the `net` thread's
    /// work) and gives the stack what it then takes, until nothing more
    /// moves: Windows delivers on loopback within the send, so a sender
    /// there fills the peer's buffer before its own is full.
    fn settle(&self, i: &mut Inner) {
        for _ in 0..16 {
            let before = queued(&i.sends);
            let _ = with(|s, d, now| s.poll(now, d));
            self.progress_sends(i);
            if queued(&i.sends) == before {
                break;
            }
        }
        self.sync(i);
    }

    /// Hands the stack as much of `data[from..]` as it takes; returns where
    /// it stopped.
    fn push(id: SocketId, data: &[u8], from: usize) -> Result<usize, NtStatus> {
        with(|s, d, now| {
            let mut at = from;
            while at < data.len() {
                if let Some(c) = s.tcp_conn(id) {
                    if let Some(e) = c.error {
                        return Err(status_of(e, c.at_eof()));
                    }
                }
                match s.tcp_send(now, d, id, &data[at..]) {
                    Ok(0) | Err(Error::WouldBlock) => break,
                    Ok(k) => at += k,
                    Err(e) => return Err(status_of(e, false)),
                }
            }
            Ok(at)
        })?
    }

    // ------------------------------------------------------ shutdown ----

    /// SHUTDOWN: 0 receive, 1 send, 2 both.
    pub fn shutdown(&self, how: u32) -> Result<(), NtStatus> {
        if how > 2 {
            return Err(st::INVALID_PARAMETER);
        }
        let mut i = self.state();
        let id = Self::sock(&i)?;
        if self.proto == Proto::Tcp && i.phase != Phase::Connected {
            return Err(st::INVALID_CONNECTION);
        }
        if how != 1 {
            i.shut_recv = true;
        }
        if how != 0 && !i.shut_send {
            i.shut_send = true;
            if self.proto == Proto::Tcp {
                if i.sends.is_empty() {
                    let _ = with(|s, d, now| s.tcp_shutdown(now, d, id));
                } else {
                    i.fin_pending = true;
                }
            }
        }
        self.sync(&i);
        drop(i);
        self.progress();
        Ok(())
    }

    // --------------------------------------------------------- names ----

    /// GET_NAME: the socket's own address.
    pub fn name(&self) -> Result<WireAddr, NtStatus> {
        let i = self.inner.lock();
        if i.phase == Phase::Open || i.hide_name {
            return Err(st::INVALID_PARAMETER);
        }
        let id = Self::sock(&i)?;
        let a = match self.proto {
            Proto::Tcp => with(|s, _, _| s.tcp_info(id).ok().and_then(|t| t.local))?.or(i.bound),
            Proto::Udp => with(|s, _, _| s.udp_local(id).ok().flatten())?,
        };
        drop(i);
        self.wire(a.ok_or(st::INVALID_PARAMETER)?)
    }

    /// GET_PEER: the peer's address.
    pub fn peer(&self) -> Result<WireAddr, NtStatus> {
        let i = self.state();
        if i.hide_peer {
            return Err(st::INVALID_CONNECTION);
        }
        if let Some(old) = i.reused {
            return self.wire(old);
        }
        let id = Self::sock(&i)?;
        let a = match self.proto {
            Proto::Tcp if i.phase == Phase::Connected => with(|s, _, _| s.tcp_info(id).ok().and_then(|t| t.remote))?,
            Proto::Tcp => None,
            Proto::Udp => with(|s, _, _| s.udp_remote(id).ok().flatten())?,
        };
        drop(i);
        self.wire(a.ok_or(st::INVALID_CONNECTION)?)
    }

    // ------------------------------------------------------- options ----

    /// GET_OPTION.
    pub fn get_option(&self, option: u32) -> Result<i32, NtStatus> {
        let i = self.state();
        let o = &i.opts;
        let b = |v: bool| i32::from(v);
        Ok(match option {
            abi::OPT_REUSEADDR => b(o.reuse),
            abi::OPT_EXCLUSIVEADDRUSE => b(o.exclusive),
            abi::OPT_LINGER => o.linger as i32,
            abi::OPT_RCVBUF => o.rcvbuf,
            abi::OPT_SNDBUF => o.sndbuf,
            abi::OPT_RCVTIMEO => o.rcvtimeo,
            abi::OPT_SNDTIMEO => o.sndtimeo,
            abi::OPT_KEEPALIVE => b(o.keepalive),
            abi::OPT_BROADCAST => b(o.broadcast),
            abi::OPT_NODELAY => b(o.nodelay),
            abi::OPT_ERROR => o.error,
            abi::OPT_OOBINLINE => b(o.oobinline),
            abi::OPT_DEBUG => b(o.debug),
            abi::OPT_DONTROUTE => b(o.dontroute),
            abi::OPT_NONBLOCKING => b(o.nonblocking),
            abi::OPT_ACCEPTCONN => b(i.phase == Phase::Listening),
            abi::OPT_V6ONLY => {
                let id = Self::sock(&i)?;
                match with(|s, _, _| s.family(id))? {
                    Ok(Family::V6 { only }) => b(only),
                    Ok(Family::V4) => b(o.v6only),
                    Err(e) => return Err(status_of(e, false)),
                }
            }
            abi::OPT_CONNECT_TIME => match (i.phase, i.connected_at) {
                (Phase::Connected, Some(t)) => ((crate::time::now_us().saturating_sub(t)) / 1_000_000).min(i32::MAX as u64) as i32,
                _ => -1,
            },
            abi::OPT_ATMARK => match self.proto {
                Proto::Tcp => 1,
                Proto::Udp => return Err(st::INVALID_PARAMETER),
            },
            abi::OPT_READABLE => {
                let id = Self::sock(&i)?;
                let n = match (self.proto, i.phase) {
                    // Measured: at most SO_RCVBUF, though more may be held.
                    (Proto::Udp, _) => with(|s, _, _| s.udp_queued(id).unwrap_or(0))?.min(udp_buffer(o.rcvbuf)),
                    (Proto::Tcp, Phase::Connected) => with(|s, _, _| s.tcp_info(id).map(|t| t.unread).unwrap_or(0))?,
                    _ => 0,
                };
                n.min(i32::MAX as usize) as i32
            }
            _ => return Err(st::INVALID_PARAMETER),
        })
    }

    /// SET_OPTION.
    pub fn set_option(&self, option: u32, value: i32) -> Result<(), NtStatus> {
        let mut i = self.inner.lock();
        let on = value != 0;
        let id = Self::sock(&i)?;
        let proto = self.proto;
        match option {
            // Measured: one may not be set while the other is.
            abi::OPT_REUSEADDR if on && i.opts.exclusive => return Err(st::INVALID_PARAMETER),
            abi::OPT_EXCLUSIVEADDRUSE if on && i.opts.reuse => return Err(st::INVALID_PARAMETER),
            abi::OPT_REUSEADDR => i.opts.reuse = on,
            abi::OPT_EXCLUSIVEADDRUSE => i.opts.exclusive = on,
            abi::OPT_LINGER => i.opts.linger = value as u32,
            abi::OPT_RCVBUF | abi::OPT_SNDBUF => {
                let mut o = i.opts;
                if option == abi::OPT_RCVBUF {
                    o.rcvbuf = value;
                } else {
                    o.sndbuf = value;
                }
                // More is charged before the stack may use it, less given
                // back once it no longer does.
                let pages = buffer_pages(proto, &o, 0);
                if pages > i.pages {
                    charge(&self.owner, pages - i.pages)?;
                    i.pages = pages;
                }
                i.opts = o;
                let _ = with(|s, _, _| match proto {
                    Proto::Tcp => s.tcp_set_buffers(id, stack_buffer(o.rcvbuf), stack_buffer(o.sndbuf)),
                    Proto::Udp => s.udp_set_rcvbuf(id, udp_buffer(o.rcvbuf)),
                });
                self.trim_charge(&mut i);
            }
            abi::OPT_RCVTIMEO => i.opts.rcvtimeo = value,
            abi::OPT_SNDTIMEO => i.opts.sndtimeo = value,
            abi::OPT_KEEPALIVE => {
                i.opts.keepalive = on;
                if proto == Proto::Tcp {
                    let o = i.opts;
                    let _ = with(|s, _, now| set_keepalive(s, now, id, &o));
                }
            }
            abi::OPT_BROADCAST => {
                i.opts.broadcast = on;
                if proto == Proto::Udp {
                    let _ = with(|s, _, _| s.udp_set_broadcast(id, on));
                }
            }
            abi::OPT_NODELAY => {
                i.opts.nodelay = on;
                if proto == Proto::Tcp {
                    let _ = with(|s, _, _| s.tcp_set_nodelay(id, on));
                }
            }
            abi::OPT_ERROR => i.opts.error = value,
            abi::OPT_OOBINLINE => i.opts.oobinline = on,
            abi::OPT_DEBUG => i.opts.debug = on,
            abi::OPT_DONTROUTE => i.opts.dontroute = on,
            // Measured: a selected socket stays non-blocking.
            abi::OPT_NONBLOCKING if !on && i.select.is_some() => return Err(st::INVALID_PARAMETER),
            abi::OPT_NONBLOCKING => i.opts.nonblocking = on,
            abi::OPT_V6ONLY if self.family != abi::AF_INET6 => i.opts.v6only = on,
            abi::OPT_V6ONLY => with(|s, _, _| s.set_v6only(id, on))?.map_err(|e| status_of(e, false))?,
            abi::OPT_UPDATE_ACCEPT_CONTEXT => {
                i.hide_name = false;
                i.hide_peer = false;
            }
            abi::OPT_UPDATE_CONNECT_CONTEXT => i.hide_peer = false,
            _ => return Err(st::INVALID_PARAMETER),
        }
        Ok(())
    }

    // --------------------------------------------------------- close ----

    /// CLOSE: with SO_LINGER on and a timeout, waits (up to it) for the
    /// data queued to be sent and acknowledged; if it is not, the
    /// connection will be reset when the socket closes.
    pub fn linger_close(&self) -> Result<(), NtStatus> {
        let (id, secs) = {
            let i = self.inner.lock();
            if self.proto != Proto::Tcp || !i.opts.linger_on() || i.opts.linger_secs() == 0 || i.phase != Phase::Connected {
                return Ok(());
            }
            (Self::sock(&i)?, i.opts.linger_secs())
        };
        // Measured: closesocket returns at once when what is left fits the
        // transport's buffer, and the data goes on after it; so the wait
        // is for the sends the endpoint still holds.
        let sent = super::wait_for(u64::from(secs) * 1000, |s, _, _| match s.tcp_info(id) {
            Ok(t) if self.flags.lock().queued > 0 && t.error.is_none() && t.state != Tcp::Closed => {
                if crate::proc::current_killed() { Some(false) } else { None }
            }
            _ => Some(true),
        });
        if sent != Some(true) {
            // Out of time: abortive.
            self.inner.lock().opts.linger = 1;
        }
        Ok(())
    }

    // ------------------------------------------------------ progress ----

    /// Moves on the requests that wait on this endpoint, then the polls.
    fn progress(&self) {
        let Some(mut i) = self.inner.try_lock() else {
            defer(self);
            return;
        };
        if self.proto == Proto::Tcp {
            self.progress_connect(&mut i);
            self.progress_accepts(&mut i);
            // Data that comes after a shutdown of the receive side ends the
            // connection (measured: the receive then reports an abort).
            if i.shut_recv && i.phase == Phase::Connected {
                if let Some(id) = i.sock {
                    let _ = with(|s, d, now| {
                        if s.tcp_conn(id).is_some_and(|c| c.unread() > 0 && c.error.is_none()) {
                            let _ = s.tcp_abort(now, d, id);
                        }
                    });
                }
            }
            self.progress_sends(&mut i);
            mswsock::progress_disconnect(self, &mut i);
        }
        self.progress_recvs(&mut i);
        self.tell_waiting(&mut i);
        events::observe(self, &mut i);
        self.sync(&i);
        let polls: Vec<Weak<PollWait>> = i.polls.clone();
        drop(i);
        for p in polls {
            if let Some(p) = p.upgrade() {
                p.evaluate();
            }
        }
    }

    fn progress_connect(&self, i: &mut Inner) {
        if i.phase != Phase::Connecting {
            return;
        }
        let Some(id) = i.sock else { return };
        let Ok(r) = with(|s, _, _| s.tcp_info(id).ok().map(|t| (t.state, t.error))) else { return };
        let outcome = match r {
            Some((Tcp::SynSent | Tcp::SynReceived, _)) => return,
            Some((Tcp::Closed, e)) => Err(status_of(e.unwrap_or(Error::Refused), false)),
            Some(_) => Ok(()),
            None => Err(st::INVALID_CONNECTION),
        };
        match outcome {
            Ok(()) => {
                i.phase = Phase::Connected;
                i.was_connected = true;
                i.connected_at = Some(crate::time::now_us());
                // Measured: FD_CONNECT, then FD_WRITE.
                events::record(i, abi::FD_CONNECT, 0);
                events::record(i, abi::FD_WRITE, 0);
                // ConnectEx's data goes now; its request reports it sent.
                let sent = match i.connect_data.take() {
                    Some(d) => {
                        let n = d.len();
                        let done = Self::push(id, &d, 0).unwrap_or(0);
                        if done < n {
                            i.sends.push_back(PendSend { irp: None, data: d, done });
                        }
                        n as u64
                    }
                    None => 0,
                };
                if let Some(irp) = i.connect.take() {
                    irp.complete(st::SUCCESS, &[], sent);
                }
            }
            Err(e) => {
                i.phase = Phase::Failed;
                i.connect_data = None;
                events::record(i, abi::FD_CONNECT, abi::wsa_error(e));
                match i.connect.take() {
                    Some(irp) => {
                        irp.complete(e, &[], 0);
                    }
                    // A non-blocking connect leaves its error in SO_ERROR
                    // (measured; a blocking one does not).
                    None => i.opts.error = abi::wsa_error(e),
                }
            }
        }
    }

    fn progress_accepts(&self, i: &mut Inner) {
        let mut took = false;
        while let Some(front) = i.accepts.front() {
            let irp = front.irp().clone();
            let next = match self.next_connection(i) {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => {
                    i.accepts.pop_front();
                    irp.complete(e, &[], 0);
                    continue;
                }
            };
            took = true;
            let Some(PendAccept::Plain(_)) = i.accepts.front() else {
                let Some(PendAccept::Into(into)) = i.accepts.pop_front() else { unreachable!() };
                mswsock::accept_into_done(self, i, *into, next);
                continue;
            };
            i.accepts.pop_front();
            let p = irp.process();
            let ep = match self.child(i, next.0, owner_of(p.as_ref())) {
                Ok(ep) => ep,
                Err(e) => {
                    irp.complete(e, &[], 0);
                    continue;
                }
            };
            let handle = match &p {
                Some(p) => match crate::syscall::insert_socket(p, ep) {
                    Ok(h) => h,
                    Err(e) => {
                        irp.complete(e, &[], 0);
                        continue;
                    }
                },
                // The kernel's own request (the self-tests): the
                // connection is closed with the endpoint.
                None => 0,
            };
            let peer = match self.wire(next.1) {
                Ok(a) => a,
                Err(e) => {
                    irp.complete(e, &[], 0);
                    continue;
                }
            };
            let reply = accept_reply(handle, &peer);
            irp.complete(st::SUCCESS, &reply, reply.len() as u64);
        }
        if took {
            events::after_accept(self, i);
        }
    }

    fn progress_sends(&self, i: &mut Inner) {
        let Some(id) = i.sock else { return };
        while let Some(front) = i.sends.front_mut() {
            match Self::push(id, &front.data, front.done) {
                Ok(at) => {
                    front.done = at;
                    if at < front.data.len() {
                        break;
                    }
                    let s = i.sends.pop_front().unwrap_or_else(|| unreachable!());
                    if let Some(irp) = s.irp {
                        irp.complete(st::SUCCESS, &[], at as u64);
                    }
                }
                Err(e) => {
                    let s = i.sends.pop_front().unwrap_or_else(|| unreachable!());
                    if let Some(irp) = s.irp {
                        irp.complete(e, &[], 0);
                    }
                }
            }
        }
        // A send that waited is taken into the buffer once less than
        // SO_SNDBUF is held ahead of it.
        let limit = send_limit(&i.opts);
        let mut ahead = 0;
        for s in i.sends.iter_mut() {
            if s.irp.is_some() {
                if ahead >= limit || s.data.len() - s.done > MAX_BUFFER {
                    break;
                }
                if let Some(irp) = s.irp.take() {
                    irp.complete(st::SUCCESS, &[], s.data.len() as u64);
                }
            }
            ahead += s.data.len() - s.done;
        }
        if i.sends.is_empty() && i.fin_pending {
            i.fin_pending = false;
            let _ = with(|s, d, now| s.tcp_shutdown(now, d, id));
        }
    }

    fn progress_recvs(&self, i: &mut Inner) {
        while let Some(front) = i.recvs.front() {
            let (flags, len, have) = (front.flags, front.irp.length, front.got.len());
            match self.proto {
                Proto::Tcp => match self.tcp_take(i, flags, len - have) {
                    Ok(Taken::Block) => return,
                    Ok(Taken::Data(d)) => {
                        let Some(front) = i.recvs.front_mut() else { return };
                        let more = d.len();
                        front.got.extend_from_slice(&d);
                        if flags & abi::MSG_WAITALL != 0 && front.got.len() < len && more > 0 {
                            continue;
                        }
                        let r = i.recvs.pop_front().unwrap_or_else(|| unreachable!());
                        deliver(r, st::SUCCESS);
                    }
                    Ok(Taken::Eof) => {
                        let r = i.recvs.pop_front().unwrap_or_else(|| unreachable!());
                        deliver(r, st::SUCCESS);
                    }
                    Err(e) => {
                        let r = i.recvs.pop_front().unwrap_or_else(|| unreachable!());
                        if r.got.is_empty() {
                            r.irp.complete(e, &[], 0);
                        } else {
                            deliver(r, st::SUCCESS);
                        }
                    }
                },
                Proto::Udp => {
                    let r = if i.shut_recv { Err(st::PIPE_DISCONNECTED) } else { self.udp_take(i, flags, len) };
                    match r {
                        Ok(None) => return,
                        Ok(Some(Outcome::Data { status, data, from })) => {
                            let mut r = i.recvs.pop_front().unwrap_or_else(|| unreachable!());
                            if let (Some(from), Some(p)) = (from, r.irp.process()) {
                                write_address(&p, r.addr, r.addr_len, from.bytes());
                                write_message(&p, r.message, status);
                            }
                            r.got = data;
                            deliver(r, status);
                        }
                        Ok(Some(_)) => return,
                        Err(e) => {
                            let r = i.recvs.pop_front().unwrap_or_else(|| unreachable!());
                            r.irp.complete(e, &[], 0);
                        }
                    }
                }
            }
        }
    }

    /// Ends the connection with a reset (a receive whose buffer could not
    /// take the data it was given: measured, Windows aborts then).
    pub fn abort(&self) {
        let i = self.inner.lock();
        if let (Proto::Tcp, Some(id)) = (self.proto, i.sock) {
            let _ = with(|s, d, now| s.tcp_abort(now, d, id));
        }
        drop(i);
        self.progress();
    }

    /// Adds a poll to those this endpoint wakes.
    fn watch(&self, p: &Arc<PollWait>) {
        let mut i = self.inner.lock();
        i.polls.retain(|w| w.upgrade().is_some_and(|w| !*w.taken.lock()));
        i.polls.push(Arc::downgrade(p));
    }
}

/// Completes a pending receive with what it got: into its buffer, its
/// buffers (WSABUFs) or AcceptEx's buffer (the data, then the addresses).
fn deliver(r: PendRecv, status: NtStatus) {
    let n = r.got.len() as u64;
    if r.vector.is_none() && r.accept.is_none() {
        r.irp.complete(status, &r.got, n);
        return;
    }
    if let Some(p) = r.irp.process() {
        if let Some(v) = &r.vector {
            scatter(&p, v, &r.got);
        }
        if let Some(a) = &r.accept {
            a.write(&p, &r.got);
        }
    }
    r.irp.complete(status, &[], n);
}

/// Writes `data` across the buffers `v` (address, length) of `p`.
pub fn scatter(p: &Arc<Process>, v: &[(u64, usize)], data: &[u8]) {
    let mut at = 0;
    for &(addr, len) in v {
        if at >= data.len() {
            break;
        }
        let n = len.min(data.len() - at);
        let _ = p.aspace.write_bytes(addr, &data[at..at + n]);
        at += n;
    }
}

/// SO_KEEPALIVE (and SIO_KEEPALIVE_VALS's times) on a connection.
fn set_keepalive(s: &mut Stack, now: u64, id: SocketId, o: &Opts) {
    let _ = match o.keepalive_times {
        Some((t, v)) => s.tcp_set_keepalive_times(now, id, o.keepalive, u64::from(t) * 1000, u64::from(v) * 1000),
        None => s.tcp_set_keepalive(now, id, o.keepalive),
    };
}

/// Writes a pending receive's sender into its process.
fn write_address(p: &Arc<Process>, addr: u64, addr_len: u64, from: &[u8]) {
    if addr != 0 {
        let _ = p.aspace.write_bytes(addr, from);
    }
    if addr_len != 0 {
        let _ = p.aspace.write_bytes(addr_len, &(from.len() as i32).to_le_bytes());
    }
}

/// Writes what a pending WSARecvMsg's datagram came to into its WSAMSG:
/// the control data's length and the flags. An error (an ICMP message's)
/// leaves them as they were.
fn write_message(p: &Arc<Process>, message: u64, status: NtStatus) {
    if let (true, Some(flags)) = (message != 0, abi::message_flags(status)) {
        let _ = p.aspace.write_bytes(message + abi::WSAMSG_CONTROL_LEN as u64, &0u32.to_le_bytes());
        let _ = p.aspace.write_bytes(message + abi::WSAMSG_FLAGS as u64, &flags.to_le_bytes());
    }
}

/// What a take from a connection found.
enum Taken {
    Data(Vec<u8>),
    Eof,
    Block,
}

impl Owner for Endpoint {
    fn withdraw(&self, irp: &Arc<Irp>) -> bool {
        let mut i = self.inner.lock();
        let found = if i.connect.as_ref().is_some_and(|c| Arc::ptr_eq(c, irp)) {
            i.connect = None;
            true
        } else if let Some(k) = i.recvs.iter().position(|r| Arc::ptr_eq(&r.irp, irp)) {
            i.recvs.remove(k);
            // Measured: cancelling one receive cancels every receive that
            // waits on the socket.
            let rest: Vec<PendRecv> = i.recvs.drain(..).collect();
            self.tell_waiting(&mut i);
            drop(i);
            for r in rest {
                r.irp.complete(st::CANCELLED, &[], 0);
            }
            return true;
        } else if let Some(k) = i.sends.iter().position(|r| r.irp.as_ref().is_some_and(|x| Arc::ptr_eq(x, irp))) {
            // A send the stack took part of goes on (the stream has its
            // start); the request ends.
            if i.sends[k].done > 0 {
                i.sends[k].irp = None;
            } else {
                i.sends.remove(k);
            }
            true
        } else if let Some(k) = i.accepts.iter().position(|r| Arc::ptr_eq(r.irp(), irp)) {
            i.accepts.remove(k);
            true
        } else if i.disconnect.as_ref().is_some_and(|(d, _)| Arc::ptr_eq(d, irp)) {
            i.disconnect = None;
            true
        } else {
            false
        };
        drop(i);
        found
    }
}

impl Drop for Endpoint {
    /// The last handle closed.
    fn drop(&mut self) {
        let mut i = self.inner.lock();
        let sock = i.sock.take();
        let recvs: Vec<PendRecv> = i.recvs.drain(..).collect();
        let sends: Vec<PendSend> = i.sends.drain(..).collect();
        let accepts: Vec<Arc<Irp>> = i.accepts.drain(..).map(|a| a.irp().clone()).collect();
        let connect = i.connect.take();
        let accept_into = i.accept_into.take().and_then(|w| w.upgrade());
        let disconnect = i.disconnect.take();
        let held: Vec<(SocketId, SockAddr)> = i.held.drain(..).collect();
        let polls = core::mem::take(&mut i.polls);
        let reset = i.opts.linger_on() && i.opts.linger_secs() == 0;
        let waiting = !recvs.is_empty();
        let proto = self.proto;
        // What the program was told was sent still goes, then the end of
        // the stream (measured: the peer reads it all after closesocket).
        let mut rest: Vec<u8> = Vec::new();
        let mut cancelled: Vec<Arc<Irp>> = Vec::new();
        for s in sends {
            match s.irp {
                Some(irp) => cancelled.push(irp),
                None if !reset && !waiting => rest.extend_from_slice(&s.data[s.done..]),
                None => {}
            }
        }
        if let Some(id) = sock {
            unregister(id);
            let draining = proto == Proto::Tcp && !rest.is_empty();
            let _ = with(|s, d, now| match proto {
                Proto::Tcp => {
                    if reset || waiting {
                        let _ = s.tcp_abort(now, d, id);
                    }
                    if !draining {
                        let _ = s.tcp_close(now, d, id);
                    }
                    for (c, _) in &held {
                        let _ = s.tcp_abort(now, d, *c);
                        let _ = s.tcp_close(now, d, *c);
                    }
                }
                Proto::Udp => s.close(id),
            });
            if draining {
                DRAINS.lock().push(Drain { sock: id, data: rest, at: 0 });
            }
        }
        let pages = i.pages;
        drop(i);
        uncharge(&self.owner, pages);
        // Measured: a receive waiting when the socket is closed reports the
        // abort; an accept (and the rest) is cancelled.
        let abort = if proto == Proto::Tcp { st::CONNECTION_ABORTED } else { st::CANCELLED };
        for r in recvs {
            r.irp.complete(abort, &[], 0);
        }
        for r in cancelled {
            r.complete(st::CANCELLED, &[], 0);
        }
        for a in accepts {
            a.complete(st::CANCELLED, &[], 0);
        }
        if let Some(c) = connect {
            c.complete(st::CANCELLED, &[], 0);
        }
        if let Some((d, _)) = disconnect {
            d.complete(st::CANCELLED, &[], 0);
        }
        // Measured: an AcceptEx waiting to connect this socket is
        // cancelled (its listener holds it).
        if let Some(irp) = accept_into {
            irp.cancel();
        }
        for p in polls {
            if let Some(p) = p.upgrade() {
                p.evaluate();
            }
        }
        service();
    }
}

// ------------------------------------------------------------- polls ----

/// A poll waiting for any of its endpoints.
pub struct PollWait {
    irp: Arc<Irp>,
    /// Each entry's endpoint (None: it names no socket) and the events it
    /// waits for.
    entries: Vec<(Option<Weak<Endpoint>>, u32)>,
    /// The request as given (header and entries), for the answer.
    request: Vec<u8>,
    taken: SpinLock<bool>,
}

impl PollWait {
    fn take(&self) -> bool {
        let mut t = self.taken.lock();
        !core::mem::replace(&mut *t, true)
    }

    /// Completes the poll if any entry has what it waits for.
    fn evaluate(self: &Arc<Self>) {
        if *self.taken.lock() {
            return;
        }
        let Ok(revents) = readiness(&self.entries) else { return };
        let n = revents.iter().filter(|&&e| e != 0).count() as u32;
        if n > 0 && self.take() {
            let answer = answer(&self.request, &revents);
            self.irp.complete(st::SUCCESS, &answer, u64::from(n));
        }
    }
}

impl Owner for PollWait {
    fn withdraw(&self, _irp: &Arc<Irp>) -> bool {
        self.take()
    }
}

/// The request with each entry's events filled in.
fn answer(request: &[u8], revents: &[u32]) -> Vec<u8> {
    let mut a = request.to_vec();
    for (k, e) in revents.iter().enumerate() {
        let at = 8 + k * 16 + 12;
        a[at..at + 4].copy_from_slice(&e.to_le_bytes());
    }
    a
}

/// The events of an endpoint's socket now.
fn events_of(s: &mut Stack, proto: Proto, f: &Flags) -> u32 {
    let Some(id) = f.sock else { return 0 };
    match proto {
        // Measured: a UDP socket is always writable, bound or not.
        Proto::Udp => abi::EV_SEND | if s.udp_readable(id) { abi::EV_RECEIVE } else { 0 },
        Proto::Tcp => match f.phase {
            Phase::Open | Phase::Bound => 0,
            Phase::Failed => abi::EV_CONNECT_FAIL,
            Phase::Listening => {
                if f.held > 0 || s.tcp_info(id).is_ok_and(|t| t.accept_queue > 0) {
                    abi::EV_ACCEPT
                } else {
                    0
                }
            }
            Phase::Connecting | Phase::Connected => {
                let Some(c) = s.tcp_conn(id) else { return abi::EV_ABORT };
                match c.state {
                    Tcp::SynSent | Tcp::SynReceived | Tcp::Listen => 0,
                    Tcp::Closed if !f.was_connected && f.phase == Phase::Connecting => abi::EV_CONNECT_FAIL,
                    state => {
                        let mut e = 0;
                        if c.error.is_some() {
                            // Measured: a reset connection is readable and
                            // writable.
                            e |= abi::EV_ABORT | abi::EV_SEND;
                        } else if state == Tcp::Closed {
                            // Closed without an error: both FINs went
                            // (measured by WSAPoll: POLLHUP, no POLLERR).
                            e |= abi::EV_DISCONNECT | abi::EV_SEND;
                        } else {
                            e |= abi::EV_CONNECT;
                            // Writable unless the endpoint's buffer is full
                            // (measured: still writable after either FIN).
                            if !matches!(state, Tcp::Established | Tcp::CloseWait) || f.queued < f.limit || (f.queued == 0 && c.send_space() > 0) {
                                e |= abi::EV_SEND;
                            }
                        }
                        if c.unread() > 0 && !f.shut_recv {
                            e |= abi::EV_RECEIVE;
                        }
                        // The peer's FIN, data before it unread or not
                        // (measured: FD_CLOSE comes with FD_READ).
                        if c.fin_received() {
                            e |= abi::EV_DISCONNECT;
                        }
                        e
                    }
                }
            }
        },
    }
}

/// Each entry's events of those it asks for (EV_CLOSE for an endpoint
/// that has closed, EV_INVALID for an entry that names no socket).
fn readiness(entries: &[(Option<Weak<Endpoint>>, u32)]) -> Result<Vec<u32>, NtStatus> {
    // What a send on loopback queued is there already on Windows (a
    // datagram sent to oneself is readable when sendto returns).
    loopback_moved();
    let snap: Vec<Option<Option<(Proto, Flags)>>> = entries.iter().map(|(w, _)| w.as_ref().map(|w| w.upgrade().map(|e| (e.proto, *e.flags.lock())))).collect();
    with(|s, _, _| {
        entries
            .iter()
            .zip(&snap)
            .map(|((_, want), f)| match f {
                Some(Some((proto, f))) => events_of(s, *proto, f) & want,
                Some(None) => abi::EV_CLOSE,
                None => abi::EV_INVALID,
            })
            .collect()
    })
}

/// POLL over `endpoints` (each with the events it waits for); `request`
/// is the caller's request (header and entries), returned with each
/// entry's events. With `wait` 0 it answers at once.
pub fn poll(irp: &Arc<Irp>, endpoints: Vec<(Option<Arc<Endpoint>>, u32)>, request: Vec<u8>, wait: bool) -> Result<Outcome, NtStatus> {
    if endpoints.is_empty() || endpoints.len() > abi::MAX_POLL || request.len() != 8 + 16 * endpoints.len() {
        return Err(st::INVALID_PARAMETER);
    }
    let entries: Vec<(Option<Weak<Endpoint>>, u32)> = endpoints.iter().map(|(e, w)| (e.as_ref().map(Arc::downgrade), *w)).collect();
    let now = readiness(&entries)?;
    let n = now.iter().filter(|&&e| e != 0).count() as u32;
    if n > 0 || !wait {
        return Ok(Outcome::Polled(now, n));
    }
    let pw = Arc::new(PollWait { irp: irp.clone(), entries, request, taken: SpinLock::new(false) });
    let w: Weak<dyn Owner> = Arc::downgrade(&pw) as Weak<dyn Owner>;
    irp.set_owner(w);
    for (e, _) in &endpoints {
        if let Some(e) = e {
            e.watch(&pw);
        }
    }
    drop(endpoints);
    // Something may have changed before the poll was registered; and an
    // endpoint closed meanwhile shows now.
    pw.evaluate();
    // The request holds the poll until it completes or is cancelled.
    POLLS.lock().retain(|p| !*p.taken.lock());
    POLLS.lock().push(pw);
    Ok(Outcome::Pending)
}

/// Polls that wait (each also held weakly by its endpoints).
static POLLS: SpinLock<Vec<Arc<PollWait>>> = SpinLock::new(Vec::new());

/// The answer of a poll done at once.
pub fn poll_answer(request: &[u8], revents: &[u32]) -> Vec<u8> {
    answer(request, revents)
}
