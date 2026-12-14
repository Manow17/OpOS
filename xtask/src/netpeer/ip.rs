//! The peer's own encoders and decoders for the protocols above Ethernet,
//! written from the RFCs apart from the kernel's `opos-net` (so a mistake
//! in one is not repeated in the other): the Internet checksum (RFC 1071),
//! ARP (RFC 826), IPv4 with fragments (RFC 791), ICMP echo and errors
//! (RFC 792), UDP (RFC 768) and the server side of DHCP (RFC 2131/2132).

use super::frame::{GUEST_MAC, PEER_MAC};
use std::collections::BTreeMap;

pub type Ip = [u8; 4];
pub type Mac = [u8; 6];

/// The test network (TEST-NET-1, RFC 5737): the peer is its router, DHCP
/// and DNS server; the guest is offered .15.
pub const PEER_IP: Ip = [192, 0, 2, 1];
pub const GUEST_IP: Ip = [192, 0, 2, 15];
/// An address the peer offers and a third host then claims.
pub const CONFLICT_IP: Ip = [192, 0, 2, 16];
pub const MASK: Ip = [255, 255, 255, 0];
pub const BROADCAST_IP: Ip = [255; 4];
pub const BROADCAST_MAC: Mac = [0xFF; 6];
/// The third host on the link.
pub const OTHER_MAC: Mac = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x02];

