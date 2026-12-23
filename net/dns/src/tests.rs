//! Host tests: names, compression, every truncation, mutated messages,
//! pointer loops; the resolver against scripted servers on simulated
//! time; the cache, the hosts file and RFC 6724's order.

use crate::addr::Addr;
use crate::cache::{Answer, Cache};
use crate::hosts::{self, Hosts, Special, Take};
use crate::message::{self, Edns, Error, Header, Message, RData, Record, Soa, rcode, rtype};
use crate::name::Name;
use crate::order::{self, Candidate};
use crate::resolver::{self, NetError, Resolver, Server, Transport, Which};
use std::collections::VecDeque;
use std::vec::Vec;

fn n(s: &str) -> Name {
    Name::from_text(s).unwrap()
}

fn rec(name: &str, data: RData, ttl: u32) -> Record {
    let rtype = match &data {
        RData::A(_) => rtype::A,
        RData::Aaaa(_) => rtype::AAAA,
        RData::Cname(_) => rtype::CNAME,
        RData::Ptr(_) => rtype::PTR,
        RData::Ns(_) => rtype::NS,
        RData::Mx { .. } => rtype::MX,
        RData::Txt(_) => rtype::TXT,
        RData::Soa(_) => rtype::SOA,
        RData::Srv { .. } => rtype::SRV,
        RData::Other(_) => 99,
    };
    Record { name: n(name), rtype, class: message::CLASS_IN, ttl, data }
}

fn soa(zone: &str, ttl: u32, minimum: u32) -> Record {
    rec(zone, RData::Soa(Soa { mname: n("ns.example"), rname: n("host.example"), serial: 1, refresh: 2, retry: 3, expire: 4, minimum }), ttl)
}

/// A response to `q` with these records.
fn response(q: &Message, code: u16, answers: Vec<Record>, authority: Vec<Record>) -> Message {
    Message {
        header: Header { id: q.header.id, qr: true, rd: true, ra: true, rcode: code as u8, ..Header::default() },
        questions: q.questions.clone(),
        answers,
        authority,
        ..Message::default()
    }
}

/// A response with every kind of record, compressed.
fn sample() -> Vec<u8> {
    let q = Message::parse(&message::query(0x1234, &n("www.example.com"), rtype::A, true)).unwrap();
    let mut m = response(
        &q,
        0,
        vec![
            rec("www.example.com", RData::Cname(n("web.example.com")), 300),
            rec("web.example.com", RData::A([192, 0, 2, 7]), 60),
            rec("web.example.com", RData::Aaaa([0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7]), 60),
            rec("example.com", RData::Mx { preference: 10, exchange: n("mail.example.com") }, 60),
            rec("example.com", RData::Txt(vec![b"v=spf1".to_vec(), b"".to_vec()]), 60),
            rec("_x._tcp.example.com", RData::Srv { priority: 1, weight: 2, port: 80, target: n("web.example.com") }, 60),
            rec("7.2.0.192.in-addr.arpa", RData::Ptr(n("web.example.com")), 60),
        ],
        vec![soa("example.com", 3600, 300), rec("example.com", RData::Ns(n("ns.example.com")), 60)],
    );
    m.additional.push(rec("ns.example.com", RData::Other(vec![1, 2, 3]), 5));
    m.edns = Some(Edns { udp_size: 1232, ext_rcode: 0, version: 0, dnssec_ok: true });
    m.encode()
}

// ------------------------------------------------------------- names ----

#[test]
fn names_from_text() {
    assert_eq!(n("www.example.com").wire(), b"\x03www\x07example\x03com\x00");
    assert_eq!(n("www.example.com."), n("WWW.Example.COM"));
    assert!(n(".").is_root());
    assert_eq!(n(".").to_text(), ".");
    assert_eq!(n("a.b.").to_text(), "a.b");
    for bad in ["", "..", ".a", "a..b", "a.b.."] {
        assert_eq!(Name::from_text(bad), Err(Error::EmptyLabel), "{bad:?}");
    }
    let l63 = "x".repeat(63);
    assert!(Name::from_text(&l63).is_ok());
    assert_eq!(Name::from_text(&"x".repeat(64)), Err(Error::LabelTooLong));
    // 255 bytes on the wire: four labels of 63, 61 and the root.
    let longest = format!("{l63}.{l63}.{l63}.{}", "y".repeat(61));
    assert_eq!(n(&longest).wire().len(), 255);
    assert_eq!(Name::from_text(&format!("{longest}y")), Err(Error::NameTooLong));
    assert_eq!(n("a\\b. c").to_text(), "a\\092b.\\032c");
    assert_eq!(n("foo").join(&n("opos.test")).unwrap(), n("foo.opos.test"));
    assert_eq!(n(&longest).join(&n("a")), Err(Error::NameTooLong));
    assert_eq!(n("a.b.c").label_count(), 3);
    assert_eq!(n("Host.Example").to_bytes(), b"Host.Example");
}

