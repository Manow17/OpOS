//! The kernel side of the network stack: `opos-net`'s [`Stack`] under one
//! sleeping lock, fed by the `net` thread.
//!
//! * Each network device's interface (`drivers::net`) gets the stack as its
//!   [`Sink`]: received frames go to [`Stack::receive`], link changes to
//!   [`Stack::set_link`]. Frames the stack sends go straight into the
//!   device's transmit ring ([`Devices`]); a full ring drops the frame, as
//!   a busy wire would.
//! * The `net` thread calls [`poll`] after draining the devices: the
//!   stack's timers and the loopback interface's queue run, and the thread
//!   sleeps until the stack's next deadline (or until a device or a caller
//!   wakes it). With nothing to do and no deadline it does not run.
//! * Each interface has a LUID, a GUID and its configuration in the
//!   registry ([`config`]); the DHCP client's leases are written there.
//! * IPv6 runs on every Ethernet interface (unless the registry turns it
//!   off, [`config::ipv6_enabled`]): a link-local address at once, the
//!   rest from router advertisements; `::1` on loopback.
//! * [`UdpSocket`], [`TcpSocket`] and [`Pinger`] are the kernel's own
//!   sockets (the tests and the shell's `ping`); programs' sockets are
//!   [`afd`]'s.
//!
//! Nothing that can wait for another process runs under the lock: events
//! (leases for the registry, wake-ups of waiting sockets) are collected
//! while it is held and handled after it is released.

pub mod afd;
pub mod config;
pub mod view;

use crate::drivers::net::{self as dev, Checksum, Interface, L4Checksum, Link, RxInfo, Sink, TxChecksum, TxError};
use crate::sched::{Mutex, WaitQueue};
use crate::sync::SpinLock;
use crate::time;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_net::stack::{Datagram, EchoEvent, EchoOptions, Error, Event, Family, SocketId, Stack, TcpInfo, Timing};
use opos_net::tcp::State;
use opos_net::{Driver, IpAddr, Ipv4, Ipv6, SockAddr};

pub use config::Identity;

struct Net {
    stack: Stack,
    devs: Vec<Arc<Interface>>,
    /// Interfaces a test has taken over (the stack treats them as down).
    paused: Vec<u32>,
    ids: Vec<Identity>,
}

static NET: Mutex<Option<Net>> = Mutex::new(None);
static READY: AtomicBool = AtomicBool::new(false);
/// When the `net` thread means to wake up next (TSC; u64::MAX: never),
/// stored under the stack's lock at the end of its pass, so that every
/// later call compares with the time the thread will sleep to.
static SLEEP_UNTIL: AtomicU64 = AtomicU64::new(u64::MAX);
/// Bumped when a socket may have become readable.
static SOCKET_SEQ: AtomicU64 = AtomicU64::new(0);
static SOCKET_WAIT: WaitQueue = WaitQueue::new();
/// The stack's events, numbered, for whoever waits on them.
static EVENTS: SpinLock<VecDeque<(u64, Event)>> = SpinLock::new(VecDeque::new());
static EVENT_SEQ: AtomicU64 = AtomicU64::new(0);
static EVENT_WAIT: WaitQueue = WaitQueue::new();
/// When each interface's link came up and when it got its lease (µs).
static TIMES: SpinLock<Vec<(u32, u64, Option<u64>)>> = SpinLock::new(Vec::new());

/// Frames out, into the devices' rings.
struct Devices<'a>(&'a [Arc<Interface>]);

