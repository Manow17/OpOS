//! The DHCP client (RFC 2131, options from RFC 2132): messages and the
//! client's states.
//!
//! ```text
//!  start ── no last address ──> SELECTING (DISCOVER, backed off 4, 8, 16, 32, 64 s ±1 s)
//!        └─ last address ─────> REBOOTING (REQUEST for it, 2 tries) ─ NAK/silence ─> SELECTING
//!  SELECTING ─ OFFER ─> REQUESTING (REQUEST, 4 tries) ─ ACK ─> CHECKING (ARP probes)
//!  CHECKING ─ no conflict ─> BOUND ;  conflict ─> DECLINE, 10 s, SELECTING
//!  BOUND ─ T1 ─> RENEWING (REQUEST to the server) ─ T2 ─> REBINDING (broadcast) ─ expiry ─> SELECTING
//!  RENEWING, REBINDING ─ ACK ─> BOUND ;  NAK ─> SELECTING
//! ```
//!
//! The client does no I/O: its calls return [`Action`]s (messages to send,
//! an address to check, a lease to configure or take away) for the stack.
//! Every message from a server is checked: the transaction id and the
//! hardware address must be ours, options are walked within the message
//! (the overload option followed once), and the lease's times are put in
//! order (T1 before T2 before the end of the lease).

use crate::addr::{Ipv4, Mac, classful_prefix, mask_addr, prefix_of_mask};
use alloc::vec::Vec;
use opos_crypto::rng::Generator;

pub const SERVER_PORT: u16 = 67;
pub const CLIENT_PORT: u16 = 68;
const COOKIE: [u8; 4] = [99, 130, 83, 99];
const OPTIONS_AT: usize = 240;
/// BOOTP's minimum message (RFC 1542 3.1.1); shorter ones are padded.
const MIN_MESSAGE: usize = 300;

pub const DISCOVER: u8 = 1;
pub const OFFER: u8 = 2;
pub const REQUEST: u8 = 3;
pub const DECLINE: u8 = 4;
pub const ACK: u8 = 5;
pub const NAK: u8 = 6;
pub const RELEASE: u8 = 7;
pub const INFORM: u8 = 8;

pub const OPT_PAD: u8 = 0;
pub const OPT_MASK: u8 = 1;
pub const OPT_ROUTER: u8 = 3;
pub const OPT_DNS: u8 = 6;
pub const OPT_HOSTNAME: u8 = 12;
pub const OPT_DOMAIN: u8 = 15;
pub const OPT_REQUESTED: u8 = 50;
pub const OPT_LEASE: u8 = 51;
pub const OPT_OVERLOAD: u8 = 52;
pub const OPT_TYPE: u8 = 53;
pub const OPT_SERVER: u8 = 54;
pub const OPT_PARAMS: u8 = 55;
pub const OPT_T1: u8 = 58;
pub const OPT_T2: u8 = 59;
pub const OPT_CLIENT_ID: u8 = 61;
pub const OPT_END: u8 = 255;

/// The options the client asks for (and uses).
pub const PARAMS: [u8; 4] = [OPT_MASK, OPT_ROUTER, OPT_DNS, OPT_DOMAIN];
/// Routers and DNS servers kept from a lease.
pub const MAX_ROUTERS: usize = 8;
pub const MAX_DNS: usize = 3;

/// A message from a server, checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub op: u8,
    pub xid: u32,
    pub secs: u16,
    pub broadcast: bool,
    pub ciaddr: Ipv4,
    pub yiaddr: Ipv4,
    pub siaddr: Ipv4,
    pub chaddr: Mac,
    pub kind: Option<u8>,
    pub server: Option<Ipv4>,
    pub lease: Option<u32>,
    pub t1: Option<u32>,
    pub t2: Option<u32>,
    pub mask: Option<Ipv4>,
    pub routers: Vec<Ipv4>,
    pub dns: Vec<Ipv4>,
    pub domain: Vec<u8>,
    pub requested: Option<Ipv4>,
    pub hostname: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DhcpError {
    /// Shorter than the fixed part and the magic cookie.
    TooShort,
    /// Not a BOOTP message for Ethernet (htype 1, hlen 6), or no cookie.
    Format,
    /// An option that runs past its area, or of the wrong length.
    BadOption,
}