#[test]
fn names_follow_pointers_backwards_only() {
    // 12 bytes of header, then "example.com" at 12, then a name at 25:
    // "www" and a pointer to 12.
    let mut m = vec![0u8; 12];
    m.extend_from_slice(b"\x07example\x03com\x00");
    m.extend_from_slice(b"\x03www\xC0\x0C");
    let (name, next) = Name::read(&m, 25).unwrap();
    assert_eq!((name.to_text().as_str(), next), ("www.example.com", 31));
    // A pointer to itself, to the byte after it, and two pointing at each
    // other.
    let mut p = vec![0u8; 12];
    p.extend_from_slice(&[0xC0, 12]);
    assert_eq!(Name::read(&p, 12), Err(Error::BadPointer));
    let mut p = vec![0u8; 12];
    p.extend_from_slice(&[0xC0, 14, 0]);
    assert_eq!(Name::read(&p, 12), Err(Error::BadPointer));
    let mut p = vec![0u8; 12];
    p.extend_from_slice(&[0xC0, 14, 0xC0, 12]);
    assert_eq!(Name::read(&p, 14), Err(Error::BadPointer));
    // A label, then a pointer back to that label: a loop through what was
    // already read.
    let mut p = vec![0u8; 12];
    p.extend_from_slice(b"\x01a\xC0\x0C");
    assert_eq!(Name::read(&p, 12), Err(Error::BadPointer));
    // Pointers that go back step by step are fine.
    let mut p = vec![0u8; 12];
    p.extend_from_slice(b"\x01a\x00\x01b\xC0\x0C\x01c\xC0\x0F");
    assert_eq!(Name::read(&p, 19).unwrap().0, n("c.b.a"));
    // Label types 01 and 10.
    for t in [0x40u8, 0x80] {
        let mut p = vec![0u8; 12];
        p.extend_from_slice(&[t | 1, b'a', 0]);
        assert_eq!(Name::read(&p, 12), Err(Error::BadLabelType));
    }
    // A pointer cut in half, a label longer than the rest.
    assert_eq!(Name::read(&[0xC0], 0), Err(Error::Truncated));
    assert_eq!(Name::read(b"\x05ab", 0), Err(Error::Truncated));
    // Compression cannot make a name longer than 255 bytes: 128 labels of
    // one byte each pointing back to the one before.
    let mut p = vec![0u8; 0];
    p.extend_from_slice(b"\x01a\x00");
    for k in 0..200usize {
        let prev = if k == 0 { 0 } else { 3 + (k - 1) * 4 };
        p.extend_from_slice(&[1, b'b', 0xC0 | (prev >> 8) as u8, prev as u8]);
    }
    assert_eq!(Name::read(&p, p.len() - 4), Err(Error::NameTooLong));
}

#[test]
fn every_pointer_target_in_a_message_terminates() {
    // Every two-byte pointer at every place in a sample message: each read
    // ends (an answer or an error) within the message's size in steps.
    let m = sample();
    for at in 12..m.len() - 1 {
        for target in 0..m.len().min(0x3FFF) {
            let mut x = m.clone();
            x[at] = 0xC0 | (target >> 8) as u8;
            x[at + 1] = target as u8;
            let _ = Message::parse(&x);
        }
    }
}

// ---------------------------------------------------------- messages ----

#[test]
fn messages_round_trip_with_compression() {
    let bytes = sample();
    let m = Message::parse(&bytes).unwrap();
    assert_eq!(m.header.id, 0x1234);
    assert_eq!(m.answers.len(), 7);
    assert_eq!(m.authority.len(), 2);
    assert_eq!(m.additional.len(), 1);
    assert_eq!(m.edns, Some(Edns { udp_size: 1232, ext_rcode: 0, version: 0, dnssec_ok: true }));
    assert_eq!(m.answers[1].data, RData::A([192, 0, 2, 7]));
    assert_eq!(m.answers[4].data, RData::Txt(vec![b"v=spf1".to_vec(), Vec::new()]));
    assert_eq!(m.encode(), bytes);
    // Compression made it smaller than the names written out.
    let names: usize = m.answers.iter().map(|r| r.name.wire().len()).sum();
    let pointers = bytes.windows(2).filter(|w| w[0] == 0xC0).count();
    assert!(pointers >= 12 && bytes.len() < names + 220, "{} bytes, {pointers} pointers", bytes.len());
    // A query: the question and an OPT record of 1232 bytes.
    let q = message::query(7, &n("a.example"), rtype::AAAA, true);
    assert_eq!(&q[..12], &[0, 7, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1]);
    assert_eq!(&q[q.len() - 11..], &[0, 0, 41, 4, 0xD0, 0, 0, 0, 0, 0, 0]);
    let q = message::query(7, &n("a.example"), rtype::AAAA, false);
    assert_eq!(q.len(), 12 + 11 + 4);
}

#[test]
fn every_truncation_is_refused() {
    let bytes = sample();
    for k in 0..bytes.len() {
        assert!(Message::parse(&bytes[..k]).is_err(), "{k} of {} bytes", bytes.len());
    }
    // A byte too many.
    let mut more = bytes.clone();
    more.push(0);
    assert_eq!(Message::parse(&more), Err(Error::Malformed));
}

#[test]
fn records_must_fill_their_length() {
    let q = Message::parse(&message::query(1, &n("x"), rtype::A, false)).unwrap();
    let base = response(&q, 0, vec![rec("x", RData::A([1, 2, 3, 4]), 5)], vec![]).encode();
    // RDLENGTH 3 and 5 for an A record (the message cut or padded to fit).
    let rdlen = base.len() - 6;
    for len in [3u16, 5] {
        let mut b = base.clone();
        b[rdlen..rdlen + 2].copy_from_slice(&len.to_be_bytes());
        b.resize(base.len() - 4 + usize::from(len), 0);
        assert_eq!(Message::parse(&b), Err(Error::BadRecord));
    }
    // A CNAME whose name runs past its RDLENGTH.
    let base = response(&q, 0, vec![rec("x", RData::Cname(n("abc")), 5)], vec![]).encode();
    let mut b = base.clone();
    let at = b.len() - 5 - 2;
    b[at..at + 2].copy_from_slice(&3u16.to_be_bytes());
    b.truncate(b.len() - 2);
    assert!(Message::parse(&b).is_err());
    // A second OPT, and an OPT in the answers.
    let mut m = Message::parse(&sample()).unwrap();
    m.edns = None;
    let mut b = m.encode();
    let opt = [0u8, 0, 41, 4, 0xD0, 0, 0, 0, 0, 0, 0];
    b.extend_from_slice(&opt);
    b.extend_from_slice(&opt);
    let ar = u16::from_be_bytes([b[10], b[11]]) + 2;
    b[10..12].copy_from_slice(&ar.to_be_bytes());
    assert_eq!(Message::parse(&b), Err(Error::Malformed));
}

#[test]
fn sections_keep_at_most_64_records() {
    let q = Message::parse(&message::query(1, &n("many.example"), rtype::A, false)).unwrap();
    let answers: Vec<Record> = (0..100u8).map(|i| rec("many.example", RData::A([10, 0, 0, i]), 60)).collect();
    let m = Message::parse(&response(&q, 0, answers, vec![soa("example", 60, 60)]).encode()).unwrap();
    assert_eq!((m.answers.len(), m.skipped, m.authority.len()), (64, 36, 1));
    // Counts that the message cannot hold are refused at once.
    let mut b = message::query(1, &n("x"), rtype::A, false);
    b[6..8].copy_from_slice(&0xFFFFu16.to_be_bytes());
    assert_eq!(Message::parse(&b), Err(Error::Truncated));
    assert_eq!(Message::parse(&vec![0u8; 65_536]), Err(Error::TooLong));
}

