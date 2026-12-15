//! Host tests of the whole stack. Packets are written out by hand here
//! (with this module's own small encoders and checksum, not the crate's),
//! fed in on simulated time, and the frames the stack sends are taken
//! apart the same way.

mod dhcp_states;
mod mutated;
mod scripted;
mod sockets;
mod tcp_recovery;
mod tcp_scripted;
mod tcp_throughput;
mod tcp_two_stacks;
mod two_stacks;
mod v6;

pub use crate::addr::{IpAddr, Ipv4, Ipv6, Mac, SockAddr};
use crate::stack::{Driver, Stack, Timing};

pub const OUR_MAC: Mac = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
pub const PEER_MAC: Mac = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x01];
pub const OTHER_MAC: Mac = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x02];
pub const BCAST: Mac = [0xFF; 6];
pub const ME: Ipv4 = Ipv4::new(192, 0, 2, 15);
pub const PEER: Ipv4 = Ipv4::new(192, 0, 2, 1);
pub const IF: u32 = 2;
pub const SEC: u64 = 1_000_000;

/// The frames a stack sent.
#[derive(Default)]
pub struct Wire {
    pub frames: Vec<(u32, Vec<u8>)>,
    pub refuse: bool,
}

impl Driver for Wire {
    fn transmit(&mut self, iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        assert!((14..=1514).contains(&len), "a frame of {len} bytes");
        if self.refuse {
            return false;
        }
        let mut b = vec![0u8; len];
        fill(&mut b);
        self.frames.push((iface, b));
        true
    }
}

impl Wire {
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.frames.drain(..).map(|(_, f)| f).collect()
    }
}

// ------------------------------------------------- our own encoders ----

pub fn csum(b: &[u8]) -> u16 {
    let mut s: u64 = 0;
    for (i, &x) in b.iter().enumerate() {
        s += if i % 2 == 0 { u64::from(x) << 8 } else { u64::from(x) };
    }
    while s >> 16 != 0 {
        s = (s & 0xFFFF) + (s >> 16);
    }
    !(s as u16)
}

pub fn eth(dst: Mac, src: Mac, ty: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(&dst);
    f.extend_from_slice(&src);
    f.extend_from_slice(&ty.to_be_bytes());
    f.extend_from_slice(payload);
    f
}

/// An IPv4 datagram with a 20-byte header; `frag` is the flags and
/// fragment offset field as it goes on the wire.
pub fn ip(src: Ipv4, dst: Ipv4, proto: u8, id: u16, frag: u16, ttl: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x45, 0];
    p.extend_from_slice(&((20 + payload.len()) as u16).to_be_bytes());
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&frag.to_be_bytes());
    p.extend_from_slice(&[ttl, proto, 0, 0]);
    p.extend_from_slice(&src.0);
    p.extend_from_slice(&dst.0);
    let c = csum(&p);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    p.extend_from_slice(payload);
    p
}

pub fn udp(src: Ipv4, sport: u16, dst: Ipv4, dport: u16, data: &[u8]) -> Vec<u8> {
    let len = 8 + data.len();
    let mut u = Vec::new();
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&(len as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    let mut pseudo = Vec::new();
    pseudo.extend_from_slice(&src.0);
    pseudo.extend_from_slice(&dst.0);
    pseudo.extend_from_slice(&[0, 17]);
    pseudo.extend_from_slice(&(len as u16).to_be_bytes());
    pseudo.extend_from_slice(&u);
    let mut c = csum(&pseudo);
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    u
}

pub fn icmp(kind: u8, code: u8, rest: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, code, 0, 0];
    m.extend_from_slice(&rest);
    m.extend_from_slice(data);
    let c = csum(&m);
    m[2..4].copy_from_slice(&c.to_be_bytes());
    m
}

pub fn echo(kind: u8, ident: u16, seq: u16, data: &[u8]) -> Vec<u8> {
    let mut rest = [0u8; 4];
    rest[..2].copy_from_slice(&ident.to_be_bytes());
    rest[2..].copy_from_slice(&seq.to_be_bytes());
    icmp(kind, 0, rest, data)
}

