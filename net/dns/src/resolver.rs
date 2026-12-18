//! The stub resolver: asks the configured servers, over a [`Transport`]
//! the caller provides, and keeps what it learns in a [`Cache`].
//!
//! * **One query** ([`Resolver::exchange`]) has a random id and goes out
//!   from a socket bound to a random port (RFC 5452 9.2), kept for its
//!   retries as Windows keeps them. A datagram counts only if it comes
//!   from the address and port of a server this query was sent to, is a
//!   response with the query's id and repeats its question (name, ignoring
//!   case, type and class); anything else is dropped and counted
//!   ([`Stats::ignored`]) and the wait goes on.
//! * **Retries** follow Windows's schedule, measured on Windows 11 with
//!   two servers that never answer: the first server, again after 1 s,
//!   then every server after 3 s and 7 s, and the query fails with a
//!   timeout after 11 s ([`Timing::default`]). With servers on several
//!   adapters, the first round asks the first adapter's first server and
//!   the second round each adapter's first, as Windows's documented
//!   order says ("DNS client resolution timeouts"). A server that answers
//!   SERVFAIL, REFUSED or NOTIMP is not asked again by this query, and the
//!   next one is asked at once; when every server has failed so, the
//!   query fails with the first server's error. A FORMERR to a query with
//!   EDNS(0) is asked again without it (RFC 6891 7).
//! * **A truncated answer** (TC) is asked again over TCP of the same
//!   server (RFC 7766 5), as Windows does.
//! * **CNAME chains** are followed within an answer, at most
//!   [`MAX_CHAIN`] aliases, loops refused. An answer that stops at an
//!   alias is the chain: Windows does not ask for the alias itself (the
//!   server it asked recurses), and neither does OpOS.
//! * **Negative answers** (NXDOMAIN, and NOERROR without records of the
//!   type) rule out the servers of the adapter that gave them, as on
//!   Windows: the other adapters' servers are asked at once, and the
//!   negative answer stands only when none of them has the records. They
//!   are kept as RFC 2308 5 says: for the SOA's TTL or minimum,
//!   whichever is less; without an SOA they are not kept.

use crate::addr::Addr;
use crate::cache::{Answer, Cache};
use crate::message::{self, Message, RData, Record, rcode, rtype};
use crate::name::Name;
use alloc::vec::Vec;

/// Aliases followed for one name.
pub const MAX_CHAIN: usize = 8;
/// The ports random source ports come from (Windows's dynamic range).
pub const PORT_FIRST: u16 = 49152;

/// A DNS server, and the adapter (interface) whose server it is. Two are
/// the same server if their address and port are, whatever the adapter.
#[derive(Clone, Copy, Debug, Eq)]
pub struct Server {
    pub addr: Addr,
    pub port: u16,
    pub adapter: u32,
}

impl PartialEq for Server {
    fn eq(&self, o: &Server) -> bool {
        self.addr == o.addr && self.port == o.port
    }
}

impl Server {
    pub fn new(addr: Addr) -> Server {
        Server { addr, port: 53, adapter: 0 }
    }

    pub fn on(addr: Addr, adapter: u32) -> Server {
        Server { addr, port: 53, adapter }
    }
}

/// Which servers a round of a query asks (of those not ruled out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The first adapter's first server.
    Preferred,
    /// Each adapter's first server.
    First,
    /// Every server.
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Each round: whom it asks, and how long it then waits (ms).
    pub rounds: Vec<(Which, u32)>,
    /// How long a query over TCP may take (ms).
    pub tcp_ms: u32,
    /// Whether queries carry EDNS(0)'s OPT record.
    pub edns: bool,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing { rounds: alloc::vec![(Which::Preferred, 1000), (Which::First, 2000), (Which::All, 4000), (Which::All, 4000)], tcp_ms: 4000, edns: true }
    }
}

/// What the transport could not do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    /// The port asked for is taken.
    InUse,
    /// An ICMP error came back for something sent (the wait goes on).
    Unreachable,
    /// The connection was refused or reset (TCP).
    Refused,
    /// The time ran out (TCP).
    Timeout,
    /// Anything else (no route, no buffers, the family is not there).
    Failed,
}

