//! The peer's DNS server (Phase 6 piece 7): its own message encoder and
//! decoder (RFC 1035 4.1, AAAA by RFC 3596, a mirrored OPT record by RFC
//! 6891), written apart from `opos-dns`, over UDP and TCP (RFC 7766: each
//! message after its length in two bytes). It answers as 192.0.2.1 (the
//! lease's DNS server) and as 192.0.2.2 (a second server the tests name),
//! answering ARP for both.
//!
//! | Script | What the peer does |
//! | --- | --- |
//! | `dns-serve` | answers queries by name (below) until one for `end.peer.test`; "served U udp, T tcp, dropped D, spoofed S" |
//!
//! | Name | Answer |
//! | --- | --- |
//! | `a.peer.test` | A 198.51.100.1 (TTL 60) |
//! | `six.peer.test` | AAAA 2001:db8::1; other types: no records, with an SOA |
//! | `alias.peer.test` | CNAME `target.peer.test`, then A 198.51.100.2 |
//! | `missing.peer.test` | NXDOMAIN, with an SOA (minimum 30) |
//! | `fail.peer.test` | SERVFAIL from 192.0.2.1; A 198.51.100.3 from 192.0.2.2 |
//! | `lossy.peer.test` | the first query is lost; then A 198.51.100.4 |
//! | `big.peer.test` | over UDP: truncated (TC, no records); over TCP: 30 A records 198.51.101.0-29 |
//! | `spoof.peer.test` | first four forged answers (another id, another source port, another question, another source address), then A 198.51.100.5 |
//! | `time.peer.test` | A 198.51.100.6 (TTL 300) |
//! | `short.opos.test` | A 198.51.100.7 (a single label with the lease's suffix) |
//! | `end.peer.test` | A 127.0.0.1, and the script ends |
//! | `http.peer.test` | A 10.0.2.2 (the host through slirp: the C tests' web site, [`Peer::serve_names`]); other types: no records, with an SOA |
//! | anything else | NXDOMAIN with an SOA |

use super::Peer;
use super::frame::{GUEST_MAC, PEER_MAC};
use super::ip::*;
use super::tcp::{ACK, FIN, PSH, RST, SYN, Tcp, parse_tcp, tcp_bytes};
use std::time::Duration;

/// The second DNS server's address.
pub const DNS2_IP: Ip = [192, 0, 2, 2];
/// The address forged answers come from, and its MAC.
pub const FORGER_IP: Ip = [192, 0, 2, 99];
const FORGER_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x63];
const WAIT: Duration = Duration::from_secs(120);

const A: u16 = 1;
const CNAME: u16 = 5;
const SOA: u16 = 6;
const AAAA: u16 = 28;
const OPT: u16 = 41;

/// A query as the server reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub id: u16,
    /// The name in lower case, labels joined with dots.
    pub name: String,
    pub qtype: u16,
    /// The question section as it came (its case kept).
    pub question: Vec<u8>,
    pub edns: bool,
}

/// A query: one question, its name uncompressed; an OPT record or nothing
/// after it.
pub fn parse_query(b: &[u8]) -> Option<Query> {
    if b.len() < 12 || b[2] & 0x80 != 0 || u16::from_be_bytes([b[4], b[5]]) != 1 {
        return None;
    }
    let mut at = 12;
    let mut labels = Vec::new();
    loop {
        let l = usize::from(*b.get(at)?);
        if l == 0 {
            break;
        }
        if l > 63 {
            return None;
        }
        labels.push(String::from_utf8_lossy(b.get(at + 1..at + 1 + l)?).to_ascii_lowercase());
        at += 1 + l;
    }
    let qtype = u16::from_be_bytes([*b.get(at + 1)?, *b.get(at + 2)?]);
    let end = at + 5;
    let question = b.get(12..end)?.to_vec();
    let edns = u16::from_be_bytes([b[10], b[11]]) == 1 && b.get(end..end + 3) == Some(&[0, 0, 41][..]);
    Some(Query { id: u16::from_be_bytes([b[0], b[1]]), name: labels.join("."), qtype, question, edns })
}