pub fn ip_str(a: Ip) -> String {
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

/// RFC 1071: the ones' complement of the ones' complement sum.
pub fn checksum(chunks: &[&[u8]]) -> u16 {
    let mut total: u64 = 0;
    let mut odd: Option<u8> = None;
    for c in chunks {
        for &b in *c {
            match odd.take() {
                Some(hi) => total += (u64::from(hi) << 8) | u64::from(b),
                None => odd = Some(b),
            }
        }
    }
    if let Some(hi) = odd {
        total += u64::from(hi) << 8;
    }
    while total > 0xFFFF {
        total = (total >> 16) + (total & 0xFFFF);
    }
    !(total as u16)
}

pub fn ether(dst: Mac, src: Mac, ethertype: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(14 + payload.len());
    f.extend_from_slice(&dst);
    f.extend_from_slice(&src);
    f.extend_from_slice(&ethertype.to_be_bytes());
    f.extend_from_slice(payload);
    f
}

pub fn arp(op: u16, sha: Mac, spa: Ip, tha: Mac, tpa: Ip) -> Vec<u8> {
    let mut a = vec![0, 1, 0x08, 0x00, 6, 4];
    a.extend_from_slice(&op.to_be_bytes());
    a.extend_from_slice(&sha);
    a.extend_from_slice(&spa);
    a.extend_from_slice(&tha);
    a.extend_from_slice(&tpa);
    a
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpPacket {
    pub op: u16,
    pub sha: Mac,
    pub spa: Ip,
    pub tha: Mac,
    pub tpa: Ip,
}

pub fn parse_arp(frame: &[u8]) -> Option<ArpPacket> {
    if frame.len() < 42 || frame[12..14] != [0x08, 0x06] || frame[14..20] != [0, 1, 8, 0, 6, 4] {
        return None;
    }
    let a = &frame[14..];
    Some(ArpPacket { op: u16::from_be_bytes([a[6], a[7]]), sha: a[8..14].try_into().ok()?, spa: a[14..18].try_into().ok()?, tha: a[18..24].try_into().ok()?, tpa: a[24..28].try_into().ok()? })
}

/// A datagram's header fields as the peer sends or reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ipv4 {
    pub src: Ip,
    pub dst: Ip,
    pub proto: u8,
    pub ttl: u8,
    pub id: u16,
    pub df: bool,
    pub mf: bool,
    /// In bytes.
    pub offset: usize,
    pub payload: Vec<u8>,
    /// The header as it came (for quoting in ICMP errors).
    pub header: Vec<u8>,
}

/// One IPv4 packet (20-byte header) carrying `payload`.
pub fn ipv4(src: Ip, dst: Ip, proto: u8, id: u16, mf: bool, offset: usize, payload: &[u8]) -> Vec<u8> {
    let total = 20 + payload.len();
    let flags = if mf { 0x2000 } else { 0 } | (offset / 8) as u16;
    let mut h = vec![0x45, 0];
    h.extend_from_slice(&(total as u16).to_be_bytes());
    h.extend_from_slice(&id.to_be_bytes());
    h.extend_from_slice(&flags.to_be_bytes());
    h.extend_from_slice(&[64, proto, 0, 0]);
    h.extend_from_slice(&src);
    h.extend_from_slice(&dst);
    let c = checksum(&[&h]);
    h[10..12].copy_from_slice(&c.to_be_bytes());
    h.extend_from_slice(payload);
    h
}

/// The frame's IPv4 packet, if it is one with a good header.
pub fn parse_ipv4(frame: &[u8]) -> Option<Ipv4> {
    if frame.len() < 34 || frame[12..14] != [0x08, 0x00] {
        return None;
    }
    let p = &frame[14..];
    let hl = usize::from(p[0] & 0x0F) * 4;
    if p[0] >> 4 != 4 || hl < 20 || p.len() < hl {
        return None;
    }
    let total = usize::from(u16::from_be_bytes([p[2], p[3]]));
    if total < hl || total > p.len() || checksum(&[&p[..hl]]) != 0 {
        return None;
    }
    let flags = u16::from_be_bytes([p[6], p[7]]);
    Some(Ipv4 {
        src: p[12..16].try_into().ok()?,
        dst: p[16..20].try_into().ok()?,
        proto: p[9],
        ttl: p[8],
        id: u16::from_be_bytes([p[4], p[5]]),
        df: flags & 0x4000 != 0,
        mf: flags & 0x2000 != 0,
        offset: usize::from(flags & 0x1FFF) * 8,
        payload: p[hl..total].to_vec(),
        header: p[..hl].to_vec(),
    })
}

/// A datagram cut into packets whose payloads are `chunk` bytes (a
/// multiple of 8) at most.
pub fn fragments(src: Ip, dst: Ip, proto: u8, id: u16, payload: &[u8], chunk: usize) -> Vec<Vec<u8>> {
    assert!(chunk % 8 == 0 && chunk > 0);
    if payload.is_empty() {
        return vec![ipv4(src, dst, proto, id, false, 0, payload)];
    }
    payload.chunks(chunk).enumerate().map(|(k, c)| ipv4(src, dst, proto, id, (k + 1) * chunk < payload.len(), k * chunk, c)).collect()
}

/// The peer's reassembly: keeps pieces by (source, id) and gives back the
/// datagram once its pieces cover it (overlaps are not looked for: the
/// guest's fragments do not overlap).
#[derive(Default)]
pub struct Reassembly {
    parts: BTreeMap<(Ip, u16), (BTreeMap<usize, Vec<u8>>, Option<usize>, u8, Vec<u8>)>,
}

impl Reassembly {
    /// Takes a packet; returns a whole datagram (fragmented or not).
    pub fn add(&mut self, p: Ipv4) -> Option<Ipv4> {
        if !p.mf && p.offset == 0 {
            return Some(p);
        }
        let e = self.parts.entry((p.src, p.id)).or_insert_with(|| (BTreeMap::new(), None, p.proto, p.header.clone()));
        if !p.mf {
            e.1 = Some(p.offset + p.payload.len());
        }
        e.0.insert(p.offset, p.payload.clone());
        let total = e.1?;
        let mut have = 0;
        for (&off, d) in &e.0 {
            if off != have {
                return None;
            }
            have += d.len();
        }
        if have != total {
            return None;
        }
        let (parts, _, proto, header) = self.parts.remove(&(p.src, p.id))?;
        Some(Ipv4 { src: p.src, dst: p.dst, proto, ttl: p.ttl, id: p.id, df: false, mf: false, offset: 0, payload: parts.into_values().flatten().collect(), header })
    }
}

/// An ICMP message with its checksum.
pub fn icmp(kind: u8, code: u8, rest: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, code, 0, 0];
    m.extend_from_slice(&rest);
    m.extend_from_slice(data);
    let c = checksum(&[&m]);
    m[2..4].copy_from_slice(&c.to_be_bytes());
    m
}

pub fn echo_rest(ident: u16, seq: u16) -> [u8; 4] {
    let (a, b) = (ident.to_be_bytes(), seq.to_be_bytes());
    [a[0], a[1], b[0], b[1]]
}