/// xorshift64*, seeded: every failure can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn mutated_messages_never_panic() {
    let q = Message::parse(&message::query(0x1234, &n("www.example.com"), rtype::A, true)).unwrap();
    let samples = [sample(), response(&q, 3, vec![], vec![soa("example.com", 60, 30)]).encode(), message::query(9, &n("a.b.c"), rtype::AAAA, true)];
    let mut rng = Rng(0x0DD5_EED5_1234_5678);
    let mut parsed = 0;
    for round in 0..300_000 {
        let mut b = samples[round % samples.len()].clone();
        let flips = 1 + rng.below(4);
        for _ in 0..flips {
            let at = rng.below(b.len());
            match rng.below(4) {
                0 => b[at] = rng.next() as u8,
                1 => b[at] ^= 1 << rng.below(8),
                2 => b[at] = [0, 0xC0, 0x3F, 0xFF, 63, 64][rng.below(6)],
                _ => b.truncate(at.max(1)),
            }
        }
        if let Ok(m) = Message::parse(&b) {
            parsed += 1;
            let _ = m.encode();
            if let Some(q) = m.questions.first() {
                let _ = resolver::interpret(&m, &q.name, q.qtype);
            }
        }
    }
    assert!(parsed > 1000, "only {parsed} mutated messages parsed: the mutations are too coarse");
    // Random bytes.
    for _ in 0..100_000 {
        let len = rng.below(600);
        let b: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        let _ = Message::parse(&b);
    }
}

// --------------------------------------------------------- addresses ----

#[test]
fn addresses_and_reverse_names() {
    assert_eq!(Addr::parse("192.0.2.1"), Some(Addr::V4([192, 0, 2, 1])));
    for bad in ["192.0.2", "192.0.2.256", "01.2.3.4", "1.2.3.4.", "", "::1::", "1:2:3:4:5:6:7:8:9", "12345::", ":1", "1:"] {
        assert_eq!(Addr::parse(bad), None, "{bad:?}");
    }
    let v6 = Addr::parse("2001:db8::1").unwrap();
    assert_eq!(v6, Addr::V6([0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]));
    assert_eq!(v6.to_string(), "2001:db8::1");
    assert_eq!(Addr::parse("::ffff:1.2.3.4").unwrap().mapped_v4(), Some([1, 2, 3, 4]));
    assert_eq!(Addr::parse("::").unwrap().to_string(), "::");
    assert_eq!(Addr::parse("1:0:0:2:0:0:0:3").unwrap().to_string(), "1:0:0:2::3");
    assert_eq!(Addr::parse("1:0:0:2:0:0:3:4").unwrap().to_string(), "1::2:0:0:3:4");
    assert_eq!(Addr::parse("1:2:3:4:5:6:7:0").unwrap().to_string(), "1:2:3:4:5:6:7:0");
    assert_eq!(Addr::V4([192, 0, 2, 7]).reverse_name(), n("7.2.0.192.in-addr.arpa"));
    assert_eq!(v6.reverse_name().to_text(), "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.8.b.d.0.1.0.0.2.ip6.arpa");
    for a in [Addr::V4([10, 1, 2, 3]), v6, Addr::LOCALHOST6] {
        assert_eq!(Addr::from_reverse_name(&a.reverse_name()), Some(a));
    }
    assert_eq!(Addr::from_reverse_name(&n("1.2.3.in-addr.arpa")), None);
    assert_eq!(Addr::from_reverse_name(&n("256.2.3.4.in-addr.arpa")), None);
}

// ----------------------------------------------------- hosts, cache ----

#[test]
fn the_hosts_file() {
    let text = b"# Copyright (c) 1993-2009 Microsoft Corp.\r\n\
        #\r\n\
        \t192.0.2.10   web.example  www.example   # a comment\r\n\
        2001:db8::10 web.example\r\n\
        not-an-address  bad.example\r\n\
        192.0.2.11\r\n\
        192.0.2.12 WEB.example\n\
        192.0.2.10 alias.example #web.example\n\
        10.0.0.1 a..b ok.example\n";
    let h = Hosts::parse(text);
    assert_eq!(h.lookup(&n("WWW.EXAMPLE"), true), [Addr::V4([192, 0, 2, 10])]);
    assert_eq!(h.lookup(&n("web.example"), true), [Addr::V4([192, 0, 2, 10]), Addr::V4([192, 0, 2, 12])]);
    assert_eq!(h.lookup(&n("web.example"), false), [Addr::parse("2001:db8::10").unwrap()]);
    assert!(h.lookup(&n("bad.example"), true).is_empty());
    assert_eq!(h.lookup(&n("ok.example"), true), [Addr::V4([10, 0, 0, 1])]);
    assert!(h.knows(&n("alias.example")) && !h.knows(&n("missing.example")));
    assert_eq!(h.reverse(&Addr::V4([192, 0, 2, 10])), Some(&n("web.example")));
    assert_eq!(h.entries.len(), 5);
    // Special names.
    let suffix = n("opos.test");
    assert_eq!(hosts::special(&n("localhost"), b"OPOS", Some(&suffix)), Some(Special::Localhost));
    assert_eq!(hosts::special(&n("LocalHost."), b"OPOS", None), Some(Special::Localhost));
    assert_eq!(hosts::special(&n("opos"), b"OPOS", Some(&suffix)), Some(Special::OwnName));
    assert_eq!(hosts::special(&n("opos.opos.test"), b"OPOS", Some(&suffix)), Some(Special::OwnName));
    assert_eq!(hosts::special(&n("opos.example"), b"OPOS", Some(&suffix)), None);
    assert_eq!(hosts::special(&n("example"), b"OPOS", Some(&suffix)), None);
}

#[test]
fn addrconfig_spares_the_special_names_of_a_named_family() {
    // (the program named the family, the computer has an address of it)
    assert_eq!(hosts::addrconfig(false, true), Take::All);
    assert_eq!(hosts::addrconfig(true, true), Take::All);
    assert_eq!(hosts::addrconfig(true, false), Take::Special);
    assert_eq!(hosts::addrconfig(false, false), Take::None);
}