fn put_name(out: &mut Vec<u8>, name: &str) {
    for l in name.split('.').filter(|l| !l.is_empty()) {
        out.push(l.len() as u8);
        out.extend_from_slice(l.as_bytes());
    }
    out.push(0);
}

/// One record: owner, type, TTL, data.
pub struct Rr {
    pub name: String,
    pub rtype: u16,
    pub ttl: u32,
    pub data: Vec<u8>,
}

fn rr(name: &str, rtype: u16, ttl: u32, data: Vec<u8>) -> Rr {
    Rr { name: name.into(), rtype, ttl, data }
}

fn name_data(name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    put_name(&mut v, name);
    v
}

fn soa() -> Rr {
    let mut d = name_data("ns.peer.test");
    put_name(&mut d, "admin.peer.test");
    for v in [1u32, 3600, 600, 86400, 30] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    rr("peer.test", SOA, 300, d)
}

/// A response to `q` (no compression: every name written out).
pub fn response(q: &Query, rcode: u8, tc: bool, answers: &[Rr], authority: &[Rr]) -> Vec<u8> {
    let mut b = Vec::with_capacity(512);
    b.extend_from_slice(&q.id.to_be_bytes());
    b.push(0x81 | if tc { 0x02 } else { 0 });
    b.push(0x80 | rcode);
    for n in [1, answers.len(), authority.len(), usize::from(q.edns)] {
        b.extend_from_slice(&(n as u16).to_be_bytes());
    }
    b.extend_from_slice(&q.question);
    for r in answers.iter().chain(authority) {
        put_name(&mut b, &r.name);
        b.extend_from_slice(&r.rtype.to_be_bytes());
        b.extend_from_slice(&1u16.to_be_bytes());
        b.extend_from_slice(&r.ttl.to_be_bytes());
        b.extend_from_slice(&(r.data.len() as u16).to_be_bytes());
        b.extend_from_slice(&r.data);
    }
    if q.edns {
        b.extend_from_slice(&[0, 0, OPT as u8, 0x04, 0xD0, 0, 0, 0, 0, 0, 0]);
    }
    b
}

/// What the server does with a query.
enum Reply {
    /// Send these messages (forged ones carry their own source).
    Send(Vec<(Ip, u16, Vec<u8>)>),
    Drop,
}

/// The server's state over one script.
#[derive(Default)]
struct Server {
    udp: usize,
    tcp: usize,
    dropped: usize,
    spoofed: usize,
    lossy_seen: bool,
    done: bool,
}