/// A UDP datagram (header and data) with its checksum over the
/// pseudo-header.
pub fn udp(src: Ip, sport: u16, dst: Ip, dport: u16, data: &[u8]) -> Vec<u8> {
    let len = (8 + data.len()) as u16;
    let mut u = Vec::with_capacity(8 + data.len());
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&len.to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    let pseudo = [&src[..], &dst[..], &[0, 17], &len.to_be_bytes()].concat();
    let mut c = checksum(&[&pseudo, &u]);
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    u
}

/// (source port, destination port, data) of a UDP datagram whose checksum
/// is right (or zero).
pub fn parse_udp(p: &Ipv4) -> Option<(u16, u16, Vec<u8>)> {
    let u = &p.payload;
    if p.proto != 17 || u.len() < 8 {
        return None;
    }
    let len = usize::from(u16::from_be_bytes([u[4], u[5]]));
    if len < 8 || len > u.len() {
        return None;
    }
    if u[6..8] != [0, 0] {
        let pseudo = [&p.src[..], &p.dst[..], &[0, 17], &(len as u16).to_be_bytes()].concat();
        if checksum(&[&pseudo, &u[..len]]) != 0 {
            return None;
        }
    }
    Some((u16::from_be_bytes([u[0], u[1]]), u16::from_be_bytes([u[2], u[3]]), u[8..len].to_vec()))
}

// ------------------------------------------------------------- DHCP ----

pub const DISCOVER: u8 = 1;
pub const OFFER: u8 = 2;
pub const REQUEST: u8 = 3;
pub const DECLINE: u8 = 4;
pub const ACK: u8 = 5;
pub const NAK: u8 = 6;
const COOKIE: [u8; 4] = [0x63, 0x82, 0x53, 0x63];

/// A client message.
#[derive(Clone, Debug)]
pub struct Dhcp {
    pub xid: u32,
    pub broadcast: bool,
    pub ciaddr: Ip,
    pub chaddr: Mac,
    pub options: BTreeMap<u8, Vec<u8>>,
    /// Where it was sent (IP).
    pub to: Ip,
    pub from: Ip,
}

impl Dhcp {
    pub fn kind(&self) -> u8 {
        self.options.get(&53).and_then(|v| v.first().copied()).unwrap_or(0)
    }

    pub fn ip_option(&self, code: u8) -> Option<Ip> {
        self.options.get(&code).and_then(|v| v.as_slice().try_into().ok())
    }
}

/// The client's DHCP message in a frame (UDP 68 to 67), if it is one.
pub fn parse_dhcp(frame: &[u8]) -> Option<Dhcp> {
    let p = parse_ipv4(frame)?;
    let (sport, dport, m) = parse_udp(&p)?;
    if sport != 68 || dport != 67 || m.len() < 240 || m[0] != 1 || m[236..240] != COOKIE {
        return None;
    }
    let mut options = BTreeMap::new();
    let mut at = 240;
    while at < m.len() {
        match m[at] {
            0 => at += 1,
            255 => break,
            code => {
                let len = usize::from(*m.get(at + 1)?);
                options.entry(code).or_insert_with(|| m.get(at + 2..at + 2 + len).map(<[u8]>::to_vec).unwrap_or_default());
                at += 2 + len;
            }
        }
    }
    Some(Dhcp { xid: u32::from_be_bytes(m[4..8].try_into().ok()?), broadcast: m[10] & 0x80 != 0, ciaddr: m[12..16].try_into().ok()?, chaddr: m[28..34].try_into().ok()?, options, to: p.dst, from: p.src })
}

/// The lease the peer's server hands out.
#[derive(Clone, Copy, Debug)]
pub struct LeaseTerms {
    pub addr: Ip,
    pub lease: u32,
    pub t1: u32,
    pub t2: u32,
}