/// The I/O the resolver needs. Times are milliseconds on a clock that
/// does not go back.
pub trait Transport {
    type Socket: Copy;
    fn now(&mut self) -> u64;
    fn random(&mut self) -> u32;
    /// A UDP socket for `family` (IPv4 if `v4`) bound to `port`.
    fn udp_open(&mut self, v4: bool, port: u16) -> Result<Self::Socket, NetError>;
    fn udp_send(&mut self, s: Self::Socket, to: &Server, data: &[u8]) -> Result<(), NetError>;
    /// The next datagram, waiting until `deadline` at most: its sender and
    /// its length in `buf` (Ok(None) when the time is up).
    fn udp_recv(&mut self, s: Self::Socket, buf: &mut [u8], deadline: u64) -> Result<Option<(Server, usize)>, NetError>;
    fn udp_close(&mut self, s: Self::Socket);
    /// One exchange over TCP (RFC 7766 8: each message after its length as
    /// two bytes): connect, send `query`, read one answer, close.
    fn tcp_exchange(&mut self, to: &Server, query: &[u8], deadline: u64) -> Result<Vec<u8>, NetError>;
}

/// Why a name could not be resolved (an answer that says it does not
/// exist is an [`Answer`], not an error).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No server answered in time.
    Timeout,
    /// Every server failed with this response code (SERVFAIL, REFUSED,
    /// NOTIMP, FORMERR).
    Server(u16),
    /// No servers are configured.
    NoServers,
    /// An answer could not be read (over TCP, where there is no other to
    /// wait for), or its CNAME chain is too long or loops.
    BadPacket,
    /// The name cannot be asked for (too long once the suffix is added).
    BadName,
    /// The sockets could not be had or used.
    Network,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Queries sent over UDP (retries included) and over TCP.
    pub udp_sent: u64,
    pub tcp_sent: u64,
    /// Datagrams dropped: from elsewhere, with another id or question, not
    /// responses, or unreadable.
    pub ignored: u64,
    /// Answers taken from the cache.
    pub cache_hits: u64,
}

pub struct Resolver {
    pub servers: Vec<Server>,
    pub timing: Timing,
    pub cache: Cache,
    pub stats: Stats,
    /// Take a truncated answer as it is (DnsQuery's
    /// DNS_QUERY_ACCEPT_TRUNCATED_RESPONSE): no TCP; one with no answers is
    /// a bad packet, as Windows reports it.
    pub accept_truncated: bool,
}

/// What one exchange got back: the answer message and the server.
struct Got {
    msg: Message,
}

impl Resolver {
    pub fn new(servers: Vec<Server>) -> Resolver {
        Resolver { servers, timing: Timing::default(), cache: Cache::new(), stats: Stats::default(), accept_truncated: false }
    }

    /// The records of `qtype` for `name` (after the aliases the answer
    /// gives), or the negative answer; from the resolver's own cache
    /// unless `bypass_cache`.
    pub fn resolve<T: Transport>(&mut self, t: &mut T, name: &Name, qtype: u16, bypass_cache: bool) -> Result<Answer, Error> {
        let mut cache = core::mem::take(&mut self.cache);
        let r = self.resolve_with(t, &mut cache, name, qtype, bypass_cache);
        self.cache = cache;
        r
    }

    /// The same with a cache kept elsewhere (dnsapi's, shared by the
    /// process's threads, is locked only while it is looked at).
    ///
    /// Like Windows, the resolver does not ask again for an alias the
    /// answer leaves open (a CNAME without the records it leads to): the
    /// server asked recurses; the chain is the answer.
    pub fn resolve_with<T: Transport, C: CacheAccess>(&mut self, t: &mut T, cache: &mut C, name: &Name, qtype: u16, bypass_cache: bool) -> Result<Answer, Error> {
        if !bypass_cache {
            let now = t.now();
            if let Some(a) = cache.get(now, name, qtype) {
                self.stats.cache_hits += 1;
                return Ok(a);
            }
        }
        let got = self.exchange(t, name, qtype)?;
        let (answer, ttl) = interpret(&got.msg, name, qtype)?;
        cache.put(t.now(), name, qtype, answer.clone(), ttl);
        Ok(answer)
    }