impl Server {
    /// The answer to `q`, which came to `to` (192.0.2.1 or .2) from the
    /// guest's `sport`.
    fn answer(&mut self, q: &Query, to: Ip, sport: u16, tcp: bool) -> Reply {
        let one = |data: Vec<u8>| vec![(to, 53, data)];
        let a = |last: [u8; 4], ttl: u32| rr(&q.name, A, ttl, last.to_vec());
        let plain = |answers: &[Rr]| response(q, 0, false, answers, &[]);
        let _ = sport;
        let msg = match q.name.as_str() {
            "a.peer.test" if q.qtype == A => plain(&[a([198, 51, 100, 1], 60)]),
            "six.peer.test" if q.qtype == AAAA => plain(&[rr(&q.name, AAAA, 60, vec![0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])]),
            "six.peer.test" => response(q, 0, false, &[], &[soa()]),
            "http.peer.test" if q.qtype == A => plain(&[a([10, 0, 2, 2], 60)]),
            "a.peer.test" | "time.peer.test" | "short.opos.test" | "end.peer.test" | "http.peer.test" if q.qtype != A => response(q, 0, false, &[], &[soa()]),
            "alias.peer.test" => {
                let mut ans = vec![rr(&q.name, CNAME, 300, name_data("target.peer.test"))];
                if q.qtype == A {
                    ans.push(rr("target.peer.test", A, 60, vec![198, 51, 100, 2]));
                }
                plain(&ans)
            }
            "fail.peer.test" if to == PEER_IP => response(q, 2, false, &[], &[]),
            "fail.peer.test" => plain(&[a([198, 51, 100, 3], 60)]),
            "lossy.peer.test" if !self.lossy_seen => {
                self.lossy_seen = true;
                self.dropped += 1;
                return Reply::Drop;
            }
            "lossy.peer.test" => plain(&[a([198, 51, 100, 4], 60)]),
            "big.peer.test" if !tcp => response(q, 0, true, &[], &[]),
            "big.peer.test" => plain(&(0..30u8).map(|k| a([198, 51, 101, k], 60)).collect::<Vec<_>>()),
            "spoof.peer.test" => {
                let good = plain(&[a([198, 51, 100, 5], 60)]);
                let mut forged = Vec::new();
                let mut wrong_id = q.clone();
                wrong_id.id ^= 0x5A5A;
                forged.push((to, 53, response(&wrong_id, 0, false, &[a([6, 6, 6, 1], 60)], &[])));
                forged.push((to, 5353, plain(&[a([6, 6, 6, 2], 60)])));
                let mut other = q.clone();
                other.question = name_data("spoog.peer.test");
                other.question.extend_from_slice(&[0, 1, 0, 1]);
                forged.push((to, 53, response(&other, 0, false, &[rr("spoog.peer.test", A, 60, vec![6, 6, 6, 3])], &[])));
                forged.push((FORGER_IP, 53, plain(&[a([6, 6, 6, 4], 60)])));
                self.spoofed += forged.len();
                forged.push((to, 53, good));
                return Reply::Send(forged);
            }
            "time.peer.test" => plain(&[a([198, 51, 100, 6], 300)]),
            "short.opos.test" => plain(&[a([198, 51, 100, 7], 60)]),
            "end.peer.test" => {
                self.done = true;
                plain(&[a([127, 0, 0, 1], 60)])
            }
            _ => response(q, 3, false, &[], &[soa()]),
        };
        Reply::Send(one(msg))
    }
}

/// A TCP connection to the server.
struct Conn {
    server: Ip,
    guest: u16,
    snd: u32,
    rcv: u32,
    buf: Vec<u8>,
}

const ISS: u32 = 0xD45_0000;