impl Driver for Devices<'_> {
    fn transmit(&mut self, iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        let Some(i) = self.0.iter().find(|i| i.index == iface) else { return false };
        match i.dev.transmit(len, fill) {
            Ok(()) => true,
            Err(TxError::Full) => i.dev.reclaim() > 0 && i.dev.transmit(len, fill).is_ok(),
            Err(_) => false,
        }
    }

    fn transmit_l4(&mut self, iface: u32, len: usize, start: usize, offset: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        let Some(i) = self.0.iter().find(|i| i.index == iface) else { return false };
        let (Ok(start), Ok(offset)) = (u16::try_from(start), u16::try_from(offset)) else { return false };
        // The device finishes the checksum if it can, the driver if not.
        let csum = TxChecksum { ipv4_header: None, l4: Some(L4Checksum { start, offset }) };
        match i.dev.transmit_with(len, csum, fill) {
            Ok(()) => true,
            Err(TxError::Full) => i.dev.reclaim() > 0 && i.dev.transmit_with(len, csum, fill).is_ok(),
            Err(_) => false,
        }
    }
}

/// The stack as each interface's sink.
struct StackSink;

impl Sink for StackSink {
    fn frame(&self, iface: &Interface, frame: &[u8], info: RxInfo) {
        let l4_ok = matches!(info.checksum, Checksum::Checked { l4: Some(true), .. });
        with(|s, d, now| s.receive_checked(now, d, iface.index, frame, l4_ok));
    }

    fn link(&self, iface: &Interface, link: Link) {
        // A link that is up and has a new speed only did not come up: its
        // lease goes on.
        let was_up = with(|s, _, _| s.interface(iface.index).is_some_and(|i| i.up)).unwrap_or(false);
        if link.up && !was_up {
            stamp(iface.index, true);
        }
        with(|s, d, now| s.set_link(now, d, iface.index, link.up));
        view::changed();
    }
}

fn stamp(index: u32, link_up: bool) {
    let now = time::now_us();
    let mut t = TIMES.lock();
    match t.iter_mut().find(|e| e.0 == index) {
        Some(e) if link_up => *e = (index, now, None),
        Some(e) => e.2 = Some(now),
        None => t.push((index, now, (!link_up).then_some(now))),
    }
}

/// Microseconds from the link coming up (or the client starting) to the
/// interface's last lease.
pub fn lease_time_us(index: u32) -> Option<u64> {
    TIMES.lock().iter().find(|e| e.0 == index).and_then(|e| e.2.map(|l| l.saturating_sub(e.1)))
}

/// Builds the stack: loopback, then an interface for each network device,
/// with its identity and configuration from the registry.
pub fn init() {
    let mut seed = [0u8; 32];
    crate::random::fill(&mut seed);
    let mut stack = Stack::new(seed, Timing::default());
    let devs = dev::interfaces();
    let hostname = config::hostname();
    let now = time::now_us();
    let mut ids = alloc::vec![config::loopback()];
    let mut starts = Vec::new();
    for i in &devs {
        let id = config::adapter(i.index, &i.name, i.dev.mac(), &i.dev.describe());
        let up = i.dev.link().up;
        stack.add_ethernet(i.index, i.dev.mac(), up);
        let set = config::settings(&id.guid);
        for (a, p) in &set.addresses {
            let _ = stack.add_address(now, i.index, *a, *p, set.gateway);
        }
        starts.push((i.index, set.dhcp, set.last_lease));
        kprintln!("  {} {}: LUID {:#x}, GUID {}, {}", i.index, i.name, id.luid, id.guid, if set.dhcp { "DHCP" } else { "static" });
        ids.push(id);
    }
    let v6 = config::ipv6_enabled();
    {
        let mut d = Devices(&devs);
        let secret = if v6 { config::ipv6_secret() } else { [0; 32] };
        for (index, dhcp, last) in starts {
            if dhcp {
                stamp(index, true);
                stack.enable_dhcp(now, &mut d, index, hostname.as_bytes(), last);
            }
            if v6 {
                stack.enable_ipv6(now, &mut d, index, secret);
            }
        }
    }
    let n = devs.len();
    *NET.lock() = Some(Net { stack, devs: devs.clone(), paused: Vec::new(), ids });
    for i in &devs {
        i.set_sink(Some(Arc::new(StackSink)));
    }
    READY.store(true, Ordering::Release);
    kok!("Network: {} stack on {n} interface(s) and loopback (127.0.0.1{}), host name {hostname}", if v6 { "IPv4 and IPv6" } else { "IPv4" }, if v6 { ", ::1" } else { "" });
    dev::wake();
}