#[test]
fn the_cache_counts_down_and_forgets() {
    let mut c = Cache::new();
    let name = n("a.example");
    let r = vec![rec("a.example", RData::A([1, 1, 1, 1]), 30)];
    c.put(1000, &name, rtype::A, Answer::Records(r.clone()), 30);
    match c.get(11_500, &n("A.EXAMPLE"), rtype::A) {
        Some(Answer::Records(v)) => assert_eq!(v[0].ttl, 20),
        x => panic!("{x:?}"),
    }
    assert_eq!(c.get(31_000, &name, rtype::A), None);
    assert!(c.is_empty());
    // A TTL of 0 keeps nothing; negative answers are capped at 900 s.
    c.put(0, &name, rtype::A, Answer::Records(r.clone()), 0);
    assert!(c.is_empty());
    c.put(0, &name, rtype::AAAA, Answer::NxDomain, 100_000);
    assert_eq!(c.get(899_000, &name, rtype::AAAA), Some(Answer::NxDomain));
    assert_eq!(c.get(900_000, &name, rtype::AAAA), None);
    // Full: what expires soonest goes.
    for k in 0..300u32 {
        c.put(0, &n(&format!("n{k}.example")), rtype::A, Answer::NoData, 10 + k);
    }
    assert_eq!(c.len(), cache_max());
    assert_eq!(c.get(0, &n("n0.example"), rtype::A), None);
    assert_eq!(c.get(0, &n("n299.example"), rtype::A), Some(Answer::NoData));
}

fn cache_max() -> usize {
    crate::cache::MAX_ENTRIES
}

// ---------------------------------------------------------- RFC 6724 ----

fn cand(d: &str, s: Option<(&str, u8)>) -> Candidate {
    Candidate { dest: Addr::parse(d).unwrap(), source: s.map(|(a, p)| (Addr::parse(a).unwrap(), p)) }
}

fn sorted(mut v: Vec<Candidate>) -> Vec<String> {
    order::sort(&mut v);
    v.iter().map(|c| c.dest.to_string()).collect()
}

#[test]
fn rfc_6724_examples() {
    // Section 10.2's examples.
    assert_eq!(sorted(vec![cand("2001:db8:1::1", Some(("2001:db8:1::2", 64))), cand("fe80::1", Some(("fe80::2", 64)))]), ["fe80::1", "2001:db8:1::1"]);
    assert_eq!(sorted(vec![cand("2001:db8:1::1", Some(("fe80::2", 64))), cand("10.1.2.3", Some(("10.1.2.4", 8)))]), ["10.1.2.3", "2001:db8:1::1"]);
    assert_eq!(sorted(vec![cand("2001:db8:1::1", Some(("2001:db8:1::2", 64))), cand("10.1.2.3", Some(("10.1.2.4", 8)))]), ["2001:db8:1::1", "10.1.2.3"]);
    assert_eq!(sorted(vec![cand("2001:db8:1::1", Some(("2001:db8:1::2", 64))), cand("fec0::1", Some(("fec0::2", 64)))]), ["2001:db8:1::1", "fec0::1"]);
    assert_eq!(sorted(vec![cand("2001:db8:1::1", Some(("2001:db8:1::2", 64))), cand("::1", Some(("::1", 128)))]), ["::1", "2001:db8:1::1"]);
    // Unreachable last; IPv6 loopback before IPv4 loopback.
    assert_eq!(sorted(vec![cand("192.0.2.1", None), cand("127.0.0.1", Some(("127.0.0.1", 8))), cand("::1", Some(("::1", 128)))]), ["::1", "127.0.0.1", "192.0.2.1"]);
    // Rule 9 for IPv4: the destination on the source's own subnet first.
    assert_eq!(sorted(vec![cand("198.51.100.9", Some(("192.0.2.15", 24))), cand("192.0.2.9", Some(("192.0.2.15", 24)))]), ["192.0.2.9", "198.51.100.9"]);
    // Equal: the order given.
    assert_eq!(sorted(vec![cand("192.0.2.9", Some(("192.0.2.15", 24))), cand("192.0.2.8", Some(("192.0.2.15", 24)))]), ["192.0.2.9", "192.0.2.8"]);
}

// ----------------------------------------------------------- resolver ----

/// What a scripted server does with a query it gets.
type Script = Box<dyn FnMut(&Server, &Message, u64, bool) -> Vec<Reply>>;

/// A datagram (or a TCP answer) a script sends: after `delay` ms, from
/// `from` (the server itself unless spoofed).
struct Reply {
    delay: u64,
    from: Option<Server>,
    bytes: Vec<u8>,
}

fn reply(m: Message) -> Reply {
    Reply { delay: 5, from: None, bytes: m.encode() }
}

struct Sim {
    now: u64,
    rng: Rng,
    script: Script,
    /// (when, to socket, from, bytes).
    pending: VecDeque<(u64, u32, Server, Vec<u8>)>,
    sockets: Vec<(u32, u16, bool)>,
    next_socket: u32,
    /// (time, server, socket's port, id, EDNS) of each query sent.
    log: Vec<(u64, Server, u16, u16, bool)>,
    tcp_log: Vec<(u64, Server)>,
    in_use: Vec<u16>,
}

impl Sim {
    fn new(script: Script) -> Sim {
        Sim { now: 0, rng: Rng(42), script, pending: VecDeque::new(), sockets: Vec::new(), next_socket: 1, log: Vec::new(), tcp_log: Vec::new(), in_use: Vec::new() }
    }
}