impl Peer {
    /// Serves the guest on this link for as long as the link lasts, with
    /// no script asking: leases it 192.0.2.15 for a day (this peer its
    /// router and DNS server), then answers its DNS queries (the names
    /// above). For runs whose guest asks for no scripts: the C tests, whose
    /// HTTP downloader finds the host's web site as `http.peer.test`.
    pub fn serve_names(mut self) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut queries = 0;
            if let Err(e) = self.dhcp("lease", &["dhcp", "lease", "86400"], "dhcp lease 86400") {
                return format!("network peer: {e}");
            }
            loop {
                match self.dns_serve() {
                    Ok(v) => queries += v.split_whitespace().nth(1).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0),
                    Err(_) => return format!("network peer: served {queries}+ DNS queries"),
                }
            }
        })
    }

    pub(super) fn run_dns(&mut self, words: &[&str]) -> Option<Result<String, String>> {
        if words.first().copied()? != "dns-serve" {
            return None;
        }
        Some(self.dns_serve())
    }

    fn dns_serve(&mut self) -> Result<String, String> {
        let mut srv = Server::default();
        let mut conns: Vec<Conn> = Vec::new();
        while !srv.done {
            let mut ids = 0u16;
            let got = self.wait(WAIT, |_, f, out| {
                if let Some(a) = parse_arp(f).filter(|a| a.op == 1 && (a.tpa == DNS2_IP || a.tpa == FORGER_IP) && a.spa != [0; 4]) {
                    let mac = if a.tpa == DNS2_IP { PEER_MAC } else { FORGER_MAC };
                    out.push(ether(a.sha, mac, 0x0806, &arp(2, mac, a.tpa, a.sha, a.spa)));
                    return None;
                }
                let p = parse_ipv4(f).filter(|p| p.src == GUEST_IP && (p.dst == PEER_IP || p.dst == DNS2_IP))?;
                if let Some((sport, 53, data)) = parse_udp(&p) {
                    let q = parse_query(&data)?;
                    srv.udp += 1;
                    if let Reply::Send(list) = srv.answer(&q, p.dst, sport, false) {
                        for (src, from_port, msg) in list {
                            ids = ids.wrapping_add(1);
                            let mac = if src == FORGER_IP { FORGER_MAC } else { PEER_MAC };
                            out.push(ether(GUEST_MAC, mac, 0x0800, &ipv4(src, GUEST_IP, 17, 0x5300 ^ ids, false, 0, &udp(src, from_port, GUEST_IP, sport, &msg))));
                        }
                    }
                    return Some(());
                }
                let t = parse_tcp(&p).filter(|t| t.dport == 53)?;
                let seg = |c: &Conn, flags: u8, seq: u32, data: &[u8]| {
                    let t = Tcp { sport: 53, dport: c.guest, seq, ack: c.rcv, flags, win: 65_535, mss: if flags & SYN != 0 { Some(1460) } else { None }, opts: Vec::new(), data: data.to_vec() };
                    ether(GUEST_MAC, PEER_MAC, 0x0800, &ipv4(c.server, GUEST_IP, 6, 0x5400, false, 0, &tcp_bytes(c.server, GUEST_IP, &t)))
                };
                if t.flags & SYN != 0 && t.flags & ACK == 0 {
                    conns.retain(|c| c.guest != t.sport);
                    let c = Conn { server: p.dst, guest: t.sport, snd: ISS.wrapping_add(1), rcv: t.seq.wrapping_add(1), buf: Vec::new() };
                    out.push(seg(&c, SYN | ACK, ISS, &[]));
                    conns.push(c);
                    return Some(());
                }
                let k = conns.iter().position(|c| c.guest == t.sport && c.server == p.dst)?;
                if t.flags & RST != 0 {
                    conns.remove(k);
                    return Some(());
                }
                let c = &mut conns[k];
                if !t.data.is_empty() && t.seq == c.rcv {
                    c.buf.extend_from_slice(&t.data);
                    c.rcv = c.rcv.wrapping_add(t.data.len() as u32);
                    let ack = seg(c, ACK, c.snd, &[]);
                    out.push(ack);
                    if c.buf.len() >= 2 && c.buf.len() >= 2 + usize::from(u16::from_be_bytes([c.buf[0], c.buf[1]])) {
                        let n = usize::from(u16::from_be_bytes([c.buf[0], c.buf[1]]));
                        let q = parse_query(&c.buf[2..2 + n]);
                        c.buf.drain(..2 + n);
                        if let Some(q) = q {
                            srv.tcp += 1;
                            let server = c.server;
                            if let Reply::Send(list) = srv.answer(&q, server, c.guest, true) {
                                let c = &mut conns[k];
                                for (_, _, msg) in list {
                                    let mut stream = (msg.len() as u16).to_be_bytes().to_vec();
                                    stream.extend_from_slice(&msg);
                                    for piece in stream.chunks(1000) {
                                        out.push(seg(c, ACK | PSH, c.snd, piece));
                                        c.snd = c.snd.wrapping_add(piece.len() as u32);
                                    }
                                }
                            }
                        }
                    }
                } else if !t.data.is_empty() {
                    // Out of order or again: acknowledge what is in order.
                    out.push(seg(c, ACK, c.snd, &[]));
                }
                let c = &mut conns[k];
                if t.flags & FIN != 0 && t.seq.wrapping_add(t.data.len() as u32) == c.rcv {
                    c.rcv = c.rcv.wrapping_add(1);
                    out.push(seg(c, FIN | ACK, c.snd, &[]));
                    conns.remove(k);
                }
                Some(())
            })?;
            if got.is_none() {
                return Ok(format!("fail no query within {} s (served {} udp, {} tcp)", WAIT.as_secs(), srv.udp, srv.tcp));
            }
        }
        Ok(format!("served {} udp, {} tcp, dropped {}, spoofed {}", srv.udp, srv.tcp, srv.dropped, srv.spoofed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(id: u16, name: &str, qtype: u16, edns: bool) -> Vec<u8> {
        let mut b = id.to_be_bytes().to_vec();
        b.extend_from_slice(&[1, 0, 0, 1, 0, 0, 0, 0, 0, u8::from(edns)]);
        put_name(&mut b, name);
        b.extend_from_slice(&qtype.to_be_bytes());
        b.extend_from_slice(&[0, 1]);
        if edns {
            b.extend_from_slice(&[0, 0, 41, 4, 0xD0, 0, 0, 0, 0, 0, 0]);
        }
        b
    }

    #[test]
    fn queries_are_read_and_answered() {
        let q = parse_query(&query(0x1234, "A.Peer.Test", A, true)).unwrap();
        assert_eq!((q.id, q.name.as_str(), q.qtype, q.edns), (0x1234, "a.peer.test", A, true));
        let mut s = Server::default();
        let Reply::Send(list) = s.answer(&q, PEER_IP, 50000, false) else { panic!() };
        let r = &list[0].2;
        // Header: the id, QR RD RA, one question, one answer, one OPT.
        assert_eq!(&r[..12], &[0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 1]);
        // The question as asked (case kept), then the record.
        assert_eq!(&r[12..29], b"\x01A\x04Peer\x04Test\x00\x00\x01\x00\x01");
        assert_eq!(&r[r.len() - 15..r.len() - 11], &[198, 51, 100, 1]);
        // SERVFAIL from the first server only; the forged answers come
        // first and are counted.
        let f = parse_query(&query(1, "fail.peer.test", A, false)).unwrap();
        let Reply::Send(l1) = s.answer(&f, PEER_IP, 1, false) else { panic!() };
        assert_eq!(l1[0].2[3] & 0xF, 2);
        let Reply::Send(l2) = s.answer(&f, DNS2_IP, 1, false) else { panic!() };
        assert_eq!(l2[0].2[3] & 0xF, 0);
        let sp = parse_query(&query(2, "spoof.peer.test", A, false)).unwrap();
        let Reply::Send(l3) = s.answer(&sp, PEER_IP, 1, false) else { panic!() };
        assert_eq!((l3.len(), s.spoofed), (5, 4));
        assert_eq!((l3[1].1, l3[3].0), (5353, FORGER_IP));
        // The first lossy query is dropped.
        let lq = parse_query(&query(3, "lossy.peer.test", A, false)).unwrap();
        assert!(matches!(s.answer(&lq, PEER_IP, 1, false), Reply::Drop));
        assert!(matches!(s.answer(&lq, PEER_IP, 1, false), Reply::Send(_)));
        // Truncated over UDP, whole over TCP.
        let bq = parse_query(&query(4, "big.peer.test", A, false)).unwrap();
        let Reply::Send(u) = s.answer(&bq, PEER_IP, 1, false) else { panic!() };
        assert_eq!((u[0].2[2] & 0x02, u[0].2[7]), (0x02, 0));
        let Reply::Send(t) = s.answer(&bq, PEER_IP, 1, true) else { panic!() };
        assert_eq!(t[0].2[7], 30);
        // Responses and compressed names are not queries.
        assert!(parse_query(&r[..]).is_none());
        let mut c = query(5, "x.peer.test", A, false);
        c[12] = 0xC0;
        assert!(parse_query(&c).is_none());
    }
}