/// Runs `f` on the stack, under its lock, with the devices as its driver
/// and the time; then handles what it left: events, sockets to wake, an
/// earlier deadline for the `net` thread. None before [`init`].
pub fn with<R>(f: impl FnOnce(&mut Stack, &mut dyn Driver, u64) -> R) -> Option<R> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    let mut events = Vec::new();
    let (r, readable, next) = {
        let mut g = NET.lock();
        let net = g.as_mut()?;
        let now = time::now_us();
        let mut d = Devices(&net.devs);
        let r = f(&mut net.stack, &mut d, now);
        while let Some(e) = net.stack.take_event() {
            let forgot = match &e {
                Event::Unbound { iface, .. } | Event::Declined { iface, .. } => net.stack.interface(*iface).and_then(|i| i.dhcp.as_ref()).is_some_and(|c| c.last_addr.is_none()),
                _ => false,
            };
            let guid = match &e {
                Event::Leased { iface, .. } | Event::Unbound { iface, .. } | Event::Declined { iface, .. } | Event::Conflict { iface, .. } | Event::AddressReady { iface, .. } => {
                    net.ids.iter().find(|i| i.index == *iface).map(|i| i.guid.clone()).unwrap_or_default()
                }
                _ => String::new(),
            };
            events.push((e, guid, forgot, now));
        }
        if net.stack.has_ready() {
            afd::note_ready(&mut net.stack);
        }
        (r, net.stack.take_readable(), net.stack.next_deadline())
    };
    if readable {
        SOCKET_SEQ.fetch_add(1, Ordering::AcqRel);
        SOCKET_WAIT.wake_all();
    }
    if let Some(n) = next {
        if wake_needed(time::us_to_ticks(n), SLEEP_UNTIL.load(Ordering::Acquire)) {
            dev::wake();
        }
    }
    for (e, guid, forgot, now) in events {
        handle_event(&e, &guid, forgot, now);
        view::changed();
        let seq = EVENT_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
        let mut log = EVENTS.lock();
        if log.len() >= 256 {
            log.pop_front();
        }
        log.push_back((seq, e));
        drop(log);
        EVENT_WAIT.wake_all();
    }
    Some(r)
}

fn name_of(index: u32) -> String {
    dev::interfaces().into_iter().find(|i| i.index == index).map_or_else(|| alloc::format!("interface {index}"), |i| i.name.clone())
}

/// Logs an event and keeps leases in the registry (outside the lock).
fn handle_event(e: &Event, guid: &str, forgot: bool, now: u64) {
    match e {
        Event::Leased { iface, lease, renewed } => {
            if !renewed {
                stamp(*iface, false);
                let gw = lease.gateway().map(|g| alloc::format!(", gateway {g}")).unwrap_or_default();
                kprintln!("Network: {}: {}/{} from {} for {} s{gw}", name_of(*iface), lease.addr, lease.prefix, lease.server, lease.lease_s);
            }
            config::store_lease(guid, lease, now);
        }
        Event::Unbound { iface, addr } => {
            kprintln!("Network: {}: address {addr} gone", name_of(*iface));
            if forgot {
                config::clear_lease(guid);
            }
        }
        Event::Declined { iface, addr } => {
            kwarn!("Network: {}: {addr} is in use by another host; declined", name_of(*iface));
            config::clear_lease(guid);
        }
        Event::Conflict { iface, addr, mac, defended } => {
            kwarn!("Network: {}: {} also claims {addr}{}", name_of(*iface), dev::mac_string(mac), if *defended { " (defended)" } else { "" });
        }
        Event::AddressReady { iface, addr } => kprintln!("Network: {}: {addr} ready", name_of(*iface)),
        Event::Address6Ready { iface, addr } => kprintln!("Network: {}: {addr} ready", name_of(*iface)),
        Event::Address6Gone { iface, addr } => kprintln!("Network: {}: address {addr} gone", name_of(*iface)),
        Event::Duplicate6 { iface, addr, in_use } => kwarn!("Network: {}: another host has {addr}{}", name_of(*iface), if *in_use { " (in use here)" } else { "; trying another" }),
        Event::Dns6 { iface, servers } => {
            let list: Vec<String> = servers.iter().map(|s| alloc::format!("{s}")).collect();
            kprintln!("Network: {}: IPv6 DNS servers [{}]", name_of(*iface), list.join(", "));
        }
    }
}