impl Transport for Sim {
    type Socket = u32;
    fn now(&mut self) -> u64 {
        self.now
    }
    fn random(&mut self) -> u32 {
        self.rng.next() as u32
    }
    fn udp_open(&mut self, v4: bool, port: u16) -> Result<u32, NetError> {
        if self.in_use.contains(&port) {
            return Err(NetError::InUse);
        }
        let id = self.next_socket;
        self.next_socket += 1;
        self.sockets.push((id, if port == 0 { 50_000 } else { port }, v4));
        Ok(id)
    }
    fn udp_send(&mut self, s: u32, to: &Server, data: &[u8]) -> Result<(), NetError> {
        let port = self.sockets.iter().find(|x| x.0 == s).unwrap().1;
        let q = Message::parse(data).unwrap();
        self.log.push((self.now, *to, port, q.header.id, q.edns.is_some()));
        for r in (self.script)(to, &q, self.now, false) {
            let at = self.now + r.delay;
            let k = self.pending.iter().position(|p| p.0 > at).unwrap_or(self.pending.len());
            self.pending.insert(k, (at, s, r.from.unwrap_or(*to), r.bytes));
        }
        Ok(())
    }
    fn udp_recv(&mut self, s: u32, buf: &mut [u8], deadline: u64) -> Result<Option<(Server, usize)>, NetError> {
        match self.pending.iter().position(|p| p.1 == s && p.0 <= deadline) {
            Some(k) => {
                let (at, _, from, bytes) = self.pending.remove(k).unwrap();
                self.now = self.now.max(at);
                let len = bytes.len().min(buf.len());
                buf[..len].copy_from_slice(&bytes[..len]);
                Ok(Some((from, len)))
            }
            None => {
                self.now = self.now.max(deadline);
                Ok(None)
            }
        }
    }
    fn udp_close(&mut self, s: u32) {
        self.sockets.retain(|x| x.0 != s);
        self.pending.retain(|p| p.1 != s);
    }
    fn tcp_exchange(&mut self, to: &Server, query: &[u8], deadline: u64) -> Result<Vec<u8>, NetError> {
        self.tcp_log.push((self.now, *to));
        let q = Message::parse(query).unwrap();
        let mut r = (self.script)(to, &q, self.now, true);
        if r.is_empty() {
            self.now = deadline;
            return Err(NetError::Timeout);
        }
        let r = r.remove(0);
        self.now += r.delay;
        Ok(r.bytes)
    }
}

const S1: Server = Server { addr: Addr::V4([192, 0, 2, 1]), port: 53, adapter: 0 };
const S2: Server = Server { addr: Addr::V4([192, 0, 2, 2]), port: 53, adapter: 0 };

fn resolver() -> Resolver {
    Resolver::new(vec![S1, S2])
}

fn a_records(a: &Answer) -> Vec<[u8; 4]> {
    match a {
        Answer::Records(r) => r.iter().filter_map(|r| if let RData::A(x) = r.data { Some(x) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// A server that answers every name with 192.0.2.(the name's length).
fn simple(q: &Message) -> Message {
    let name = q.questions[0].name.clone();
    let rec = match q.questions[0].qtype {
        rtype::AAAA => Record { name: name.clone(), rtype: rtype::AAAA, class: 1, ttl: 60, data: RData::Aaaa([0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, name.wire().len() as u8]) },
        _ => Record { name: name.clone(), rtype: rtype::A, class: 1, ttl: 60, data: RData::A([192, 0, 2, name.wire().len() as u8]) },
    };
    response(q, 0, vec![rec], vec![])
}

#[test]
fn a_and_aaaa_answered_and_cached() {
    let mut sim = Sim::new(Box::new(|_, q, _, _| vec![reply(simple(q))]));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("host.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 14]]);
    let aaaa = r.resolve(&mut sim, &n("host.example"), rtype::AAAA, false).unwrap();
    assert!(matches!(&aaaa, Answer::Records(v) if v.len() == 1 && v[0].data == RData::Aaaa([0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 14])));
    assert_eq!(sim.log.len(), 2);
    // Both queries to the first server, with EDNS(0), from random ports
    // in the dynamic range, with different ids.
    assert!(sim.log.iter().all(|l| l.1 == S1 && l.2 >= 49152 && l.4));
    assert_ne!(sim.log[0].3, sim.log[1].3);
    // Cached: no query; after the TTL: asked again.
    sim.now += 30_000;
    assert_eq!(a_records(&r.resolve(&mut sim, &n("HOST.example"), rtype::A, false).unwrap()), [[192, 0, 2, 14]]);
    assert_eq!((sim.log.len(), r.stats.cache_hits), (2, 1));
    sim.now += 31_000;
    r.resolve(&mut sim, &n("host.example"), rtype::A, false).unwrap();
    assert_eq!(sim.log.len(), 3);
    // Unless the cache is bypassed.
    r.resolve(&mut sim, &n("host.example"), rtype::A, true).unwrap();
    assert_eq!(sim.log.len(), 4);
}

#[test]
fn ports_in_use_are_skipped() {
    let mut sim = Sim::new(Box::new(|_, q, _, _| vec![reply(simple(q))]));
    sim.in_use = (49152..=65535).collect();
    let mut r = resolver();
    r.resolve(&mut sim, &n("x.example"), rtype::A, false).unwrap();
    assert_eq!(sim.log[0].2, 50_000, "the transport's own choice after eight ports in use");
}

#[test]
fn cname_chains() {
    // In one answer.
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        let qn = q.questions[0].name.clone();
        let recs = if qn == n("www.example") {
            vec![rec("www.example", RData::Cname(n("web.example")), 100), rec("web.example", RData::Cname(n("cdn.example")), 50), rec("cdn.example", RData::A([10, 0, 0, 1]), 20)]
        } else if qn == n("alias.example") {
            vec![rec("alias.example", RData::Cname(n("target.example")), 100)]
        } else if qn == n("target.example") {
            vec![rec("target.example", RData::A([10, 0, 0, 2]), 30)]
        } else if qn == n("loop.example") {
            vec![rec("loop.example", RData::Cname(n("loop2.example")), 100), rec("loop2.example", RData::Cname(n("loop.example")), 100)]
        } else if qn == n("open1.example") {
            vec![rec("open1.example", RData::Cname(n("open2.example")), 100)]
        } else if qn == n("open2.example") {
            vec![rec("open2.example", RData::Cname(n("open1.example")), 100)]
        } else if qn == n("gone.example") {
            vec![rec("gone.example", RData::Cname(n("nothing.example")), 100)]
        } else {
            return vec![reply(response(q, rcode::NXDOMAIN as u16, vec![], vec![soa("example", 60, 60)]))];
        };
        let code = if qn == n("gone.example") { rcode::NXDOMAIN } else { 0 };
        vec![reply(response(q, code, recs, if code != 0 { vec![soa("example", 60, 60)] } else { vec![] }))]
    }));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("www.example"), rtype::A, false).unwrap();
    let Answer::Records(v) = &a else { panic!("{a:?}") };
    assert_eq!(v.iter().map(|r| r.rtype).collect::<Vec<_>>(), [rtype::CNAME, rtype::CNAME, rtype::A]);
    assert_eq!(a_records(&a), [[10, 0, 0, 1]]);
    assert_eq!(sim.log.len(), 1);
    // An answer that stops at an alias: the chain, and no second query
    // (as Windows).
    let a = r.resolve(&mut sim, &n("alias.example"), rtype::A, false).unwrap();
    assert!(matches!(&a, Answer::Records(v) if v.len() == 1 && v[0].rtype == rtype::CNAME), "{a:?}");
    assert_eq!(sim.log.len(), 2);
    // A loop inside an answer.
    assert_eq!(r.resolve(&mut sim, &n("loop.example"), rtype::A, false), Err(resolver::Error::BadPacket));
    // An alias to a name that does not exist.
    assert_eq!(r.resolve(&mut sim, &n("gone.example"), rtype::A, false), Ok(Answer::NxDomain));
    // A chain longer than eight aliases in one answer.
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        let recs = (0..12).map(|k| rec(&format!("c{k}.example"), RData::Cname(n(&format!("c{}.example", k + 1))), 60)).collect();
        vec![reply(response(q, 0, recs, vec![]))]
    }));
    assert_eq!(r.resolve(&mut sim, &n("c0.example"), rtype::A, true), Err(resolver::Error::BadPacket));
}