/// A server reply to `m` as a whole frame: broadcast if the client asked
/// for it (or has no address), else unicast to `yiaddr` at its MAC.
pub fn dhcp_reply(m: &Dhcp, kind: u8, terms: &LeaseTerms) -> Vec<u8> {
    let mut b = vec![0u8; 236];
    b[0] = 2;
    b[1] = 1;
    b[2] = 6;
    b[4..8].copy_from_slice(&m.xid.to_be_bytes());
    if m.broadcast {
        b[10] = 0x80;
    }
    b[12..16].copy_from_slice(&m.ciaddr);
    if kind != NAK {
        b[16..20].copy_from_slice(&terms.addr);
    }
    b[20..24].copy_from_slice(&PEER_IP);
    b[28..34].copy_from_slice(&m.chaddr);
    b.extend_from_slice(&COOKIE);
    let mut opt = |code: u8, v: &[u8]| {
        b.push(code);
        b.push(v.len() as u8);
        b.extend_from_slice(v);
    };
    opt(53, &[kind]);
    opt(54, &PEER_IP);
    if kind != NAK {
        opt(51, &terms.lease.to_be_bytes());
        opt(58, &terms.t1.to_be_bytes());
        opt(59, &terms.t2.to_be_bytes());
        opt(1, &MASK);
        opt(3, &PEER_IP);
        opt(6, &PEER_IP);
        opt(15, b"opos.test");
    }
    b.push(255);
    while b.len() < 300 {
        b.push(0);
    }
    let (dst_ip, dst_mac) = if m.broadcast || m.ciaddr == [0; 4] && kind == NAK { (BROADCAST_IP, BROADCAST_MAC) } else if m.ciaddr != [0; 4] { (m.ciaddr, m.chaddr) } else { (terms.addr, m.chaddr) };
    let u = udp(PEER_IP, 67, dst_ip, 68, &b);
    ether(dst_mac, PEER_MAC, 0x0800, &ipv4(PEER_IP, dst_ip, 17, 0x6400, false, 0, &u))
}

/// The guest's MAC, as the client hardware address must be.
pub fn is_guest(m: &Dhcp) -> bool {
    m.chaddr == GUEST_MAC
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_and_headers() {
        // RFC 1071's example sums to ddf2.
        assert_eq!(checksum(&[&[0x00, 0x01, 0xf2, 0x03], &[0xf4, 0xf5, 0xf6, 0xf7]]), !0xddf2);
        let p = ipv4(PEER_IP, GUEST_IP, 17, 7, false, 0, &udp(PEER_IP, 1, GUEST_IP, 2, b"hi"));
        let f = ether(GUEST_MAC, PEER_MAC, 0x0800, &p);
        let ip = parse_ipv4(&f).unwrap();
        assert_eq!((ip.src, ip.dst, ip.proto, ip.id), (PEER_IP, GUEST_IP, 17, 7));
        assert_eq!(parse_udp(&ip).unwrap(), (1, 2, b"hi".to_vec()));
        let mut bad = f.clone();
        bad[14 + 20 + 9] ^= 1;
        assert!(parse_udp(&parse_ipv4(&bad).unwrap()).is_none());
    }

    #[test]
    fn fragments_reassemble() {
        let data: Vec<u8> = (0..3000u32).map(|i| i as u8).collect();
        let mut fr = fragments(GUEST_IP, PEER_IP, 17, 9, &data, 1480);
        assert_eq!(fr.len(), 3);
        fr.reverse();
        let mut r = Reassembly::default();
        let mut out = None;
        for f in fr {
            out = r.add(parse_ipv4(&ether(PEER_MAC, GUEST_MAC, 0x0800, &f)).unwrap()).or(out);
        }
        assert_eq!(out.unwrap().payload, data);
    }

    #[test]
    fn dhcp_reply_to_a_discover() {
        let mut m = vec![0u8; 240];
        m[0] = 1;
        m[1] = 1;
        m[2] = 6;
        m[4..8].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        m[10] = 0x80;
        m[28..34].copy_from_slice(&GUEST_MAC);
        m[236..240].copy_from_slice(&COOKIE);
        m.extend_from_slice(&[53, 1, 1, 255]);
        let f = ether(BROADCAST_MAC, GUEST_MAC, 0x0800, &ipv4([0; 4], BROADCAST_IP, 17, 1, false, 0, &udp([0; 4], 68, BROADCAST_IP, 67, &m)));
        let d = parse_dhcp(&f).unwrap();
        assert_eq!((d.kind(), d.xid, d.broadcast, is_guest(&d)), (DISCOVER, 0x1234_5678, true, true));
        let r = dhcp_reply(&d, OFFER, &LeaseTerms { addr: GUEST_IP, lease: 60, t1: 30, t2: 50 });
        assert_eq!(&r[..6], &BROADCAST_MAC);
        let ip = parse_ipv4(&r).unwrap();
        let (sp, dp, b) = parse_udp(&ip).unwrap();
        assert_eq!((sp, dp, &b[16..20], &b[4..8]), (67, 68, &GUEST_IP[..], &0x1234_5678u32.to_be_bytes()[..]));
    }
}