pub fn arp(op: u16, sha: Mac, spa: Ipv4, tha: Mac, tpa: Ipv4) -> Vec<u8> {
    let mut a = vec![0, 1, 8, 0, 6, 4];
    a.extend_from_slice(&op.to_be_bytes());
    a.extend_from_slice(&sha);
    a.extend_from_slice(&spa.0);
    a.extend_from_slice(&tha);
    a.extend_from_slice(&tpa.0);
    a
}

/// A TCP segment with its checksum; `opts` must be a multiple of four
/// bytes.
#[allow(clippy::too_many_arguments)]
pub fn tcp(src: Ipv4, sport: u16, dst: Ipv4, dport: u16, seq: u32, ack: u32, flags: u8, win: u16, opts: &[u8], data: &[u8]) -> Vec<u8> {
    assert_eq!(opts.len() % 4, 0);
    let mut t = Vec::new();
    t.extend_from_slice(&sport.to_be_bytes());
    t.extend_from_slice(&dport.to_be_bytes());
    t.extend_from_slice(&seq.to_be_bytes());
    t.extend_from_slice(&ack.to_be_bytes());
    t.push((((20 + opts.len()) / 4) as u8) << 4);
    t.push(flags);
    t.extend_from_slice(&win.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 0]);
    t.extend_from_slice(opts);
    t.extend_from_slice(data);
    let c = csum(&[&tcp_pseudo(src, dst, t.len())[..], &t].concat());
    t[16..18].copy_from_slice(&c.to_be_bytes());
    t
}

fn tcp_pseudo(src: Ipv4, dst: Ipv4, len: usize) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&src.0);
    p.extend_from_slice(&dst.0);
    p.extend_from_slice(&[0, 6]);
    p.extend_from_slice(&(len as u16).to_be_bytes());
    p
}

/// TCP's flags, as the tests write them.
pub const F_FIN: u8 = 1;
pub const F_SYN: u8 = 2;
pub const F_RST: u8 = 4;
pub const F_PSH: u8 = 8;
pub const F_ACK: u8 = 16;

/// A TCP segment taken apart (its checksum checked).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpSeen {
    pub src: Ipv4,
    pub dst: Ipv4,
    pub sport: u16,
    pub dport: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub win: u16,
    pub mss: Option<u16>,
    pub wscale: Option<u8>,
    pub sack_ok: bool,
    /// (TSval, TSecr).
    pub ts: Option<(u32, u32)>,
    pub sack: Vec<(u32, u32)>,
    /// The options as they were sent.
    pub opts: Vec<u8>,
    /// The datagram's DF bit and total length.
    pub df: bool,
    pub ip_len: usize,
    pub data: Vec<u8>,
}

pub fn seen_tcp(f: &[u8]) -> TcpSeen {
    let ip = seen(f);
    assert_eq!((ip.ty, ip.proto), (0x0800, 6), "not TCP");
    let t = &ip.payload;
    assert_eq!(csum(&[&tcp_pseudo(ip.src, ip.dst, t.len())[..], t].concat()), 0, "TCP checksum");
    let off = usize::from(t[12] >> 4) * 4;
    let be32 = |a: usize| u32::from_be_bytes([t[a], t[a + 1], t[a + 2], t[a + 3]]);
    let (mut mss, mut wscale, mut sack_ok, mut ts, mut sack) = (None, None, false, None, Vec::new());
    let mut k = 20;
    while k < off {
        match t[k] {
            0 => break,
            1 => k += 1,
            kind => {
                let len = usize::from(t[k + 1]);
                match (kind, len) {
                    (2, 4) => mss = Some(u16::from_be_bytes([t[k + 2], t[k + 3]])),
                    (3, 3) => wscale = Some(t[k + 2]),
                    (4, 2) => sack_ok = true,
                    (8, 10) => ts = Some((be32(k + 2), be32(k + 6))),
                    (5, _) => {
                        assert_eq!((len - 2) % 8, 0, "SACK option of {len} bytes");
                        for b in 0..(len - 2) / 8 {
                            sack.push((be32(k + 2 + 8 * b), be32(k + 6 + 8 * b)));
                        }
                    }
                    _ => panic!("option {kind} of {len} bytes"),
                }
                k += len;
            }
        }
    }
    TcpSeen {
        src: ip.src,
        dst: ip.dst,
        sport: u16::from_be_bytes([t[0], t[1]]),
        dport: u16::from_be_bytes([t[2], t[3]]),
        seq: be32(4),
        ack: be32(8),
        flags: t[13],
        win: u16::from_be_bytes([t[14], t[15]]),
        mss,
        wscale,
        sack_ok,
        ts,
        sack,
        opts: t[20..off].to_vec(),
        df: ip.df,
        ip_len: 20 + t.len(),
        data: t[off..].to_vec(),
    }
}