/// Whether work due at `due` (TSC) must wake the `net` thread, which
/// last said it would sleep until `sleep_until`: work due before that. A
/// deadline equal to it does not (the thread's own pass makes one, and
/// would wake itself for ever), nor does a later one (the thread looks
/// again when it wakes). A pass that left loopback work stores 0 and runs
/// again at once.
pub fn wake_needed(due: u64, sleep_until: u64) -> bool {
    due < sleep_until
}

/// The `net` thread's call after draining the devices: runs the stack's
/// timers and loopback queue; returns when it wants to run again (TSC).
pub fn poll() -> Option<u64> {
    let tsc = with(|s, d, now| {
        s.poll(now, d);
        let tsc = s.next_deadline().map(time::us_to_ticks);
        // Under the lock: work a call adds after this pass compares with
        // this time (stored after the release, a datagram queued between
        // the two was compared with the time before and waited for the
        // next timer).
        SLEEP_UNTIL.store(tsc.unwrap_or(u64::MAX), Ordering::Release);
        tsc
    })
    .flatten();
    afd::service();
    tsc
}

/// Takes an interface away from the stack for a test that drives its
/// device directly (the stack treats it as down: no address, no DHCP,
/// nothing sent).
pub fn pause(index: u32) {
    with(|s, d, now| s.set_link(now, d, index, false));
    if let Some(n) = NET.lock().as_mut() {
        if !n.paused.contains(&index) {
            n.paused.push(index);
        }
    }
}

/// Gives the interface back to the stack (its sink, and its link as it
/// is now).
pub fn resume(index: u32) {
    let Some(iface) = dev::interfaces().into_iter().find(|i| i.index == index) else { return };
    if let Some(n) = NET.lock().as_mut() {
        n.paused.retain(|&p| p != index);
    }
    iface.set_sink(Some(Arc::new(StackSink)));
    let up = iface.dev.link().up;
    if up {
        stamp(index, true);
    }
    with(|s, d, now| s.set_link(now, d, index, up));
}

pub fn identities() -> Vec<Identity> {
    NET.lock().as_ref().map(|n| n.ids.clone()).unwrap_or_default()
}

/// The interface's first usable address and its prefix.
pub fn address(index: u32) -> Option<(Ipv4, u8)> {
    with(|s, _, _| s.interface(index).and_then(|i| i.addrs.iter().find(|a| a.usable()).map(|a| (a.ip, a.prefix)))).flatten()
}