fn ip(b: &[u8], at: usize) -> Ipv4 {
    Ipv4([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u32_of(v: &[u8]) -> Result<u32, DhcpError> {
    let a: [u8; 4] = v.try_into().map_err(|_| DhcpError::BadOption)?;
    Ok(u32::from_be_bytes(a))
}

fn ip_of(v: &[u8]) -> Result<Ipv4, DhcpError> {
    Ok(Ipv4(v.try_into().map_err(|_| DhcpError::BadOption)?))
}

fn ip_list(v: &[u8], max: usize, out: &mut Vec<Ipv4>) -> Result<(), DhcpError> {
    if v.is_empty() || v.len() % 4 != 0 {
        return Err(DhcpError::BadOption);
    }
    for c in v.chunks_exact(4) {
        if out.len() < max {
            out.push(ip_of(c)?);
        }
    }
    Ok(())
}

impl Message {
    pub fn parse(p: &[u8]) -> Result<Message, DhcpError> {
        if p.len() < OPTIONS_AT {
            return Err(DhcpError::TooShort);
        }
        if p[1] != 1 || p[2] != 6 || p[236..240] != COOKIE {
            return Err(DhcpError::Format);
        }
        let mut m = Message {
            op: p[0],
            xid: u32::from_be_bytes([p[4], p[5], p[6], p[7]]),
            secs: u16::from_be_bytes([p[8], p[9]]),
            broadcast: p[10] & 0x80 != 0,
            ciaddr: ip(p, 12),
            yiaddr: ip(p, 16),
            siaddr: ip(p, 20),
            chaddr: [p[28], p[29], p[30], p[31], p[32], p[33]],
            ..Message::default()
        };
        let mut overload = 0;
        m.walk(&p[OPTIONS_AT..], &mut overload, true)?;
        // The overload option (RFC 2132 9.3) puts more options in the file
        // and server name fields; followed once, never from those fields.
        if overload & 1 != 0 {
            m.walk(&p[108..236], &mut 0, false)?;
        }
        if overload & 2 != 0 {
            m.walk(&p[44..108], &mut 0, false)?;
        }
        Ok(m)
    }

    /// Walks one area of options. Fixed-size options of another size, and
    /// options that run past the area, make the message malformed. The
    /// first copy of an option counts (lists take their first values).
    fn walk(&mut self, area: &[u8], overload: &mut u8, main: bool) -> Result<(), DhcpError> {
        let mut at = 0;
        while let Some(&code) = area.get(at) {
            match code {
                OPT_PAD => {
                    at += 1;
                    continue;
                }
                OPT_END => return Ok(()),
                _ => {}
            }
            let len = usize::from(*area.get(at + 1).ok_or(DhcpError::BadOption)?);
            let v = area.get(at + 2..at + 2 + len).ok_or(DhcpError::BadOption)?;
            at += 2 + len;
            match code {
                OPT_TYPE => {
                    let [k] = v else { return Err(DhcpError::BadOption) };
                    self.kind.get_or_insert(*k);
                }
                OPT_SERVER => {
                    let a = ip_of(v)?;
                    self.server.get_or_insert(a);
                }
                OPT_LEASE => {
                    let s = u32_of(v)?;
                    self.lease.get_or_insert(s);
                }
                OPT_T1 => {
                    let s = u32_of(v)?;
                    self.t1.get_or_insert(s);
                }
                OPT_T2 => {
                    let s = u32_of(v)?;
                    self.t2.get_or_insert(s);
                }
                OPT_MASK => {
                    let a = ip_of(v)?;
                    self.mask.get_or_insert(a);
                }
                OPT_REQUESTED => {
                    let a = ip_of(v)?;
                    self.requested.get_or_insert(a);
                }
                OPT_ROUTER if self.routers.is_empty() => ip_list(v, MAX_ROUTERS, &mut self.routers)?,
                OPT_DNS if self.dns.is_empty() => ip_list(v, MAX_DNS, &mut self.dns)?,
                OPT_DOMAIN if self.domain.is_empty() => self.domain = v.to_vec(),
                OPT_HOSTNAME if self.hostname.is_empty() => self.hostname = v.to_vec(),
                OPT_OVERLOAD if main => {
                    let [o] = v else { return Err(DhcpError::BadOption) };
                    *overload = *o & 3;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Writes a client message: `options` after the message type, then the
/// end, padded to BOOTP's 300 bytes.
pub fn build(kind: u8, xid: u32, secs: u16, broadcast: bool, ciaddr: Ipv4, mac: Mac, options: &[(u8, &[u8])]) -> Vec<u8> {
    let mut m = alloc::vec![0u8; OPTIONS_AT];
    m[0] = 1;
    m[1] = 1;
    m[2] = 6;
    m[4..8].copy_from_slice(&xid.to_be_bytes());
    m[8..10].copy_from_slice(&secs.to_be_bytes());
    if broadcast {
        m[10] = 0x80;
    }
    m[12..16].copy_from_slice(&ciaddr.0);
    m[28..34].copy_from_slice(&mac);
    m[236..240].copy_from_slice(&COOKIE);
    m.extend_from_slice(&[OPT_TYPE, 1, kind]);
    for (code, v) in options {
        m.push(*code);
        m.push(v.len().min(255) as u8);
        m.extend_from_slice(&v[..v.len().min(255)]);
    }
    m.push(OPT_END);
    if m.len() < MIN_MESSAGE {
        m.resize(MIN_MESSAGE, 0);
    }
    m
}

/// The client's timing (RFC 2131's values; tests shorten them).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// First retransmission delay; doubles up to `backoff_max_us`.
    pub backoff_us: u64,
    pub backoff_max_us: u64,
    /// The random part of each delay: within ± this.
    pub jitter_us: u64,
    /// REQUESTs sent in REQUESTING before starting again.
    pub request_tries: u8,
    /// REQUESTs sent in REBOOTING before giving up on the last address.
    pub reboot_tries: u8,
    /// Wait after a DECLINE (RFC 2131 4.4.1: at least ten seconds).
    pub decline_wait_us: u64,
    /// Shortest wait between REQUESTs while renewing and rebinding
    /// (RFC 2131 4.4.5: sixty seconds).
    pub renew_min_us: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            backoff_us: 4_000_000,
            backoff_max_us: 64_000_000,
            jitter_us: 1_000_000,
            request_tries: 4,
            reboot_tries: 2,
            decline_wait_us: 10_000_000,
            renew_min_us: 60_000_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not running (no link, or not enabled).
    Stopped,
    Selecting,
    Requesting,
    /// The leased address is being checked with ARP probes.
    Checking,
    Bound,
    Renewing,
    Rebinding,
    Rebooting,
    /// Waiting after a DECLINE.
    Declined,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Selecting => "selecting",
            State::Requesting => "requesting",
            State::Checking => "checking",
            State::Bound => "bound",
            State::Renewing => "renewing",
            State::Rebinding => "rebinding",
            State::Rebooting => "rebooting",
            State::Declined => "declined",
        }
    }
}

/// A lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub addr: Ipv4,
    pub prefix: u8,
    pub routers: Vec<Ipv4>,
    pub dns: Vec<Ipv4>,
    pub domain: Vec<u8>,
    pub server: Ipv4,
    /// Seconds (0xFFFFFFFF: infinite).
    pub lease_s: u32,
    pub t1_s: u32,
    pub t2_s: u32,
    /// When the REQUEST that obtained it was sent (µs, the stack's clock).
    pub obtained: u64,
}

const INFINITE: u32 = u32::MAX;

impl Lease {
    fn at(&self, s: u32) -> u64 {
        if self.lease_s == INFINITE { u64::MAX } else { self.obtained.saturating_add(u64::from(s) * 1_000_000) }
    }

    pub fn t1_at(&self) -> u64 {
        self.at(self.t1_s)
    }

    pub fn t2_at(&self) -> u64 {
        self.at(self.t2_s)
    }

    pub fn expires_at(&self) -> u64 {
        self.at(self.lease_s)
    }

    pub fn mask(&self) -> Ipv4 {
        mask_addr(self.prefix)
    }

    /// The first router on the lease's subnet.
    pub fn gateway(&self) -> Option<Ipv4> {
        self.routers.iter().copied().find(|r| r.is_unicast() && r.same_prefix(self.addr, self.prefix) && *r != self.addr)
    }

    /// From an ACK (or an OFFER): None if it gives no usable address or
    /// lease time, or a subnet mask that is not contiguous.
    fn from_message(m: &Message, now: u64, need_lease: bool) -> Option<Lease> {
        let addr = m.yiaddr;
        if !addr.is_unicast() {
            return None;
        }
        let prefix = match m.mask {
            Some(mask) => prefix_of_mask(mask).filter(|&p| (1..=30).contains(&p))?,
            None => classful_prefix(addr),
        };
        if addr.subnet_broadcast(prefix) == Some(addr) || addr.network(prefix) == addr {
            return None;
        }
        let lease_s = match m.lease {
            Some(0) => return None,
            Some(s) => s,
            None if need_lease => return None,
            None => 3600,
        };
        // T1 < T2 < lease, else RFC 2131's defaults (0.5 and 0.875).
        let (mut t1, mut t2) = (lease_s / 2, (u64::from(lease_s) * 7 / 8) as u32);
        if lease_s == INFINITE {
            (t1, t2) = (INFINITE, INFINITE);
        } else if let (Some(a), Some(b)) = (m.t1, m.t2) {
            if 0 < a && a < b && b < lease_s {
                (t1, t2) = (a, b);
            }
        } else if let Some(a) = m.t1.filter(|&a| a > 0 && a < t2) {
            t1 = a;
        } else if let Some(b) = m.t2.filter(|&b| b > t1 && b < lease_s) {
            t2 = b;
        }
        Some(Lease {
            addr,
            prefix,
            routers: m.routers.clone(),
            dns: m.dns.iter().copied().filter(|d| d.is_unicast()).collect(),
            domain: m.domain.clone(),
            server: m.server.unwrap_or(m.siaddr),
            lease_s,
            t1_s: t1,
            t2_s: t2,
            obtained: now,
        })
    }
}

/// What the stack is to do for the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Send this message from port 68 to `to`:67, from `from` (0.0.0.0 or
    /// the leased address). Broadcasts go out on the client's interface.
    Send { msg: Vec<u8>, to: Ipv4, from: Ipv4 },
    /// Check the address with ARP probes, then call `checked`.
    Check(Ipv4),
    /// Configure (or renew) the lease.
    Bind(Lease),
    /// Take the address away.
    Unbind(Ipv4),
    /// The address was in use: DECLINE sent.
    Declined(Ipv4),
}

pub struct Client {
    pub state: State,
    pub mac: Mac,
    pub hostname: Vec<u8>,
    pub timing: Timing,
    xid: u32,
    /// When this exchange began (the secs field counts from here).
    began: u64,
    /// When the current REQUEST was first sent (the lease counts from it).
    sent_at: u64,
    tries: u8,
    next: Option<u64>,
    offer: Option<Lease>,
    /// The lease configured, or being checked.
    pub lease: Option<Lease>,
    /// The address to ask for again (INIT-REBOOT).
    pub last_addr: Option<Ipv4>,
    /// When the client last started, and when it last got a lease (for
    /// the stack's figures).
    pub started_at: u64,
    pub bound_at: Option<u64>,
    /// Messages from servers taken, and dropped (not ours or malformed).
    pub taken: u64,
    pub ignored: u64,
}

impl Client {
    pub fn new(mac: Mac, hostname: &[u8], timing: Timing) -> Client {
        Client {
            state: State::Stopped,
            mac,
            hostname: hostname[..hostname.len().min(63)].to_vec(),
            timing,
            xid: 0,
            began: 0,
            sent_at: 0,
            tries: 0,
            next: None,
            offer: None,
            lease: None,
            last_addr: None,
            started_at: 0,
            bound_at: None,
            taken: 0,
            ignored: 0,
        }
    }

    pub fn deadline(&self) -> Option<u64> {
        self.next
    }

    pub fn xid(&self) -> u32 {
        self.xid
    }

    fn secs(&self, now: u64) -> u16 {
        ((now.saturating_sub(self.began)) / 1_000_000).min(0xFFFF) as u16
    }

    fn client_id(&self) -> [u8; 7] {
        let m = self.mac;
        [1, m[0], m[1], m[2], m[3], m[4], m[5]]
    }

    fn backoff(&self, rng: &mut Generator) -> u64 {
        let t = &self.timing;
        let base = t.backoff_us.saturating_mul(1 << self.tries.min(16)).min(t.backoff_max_us);
        let j = t.jitter_us;
        (base + rng.below(2 * j + 1)).saturating_sub(j).max(1)
    }

    fn message(&self, now: u64, kind: u8, ciaddr: Ipv4, broadcast: bool, extra: &[(u8, &[u8])]) -> Vec<u8> {
        let id = self.client_id();
        let mut opts: Vec<(u8, &[u8])> = alloc::vec![(OPT_CLIENT_ID, &id[..])];
        opts.extend_from_slice(extra);
        if !self.hostname.is_empty() && kind != DECLINE {
            opts.push((OPT_HOSTNAME, &self.hostname));
        }
        if kind != DECLINE {
            opts.push((OPT_PARAMS, &PARAMS));
        }
        build(kind, self.xid, self.secs(now), broadcast, ciaddr, self.mac, &opts)
    }

    fn discover(&mut self, now: u64, rng: &mut Generator, out: &mut Vec<Action>) {
        self.state = State::Selecting;
        self.xid = rng.next_u32();
        self.began = now;
        self.tries = 0;
        self.offer = None;
        self.send_discover(now, rng, out);
    }

    fn send_discover(&mut self, now: u64, rng: &mut Generator, out: &mut Vec<Action>) {
        let msg = self.message(now, DISCOVER, Ipv4::UNSPECIFIED, true, &[]);
        out.push(Action::Send { msg, to: Ipv4::BROADCAST, from: Ipv4::UNSPECIFIED });
        self.next = Some(now + self.backoff(rng));
        self.tries = self.tries.saturating_add(1);
    }

    /// Starts (or restarts) the client: INIT-REBOOT with the last address
    /// if there is one, else INIT.
    pub fn start(&mut self, now: u64, rng: &mut Generator) -> Vec<Action> {
        let mut out = Vec::new();
        // The address to ask for again is the one known before this call
        // (taking a lease away remembers its address, which a caller that
        // said to forget it does not want back).
        let reboot = self.last_addr;
        self.unbind(&mut out);
        self.last_addr = reboot;
        self.started_at = now;
        self.bound_at = None;
        match self.last_addr {
            Some(a) => {
                self.state = State::Rebooting;
                self.xid = rng.next_u32();
                self.began = now;
                self.tries = 0;
                self.sent_at = now;
                self.send_reboot(now, a, rng, &mut out);
            }
            None => self.discover(now, rng, &mut out),
        }
        out
    }

    fn send_reboot(&mut self, now: u64, a: Ipv4, rng: &mut Generator, out: &mut Vec<Action>) {
        let msg = self.message(now, REQUEST, Ipv4::UNSPECIFIED, true, &[(OPT_REQUESTED, &a.0)]);
        out.push(Action::Send { msg, to: Ipv4::BROADCAST, from: Ipv4::UNSPECIFIED });
        self.next = Some(now + self.backoff(rng));
        self.tries += 1;
    }

    /// Stops (the link went down): the lease's address is taken away but
    /// remembered for INIT-REBOOT.
    pub fn stop(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        self.unbind(&mut out);
        self.state = State::Stopped;
        self.next = None;
        out
    }

    fn unbind(&mut self, out: &mut Vec<Action>) {
        if let Some(l) = self.lease.take() {
            self.last_addr = Some(l.addr);
            out.push(Action::Unbind(l.addr));
        }
    }

    fn send_request(&mut self, now: u64, rng: &mut Generator, out: &mut Vec<Action>) {
        let Some(o) = &self.offer else { return };
        let (a, s) = (o.addr, o.server);
        let msg = self.message(now, REQUEST, Ipv4::UNSPECIFIED, true, &[(OPT_REQUESTED, &a.0), (OPT_SERVER, &s.0)]);
        out.push(Action::Send { msg, to: Ipv4::BROADCAST, from: Ipv4::UNSPECIFIED });
        self.next = Some(now + self.backoff(rng));
        self.tries += 1;
    }

    /// The next REQUEST while renewing (to the server) or rebinding
    /// (broadcast), and when the one after it is due.
    fn send_extend(&mut self, now: u64, out: &mut Vec<Action>) {
        let Some(l) = &self.lease else { return };
        // Renewing goes to the server (broadcast if none is known).
        let to = if l.server.is_unicast() { l.server } else { Ipv4::BROADCAST };
        let (to, until) = if self.state == State::Renewing { (to, l.t2_at()) } else { (Ipv4::BROADCAST, l.expires_at()) };
        let msg = self.message(now, REQUEST, l.addr, false, &[]);
        out.push(Action::Send { msg, to, from: l.addr });
        let wait = (until.saturating_sub(now) / 2).max(self.timing.renew_min_us);
        self.next = Some(now.saturating_add(wait).min(until));
    }

    /// Runs what is due at `now`.
    pub fn timer(&mut self, now: u64, rng: &mut Generator) -> Vec<Action> {
        let mut out = Vec::new();
        if self.next.is_none_or(|n| n > now) {
            return out;
        }
        self.next = None;
        match self.state {
            State::Stopped | State::Checking => {}
            State::Selecting => self.send_discover(now, rng, &mut out),
            State::Declined => self.discover(now, rng, &mut out),
            State::Requesting => {
                if self.tries >= self.timing.request_tries {
                    self.discover(now, rng, &mut out);
                } else {
                    self.send_request(now, rng, &mut out);
                }
            }
            State::Rebooting => match self.last_addr {
                Some(a) if self.tries < self.timing.reboot_tries => self.send_reboot(now, a, rng, &mut out),
                _ => {
                    self.last_addr = None;
                    self.discover(now, rng, &mut out);
                }
            },
            State::Bound | State::Renewing | State::Rebinding => {
                let Some(l) = &self.lease else {
                    self.discover(now, rng, &mut out);
                    return out;
                };
                let (t1, t2, end) = (l.t1_at(), l.t2_at(), l.expires_at());
                if now >= end {
                    // Expired: the address goes, and is not asked for again.
                    self.unbind(&mut out);
                    self.last_addr = None;
                    self.discover(now, rng, &mut out);
                    return out;
                }
                let state = if now >= t2 { State::Rebinding } else if now >= t1 { State::Renewing } else { State::Bound };
                if state == State::Bound {
                    self.next = Some(t1);
                    return out;
                }
                if state != self.state {
                    // A new exchange: a new transaction.
                    self.xid = rng.next_u32();
                    self.began = now;
                }
                self.state = state;
                self.sent_at = now;
                self.send_extend(now, &mut out);
            }
        }
        out
    }

    /// Takes a message from port 67 (already a UDP datagram for port 68).
    pub fn receive(&mut self, now: u64, data: &[u8], rng: &mut Generator) -> Vec<Action> {
        let mut out = Vec::new();
        let m = match Message::parse(data) {
            Ok(m) if m.op == 2 && m.xid == self.xid && m.chaddr == self.mac && m.kind.is_some() => m,
            _ => {
                self.ignored += 1;
                return out;
            }
        };
        let kind = m.kind.unwrap_or(0);
        let before = out.len();
        match (self.state, kind) {
            (State::Selecting, OFFER) => {
                if let Some(o) = Lease::from_message(&m, now, false).filter(|_| m.server.is_some_and(|s| s.is_unicast())) {
                    self.offer = Some(o);
                    self.state = State::Requesting;
                    self.tries = 0;
                    self.sent_at = now;
                    self.send_request(now, rng, &mut out);
                }
            }
            (State::Requesting, ACK) | (State::Rebooting, ACK) => {
                let want = if self.state == State::Requesting { self.offer.as_ref().map(|o| (o.addr, Some(o.server))) } else { self.last_addr.map(|a| (a, None)) };
                if let Some((addr, server)) = want {
                    let from_server = server.is_none_or(|s| m.server.is_none_or(|ms| ms == s));
                    if let Some(mut l) = Lease::from_message(&m, self.sent_at, true).filter(|l| l.addr == addr && from_server) {
                        // No server identifier: the offer's server.
                        if let (None, Some(s)) = (m.server, server) {
                            l.server = s;
                        }
                        self.state = State::Checking;
                        self.next = None;
                        out.push(Action::Check(l.addr));
                        self.lease = Some(l);
                    }
                }
            }
            (State::Requesting, NAK) | (State::Rebooting, NAK) => {
                let server = self.offer.as_ref().map(|o| o.server);
                if self.state == State::Rebooting || m.server.is_none_or(|s| Some(s) == server) {
                    self.last_addr = None;
                    self.discover(now, rng, &mut out);
                }
            }
            (State::Renewing | State::Rebinding, ACK) => {
                if let Some(cur) = &self.lease {
                    let from_server = self.state == State::Rebinding || m.server.is_none_or(|s| s == cur.server);
                    if let Some(mut l) = Lease::from_message(&m, self.sent_at, true).filter(|l| l.addr == cur.addr && from_server) {
                        if m.server.is_none() {
                            l.server = cur.server;
                        }
                        self.state = State::Bound;
                        self.next = Some(l.t1_at());
                        self.lease = Some(l.clone());
                        self.bound_at = Some(now);
                        out.push(Action::Bind(l));
                    }
                }
            }
            (State::Renewing | State::Rebinding, NAK) => {
                let server = self.lease.as_ref().map(|l| l.server);
                if self.state == State::Rebinding || m.server.is_none_or(|s| Some(s) == server) {
                    self.unbind(&mut out);
                    self.last_addr = None;
                    self.discover(now, rng, &mut out);
                }
            }
            _ => {}
        }
        if out.len() == before && !matches!((self.state, kind), (State::Checking, _)) {
            self.ignored += 1;
        } else {
            self.taken += 1;
        }
        out
    }

    /// The ARP check of the leased address ended: `free` if nobody else
    /// answered for it.
    pub fn checked(&mut self, now: u64, free: bool, rng: &mut Generator) -> Vec<Action> {
        let mut out = Vec::new();
        if self.state != State::Checking {
            return out;
        }
        let Some(l) = self.lease.clone() else { return out };
        if free {
            self.state = State::Bound;
            self.next = Some(l.t1_at());
            self.last_addr = Some(l.addr);
            self.bound_at = Some(now);
            out.push(Action::Bind(l));
        } else {
            let msg = self.message(now, DECLINE, Ipv4::UNSPECIFIED, false, &[(OPT_REQUESTED, &l.addr.0), (OPT_SERVER, &l.server.0)]);
            out.push(Action::Send { msg, to: Ipv4::BROADCAST, from: Ipv4::UNSPECIFIED });
            out.push(Action::Declined(l.addr));
            self.lease = None;
            self.last_addr = None;
            self.state = State::Declined;
            self.next = Some(now + self.timing.decline_wait_us);
            let _ = rng;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let mac = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
        let m = build(DISCOVER, 0xDEADBEEF, 3, true, Ipv4::UNSPECIFIED, mac, &[(OPT_HOSTNAME, b"OPOS")]);
        assert_eq!(m.len(), 300);
        let p = Message::parse(&m).unwrap();
        assert_eq!((p.op, p.xid, p.secs, p.broadcast, p.chaddr, p.kind), (1, 0xDEADBEEF, 3, true, mac, Some(DISCOVER)));
        assert_eq!(p.hostname, b"OPOS");
    }

    fn server_msg(kind: u8, opts: &[(u8, &[u8])]) -> Vec<u8> {
        let mut m = build(kind, 7, 0, false, Ipv4::UNSPECIFIED, [1; 6], opts);
        m[0] = 2;
        m[16..20].copy_from_slice(&[192, 0, 2, 15]);
        m
    }

    #[test]
    fn options_are_checked() {
        let ok = server_msg(OFFER, &[(OPT_SERVER, &[192, 0, 2, 1]), (OPT_ROUTER, &[192, 0, 2, 1, 192, 0, 2, 2]), (OPT_DNS, &[1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4])]);
        let m = Message::parse(&ok).unwrap();
        assert_eq!(m.routers.len(), 2);
        assert_eq!(m.dns.len(), MAX_DNS);
        for bad in [&[(OPT_SERVER, &[1u8, 2, 3][..])][..], &[(OPT_TYPE, &[1, 2])], &[(OPT_LEASE, &[0, 0, 1])], &[(OPT_ROUTER, &[1, 2, 3, 4, 5])], &[(OPT_DNS, &[])]] {
            assert_eq!(Message::parse(&server_msg(OFFER, bad)), Err(DhcpError::BadOption), "{bad:?}");
        }
        // An option running past the end.
        let mut cut = server_msg(OFFER, &[]);
        cut.truncate(243);
        cut.extend_from_slice(&[OPT_HOSTNAME, 10, b'a']);
        assert_eq!(Message::parse(&cut), Err(DhcpError::BadOption));
        assert_eq!(Message::parse(&ok[..239]), Err(DhcpError::TooShort));
        let mut nocookie = ok.clone();
        nocookie[236] = 0;
        assert_eq!(Message::parse(&nocookie), Err(DhcpError::Format));
        // Overload: options in the file field, followed once.
        let mut o = server_msg(ACK, &[(OPT_OVERLOAD, &[1])]);
        o[108..115].copy_from_slice(&[OPT_LEASE, 4, 0, 0, 0, 60, OPT_END]);
        assert_eq!(Message::parse(&o).unwrap().lease, Some(60));
        let mut o2 = server_msg(ACK, &[(OPT_OVERLOAD, &[3])]);
        o2[108..112].copy_from_slice(&[OPT_OVERLOAD, 1, 2, OPT_END]);
        o2[44..51].copy_from_slice(&[OPT_LEASE, 4, 0, 0, 0, 9, OPT_END]);
        assert_eq!(Message::parse(&o2).unwrap().lease, Some(9));
    }

    #[test]
    fn lease_times_are_put_in_order() {
        let mut m = Message { yiaddr: Ipv4::new(192, 0, 2, 15), lease: Some(100), mask: Some(Ipv4::new(255, 255, 255, 0)), ..Message::default() };
        let l = Lease::from_message(&m, 0, true).unwrap();
        assert_eq!((l.t1_s, l.t2_s, l.prefix), (50, 87, 24));
        m.t1 = Some(90);
        m.t2 = Some(80);
        let l = Lease::from_message(&m, 0, true).unwrap();
        assert_eq!((l.t1_s, l.t2_s), (50, 87));
        m.t1 = Some(10);
        m.t2 = Some(20);
        assert_eq!(Lease::from_message(&m, 0, true).map(|l| (l.t1_s, l.t2_s)), Some((10, 20)));
        m.t2 = Some(200);
        assert_eq!(Lease::from_message(&m, 0, true).map(|l| (l.t1_s, l.t2_s)), Some((50, 87)));
        m.lease = Some(0);
        assert!(Lease::from_message(&m, 0, true).is_none());
        m.lease = None;
        assert!(Lease::from_message(&m, 0, true).is_none());
        m.lease = Some(100);
        m.mask = Some(Ipv4::new(255, 0, 255, 0));
        assert!(Lease::from_message(&m, 0, true).is_none());
        m.mask = None;
        assert_eq!(Lease::from_message(&m, 0, true).unwrap().prefix, 24);
        for bad in [Ipv4::UNSPECIFIED, Ipv4::BROADCAST, Ipv4::new(224, 0, 0, 1), Ipv4::new(192, 0, 2, 255), Ipv4::new(192, 0, 2, 0)] {
            m.yiaddr = bad;
            assert!(Lease::from_message(&m, 0, true).is_none(), "{bad}");
        }
    }
}