#[test]
fn negative_answers_and_their_ttl() {
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        if q.questions[0].name == n("nodata.example") {
            vec![reply(response(q, 0, vec![], vec![soa("example", 600, 120)]))]
        } else if q.questions[0].name == n("nosoa.example") {
            vec![reply(response(q, rcode::NXDOMAIN, vec![], vec![]))]
        } else {
            vec![reply(response(q, rcode::NXDOMAIN, vec![], vec![soa("example", 30, 300)]))]
        }
    }));
    let mut r = resolver();
    assert_eq!(r.resolve(&mut sim, &n("missing.example"), rtype::A, false), Ok(Answer::NxDomain));
    assert_eq!(r.resolve(&mut sim, &n("nodata.example"), rtype::AAAA, false), Ok(Answer::NoData));
    assert_eq!(r.resolve(&mut sim, &n("nosoa.example"), rtype::A, false), Ok(Answer::NxDomain));
    assert_eq!(sim.log.len(), 3);
    // Kept for min(SOA TTL, minimum): 30 s and 120 s; without an SOA, not
    // kept.
    sim.now += 29_000;
    r.resolve(&mut sim, &n("missing.example"), rtype::A, false).unwrap();
    r.resolve(&mut sim, &n("nodata.example"), rtype::AAAA, false).unwrap();
    r.resolve(&mut sim, &n("nosoa.example"), rtype::A, false).unwrap();
    assert_eq!(sim.log.len(), 4);
    sim.now += 2_000;
    r.resolve(&mut sim, &n("missing.example"), rtype::A, false).unwrap();
    assert_eq!(sim.log.len(), 5);
}