    /// Asks the servers for `name` and `qtype` until one answers.
    fn exchange<T: Transport>(&mut self, t: &mut T, name: &Name, qtype: u16) -> Result<Got, Error> {
        if self.servers.is_empty() {
            return Err(Error::NoServers);
        }
        let id = (t.random() & 0xFFFF) as u16;
        let mut edns = self.timing.edns;
        let mut query = message::query(id, name, qtype, edns);
        // One socket for each family the servers have, each on a random
        // port.
        let mut sockets: [Option<T::Socket>; 2] = [None, None];
        let mut failed: Vec<(Server, u16)> = Vec::new();
        let mut asked: Vec<Server> = Vec::new();
        // Adapters whose server said the name or type is not there, and
        // the first such answer.
        let mut negative: Option<Message> = None;
        let mut ruled_out: Vec<u32> = Vec::new();
        let servers = self.servers.clone();
        let result = (|| {
            let mut buf = alloc::vec![0u8; usize::from(message::EDNS_SIZE).max(message::UDP_PLAIN) + 1];
            for (which, wait) in self.timing.rounds.clone() {
                let active = live(&servers, &failed, &ruled_out);
                if active.is_empty() {
                    break;
                }
                let targets: Vec<Server> = match which {
                    Which::Preferred => active.iter().copied().filter(|s| s.adapter == active[0].adapter).take(1).collect(),
                    Which::First => active.iter().enumerate().filter(|(k, s)| !active[..*k].iter().any(|p| p.adapter == s.adapter)).map(|(_, s)| *s).collect(),
                    Which::All => active,
                };
                let mut sent_any = false;
                for s in &targets {
                    if self.send(t, &mut sockets, s, &query).is_ok() {
                        sent_any = true;
                        if !asked.contains(s) {
                            asked.push(*s);
                        }
                    } else if !failed.iter().any(|(f, _)| f == s) {
                        failed.push((*s, u16::MAX));
                    }
                }
                if !sent_any {
                    continue;
                }
                let mut deadline = t.now().saturating_add(u64::from(wait));
                'wait: loop {
                    let mut got = None;
                    for k in 0..2 {
                        let Some(sock) = sockets[k] else { continue };
                        // With two sockets, each is looked at in turn
                        // without waiting until the last moment.
                        let until = match (k, sockets[1 - k].is_some()) {
                            (_, false) => deadline,
                            (0, true) => t.now().saturating_add(20).min(deadline),
                            _ => t.now(),
                        };
                        match t.udp_recv(sock, &mut buf, until) {
                            Ok(Some((from, n))) => {
                                got = Some((from, n));
                                break;
                            }
                            Ok(None) | Err(NetError::Unreachable) => {}
                            Err(_) => {}
                        }
                    }
                    let Some((from, n)) = got else {
                        if t.now() >= deadline {
                            break 'wait;
                        }
                        continue;
                    };
                    if !asked.contains(&from) || failed.iter().any(|(f, _)| *f == from) {
                        self.stats.ignored += 1;
                        continue;
                    }
                    let Some(mut msg) = Message::parse(&buf[..n.min(buf.len())]).ok().filter(|m| answers(m, id, name, qtype) || (edns && bare_formerr(m, id))) else {
                        self.stats.ignored += 1;
                        continue;
                    };
                    if msg.header.tc && self.accept_truncated {
                        if msg.answers.is_empty() {
                            return Err(Error::BadPacket);
                        }
                        return Ok(Got { msg });
                    }
                    if msg.header.tc {
                        match self.over_tcp(t, &from, &query, id, name, qtype) {
                            Ok(m) => msg = m,
                            Err(_) => {
                                failed.push((from, u16::MAX));
                                if self.ask_next(t, &mut sockets, &servers, &failed, &ruled_out, &mut asked, &query) {
                                    // The server asked instead gets the
                                    // round's whole wait.
                                    deadline = deadline.max(t.now().saturating_add(u64::from(wait)));
                                    continue;
                                }
                                break 'wait;
                            }
                        }
                    }
                    match msg.rcode() {
                        rcode::NOERROR | rcode::NXDOMAIN => {
                            let positive = msg.rcode() == rcode::NOERROR && !matches!(interpret(&msg, name, qtype), Ok((Answer::NoData | Answer::NxDomain, _)));
                            let adapter = servers.iter().find(|s| **s == from).map_or(0, |s| s.adapter);
                            if positive || !live(&servers, &failed, &ruled_out).iter().any(|s| s.adapter != adapter) {
                                return Ok(Got { msg: if positive { msg } else { negative.take().unwrap_or(msg) } });
                            }
                            // Another adapter may know the name: its first
                            // server not yet asked is asked now.
                            ruled_out.push(adapter);
                            negative.get_or_insert(msg);
                            for s in live(&servers, &failed, &ruled_out) {
                                if !asked.iter().any(|a| a.adapter == s.adapter) && self.send(t, &mut sockets, &s, &query).is_ok() {
                                    asked.push(s);
                                }
                            }
                            deadline = deadline.max(t.now().saturating_add(u64::from(wait)));
                        }
                        rcode::FORMERR if edns => {
                            // RFC 6891 7: ask again without EDNS(0).
                            edns = false;
                            query = message::query(id, name, qtype, false);
                            let _ = self.send(t, &mut sockets, &from, &query);
                        }
                        code => {
                            failed.push((from, code));
                            if self.ask_next(t, &mut sockets, &servers, &failed, &ruled_out, &mut asked, &query) {
                                deadline = deadline.max(t.now().saturating_add(u64::from(wait)));
                            } else if live(&servers, &failed, &ruled_out).is_empty() {
                                break 'wait;
                            }
                        }
                    }
                }
            }
            // A negative answer from one adapter stands when the others
            // stayed silent or failed. Windows reports a server's failure
            // even when another server only stayed silent.
            if let Some(msg) = negative.take() {
                return Ok(Got { msg });
            }
            match failed.iter().find(|(_, c)| *c != u16::MAX) {
                Some((_, c)) => Err(Error::Server(*c)),
                None if asked.is_empty() => Err(Error::Network),
                None => Err(Error::Timeout),
            }
        })();
        for s in sockets.into_iter().flatten() {
            t.udp_close(s);
        }
        result
    }

    /// Sends `query` to `to` over the socket of its family (made on first
    /// use, on a random port).
    fn send<T: Transport>(&mut self, t: &mut T, sockets: &mut [Option<T::Socket>; 2], to: &Server, query: &[u8]) -> Result<(), NetError> {
        let k = usize::from(!to.addr.is_v4());
        if sockets[k].is_none() {
            let mut s = Err(NetError::Failed);
            for _ in 0..8 {
                let port = PORT_FIRST + (t.random() % u32::from(u16::MAX - PORT_FIRST + 1)) as u16;
                s = t.udp_open(to.addr.is_v4(), port);
                if !matches!(s, Err(NetError::InUse)) {
                    break;
                }
            }
            if matches!(s, Err(NetError::InUse)) {
                s = t.udp_open(to.addr.is_v4(), 0);
            }
            sockets[k] = Some(s?);
        }
        let sock = sockets[k].ok_or(NetError::Failed)?;
        t.udp_send(sock, to, query)?;
        self.stats.udp_sent += 1;
        Ok(())
    }

    /// After a server failed: asks the first one not yet asked and not
    /// failed. Whether there was one.
    #[allow(clippy::too_many_arguments)]
    fn ask_next<T: Transport>(&mut self, t: &mut T, sockets: &mut [Option<T::Socket>; 2], servers: &[Server], failed: &[(Server, u16)], ruled_out: &[u32], asked: &mut Vec<Server>, query: &[u8]) -> bool {
        for s in live(servers, failed, ruled_out) {
            if asked.contains(&s) {
                continue;
            }
            if self.send(t, sockets, &s, query).is_ok() {
                asked.push(s);
                return true;
            }
        }
        false
    }

    fn over_tcp<T: Transport>(&mut self, t: &mut T, to: &Server, query: &[u8], id: u16, name: &Name, qtype: u16) -> Result<Message, Error> {
        self.stats.tcp_sent += 1;
        let deadline = t.now().saturating_add(u64::from(self.timing.tcp_ms));
        let bytes = t.tcp_exchange(to, query, deadline).map_err(|e| if e == NetError::Timeout { Error::Timeout } else { Error::Network })?;
        let msg = Message::parse(&bytes).map_err(|_| Error::BadPacket)?;
        if !answers(&msg, id, name, qtype) {
            return Err(Error::BadPacket);
        }
        Ok(msg)
    }
}