pub fn ip_frame(dst_mac: Mac, src: Ipv4, dst: Ipv4, proto: u8, payload: &[u8]) -> Vec<u8> {
    eth(dst_mac, PEER_MAC, 0x0800, &ip(src, dst, proto, 0x4242, 0, 64, payload))
}

// ------------------------------------------------ taking frames apart ----

#[derive(Debug, Clone)]
pub struct Seen {
    pub dst_mac: Mac,
    pub src_mac: Mac,
    pub ty: u16,
    /// IPv4: the header fields.
    pub src: Ipv4,
    pub dst: Ipv4,
    pub proto: u8,
    pub ttl: u8,
    pub id: u16,
    pub df: bool,
    pub mf: bool,
    pub offset: usize,
    pub payload: Vec<u8>,
}

/// Takes an IPv4 frame apart, checking its header checksum and length.
pub fn seen(f: &[u8]) -> Seen {
    let ty = u16::from_be_bytes([f[12], f[13]]);
    let mut s = Seen { dst_mac: f[..6].try_into().unwrap(), src_mac: f[6..12].try_into().unwrap(), ty, src: Ipv4::UNSPECIFIED, dst: Ipv4::UNSPECIFIED, proto: 0, ttl: 0, id: 0, df: false, mf: false, offset: 0, payload: f[14..].to_vec() };
    if ty == 0x0800 {
        let p = &f[14..];
        assert_eq!(p[0], 0x45, "header length");
        assert_eq!(csum(&p[..20]), 0, "header checksum");
        let total = usize::from(u16::from_be_bytes([p[2], p[3]]));
        assert_eq!(total, p.len(), "total length");
        let fr = u16::from_be_bytes([p[6], p[7]]);
        s.id = u16::from_be_bytes([p[4], p[5]]);
        s.df = fr & 0x4000 != 0;
        s.mf = fr & 0x2000 != 0;
        s.offset = usize::from(fr & 0x1FFF) * 8;
        s.ttl = p[8];
        s.proto = p[9];
        s.src = Ipv4(p[12..16].try_into().unwrap());
        s.dst = Ipv4(p[16..20].try_into().unwrap());
        s.payload = p[20..].to_vec();
    }
    s
}

/// The ARP packet in a frame: (op, sha, spa, tha, tpa).
pub fn seen_arp(f: &[u8]) -> (u16, Mac, Ipv4, Mac, Ipv4) {
    assert_eq!(u16::from_be_bytes([f[12], f[13]]), 0x0806);
    let a = &f[14..];
    assert_eq!(&a[..6], &[0, 1, 8, 0, 6, 4]);
    (u16::from_be_bytes([a[6], a[7]]), a[8..14].try_into().unwrap(), Ipv4(a[14..18].try_into().unwrap()), a[18..24].try_into().unwrap(), Ipv4(a[24..28].try_into().unwrap()))
}

// --------------------------------------------------------------- setup ----

pub fn timing() -> Timing {
    Timing { probes: 0, announcements: 0, ..Timing::default() }
}

/// A stack with interface 2 (our MAC) holding 192.0.2.15/24 (no probes),
/// the peer 192.0.2.1 in its neighbour cache unless `cold`.
pub fn stack(cold: bool) -> (Stack, Wire) {
    let mut s = Stack::new([7; 32], timing());
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.add_address(0, IF, ME, 24, Some(PEER)).unwrap();
    s.poll(0, &mut w);
    assert!(s.interface(IF).unwrap().addrs[0].usable());
    if !cold {
        s.add_neighbour(IF, PEER, PEER_MAC);
    }
    w.take();
    (s, w)
}