#[test]
fn servfail_moves_to_the_next_server() {
    let mut sim = Sim::new(Box::new(|s, q, _, _| if *s == S1 { vec![reply(response(q, rcode::SERVFAIL, vec![], vec![]))] } else { vec![reply(simple(q))] }));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("x.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 11]]);
    let to: Vec<(u64, Server)> = sim.log.iter().map(|l| (l.0, l.1)).collect();
    assert_eq!(to, [(0, S1), (5, S2)]);
    // Same id and port for both (one query).
    assert_eq!((sim.log[0].2, sim.log[0].3), (sim.log[1].2, sim.log[1].3));
    // Every server failing: the first server's code.
    let mut sim = Sim::new(Box::new(|s, q, _, _| vec![reply(response(q, if *s == S1 { rcode::REFUSED } else { rcode::SERVFAIL }, vec![], vec![]))]));
    assert_eq!(r.resolve(&mut sim, &n("y.example"), rtype::A, false), Err(resolver::Error::Server(rcode::REFUSED)));
    assert!(sim.now < 100, "gave up at {} ms", sim.now);
    // SERVFAIL from one and silence from the other: SERVFAIL, at the end
    // of the schedule (as Windows does).
    let mut sim = Sim::new(Box::new(|s, q, _, _| if *s == S1 { vec![reply(response(q, rcode::SERVFAIL, vec![], vec![]))] } else { vec![] }));
    assert_eq!(r.resolve(&mut sim, &n("z.example"), rtype::A, false), Err(resolver::Error::Server(rcode::SERVFAIL)));
    assert_eq!(sim.now, 11_005);
}

#[test]
fn negative_answers_rule_out_one_adapter() {
    // S1 on one adapter, S2 on another (slirp's server and the peer's, say).
    let (a1, a2) = (Server { adapter: 2, ..S1 }, Server { adapter: 3, ..S2 });
    let two = || Resolver::new(vec![a1, a2]);
    // NXDOMAIN or no records from the first adapter: the second is asked
    // at once and its records win.
    for code in [rcode::NXDOMAIN, rcode::NOERROR] {
        let mut sim = Sim::new(Box::new(move |s, q, _, _| if *s == S1 { vec![reply(response(q, code, vec![], vec![]))] } else { vec![reply(simple(q))] }));
        let a = two().resolve(&mut sim, &n("x.example"), rtype::A, false).unwrap();
        assert_eq!(a_records(&a), [[192, 0, 2, 11]]);
        assert_eq!(sim.log.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>(), [(0, S1), (5, S2)]);
    }
    // Both say no: no.
    let mut sim = Sim::new(Box::new(|_, q, _, _| vec![reply(response(q, rcode::NXDOMAIN, vec![], vec![]))]));
    assert_eq!(two().resolve(&mut sim, &n("y.example"), rtype::A, false), Ok(Answer::NxDomain));
    assert!(sim.now < 100);
    // The second silent: the first's answer stands, at the end.
    let mut sim = Sim::new(Box::new(|s, q, _, _| if *s == S1 { vec![reply(response(q, rcode::NXDOMAIN, vec![], vec![]))] } else { vec![] }));
    assert_eq!(two().resolve(&mut sim, &n("z.example"), rtype::A, false), Ok(Answer::NxDomain));
    assert!(sim.now >= 11_000);
    // One adapter with both servers: NXDOMAIN ends the query.
    let mut sim = Sim::new(Box::new(|s, q, _, _| if *s == S1 { vec![reply(response(q, rcode::NXDOMAIN, vec![], vec![]))] } else { vec![reply(simple(q))] }));
    assert_eq!(resolver().resolve(&mut sim, &n("w.example"), rtype::A, false), Ok(Answer::NxDomain));
    assert_eq!(sim.log.len(), 1);
    // Nobody answers: the first adapter's server, then each adapter's
    // first after 1 s, then all.
    let mut sim = Sim::new(Box::new(|_, _, _, _| vec![]));
    assert_eq!(two().resolve(&mut sim, &n("v.example"), rtype::A, false), Err(resolver::Error::Timeout));
    let to: Vec<(u64, Server)> = sim.log.iter().map(|l| (l.0, l.1)).collect();
    assert_eq!(to, [(0, S1), (1000, S1), (1000, S2), (3000, S1), (3000, S2), (7000, S1), (7000, S2)]);
}

#[test]
fn windows_retry_schedule() {
    // Nobody answers: the first server at 0 and 1 s, both at 3 s and 7 s,
    // a timeout at 11 s.
    let mut sim = Sim::new(Box::new(|_, _, _, _| vec![]));
    let mut r = resolver();
    assert_eq!(r.resolve(&mut sim, &n("silent.example"), rtype::A, false), Err(resolver::Error::Timeout));
    let to: Vec<(u64, Server)> = sim.log.iter().map(|l| (l.0, l.1)).collect();
    assert_eq!(to, [(0, S1), (1000, S1), (3000, S1), (3000, S2), (7000, S1), (7000, S2)]);
    assert_eq!(sim.now, 11_000);
    assert!(sim.log.iter().all(|l| l.2 == sim.log[0].2 && l.3 == sim.log[0].3));
    // A lost reply: the first is dropped, the retry at 1 s is answered.
    let mut sent = 0;
    let mut sim = Sim::new(Box::new(move |_, q, _, _| {
        sent += 1;
        if sent == 1 { vec![] } else { vec![reply(simple(q))] }
    }));
    assert_eq!(a_records(&r.resolve(&mut sim, &n("lossy.example"), rtype::A, false).unwrap()), [[192, 0, 2, 15]]);
    assert_eq!(sim.log.iter().map(|l| l.0).collect::<Vec<_>>(), [0, 1000]);
    // A late answer to the first send is taken as well.
    let mut sim = Sim::new(Box::new(|_, q, now, _| if now == 0 { vec![Reply { delay: 1500, ..reply(simple(q)) }] } else { vec![] }));
    r.resolve(&mut sim, &n("late.example"), rtype::A, true).unwrap();
    assert_eq!(sim.now, 1500);
    // No servers.
    let mut empty = Resolver::new(vec![]);
    assert_eq!(empty.resolve(&mut sim, &n("x"), rtype::A, false), Err(resolver::Error::NoServers));
    // A schedule of one short round.
    let mut sim = Sim::new(Box::new(|_, _, _, _| vec![]));
    r.timing.rounds = vec![(Which::All, 300)];
    assert_eq!(r.resolve(&mut sim, &n("silent2.example"), rtype::A, false), Err(resolver::Error::Timeout));
    assert_eq!((sim.log.len(), sim.now), (2, 300));
}

#[test]
fn truncated_answers_come_over_tcp() {
    let mut sim = Sim::new(Box::new(|_, q, _, tcp| {
        let recs: Vec<Record> = (0..40u8).map(|i| rec("big.example", RData::A([10, 1, 0, i]), 60)).collect();
        if tcp {
            vec![reply(response(q, 0, recs, vec![]))]
        } else {
            let mut m = response(q, 0, recs[..3].to_vec(), vec![]);
            m.header.tc = true;
            vec![reply(m)]
        }
    }));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("big.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a).len(), 40);
    assert_eq!(sim.tcp_log, [(5, S1)]);
    assert_eq!(r.stats.tcp_sent, 1);
    // TCP failing: the next server.
    let mut sim = Sim::new(Box::new(|s, q, _, tcp| {
        if *s == S1 && !tcp {
            let mut m = response(q, 0, vec![], vec![]);
            m.header.tc = true;
            vec![reply(m)]
        } else if *s == S1 {
            vec![]
        } else {
            vec![reply(simple(q))]
        }
    }));
    let a = r.resolve(&mut sim, &n("t.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 11]]);
    assert_eq!(sim.log.iter().map(|l| l.1).collect::<Vec<_>>(), [S1, S2]);
    // A TCP answer to another question is refused.
    let mut sim = Sim::new(Box::new(|_, q, _, tcp| {
        let mut m = response(q, 0, vec![], vec![]);
        if tcp {
            m.questions[0].name = n("other.example");
        } else {
            m.header.tc = true;
        }
        vec![reply(m)]
    }));
    r.servers = vec![S1];
    assert_eq!(r.resolve(&mut sim, &n("u.example"), rtype::A, false), Err(resolver::Error::Timeout));
}

#[test]
fn spoofed_replies_are_ignored() {
    // Before the real answer come: another id, another source address,
    // another source port, another question, another type, a query (QR
    // clear), garbage; each carries a different address.
    let mut sim = Sim::new(Box::new(|s, q, _, _| {
        let mut out = Vec::new();
        let fake = |q: &Message, last: u8| {
            let mut m = simple(q);
            m.answers[0].data = RData::A([6, 6, 6, last]);
            m
        };
        let mut m = fake(q, 1);
        m.header.id ^= 1;
        out.push(Reply { delay: 1, from: None, bytes: m.encode() });
        out.push(Reply { delay: 2, from: Some(Server { addr: Addr::V4([192, 0, 2, 99]), port: 53, adapter: 0 }), bytes: fake(q, 2).encode() });
        out.push(Reply { delay: 3, from: Some(Server { addr: s.addr, port: 5353, adapter: 0 }), bytes: fake(q, 3).encode() });
        let mut m = fake(q, 4);
        m.questions[0].name = n("evil.example");
        out.push(Reply { delay: 4, from: None, bytes: m.encode() });
        let mut m = fake(q, 5);
        m.questions[0].qtype = rtype::AAAA;
        out.push(Reply { delay: 5, from: None, bytes: m.encode() });
        let mut m = fake(q, 6);
        m.header.qr = false;
        out.push(Reply { delay: 6, from: None, bytes: m.encode() });
        out.push(Reply { delay: 7, from: None, bytes: vec![0xFF; 40] });
        out.push(Reply { delay: 8, from: None, bytes: simple(q).encode() });
        out
    }));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("bank.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 14]]);
    assert_eq!(r.stats.ignored, 7);
    // A spoofed answer from the second server, not yet asked, is ignored
    // too (the query went to the first only).
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        let mut m = simple(q);
        m.answers[0].data = RData::A([6, 6, 6, 6]);
        vec![Reply { delay: 1, from: Some(S2), bytes: m.encode() }, Reply { delay: 2, ..reply(simple(q)) }]
    }));
    let a = r.resolve(&mut sim, &n("bank2.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 15]]);
    // The question's case may differ (RFC 4343); a name compared with
    // case ignored.
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        let mut m = simple(q);
        m.questions[0].name = n("CASE.EXAMPLE");
        vec![reply(m)]
    }));
    assert!(r.resolve(&mut sim, &n("case.example"), rtype::A, false).is_ok());
}

#[test]
fn formerr_to_edns_asks_again_without_it() {
    let mut sim = Sim::new(Box::new(|_, q, _, _| if q.edns.is_some() { vec![reply(response(q, rcode::FORMERR, vec![], vec![]))] } else { vec![reply(simple(q))] }));
    let mut r = resolver();
    let a = r.resolve(&mut sim, &n("old.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 13]]);
    assert_eq!(sim.log.iter().map(|l| (l.1, l.4)).collect::<Vec<_>>(), [(S1, true), (S1, false)]);
}

#[test]
fn hostile_answers_to_the_resolver() {
    // Mutated answers from the right server: never a panic, and only
    // answers to the question are taken.
    let mut rng = Rng(7);
    let mut r = resolver();
    r.timing.rounds = vec![(Which::First, 50)];
    for k in 0..3000 {
        let seed = rng.next();
        let mut sim = Sim::new(Box::new(move |_, q, _, _| {
            let mut g = Rng(seed | 1);
            let mut b = response(q, 0, vec![rec("v.example", RData::Cname(n("w.example")), 5), rec("w.example", RData::A([1, 2, 3, 4]), 5)], vec![soa("example", 5, 5)]).encode();
            for _ in 0..1 + g.below(3) {
                let at = g.below(b.len());
                b[at] = g.next() as u8;
            }
            vec![Reply { delay: 1, from: None, bytes: b }]
        }));
        let _ = r.resolve(&mut sim, &n("v.example"), rtype::A, true);
        if k % 100 == 0 {
            r.cache.clear();
        }
    }
}

// ------------------------------------------ piece 13's review findings ----

#[test]
fn answers_with_more_than_64_records_are_taken() {
    // 70 A records: 64 kept, the answer still the server's (not a
    // stranger's datagram, which would leave the query to time out).
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        let name = q.questions[0].name.clone();
        let recs = (0..70u8).map(|k| Record { name: name.clone(), rtype: rtype::A, class: 1, ttl: 60, data: RData::A([192, 0, 2, k]) }).collect();
        vec![reply(response(q, 0, recs, vec![]))]
    }));
    let a = resolver().resolve(&mut sim, &n("many.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a).len(), 64);
    assert_eq!(sim.log.len(), 1);
}

#[test]
fn the_cache_takes_a_clock_read_before_the_entry_was_stored() {
    // Another thread stores between this one's clock read and its lookup.
    let mut c = Cache::new();
    let name = n("a.example");
    c.put(5000, &name, rtype::A, Answer::Records(vec![rec("a.example", RData::A([1, 1, 1, 1]), 30)]), 30);
    match c.get(4999, &name, rtype::A) {
        Some(Answer::Records(v)) => assert_eq!(v[0].ttl, 30),
        x => panic!("{x:?}"),
    }
}

#[test]
fn mapped_ipv4_destinations_compare_as_ipv4() {
    // Otherwise a mapped address ties every IPv4 one on rule 9 while the
    // IPv4 ones are ordered among themselves: no total order, and a sort
    // of more than 20 may panic.
    let dests = ["10.0.0.9", "10.1.0.9", "10.200.0.9", "192.0.2.1", "10.0.0.200"];
    let mapped = |d: &str| format!("::ffff:{d}");
    for a in dests {
        for b in dests {
            let src = Some(("10.0.0.5", 24));
            let plain = order::compare(&cand(a, src), &cand(b, src));
            assert_eq!(order::compare(&cand(&mapped(a), src), &cand(b, src)), plain, "{a} {b}");
            assert_eq!(order::compare(&cand(a, src), &cand(&mapped(b), src)), plain, "{a} {b}");
        }
    }
    // And a long mixed list sorts.
    let mut v = Vec::new();
    for k in 0..40u8 {
        let d = format!("10.{}.{k}.1", k % 3);
        v.push(cand(&if k % 2 == 0 { d } else { mapped(&d) }, Some(("10.0.0.5", 16))));
    }
    assert_eq!(sorted(v).len(), 40);
}

#[test]
fn formerr_without_the_question_still_drops_edns() {
    // Old servers answer EDNS(0) with a FORMERR that does not repeat the
    // question (RFC 1035 does not ask it to).
    let mut sim = Sim::new(Box::new(|_, q, _, _| {
        if q.edns.is_some() {
            let mut m = response(q, rcode::FORMERR, vec![], vec![]);
            m.questions.clear();
            vec![reply(m)]
        } else {
            vec![reply(simple(q))]
        }
    }));
    let a = resolver().resolve(&mut sim, &n("old.example"), rtype::A, false).unwrap();
    assert_eq!(a_records(&a), [[192, 0, 2, 13]]);
    assert_eq!(sim.log.iter().map(|l| (l.1, l.4)).collect::<Vec<_>>(), [(S1, true), (S1, false)]);
}