/// Whether `m` is a FORMERR to the query `id` that does not repeat the
/// question: what old servers answer a query with EDNS(0) (RFC 1035 does
/// not ask a FORMERR to carry the question).
fn bare_formerr(m: &Message, id: u16) -> bool {
    m.header.id == id && m.header.qr && m.header.opcode == 0 && m.questions.is_empty() && m.rcode() == rcode::FORMERR
}

/// The servers still to be asked: not failed, on an adapter not ruled out.
fn live(servers: &[Server], failed: &[(Server, u16)], ruled_out: &[u32]) -> Vec<Server> {
    servers.iter().copied().filter(|s| !failed.iter().any(|(f, _)| f == s) && !ruled_out.contains(&s.adapter)).collect()
}

/// Whether `m` is a response to the query `id` for `name` and `qtype`.
/// (Records beyond the 64 kept of a section do not make it a stranger's.)
pub fn answers(m: &Message, id: u16, name: &Name, qtype: u16) -> bool {
    m.header.id == id
        && m.header.qr
        && m.header.opcode == 0
        && m.questions.len() == 1
        && m.questions[0].name == *name
        && m.questions[0].qtype == qtype
        && m.questions[0].qclass == message::CLASS_IN
}

/// What an answer says about `name` and `qtype`: the records (any CNAME
/// chain first, then the records of the type its last name owns), or
/// the negative answer; and for how long it may be kept.
pub fn interpret(m: &Message, name: &Name, qtype: u16) -> Result<(Answer, u32), Error> {
    let mut out: Vec<Record> = Vec::new();
    let mut owner = name.clone();
    let mut ttl = u32::MAX;
    for _ in 0..=MAX_CHAIN {
        if qtype != rtype::CNAME {
            if let Some(c) = m.answers.iter().find(|r| r.rtype == rtype::CNAME && r.class == message::CLASS_IN && r.name == owner) {
                let RData::Cname(target) = &c.data else { return Err(Error::BadPacket) };
                if out.iter().any(|r| r.name == *target) || *target == *name {
                    return Err(Error::BadPacket);
                }
                ttl = ttl.min(c.ttl);
                out.push(c.clone());
                owner = target.clone();
                continue;
            }
        }
        let recs: Vec<Record> = m.answers.iter().filter(|r| r.class == message::CLASS_IN && r.name == owner && (r.rtype == qtype || qtype == rtype::ANY)).cloned().collect();
        let negative_ttl = m.authority.iter().find_map(|r| match &r.data {
            RData::Soa(s) => Some(r.ttl.min(s.minimum)),
            _ => None,
        });
        if !recs.is_empty() {
            ttl = recs.iter().fold(ttl, |t, r| t.min(r.ttl));
            out.extend(recs);
            return Ok((Answer::Records(out), ttl));
        }
        if !out.is_empty() {
            // The chain stops at an alias whose records are not in this
            // answer: Windows gives the chain (NXDOMAIN after an alias is
            // about the alias, RFC 6604 3).
            if m.rcode() == rcode::NXDOMAIN {
                return Ok((Answer::NxDomain, negative_ttl.unwrap_or(0)));
            }
            return Ok((Answer::Records(out), ttl));
        }
        let neg = if m.rcode() == rcode::NXDOMAIN { Answer::NxDomain } else { Answer::NoData };
        return Ok((neg, negative_ttl.unwrap_or(0)));
    }
    Err(Error::BadPacket)
}

/// Where [`Resolver::resolve_with`] keeps answers.
pub trait CacheAccess {
    fn get(&mut self, now: u64, name: &Name, qtype: u16) -> Option<Answer>;
    fn put(&mut self, now: u64, name: &Name, qtype: u16, answer: Answer, ttl: u32);
}

impl CacheAccess for Cache {
    fn get(&mut self, now: u64, name: &Name, qtype: u16) -> Option<Answer> {
        Cache::get(self, now, name, qtype)
    }
    fn put(&mut self, now: u64, name: &Name, qtype: u16, answer: Answer, ttl: u32) {
        Cache::put(self, now, name, qtype, answer, ttl)
    }
}