/// What dnsapi's resolver needs (`afd::RESOLVER`, Phase 6 piece 7): each
/// interface's DNS servers (the registry's static `NameServer` if set, as
/// on Windows, else the DHCP lease's; then, since piece 8, those of its
/// router advertisements' RDNSS options), in interface order; every usable
/// address, IPv4 and IPv6; the host name; the first DNS suffix (static
/// `Domain`, else DHCP's option 15).
pub fn resolver_info() -> opos_winabi::afd::ResolverInfo {
    use opos_winabi::afd::{ADDRESS_LOOPBACK, RESOLVER_ADDRESSES, RESOLVER_SERVERS, ResolverAddress, ResolverInfo, ResolverServer};
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    let ids = identities();
    let mut leases: Vec<(u32, Vec<Ipv4>, Vec<u8>, Vec<Ipv6>)> = Vec::new();
    let mut addrs: Vec<(u32, IpAddr, u8, bool)> = Vec::new();
    with(|s, _, _| {
        for i in s.interfaces() {
            let rdnss = i.v6.dns_servers();
            if let Some(l) = &i.lease {
                leases.push((i.index, l.dns.clone(), l.domain.clone(), rdnss));
            } else {
                leases.push((i.index, Vec::new(), Vec::new(), rdnss));
            }
            let lo = i.kind == opos_net::stack::IfKind::Loopback;
            for a in i.addrs.iter().filter(|a| a.usable()) {
                addrs.push((i.index, IpAddr::V4(a.ip), a.prefix, lo));
            }
            for a in i.v6.addrs.iter().filter(|a| a.usable()) {
                addrs.push((i.index, IpAddr::V6(a.ip), a.prefix, lo));
            }
        }
    });
    let mut info = ResolverInfo::zeroed();
    let mut suffix: Option<Vec<u8>> = None;
    leases.sort_by_key(|l| l.0);
    for (index, dns, domain, rdnss) in leases {
        let guid = ids.iter().find(|i| i.index == index).map(|i| i.guid.clone());
        let (static_dns, static_domain) = guid.as_deref().map(config::name_servers).unwrap_or_default();
        let servers = if static_dns.is_empty() { dns } else { static_dns };
        let servers = servers.into_iter().map(|d| {
            let mut addr = [0u8; 16];
            addr[..4].copy_from_slice(&d.0);
            (AF_INET, addr)
        });
        for (family, addr) in servers.chain(rdnss.into_iter().map(|d| (AF_INET6, d.0))) {
            if (info.servers as usize) < RESOLVER_SERVERS {
                info.server[info.servers as usize] = ResolverServer { iface: index, family, addr };
                info.servers += 1;
            }
        }
        let domain = if static_domain.is_empty() { domain } else { static_domain };
        if suffix.is_none() && !domain.is_empty() {
            suffix = Some(domain);
        }
    }
    for (index, ip, prefix, lo) in addrs.into_iter().take(RESOLVER_ADDRESSES) {
        let (family, addr) = match ip {
            IpAddr::V4(v) => {
                let mut addr = [0u8; 16];
                addr[..4].copy_from_slice(&v.0);
                (AF_INET, addr)
            }
            IpAddr::V6(v) => (AF_INET6, v.0),
        };
        info.address[info.addresses as usize] = ResolverAddress { iface: index, family: family as u16, prefix, flags: if lo { ADDRESS_LOOPBACK } else { 0 }, addr };
        info.addresses += 1;
    }
    let host = config::hostname();
    let h = &host.as_bytes()[..host.len().min(info.host.len())];
    info.host[..h.len()].copy_from_slice(h);
    info.host_len = h.len() as u32;
    if let Some(d) = suffix {
        let d = &d[..d.len().min(info.suffix.len())];
        info.suffix[..d.len()].copy_from_slice(d);
        info.suffix_len = d.len() as u32;
    }
    info
}

/// The interface's IPv6 addresses that are ready (link-local first), with
/// their prefixes.
pub fn addresses6(index: u32) -> Vec<(Ipv6, u8)> {
    with(|s, _, _| s.interface(index).map(|i| i.v6.addrs.iter().filter(|a| a.usable()).map(|a| (a.ip, a.prefix)).collect())).flatten().unwrap_or_default()
}

/// Every DNS server known (DHCP's, then router advertisements'), for the
/// resolver.
pub fn dns_servers() -> Vec<IpAddr> {
    with(|s, _, _| s.dns_servers()).unwrap_or_default()
}

// ------------------------------------------------------------- events ----

/// The number of the last event so far.
pub fn event_seq() -> u64 {
    EVENT_SEQ.load(Ordering::Acquire)
}

/// Waits up to `timeout_ms` for an event after number `after` that
/// `pick` accepts.
pub fn wait_event(after: u64, timeout_ms: u64, pick: impl Fn(&Event) -> bool) -> Option<Event> {
    let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
    let find = || EVENTS.lock().iter().find(|(n, e)| *n > after && pick(e)).map(|(_, e)| e.clone());
    let mut found = None;
    EVENT_WAIT.wait_timeout(
        || {
            found = find();
            found.is_some()
        },
        Some(deadline),
        || false,
    );
    found
}

// ------------------------------------------------------------ sockets ----

fn wait_socket(seen: u64, deadline: u64) -> bool {
    SOCKET_WAIT.wait_timeout(|| SOCKET_SEQ.load(Ordering::Acquire) != seen, Some(deadline), || false) == crate::sched::WaitResult::Satisfied
}

/// A UDP socket inside the kernel.
pub struct UdpSocket(SocketId);

impl UdpSocket {
    pub fn open() -> Result<UdpSocket, Error> {
        Self::open_in(Family::V4)
    }

    pub fn open_in(family: Family) -> Result<UdpSocket, Error> {
        with(|s, _, _| s.udp_open_in(family)).unwrap_or(Err(Error::NoBuffers)).map(UdpSocket)
    }

    pub fn bind(&self, addr: impl Into<IpAddr>, port: u16) -> Result<SockAddr, Error> {
        let a = SockAddr { addr: addr.into(), port };
        with(|s, _, _| s.udp_bind(self.0, a)).unwrap_or(Err(Error::BadSocket))
    }

    pub fn send_to(&self, addr: impl Into<IpAddr>, port: u16, data: &[u8]) -> Result<usize, Error> {
        let a = SockAddr { addr: addr.into(), port };
        with(|s, d, now| s.udp_send_to(now, d, self.0, a, data)).unwrap_or(Err(Error::BadSocket))
    }

    /// The next datagram (or the error an ICMP message left), waiting up
    /// to `timeout_ms`.
    pub fn recv(&self, timeout_ms: u64) -> Result<Datagram, Error> {
        let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
        loop {
            let seen = SOCKET_SEQ.load(Ordering::Acquire);
            match with(|s, _, _| s.udp_recv(self.0)).unwrap_or(Err(Error::BadSocket)) {
                Err(Error::WouldBlock) => {
                    if !wait_socket(seen, deadline) && crate::arch::cpu::rdtsc() >= deadline {
                        return Err(Error::WouldBlock);
                    }
                }
                other => return other,
            }
        }
    }
}

impl Drop for UdpSocket {
    fn drop(&mut self) {
        with(|s, _, _| s.close(self.0));
    }
}

/// An echo socket (the shell's `ping`, the tests).
pub struct Pinger(SocketId);

impl Pinger {
    pub fn open() -> Result<Pinger, Error> {
        with(|s, _, _| s.echo_open()).unwrap_or(Err(Error::NoBuffers)).map(Pinger)
    }

    pub fn send(&self, dst: impl Into<IpAddr>, seq: u16, data: &[u8], df: bool) -> Result<(), Error> {
        let dst = dst.into();
        with(|s, d, now| s.echo_send(now, d, self.0, dst, seq, data, df)).unwrap_or(Err(Error::BadSocket))
    }

    /// [`send`](Self::send) with IcmpSendEcho's options.
    pub fn send_with(&self, dst: impl Into<IpAddr>, seq: u16, data: &[u8], o: EchoOptions) -> Result<(), Error> {
        let dst = dst.into();
        with(|s, d, now| s.echo_send_with(now, d, self.0, dst, seq, data, o)).unwrap_or(Err(Error::BadSocket))
    }

    /// [`recv`](Self::recv) for a program's thread: gives up when the
    /// thread is being killed.
    pub fn recv_killable(&self, timeout_ms: u64) -> Option<EchoEvent> {
        let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
        loop {
            let seen = SOCKET_SEQ.load(Ordering::Acquire);
            if let Ok(e) = with(|s, _, _| s.echo_recv(self.0))? {
                return Some(e);
            }
            let r = SOCKET_WAIT.wait_timeout(|| SOCKET_SEQ.load(Ordering::Acquire) != seen, Some(deadline), crate::proc::current_killed);
            if r != crate::sched::WaitResult::Satisfied && (crate::arch::cpu::rdtsc() >= deadline || crate::proc::current_killed()) {
                return None;
            }
        }
    }

    /// The next reply or error, waiting up to `timeout_ms`.
    pub fn recv(&self, timeout_ms: u64) -> Option<EchoEvent> {
        let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
        loop {
            let seen = SOCKET_SEQ.load(Ordering::Acquire);
            match with(|s, _, _| s.echo_recv(self.0))? {
                Ok(e) => return Some(e),
                Err(_) => {
                    if !wait_socket(seen, deadline) && crate::arch::cpu::rdtsc() >= deadline {
                        return None;
                    }
                }
            }
        }
    }
}

impl Drop for Pinger {
    fn drop(&mut self) {
        with(|s, _, _| s.close(self.0));
    }
}

/// Waits until `f` gives an answer or `timeout_ms` passes, waking when a
/// socket may have changed. `f` runs with the stack's lock taken and
/// returns None to wait on.
pub fn wait_for<R>(timeout_ms: u64, mut f: impl FnMut(&mut Stack, &mut dyn Driver, u64) -> Option<R>) -> Option<R> {
    let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
    loop {
        let seen = SOCKET_SEQ.load(Ordering::Acquire);
        if let Some(r) = with(&mut f)? {
            return Some(r);
        }
        if !wait_socket(seen, deadline) && crate::arch::cpu::rdtsc() >= deadline {
            return None;
        }
    }
}

/// A TCP socket inside the kernel (the tests).
pub struct TcpSocket(SocketId);

impl TcpSocket {
    pub fn open() -> Result<TcpSocket, Error> {
        Self::open_in(Family::V4)
    }

    pub fn open_in(family: Family) -> Result<TcpSocket, Error> {
        with(|s, _, _| s.tcp_open_in(family)).unwrap_or(Err(Error::NoBuffers)).map(TcpSocket)
    }

    /// The stack's id of it, for a test that drives two sockets under one
    /// lock.
    pub fn id(&self) -> SocketId {
        self.0
    }

    pub fn bind(&self, addr: impl Into<IpAddr>, port: u16) -> Result<SockAddr, Error> {
        let a = SockAddr { addr: addr.into(), port };
        with(|s, _, _| s.tcp_bind(self.0, a)).unwrap_or(Err(Error::BadSocket))
    }

    pub fn listen(&self, backlog: usize) -> Result<(), Error> {
        with(|s, _, _| s.tcp_listen(self.0, backlog)).unwrap_or(Err(Error::BadSocket))
    }

    pub fn set_nodelay(&self, on: bool) -> Result<(), Error> {
        with(|s, _, _| s.tcp_set_nodelay(self.0, on)).unwrap_or(Err(Error::BadSocket))
    }

    /// The next connection, waiting up to `timeout_ms`.
    pub fn accept(&self, timeout_ms: u64) -> Result<(TcpSocket, SockAddr), Error> {
        wait_for(timeout_ms, |s, _, _| match s.tcp_accept(self.0) {
            Err(Error::WouldBlock) => None,
            r => Some(r),
        })
        .unwrap_or(Err(Error::TimedOut))
        .map(|(id, from)| (TcpSocket(id), from))
    }

    /// Connects, waiting up to `timeout_ms` for the connection (or its
    /// failure).
    pub fn connect(&self, addr: impl Into<IpAddr>, port: u16, timeout_ms: u64) -> Result<(), Error> {
        let a = SockAddr { addr: addr.into(), port };
        with(|s, d, now| s.tcp_connect(now, d, self.0, a)).unwrap_or(Err(Error::BadSocket))?;
        wait_for(timeout_ms, |s, _, _| match s.tcp_state(self.0) {
            Ok(State::SynSent | State::SynReceived) => None,
            Ok(State::Closed) => Some(Err(s.tcp_info(self.0).ok().and_then(|i| i.error).unwrap_or(Error::NotConnected))),
            Ok(_) => Some(Ok(())),
            Err(e) => Some(Err(e)),
        })
        .unwrap_or(Err(Error::TimedOut))
    }

    /// Queues all of `data`, waiting for room up to `timeout_ms` in all.
    pub fn send_all(&self, data: &[u8], timeout_ms: u64) -> Result<(), Error> {
        let mut done = 0;
        let r = wait_for(timeout_ms, |s, d, now| {
            loop {
                if done == data.len() {
                    return Some(Ok(()));
                }
                match s.tcp_send(now, d, self.0, &data[done..]) {
                    Ok(n) => done += n,
                    Err(Error::WouldBlock) => return None,
                    Err(e) => return Some(Err(e)),
                }
            }
        });
        r.unwrap_or(Err(Error::TimedOut))
    }

    /// Reads what has come (Ok(0) at the end of the stream), waiting up to
    /// `timeout_ms` for something.
    pub fn recv(&self, buf: &mut [u8], timeout_ms: u64) -> Result<usize, Error> {
        // At most 64 KiB under the lock at a time.
        let n = buf.len().min(65_536);
        let mut tmp = alloc::vec![0u8; n];
        let r = wait_for(timeout_ms, |s, d, now| match s.tcp_recv(now, d, self.0, &mut tmp) {
            Err(Error::WouldBlock) => None,
            r => Some(r),
        })
        .unwrap_or(Err(Error::WouldBlock))?;
        buf[..r].copy_from_slice(&tmp[..r]);
        Ok(r)
    }

    /// Reads to the end of the stream (at most `limit` bytes).
    pub fn recv_to_end(&self, limit: usize, timeout_ms: u64) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        let mut buf = alloc::vec![0u8; 65_536];
        let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(timeout_ms * 1000));
        loop {
            let left = time::ticks_to_us(deadline.saturating_sub(crate::arch::cpu::rdtsc())) / 1000;
            if left == 0 {
                return Err(Error::TimedOut);
            }
            match self.recv(&mut buf, left) {
                Ok(0) => return Ok(out),
                Ok(n) if out.len() + n <= limit => out.extend_from_slice(&buf[..n]),
                Ok(_) => return Err(Error::MessageSize),
                Err(Error::WouldBlock) => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Shuts the write side (a FIN after the data).
    pub fn shutdown(&self) -> Result<(), Error> {
        with(|s, d, now| s.tcp_shutdown(now, d, self.0)).unwrap_or(Err(Error::BadSocket))
    }

    /// Resets the connection.
    pub fn abort(&self) {
        with(|s, d, now| s.tcp_abort(now, d, self.0));
    }

    pub fn state(&self) -> Option<State> {
        with(|s, _, _| s.tcp_state(self.0).ok()).flatten()
    }

    pub fn info(&self) -> Option<TcpInfo> {
        with(|s, _, _| s.tcp_info(self.0).ok()).flatten()
    }

    /// Waits up to `timeout_ms` for the connection to reach `want` (or
    /// Closed).
    pub fn wait_state(&self, timeout_ms: u64, want: impl Fn(State) -> bool) -> Option<State> {
        wait_for(timeout_ms, |s, _, _| s.tcp_state(self.0).ok().filter(|&st| want(st) || st == State::Closed))
    }
}

impl Drop for TcpSocket {
    /// Closes it: the connection finishes gracefully on its own (or is
    /// reset when data was left unread).
    fn drop(&mut self) {
        with(|s, d, now| s.tcp_close(now, d, self.0));
    }
}
